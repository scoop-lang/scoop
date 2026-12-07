//! Portable HIR bodies can name a direct property getter even when a local
//! body has already inlined that same field read.
use super::{inline, is_local, mir};
use crate::optimization::{flow, simplify};

pub(super) fn prepare(
    module: &mir::Module,
    inliner: &inline::Session,
    callee: mir::Callee,
    types: flow::ModuleTypes,
) -> Option<mir::Function> {
    let mut function = inliner.reader_template(module, callee)?.clone();
    if matches!(callee, mir::Callee::External(_)) {
        function.body = simplify::body_with_copies(module, &function, types);
        for (_, block) in function.body.blocks.iter_mut() {
            for statement in &mut block.statements {
                let mir::StatementKind::Call(mir::CallEffect::Value { destination, call }) =
                    &statement.kind
                else {
                    continue;
                };
                let mir::CallTarget::Direct(target) = call.target else {
                    continue;
                };
                let [object] = &call.args[..] else { continue };
                if !function
                    .params
                    .iter()
                    .any(|param| is_local(object, param.local))
                {
                    continue;
                }
                let Some(getter) = inliner.reader_template(module, target) else {
                    continue;
                };
                let [param] = &getter.params[..] else {
                    continue;
                };
                let entry = &getter.body.blocks[getter.body.entry];
                if !entry.statements.is_empty() || !getter.body.loop_header_polls.is_empty() {
                    continue;
                }
                let mir::Terminator::Return { value } = &entry.terminator else {
                    continue;
                };
                let mir::ExprKind::FieldAccess { receiver, index } = &value.kind else {
                    continue;
                };
                if param.ty == object.ty && is_local(receiver, param.local) {
                    statement.kind = mir::StatementKind::ValDecl {
                        local: *destination,
                        init: mir::Expr::new(
                            value.ty.clone(),
                            mir::ExprKind::FieldAccess {
                                receiver: Box::new(object.clone()),
                                index: *index,
                            },
                        )
                        .with_debug_origin(statement.debug_origin.clone()),
                    };
                }
            }
        }
    }
    Some(function)
}
