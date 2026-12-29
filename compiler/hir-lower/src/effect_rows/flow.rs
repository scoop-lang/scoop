//! A gate limits every outgoing edge, including jumps and returned values.
//! Ordinary effects that have already happened survive abrupt cleanup.
use super::*;

#[derive(Clone)]
pub(super) struct Flow {
    pub(super) sources: Vec<evidence::Source>,
    pub(super) slot_return: Option<hir::CallableTarget>,
    pub(super) row: Row,
    pub(super) fall: Cond,
    pub(super) value: Value,
    pub(super) returns: Vec<(Cond, Value)>,
    breaks: BTreeMap<hir::LoopId, Cond>,
    continues: BTreeMap<hir::LoopId, Cond>,
    // A direct rethrow carries the original hit set. It must skip exactly
    // the gate of the catch that produced it, even in a recursive component.
    rethrows: BTreeMap<hir::LocalId, Row>,
}

impl Flow {
    pub(super) fn pure() -> Self {
        Self {
            sources: Vec::new(),
            slot_return: None,
            row: Row::empty(),
            fall: Cond::always(),
            value: Value::Plain,
            returns: Vec::new(),
            breaks: BTreeMap::new(),
            continues: BTreeMap::new(),
            rethrows: BTreeMap::new(),
        }
    }
    pub(super) fn effect(row: Row) -> Self {
        Self {
            row,
            ..Self::pure()
        }
    }
    pub(super) fn value(value: Value) -> Self {
        Self {
            value,
            ..Self::pure()
        }
    }
    pub(super) fn dead() -> Self {
        Self {
            fall: Cond::never(),
            value: Value::Bottom,
            ..Self::pure()
        }
    }
    fn reach(&self) -> Cond {
        let mut result = self.fall.or(&self.row.hits(&Fixed::exceptions()));
        for c in self
            .breaks
            .values()
            .chain(self.continues.values())
            .chain(self.returns.iter().map(|(g, _)| g))
        {
            result = result.or(c);
        }
        for row in self.rethrows.values() {
            result = result.or(&row.hits(&Fixed::exceptions()));
        }
        result
    }
    pub(super) fn gate(mut self, g: &Cond, mode: Mode) -> Self {
        if g.is_never() {
            return Self::dead();
        }
        if mode == Mode::Stable && g.is_always() {
            return self;
        }
        self.row = self.row.gate(g, mode);
        self.fall = self.fall.gate(g, mode);
        for cond in self
            .breaks
            .values_mut()
            .chain(self.continues.values_mut())
            .chain(self.returns.iter_mut().map(|(c, _)| c))
        {
            *cond = cond.gate(g, mode);
        }
        for row in self.rethrows.values_mut() {
            *row = row.gate(g, mode);
        }
        self
    }

    fn append(&mut self, mut other: Self) {
        self.row = self.row.union(&other.row);
        self.sources.append(&mut other.sources);
        self.returns.append(&mut other.returns);
        for (lhs, rhs) in [
            (&mut self.breaks, other.breaks),
            (&mut self.continues, other.continues),
        ] {
            for (id, g) in rhs {
                lhs.entry(id)
                    .and_modify(|old| *old = old.or(&g))
                    .or_insert(g);
            }
        }
        for (id, r) in other.rethrows {
            self.rethrows
                .entry(id)
                .and_modify(|old| *old = old.union(&r))
                .or_insert(r);
        }
    }
    pub(super) fn then(mut self, next: Self, mode: Mode) -> Self {
        let mut next = next.gate(&self.fall, mode);
        if let Some(slot) = self.slot_return {
            next.note_slot_return(slot);
        }
        self.slot_return = next.slot_return.or(self.slot_return);
        self.value = next.value.clone();
        self.fall = next.fall.clone();
        self.append(next);
        self
    }
    fn branch(mut self, other: Self) -> Self {
        if self.slot_return != other.slot_return {
            self.slot_return = None;
        }
        self.fall = self.fall.or(&other.fall);
        self.value = Value::Plain;
        self.append(other);
        self
    }
    fn resume(mut self, mut cleanup: Self, mode: Mode) -> Self {
        let enter = self.reach();
        let done = self.row.minus(&Fixed::exceptions());
        self.row = self.row.intersect(&Fixed::exceptions());
        // An abrupt finally shadows exceptions, but not markers and
        // bindings already used before entering the cleanup.
        let mut sources = std::mem::take(&mut self.sources);
        if !cleanup.sources.is_empty() && (!self.row.is_empty() || !self.rethrows.is_empty()) {
            cleanup.mark_replacement();
        }
        let mut resumed = self.gate(&cleanup.fall, mode);
        resumed.sources.append(&mut sources);
        if cleanup.fall.is_never() {
            resumed.remove_sources(&Fixed::exceptions());
        }
        resumed.row = resumed.row.union(&done);
        cleanup.fall = Cond::never();
        resumed.append(cleanup.gate(&enter, mode));
        resumed
    }
}

pub(super) struct Walk<'a> {
    pub(super) lower: &'a mut Lowerer,
    pub(super) functions: &'a Contracts,
    pub(super) locals: &'a la_arena::Arena<hir::Local>,
    pub(super) captures: &'a Environment,
    pub(super) values: Environment,
    pub(super) constructor_params: HashMap<hir::ConstructorParamId, Value>,
    pub(super) edges: HashSet<Node>,
    pub(super) binding_access: Vec<wire::BindingAccess>,
    pub(super) reads: HashSet<ValueSource>,
    pub(super) mode: Mode,
    pub(super) check: bool,
    pub(super) result: Option<Value>,
    pub(super) pending_proofs: Option<(FunctionId, &'a [hir::Statement])>,
    pub(super) proofs: Option<std::rc::Rc<facts::Proofs>>,
    caught: HashMap<hir::LocalId, Row>,
    pub(super) path: Cond,
}

impl<'a> Walk<'a> {
    pub(super) fn new(
        lower: &'a mut Lowerer,
        functions: &'a Contracts,
        locals: &'a la_arena::Arena<hir::Local>,
        captures: &'a Environment,
        mode: Mode,
        check: bool,
    ) -> Self {
        Self {
            lower,
            functions,
            locals,
            captures,
            mode,
            check,
            values: HashMap::new(),
            constructor_params: HashMap::new(),
            edges: HashSet::new(),
            binding_access: Vec::new(),
            reads: HashSet::new(),
            pending_proofs: None,
            proofs: None,
            caught: HashMap::new(),
            path: Cond::always(),
            result: None,
        }
    }

    pub(super) fn problem(&mut self, code: DiagnosticCode, span: Span, message: String) {
        if self.check {
            self.lower.error(code, span, message);
        }
    }

    pub(super) fn block(&mut self, statements: &[hir::Statement]) -> Flow {
        self.prefix(statements, &[])
    }

    // Defaults and constructor initializers keep their result expressions
    // separate from the prefix but share one set of local bindings.
    pub(super) fn prefix(&mut self, statements: &[hir::Statement], tail: &[hir::Expr]) -> Flow {
        if self.proofs.is_none() && self.pending_proofs.is_none() {
            self.prepare_proofs(None, statements, tail);
        }
        let saved = self.path.clone();
        let mut flow = Flow::pure();
        for statement in statements {
            self.path = flow.fall.gate(&saved, self.mode);
            let next = self.statement(statement);
            flow = flow.then(next, self.mode);
        }
        self.path = saved;
        flow
    }

    fn gated_block(&mut self, statements: &[hir::Statement], condition: &Cond) -> Flow {
        let saved = self.path.clone();
        self.path = condition.gate(&saved, self.mode);
        let flow = self.block(statements);
        self.path = saved;
        flow
    }

    pub(super) fn check_value(&mut self, actual: &Value, expected: &Value, span: Span) {
        if self.check && !actual.fits(expected) {
            self.problem(
                DiagnosticCode::E1132,
                span,
                format!(
                    "function value {} does not satisfy the required effect contract {}",
                    actual.describe(self.lower),
                    expected.describe(self.lower)
                ),
            );
        }
    }

    pub(super) fn bind(&mut self, local: hir::LocalId, actual: Value, span: Span) {
        let variable = &self.locals[local];
        let binding = variable.binding;
        let expected = self
            .lower
            .effect_rows
            .locals
            .get(&binding)
            .cloned()
            .or_else(|| {
                (variable.mutable
                    && matches!(
                        variable.definition,
                        hir::LocalValueDefinitionSite::Source(_)
                    ))
                .then(|| self.lower.erased_value(variable.ty))
            });
        let value = if let Some(expected) = expected {
            self.check_value(&actual, &expected, span);
            expected
        } else if matches!(
            variable.definition,
            hir::LocalValueDefinitionSite::Synthetic
        ) {
            // Discovery starts with unsolved callees that have no normal
            // exit yet. Preserve the source of a later call argument while
            // collecting fixed requirements. Real rounds use normal flow.
            let next = if self.lower.effect_rows.instances.collect_limits {
                actual
            } else {
                actual.delivered(&self.path, self.mode)
            };
            let previous = self
                .values
                .get(&ValueSource::Local(binding))
                .cloned()
                .unwrap_or(Value::Bottom);
            previous.join(&next).unwrap_or_else(|| {
                self.problem(
                    DiagnosticCode::E1132,
                    span,
                    format!("branches require an explicit common function effect contract for {} and {}",previous.describe(self.lower),next.describe(self.lower)),
                );
                self.lower.erased_value(variable.ty)
            })
        } else {
            actual
        };
        self.values.insert(ValueSource::Local(binding), value);
    }

    fn pattern(&mut self, p: &hir::Pattern, value: &Value, span: Span) {
        match p {
            hir::Pattern::Binding { local } => self.bind(*local, value.clone(), span),
            hir::Pattern::Tuple(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.pattern(item, &value.field(i), span);
                }
            }
            hir::Pattern::Variant {
                application,
                fields,
            } => {
                for (index, item) in fields {
                    let payload = self.variant_payload(*application, *index as usize, value);
                    self.pattern(item, &payload, span);
                }
            }
            hir::Pattern::Struct { fields, .. } => {
                for (i, item) in fields {
                    self.pattern(item, &value.field(*i as usize), span);
                }
            }
            hir::Pattern::Literal { .. } | hir::Pattern::Wildcard => {}
        }
    }

    fn statement(&mut self, s: &hir::Statement) -> Flow {
        use hir::StatementKind as S;
        match &s.kind {
            S::Expr(e) => self.expr(e),
            S::LocalFunction(_) => Flow::pure(),
            S::ContextScope { value, body } => self.expr(value).then(self.block(body), self.mode),
            S::EffectScope { keys, body } => {
                let mut flow = self.block(body);
                for key in keys {
                    let label = self.lower.effect_label(*key);
                    flow.row = flow.row.minus(&label);
                    flow.remove_sources(&label);
                    if self.check && self.lower.is_payload_effect(*key) {
                        flow.note_nearby_binding(*key);
                    }
                }
                flow
            }
            S::ValDecl { pattern, init } => {
                let flow = self.expr(init);
                self.pattern(pattern, &flow.value, s.span);
                flow
            }
            S::Assign { target, value } => {
                use hir::AssignTarget as A;
                let mut element = None;
                let mut flow = match target {
                    A::Field { receiver, .. } => self.expr(receiver),
                    A::Index { array, index } => {
                        let array = self.expr(array);
                        element = Some(array.value.field(0));
                        array.then(self.expr(index), self.mode)
                    }
                    _ => Flow::pure(),
                };
                let rhs = self.expr(value);
                if let Some(expected) = element {
                    self.check_value(&rhs.value, &expected, value.span);
                }
                match target {
                    A::Local(local) => self.bind(*local, rhs.value.clone(), s.span),
                    A::Global(id) => {
                        let property = self.lower.globals[*id].property;
                        if !self.infer_initializer(property, &rhs.value, s.span) {
                            let expected = self.global_value(*id);
                            self.check_value(&rhs.value, &expected, s.span);
                        }
                    }
                    A::Field { field, receiver } => {
                        if let hir::FieldRef::ClassField { owner, .. } = *field {
                            self.project_parent(receiver.ty, owner, &mut flow.value, s.span);
                        }
                        if !self.infer_field_write(field, &rhs.value, s.span) {
                            let expected =
                                self.receiver_field_value(&flow.value, field, true, s.span);
                            self.check_value(&rhs.value, &expected, s.span);
                        }
                    }
                    A::InitializingClassField { field, .. }
                        if !self.infer_field_initializer(*field, &rhs.value, s.span) =>
                    {
                        let expected = self.initializing_field_value(*field);
                        self.check_value(&rhs.value, &expected, s.span);
                    }
                    _ => {}
                }
                flow = flow.then(rhs, self.mode);
                if let A::Index { array, index } = target
                    && !self.proven_store(array, index)
                {
                    flow = flow.then(self.implicit(Trap::Bounds, s.span), self.mode);
                }
                flow
            }
            S::Return { value } => {
                let mut flow = self.expr(value);
                if let Some(expected) = self.result.clone() {
                    self.check_value(&flow.value, &expected, value.span);
                }
                flow.returns.push((
                    std::mem::replace(&mut flow.fall, Cond::never()),
                    flow.value.clone(),
                ));
                flow
            }
            S::Break { target } | S::Continue { target } => {
                let mut flow = Flow::dead();
                let jumps = if matches!(s.kind, S::Break { .. }) {
                    &mut flow.breaks
                } else {
                    &mut flow.continues
                };
                jumps.insert(*target, Cond::always());
                flow
            }
            S::If {
                cond,
                then_body,
                else_body,
            } => {
                let condition = self.expr(cond);
                let left = self.block(then_body);
                let right = self.block(else_body.as_deref().unwrap_or_default());
                let branch = match cond.kind {
                    hir::ExprKind::BoolLiteral(true) => left,
                    hir::ExprKind::BoolLiteral(false) => right,
                    _ => left.branch(right),
                };
                condition.then(branch, self.mode)
            }
            S::While {
                loop_kind,
                target,
                condition_setup,
                cond,
                body,
            } => {
                let test = self.block(condition_setup).then(self.expr(cond), self.mode);
                let mut body = self.block(body);
                if let Some(g) = body.continues.remove(target) {
                    body.fall = body.fall.or(&g);
                }
                let always = matches!(cond.kind, hir::ExprKind::BoolLiteral(true));
                let never = matches!(cond.kind, hir::ExprKind::BoolLiteral(false));
                // All entries through a back edge are subsets of the first
                // entry. Mutable slots have fixed contracts at that entry.
                let mut out = if *loop_kind == hir::LoopKind::DoWhile {
                    let mut out = body.then(test, self.mode);
                    if always {
                        out.fall = Cond::never();
                    }
                    out
                } else if never {
                    test
                } else {
                    let exit = if always {
                        Cond::never()
                    } else {
                        test.fall.clone()
                    };
                    let mut out = test.then(body, self.mode);
                    out.fall = exit;
                    out
                };
                if let Some(g) = out.breaks.remove(target) {
                    out.fall = out.fall.or(&g);
                }
                out.continues.remove(target);
                out
            }
            S::When(w) => self.when(w),
            S::Try(t) => self.try_statement(t),
            S::Throw(value) => {
                let operand = self.expr(value);
                let mut raised = Flow::dead();
                if let hir::ExprKind::Local(local) = value.kind
                    && let Some(hit) = self.caught.get(&local)
                {
                    raised.rethrows.insert(local, hit.clone());
                } else {
                    raised.row = Row::fixed(self.lower.exception_set(
                        value.ty,
                        matches!(value.kind, hir::ExprKind::ClassInit { .. }),
                    ));
                }
                if self.check && !raised.row.is_empty() {
                    let site = match value.origin {
                        hir::ExpressionOrigin::Instantiated(origin) => origin.evaluation.span,
                        hir::ExpressionOrigin::Definition(_) => s.span,
                    };
                    raised.record_throw(site);
                }
                operand.then(raised, self.mode)
            }
            S::MemberRequirementCall(call) => self.member_call(call, s.span),
            S::InitializationEnsure(id) => self.initialization(*id, s.span),
            S::GenericDelegateEnsure(_) => self.implicit(Trap::State, s.span),
        }
    }

    fn when(&mut self, w: &hir::When) -> Flow {
        let input = w.subject().map_or_else(Flow::pure, |e| self.expr(e));
        let mut pending = Flow::pure();
        let mut branches = Flow::dead();
        for arm in w.arms() {
            let mut irrefutable = false;
            let test = match arm.condition {
                hir::WhenConditionRef::Case(pattern) => {
                    self.pattern(pattern, &input.value, arm.span);
                    irrefutable = matches!(
                        pattern,
                        hir::Pattern::Binding { .. } | hir::Pattern::Wildcard
                    );
                    Flow::pure()
                }
                hir::WhenConditionRef::Predicate(g) => self
                    .block(&g.setup)
                    .then(self.expr(&g.condition), self.mode),
                hir::WhenConditionRef::Always => {
                    irrefutable = true;
                    Flow::pure()
                }
            };
            pending = pending.then(test, self.mode);
            let guard = arm.guard.map_or_else(Flow::pure, |g| {
                self.block(&g.setup)
                    .then(self.expr(&g.condition), self.mode)
            });
            let body = self.block(arm.body);
            let action = guard
                .clone()
                .then(body, self.mode)
                .gate(&pending.fall, self.mode);
            branches = branches.branch(action);
            if irrefutable {
                pending = pending.then(guard, self.mode);
                if arm.guard.is_none() {
                    pending.fall = Cond::never();
                }
            }
        }
        let fallback = match w.fallback() {
            hir::WhenFallbackRef::Else(stmts) => self.block(stmts),
            hir::WhenFallbackRef::Fallthrough => Flow::pure(),
            hir::WhenFallbackRef::Impossible(_) => Flow::dead(),
        };
        input.then(
            branches.branch(pending.then(fallback, self.mode)),
            self.mode,
        )
    }

    fn try_statement(&mut self, t: &hir::Try) -> Flow {
        let mut pending = self.block(&t.body);
        let mut remaining = pending.row.intersect(&Fixed::exceptions());
        pending.row = pending.row.minus(&Fixed::exceptions());
        let mut handlers = Flow::dead();
        let mut original = std::mem::take(&mut pending.rethrows);
        for catch in &t.catches {
            let family = self.lower.exception_set(catch.ty, false);
            let mut hit = remaining.intersect(&family);
            remaining = remaining.minus(&family);
            for origins in original.values_mut() {
                hit = hit.union(&origins.intersect(&family));
                *origins = origins.minus(&family);
            }
            let gate = hit.hits(&Fixed::exceptions());
            self.caught.insert(catch.local, hit);
            let mut handler = self.gated_block(&catch.body, &gate);
            self.caught.remove(&catch.local);
            let rethrow = handler.rethrows.remove(&catch.local);
            handler = handler.gate(&gate, self.mode);
            if let Some(hit) = rethrow {
                handler.row = handler.row.union(&hit);
            }
            pending.remove_sources(&family);
            handlers = handlers.branch(handler);
        }
        for (id, origins) in original {
            pending
                .rethrows
                .entry(id)
                .and_modify(|old| *old = old.union(&origins))
                .or_insert(origins);
        }
        pending.row = pending.row.union(&remaining);
        pending = pending.branch(handlers);
        if let Some(finally) = &t.finally_body {
            pending = pending.resume(self.block(finally), self.mode);
        }
        pending
    }
}
