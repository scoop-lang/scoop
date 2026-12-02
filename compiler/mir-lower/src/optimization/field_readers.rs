//! Pass the fields of a fresh, otherwise scalar-replaceable class to a retained direct call.

use std::collections::{BTreeSet, HashMap};

use scoop_identity::{
    CallableOwner, Effect, ExactCallableSignature, PersistentFunctionId,
    StrongCallableDefinitionOwner,
};

use super::{allocation, graph::index, inline, mir};
use crate::local_values::LocalValueRegistry;

mod materialize;
mod template;

struct Reader {
    body: mir::Function,
    callee: mir::Callee,
    class: mir::ClassId,
    fields: Vec<u32>,
    signature: ExactCallableSignature,
}

impl Reader {
    fn analyze(module: &mir::Module, function: mir::Function, callee: mir::Callee) -> Option<Self> {
        let object = function.params.first()?;
        let mir::Type::Class(class) = object.ty else {
            return None;
        };
        let mir::ClassRepresentation::Declared(declared) = &module.classes[class].representation
        else {
            return None;
        };
        let mut fields = BTreeSet::new();
        // Count bare reads as well as the allowed enclosing operations. All other
        // uses of the object, including a return, a store or a second argument, escape.
        let mut reads = 0usize;
        let mut projections = 0usize;
        let mut address_taken = false;
        for (_, block) in function.body.blocks.iter() {
            for statement in &block.statements {
                if allocation::defined_local(statement) == Some(object.local) {
                    return None;
                }
                if let mir::StatementKind::Call(effect) = &statement.kind
                    && forwards_object(super::call(effect), callee, object.local)
                {
                    projections += 1;
                }
            }
            mir::visit_block_exprs(block, &mut |expr| match &expr.kind {
                mir::ExprKind::Local(local) if *local == object.local => reads += 1,
                mir::ExprKind::AddressOf { local, .. } if *local == object.local => {
                    address_taken = true
                }
                mir::ExprKind::FieldAccess { receiver, index }
                    if is_local(receiver, object.local)
                        && allocation::is_class_field(
                            module, class, receiver, *index, &expr.ty,
                        ) =>
                {
                    fields.insert(*index);
                    projections += 1;
                }
                _ => {}
            });
        }
        if reads != projections || fields.is_empty() || address_taken {
            return None;
        }
        let fields: Vec<_> = fields.into_iter().collect();
        let exact = |ty: &mir::Type| {
            module
                .meta
                .source_exact_types
                .get(ty)
                .map(|e| e.identity_record().id())
        };
        let parameters = fields
            .iter()
            .map(|&i| &declared.fields[i as usize].ty)
            .chain(function.params[1..].iter().map(|p| &p.ty))
            .map(exact)
            .collect::<Option<Vec<_>>>()?;
        let signature = ExactCallableSignature::new(
            Effect::Ordinary,
            None,
            parameters,
            exact(&function.return_ty)?,
        );
        Some(Self {
            body: function,
            callee,
            class,
            fields,
            signature,
        })
    }
}

fn is_local(expr: &mir::Expr, local: mir::LocalId) -> bool {
    matches!(expr.kind, mir::ExprKind::Local(id) if id == local)
}

fn forwards_object(call: &mir::Call, target: mir::Callee, local: mir::LocalId) -> bool {
    matches!(call.target, mir::CallTarget::Direct(id) if id == target)
        && call.args.first().is_some_and(|arg| is_local(arg, local))
}

fn statement_call_mut(statement: &mut mir::Statement) -> Option<&mut mir::Call> {
    match &mut statement.kind {
        mir::StatementKind::Call(
            mir::CallEffect::Unit(call) | mir::CallEffect::Value { call, .. },
        ) => Some(call),
        _ => None,
    }
}

fn source_function(module: &mir::Module, callee: mir::Callee) -> Option<PersistentFunctionId> {
    match callee {
        mir::Callee::User(id) => match module.meta.callable_signature_subject(id)? {
            mir::CallableSignatureSubject::Strong(CallableOwner::Function(id)) => Some(id),
            _ => None,
        },
        mir::Callee::External(id) => match module.meta.external_callables[id]
            .reference()
            .implementation()
        {
            StrongCallableDefinitionOwner::Function(id) => Some(id),
            _ => None,
        },
        _ => None,
    }
}

struct Site {
    caller: mir::FunctionId,
    block: mir::BlockId,
    statement: usize,
}

pub(super) fn run(
    module: &mut mir::Module,
    inliner: &mut inline::Session,
    registry: &mut LocalValueRegistry,
) -> Vec<bool> {
    let types = super::flow::ModuleTypes::new(module);
    let mut readers = HashMap::new();
    let mut sites = Vec::new();
    for (caller, function) in module.functions.iter() {
        if !matches!(
            module.meta.callable_signature_subject(caller),
            Some(mir::CallableSignatureSubject::Strong(_))
        ) {
            continue;
        }
        let receivers = std::cell::OnceCell::new();
        for (block, body) in function.body.blocks.iter() {
            for (statement, node) in body.statements.iter().enumerate() {
                let mir::StatementKind::Call(effect) = &node.kind else {
                    continue;
                };
                let call = super::call(effect);
                let mir::CallTarget::Direct(callee) = call.target else {
                    continue;
                };
                let Some(object) = call.args.first() else {
                    continue;
                };
                if !matches!(object.ty, mir::Type::Class(_))
                    || !matches!(object.kind, mir::ExprKind::Local(_))
                {
                    continue;
                }
                let Some(orig) = source_function(module, callee) else {
                    continue;
                };
                let Some(candidates) = receivers
                    .get_or_init(|| allocation::InlineReceivers::new(module, function))
                    .as_ref()
                else {
                    continue;
                };
                let Some(class) = candidates.fresh_class(object) else {
                    continue;
                };
                let entry = readers.entry(orig).or_insert_with(|| {
                    Reader::analyze(
                        module,
                        template::prepare(module, inliner, callee, types)?,
                        callee,
                    )
                });
                if let Some(reader) = entry
                    && reader.class == class
                    && object.ty == mir::Type::Class(reader.class)
                    && candidates.initialized_fields(
                        module,
                        function,
                        object,
                        &reader.fields,
                        block,
                        statement,
                    )
                {
                    sites.push((
                        Site {
                            caller,
                            block,
                            statement,
                        },
                        orig,
                    ));
                }
            }
        }
    }
    let mut changed = vec![false; module.functions.len()];
    let mut workers = HashMap::new();
    for (site, original) in sites {
        let reader = readers[&original].as_ref().expect("analyzed reader");
        let worker = *workers.entry(original).or_insert_with(|| {
            let id = reader.create(module, original, registry);
            inliner.register_reader(module, id);
            changed.push(true);
            id
        });
        changed[index(site.caller)] = true;
        reader.replace_call(module, site, worker);
    }
    changed
}
