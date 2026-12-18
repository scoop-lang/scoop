use super::*;

mod arguments;
mod invoke;

pub(crate) enum RootArguments<'a> {
    Unused,
    NativePointers,
    Build(
        scoop_lir::ManagedCallDestination,
        &'a scoop_lir::ScoopAbiSignature,
    ),
}

pub(crate) struct RootMain<'a> {
    pub target: scoop_lir::LocalFunctionRef,
    pub signature: &'a scoop_lir::ScoopAbiSignature,
    pub arguments: RootArguments<'a>,
}

pub(super) fn root_gateway(
    producer: scoop_identity::ConeIdentity,
    main_body: scoop_identity::MainCallableBodyId,
    main: RootMain<'_>,
    failure_root: scoop_lir::GlobalId,
    signatures: &crate::abi::plans::Signatures,
) -> LoweredFunction {
    let callable_body = scoop_lir::CallableBodyIdentity::for_root_gateway(producer, main_body)
        .expect("a validated executable entry derives one root-gateway identity");
    gateway(
        callable_body,
        main,
        failure_root,
        signatures.plans.scoop(signatures.requests.root),
        RootResult::ExitCode,
    )
}

pub(super) fn native_app_gateway(
    producer: scoop_identity::ConeIdentity,
    app_init: scoop_identity::AppInitCallableBodyId,
    target: scoop_lir::LocalFunctionRef,
    signature: &scoop_lir::ScoopAbiSignature,
    failure_root: scoop_lir::GlobalId,
    signatures: &crate::abi::plans::Signatures,
) -> LoweredFunction {
    let identity = scoop_lir::CallableBodyIdentity::for_native_app_gateway(producer, app_init)
        .expect("a validated native-app entry derives one gateway identity");
    gateway(
        identity,
        RootMain {
            target,
            signature,
            arguments: RootArguments::NativePointers,
        },
        failure_root,
        signatures.plans.scoop(signatures.requests.native_app),
        RootResult::Initialization,
    )
}

enum RootResult {
    ExitCode,
    Initialization,
}

fn gateway(
    callable_body: scoop_lir::CallableBodyIdentity,
    main: RootMain<'_>,
    failure_root: scoop_lir::GlobalId,
    gateway_signature: &scoop_lir::ScoopAbiSignature,
    result: RootResult,
) -> LoweredFunction {
    let mut call_targets = scoop_lir::CallTargets::default();
    let mut pending_safepoints = PendingSafepointSites::default();

    let mut blocks = Arena::new();
    let entry = blocks.alloc(scoop_lir::BasicBlock {
        terminator_origin: Default::default(),
        name: "entry".to_string(),
        instructions: Default::default(),
        terminator: scoop_lir::Terminator::Unreachable,
    });
    let call_main = if matches!(
        main.arguments,
        RootArguments::Unused | RootArguments::NativePointers
    ) {
        entry
    } else {
        blocks.alloc(scoop_lir::BasicBlock {
            terminator_origin: Default::default(),
            name: "main".to_string(),
            instructions: Default::default(),
            terminator: scoop_lir::Terminator::Unreachable,
        })
    };
    let success = blocks.alloc(scoop_lir::BasicBlock {
        terminator_origin: Default::default(),
        name: "success".to_string(),
        instructions: Default::default(),
        terminator: scoop_lir::Terminator::Return {
            value: Some(scoop_lir::Value::IntegerConst(
                scoop_lir::LirIntegerConstant::Unsigned32(0),
            )),
        },
    });
    let unwind = blocks.alloc(scoop_lir::BasicBlock {
        terminator_origin: Default::default(),
        name: "failure".to_string(),
        instructions: Default::default(),
        terminator: scoop_lir::Terminator::Return {
            value: Some(scoop_lir::Value::IntegerConst(
                scoop_lir::LirIntegerConstant::Unsigned32(1),
            )),
        },
    });
    let mut temps = Arena::new();
    let args = arguments::build_arguments(
        &main,
        &mut blocks,
        &mut call_targets,
        &mut temps,
        &mut pending_safepoints,
        (entry, call_main, unwind),
    );
    let (invoke, exit_code) = invoke::invoke_main(
        main.target,
        main.signature,
        args,
        &mut call_targets,
        &mut temps,
        &mut pending_safepoints,
        (success, unwind),
    );
    blocks[call_main].terminator = scoop_lir::Terminator::Invoke { site: invoke };

    let exception_record = temps.alloc(scoop_lir::Temp {
        ty: scoop_lir::LirType::ExceptionRecord,
    });
    let raw_exception = temps.alloc(scoop_lir::Temp {
        ty: scoop_lir::RAW_PTR,
    });
    let managed_exception = temps.alloc(scoop_lir::Temp {
        ty: scoop_lir::MANAGED_PTR,
    });
    blocks[unwind].instructions.extend([
        scoop_lir::Instruction::LandingPad {
            record: exception_record,
            raw: raw_exception,
        },
        scoop_lir::Instruction::BeginCatch {
            out: managed_exception,
            raw: scoop_lir::Value::Temp(raw_exception),
        },
        scoop_lir::Instruction::GlobalStore {
            global: failure_root,
            value: scoop_lir::Value::Temp(managed_exception),
        },
        scoop_lir::Instruction::EndCatch,
    ]);

    if matches!(result, RootResult::ExitCode) {
        let scoop_lir::AbiReturn::Direct(result) = gateway_signature.result() else {
            unreachable!("root gateway returns an exit status")
        };
        blocks[success]
            .instructions
            .push(scoop_lir::Instruction::RawStore {
                pointer: scoop_lir::Value::Param(2),
                value: exit_code,
                pointee: scoop_lir::RawPointee::Native(result.value().bytes().clone()),
            });
    }
    LoweredFunction {
        function: scoop_lir::Function {
            debug_name: Default::default(),
            debug_variables: Vec::new(),
            debug_signature: Default::default(),
            debug_origin: Default::default(),
            execution: scoop_lir::NativeExecution {
                call_targets,
                callable_body,
                signature: gateway_signature.clone(),
                safepoints: scoop_lir::SafepointIdentities::default(),
            },
            gc_effect: scoop_lir::GcEffect::Managed,

            locals: Arena::new(),
            temps,
            blocks,
            entry,
        },
        loop_header_polls: Vec::new(),
        pending_safepoints,
    }
}
