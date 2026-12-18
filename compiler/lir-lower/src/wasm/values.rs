//! Assign storage components before ABI planning. A reference is only
//! made nullable where construction or an inactive payload requires it.
use super::*;
use lir::LirType as T;
use mir::Type as M;

pub(crate) fn nullable(ty: T) -> T {
    match ty {
        T::EngineRef(r) => T::EngineRef(HeapRef {
            nullable: true,
            ..r
        }),
        T::Aggregate(parts) => T::Aggregate(parts.into_iter().map(nullable).collect()),
        other => other,
    }
}

impl Projection {
    pub(crate) fn field(&self, class: mir::ClassId, index: u32) -> StorageResult<Field> {
        self.fields
            .get(&class)
            .and_then(|fields| fields.get(index as usize))
            .copied()
            .ok_or(StorageLoweringError::MissingClassField { class, index })
    }

    pub(super) fn bind_records(&mut self, module: &mir::Module) -> StorageResult<()> {
        for (id, def) in module.structs.iter() {
            if matches!(def.representation, mir::StructRepresentation::Declared(_)) {
                let shape = value_shape(module, &M::Struct(id));
                let ty = self.project(module, &shape)?;
                self.structs.insert(id, ty);
            }
        }
        Ok(())
    }

    pub fn ty(&self, module: &mir::Module, ty: &M) -> T {
        self.bound(module, &value_shape(module, ty))
    }

    pub(super) fn bound(&self, module: &mir::Module, shape: &lir::ValueShape) -> T {
        self.project(module, shape)
            .expect("declared layouts were bound during preparation")
    }

    pub(crate) fn plan(&self, module: &mir::Module, ty: &M) -> StorageResult<ValuePlan> {
        let shape = value_shape(module, ty);
        let storage = self.bound(module, &shape);
        ValuePlan::new(self.data, &lir::AbiPlanningValue { shape, storage }).map_err(Invalid)
    }

    fn project(&self, module: &mir::Module, shape: &lir::ValueShape) -> StorageResult<T> {
        use lir::{FunctionValueMode as Mode, ValueShape as S};
        let reference = |exact| {
            T::EngineRef(HeapRef {
                heap: self.heap[&exact],
                nullable: false,
            })
        };
        let any = || reference(exact_type_record(module, &M::Any).id());
        let child = |field: &M| self.project(module, &value_shape(module, field));
        Ok(match shape {
            S::Unit => T::Aggregate(vec![]),
            S::Scalar(scalar) => scalar.lir_type(),
            S::MachineScalar(kind) => T::MachineScalar(*kind),
            S::Pointer(_) => lir::RAW_PTR,
            S::Function {
                mode: Mode::Static(_),
                ..
            } => lir::CODE_PTR,
            S::Function {
                mode: Mode::Closure,
                ..
            }
            | S::Any => any(),
            S::Class(exact) => reference(*exact),
            S::String => reference(exact_type_record(module, &M::String).id()),
            S::Context(storage) => {
                use mir::ContextStorageRole as Role;
                let role = |role| {
                    let ty = M::Context(mir::ContextStorageType::new(storage.core, role));
                    nullable(reference(exact_type_record(module, &ty).id()))
                };
                match storage.role {
                    Role::Binding => nullable(any()),
                    Role::Task | Role::Node => role(storage.role),
                    Role::Mark => T::Aggregate(vec![role(Role::Task), role(Role::Node)]),
                    Role::SwitchGuard => T::Aggregate(vec![role(Role::Task)]),
                }
            }
            S::Interface(exact) => T::Aggregate(vec![any(), reference(*exact)]),
            S::Tuple(fields) => T::Aggregate(
                fields
                    .iter()
                    .map(|f| self.project(module, f))
                    .collect::<StorageResult<_>>()?,
            ),
            S::Struct(id) => {
                let id = mir::StructId::from_raw(id.into_raw());
                match &module.structs[id].representation {
                    mir::StructRepresentation::Declared(structure) => {
                        if let Some(ty) = self.structs.get(&id) {
                            return Ok(ty.clone());
                        }
                        let fields = structure
                            .fields
                            .iter()
                            .map(|f| child(&f.ty))
                            .collect::<StorageResult<_>>()?;
                        let policy = structure.c_layout.map_or(
                            lir::StoragePlacementPolicyV1::Ordinary,
                            |policy| {
                                lir::StoragePlacementPolicyV1::CLayout(metadata::lower_c_layout(
                                    policy,
                                ))
                            },
                        );
                        ByteRecord::declared(self.data, fields, policy)?
                    }
                    mir::StructRepresentation::Intrinsic(
                        mir::IntrinsicStructRepresentation::MaybeUninit { value },
                    ) => nullable(child(value)?),
                    mir::StructRepresentation::Intrinsic(_) => {
                        child(&module.structs[id].physical_type(id))?
                    }
                }
            }
            S::IntegralEnum(_, kind) => kind.scalar_type(),
            S::Enum(id) => {
                let definition = &module.enums[mir::EnumId::from_raw(id.into_raw())];
                if let Some((_, payload)) = metadata::niche_payload(definition) {
                    nullable(child(payload)?)
                } else {
                    let mut parts = vec![T::MachineScalar(lir::MachineScalarKind::EnumTag)];
                    for field in definition.variants.iter().flat_map(|v| &v.fields) {
                        parts.push(nullable(child(&field.ty)?));
                    }
                    T::Aggregate(parts)
                }
            }
            S::Physical(ty) => ty.clone(),
        })
    }
}

impl Projection {
    pub(super) fn context_fields(
        &self,
        module: &mir::Module,
        info: &mut ModuleInfo,
    ) -> StorageResult<()> {
        use mir::{ContextStorageRole as R, GeneratedExactTypeLocation as G};
        // The generated task and binding-node identities are scoped to the
        // same core across cones. A node retains its parent and erased object.
        for entry in module.meta.generated_exact_types.iter() {
            let G::Context(storage) = entry.location() else {
                continue;
            };
            if storage.role != R::Node {
                continue;
            }
            let ty = |role| M::Context(mir::ContextStorageType::new(storage.core, role));
            let component = |role| -> StorageResult<Component> {
                let T::EngineRef(r) = self.ty(module, &ty(role)) else {
                    return Err(Invalid("expected Context reference"));
                };
                Ok(Component::Ref(r))
            };
            let task = self.heap_id(module, &ty(R::Task));
            let node = self.heap_id(module, &ty(R::Node));
            let parent = component(R::Node)?;
            let value = component(R::Binding)?;
            info.heap[task].fields = vec![parent, value];
            info.heap[node].fields = vec![parent, Component::I32, value];
        }
        Ok(())
    }
}
