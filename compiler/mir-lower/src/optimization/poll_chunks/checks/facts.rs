//! Values at the current point, so a later assignment never rewrites a snapshot.

use std::collections::{BTreeMap, BTreeSet};

use super::super::{
    header::Header,
    mir, region,
    values::{Length, defined_local, definition, integer},
};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(in crate::optimization::poll_chunks) enum Value {
    Unknown,
    Index,
    SteppedIndex(i128),
    Bound,
    Integer(i128),
    Boolean(bool),
    Array(Length),
    Length(Length),
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::optimization::poll_chunks) enum Guard {
    Nonnegative,
    Length(Length),
}

#[derive(Clone)]
pub(in crate::optimization::poll_chunks) struct State<'a> {
    head: &'a Header,
    nonnegative: bool,
    values: BTreeMap<mir::LocalId, Value>,
    pub guards: BTreeSet<Guard>,
}

impl<'a> State<'a> {
    pub fn new(head: &'a Header, nonnegative: bool) -> Self {
        Self {
            head,
            nonnegative,
            values: BTreeMap::from([(head.index, Value::Index)]),
            guards: BTreeSet::new(),
        }
    }

    /// Merge both syntactic paths when proving induction or selecting an inline.
    /// Only checked-path projection may discard a branch using range guards.
    pub fn before(
        function: &mir::Function,
        head: &'a Header,
        nonnegative: bool,
        blocks: &[mir::BlockId],
        site: (mir::BlockId, usize),
    ) -> Option<Self> {
        let mut entry = Self::new(head, nonnegative);
        for &block in &head.chain {
            for statement in &function.body.blocks[block].statements {
                entry.statement(statement);
            }
        }
        let mut states = BTreeMap::from([(*blocks.first()?, entry)]);
        for &id in blocks {
            let mut state = states.remove(&id)?;
            let block = &function.body.blocks[id];
            let prefix = if id == site.0 {
                site.1
            } else {
                block.statements.len()
            };
            for statement in &block.statements[..prefix] {
                state.statement(statement);
            }
            if id == site.0 {
                return Some(state);
            }
            for next in region::successors(&block.terminator)? {
                propagate(&mut states, next, &state);
            }
        }
        None
    }

    fn merge(&mut self, other: &Self) {
        let keys = self
            .values
            .keys()
            .chain(other.values.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        for local in keys {
            let value = match (self.values.get(&local), other.values.get(&local)) {
                (Some(lhs), Some(rhs)) if lhs == rhs => *lhs,
                _ => Value::Unknown,
            };
            self.values.insert(local, value);
        }
        self.guards.extend(&other.guards);
    }

    pub fn statement(&mut self, statement: &mir::Statement) {
        if let Some((local, expression)) = definition(statement) {
            let value = self.expression(expression);
            self.values.insert(local, value);
        } else if let Some(local) = defined_local(statement) {
            self.values.insert(local, Value::Unknown);
        }
    }

    pub fn bind(&mut self, callee: &mir::Function, arguments: &[mir::Expr]) -> Self {
        // Every callee local shadows caller ids, including unknown values.
        // Length identities remain analysis-only and never enter callee IR.
        let mut values = callee
            .body
            .locals
            .iter()
            .map(|(local, _)| (local, Value::Unknown))
            .collect::<BTreeMap<_, _>>();
        for (parameter, argument) in callee.params.iter().zip(arguments) {
            values.insert(parameter.local, self.expression(argument));
        }
        Self {
            head: self.head,
            nonnegative: self.nonnegative,
            values,
            guards: self.guards.clone(),
        }
    }

    pub fn expression(&mut self, expression: &mir::Expr) -> Value {
        match &expression.kind {
            mir::ExprKind::Local(local) => {
                if let Some(value) = self.values.get(local) {
                    return *value;
                }
                if let Some(value) = integer(self.head.invariants.resolve(expression)) {
                    return Value::Integer(value);
                }
                if let Some(array) = self.head.invariants.length(expression) {
                    return Value::Length(array);
                }
                if let Some(array) = self.head.invariants.array(expression) {
                    return Value::Array(array);
                }
                if matches!(self.head.bound.kind, mir::ExprKind::Local(bound) if bound == *local) {
                    return Value::Bound;
                }
                Value::Unknown
            }
            mir::ExprKind::IntegerLiteral(_) => Value::Integer(integer(expression).unwrap()),
            mir::ExprKind::BoolLiteral(value) => Value::Boolean(*value),
            mir::ExprKind::IntegerBinary {
                operation,
                lhs,
                rhs,
            } if operation.kind() == self.head.kind => {
                use mir::IntegerBinaryOperator as Op;
                match (
                    operation.operator(),
                    self.expression(lhs),
                    self.expression(rhs),
                ) {
                    (Op::Add, Value::Index, Value::Integer(n))
                    | (Op::Add, Value::Integer(n), Value::Index) => Value::SteppedIndex(n),
                    (Op::Subtract, Value::Index, Value::Integer(n)) => Value::SteppedIndex(-n),
                    _ => Value::Unknown,
                }
            }
            mir::ExprKind::IntegerUnary { operation, operand }
                if operation.kind() == self.head.kind
                    && self.expression(operand) == Value::Index =>
            {
                match operation.operator() {
                    mir::IntegerUnaryOperator::Increment => Value::SteppedIndex(1),
                    mir::IntegerUnaryOperator::Decrement => Value::SteppedIndex(-1),
                    _ => Value::Unknown,
                }
            }
            mir::ExprKind::ArrayLen { operand, .. } => match self.expression(operand) {
                Value::Array(array) => Value::Length(array),
                _ => Value::Unknown,
            },
            mir::ExprKind::IntegerCompare {
                operation,
                lhs,
                rhs,
            } => {
                let lhs = self.expression(lhs);
                let rhs = self.expression(rhs);
                self.compare(operation.operator(), lhs, rhs)
            }
            mir::ExprKind::Unary {
                op: mir::UnOp::BoolNot,
                operand,
            } => match self.expression(operand) {
                Value::Boolean(value) => Value::Boolean(!value),
                _ => Value::Unknown,
            },
            _ => Value::Unknown,
        }
    }

    fn compare(
        &mut self,
        operator: mir::IntegerComparisonOperator,
        lhs: Value,
        rhs: Value,
    ) -> Value {
        use mir::IntegerComparisonOperator as Op;
        let direction = if self.head.ascending {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        };
        let ordering = match (lhs, rhs) {
            (Value::Integer(lhs), Value::Integer(rhs)) => Some(lhs.cmp(&rhs)),
            (Value::Index, Value::Index) => Some(std::cmp::Ordering::Equal),
            (Value::Index, Value::Bound) => Some(direction),
            (Value::Bound, Value::Index) => Some(direction.reverse()),
            (Value::Index, Value::Length(array)) => {
                self.guard(array);
                Some(std::cmp::Ordering::Less)
            }
            (Value::Length(array), Value::Index) => {
                self.guard(array);
                Some(std::cmp::Ordering::Greater)
            }
            (Value::Index, Value::Integer(value)) if value < 0 => {
                self.require_nonnegative();
                Some(std::cmp::Ordering::Greater)
            }
            (Value::Integer(value), Value::Index) if value < 0 => {
                self.require_nonnegative();
                Some(std::cmp::Ordering::Less)
            }
            (Value::Index, Value::Integer(0)) => {
                self.require_nonnegative();
                return match operator {
                    Op::LessThan => Value::Boolean(false),
                    Op::GreaterThanOrEqual => Value::Boolean(true),
                    _ => Value::Unknown,
                };
            }
            (Value::Integer(0), Value::Index) => {
                self.require_nonnegative();
                return match operator {
                    Op::GreaterThan => Value::Boolean(false),
                    Op::LessThanOrEqual => Value::Boolean(true),
                    _ => Value::Unknown,
                };
            }
            _ => None,
        };
        let Some(ordering) = ordering else {
            return Value::Unknown;
        };
        Value::Boolean(match operator {
            Op::Equal => ordering.is_eq(),
            Op::NotEqual => !ordering.is_eq(),
            Op::LessThan => ordering.is_lt(),
            Op::LessThanOrEqual => !ordering.is_gt(),
            Op::GreaterThan => ordering.is_gt(),
            Op::GreaterThanOrEqual => !ordering.is_lt(),
        })
    }

    fn guard(&mut self, array: Length) {
        if !self.head.ascending || self.head.invariants.length(&self.head.bound) != Some(array) {
            self.guards.insert(Guard::Length(array));
        }
    }

    fn require_nonnegative(&mut self) {
        if !self.nonnegative {
            self.guards.insert(Guard::Nonnegative);
        }
    }
}

pub(in crate::optimization::poll_chunks) fn propagate<'a>(
    states: &mut BTreeMap<mir::BlockId, State<'a>>,
    block: mir::BlockId,
    state: &State<'a>,
) {
    match states.entry(block) {
        std::collections::btree_map::Entry::Vacant(entry) => {
            entry.insert(state.clone());
        }
        std::collections::btree_map::Entry::Occupied(mut entry) => entry.get_mut().merge(state),
    }
}
