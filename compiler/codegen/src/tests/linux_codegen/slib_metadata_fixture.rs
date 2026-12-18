use super::*;
use scoop_identity::{
    GeneratedCallableKey, InitializationCallableRole, PersistentGeneratedCallableId,
};
use scoop_lir::{CallableBodyIdentity, LayoutIdentity, MaterializationRoot, StaticStorageIdentity};

pub(super) fn module(target: TargetProfileId) -> Module {
    let mut module = for_target(values_module(), target);
    let string = module.target.globals.iter().next().unwrap().0;
    add_storage(
        &mut module,
        "encodedInteger",
        LirType::I64,
        RefScan::None,
        LirStaticInitialState::EncodedStaticValue {
            payload: LirConstantImage::Integer(scoop_lir::LirIntegerConstant::Signed64(42)),
        },
    );
    add_storage(
        &mut module,
        "encodedString",
        MANAGED_PTR,
        RefScan::References(vec![0]),
        LirStaticInitialState::EncodedStaticValue {
            payload: LirConstantImage::GlobalPointer {
                global: string,
                kind: PointerKind::Managed,
            },
        },
    );
    let empty = module_empty_struct(&mut module);
    add_storage(
        &mut module,
        "emptyStorage",
        LirType::Struct(empty),
        RefScan::None,
        LirStaticInitialState::EncodedStaticValue {
            payload: LirConstantImage::Struct {
                struct_id: empty,
                fields: Vec::new(),
            },
        },
    );
    add_initialization(&mut module, "initFirst");
    add_initialization(&mut module, "initSecond");
    module
}

pub(super) fn encoded_only(target: TargetProfileId, initial: u64) -> Module {
    let mut module = for_target(values_module(), target);
    module.target.globals = Arena::default();
    module.functions.clear();
    add_storage(
        &mut module,
        "encodedOnly",
        LirType::I64,
        RefScan::None,
        LirStaticInitialState::EncodedStaticValue {
            payload: LirConstantImage::Integer(scoop_lir::LirIntegerConstant::Signed64(initial)),
        },
    );
    module
}

pub(super) fn zeroed_odr_only(target: TargetProfileId) -> Module {
    let mut module = for_target(values_module(), target);
    module.target.globals = Arena::default();
    module.functions.clear();
    module.target.globals.alloc(storage(
        module.target.meta.target_profile,
        &module.target.structs,
        "zeroedOdr",
        odr_static_storage_identity("zeroedOdr"),
        LirType::I64,
        RefScan::None,
        LirStaticInitialState::ZeroedForRuntimeUnit,
    ));
    module
}

fn module_empty_struct(module: &mut Module) -> scoop_lir::StructDefId {
    module
        .target
        .structs
        .alloc_scoop(
            test_physical_exact("EmptyStatic", scoop_identity::SourceNominalKind::Struct),
            "EmptyStatic".to_owned(),
            0,
            1,
            Vec::new(),
        )
        .definition()
}

fn add_storage(
    module: &mut Module,
    name: &str,
    ty: LirType,
    scan: RefScan,
    initial_state: LirStaticInitialState,
) -> scoop_lir::GlobalId {
    module.target.globals.alloc(storage(
        module.target.meta.target_profile,
        &module.target.structs,
        name,
        static_storage_identity(name),
        ty,
        scan,
        initial_state,
    ))
}

fn storage(
    target: scoop_lir::LirTargetProfile,
    structs: &scoop_lir::StructDefs,
    name: &str,
    identity: StaticStorageIdentity,
    ty: LirType,
    scan: RefScan,
    initial_state: LirStaticInitialState,
) -> Global {
    Global {
        address_kind: PointerKind::Raw,
        scan,
        init: GlobalInit::Storage {
            identity,
            layout: LayoutIdentity::managed_value(
                test_exact_type(name),
                target,
                MaterializationRoot::cone_owned(),
            )
            .unwrap()
            .into(),
            geometry: target
                .native_geometry(&ty, structs, &Default::default())
                .unwrap(),
            ty,
            initial_state,
        },
    }
}

fn add_initialization(module: &mut Module, name: &str) {
    let owner =
        scoop_identity::PersistentTypeId::from_source_declaration(&SourceDeclarationKey::nominal(
            SourceDeclarationSite::new(
                ConeIdentity::SINGLE_FILE,
                PackagePath::root(),
                DefinitionOwnerChain::top_level(),
                DeclarationScope::ConeWide,
            )
            .unwrap(),
            CanonicalIdentifier::new(name).unwrap(),
            scoop_identity::SourceNominalKind::Object,
            0,
        ))
        .unwrap();
    let identity = CborIdentityRecord::from_key(InitializationUnitKey::Object(owner)).unwrap();
    let id = identity.id();
    let value = module.target.globals.alloc(storage(
        module.target.meta.target_profile,
        &module.target.structs,
        name,
        StaticStorageIdentity::singleton_published_root(owner, MaterializationRoot::cone_owned())
            .unwrap(),
        MANAGED_PTR,
        RefScan::References(vec![0]),
        LirStaticInitialState::ZeroedForRuntimeUnit,
    ));
    let failure = module.target.globals.alloc(storage(
        module.target.meta.target_profile,
        &module.target.structs,
        &format!("{name}Failure"),
        StaticStorageIdentity::initialization_failure_root(id, MaterializationRoot::cone_owned())
            .unwrap(),
        MANAGED_PTR,
        RefScan::References(vec![0]),
        LirStaticInitialState::ZeroedForRuntimeUnit,
    ));
    let first = module.functions.len();
    for role in [
        InitializationCallableRole::Initializer,
        InitializationCallableRole::Ensure,
    ] {
        let generated =
            PersistentGeneratedCallableId::from_key(&GeneratedCallableKey::Initialization {
                unit: id,
                role,
            })
            .unwrap();
        module.functions.push(empty_function(
            CallableBodyIdentity::for_generated_callable(generated).unwrap(),
        ));
    }
    module
        .target
        .initialization_units
        .alloc(scoop_lir::InitializationUnit {
            identity,
            display_name: format!("object:{name}"),
            schedule: scoop_lir::InitializationSchedule::LazyAccess,
            kind: scoop_lir::InitializationUnitKind::LazySingleton {
                published_root: value,
            },
            failure_root: failure,
            initializer: managed_local_function_ref(first),
            ensure: managed_local_function_ref(first + 1),
            dependencies: Vec::new(),
        });
}

fn empty_function(callable_body: CallableBodyIdentity) -> Function {
    let mut blocks = Arena::new();
    let entry = blocks.alloc(BasicBlock {
        name: "entry".to_owned(),
        instructions: Default::default(),
        terminator: Terminator::Return { value: None },
        terminator_origin: scoop_source::DebugOrigin::Generated,
    });
    Function {
        execution: scoop_lir::NativeExecution {
            call_targets: CallTargets::default(),
            callable_body,
            signature: scoop_lir::ScoopAbiSignature::new(
                Vec::new(),
                scoop_lir::AbiReturn::UnitVoid,
                scoop_lir::CallingConvention::Cdecl,
            ),
            safepoints: Default::default(),
        },
        debug_name: String::new(),
        debug_origin: scoop_source::DebugOrigin::Generated,
        debug_signature: scoop_lir::DebugSignature::Generated,
        debug_variables: Vec::new(),
        gc_effect: GcEffect::Managed,
        locals: Arena::new(),
        temps: Arena::new(),
        blocks,
        entry,
    }
}
