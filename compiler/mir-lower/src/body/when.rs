use super::*;

mod conditions;
use conditions::ArmMatch;

impl BodyLowerer<'_> {
    pub(super) fn lower_when(
        &mut self,
        when: &hir::When,
        span: Span,
        out: &mut Vec<smir::Statement>,
    ) {
        match when {
            hir::When::Subject {
                subject,
                arms,
                fallback,
            } => {
                let ty = self.lower_type(subject.ty);
                let init = self.lower_expr(subject);
                self.drain_prelude(span, out);
                let local = self.new_hidden("when", ty.clone(), false);
                out.push(smir::Statement {
                    debug_origin: Default::default(),
                    kind: smir::StatementKind::ValDecl { local, init },
                    span,
                });
                let subject = (local, ty);
                out.extend(
                    self.lower_arms(arms, fallback, span, |this, condition, span| {
                        this.lower_subject_condition(condition, &subject, span)
                    }),
                );
            }
            hir::When::Conditions { arms, fallback } => {
                out.extend(
                    self.lower_arms(
                        arms,
                        fallback,
                        span,
                        |this, condition, span| match condition {
                            hir::WhenPredicate::Predicate(predicate) => {
                                this.lower_when_predicate(predicate, span)
                            }
                            hir::WhenPredicate::Always => ArmMatch::Always,
                        },
                    ),
                );
            }
        }
    }

    /// Conditions and guards retain their source order; only the final edge
    /// uses the checked fallback category.
    fn lower_arms<C, P>(
        &mut self,
        arms: &[hir::WhenArm<C>],
        fallback: &hir::WhenFallback<P>,
        fallback_span: Span,
        condition: impl Copy + Fn(&mut Self, &C, Span) -> ArmMatch,
    ) -> Vec<smir::Statement> {
        let Some((arm, rest)) = arms.split_first() else {
            return match fallback {
                hir::WhenFallback::Else(body) => self.lower_statements(body),
                hir::WhenFallback::Fallthrough => Vec::new(),
                hir::WhenFallback::Impossible(_) => vec![smir::Statement {
                    debug_origin: Default::default(),
                    kind: smir::StatementKind::Unreachable,
                    span: fallback_span,
                }],
            };
        };
        let mut scope = None;
        let mut matched = Vec::new();
        let mut steps = match condition(self, &arm.condition, arm.span) {
            ArmMatch::Always => Vec::new(),
            ArmMatch::Predicate { mut setup, value } if arm.guard.is_none() => {
                let then_body = self.lower_statements(&arm.body);
                let next = self.lower_arms(rest, fallback, fallback_span, condition);
                setup.push(smir::Statement {
                    debug_origin: Default::default(),
                    kind: smir::StatementKind::If {
                        cond: value,
                        then_body,
                        else_body: non_empty(next),
                    },
                    span: arm.span,
                });
                return setup;
            }
            ArmMatch::Predicate { setup, value } => vec![
                smir::PatternDecisionStep::Statements(setup),
                smir::PatternDecisionStep::Test(value),
            ],
            ArmMatch::Pattern { steps, bindings } => {
                scope = Some(self.enter_debug_scope(arm.span));
                for binding in &bindings {
                    if let smir::StatementKind::ValDecl { local, .. } = binding.kind {
                        self.bind_debug_local(local);
                    }
                }
                matched = bindings;
                steps
            }
        };
        if let Some(guard) = &arm.guard {
            matched.extend(self.lower_statements(&guard.setup));
            let value = self.lower_expr(&guard.condition);
            self.drain_prelude(arm.span, &mut matched);
            if !matched.is_empty() {
                steps.push(smir::PatternDecisionStep::Statements(std::mem::take(
                    &mut matched,
                )));
            }
            steps.push(smir::PatternDecisionStep::Test(value));
        }
        matched.extend(self.lower_statements(&arm.body));
        if let Some(parent) = scope {
            self.debug_scope = parent;
        }
        if steps.is_empty() {
            return matched;
        }
        let else_body = self.lower_arms(rest, fallback, fallback_span, condition);
        vec![smir::Statement {
            debug_origin: Default::default(),
            kind: smir::StatementKind::PatternDecision(smir::PatternDecision {
                steps,
                then_body: matched,
                else_body,
            }),
            span: arm.span,
        }]
    }
}
