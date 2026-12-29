//! Source evidence belongs to the final check only. It never participates
//! in recursive equality, widening, exported signatures or executable IR.
use super::*;

#[derive(Clone)]
pub(super) struct Source {
    pub(super) effects: Fixed,
    span: Span,
    via: Via,
    from_input: Fixed,
    emissions: Vec<(Fixed, Fixed)>,
    nearby: Option<TypeId>,
    replaces: bool,
    after_slot: Option<hir::CallableTarget>,
}

#[derive(Clone, Copy)]
enum Via {
    Local(FunctionId),
    Slot(FunctionId),
    ImportedSlot,
    Imported,
    RecursiveSummary,
    Indirect,
    Throw,
    Trap,
    Binding,
}

#[derive(Clone, Default)]
pub(super) struct Evidence {
    pub(super) edges: HashMap<FunctionId, Vec<Source>>,
    pub(super) pending: Vec<(usize, FunctionId, Fixed)>,
}

impl Flow {
    fn record_source(&mut self, span: Span, via: Via) -> &mut Source {
        self.sources.push(Source {
            effects: self.row.max(),
            span,
            via,
            from_input: Fixed::empty(),
            emissions: Vec::new(),
            nearby: None,
            replaces: false,
            after_slot: None,
        });
        self.sources.last_mut().expect("just recorded a source")
    }

    pub(super) fn record_throw(&mut self, span: Span) {
        self.record_source(span, Via::Throw);
    }

    pub(super) fn record_trap(&mut self, span: Span) {
        self.record_source(span, Via::Trap);
    }

    pub(super) fn record_binding(&mut self, span: Span) {
        self.record_source(span, Via::Binding);
    }

    pub(super) fn note_nearby_binding(&mut self, key: TypeId) {
        // Handled keys have already been filtered. Keep the closest scope
        // that provided a different binding on this particular path.
        for source in &mut self.sources {
            if !source.effects.intersect(&Fixed::bindings()).is_empty() {
                source.nearby.get_or_insert(key);
            }
        }
    }

    pub(super) fn mark_replacement(&mut self) {
        for source in &mut self.sources {
            source.replaces = true;
        }
    }

    pub(super) fn note_slot_return(&mut self, slot: hir::CallableTarget) {
        for source in &mut self.sources {
            source.after_slot.get_or_insert(slot);
        }
    }

    pub(super) fn remove_sources(&mut self, handled: &Fixed) {
        self.sources.retain_mut(|source| {
            source.effects = source.effects.minus(handled);
            !source.effects.is_empty()
        });
    }
}

impl Walk<'_> {
    pub(super) fn record_call(
        &self,
        call: &mut Flow,
        callee: Option<calls::Selection>,
        span: Span,
        row: &Row,
        inferred: &Substitution,
    ) {
        if !self.check {
            return;
        }
        call.slot_return = callee.filter(|s| s.widened_normal).map(|s| s.target);
        if call.row.is_empty() {
            return;
        }
        let via = match callee.map(|s| s.target) {
            Some(hir::CallableTarget::Local(target)) => {
                let id = self.lower.callable_function_id(target);
                if callee.is_some_and(|s| s.via_slot) {
                    Via::Slot(id)
                } else {
                    Via::Local(id)
                }
            }
            Some(_) if callee.is_some_and(|s| s.via_slot) => Via::ImportedSlot,
            Some(_) => Via::Imported,
            None => Via::Indirect,
        };
        let source = call.record_source(span, via);
        for (param, filter) in row.transfers() {
            if let Some(actual) = inferred.get(param) {
                source.from_input = source.from_input.union(&actual.max().intersect(filter));
            }
        }
        // A callee's body may have a much larger open row. Explain the
        // actual emission before following a generic source in that body.
        for (param, trigger, output) in row.emissions() {
            if let Some(actual) = inferred.get(param) {
                let hit = actual.max().intersect(trigger);
                if !hit.is_empty() {
                    source.emissions.push((hit, output.clone()));
                }
            }
        }
    }
}

impl Lowerer {
    pub(super) fn note_recursive_upper_bound(
        &mut self,
        id: FunctionId,
        span: Span,
        recomputed: &Row,
        published: &Row,
    ) {
        if published == recomputed {
            return;
        }
        let retained = published.violations(recomputed);
        if !retained.is_empty() {
            let mut flow = Flow::effect(Row::fixed(retained));
            flow.record_source(span, Via::RecursiveSummary);
            self.effect_rows
                .evidence
                .edges
                .entry(id)
                .or_default()
                .extend(flow.sources);
        }
    }

    pub(super) fn record_effect_problem(&mut self, id: FunctionId, excess: Fixed) {
        self.effect_rows
            .evidence
            .pending
            .push((self.diagnostics.len(), id, excess));
    }

    fn effect_note(
        &self,
        id: FunctionId,
        mut excess: Fixed,
    ) -> Option<(ast::DiagnosticNote, Fixed)> {
        let mut current = id;
        let mut seen = HashSet::new();
        let mut path = vec![self.functions[id].name.to_string()];
        let mut first = None;
        let mut reason = "declared effect";
        let mut details = Vec::new();
        while seen.insert(current) {
            let Some(edges) = self.effect_rows.evidence.edges.get(&current) else {
                break;
            };
            let Some(edge) = edges.iter().find(|edge| {
                !matches!(edge.via, Via::Local(f) if seen.contains(&f))
                    && !edge.effects.intersect(&excess).is_empty()
            }) else {
                break;
            };
            first.get_or_insert(edge.span);
            excess = excess.intersect(&edge.effects);
            let transferred = edge.from_input.intersect(&excess);
            if !transferred.is_empty() {
                details.push(format!(
                    "generic input permits {}",
                    self.describe_effects(&transferred)
                ));
            }
            if let Some(slot) = edge.after_slot {
                let slot = match slot {
                    hir::CallableTarget::Local(target) => {
                        let id = self.callable_function_id(target);
                        format!("virtual slot `{}`", self.functions[id].name)
                    }
                    _ => "imported virtual slot".to_string(),
                };
                details.push(format!("{slot} allows normal return"));
            }
            if edge.replaces && !excess.intersect(&Fixed::exceptions()).is_empty() {
                details.push("finally may replace a pending exception".to_string());
            }
            if let Some(key) = edge.nearby {
                let missing = excess.intersect(&Fixed::bindings());
                if !missing.is_empty() {
                    details.push(format!(
                        "provided {} does not satisfy {}",
                        self.type_name(key),
                        self.describe_effects(&missing)
                    ));
                }
            }
            let emission = edge.emissions.iter().find_map(|(input, output)| {
                let emitted = output.intersect(&excess);
                (!emitted.is_empty()).then(|| {
                    format!(
                        "input {} may emit {}",
                        self.describe_effects(input),
                        self.describe_effects(&emitted)
                    )
                })
            });
            let triggered = emission.is_some();
            details.extend(emission);
            match edge.via {
                Via::Local(next) => {
                    path.push(self.functions[next].name.to_string());
                    current = next;
                    if triggered {
                        reason = "conditional effect";
                        break;
                    }
                    if self
                        .effect_rows
                        .declarations
                        .get(&next)
                        .is_some_and(|d| d.specified.is_some() && !d.open)
                    {
                        break;
                    }
                }
                Via::Slot(slot) => {
                    path.push(self.functions[slot].name.to_string());
                    reason = "virtual slot";
                    break;
                }
                Via::Throw => {
                    reason = "throw";
                    break;
                }
                Via::Trap => {
                    reason = "implicit runtime check";
                    break;
                }
                Via::Binding => {
                    reason = "required binding";
                    break;
                }
                Via::Imported => {
                    reason = "imported contract";
                    break;
                }
                Via::ImportedSlot => {
                    reason = "imported virtual slot";
                    break;
                }
                Via::RecursiveSummary => {
                    reason = "conservative recursive upper bound";
                    break;
                }
                Via::Indirect => {
                    reason = "function value";
                    break;
                }
            }
        }
        details.insert(0, reason.to_string());
        let note = ast::DiagnosticNote::at(
            DiagnosticCode::N0001,
            *self.function_files.get(&id)?,
            first?,
            format!(
                "possible effect path through {} ({})",
                path.join(" -> "),
                details.join(", ")
            ),
        );
        Some((note, excess))
    }

    pub(super) fn finish_effect_notes(&mut self, contracts: &Contracts) {
        for (index, id, excess) in std::mem::take(&mut self.effect_rows.evidence.pending) {
            if let Some((note, _)) = self.effect_note(id, excess) {
                self.diagnostics[index].notes.push(note);
            }
        }
        for (id, function) in self.functions.iter() {
            let maximum = match function.name.as_str() {
                "main" => {
                    let row = contracts[&Node::Function(id)].row.max();
                    let required = row.requirements(|key| self.is_required_effect(*key));
                    if required.is_empty() {
                        row.intersect(&Fixed::exceptions())
                    } else {
                        required
                    }
                }
                "appInit" => contracts[&Node::Function(id)].row.max(),
                _ => continue,
            };
            // A path only explains the intersection of its edges. Report one
            // witness per remaining region without duplicating shared causes.
            let mut remaining = maximum.clone();
            let mut notes = Vec::new();
            while !remaining.is_empty()
                && let Some((mut note, covered)) = self.effect_note(id, remaining.clone())
            {
                if covered != maximum {
                    note.message
                        .push_str(&format!(" for {}", self.describe_effects(&covered)));
                }
                notes.push(note);
                remaining = remaining.minus(&covered);
            }
            if !notes.is_empty() {
                self.effect_rows.entry_notes.insert(id, notes);
            }
        }
        self.effect_rows.evidence.edges.clear();
    }
}
