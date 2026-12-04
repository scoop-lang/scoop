//! Function-local value numbers for evaluated values and immutable storage projections.

use std::collections::{HashMap, VecDeque};

use la_arena::{Arena, Idx};

use super::{Site, index, mir};
use crate::optimization::{allocation, graph};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Key {
    Parameter(mir::LocalId),
    Write(Site),
    Join(mir::BlockId, mir::LocalId),
    Field(Id, u32),
    Payload(Id, u32, u32),
    Tag(Id),
    Zero,
    Integer(mir::MirIntegerConstant),
    Float(scoop_identity::FloatConstant),
    Boolean(bool),
    Char(char),
}

#[derive(Clone, Copy)]
pub(super) struct Version {
    // Where a fresh dynamic instance replaces an earlier one in a loop.
    pub reset: Option<Site>,
}

pub(super) type Id = Idx<Version>;
pub(super) type State = Vec<Option<Id>>;

pub(super) struct Versions<'a> {
    pub values: Arena<Version>,
    keys: HashMap<Key, Id>,
    structs: &'a Arena<mir::StructDef>,
    zero: HashMap<mir::StructId, bool>,
    locals: Vec<mir::LocalId>,
    addressed: Vec<bool>,
    cyclic: Vec<bool>,
}

impl<'a> Versions<'a> {
    pub fn new(structs: &'a Arena<mir::StructDef>, body: &mir::Body) -> Self {
        let mut addressed = vec![false; body.locals.len()];
        for (_, block) in body.blocks.iter() {
            mir::visit_block_exprs(block, &mut |expr| {
                if let mir::ExprKind::AddressOf { local, .. } = expr.kind {
                    addressed[index(local)] = true;
                }
            });
        }
        Self {
            values: Arena::new(),
            keys: HashMap::new(),
            zero: HashMap::new(),
            locals: body.locals.iter().map(|(id, _)| id).collect(),
            cyclic: graph::cyclic_nodes(&graph::block_edges(body)),
            addressed,
            structs,
        }
    }

    fn intern(&mut self, key: Key) -> Id {
        *self.keys.entry(key).or_insert_with(|| {
            let reset = match key {
                Key::Write(site) => Some(site),
                Key::Join(block, _) => Some(Site::entry(block)),
                Key::Field(base, _) | Key::Payload(base, ..) | Key::Tag(base) => {
                    self.values[base].reset
                }
                _ => None,
            };
            self.values.alloc(Version {
                reset: reset.filter(|site| self.cyclic[index(site.block)]),
            })
        })
    }

    pub fn zero_sized(&mut self, ty: &mir::Type) -> bool {
        match ty {
            mir::Type::Unit => true,
            mir::Type::Tuple(types) => types.iter().all(|t| self.zero_sized(t)),
            mir::Type::Struct(id) => {
                if let Some(&zero) = self.zero.get(id) {
                    return zero;
                }
                let zero = match &self.structs[*id].representation {
                    mir::StructRepresentation::Declared(s) => {
                        s.c_layout.is_none() && s.fields.iter().all(|f| self.zero_sized(&f.ty))
                    }
                    mir::StructRepresentation::Intrinsic(
                        mir::IntrinsicStructRepresentation::MaybeUninit { value },
                    ) => self.zero_sized(value),
                    mir::StructRepresentation::Intrinsic(
                        mir::IntrinsicStructRepresentation::Unit,
                    ) => true,
                    _ => false,
                };
                self.zero.insert(*id, zero);
                zero
            }
            _ => false,
        }
    }

    pub fn read(&mut self, expr: &mir::Expr, state: &State) -> Option<Id> {
        if self.zero_sized(&expr.ty) {
            return Some(self.intern(Key::Zero));
        }
        let key = match &expr.kind {
            mir::ExprKind::Local(id) => return state[index(*id)],
            mir::ExprKind::FieldAccess { receiver, index }
                if matches!(receiver.ty, mir::Type::Struct(_) | mir::Type::Tuple(_)) =>
            {
                Key::Field(self.read(receiver, state)?, *index)
            }
            mir::ExprKind::VariantPayloadProject { operand, field } => Key::Payload(
                self.read(operand, state)?,
                field.variant().variant_index(),
                field.field_index(),
            ),
            mir::ExprKind::EnumField {
                operand,
                variant,
                index,
            } => Key::Payload(self.read(operand, state)?, *variant, *index),
            mir::ExprKind::EnumTag(operand) => Key::Tag(self.read(operand, state)?),
            mir::ExprKind::IntegerLiteral(value) => Key::Integer(*value),
            mir::ExprKind::FloatLiteral(value) => Key::Float(*value),
            mir::ExprKind::BoolLiteral(value) => Key::Boolean(*value),
            mir::ExprKind::CharLiteral(value) => Key::Char(*value),
            _ => return None,
        };
        Some(self.intern(key))
    }

    pub fn write(&mut self, site: Site, statement: &mir::Statement, state: &mut State) {
        let Some(local) = allocation::defined_local(statement) else {
            return;
        };
        if self.addressed[index(local)] {
            return;
        }
        let value = match &statement.kind {
            mir::StatementKind::ValDecl { init, .. }
            | mir::StatementKind::Assign { value: init, .. } => self.read(init, state),
            _ => None,
        };
        state[index(local)] = Some(value.unwrap_or_else(|| self.intern(Key::Write(site))));
    }

    fn join(&mut self, block: mir::BlockId, old: &mut State, new: &State) -> bool {
        let mut changed = false;
        for (i, (old, new)) in old.iter_mut().zip(new).enumerate() {
            if old != new {
                let number = Some(self.intern(Key::Join(block, self.locals[i])));
                changed |= *old != number;
                *old = number;
            }
        }
        changed
    }

    pub fn solve(&mut self, function: &mir::Function) -> Vec<Option<State>> {
        let body = &function.body;
        let mut entry = vec![None; self.locals.len()];
        for param in &function.params {
            if !self.addressed[index(param.local)] {
                entry[index(param.local)] = Some(self.intern(Key::Parameter(param.local)));
            }
        }
        let mut incoming = vec![None; body.blocks.len()];
        incoming[index(body.entry)] = Some(entry);
        let mut queue = VecDeque::from([body.entry]);
        let mut queued = vec![false; body.blocks.len()];
        while let Some(id) = queue.pop_front() {
            queued[index(id)] = false;
            let block = &body.blocks[id];
            let mut state = incoming[index(id)].clone().expect("reachable block");
            let mut exceptional = block.unwind.map(|_| state.clone());
            for (i, stmt) in block.statements.iter().enumerate() {
                self.write(Site::statement(id, i), stmt, &mut state);
                if let Some(previous) = &mut exceptional {
                    self.join(block.unwind.expect("exceptional edge"), previous, &state);
                }
            }
            let edges = block
                .terminator
                .successors()
                .map(|to| (to, &state))
                .chain(block.unwind.zip(exceptional.as_ref()));
            for (to, outgoing) in edges {
                // Every cycle contains a non-increasing edge. A value from a
                // previous iteration must acquire a new incoming name before
                // this static definition can execute again.
                let mut carried;
                let next = if self.cyclic[index(id)] && self.cyclic[index(to)] && to <= id {
                    carried = outgoing.clone();
                    for (i, name) in carried.iter_mut().enumerate() {
                        if name.is_some_and(|n| self.values[n].reset.is_some()) {
                            *name = Some(self.intern(Key::Join(to, self.locals[i])));
                        }
                    }
                    &carried
                } else {
                    outgoing
                };
                let changed = match &mut incoming[index(to)] {
                    Some(previous) => self.join(to, previous, next),
                    empty => {
                        *empty = Some(next.clone());
                        true
                    }
                };
                if changed && !queued[index(to)] {
                    queue.push_back(to);
                    queued[index(to)] = true;
                }
            }
        }
        incoming
    }
}
