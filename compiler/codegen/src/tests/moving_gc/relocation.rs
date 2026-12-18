use super::*;

#[test]
fn managed_live_plan_produces_as1_relocation() {
    let leaves =
        scoop_lir::ManagedLeafPaths::new(vec![scoop_lir::ManagedLeafPath { byte_offset: 0 }])
            .unwrap();
    let live = scoop_lir::StatepointLiveSet::new(vec![scoop_lir::StatepointLiveValue {
        restore: true,
        source: scoop_lir::CallerRootSource::Param(0),
        leaves,
    }])
    .unwrap();
    let mut targets = CallTargets::default();
    let signature = targets.void_signatures.alloc(VoidCallSignature::new(
        Vec::new(),
        scoop_lir::CallingConvention::Cdecl,
    ));
    let target = targets.managed_targets.void.alloc(scoop_lir::CallTarget {
        destination: scoop_lir::ManagedCallDestination::runtime(
            scoop_lir::ManagedRuntimeFunction::Safepoint,
        ),
        signature,
    });
    let mut blocks = Arena::default();
    let entry = blocks.alloc(BasicBlock {
        terminator_origin: Default::default(),
        name: "entry".to_string(),
        instructions: vec![Instruction::Call {
            site: CallSite::Managed(scoop_lir::ManagedCallSite {
                call: TypedCall::Void {
                    target,
                    args: Vec::new(),
                },
                safepoint: test_safepoint(1),
                live,
            }),
        }]
        .into(),
        terminator: Terminator::Return {
            value: Some(Value::Param(0)),
        },
    });
    let module = Module {
        target: scoop_lir::NativeModule {
            release_hooks: Default::default(),
            globals: Arena::default(),
            initialization_units: Arena::default(),
            structs: scoop_lir::StructDefs::default(),
            enums: scoop_lir::EnumDefs::default(),
            extern_functions: Default::default(),
            native_globals: Arena::default(),
            native_global_bridges: Default::default(),
            callback_bridges: Arena::default(),
            foreign_callback_families: Arena::default(),
            foreign_callback_bridges: Arena::default(),
            output: scoop_lir::LirOutput::Executable {
                entry: managed_function_ref(0),
            },
            meta: string_metadata(),
        },
        cone: scoop_identity::ConeIdentity::SINGLE_FILE,
        functions: vec![Function {
            debug_name: Default::default(),
            debug_variables: Vec::new(),
            debug_signature: Default::default(),
            debug_origin: Default::default(),
            execution: scoop_lir::NativeExecution {
                call_targets: targets,
                callable_body: callable_body("scoop.live_root"),
                signature: plain_scoop_signature(vec![MANAGED_PTR], MANAGED_PTR),
                safepoints: test_safepoints("scoop.live_root", &blocks, entry),
            },
            gc_effect: GcEffect::Managed,
            locals: Arena::default(),
            temps: Arena::default(),
            blocks,
            entry,
        }],
    };
    let ir = rewritten_ir_of(&module);
    assert!(
        ir.contains("ptr addrspace(1)"),
        "managed AS1 is absent:\n{ir}"
    );
    assert!(
        ir.contains("@llvm.experimental.gc.relocate"),
        "relocation is absent:\n{ir}"
    );
}

#[test]
fn managed_invoke_uses_stack_root_table_on_normal_and_exceptional_edges() {
    let mut callee_blocks = Arena::default();
    let callee_entry = callee_blocks.alloc(BasicBlock {
        terminator_origin: Default::default(),
        name: "entry".to_string(),
        instructions: Vec::new().into(),
        terminator: Terminator::Return {
            value: Some(Value::Param(0)),
        },
    });
    let callee = Function {
        debug_name: Default::default(),
        debug_variables: Vec::new(),
        debug_signature: Default::default(),
        debug_origin: Default::default(),
        execution: scoop_lir::NativeExecution {
            call_targets: CallTargets::default(),
            callable_body: callable_body_at(file!(), line!()),
            signature: plain_scoop_signature(vec![MANAGED_PTR], MANAGED_PTR),
            safepoints: scoop_lir::SafepointIdentities::default(),
        },
        gc_effect: GcEffect::Managed,
        locals: Arena::default(),
        temps: Arena::default(),
        blocks: callee_blocks,
        entry: callee_entry,
    };

    let mut temps = Arena::default();
    let result = temps.alloc(Temp { ty: MANAGED_PTR });
    let record = temps.alloc(Temp {
        ty: LirType::ExceptionRecord,
    });
    let raw = temps.alloc(Temp { ty: RAW_PTR });
    let caught = temps.alloc(Temp { ty: MANAGED_PTR });
    let mut targets = CallTargets::default();
    let signature = targets.direct_signatures.alloc(DirectCallSignature::new(
        plain_scoop_signature(vec![MANAGED_PTR], MANAGED_PTR)
            .arguments()
            .to_vec(),
        abi_value_with_layout(MANAGED_PTR, 8, 8, RefScan::References(vec![0])),
        scoop_lir::CallingConvention::Cdecl,
    ));
    let target = targets.managed_targets.direct.alloc(scoop_lir::CallTarget {
        destination: managed_local(0),
        signature,
    });
    let mut blocks = Arena::default();
    let placeholder = |blocks: &mut Arena<BasicBlock>, name: &str| {
        blocks.alloc(BasicBlock {
            terminator_origin: Default::default(),
            name: name.to_string(),
            instructions: Vec::new().into(),
            terminator: Terminator::Unreachable,
        })
    };
    let entry = placeholder(&mut blocks, "entry");
    let normal = placeholder(&mut blocks, "normal");
    let unwind = placeholder(&mut blocks, "unwind");
    blocks[entry] = BasicBlock {
        terminator_origin: Default::default(),
        name: "entry".to_string(),
        instructions: vec![].into(),
        terminator: Terminator::Invoke {
            site: scoop_lir::InvokeSite::Managed(scoop_lir::ManagedInvokeSite {
                call: TypedCall::Direct {
                    target,
                    out: result,
                    args: vec![scoop_lir::AbiCallArgument::Direct(Value::Param(0))],
                },
                safepoint: test_safepoint(1),
                roots: scoop_lir::ExceptionalRootSet::new(vec![scoop_lir::ExceptionalRoot {
                    root: scoop_lir::CallerRoot {
                        source: scoop_lir::CallerRootSource::Param(0),
                        scan: scoop_lir::NonEmptyRefScan::new(RefScan::References(vec![0]))
                            .unwrap(),
                    },
                    normal_live: true,
                    unwind_live: true,
                }]),
                normal,
                unwind,
            }),
        },
    };
    blocks[normal] = BasicBlock {
        terminator_origin: Default::default(),
        name: "normal".to_string(),
        instructions: Vec::new().into(),
        terminator: Terminator::Return {
            value: Some(Value::Param(0)),
        },
    };
    blocks[unwind] = BasicBlock {
        terminator_origin: Default::default(),
        name: "unwind".to_string(),
        instructions: vec![
            Instruction::LandingPad { record, raw },
            Instruction::BeginCatch {
                out: caught,
                raw: Value::Temp(raw),
            },
            Instruction::EndCatch,
        ]
        .into(),
        terminator: Terminator::Return {
            value: Some(Value::Param(0)),
        },
    };
    let caller = Function {
        debug_name: Default::default(),
        debug_variables: Vec::new(),
        debug_signature: Default::default(),
        debug_origin: Default::default(),
        execution: scoop_lir::NativeExecution {
            call_targets: targets,
            callable_body: callable_body("scoop.invoke_caller"),
            signature: plain_scoop_signature(vec![MANAGED_PTR], MANAGED_PTR),
            safepoints: test_safepoints("scoop.invoke_caller", &blocks, entry),
        },
        gc_effect: GcEffect::Managed,
        locals: Arena::default(),
        temps,
        blocks,
        entry,
    };
    let module = Module {
        target: scoop_lir::NativeModule {
            release_hooks: Default::default(),
            globals: Arena::default(),
            initialization_units: Arena::default(),
            structs: scoop_lir::StructDefs::default(),
            enums: scoop_lir::EnumDefs::default(),
            extern_functions: Default::default(),
            native_globals: Arena::default(),
            native_global_bridges: Default::default(),
            callback_bridges: Arena::default(),
            foreign_callback_families: Arena::default(),
            foreign_callback_bridges: Arena::default(),
            output: scoop_lir::LirOutput::Executable {
                entry: managed_function_ref(1),
            },
            meta: string_metadata(),
        },
        cone: scoop_identity::ConeIdentity::SINGLE_FILE,
        functions: vec![callee, caller],
    };

    let ir = rewritten_ir_of(&module);
    assert!(
        ir.contains("invoke token") && ir.contains("i64 1"),
        "managed invoke is not an explicit statepoint:\n{ir}"
    );
    assert!(
        !ir.contains("\"gc-live\"") && !ir.contains("@llvm.experimental.gc.relocate"),
        "managed invoke must not rely on exceptional relocation:\n{ir}"
    );
    assert!(
        ir.contains("\"deopt\"(ptr %invoke_root_table)")
            && !ir.contains("@scoop_rt_push_compiler_roots")
            && !ir.contains("@scoop_rt_pop_compiler_roots")
            && !ir.contains("@scoop_rt_pop_top_compiler_roots"),
        "invoke must expose its stack table without runtime root-chain operations:\n{ir}"
    );

    let assert_reload_restore = |body: &str, edge: &str| {
        let reload = body
            .find("load volatile ptr addrspace(1), ptr %managed_root_storage")
            .unwrap_or_else(|| panic!("{edge} edge does not reload its root storage:\n{body}"));
        let restore = body
            .find("store volatile ptr addrspace(1) %published_root_reload")
            .unwrap_or_else(|| panic!("{edge} edge does not restore its reloaded root:\n{body}"));
        assert!(
            reload < restore,
            "{edge} edge must use the reloaded value:\n{body}"
        );
    };

    let normal_cleanup = ir
        .split_once("invoke.normal.cleanup.0:")
        .expect("managed invoke has a normal cleanup block")
        .1;
    assert_reload_restore(normal_cleanup, "normal");

    let unwind_cleanup = ir
        .split_once("unwind:")
        .expect("managed invoke has an unwind landing block")
        .1
        .split_once("invoke.normal.cleanup.0:")
        .expect("unwind landing block precedes the normal cleanup block")
        .0;
    assert_reload_restore(unwind_cleanup, "unwind");
}
