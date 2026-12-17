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

    pub fn ty(&self, module: &mir::Module, ty: &mir::Type) -> T {
        let reference = |ty: &M| {
            let exact = exact_type_record(module, ty).id();
            T::EngineRef(HeapRef {
                heap: self.heap[&exact],
                nullable: false,
            })
        };
        let child = |field: &M| self.ty(module, field);
        match ty {
            M::Unit => T::Aggregate(vec![]),
            M::Boolean => T::I1,
            M::Integer(kind) => integer_kind(*kind).scalar_type(),
            M::MachineScalar(kind) => T::MachineScalar(machine_scalar_kind(*kind)),
            M::Ptr(_) => lir::RAW_PTR,
            M::FunPtr(_) | M::GcLeafFunPtr(_) => lir::CODE_PTR,
            M::Class(_) | M::String | M::Any => reference(ty),
            M::Context(storage) => {
                use mir::ContextStorageRole as Role;
                let role = |role| {
                    nullable(reference(&M::Context(mir::ContextStorageType::new(
                        storage.core,
                        role,
                    ))))
                };
                match storage.role {
                    Role::Binding => nullable(reference(&M::Any)),
                    Role::Task | Role::Node => nullable(reference(ty)),
                    Role::Mark => T::Aggregate(vec![role(Role::Task), role(Role::Node)]),
                    Role::SwitchGuard => T::Aggregate(vec![role(Role::Task)]),
                }
            }
            M::Function(_) => reference(&M::Any),
            M::Interface(_) => T::Aggregate(vec![reference(&M::Any), reference(ty)]),
            M::Tuple(fields) => T::Aggregate(fields.iter().map(child).collect()),
            M::Struct(id) => match &module.structs[*id].representation {
                mir::StructRepresentation::Declared(structure) => T::Aggregate(
                    structure
                        .fields
                        .iter()
                        .map(|field| child(&field.ty))
                        .collect(),
                ),
                mir::StructRepresentation::Intrinsic(intrinsic) => {
                    use mir::IntrinsicStructRepresentation::*;
                    match intrinsic {
                        Char => T::I32,
                        Float(kind) => T::floating(*kind),
                        MaybeUninit { value } => nullable(child(value)),
                        Unit
                        | Integer(_)
                        | Boolean
                        | Ptr { .. }
                        | FunPtr { .. }
                        | GcLeafFunPtr { .. } => child(&module.structs[*id].physical_type(*id)),
                    }
                }
            },
            M::Enum(id, _) => {
                let definition = &module.enums[*id];
                if let Some(kind) = definition.representation.integer_kind() {
                    integer_kind(kind).scalar_type()
                } else if let Some((_, payload)) = metadata::niche_payload(definition) {
                    nullable(child(payload))
                } else {
                    let mut parts = vec![T::MachineScalar(lir::MachineScalarKind::EnumTag)];
                    parts.extend(
                        definition
                            .variants
                            .iter()
                            .flat_map(|v| v.fields.iter().map(|field| nullable(child(&field.ty)))),
                    );
                    T::Aggregate(parts)
                }
            }
        }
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
