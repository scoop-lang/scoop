use super::*;
use mir::{DataBorrowOperationKind as K, ExprKind as E, Type as M};

#[test]
fn nested_mutable_borrows_share_linear_storage_and_commit_partial_writes() {
    let mut b = Builder::new();
    let pair = b.strukt("Pair", &[("left", LONG), ("right", LONG)]);
    let ty = M::Struct(pair);
    let M::Class(array) = b.mutable_array("MutableArray<Pair>", ty.clone()) else {
        unreachable!()
    };
    let mut locals = Arena::new();
    let items = locals.alloc(local("items", M::Class(array)));
    let token = M::Ptr(Box::new(M::Unit));
    let pointer_ty = M::Ptr(Box::new(ty.clone()));
    let first = locals.alloc(local("first", token.clone()));
    let second = locals.alloc(local("second", token.clone()));
    let p = locals.alloc(local("p", pointer_ty.clone()));
    let q = locals.alloc(local("q", pointer_ty.clone()));
    let at = || long_expr(4999);
    let object = || local_expr(items, M::Class(array));
    let borrow = |ty, kind| {
        expr(
            ty,
            E::DataBorrow(mir::DataBorrowOperation {
                source: mir::BorrowDataSource::Array(array),
                kind,
                object: Box::new(object()),
            }),
        )
    };
    let enter = |slot| val_decl(slot, borrow(token.clone(), K::Begin));
    let data = |slot| val_decl(slot, borrow(pointer_ty.clone(), K::DataPointer));
    let leave = |slot| {
        expr_stmt(borrow(
            M::Unit,
            K::End {
                state: Box::new(local_expr(slot, token.clone())),
            },
        ))
    };
    let pair_value = |a, b| {
        expr(
            ty.clone(),
            E::StructInit {
                struct_id: pair,
                args: vec![long_expr(a), long_expr(b)],
            },
        )
    };
    let get = || {
        expr(
            ty.clone(),
            E::ArrayGet {
                array_type: array,
                array: Box::new(object()),
                index: Box::new(at()),
            },
        )
    };
    let part = |value, index| {
        expr(
            LONG,
            E::FieldAccess {
                receiver: Box::new(value),
                index,
            },
        )
    };
    let record = |at, value| expr_stmt(store(pointer(&LONG, at), None, value));
    let addr = |slot| local_expr(slot, pointer_ty.clone());
    let run = b.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![
            val_decl(
                items,
                expr(
                    M::Class(array),
                    E::ArrayAllocate {
                        array_type: array,
                        count: Box::new(long_expr(5000)),
                    },
                ),
            ),
            stmt(mir::StatementKind::ArraySet {
                array_type: array,
                array: object(),
                index: at(),
                field: None,
                value: pair_value(2, 3),
            }),
            enter(first),
            data(p),
            record(4096, part(load(addr(p), Some(at())), 1)),
            expr_stmt(store(addr(p), Some(at()), pair_value(40, 6))),
            record(4104, part(get(), 0)),
            enter(second),
            data(q),
            stmt(mir::StatementKind::ArraySet {
                array_type: array,
                array: object(),
                index: at(),
                field: Some(1),
                value: long_expr(42),
            }),
            record(4112, part(load(addr(q), Some(at())), 0)),
            leave(second),
            record(4120, part(load(addr(p), Some(at())), 1)),
            expr_stmt(store(addr(p), Some(at()), pair_value(5, 7))),
            leave(first),
            record(4128, part(get(), 1)),
        ],
    );
    returns(
        &mut b,
        run,
        mir::Expr::integer_conversion(
            mir::IntegerConversion::new(mir::IntegerKind::SIGNED_64, mir::IntegerKind::SIGNED_32),
            part(get(), 0),
        ),
    );
    run_engines(
        &compile(b, run),
        r#"
        const {scoop_main,memory}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        const before=memory.buffer.byteLength;
        let after;
        for(let i=0;i<3;i++){
            if(scoop_main()!==5||String(new BigInt64Array(memory.buffer,4096,5))!=="3,40,40,42,7")throw Error("alias");
            if(i===0) {
                after=memory.buffer.byteLength;
                if(after<=before||after>before+2*65536)throw Error("scratch growth");
            } else if(memory.buffer.byteLength!==after)throw Error("scratch lifetime");
        }
    "#,
    );
}
