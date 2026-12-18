use super::*;
use lir::wasm::{Interface, Library, Members};
use scoop_identity::{DependencyCallableDeclarationId, StrongCallableDefinitionOwner as Owner};
use scoop_target_data::WASM32_GC;

fn provider() -> (mir::ConeMirInput, mir::FunctionId) {
    let cone = scoop_identity::ConeCoordinate::new("test", "counter", "1.0.0")
        .unwrap()
        .identity()
        .unwrap();
    let mut builder = Builder::new();
    let class = builder.class("Counter", None, &[("count", LONG)], vec![], vec![]);
    let get = read_count(&mut builder, mir::Type::Class(class));
    (
        seal_strong_input(builder.finish_with_types(get, cone, vec![])),
        get,
    )
}

fn consumer(
    provider: &mir::ConeMirInput,
    get: mir::FunctionId,
) -> (mir::ConeMirInput, mir::FunctionId) {
    let producer = provider.module();
    let source = producer
        .meta
        .source_callable_materializations
        .get(get)
        .unwrap()
        .signature_record();
    let subject = crate::lowering::definition_owner(source.subject())
        .strong_owner()
        .unwrap();
    let Owner::Function(id) = subject else {
        panic!("readCount is a function")
    };
    let selection = mir::SelectedDependencyMirCallableV1::try_new(
        producer.cone,
        DependencyCallableDeclarationId::Function(id),
        subject,
        source.signature().clone(),
    )
    .unwrap();
    let selected =
        mir::SelectedExternalMirSet::try_from_callables(ConeIdentity::SINGLE_FILE, vec![selection])
            .unwrap();
    let imported = selected.callable_for(producer.cone, subject).unwrap();
    let mut uses = Arena::new();
    let imported = uses.alloc(
        selected
            .callable_use(imported, mir::GcEffect::Managed)
            .unwrap(),
    );
    let mut builder = Builder::new();
    let class = builder.class("Counter", None, &[("count", LONG)], vec![], vec![]);
    let run = run_counter(
        &mut builder,
        class,
        mir::Call {
            profile: None,
            target: mir::CallTarget::Direct(mir::Callee::External(imported)),
            args: vec![],
        },
    );
    let types = [mir::Type::Class(class), LONG]
        .iter()
        .map(|ty| producer.meta.source_exact_types.get(ty).unwrap().clone())
        .collect();
    let mut module = builder.finish_with_types(run, ConeIdentity::SINGLE_FILE, types);
    module.output = mir::MirOutput::Library;
    module.meta.external_callables = uses;
    let output = mir::DependencyMirOutput::try_new(module, selected).unwrap();
    let foundation = output.strong_foundation().unwrap();
    let production = mir::CoreBootstrapBridgeSectionV1::try_new(
        output.module().cone,
        mir::EntryMirBridgeBranchV1::Library,
        mir::StrongCallableBridgeSurfaceV1::from_foundation(&foundation),
    )
    .unwrap();
    (
        mir::ConeMirInput::try_new(output, production, vec![]).unwrap(),
        run,
    )
}

fn emit(input: &mir::ConeMirInput, dependencies: &[Library]) -> Members {
    let prepared = crate::wasm::prepare(input, WASM32_GC, dependencies).unwrap();
    let plans = codegen::plan(prepared.abi_input()).unwrap();
    codegen::emit(&prepared.complete(plans).unwrap()).unwrap()
}

#[test]
fn imported_counter_is_linked_from_the_provider_and_keeps_its_type() {
    let (provider, get) = provider();
    let (consumer, run) = consumer(&provider, get);
    let get_id = body(&provider, get).into();
    let entry = entry(body(&consumer, run));
    let provider = emit(&provider, &[]);
    let interface = scoop_wire::encode(&provider.interface).unwrap();
    let code = scoop_wire::encode(&provider.code).unwrap();
    let library = Library {
        provider: provider.cone,
        target: provider.target,
        interface: scoop_wire::decode_canonical::<Interface>(&interface).unwrap(),
    };
    let client = emit(&consumer, std::slice::from_ref(&library));
    assert!(client.interface.imports.contains_key(&get_id));
    assert!(!client.code.functions.contains_key(&get_id));
    assert!(
        matches!(codegen::assemble(std::slice::from_ref(&client),entry),Err(codegen::Error::MissingFunction(id)) if id==get_id)
    );
    let loaded = Members {
        native_externals: Default::default(),
        cone: provider.cone,
        target: provider.target,
        interface: library.interface,
        code: scoop_wire::decode_canonical(&code).unwrap(),
    };
    assert_eq!(loaded, provider);
    let mut members = [loaded, client];
    let bytes = codegen::assemble(&members, entry).unwrap().module;
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    run_engines(&bytes, include_str!("counter.js"));
    members.reverse();
    assert_eq!(bytes, codegen::assemble(&members, entry).unwrap().module);
    let signature = &mut members[1]
        .interface
        .definitions
        .get_mut(&get_id)
        .unwrap()
        .callable
        .abi;
    signature.result.components = vec![MemberType::I32];
    assert!(
        matches!(codegen::assemble(&members,entry),Err(codegen::Error::ConflictingSignature(id)) if id==get_id)
    );
}

#[test]
fn imported_signature_and_effect_must_match_mir() {
    let (provider, get) = provider();
    let (consumer, _) = consumer(&provider, get);
    let key = body(&provider, get).into();
    let provider = emit(&provider, &[]);
    let mut library = Library {
        provider: provider.cone,
        target: provider.target,
        interface: provider.interface,
    };
    library
        .interface
        .definitions
        .get_mut(&key)
        .unwrap()
        .callable
        .effect = lir::GcEffect::NoGc;
    assert!(matches!(
        crate::wasm::prepare(&consumer, WASM32_GC, std::slice::from_ref(&library)),
        Err(LirLoweringError::ExternalCallableGcEffectMismatch { .. })
    ));
    let callable = &mut library
        .interface
        .definitions
        .get_mut(&key)
        .unwrap()
        .callable;
    callable.effect = lir::GcEffect::Managed;
    callable.abi.parameters.clear();
    assert!(matches!(
        crate::wasm::prepare(&consumer, WASM32_GC, &[library]),
        Err(LirLoweringError::ExternalCallableMismatch { .. })
    ));
}
