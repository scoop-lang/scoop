use super::*;
use inkwell::types::AnyType;
use scoop_lir::{DirectCArgument, DirectCReturn, DirectCSignature, IndirectPassing};

impl<'ctx> FnEmitter<'_, 'ctx> {
    fn direct_c_signature(
        &self,
        destination: scoop_lir::CallDestination,
    ) -> Option<&DirectCSignature> {
        let id = match destination {
            scoop_lir::CallDestination::NativePointer { signature, .. } => {
                return Some(
                    &self
                        .function
                        .execution
                        .call_targets
                        .native_pointer_signatures[signature],
                );
            }
            scoop_lir::CallDestination::Extern(id) => id,
            _ => return None,
        };
        match &self.extern_functions[id].kind {
            ExternFunctionKind::C {
                call_plan: scoop_lir::CAbiCallPlan::Direct(signature),
                ..
            } => Some(signature),
            _ => None,
        }
    }

    pub(in crate::function) fn apply_c_abi_attributes(
        &self,
        destination: scoop_lir::CallDestination,
        mut apply: impl FnMut(AttributeLoc, Attribute),
    ) -> Result<(), CodegenError> {
        let Some(signature) = self.direct_c_signature(destination) else {
            return Ok(());
        };
        let mut index = 0;
        match &signature.result {
            DirectCReturn::Indirect(value) => {
                self.c_storage_attributes(
                    0,
                    value,
                    Some("sret"),
                    value.layout().alignment().get(),
                    &mut apply,
                )?;
                index = 1;
            }
            DirectCReturn::Value(value) => {
                self.c_extension_attribute(AttributeLoc::Return, value.extension, &mut apply);
            }
            DirectCReturn::Void | DirectCReturn::DirectParts(_) => {}
        }
        for parameter in &signature.params {
            let count = match parameter {
                DirectCArgument::Scalar(value) => {
                    self.c_extension_attribute(
                        AttributeLoc::Param(index),
                        value.extension,
                        &mut apply,
                    );
                    1
                }
                DirectCArgument::DirectParts(parts) => {
                    if let Some(alignment) = parts.coercion().stack_alignment() {
                        apply(
                            AttributeLoc::Param(index),
                            self.context.create_enum_attribute(
                                Attribute::get_named_enum_kind_id("alignstack"),
                                alignment.get(),
                            ),
                        );
                    }
                    parts.parts().len() as u32
                }
                DirectCArgument::Indirect { value, passing } => {
                    let (kind, alignment) = match passing {
                        IndirectPassing::ByValue { alignment } => (Some("byval"), alignment.get()),
                        IndirectPassing::CallerCopy { alignment } => (None, alignment.get()),
                    };
                    self.c_storage_attributes(index, value, kind, alignment, &mut apply)?;
                    1
                }
            };
            index = index.checked_add(count).ok_or_else(|| {
                CodegenError::internal("C ABI parameter index exceeds u32::MAX".to_owned())
            })?;
        }
        // A source extern always calls its selected native symbol, including
        // names that LLVM would otherwise recognize as library builtins.
        apply(
            AttributeLoc::Function,
            self.context
                .create_enum_attribute(Attribute::get_named_enum_kind_id("nobuiltin"), 0),
        );
        Ok(())
    }

    fn c_storage_attributes(
        &self,
        index: u32,
        value: &scoop_lir::NativeValue,
        kind: Option<&str>,
        alignment: u64,
        apply: &mut impl FnMut(AttributeLoc, Attribute),
    ) -> Result<(), CodegenError> {
        if let Some(kind) = kind {
            let ty = basic_ty(
                self.context,
                self.structs,
                self.enums,
                self.managed_address_space,
                value.storage_type(),
            )?;
            apply(
                AttributeLoc::Param(index),
                self.context.create_type_attribute(
                    Attribute::get_named_enum_kind_id(kind),
                    ty.as_any_type_enum(),
                ),
            );
        }
        apply(
            AttributeLoc::Param(index),
            self.context
                .create_enum_attribute(Attribute::get_named_enum_kind_id("align"), alignment),
        );
        Ok(())
    }

    fn c_extension_attribute(
        &self,
        location: AttributeLoc,
        extension: scoop_lir::CIntegerExtension,
        apply: &mut impl FnMut(AttributeLoc, Attribute),
    ) {
        let name = match extension {
            scoop_lir::CIntegerExtension::None => return,
            scoop_lir::CIntegerExtension::Sign => "signext",
            scoop_lir::CIntegerExtension::Zero => "zeroext",
        };
        apply(
            location,
            self.context
                .create_enum_attribute(Attribute::get_named_enum_kind_id(name), 0),
        );
    }
}
