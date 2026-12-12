//! Persistent LocalConcrete callable locations retained by MIR lowering.

use scoop_hir::concrete as hir;
use scoop_mir as mir;

use scoop_identity::StrongCallableDefinitionOwner as Strong;

#[derive(Clone, Copy)]
pub(super) enum SourceCallable {
    Function(hir::FunctionId),
    ClassConstructor(hir::ClassConstructorId),
    StructConstructor(hir::StructConstructorId),
    Reference(hir::CallableReferenceId),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SourceCallableLoweringError {
    InvalidStrongTemplate(hir::CallableTemplateOwner),
    InvalidInitializationTemplate(hir::CallableTemplateOwner),
    MissingApplication(scoop_identity::PersistentCallableApplicationId),
    InvalidInitializationUnit(hir::PersistentInitializationUnitId),
    InvalidDerivedEquality(hir::FunctionId),
    MissingSignatureType(hir::PersistentExactTypeId),
    InitializationGroup(scoop_wire::HashError),
    Materialization(mir::SourceCallableMaterializationError),
    Relation(mir::SourceCallableMaterializationRelationError),
}

impl std::fmt::Display for SourceCallableLoweringError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Materialization(e) => e.fmt(f),
            Self::Relation(e) => e.fmt(f),
            Self::InitializationGroup(e) => e.fmt(f),
            _ => write!(f, "invalid LocalConcrete callable: {self:?}"),
        }
    }
}

impl std::error::Error for SourceCallableLoweringError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Materialization(e) => Some(e),
            Self::Relation(e) => Some(e),
            Self::InitializationGroup(e) => Some(e),
            _ => None,
        }
    }
}

use SourceCallableLoweringError as Failure;

impl SourceCallable {
    fn lower(
        self,
        module: &hir::Module,
        function: mir::FunctionId,
    ) -> Result<mir::SourceCallableMaterialization, Failure> {
        let (materialization, signature) = match self {
            Self::Function(source) => {
                let declaration = &module.functions[source];
                let signature = exact_function_signature(module, source);
                if let hir::CallableTemplateOwner::Generated(generated) =
                    declaration.materialization.template()
                    && module.generated_callable_identities.iter().any(|record| {
                        record.id() == generated
                            && matches!(
                                record.key(),
                                hir::GeneratedCallableKey::DerivedEquality { .. }
                            )
                    })
                {
                    let owner = declaration
                        .receiver
                        .value_type()
                        .ok_or(Failure::InvalidDerivedEquality(source))?;
                    let entry = mir::SourceCallableMaterialization::derived_equality(
                        function,
                        &module.exact_type_identities[owner],
                        module.exact_type_identities.nominal_specialization(owner),
                        signature,
                    )
                    .map_err(Failure::Materialization)?;
                    if entry.materialization() != declaration.materialization {
                        return Err(Failure::InvalidDerivedEquality(source));
                    }
                    return Ok(entry);
                }
                (declaration.materialization, signature)
            }
            Self::ClassConstructor(id) => (
                module.class_constructors[id].materialization,
                exact_class_initializer_signature(module, id),
            ),
            Self::StructConstructor(id) => (
                module.struct_constructors[id].materialization,
                exact_struct_constructor_signature(module, id),
            ),
            Self::Reference(id) => {
                let reference = &module.callable_references[id];
                (
                    *reference.identity.materialization(),
                    exact_function_type_signature(module, reference.function_type),
                )
            }
        };
        use hir::{CallableMaterializationContext as Context, CallableTemplateOwner as Template};
        let template = materialization.template();
        match materialization.context() {
            Context::NoSubstitution => {
                let owner = match template {
                    Template::Function(id) => Strong::Function(id),
                    Template::Constructor(id) => Strong::Constructor(id),
                    Template::Accessor(id) => Strong::PropertyAccessor(id),
                    Template::Generated(id) => Strong::GeneratedCallable(id),
                    Template::GenericFunction(_)
                    | Template::VariantConstructor(_)
                    | Template::ReleaseHook(_) => {
                        return Err(Failure::InvalidStrongTemplate(template));
                    }
                };
                Ok(mir::SourceCallableMaterialization::strong(
                    function, owner, signature,
                ))
            }
            Context::Application(id) => {
                let odr = module
                    .callable_applications
                    .odr(id)
                    .ok_or(Failure::MissingApplication(id))?;
                mir::SourceCallableMaterialization::application(
                    function,
                    template,
                    id,
                    odr.group(),
                    signature,
                )
                .map_err(Failure::Materialization)
            }
            Context::InitializationApplication(unit) => {
                let Template::Generated(generated) = template else {
                    return Err(Failure::InvalidInitializationTemplate(template));
                };
                let group = super::try_initialization_odr_group(module, unit)?;
                mir::SourceCallableMaterialization::initialization_application(
                    function, generated, unit, group, signature,
                )
                .map_err(Failure::Materialization)
            }
        }
    }
}

pub(super) fn lower_source_callables(
    module: &hir::Module,
    entries: &[(mir::FunctionId, SourceCallable)],
) -> Result<mir::SourceCallableMaterializations, Failure> {
    let records = entries
        .iter()
        .map(|&(function, source)| source.lower(module, function))
        .collect::<Result<_, _>>()?;
    mir::SourceCallableMaterializations::checked(records).map_err(Failure::Relation)
}

pub(super) fn required_signature_types(
    module: &hir::Module,
    records: &mir::SourceCallableMaterializations,
) -> Result<Vec<hir::TypeId>, Failure> {
    let mut types = records
        .iter()
        .flat_map(|entry| {
            let signature = entry.signature_record().signature();
            signature
                .receiver()
                .into_option()
                .into_iter()
                .chain(signature.parameters().iter().copied())
                .chain(std::iter::once(signature.result()))
        })
        .map(|id| {
            module
                .exact_type_identities
                .type_for_identity(id)
                .ok_or(Failure::MissingSignatureType(id))
        })
        .collect::<Result<Vec<_>, _>>()?;
    types.sort_by_key(|ty| ty.into_raw().into_u32());
    types.dedup();
    Ok(types)
}

pub(super) fn exact_function_type_signature(
    module: &hir::Module,
    function_type: hir::FunctionTypeId,
) -> hir::ExactCallableSignature {
    let function_type = &module.function_types[function_type];
    hir::ExactCallableSignature::new(
        if function_type.is_suspend {
            hir::Effect::Suspend
        } else {
            hir::Effect::Ordinary
        },
        function_type
            .receiver
            .map(|ty| module.exact_type_identities[ty].id()),
        function_type
            .parameter_types
            .iter()
            .map(|parameter| module.exact_type_identities[*parameter].id())
            .collect(),
        module.exact_type_identities[function_type.return_type].id(),
    )
}

pub(super) fn exact_function_signature(
    module: &hir::Module,
    function: hir::FunctionId,
) -> hir::ExactCallableSignature {
    let declaration = &module.functions[function];
    if let hir::FunctionKind::Extern(external) = declaration.kind {
        let external = &module.extern_functions[external];
        return hir::ExactCallableSignature::new(
            hir::Effect::Ordinary,
            None,
            external
                .params
                .iter()
                .map(|ty| module.exact_type_identities[*ty].id())
                .collect(),
            module.exact_type_identities[*external.result.scoop_type()].id(),
        );
    }
    let receiver = declaration.receiver.value_type();
    let physical_parameters = declaration.parameter_types().collect::<Vec<_>>();
    let parameters = if let Some(receiver_type) = receiver {
        let (receiver, parameters) = physical_parameters
            .split_first()
            .expect("a LocalConcrete receiver has one physical receiver parameter");
        assert_eq!(
            *receiver, receiver_type,
            "a LocalConcrete receiver parameter matches its exact receiver type",
        );
        parameters
    } else {
        physical_parameters.as_slice()
    };
    hir::ExactCallableSignature::new(
        if declaration.is_suspend {
            hir::Effect::Suspend
        } else {
            hir::Effect::Ordinary
        },
        receiver.map(|receiver| module.exact_type_identities[receiver].id()),
        parameters
            .iter()
            .map(|parameter| module.exact_type_identities[*parameter].id())
            .collect(),
        module.exact_type_identities[declaration.return_ty].id(),
    )
}

pub(super) fn exact_class_constructor_signature(
    module: &hir::Module,
    source: hir::ClassConstructorId,
) -> hir::ExactCallableSignature {
    let constructor = &module.class_constructors[source];
    let (receiver, parameters) = match constructor.parameters.split_first() {
        Some((first, rest))
            if matches!(
                first.selector,
                hir::LocalValueSelector::EnclosingInstance
                    | hir::LocalValueSelector::CapturedEnvironment
            ) =>
        {
            (Some(module.exact_type_identities[first.ty].id()), rest)
        }
        _ => (None, constructor.parameters.as_slice()),
    };
    hir::ExactCallableSignature::new(
        hir::Effect::Ordinary,
        receiver,
        parameters
            .iter()
            .map(|parameter| module.exact_type_identities[parameter.ty].id())
            .collect(),
        exact_class(module, constructor.class),
    )
}

pub(super) fn exact_class_initializer_signature(
    module: &hir::Module,
    source: hir::ClassConstructorId,
) -> hir::ExactCallableSignature {
    let constructor = &module.class_constructors[source];
    hir::ExactCallableSignature::new(
        hir::Effect::Ordinary,
        Some(exact_class(module, constructor.class)),
        constructor
            .parameters
            .iter()
            .map(|parameter| module.exact_type_identities[parameter.ty].id())
            .collect(),
        module.exact_type_identities[module.unit].id(),
    )
}

pub(super) fn exact_struct_constructor_signature(
    module: &hir::Module,
    source: hir::StructConstructorId,
) -> hir::ExactCallableSignature {
    let constructor = &module.struct_constructors[source];
    hir::ExactCallableSignature::new(
        hir::Effect::Ordinary,
        None,
        constructor
            .parameters
            .iter()
            .map(|parameter| module.exact_type_identities[parameter.ty].id())
            .collect(),
        exact_struct(module, constructor.structure),
    )
}

fn exact_class(module: &hir::Module, class: hir::ClassId) -> hir::PersistentExactTypeId {
    module
        .types
        .iter()
        .find_map(|(ty, declaration)| {
            matches!(&declaration.kind, hir::TypeKind::Class(found) if *found == class)
                .then(|| module.exact_type_identities[ty].id())
        })
        .expect("a concrete class has one canonical exact type")
}

fn exact_struct(module: &hir::Module, structure: hir::StructId) -> hir::PersistentExactTypeId {
    module
        .types
        .iter()
        .find_map(|(ty, declaration)| {
            matches!(&declaration.kind, hir::TypeKind::Struct(found) if *found == structure)
                .then(|| module.exact_type_identities[ty].id())
        })
        .expect("a concrete struct has one canonical exact type")
}
