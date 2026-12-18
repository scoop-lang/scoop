use super::*;
use lir::wasm::{Component, Fragment, MemberType};
use scoop_codegen_wasm as codegen;

fn returns(builder: &mut Builder, id: mir::FunctionId, value: mir::Expr) {
    let body = &mut builder.functions[id].body;
    body.blocks[body.entry].terminator = mir::Terminator::Return { value };
}

/// Use two mutable inputs so constant folding cannot hide incorrect addressing.
/// This is a library with a selected i32 test entry, independent of the
/// language's Unit-returning application gateway.
fn counter() -> (mir::ConeMirInput, mir::FunctionId) {
    let mut builder = Builder::new();
    let class = builder.class("Counter", None, &[("count", LONG)], vec![], vec![]);
    let object_ty = mir::Type::Class(class);
    let get = read_count(&mut builder, object_ty);
    let run = run_counter(&mut builder, class, user_call(get));
    (seal_strong_input(builder.finish(run)), run)
}

fn read_count(builder: &mut Builder, object_ty: mir::Type) -> mir::FunctionId {
    let mut locals = Arena::new();
    let arg = locals.alloc(local("counter", object_ty.clone()));
    let get = builder.user_fn_full(
        "readCount",
        vec![mir::Param {
            name: "counter".into(),
            ty: object_ty.clone(),
            local: arg,
        }],
        LONG,
        locals,
        vec![],
    );
    returns(
        builder,
        get,
        expr(
            LONG,
            mir::ExprKind::FieldAccess {
                receiver: Box::new(local_expr(arg, object_ty.clone())),
                index: 0,
            },
        ),
    );
    get
}

fn run_counter(builder: &mut Builder, class: mir::ClassId, mut call: mir::Call) -> mir::FunctionId {
    let object_ty = mir::Type::Class(class);
    let mut locals = Arena::new();
    let ptr_ty = mir::Type::Ptr(Box::new(LONG));
    let object = locals.alloc(local("counter", object_ty.clone()));
    let slot = locals.alloc(var("slot", LONG));
    let address = locals.alloc(local("p", ptr_ty.clone()));
    let count = locals.alloc(local("count", LONG));
    let p = || local_expr(address, ptr_ty.clone());
    let read_input = |at| load(pointer(&LONG, at), None);
    call.args.push(local_expr(object, object_ty.clone()));
    let run = builder.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![
            val_decl(
                object,
                expr(
                    object_ty.clone(),
                    mir::ExprKind::ClassAlloc { class_id: class },
                ),
            ),
            stmt(mir::StatementKind::FieldSet {
                object: local_expr(object, object_ty),
                index: 0,
                value: read_input(4096),
            }),
            val_decl(slot, long_expr(0)),
            val_decl(
                address,
                expr(
                    ptr_ty.clone(),
                    mir::ExprKind::AddressOf {
                        purpose: mir::LocalAddressUse::Observable,
                        local: slot,
                        pointee: Box::new(LONG),
                    },
                ),
            ),
            expr_stmt(store(p(), None, read_input(4104))),
            call_value(count, call),
        ],
    );
    let total = integer_binary_expr(
        mir::IntegerKind::SIGNED_64,
        mir::IntegerBinaryOperator::Add,
        local_expr(count, LONG),
        load(p(), None),
    );
    returns(
        builder,
        run,
        mir::Expr::integer_conversion(
            mir::IntegerConversion::new(mir::IntegerKind::SIGNED_64, mir::IntegerKind::SIGNED_32),
            total,
        ),
    );
    run
}

mod arrays;
mod atomics;
mod borrow;
mod context;
mod exceptions;
mod globals;
mod host;
mod imports;
mod loops;
mod numeric;
mod strings;
mod values;

fn entry(body: scoop_identity::PersistentCallableBodyId) -> lir::wasm::Entry<lir::wasm::BodyRef> {
    lir::wasm::Entry {
        main: body.into(),
        arguments: None,
    }
}

fn compile(builder: Builder, run: mir::FunctionId) -> Vec<u8> {
    compile_module(builder.finish(run), run)
}
fn compile_module(module: mir::Module, run: mir::FunctionId) -> Vec<u8> {
    let input = seal_strong_input(module);
    let members = codegen::emit(&lower_wasm(&input)).unwrap();
    let bytes = codegen::assemble(&[members], entry(body(&input, run)))
        .unwrap()
        .module;
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    bytes
}

fn lower_wasm(input: &mir::ConeMirInput) -> lir::ConeLirOutput<lir::wasm::ModuleInfo> {
    let prepared = crate::wasm::prepare(input, scoop_target_data::WASM32_GC, &[]).unwrap();
    let plans = codegen::plan(prepared.abi_input()).unwrap();
    prepared.complete(plans).unwrap()
}

#[test]
fn typed_counter_uses_engine_fields_and_a_linear_alias() {
    let (input, run) = counter();
    let output = lower_wasm(&input);
    let module = output.module();
    let id = body(&input, run);
    let entry = module
        .functions
        .iter()
        .find(|f| f.execution.body == id)
        .unwrap();
    let entry_id = entry.execution.body;
    assert_eq!(
        entry.execution.signature.result.components,
        [Component::I32]
    );
    assert_eq!(entry.execution.frame_size, 16);
    let members = codegen::emit(&output).unwrap();
    let root = &members.code.functions[&entry_id.into()];
    assert!(
        root.code
            .iter()
            .any(|part| matches!(part, Fragment::StructSet(_, 0)))
    );
    let callee = root
        .code
        .iter()
        .find_map(|part| {
            if let Fragment::Call(id) = part {
                Some(*id)
            } else {
                None
            }
        })
        .unwrap();
    let get = &members.code.functions[&callee];
    assert!(
        matches!(members.interface.definitions[&callee].callable.abi.parameters[0].components.as_slice(),[MemberType::Ref(r)] if !r.nullable)
    );
    assert_eq!(
        members.interface.definitions[&callee]
            .callable
            .abi
            .result
            .components,
        [MemberType::I64]
    );
    assert!(
        get.code
            .iter()
            .any(|part| matches!(part, Fragment::StructGet(_, 0)))
    );
    let bytes = codegen::assemble(&[members], self::entry(entry_id))
        .unwrap()
        .module;
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    let mut saw_load = false;
    let mut saw_store = false;
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        match payload.unwrap() {
            wasmparser::Payload::ImportSection(_) => {
                panic!("the module must not depend on a native GC")
            }
            wasmparser::Payload::CodeSectionEntry(body) => {
                for op in body.get_operators_reader().unwrap() {
                    match op.unwrap() {
                        wasmparser::Operator::I64Load { .. } => saw_load = true,
                        wasmparser::Operator::I64Store { .. } => saw_store = true,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    assert!(saw_load && saw_store);
    run_engines(&bytes, include_str!("wasm/counter.js"));
    let native = lower_test_input(&input).unwrap();
    assert!(
        native
            .module()
            .functions
            .iter()
            .any(|f| f.execution.callable_body.id() == entry_id)
    );
}

#[path = "../../../../tests/support/wasm_engines.rs"]
mod wasm_engines;
use wasm_engines::run_engines;

fn body(
    input: &mir::ConeMirInput,
    id: mir::FunctionId,
) -> scoop_identity::PersistentCallableBodyId {
    let subject = input
        .module()
        .meta
        .source_callable_materializations
        .get(id)
        .unwrap()
        .signature_record()
        .subject();
    scoop_identity::PersistentCallableBodyId::from_key(
        &crate::lowering::definition_owner(subject).body_key(),
    )
    .unwrap()
}

#[test]
fn physical_signature_limits_count_components_and_ignore_zero_sized_values() {
    use lir::wasm::{CallRequest, PlanningInput};
    let mut input = PlanningInput {
        target: scoop_target_data::WASM32_GC,
        values: Arena::new(),
        requests: Arena::new(),
    };
    let mut tuple = |n| {
        let shape = lir::ValueShape::Scalar(lir::ScalarRepresentationKindV1::Integer(
            lir::IntegerKind::SIGNED_32,
        ));
        input.values.alloc(lir::AbiPlanningValue {
            shape: lir::ValueShape::Tuple(vec![shape; n]),
            storage: lir::LirType::Aggregate(vec![lir::LirType::I32; n]),
        })
    };
    let empty = tuple(0);
    let full = tuple(1000);
    let over = tuple(1001);
    let id = input.requests.alloc(CallRequest::Scoop {
        name: "boundary".into(),
        parameters: vec![empty, full],
        result: full,
    });
    let plans = codegen::plan(&input).unwrap();
    assert!(plans[id].abi().parameters[0].components.is_empty());
    assert_eq!(plans[id].abi().parameters[1].components.len(), 1000);
    assert_eq!(plans[id].abi().result.components.len(), 1000);
    let CallRequest::Scoop { result, .. } = &mut input.requests[id] else {
        unreachable!()
    };
    *result = over;
    assert_eq!(
        codegen::plan(&input).unwrap_err(),
        codegen::Error::SignatureLimit {
            name: "boundary".into(),
            vector: "results",
            actual: 1001,
            limit: 1000,
        }
    );
}

#[test]
fn memory64_and_table32_stay_distinct_in_source_calls_columns_and_byte_storage() {
    use lir::wasm::{
        CallRequest, Column, Component, GcTargetProfile, LinearLayout, PlanningInput, columns,
    };
    const DATA: lir::TargetDataLayout = lir::TargetDataLayout {
        data_pointer: lir::PointerRepresentation::new(
            lir::ScalarLayout::new(8, 8),
            lir::PointerNullEncoding::AllZeroBits,
            lir::InternalPointerCarrier::BitPreservingU64,
        ),
        ..*scoop_target_data::WASM32_GC.layout
    };
    const TARGET: GcTargetProfile = GcTargetProfile {
        layout: &DATA,
        ..*scoop_target_data::WASM32_GC
    };
    let source = lir::CompilationTarget::WasmGc(&TARGET).source_target();
    assert_eq!(source.maximum_address, u64::MAX);
    assert_eq!(source.platform, scoop_identity::SourcePlatform::WasmGc);
    let mut input = PlanningInput {
        target: &TARGET,
        values: Arena::new(),
        requests: Arena::new(),
    };
    let storage = lir::LirType::Aggregate(vec![lir::RAW_PTR, lir::CODE_PTR]);
    let fields = LinearLayout::project(&DATA, &storage)
        .unwrap()
        .unwrap()
        .fields;
    assert_eq!((fields[0].offset, fields[0].width), (0, 8));
    assert_eq!((fields[1].offset, fields[1].width), (8, 4));
    let components = [Component::I64, Component::I32];
    assert_eq!(
        columns(&DATA, &storage).unwrap(),
        components.map(Column::Value)
    );
    assert_eq!(
        fields.iter().map(|f| f.kind).collect::<Vec<_>>(),
        components.map(Column::Value)
    );
    let id = input.values.alloc(lir::AbiPlanningValue {
        shape: lir::ValueShape::Physical(storage.clone()),
        storage,
    });
    let call = input.requests.alloc(CallRequest::Scoop {
        name: "pair".into(),
        parameters: vec![id],
        result: id,
    });
    let plans = codegen::plan(&input).unwrap();
    assert_eq!(plans[call].abi().parameters[0].components, components);
    assert_eq!(plans[call].abi().result.components, components);
}
