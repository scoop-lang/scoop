use std::collections::{HashSet, VecDeque};

use super::{
    constants::{self, Constant},
    mir,
};

mod copies;
mod guards;
mod returns;
pub(super) use returns::ReturnBodies;
pub(super) mod stability;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ActualType {
    Unknown,
    Class(mir::ClassId),
    Closure(mir::ClosureClassId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ValueFacts {
    pub actual: ActualType,
    pub constant: Option<Constant>,
    pub alias: Option<mir::LocalId>,
    array_length: Option<u64>,
    guard: Option<guards::Guard>,
}

impl ValueFacts {
    pub const UNKNOWN: Self = Self {
        actual: ActualType::Unknown,
        constant: None,
        alias: None,
        array_length: None,
        guard: None,
    };
}

#[derive(Clone, Default)]
pub(super) struct State {
    facts: Vec<ValueFacts>,
    copies: copies::CopyGroups,
}

/// Type facts shared by the function analyses in one module traversal.
#[derive(Clone, Copy)]
pub(super) struct ModuleTypes {
    string_class: ActualType,
}

impl ModuleTypes {
    pub fn new(module: &mir::Module) -> Self {
        Self {
            string_class: module
                .classes
                .iter()
                .find_map(|(id, class)| {
                    (class.modifier == mir::ClassModifier::Final
                        && matches!(
                            class.representation,
                            mir::ClassRepresentation::Intrinsic(
                                mir::IntrinsicClassRepresentation::String
                            )
                        ))
                    .then_some(ActualType::Class(id))
                })
                .unwrap_or(ActualType::Unknown),
        }
    }
}

pub(super) struct Analysis<'a> {
    module: &'a mir::Module,
    function: &'a mir::Function,
    addressed: HashSet<mir::LocalId>,
    stable: Vec<bool>,
    current_copies: bool,
    returns: Option<returns::ReceiverReturns<'a>>,
    initial: State,
    types: ModuleTypes,
}

impl<'a> Analysis<'a> {
    pub fn new(module: &'a mir::Module, function: &'a mir::Function, types: ModuleTypes) -> Self {
        Self::create(module, function, false, types)
    }

    pub fn for_copies(
        module: &'a mir::Module,
        function: &'a mir::Function,
        types: ModuleTypes,
    ) -> Self {
        Self::create(module, function, true, types)
    }

    fn create(
        module: &'a mir::Module,
        function: &'a mir::Function,
        current_copies: bool,
        types: ModuleTypes,
    ) -> Self {
        let mut addressed = HashSet::new();
        for (_, block) in function.body.blocks.iter() {
            mir::visit_block_exprs(block, &mut |expression| {
                if let mir::ExprKind::AddressOf { local, .. } = expression.kind {
                    addressed.insert(local);
                }
            });
        }
        let mut analysis = Self {
            module,
            function,
            stable: if current_copies {
                vec![true; function.body.locals.len()]
            } else {
                stability::locals(function, &addressed)
            },
            current_copies,
            returns: None,
            addressed,
            initial: State::default(),
            types,
        };
        let mut initial = State {
            facts: vec![ValueFacts::UNKNOWN; function.body.locals.len()],
            ..Default::default()
        };
        for parameter in &function.params {
            analysis.assign(
                parameter.local,
                analysis.static_facts(&parameter.ty),
                &mut initial,
            );
        }
        analysis.initial = initial;
        analysis
    }

    pub fn track_receiver_returns(&mut self, bodies: ReturnBodies<'a>) {
        self.returns = Some(returns::ReceiverReturns::new(self.function, bodies));
    }

    pub fn with_arguments(mut self, arguments: &[ValueFacts]) -> Self {
        for (parameter, argument) in self.function.params.iter().zip(arguments) {
            if !self.addressed.contains(&parameter.local) {
                let mut facts = *argument;
                // Local ids belong to one body; only semantic facts cross a call.
                facts.alias = None;
                facts.guard = None;
                if facts.actual == ActualType::Unknown {
                    facts.actual = self.static_type(&parameter.ty);
                }
                self.initial.facts[parameter.local.into_raw().into_u32() as usize] = facts;
            }
        }
        self
    }

    pub fn solve(&self) -> Vec<Option<State>> {
        let body = &self.function.body;
        let mut incoming = vec![None; body.blocks.len()];
        incoming[index(body.entry)] = Some(self.initial.clone());
        let mut pending = VecDeque::from([body.entry]);
        let mut queued = vec![false; body.blocks.len()];
        queued[index(body.entry)] = true;
        while let Some(block_id) = pending.pop_front() {
            queued[index(block_id)] = false;
            let block = &body.blocks[block_id];
            let mut state = incoming[index(block_id)]
                .clone()
                .expect("a queued block is reachable");
            let mut exceptional = block.unwind.map(|target| (target, state.clone()));
            for statement in &block.statements {
                self.statement(statement, &mut state);
                if let Some((_, exceptional)) = &mut exceptional {
                    merge(exceptional, &state, self.current_copies);
                }
            }
            let mut propagate = |target, state: &State| {
                let changed = match &mut incoming[index(target)] {
                    Some(previous) => merge(previous, state, self.current_copies),
                    slot @ None => {
                        *slot = Some(state.clone());
                        true
                    }
                };
                if changed && !queued[index(target)] {
                    queued[index(target)] = true;
                    pending.push_back(target);
                }
            };
            if let Some((unwind, exceptional)) = &exceptional {
                propagate(*unwind, exceptional);
            }
            match &block.terminator {
                mir::Terminator::Goto(target) => propagate(*target, &state),
                mir::Terminator::Switch { .. } => {
                    for target in block.terminator.normal_successors() {
                        propagate(target, &state);
                    }
                }
                mir::Terminator::Branch {
                    cond,
                    then_block,
                    else_block,
                    ..
                } => {
                    let facts = self.expression(cond, &state);
                    if let Some(Constant::Boolean(value)) = facts.constant {
                        propagate(if value { *then_block } else { *else_block }, &state);
                    } else if let Some(guard) = facts.guard {
                        let (success, fallback) = if guard.positive {
                            (*then_block, *else_block)
                        } else {
                            (*else_block, *then_block)
                        };
                        propagate(fallback, &state);
                        guard.refine(&mut state);
                        propagate(success, &state);
                    } else {
                        propagate(*then_block, &state);
                        propagate(*else_block, &state);
                    }
                }
                mir::Terminator::Throw {
                    unwind: Some(target),
                    ..
                }
                | mir::Terminator::Rethrow {
                    unwind: Some(target),
                    ..
                } => propagate(*target, &state),
                mir::Terminator::Return { .. }
                | mir::Terminator::Throw { unwind: None, .. }
                | mir::Terminator::Rethrow { unwind: None, .. }
                | mir::Terminator::Resume { .. }
                | mir::Terminator::Trap { .. }
                | mir::Terminator::Unreachable => {}
            }
        }
        incoming
    }

    /// The exact type shared by all reachable normal returns at this call site.
    pub fn returned_actual(&self) -> Option<ActualType> {
        let mut result = None;
        let incoming = self.solve();
        for (id, block) in self.function.body.blocks.iter() {
            let mir::Terminator::Return { value } = &block.terminator else {
                continue;
            };
            let Some(mut state) = incoming[index(id)].clone() else {
                continue;
            };
            for statement in &block.statements {
                self.statement(statement, &mut state);
            }
            let actual = self.expression(value, &state).actual;
            if actual == ActualType::Unknown || result.is_some_and(|other| other != actual) {
                return None;
            }
            result = Some(actual);
        }
        result
    }

    pub fn statement(&self, statement: &mir::Statement, state: &mut State) {
        match &statement.kind {
            mir::StatementKind::ValDecl { local, init: value }
            | mir::StatementKind::Assign { local, value } => {
                self.assign(*local, self.expression(value, state), state);
            }
            mir::StatementKind::Call(mir::CallEffect::Value { destination, call }) => {
                let mut facts = self.static_facts(&self.function.body.locals[*destination].ty);
                if facts.actual == ActualType::Unknown
                    && let Some(returns) = &self.returns
                    && let Some(actual) = returns.actual(self, *destination, call, state)
                {
                    facts.actual = actual;
                }
                facts.constant = self.call_constant(call, state);
                self.assign(*destination, facts, state);
            }
            mir::StatementKind::Expr(_)
            | mir::StatementKind::Call(mir::CallEffect::Unit(_))
            | mir::StatementKind::PublishReleaseReady { .. }
            | mir::StatementKind::GlobalAssign { .. }
            | mir::StatementKind::ArraySet { .. }
            | mir::StatementKind::FieldSet { .. }
            | mir::StatementKind::AtomicFieldStore { .. }
            | mir::StatementKind::Eh(_)
            | mir::StatementKind::ProfileCounter(_) => {}
        }
    }

    pub fn call_constant(&self, call: &mir::Call, state: &State) -> Option<Constant> {
        constants::call(self.module, call, |operand| {
            self.expression(operand, state).constant
        })
    }

    fn assign(&self, local: mir::LocalId, mut value: ValueFacts, state: &mut State) {
        if self.addressed.contains(&local) {
            value = ValueFacts::UNKNOWN;
        }
        if self.current_copies {
            value.alias = state.copies.assign(&mut state.facts, local, value.alias);
        }
        state.facts[local.into_raw().into_u32() as usize] = value;
    }

    fn static_facts(&self, ty: &mir::Type) -> ValueFacts {
        ValueFacts {
            actual: self.static_type(ty),
            ..ValueFacts::UNKNOWN
        }
    }

    fn static_type(&self, ty: &mir::Type) -> ActualType {
        match ty {
            mir::Type::String => self.types.string_class,
            mir::Type::Class(class)
                if self.module.classes[*class].modifier == mir::ClassModifier::Final =>
            {
                ActualType::Class(*class)
            }
            _ => ActualType::Unknown,
        }
    }

    pub fn expression(&self, expression: &mir::Expr, state: &State) -> ValueFacts {
        let mut array_length = None;
        let actual = match &expression.kind {
            mir::ExprKind::Local(local) => {
                return if self.addressed.contains(local) {
                    ValueFacts::UNKNOWN
                } else {
                    let mut facts = state.facts[local.into_raw().into_u32() as usize];
                    if facts.alias.is_none() && self.stable[local.into_raw().into_u32() as usize] {
                        facts.alias = Some(*local);
                    }
                    facts
                };
            }
            mir::ExprKind::ClassAlloc { class_id } => ActualType::Class(*class_id),
            mir::ExprKind::ClosureAlloc { class, .. } => ActualType::Closure(*class),
            mir::ExprKind::ArrayAllocate { array_type, count } => {
                if let Some(Constant::Integer(mir::MirIntegerConstant::Signed64(bits))) =
                    self.expression(count, state).constant
                    && bits <= i64::MAX as u64
                {
                    array_length = Some(bits);
                }
                ActualType::Class(*array_type)
            }
            mir::ExprKind::ArrayLiteral {
                array_type,
                elements,
            } => {
                array_length = Some(elements.len() as u64);
                ActualType::Class(*array_type)
            }
            mir::ExprKind::ArrayLen { operand, .. }
                if matches!(operand.kind, mir::ExprKind::Local(_)) =>
            {
                // Only drop a read of an evaluated reference, never its producing expression.
                let length = self.expression(operand, state).array_length;
                return ValueFacts {
                    constant: length
                        .map(|n| Constant::Integer(mir::MirIntegerConstant::Signed64(n))),
                    ..ValueFacts::UNKNOWN
                };
            }
            mir::ExprKind::ArrayAssembly { array_type, .. } => ActualType::Class(*array_type),
            mir::ExprKind::ArrayClone { target_type, .. } => ActualType::Class(*target_type),
            mir::ExprKind::Retype { operand, .. } => {
                let source = self.expression(operand, state);
                array_length = source.array_length;
                let actual = source.actual;
                if actual == ActualType::Unknown {
                    self.static_type(&expression.ty)
                } else {
                    actual
                }
            }
            mir::ExprKind::Box(value) => self
                .module
                .meta
                .boxed_types
                .iter()
                .find(|boxed| boxed.payload() == &value.ty)
                .map_or(ActualType::Unknown, |boxed| {
                    ActualType::Class(boxed.class())
                }),
            _ => self.static_type(&expression.ty),
        };
        ValueFacts {
            actual,
            array_length,
            guard: self.guard(expression, state),
            alias: None,
            constant: constants::evaluate(expression, |operand| {
                self.expression(operand, state).constant
            }),
        }
    }
}

fn index(block: mir::BlockId) -> usize {
    block.into_raw().into_u32() as usize
}

fn merge(target: &mut State, source: &State, current_copies: bool) -> bool {
    let mut changed = current_copies && target.copies.intersect(&mut target.facts, &source.facts);
    for (target, source) in target.facts.iter_mut().zip(&source.facts) {
        if target.actual != source.actual && target.actual != ActualType::Unknown {
            target.actual = ActualType::Unknown;
            changed = true;
        }
        if target.constant != source.constant && target.constant.is_some() {
            target.constant = None;
            changed = true;
        }
        if target.guard.is_some() && target.guard != source.guard {
            target.guard = None;
            changed = true;
        }
        if target.array_length != source.array_length && target.array_length.is_some() {
            target.array_length = None;
            changed = true;
        }
        if !current_copies && target.alias != source.alias && target.alias.is_some() {
            target.alias = None;
            changed = true;
        }
    }
    changed
}
