//! Pass observed storage fields to a retained direct call with a private entry.

use std::collections::{BTreeSet, HashMap};

use scoop_identity::{
    CallableMaterialization, CallableMaterializationContext, CallableOwner, CallableTemplateOwner,
    Effect, ExactCallableSignature, StrongCallableDefinitionOwner,
};

use super::{allocation, graph::index, inline, mir, statement_call_mut};
use crate::local_values::LocalValueRegistry;

mod conditional;
mod materialize;
mod template;

struct Reader {
    body: mir::Function,
    callee: mir::Callee,
    parameters: Vec<Option<Projection>>,
    signature: ExactCallableSignature,
    conditional: Option<conditional::Plan>,
}

struct Projection {
    fields: Vec<(u32, mir::Field)>,
    class: Option<mir::ClassId>,
}

impl Reader {
    fn analyze(
        module: &mir::Module,
        function: mir::Function,
        callee: mir::Callee,
        partial: bool,
    ) -> Option<Self> {
        let mut conditional = None;
        let mut class_selected = false;
        let mut parameters: Vec<_> = function
            .params
            .iter()
            .enumerate()
            .map(|(position, param)| {
                let (all, class): (Vec<mir::Field>, _) = match &param.ty {
                    mir::Type::Struct(id) => match &module.structs[*id].representation {
                        mir::StructRepresentation::Declared(value) => (
                            value
                                .fields
                                .iter()
                                .map(|f| mir::Field {
                                    name: f.name.clone(),
                                    ty: f.ty.clone(),
                                })
                                .collect(),
                            None,
                        ),
                        _ => return None,
                    },
                    mir::Type::Tuple(types) => (
                        types
                            .iter()
                            .enumerate()
                            .map(|(i, ty)| mir::Field {
                                name: format!("field{i}"),
                                ty: ty.clone(),
                            })
                            .collect(),
                        None,
                    ),
                    mir::Type::Class(id) if !class_selected => {
                        match &module.classes[*id].representation {
                            mir::ClassRepresentation::Declared(value) => (
                                value
                                    .fields
                                    .iter()
                                    .map(|f| mir::Field {
                                        name: f.name.clone(),
                                        ty: f.ty.clone(),
                                    })
                                    .collect(),
                                Some(*id),
                            ),
                            _ => return None,
                        }
                    }
                    _ => return None,
                };
                let mut fields = BTreeSet::new();
                let mut reads = 0;
                let mut allowed = 0;
                let mut addressed = false;
                for (_, block) in function.body.blocks.iter() {
                    for statement in &block.statements {
                        if allocation::defined_local(statement) == Some(param.local) {
                            return None;
                        }
                        if let mir::StatementKind::Call(effect) = &statement.kind
                            && forwards_object(super::call(effect), callee, position, param.local)
                        {
                            allowed += 1;
                        }
                    }
                    mir::visit_block_exprs(block, &mut |expr| match &expr.kind {
                        mir::ExprKind::Local(local) if *local == param.local => reads += 1,
                        mir::ExprKind::AddressOf { local, .. } if *local == param.local => {
                            addressed = true
                        }
                        mir::ExprKind::FieldAccess { receiver, index }
                            if is_local(receiver, param.local)
                                && all.get(*index as usize).is_some_and(|f| f.ty == expr.ty)
                                && class.is_none_or(|id| {
                                    allocation::is_class_field(
                                        module, id, receiver, *index, &expr.ty,
                                    )
                                }) =>
                        {
                            fields.insert(*index);
                            allowed += 1;
                        }
                        _ => {}
                    });
                }
                if addressed {
                    return None;
                }
                if reads != allowed {
                    let id = class
                        .filter(|_| partial && function.gc_effect == mir::GcEffect::Managed)?;
                    if module.classes[id].release_policy != mir::ReleasePolicy::None {
                        return None;
                    }
                    conditional = Some(conditional::Plan::analyze(
                        module,
                        &function.body,
                        id,
                        param.local,
                    )?);
                    fields.extend((0..all.len()).map(|i| i as u32));
                } else if fields.is_empty() || (class.is_none() && fields.len() == all.len()) {
                    return None;
                }
                class_selected |= class.is_some();
                Some(Projection {
                    class,
                    fields: all
                        .into_iter()
                        .enumerate()
                        .filter_map(|(i, f)| fields.contains(&(i as u32)).then_some((i as u32, f)))
                        .collect(),
                })
            })
            .collect();
        // Value snapshots need no proof about a fresh class receiver.
        if parameters.iter().flatten().any(|p| p.class.is_none()) {
            conditional = None;
            for p in &mut parameters {
                if p.as_ref().is_some_and(|p| p.class.is_some()) {
                    *p = None;
                }
            }
        }
        if parameters.iter().all(Option::is_none) {
            return None;
        }
        // A recursive call can forward some original parameters and replace
        // others. Repeating a compound replacement could repeat its effects.
        for (_, block) in function.body.blocks.iter() {
            for statement in &block.statements {
                if let mir::StatementKind::Call(effect) = &statement.kind {
                    let call = super::call(effect);
                    if forwards_parameter(call, callee, &function.params, &parameters)
                        && call.args.iter().zip(&parameters).any(|(arg, projection)| {
                            projection.is_some() && !matches!(arg.kind, mir::ExprKind::Local(_))
                        })
                    {
                        return None;
                    }
                }
            }
        }
        let exact = |ty: &mir::Type| {
            module
                .meta
                .source_exact_types
                .get(ty)
                .map(|e| e.identity_record().id())
        };
        let mut types = Vec::new();
        for (param, projection) in function.params.iter().zip(&parameters) {
            if let Some(projection) = projection {
                for (_, field) in &projection.fields {
                    types.push(exact(&field.ty)?);
                }
            } else {
                types.push(exact(&param.ty)?);
            }
        }
        let signature =
            ExactCallableSignature::new(Effect::Ordinary, None, types, exact(&function.return_ty)?);
        Some(Self {
            body: function,
            callee,
            conditional,
            parameters,
            signature,
        })
    }
}

fn is_local(expr: &mir::Expr, local: mir::LocalId) -> bool {
    matches!(expr.kind, mir::ExprKind::Local(id) if id == local)
}

fn forwards_object(
    call: &mir::Call,
    target: mir::Callee,
    position: usize,
    local: mir::LocalId,
) -> bool {
    matches!(call.target, mir::CallTarget::Direct(id) if id == target)
        && call
            .args
            .get(position)
            .is_some_and(|arg| is_local(arg, local))
}

fn forwards_parameter(
    call: &mir::Call,
    target: mir::Callee,
    originals: &[mir::Param],
    projections: &[Option<Projection>],
) -> bool {
    originals
        .iter()
        .zip(projections)
        .enumerate()
        .any(|(i, (param, projection))| {
            projection.is_some() && forwards_object(call, target, i, param.local)
        })
}

pub(super) fn source_function(
    module: &mir::Module,
    callee: mir::Callee,
) -> Option<CallableMaterialization> {
    match callee {
        mir::Callee::User(id) => match module.meta.callable_signature_subject(id)? {
            mir::CallableSignatureSubject::Strong(CallableOwner::Function(_)) => {
                inline::owner(module, id)
            }
            _ => None,
        },
        mir::Callee::Monomorphized(id) => inline::owner(module, module.meta.instances[id].function),
        mir::Callee::External(id) => match module.meta.external_callables[id]
            .reference()
            .implementation()
        {
            StrongCallableDefinitionOwner::Function(id) => Some(CallableMaterialization::new(
                CallableTemplateOwner::Function(id),
                CallableMaterializationContext::NoSubstitution,
            )),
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
    partial: bool,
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
                if !call
                    .args
                    .iter()
                    .any(|arg| matches!(arg.ty, mir::Type::Struct(_) | mir::Type::Tuple(_)))
                    && !call.args.iter().any(|arg| {
                        matches!(arg.ty, mir::Type::Class(_))
                            && matches!(arg.kind, mir::ExprKind::Local(_))
                    })
                {
                    continue;
                }
                let Some(orig) = source_function(module, callee) else {
                    continue;
                };
                let entry = readers.entry(orig).or_insert_with(|| {
                    Reader::analyze(
                        module,
                        template::prepare(module, inliner, callee, types)?,
                        callee,
                        partial,
                    )
                });
                if let Some(reader) = entry {
                    if reader.parameters.len() != call.args.len() {
                        continue;
                    }
                    if let Some((object, projection, class)) = call
                        .args
                        .iter()
                        .zip(&reader.parameters)
                        .find_map(|(object, p)| {
                            let p = p.as_ref()?;
                            Some((object, p, p.class?))
                        })
                    {
                        let Some(candidates) = receivers
                            .get_or_init(|| allocation::InlineReceivers::new(module, function))
                            .as_ref()
                        else {
                            continue;
                        };
                        let fields: Vec<_> = projection.fields.iter().map(|(i, _)| *i).collect();
                        if object.ty != mir::Type::Class(class)
                            || candidates.fresh_class(object) != Some(class)
                            || (reader.conditional.is_some()
                                && !candidates.consumed_at(function, object, block, statement))
                            || (!fields.is_empty()
                                && !candidates.initialized_fields(
                                    module, function, object, &fields, block, statement,
                                ))
                        {
                            continue;
                        }
                    }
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
    // Insert argument snapshots from the end of each block to preserve site indices.
    for (site, original) in sites.into_iter().rev() {
        let reader = readers[&original].as_ref().expect("analyzed reader");
        let worker = *workers.entry(original).or_insert_with(|| {
            let id = reader.create(module, original, registry);
            inliner.register_reader(module, id);
            changed.push(true);
            id
        });
        changed[index(site.caller)] = true;
        reader.replace_call(module, site, worker, registry);
    }
    changed
}
