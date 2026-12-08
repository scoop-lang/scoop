use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use la_arena::Arena;
use scoop_identity::CallableMaterialization;

use super::observation::Observer;
pub(super) use policy::{heats, with_profile};

use super::{
    flow,
    graph::{self, index},
    mir, simplify,
};
use crate::local_values::LocalValueRegistry;
use mir::optimization_report::InlineOutcome;

mod callback_pair;
mod class_fields;
mod clone;
mod closures;
mod exception_edges;
mod exception_paths;
mod policy;
mod receiver_uses;
mod selection;
mod summary;
mod suspend;
pub(super) use suspend::run as inline_suspend_calls;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Target {
    Local(mir::FunctionId),
    Imported(mir::ExternalCallableUseId),
}

impl Target {
    fn callee(self) -> mir::Callee {
        match self {
            Self::Local(id) => mir::Callee::User(id),
            Self::Imported(id) => mir::Callee::External(id),
        }
    }
}

struct Choice {
    block: mir::BlockId,
    statement: usize,
    callee: Target,
    call: mir::Call,
    blocks: Vec<(mir::BlockId, mir::BasicBlock)>,
}

struct Selected {
    outer: Choice,
    callbacks: Vec<Choice>,
}

pub(super) struct Session<'b> {
    templates: Arena<mir::Function>,
    protocol: Vec<bool>,
    executable: Vec<bool>,
    exceptional: HashSet<Target>,
    summaries: Vec<OnceCell<summary::Summary>>,
    imported_summaries: HashMap<mir::ExternalCallableUseId, OnceCell<summary::Summary>>,
    callers: Vec<CallerState>,
    required: super::intrinsics::Entries,
    ordinary: bool,
    feedback: bool,
    allocation_elision: bool,
    growth_base: usize,
    imported: &'b crate::imported_bodies::ImportedBodies,
}

struct CallerState {
    growth: policy::Growth,
    ancestry: Vec<Vec<Target>>,
}

impl<'b> Session<'b> {
    pub(super) fn new(
        module: &mir::Module,
        required: super::intrinsics::Entries,
        ordinary: bool,
        allocation_elision: bool,
        growth_base: usize,
        imported: &'b crate::imported_bodies::ImportedBodies,
    ) -> Self {
        // Stable templates avoid counting an already expanded body as one level.
        let templates = module.functions.clone();
        let costs = templates
            .iter()
            .map(|(_, function)| policy::function_cost(&module.structs, function))
            .collect::<Vec<_>>();
        let callers = templates
            .iter()
            .map(|(id, function)| CallerState {
                growth: policy::Growth::new(costs[index(id)].size, growth_base),
                ancestry: vec![vec![Target::Local(id)]; function.body.blocks.len()],
            })
            .collect();
        Self {
            protocol: policy::protocol_entries(module),
            executable: templates
                .iter()
                .map(|(_, function)| policy::executable(function))
                .collect(),
            exceptional: templates
                .iter()
                .map(|(id, function)| (Target::Local(id), function))
                .chain(
                    imported
                        .functions
                        .iter()
                        .map(|(id, function)| (Target::Imported(*id), function)),
                )
                .filter_map(|(target, function)| {
                    (!policy::supported_blocks(function.body.blocks.iter().map(|(_, b)| b)))
                        .then_some(target)
                })
                .collect(),
            summaries: (0..templates.len()).map(|_| OnceCell::new()).collect(),
            imported_summaries: imported
                .functions
                .keys()
                .map(|&id| (id, OnceCell::new()))
                .collect(),
            templates,
            callers,
            required,
            ordinary,
            feedback: false,
            growth_base,
            allocation_elision,
            imported,
        }
    }

    pub(super) fn enable_feedback(&mut self) {
        self.feedback = true;
    }

    pub(super) fn templates(&self) -> &Arena<mir::Function> {
        &self.templates
    }

    pub(super) fn reader_template<'a>(
        &'a self,
        module: &'a mir::Module,
        callee: mir::Callee,
    ) -> Option<&'a mir::Function> {
        match callee {
            mir::Callee::User(id) if !self.protocol[index(id)] => Some(&module.functions[id]),
            mir::Callee::Monomorphized(id) => {
                Some(&module.functions[module.meta.instances[id].function])
            }
            mir::Callee::External(id) => self.imported.functions.get(&id),
            _ => None,
        }
    }

    /// A mixed receiver profile earns a guard only for a straight-line leaf
    /// whose inlined body fits within the cost of the indirect call boundary.
    pub(super) fn guarded_leaf_cost(
        &self,
        module: &mir::Module,
        target: mir::DispatchCallee,
    ) -> Option<usize> {
        let function = self.reader_template(module, target.into())?;
        let block = &function.body.blocks[function.body.entry];
        if block.unwind.is_some()
            || !matches!(block.terminator, mir::Terminator::Return { .. })
            || block.statements.iter().any(|s| {
                !matches!(
                    s.kind,
                    mir::StatementKind::ValDecl { .. } | mir::StatementKind::Assign { .. }
                )
            })
        {
            return None;
        }
        let cost = policy::block_cost(&module.structs, block);
        (cost <= policy::INDIRECT_CALL).then_some(cost)
    }

    pub(super) fn inherit_block_ancestry(
        &mut self,
        function: mir::FunctionId,
        original: mir::BlockId,
        count: usize,
    ) {
        let paths = &mut self.callers[index(function)].ancestry;
        paths.extend(std::iter::repeat_n(paths[index(original)].clone(), count));
    }

    pub(super) fn register_reader(&mut self, module: &mir::Module, id: mir::FunctionId) {
        let function = &module.functions[id];
        let size = policy::function_cost(&module.structs, function).size;
        let template = self.templates.alloc(function.clone());
        assert_eq!(id, template);
        self.protocol.push(false);
        self.executable.push(true);
        if !policy::supported_blocks(function.body.blocks.iter().map(|(_, b)| b)) {
            self.exceptional.insert(Target::Local(id));
        }
        self.summaries.push(OnceCell::new());
        self.callers.push(CallerState {
            growth: policy::Growth::new(size, self.growth_base),
            ancestry: vec![vec![Target::Local(id)]; function.body.blocks.len()],
        });
    }

    pub(super) fn run(
        &mut self,
        module: &mut mir::Module,
        selected: &mir::SelectedExternalMirSet,
        dispatch: &crate::imported_bodies::InterfaceTargets,
        active: &[bool],
        registry: &mut LocalValueRegistry,
        observer: Option<&Observer<'_>>,
    ) -> Vec<bool> {
        // Devirtualization can reveal cycles that were absent in earlier rounds.
        let recursive = policy::recursive(module);
        let exclusions = self
            .executable
            .iter()
            .enumerate()
            .map(|(id, supported)| {
                if !supported {
                    Some(InlineOutcome::UnsupportedBody)
                } else if recursive[id] {
                    Some(InlineOutcome::RecursiveCallee)
                } else if self.protocol[id] {
                    Some(InlineOutcome::ProtocolCallee)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let types = flow::ModuleTypes::new(module);
        let mut changed = vec![false; module.functions.len()];
        for (id, _) in self.templates.iter() {
            if !active[index(id)] {
                continue;
            }
            if !self.ordinary
                && !module.functions[id].body.blocks.iter().any(|(_, block)| {
                    block.statements.iter().any(|statement| {
                        if let mir::StatementKind::Call(effect) = &statement.kind {
                            matches!(super::call(effect).target, mir::CallTarget::Direct(callee)
                                if self.required.contains(module, callee))
                        } else {
                            false
                        }
                    })
                })
            {
                continue;
            }
            let Some(owner) = owner(module, id) else {
                continue;
            };
            let context = Context {
                module,
                types,
                selected,
                dispatch,
                templates: &self.templates,
                exceptional: &self.exceptional,
                exclusions: &exclusions,
                summaries: &self.summaries,
                imported_summaries: &self.imported_summaries,
                required: &self.required,
                ordinary: self.ordinary,
                feedback: self.feedback,
                allocation_elision: self.allocation_elision,
                imported: self.imported,
                observer,
            };
            let (body, rewritten, used, inlined) =
                context.optimize(id, owner, registry, &mut self.callers[index(id)]);
            let profiling = &mut module.meta.profiling;
            if let Some(samples) = profiling.feedback.as_ref().and_then(|f| f.samples.as_ref()) {
                let sites = inlined
                    .iter()
                    .filter_map(|c| c.origin.as_ref())
                    .map(|(_, site)| site)
                    .filter(|site| samples.weights.get(*site).is_some_and(|w| w.0 > 0))
                    .map(|site| site.location);
                profiling
                    .used
                    .entry(scoop_profile::FeedbackConsumer::SampleInline)
                    .or_default()
                    .extend(sites);
            } else {
                profiling.inlined_calls.extend(inlined);
            }
            if !used.is_empty() {
                module
                    .meta
                    .profiling
                    .used
                    .entry(scoop_profile::FeedbackConsumer::Inline)
                    .or_default()
                    .extend(used);
            }
            module.functions[id].body = body;
            changed[index(id)] = rewritten;
        }
        changed
    }

    pub(super) fn run_required(
        &mut self,
        module: &mut mir::Module,
        selected: &mir::SelectedExternalMirSet,
        dispatch: &crate::imported_bodies::InterfaceTargets,
        active: &[bool],
        registry: &mut LocalValueRegistry,
    ) -> Vec<bool> {
        let ordinary = std::mem::replace(&mut self.ordinary, false);
        let changed = self.run(module, selected, dispatch, active, registry, None);
        self.ordinary = ordinary;
        changed
    }

    pub(super) fn ancestry(
        &self,
        function: mir::FunctionId,
        block: mir::BlockId,
    ) -> Vec<mir::Callee> {
        self.callers[index(function)].ancestry[index(block)]
            .iter()
            .map(|target| target.callee())
            .collect()
    }
}

struct Context<'a, 'report> {
    module: &'a mir::Module,
    types: flow::ModuleTypes,
    selected: &'a mir::SelectedExternalMirSet,
    dispatch: &'a crate::imported_bodies::InterfaceTargets,
    templates: &'a Arena<mir::Function>,
    exceptional: &'a HashSet<Target>,
    exclusions: &'a [Option<InlineOutcome>],
    summaries: &'a [OnceCell<summary::Summary>],
    imported_summaries: &'a HashMap<mir::ExternalCallableUseId, OnceCell<summary::Summary>>,
    required: &'a super::intrinsics::Entries,
    ordinary: bool,
    feedback: bool,
    allocation_elision: bool,
    imported: &'a crate::imported_bodies::ImportedBodies,
    observer: Option<&'a Observer<'report>>,
}

impl Context<'_, '_> {
    fn target(&self, call: &mir::Call) -> Result<Target, InlineOutcome> {
        if let Some(local) = policy::local_target(self.module, call) {
            return self.exclusions[index(local)].map_or(Ok(Target::Local(local)), Err);
        }
        if let mir::CallTarget::Direct(mir::Callee::External(id)) = call.target {
            return match self.imported.functions.get(&id) {
                Some(function) if policy::executable(function) => Ok(Target::Imported(id)),
                Some(_) => Err(InlineOutcome::UnsupportedBody),
                None if self.imported.unsupported.contains(&id) => {
                    Err(InlineOutcome::UnsupportedBody)
                }
                None => Err(InlineOutcome::NoBody),
            };
        }
        Err(if matches!(call.target, mir::CallTarget::Direct(_)) {
            InlineOutcome::NoBody
        } else {
            InlineOutcome::IndirectCall
        })
    }

    fn template(&self, target: Target) -> &mir::Function {
        match target {
            Target::Local(id) => &self.templates[id],
            Target::Imported(id) => &self.imported.functions[&id],
        }
    }

    fn required(&self, target: Target) -> bool {
        match target {
            Target::Local(id) => self.required.contains(self.module, mir::Callee::User(id)),
            Target::Imported(id) => self.required.external.contains(&id),
        }
    }

    fn summary(&self, target: Target, effects: &exception_paths::Effects<'_>) -> &summary::Summary {
        let summary = match target {
            Target::Local(id) => &self.summaries[index(id)],
            Target::Imported(id) => &self.imported_summaries[&id],
        };
        summary.get_or_init(|| {
            summary::Summary::new(self.module, self.template(target), effects, self.types)
        })
    }

    fn optimize(
        &self,
        id: mir::FunctionId,
        owner: CallableMaterialization,
        registry: &mut LocalValueRegistry,
        state: &mut CallerState,
    ) -> (
        mir::Body,
        bool,
        Vec<scoop_profile::Location>,
        Vec<scoop_profile::InlinedCall>,
    ) {
        let mut function = self.module.functions[id].clone();
        let mut debug_records = mir::DebugRecords::default();
        let mut changed = false;
        let mut used = Vec::new();
        let mut inlined = Vec::new();
        let record_inline = |choice: &Choice, inlined: &mut Vec<_>| {
            if self.feedback
                && let Some(target) = self.module.profile_callee(choice.callee.callee())
            {
                let profiling = &self.module.meta.profiling;
                let origin = self.module.functions[id]
                    .body
                    .profile_entry
                    .as_ref()
                    .zip(choice.call.profile.as_ref())
                    .map(|(caller, site)| {
                        (
                            profiling.location(caller.site).body,
                            site.resolve(profiling),
                        )
                    });
                inlined.push(scoop_profile::InlinedCall { target, origin });
            }
        };
        loop {
            changed |=
                !exception_edges::separate_entries(&mut function, &mut state.ancestry).is_empty();
            let choices = self.choose(id, &function, &state.ancestry, &mut state.growth, &mut used);
            if choices.is_empty() {
                break;
            }
            changed = true;
            // Reverse application preserves every selected source position.
            // Selection and growth accounting above remain in stable order.
            for selected in choices.into_iter().rev() {
                let choice = selected.outer;
                let callee = self.template(choice.callee);
                record_inline(&choice, &mut inlined);
                let expansion = clone::apply(
                    &mut function,
                    callee,
                    choice,
                    registry,
                    &mut debug_records,
                    owner,
                    id,
                    &mut state.ancestry,
                    &[],
                );
                if !selected.callbacks.is_empty() {
                    let moved = exception_edges::separate_entries_in(
                        &mut function,
                        &mut state.ancestry,
                        expansion.blocks.iter().flatten().copied(),
                    );
                    for mut child in selected.callbacks.into_iter().rev() {
                        let block = expansion.blocks[index(child.block)]
                            .expect("selected callback block was cloned");
                        child.block = block;
                        if let Some((_, body)) = moved.iter().find(|(pad, _)| *pad == block) {
                            child.block = *body;
                            child.statement -= 1;
                        }
                        let mir::StatementKind::Call(effect) =
                            &function.body.blocks[child.block].statements[child.statement].kind
                        else {
                            unreachable!("selected callback invocation was cloned")
                        };
                        child.call = super::call(effect).clone();
                        record_inline(&child, &mut inlined);
                        clone::apply(
                            &mut function,
                            self.template(child.callee),
                            child,
                            registry,
                            &mut debug_records,
                            owner,
                            id,
                            &mut state.ancestry,
                            &[],
                        );
                    }
                }
            }
        }
        if !self.ordinary && !changed {
            return (function.body, false, used, inlined);
        }
        let (body, simplified) = simplify::body(self.module, &function, self.types);
        (body, changed || simplified, used, inlined)
    }
}

pub(super) use crate::local_values::callable_owner as owner;
