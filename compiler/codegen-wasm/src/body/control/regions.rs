//! Structure reachable normal and exceptional edges together. The SCCs of a
//! region are in forward order. Peeling a unique entry exposes nested loops
//! without redirecting an edge into the middle of a Wasm try_table.
use super::*;
use la_arena::ArenaMap;
use lir::BlockId;

struct Component {
    nodes: Vec<BlockId>,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Block,
    Loop,
    Multiple,
}

struct Graph {
    incoming: ArenaMap<BlockId, Vec<BlockId>>,
    group: ArenaMap<BlockId, usize>,
}

impl Graph {
    fn new(function: &lir::Function<Execution>, order: &[BlockId]) -> Self {
        let mut incoming = ArenaMap::default();
        for &id in order {
            incoming.insert(id, Vec::new());
        }
        for &id in order {
            for next in function.blocks[id].terminator.successors() {
                incoming[next].push(id);
            }
        }
        Self {
            incoming,
            group: ArenaMap::default(),
        }
    }

    fn components(&mut self, order: &[BlockId]) -> Vec<Component> {
        // Kosaraju's second traversal, limited to this region. A single-entry
        // SCC's DFS starts at its header, so the remaining postorder can be
        // reused when we remove that header.
        const UNSEEN: usize = usize::MAX;
        const OUTSIDE: usize = usize::MAX - 1;
        for &id in order {
            self.group.insert(id, UNSEEN);
        }
        let mut result = Vec::new();
        let mut stack = Vec::new();
        for &id in order {
            if self.group[id] != UNSEEN {
                continue;
            }
            self.group[id] = result.len();
            stack.push(id);
            while let Some(node) = stack.pop() {
                for &pred in &self.incoming[node] {
                    if self.group[pred] == UNSEEN {
                        self.group[pred] = result.len();
                        stack.push(pred);
                    }
                }
            }
            result.push(Component {
                nodes: Vec::new(),
                kind: Kind::Block,
            });
        }
        for &id in order {
            let group = self.group[id];
            let component = &mut result[group];
            if component.nodes.is_empty() {
                if self.incoming[id].contains(&id) {
                    component.kind = Kind::Loop;
                }
            } else if self.incoming[id].iter().any(|&p| self.group[p] != group) {
                component.kind = Kind::Multiple;
            } else if component.kind == Kind::Block {
                component.kind = Kind::Loop;
            }
            component.nodes.push(id);
        }
        for &id in order {
            self.group[id] = OUTSIDE;
        }
        result
    }
}

#[derive(Clone, Copy)]
struct Label {
    level: u32,
    destination: Destination,
}

#[derive(Clone, Copy)]
enum Destination {
    Forward,
    Continue,
    Dispatch { pc: u32, state: u32 },
}

#[derive(Default)]
pub(super) struct Labels {
    targets: ArenaMap<BlockId, Label>,
    depth: u32,
    pc: Option<u32>,
}

impl Labels {
    fn open(
        &mut self,
        w: &mut Writer<'_>,
        component: &Component,
        forward: bool,
    ) -> Result<(), Error> {
        let level = self.depth;
        if component.kind == Kind::Multiple {
            let pc = match self.pc {
                Some(pc) => pc,
                None => {
                    let slot = index(w.types.len())?;
                    w.types.push(MemberType::I32);
                    self.pc = Some(slot);
                    slot
                }
            };
            for (i, &id) in component.nodes.iter().enumerate() {
                self.targets.insert(
                    id,
                    Label {
                        level,
                        destination: Destination::Dispatch {
                            pc,
                            state: index(i)?,
                        },
                    },
                );
            }
        } else {
            self.targets.insert(
                component.nodes[0],
                Label {
                    level,
                    destination: if forward {
                        Destination::Forward
                    } else {
                        Destination::Continue
                    },
                },
            );
        }
        self.depth += 1;
        w.op(if forward {
            Op::Block(Empty)
        } else {
            Op::Loop(Empty)
        });
        Ok(())
    }

    fn close(&mut self, w: &mut Writer<'_>) {
        self.depth -= 1;
        w.op(Op::End);
    }

    pub(super) fn branch(
        &self,
        w: &mut Writer<'_>,
        target: BlockId,
        conditional: bool,
        extra: u32,
    ) {
        let label = self.targets[target];
        let depth = self.depth - 1 - label.level + extra;
        if let Destination::Dispatch { pc, state } = label.destination {
            if conditional {
                w.op(Op::If(Empty));
            }
            w.op(Op::I32Const(state as i32));
            w.op(Op::LocalSet(pc));
            w.op(Op::Br(depth + u32::from(conditional)));
            if conditional {
                w.op(Op::End);
            }
        } else if conditional {
            w.op(Op::BrIf(depth));
        } else if depth != 0 || !matches!(label.destination, Destination::Forward) {
            w.op(Op::Br(depth));
        }
    }

    fn dispatch(&mut self, w: &mut Writer<'_>, component: &Component) -> Result<(), Error> {
        self.open(w, component, false)?;
        let count = index(component.nodes.len())?;
        for _ in 0..count {
            self.depth += 1;
            w.op(Op::Block(Empty));
        }
        w.op(Op::LocalGet(
            self.pc.expect("multiple loop entries use a selector"),
        ));
        w.op(Op::BrTable(
            (0..count - 1).collect::<Vec<_>>().into(),
            count - 1,
        ));
        for &id in &component.nodes {
            self.close(w);
            w.basic_block(id, self)?;
        }
        self.close(w);
        w.op(Op::Unreachable);
        Ok(())
    }
}

enum Work {
    Enter(Component),
    EndLoop,
    EndBlock,
}

impl Writer<'_> {
    pub(super) fn structured(&mut self) -> Result<(), Error> {
        let order = self.function.reverse_postorder();
        let mut graph = Graph::new(self.function, &order);
        let mut labels = Labels::default();
        let mut todo = Vec::new();
        let mut schedule = |w: &mut Self,
                            labels: &mut Labels,
                            todo: &mut Vec<Work>,
                            order: &[BlockId],
                            after_header: bool|
         -> Result<(), Error> {
            for (i, part) in graph.components(order).into_iter().enumerate().rev() {
                let needs_label = after_header || i != 0;
                if needs_label {
                    labels.open(w, &part, true)?;
                }
                todo.push(Work::Enter(part));
                if needs_label {
                    todo.push(Work::EndBlock);
                }
            }
            Ok(())
        };
        schedule(self, &mut labels, &mut todo, &order, false)?;
        while let Some(action) = todo.pop() {
            match action {
                Work::EndLoop => {
                    labels.close(self);
                    self.op(Op::Unreachable);
                }
                Work::EndBlock => labels.close(self),
                Work::Enter(component) => match component.kind {
                    Kind::Loop => {
                        labels.open(self, &component, false)?;
                        todo.push(Work::EndLoop);
                        schedule(self, &mut labels, &mut todo, &component.nodes[1..], true)?;
                        self.basic_block(component.nodes[0], &labels)?;
                    }
                    Kind::Block => self.basic_block(component.nodes[0], &labels)?,
                    Kind::Multiple => labels.dispatch(self, &component)?,
                },
            }
        }
        Ok(())
    }
}
