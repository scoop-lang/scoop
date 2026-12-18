use super::*;
use mir::{ContextOperation as C, ContextStorageRole as Role, ExprKind as E, Type as M};
#[test]
fn fork_retains_the_snapshot_and_leave_restores_the_previous_task() {
    let storage = |role| mir::ContextStorageType::new(ConeIdentity::SINGLE_FILE, role);
    let ty = |role| M::Context(storage(role));
    let ctx = |result, op| expr(result, E::Context(op));
    let key = mir::ContextKey(storage(Role::Binding).exact_record().id());
    let mut b = Builder::new();
    let item = b.class("Item", None, &[], vec![], vec![]);
    let mut locals = Arena::new();
    let value = locals.alloc(local("x", M::Any));
    let passthrough = b.user_fn_body(
        "keep",
        vec![param("x", M::Any, value)],
        M::Any,
        returning_body(locals, local_expr(value, M::Any)),
    );
    let mut locals = Arena::new();
    let first = locals.alloc(local("first", M::Any));
    let second = locals.alloc(local("second", M::Any));
    let outer = locals.alloc(local("outer", ty(Role::Mark)));
    let inner = locals.alloc(local("inner", ty(Role::Mark)));
    let guard = locals.alloc(local("guard", ty(Role::SwitchGuard)));
    let fork = locals.alloc(local("fork", ty(Role::Task)));
    let any = |id| local_expr(id, M::Any);
    let create = |id| {
        let mut call = user_call(passthrough);
        call.args.push(expr(
            M::Any,
            E::Retype {
                ty: Box::new(M::Any),
                operand: Box::new(expr(M::Class(item), E::ClassAlloc { class_id: item })),
            },
        ));
        call_value(id, call)
    };
    let push = |x| {
        ctx(
            ty(Role::Mark),
            C::Push {
                key,
                value: Box::new(any(x)),
            },
        )
    };
    let restore = |mark| {
        expr_stmt(ctx(
            M::Unit,
            C::Restore {
                mark: Box::new(local_expr(mark, ty(Role::Mark))),
            },
        ))
    };
    let lookup = || ctx(ty(Role::Binding), C::TryGet { key });
    let same = |at, binding, expected| {
        let value = ctx(
            M::Any,
            C::UnwrapBinding {
                binding: Box::new(binding),
            },
        );
        let check = expr(
            M::Boolean,
            E::Binary {
                op: mir::BinOp::RefEq,
                lhs: Box::new(value),
                rhs: Box::new(any(expected)),
            },
        );
        expr_stmt(store(pointer(&M::Boolean, at), None, check))
    };
    let run = b.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![
            create(first),
            create(second),
            val_decl(outer, push(first)),
            val_decl(
                fork,
                ctx(
                    ty(Role::Task),
                    C::Fork {
                        root: Box::new(ctx(ty(Role::Node), C::Snapshot)),
                        execution: Some(Box::new(any(second))),
                    },
                ),
            ),
            val_decl(inner, push(second)),
            val_decl(
                guard,
                ctx(
                    ty(Role::SwitchGuard),
                    C::Enter {
                        task: Box::new(local_expr(fork, ty(Role::Task))),
                    },
                ),
            ),
            same(4096, lookup(), first),
            same(4097, ctx(ty(Role::Binding), C::CurrentExecution), second),
            expr_stmt(ctx(
                M::Unit,
                C::Leave {
                    guard: Box::new(local_expr(guard, ty(Role::SwitchGuard))),
                },
            )),
            same(4098, lookup(), second),
            restore(inner),
            restore(outer),
            expr_stmt(store(
                pointer(&M::Boolean, 4099),
                None,
                ctx(
                    M::Boolean,
                    C::IsPresent {
                        binding: Box::new(lookup()),
                    },
                ),
            )),
        ],
    );
    returns(&mut b, run, load(pointer(&INT, 4096), None));
    let mut module = b.finish(run);
    crate::tests::task_context::retain_context_metadata(&mut module, Role::ALL.map(storage));
    run_engines(
        &compile_module(module, run),
        r#"
        let {scoop_main}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        if(scoop_main()!==0x010101||scoop_main()!==0x010101)throw Error("context mismatch");
    "#,
    );
}
