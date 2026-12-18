//! Prepare storage once; target codegen owns all physical passing decisions.

use std::collections::HashMap;

use super::*;

mod fields;

pub(crate) struct SignatureBuilder<'a> {
    pub(crate) input: lir::AbiPlanningInput,
    context: &'a LoweringContext,
    structs: &'a lir::StructDefs,
    enums: &'a lir::EnumDefs,
    values: HashMap<lir::ValueShape, lir::AbiPlanningValueId>,
}

impl<'a> SignatureBuilder<'a> {
    pub(crate) fn new(
        context: &'a LoweringContext,
        structs: &'a lir::StructDefs,
        enums: &'a lir::EnumDefs,
    ) -> Self {
        Self {
            input: lir::AbiPlanningInput {
                target: context.target_profile(),
                values: Default::default(),
                scoop: Default::default(),
                c: Default::default(),
            },
            context,
            structs,
            enums,
            values: HashMap::new(),
        }
    }

    fn value(&mut self, shape: lir::ValueShape) -> StorageResult<lir::AbiPlanningValueId> {
        if let Some(&id) = self.values.get(&shape) {
            return Ok(id);
        }
        let ty = shape.native_type();
        use lir::NativeAbiStorage as Input;
        let value = match storage::native(self.context, ty.clone(), self.structs, self.enums)? {
            lir::StorageLayout::ZeroSized(value) => Input::ZeroSized(value),
            lir::StorageLayout::NonZero(value) => {
                match lir::scoop_abi_value_shape(self.enums, &ty)? {
                    lir::ScoopAbiValueShape::Scalar => Input::Scalar {
                        value,
                        carrier: scalar_carrier(self.input.target, &ty, self.enums)
                            .expect("scalar storage has its primitive carrier"),
                    },
                    lir::ScoopAbiValueShape::Interface => Input::Interface(value),
                    lir::ScoopAbiValueShape::Aggregate if value.scan() != &lir::RefScan::None => {
                        Input::ScannedAggregate(value)
                    }
                    lir::ScoopAbiValueShape::Aggregate if matches!(ty, lir::LirType::Enum(_)) => {
                        Input::IntegerStorage(value)
                    }
                    lir::ScoopAbiValueShape::Aggregate => Input::Aggregate {
                        value,
                        fields: self.aggregate_fields(&ty)?,
                    },
                }
            }
        };
        let id = self.input.values.alloc(lir::AbiPlanningValue {
            shape: shape.clone(),
            storage: value,
        });
        self.values.insert(shape, id);
        Ok(id)
    }

    pub(crate) fn scoop(
        &mut self,
        parameters: impl IntoIterator<Item = lir::LirType>,
        result: Option<lir::LirType>,
    ) -> StorageResult<lir::ScoopAbiRequestId> {
        self.logical_scoop(
            parameters.into_iter().map(lir::ValueShape::Physical),
            result.map(lir::ValueShape::Physical),
        )
    }

    pub(crate) fn logical_scoop(
        &mut self,
        parameters: impl IntoIterator<Item = lir::ValueShape>,
        result: Option<lir::ValueShape>,
    ) -> StorageResult<lir::ScoopAbiRequestId> {
        let arguments = parameters
            .into_iter()
            .map(|ty| self.value(ty))
            .collect::<StorageResult<_>>()?;
        let result = match result {
            None => lir::LogicalAbiResult::Void,
            Some(ty) => lir::LogicalAbiResult::Value(self.value(ty)?),
        };
        Ok(self
            .input
            .scoop
            .alloc(lir::ScoopAbiRequest { arguments, result }))
    }

    pub(crate) fn mir_scoop<'ty>(
        &mut self,
        module: &mir::Module,
        parameters: impl IntoIterator<Item = &'ty mir::Type>,
        result: &mir::Type,
    ) -> StorageResult<lir::ScoopAbiRequestId> {
        self.bound_scoop(logical::Signature::new(module, parameters, result))
    }

    pub(crate) fn bound_scoop(
        &mut self,
        signature: logical::Signature,
    ) -> StorageResult<lir::ScoopAbiRequestId> {
        self.logical_scoop(
            signature.parameters,
            (signature.result != lir::ValueShape::Unit).then_some(signature.result),
        )
    }

    pub(crate) fn c(
        &mut self,
        signature: &lir::CFunctionType,
    ) -> StorageResult<lir::CAbiRequestId> {
        let result = match &signature.return_type {
            lir::CReturnType::Void => None,
            lir::CReturnType::Value(ty) => Some(ty.as_ref()),
        };
        let request = c_request(&signature.params, result, |ty| {
            Ok(lir::CAbiValueInput {
                value: self.value(lir::ValueShape::Physical(ty.storage_type()))?,
                ty: ty.clone(),
            })
        })?;
        Ok(self.input.c.alloc(request))
    }
}

pub(crate) fn c_request<T, V>(
    params: &[T],
    result: Option<&T>,
    mut value: impl FnMut(&T) -> StorageResult<V>,
) -> StorageResult<lir::CAbiRequest<V>> {
    let arguments = params
        .iter()
        .map(&mut value)
        .collect::<StorageResult<_>>()?;
    let result = match result {
        None => lir::LogicalCAbiResult::Void,
        Some(ty) => lir::LogicalCAbiResult::Value(value(ty)?),
    };
    Ok(lir::CAbiRequest { arguments, result })
}
