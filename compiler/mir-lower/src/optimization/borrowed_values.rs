//! Lend an existing private, reference-free aggregate slot to a visible reader.
use super::{allocation, inline, mir, private_calls, statement_call_mut};
use crate::local_values::LocalValueRegistry;
use scoop_identity::{CallableMaterialization, ExactTypeKey};
use std::collections::{BTreeMap, HashMap, HashSet};

struct Site {
    caller: mir::FunctionId,
    block: mir::BlockId,
    statement: usize,
    source: mir::LocalId,
}

// A lower bound above four 64-bit words also excludes register HFAs on ARM64.
// Declared field sizes suffice, irrespective of native field order and padding.
fn payload_bytes(
    module: &mir::Module,
    ty: &mir::Type,
    sizes: &mut BTreeMap<mir::Type, Option<usize>>,
) -> Option<usize> {
    use mir::{IntrinsicStructRepresentation as I, StructRepresentation as S, Type as T};
    if let Some(size) = sizes.get(ty) {
        return *size;
    }
    let size = match ty {
        T::Boolean => Some(1),
        T::Integer(k) => Some(k.width().bytes() as usize),
        T::Ptr(_) | T::FunPtr(_) | T::GcLeafFunPtr(_) => Some(8),
        T::Unit => Some(0),
        T::Tuple(fields) => fields.iter().try_fold(0usize, |n, ty| {
            Some(n.saturating_add(payload_bytes(module, ty, sizes)?))
        }),
        T::Struct(id) if module.structs[*id].gc_free => match &module.structs[*id].representation {
            S::Declared(s) => s.fields.iter().try_fold(0usize, |n, f| {
                Some(n.saturating_add(payload_bytes(module, &f.ty, sizes)?))
            }),
            S::Intrinsic(I::Float(mir::FloatKind::F32) | I::Char) => Some(4),
            S::Intrinsic(I::Float(mir::FloatKind::F64)) => Some(8),
            _ => None,
        },
        _ => None,
    };
    sizes.insert(ty.clone(), size);
    size
}

fn parameter(function: &mir::Function, position: usize) -> bool {
    let local = function.params[position].local;
    let mut read = false;
    let mut exposed = false;
    for (_, block) in function.body.blocks.iter() {
        if block
            .statements
            .iter()
            .any(|s| allocation::defined_local(s) == Some(local))
        {
            return false;
        }
        mir::visit_block_exprs(block, &mut |e| match e.kind {
            mir::ExprKind::Local(id) if id == local => read = true,
            mir::ExprKind::AddressOf {
                local: id,
                purpose: mir::LocalAddressUse::ReadOnlyArgument,
                ..
            } if id == local => read = true,
            mir::ExprKind::AddressOf { local: id, .. } if id == local => exposed = true,
            _ => {}
        });
    }
    read && !exposed
}

pub(super) fn run(
    module: &mut mir::Module,
    inliner: &mut inline::Session,
    registry: &mut LocalValueRegistry,
) {
    let mut sizes = BTreeMap::new();
    let mut readers = HashMap::new();
    let mut sites: BTreeMap<(CallableMaterialization, usize), Vec<Site>> = BTreeMap::new();
    for (caller, function) in module.functions.iter() {
        if !matches!(
            module.meta.callable_signature_subject(caller),
            Some(mir::CallableSignatureSubject::Strong(_))
        ) {
            continue;
        }
        let mut pending = Vec::new();
        for (block, body) in function.body.blocks.iter() {
            for (statement, s) in body.statements.iter().enumerate() {
                let mir::StatementKind::Call(effect) = &s.kind else {
                    continue;
                };
                let call = super::call(effect);
                let mir::CallTarget::Direct(callee) = call.target else {
                    continue;
                };
                for (position, arg) in call.args.iter().enumerate() {
                    let mir::ExprKind::Local(source) = arg.kind else {
                        continue;
                    };
                    if !matches!(arg.ty, mir::Type::Struct(_) | mir::Type::Tuple(_))
                        || !payload_bytes(module, &arg.ty, &mut sizes).is_some_and(|n| n > 32)
                    {
                        continue;
                    }
                    let Some(owner) = private_calls::source(module, callee) else {
                        continue;
                    };
                    let candidate = readers.entry((owner, position)).or_insert_with(|| {
                        let body = inliner.reader_template(module, callee)?;
                        (body.params.get(position)?.ty == arg.ty && parameter(body, position))
                            .then_some(callee)
                    });
                    if candidate.is_some() {
                        pending.push((
                            (owner, position),
                            Site {
                                caller,
                                block,
                                statement,
                                source,
                            },
                        ));
                        break;
                    }
                }
            }
        }
        if pending.is_empty() {
            continue;
        }
        let mut reads = HashMap::<mir::LocalId, usize>::new();
        let mut exposed = HashSet::new();
        for (_, block) in function.body.blocks.iter() {
            mir::visit_block_exprs(block, &mut |e| match e.kind {
                mir::ExprKind::Local(id) => *reads.entry(id).or_default() += 1,
                mir::ExprKind::AddressOf { local, .. } => {
                    exposed.insert(local);
                }
                _ => {}
            });
        }
        for (key, site) in pending {
            // A single-use value can already transfer its private slot through
            // the ordinary ABI. Address-observed places can have writable aliases.
            if reads[&site.source] > 1 && !exposed.contains(&site.source) {
                sites.entry(key).or_default().push(site);
            }
        }
    }
    for ((owner, position), sites) in sites {
        let callee = readers[&(owner, position)].unwrap();
        let Some((worker, ptr, pointee)) =
            materialize(module, owner, position, callee, inliner, registry)
        else {
            continue;
        };
        for s in sites {
            let stmt = &mut module.functions[s.caller].body.blocks[s.block].statements[s.statement];
            let call = statement_call_mut(stmt).expect("selected a direct value call");
            call.target = mir::CallTarget::Direct(mir::Callee::User(worker));
            call.args[position] = mir::Expr::new(
                ptr.clone(),
                mir::ExprKind::AddressOf {
                    purpose: mir::LocalAddressUse::ReadOnlyArgument,
                    local: s.source,
                    pointee: Box::new(pointee.clone()),
                },
            )
            .with_debug_origin(call.args[position].debug_origin.clone());
        }
    }
}

fn materialize(
    module: &mut mir::Module,
    owner: CallableMaterialization,
    position: usize,
    callee: mir::Callee,
    inliner: &mut inline::Session,
    registry: &mut LocalValueRegistry,
) -> Option<(mir::FunctionId, mir::Type, mir::Type)> {
    let mut body = inliner.reader_template(module, callee)?.clone();
    // Earlier readers can have changed this body since call-site selection.
    if !parameter(&body, position) {
        return None;
    }
    let pointee = body.params[position].ty.clone();
    let ptr = mir::Type::Ptr(Box::new(pointee.clone()));
    let exact = &mut module.meta.source_exact_types;
    if exact.get(&ptr).is_none() {
        let key = ExactTypeKey::RawPointer(exact.get(&pointee)?.identity_record().id());
        private_calls::intern_structural(exact, ptr.clone(), key);
    }
    let original = body.params[position].local;
    let pointer = body.body.locals.alloc(mir::Local {
        name: "$borrowed.value".into(),
        ty: ptr.clone(),
        mutable: false,
        debug_variable: Default::default(),
    });
    body.params[position].local = pointer;
    body.params[position].ty = ptr.clone();
    let mut forwards = Vec::new();
    for (block_id, block) in body.body.blocks.iter_mut() {
        for (i, stmt) in block.statements.iter_mut().enumerate() {
            if let Some(call) = statement_call_mut(stmt)
                && matches!(call.target, mir::CallTarget::Direct(id) if id == callee)
                && matches!(call.args[position].kind, mir::ExprKind::Local(id) if id == original)
            {
                call.args[position] = mir::Expr::local(pointer, ptr.clone());
                forwards.push((block_id, i));
            }
        }
        mir::visit_block_exprs_mut(block, &mut |e| {
            if matches!(e.kind, mir::ExprKind::AddressOf {
                local,
                purpose: mir::LocalAddressUse::ReadOnlyArgument,
                ..
            } if local == original)
            {
                // Forward the borrowed input, not the removed parameter's empty slot.
                e.kind = mir::ExprKind::Local(pointer);
            } else if matches!(e.kind, mir::ExprKind::Local(id) if id == original) {
                e.kind = mir::ExprKind::PtrLoad {
                    pointer: Box::new(mir::Expr::local(pointer, ptr.clone())),
                    pointee: Box::new(pointee.clone()),
                    offset: None,
                };
            }
        });
    }
    body.name = format!("{}.$borrow{position}", body.name);
    let worker = private_calls::create(module, body, owner, inliner, registry)?;
    let target = mir::CallTarget::Direct(mir::Callee::User(worker));
    for (block, i) in forwards {
        let stmt = &mut module.functions[worker].body.blocks[block].statements[i];
        statement_call_mut(stmt)
            .expect("selected a recursive call")
            .target = target.clone();
    }
    Some((worker, ptr, pointee))
}
