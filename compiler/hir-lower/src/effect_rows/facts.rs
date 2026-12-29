//! The typed body has its own control-flow fixed point. It never reads a
//! provisional row or a normal-return summary from an effect component.
use super::*;
use crate::stmt::smart_flow::LocalAnalysis;
use hir::{Expr, ExprKind as E, LocalId as Local};
use std::rc::Rc;

mod conditions;
mod getters;
use getters::{Getter, core_getter};
mod ranges;

// Both origins are needed for default arguments instantiated into the same
// body. Duplicate occurrences (including repeated visits to a finally) must
// agree on safety. The operands themselves are compared by typed local id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Site {
    context: hir::SourceContextId,
    definition: Span,
    evaluation: Span,
    operation: Operation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Operation {
    Divide(Local),
    Index(Local, Option<Local>),
    Unwrap(Local),
    Cast(Local, TypeId),
}

impl Site {
    fn new(expr: &Expr, operation: Operation) -> Self {
        let origin = expr.origin.concrete();
        Self {
            context: origin.definition.context,
            definition: origin.definition.span,
            evaluation: origin.evaluation.span,
            operation,
        }
    }

    fn index(site: &Expr, array: &Expr, index: &Expr) -> Option<Self> {
        let offset = if zero(index) {
            None
        } else {
            Some(local(index)?)
        };
        Some(Self::new(site, Operation::Index(local(array)?, offset)))
    }

    fn expression(state: &Lowerer, expr: &Expr) -> Option<Self> {
        let operation = match &expr.kind {
            E::IntegerOperation(op @ hir::IntegerExpression::Binary { rhs, .. })
                if op.is_managed() =>
            {
                Operation::Divide(local(rhs)?)
            }
            E::MethodCall { .. } => return getters::index_wrapper(state, expr),
            E::Index {
                receiver, index, ..
            }
            | E::ArraySet {
                receiver, index, ..
            } => return Self::index(expr, receiver, index),
            E::Unwrap {
                operand,
                trap_on_none: true,
            } => Operation::Unwrap(local(operand)?),
            E::Cast {
                operand,
                check_ty,
                optional: false,
            } => Operation::Cast(local(operand)?, *check_ty),
            _ => return None,
        };
        Some(Self::new(expr, operation))
    }
}

#[derive(Default)]
pub(super) struct Proofs {
    safe: HashMap<Site, bool>,
}

struct Analysis<'a> {
    locals: &'a la_arena::Arena<hir::Local>,
    proofs: Proofs,
    has_mutable: bool,
}

impl Walk<'_> {
    pub(super) fn prepare_proofs(
        &mut self,
        owner: Option<FunctionId>,
        statements: &[hir::Statement],
        tail: &[Expr],
    ) {
        if let Some(proofs) = owner.and_then(|id| self.lower.effect_rows.proofs.get(&id)) {
            self.proofs = Some(Rc::clone(proofs));
            return;
        }
        let analysis = Analysis {
            locals: self.locals,
            proofs: Proofs::default(),
            has_mutable: self.locals.iter().any(|(_, local)| local.mutable),
        };
        let result = self
            .lower
            .analyze_locals(analysis, Facts::default(), statements, tail);
        let proofs = Rc::new(result.proofs);
        if let Some(id) = owner {
            self.lower.effect_rows.proofs.insert(id, Rc::clone(&proofs));
        }
        self.proofs = Some(proofs);
    }

    fn safe_site(&mut self, site: Option<Site>) -> bool {
        let Some(site) = site else { return false };
        // Bodies that have no potentially provable operations do not need
        // a control-flow solution. Solve the entire typed body once, when
        // its first operation needs the answer, independently of row state.
        if let Some((id, statements)) = self.pending_proofs.take() {
            self.prepare_proofs(Some(id), statements, &[]);
        }
        self.proofs
            .as_ref()
            .is_some_and(|proofs| proofs.safe.get(&site) == Some(&true))
    }

    pub(super) fn proven_store(&mut self, array: &Expr, index: &Expr) -> bool {
        self.safe_site(Site::index(index, array, index))
    }

    pub(super) fn proven(&mut self, expr: &Expr) -> bool {
        match &expr.kind {
            // Signed MIN / -1 and MIN % -1 are defined in Scoop.
            E::IntegerOperation(hir::IntegerExpression::Binary { rhs, .. }) if matches!(rhs.kind, E::IntegerLiteral(n) if n.raw_bits() != 0) => {
                true
            }
            E::Unwrap { operand, .. } if known_some(self.lower, operand) => true,
            _ => self.safe_site(Site::expression(self.lower, expr)),
        }
    }
}

fn local(expr: &Expr) -> Option<Local> {
    match &expr.kind {
        E::Local(id) => Some(*id),
        E::Box(inner) | E::Unbox(inner) | E::Upcast(inner) => local(inner),
        _ => None,
    }
}

fn zero(expr: &Expr) -> bool {
    matches!(expr.kind, E::IntegerLiteral(n) if n.raw_bits() == 0)
}

fn known_some(state: &Lowerer, value: &Expr) -> bool {
    match &value.kind {
        E::SomeWrap(_) => true,
        E::VariantConstruct { variant, .. } => {
            state.as_option(value.ty).is_some() && option_variant(state, variant.variant, true)
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Fact {
    Nonzero(Local),
    Nonnegative(Local),
    Zero(Local),
    Nonempty(Local),
    BelowLength(Local, Local),
    Present(Local),
    Checked(Local, TypeId),
    Length(Local, Local),
    Range(Local, Local),
    Iterator(Local, Local),
    ElementOption(Local, Local),
}

impl Fact {
    fn mentions(self, test: impl Fn(Local) -> bool) -> bool {
        use Fact::*;
        match self {
            Nonzero(id)
            | Nonnegative(id)
            | Zero(id)
            | Nonempty(id)
            | Present(id)
            | Checked(id, _) => test(id),
            BelowLength(a, b)
            | Length(a, b)
            | Range(a, b)
            | Iterator(a, b)
            | ElementOption(a, b) => test(a) || test(b),
        }
    }
}

type Known = imbl::HashSet<Fact>;
type Outcomes = [Option<Known>; 2];

#[derive(Default, Clone, PartialEq, Eq)]
struct Facts {
    known: Known,
    copies: imbl::HashMap<Local, Local>,
    // Each outcome of a saved Boolean has its own implications. This also
    // covers a short-circuit expression split into two synthetic definitions.
    guards: imbl::HashMap<Local, Outcomes>,
    exposed: imbl::HashSet<Local>,
}

impl Facts {
    fn source(&self, id: Local) -> Local {
        self.copies.get(&id).copied().unwrap_or(id)
    }

    fn copy(&mut self, id: Local, source: Local) {
        if id != source && !self.exposed.contains(&id) && !self.exposed.contains(&source) {
            self.copies.insert(id, source);
        }
    }

    fn prove(&self, op: Operation) -> bool {
        use Fact::*;
        match op {
            Operation::Divide(id) => self.known.contains(&Nonzero(self.source(id))),
            Operation::Index(array, index) => {
                let array = self.source(array);
                match index.map(|i| self.source(i)) {
                    Some(i) if !self.known.contains(&Zero(i)) => {
                        self.known.contains(&Nonnegative(i))
                            && self.known.contains(&BelowLength(i, array))
                    }
                    _ => self.known.contains(&Nonempty(array)),
                }
            }
            Operation::Unwrap(id) => self.known.contains(&Present(self.source(id))),
            Operation::Cast(id, ty) => self.known.contains(&Checked(self.source(id), ty)),
        }
    }

    fn add(&mut self, fact: Fact) {
        if !fact.mentions(|id| self.exposed.contains(&id)) {
            self.known.insert(fact);
        }
    }

    fn forget(&mut self, invalid: impl Fn(Local) -> bool + Copy) {
        self.copies
            .retain(|id, source| !invalid(*id) && !invalid(*source));
        self.known.retain(|fact| !fact.mentions(invalid));
        self.guards.retain(|id, _| !invalid(*id));
        for (_, outcomes) in self.guards.iter_mut() {
            for facts in outcomes.iter_mut().flatten() {
                facts.retain(|fact| !fact.mentions(invalid));
            }
        }
    }

    fn merge(mut self, other: Self) -> Self {
        if !self.copies.ptr_eq(&other.copies) {
            self.copies
                .retain(|id, source| other.copies.get(id) == Some(source));
        }
        if !self.known.ptr_eq(&other.known) {
            self.known.retain(|f| other.known.contains(f));
        }
        self.exposed.extend(other.exposed);
        if self.guards.ptr_eq(&other.guards) {
            return self;
        }
        self.guards.retain(|id, _| other.guards.contains_key(id));
        for (id, outcomes) in self.guards.iter_mut() {
            for (left, right) in outcomes.iter_mut().zip(&other.guards[id]) {
                match (&mut *left, right) {
                    (Some(lhs), Some(rhs)) if !lhs.ptr_eq(rhs) => lhs.retain(|f| rhs.contains(f)),
                    (None, Some(rhs)) => *left = Some(rhs.clone()),
                    _ => {}
                }
            }
        }
        self
    }
}

impl Analysis<'_> {
    fn observe(&mut self, facts: &Facts, site: Site) {
        let safe = facts.prove(site.operation);
        self.proofs
            .safe
            .entry(site)
            .and_modify(|old| *old &= safe)
            .or_insert(safe);
    }

    fn invalidate_mutable(&self, facts: &mut Facts) {
        if self.has_mutable {
            facts.forget(|id| self.locals[id].mutable);
        }
    }
}

impl LocalAnalysis for Analysis<'_> {
    type Facts = Facts;

    fn join(&mut self, _: &mut Lowerer, left: Facts, right: Facts) -> Facts {
        left.merge(right)
    }

    fn branch(
        &mut self,
        state: &mut Lowerer,
        facts: Facts,
        value: &Expr,
        outcome: bool,
    ) -> Option<Facts> {
        self.refine(state, facts, value, outcome)
    }

    fn read(&mut self, state: &mut Lowerer, facts: &mut Facts, value: &Expr, check_reads: bool) {
        let operation = Site::expression(state, value);
        if check_reads && let Some(site) = operation {
            self.observe(facts, site);
        }
        if operation.is_some()
            || core_getter(state, value).is_some()
            || conditions::compared_to_none(state, value).is_some()
        {
            return;
        }
        match value.kind {
            E::AddressOf(hir::Place::Local(id)) => {
                facts.forget(|local| local == id);
                facts.exposed.insert(id);
            }
            E::Call { .. }
            | E::MethodCall { .. }
            | E::DirectSuperMethodCall { .. }
            | E::CallableCall { .. }
            | E::NativePointerCall { .. }
            | E::ClassInit { .. }
            | E::StructInit { .. }
            | E::ArrayGenerate { .. }
            | E::PtrStore { .. } => self.invalidate_mutable(facts),
            _ => {}
        }
    }

    fn before_operation(
        &mut self,
        facts: &mut Facts,
        statement: &hir::Statement,
        check_reads: bool,
    ) {
        if let hir::StatementKind::Assign {
            target: hir::AssignTarget::Index { array, index },
            ..
        } = &statement.kind
        {
            if check_reads && let Some(site) = Site::index(index, array, index) {
                self.observe(facts, site);
            }
        } else {
            self.invalidate_mutable(facts);
        }
    }

    fn write(
        &mut self,
        state: &mut Lowerer,
        facts: &mut Facts,
        id: Local,
        value: Option<&Expr>,
        assignment: Option<Span>,
    ) {
        // A new binding cannot have incoming facts. Even on a loop
        // backedge the header intersects with the path before declaration.
        if assignment.is_some() {
            facts.forget(|x| x == id);
        }
        let Some(value) = value else { return };
        if facts.exposed.contains(&id) || (assignment.is_some() && self.locals[id].mutable) {
            return;
        }
        if value.ty == state.boolean && !self.locals[id].mutable {
            let guards = [false, true].map(|outcome| {
                self.refine(state, facts.clone(), value, outcome)
                    .map(|f| f.known)
            });
            if guards
                .iter()
                .any(|guard| guard.as_ref() != Some(&facts.known))
            {
                facts.guards.insert(id, guards);
            }
        }
        if let Some(source) = local(value) {
            let source = facts.source(source);
            facts.copy(id, source);
        } else if let E::IntegerLiteral(n) = value.kind {
            if n.raw_bits() == 0 {
                facts.add(Fact::Zero(id));
                facts.add(Fact::Nonnegative(id));
            } else {
                facts.add(Fact::Nonzero(id));
            }
        } else if let Some(a) = match &value.kind {
            E::ArrayLen(array) => local(array),
            _ => core_getter(state, value).and_then(|(kind, array)| {
                matches!(kind, Getter::Length)
                    .then(|| local(array))
                    .flatten()
            }),
        } {
            facts.add(Fact::Length(id, facts.source(a)));
            facts.add(Fact::Nonnegative(id));
        } else if known_some(state, value) {
            facts.add(Fact::Present(id));
        } else if matches!(&value.kind, E::ArrayLiteral(items) if !items.is_empty()) {
            facts.add(Fact::Nonempty(id));
        }
        self.range_step(state, facts, id, value);
    }

    fn match_case(
        &mut self,
        state: &mut Lowerer,
        facts: &mut Facts,
        subject: &Expr,
        pattern: &hir::Pattern,
        matched: bool,
    ) {
        let Some(id) = local(subject) else {
            return;
        };
        match pattern {
            hir::Pattern::Variant { application, .. } if state.as_option(subject.ty).is_some() => {
                if option_variant(state, application.variant, matched) {
                    facts.add(Fact::Present(facts.source(id)));
                }
            }
            hir::Pattern::Binding { local } if matched => {
                facts.copy(*local, facts.source(id));
            }
            _ => {}
        }
    }
}

fn option_variant(
    state: &Lowerer,
    id: scoop_identity::PersistentEnumVariantId,
    present: bool,
) -> bool {
    match &state.core {
        crate::CoreLoweringAuthority::Imported(core) => {
            let option = core.option();
            id == if present {
                option.some()
            } else {
                option.none()
            }
            .persistent()
        }
        _ => state.option_core.is_some_and(|option| {
            let variant = if present {
                option.some()
            } else {
                option.none()
            };
            state
                .enum_member_identities
                .as_ref()
                .is_some_and(|members| members[variant].id() == id)
        }),
    }
}
