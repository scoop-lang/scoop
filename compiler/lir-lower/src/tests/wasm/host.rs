use super::*;
use mir::Type as M;

#[test]
fn module_imports_only_the_required_host_calls_and_exchanges_byte_ranges() {
    let mut b = Builder::new();
    let u8_ty = M::Integer(mir::IntegerKind::UNSIGNED_8);
    let size_ty = M::Integer(mir::IntegerKind::UNSIGNED_32);
    let ptr = M::Ptr(Box::new(u8_ty.clone()));
    let size = b.managed_scoop_extern("size", "scoop_host_arg_size", vec![INT], size_ty.clone());
    let read = b.managed_scoop_extern(
        "read",
        "scoop_host_arg_read",
        vec![INT, ptr.clone(), size_ty.clone()],
        M::Unit,
    );
    let write = b.managed_scoop_extern(
        "write",
        "scoop_host_write",
        vec![INT, ptr, size_ty.clone()],
        M::Unit,
    );
    let flush = b.managed_scoop_extern("flush", "scoop_host_flush", vec![INT], M::Unit);
    let count = b.managed_scoop_extern("count", "scoop_host_arg_count", vec![], INT);
    let call = |id, args| mir::Call {
        target: mir::CallTarget::Direct(mir::Callee::Extern(id)),
        args,
        profile: None,
    };
    let mut locals = Arena::new();
    let n = locals.alloc(local("size", size_ty.clone()));
    let result = locals.alloc(local("count", INT));
    let range = || {
        vec![
            int_expr(1),
            pointer(&u8_ty, 4096),
            local_expr(n, size_ty.clone()),
        ]
    };
    let run = b.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![
            call_value(n, call(size, vec![int_expr(1)])),
            call_stmt(call(read, range())),
            call_stmt(call(write, range())),
            call_stmt(call(flush, vec![int_expr(1)])),
            call_value(result, call(count, vec![])),
        ],
    );
    returns(&mut b, run, local_expr(result, INT));
    run_engines(
        &compile(b, run),
        r#"
        let output=[],events=[];
        const input=[228,184,173,0,65];
        const {memory,scoop_main}=new WebAssembly.Instance(new WebAssembly.Module(bytes),{scoop_host:{
            arg_size(i){return i===1 ? input.length : 0;},
            arg_read(i,p,n){if(i!==1||n!==input.length)throw Error("input");new Uint8Array(memory.buffer,p,n).set(input);},
            write(i,p,n){events.push(i);output.push(...new Uint8Array(memory.buffer,p,n));},
            flush(i){events.push(i);},arg_count(){return 2;}
        }}).exports;
        if(scoop_main()!==2||events.join()!=="1,1,1,2"||String(input)!==String(output))throw Error("host ABI");
    "#,
    );
}

#[test]
fn returning_from_exit_is_a_host_contract_failure() {
    let mut b = Builder::new();
    let nothing = b.class("Nothing", None, &[], vec![], vec![]);
    b.classes[nothing].representation =
        mir::ClassRepresentation::Intrinsic(mir::IntrinsicClassRepresentation::Nothing);
    let ty = M::Class(nothing);
    let exit = b.managed_scoop_extern("exit", "scoop_host_exit", vec![INT], ty.clone());
    let mut locals = Arena::new();
    let dest = locals.alloc(local("never", ty));
    let run = b.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![call_value(
            dest,
            mir::Call {
                target: mir::CallTarget::Direct(mir::Callee::Extern(exit)),
                args: vec![int_expr(42)],
                profile: None,
            },
        )],
    );
    returns(&mut b, run, int_expr(0));
    run_engines(
        &compile(b, run),
        r#"
        const m=new WebAssembly.Module(bytes);
        let status;
        const {scoop_main}=new WebAssembly.Instance(m,{scoop_host:{exit(code){status=code;}}}).exports;
        try{scoop_main();throw Error("exit returned");}catch(error){if(!(error instanceof WebAssembly.RuntimeError)||status!==42)throw error;}
    "#,
    );
}
