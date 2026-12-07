//! A linear region carries one flow from its entry junction to its exit.
//! Conservation holds at ordinary CFG junctions. All open boundaries share
//! the outside vertex, whose balance is never needed as an independent fact.
use std::collections::{BTreeMap, BTreeSet};

use super::{Counter, Layout, Relation, Scope, completes, graph, mir};

struct Sets(Vec<usize>);

impl Sets {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) -> bool {
        let a = self.root(a);
        let b = self.root(b);
        self.0[a] = b;
        a != b
    }
}

type Ends = [usize; 2];

struct Junctions {
    ends: Vec<Ends>,
    degree: Vec<usize>,
    cyclic: Vec<bool>,
    outside: usize,
}

impl Junctions {
    fn new(layout: &Layout, body: &mir::Body) -> Self {
        let regions = layout.tails.iter().max().map_or(0, |n| n + 1);
        let enter = |r: usize| 2 * r + 1;
        let exit = |r: usize| 2 * r + 2;
        let mut sets = Sets::new(2 * regions + 1);
        let mut cyclic = vec![false; regions];
        sets.join(0, enter(layout.heads[graph::index(body.entry)]));
        for (id, block) in body.blocks.iter() {
            let i = graph::index(id);
            let head = layout.heads[i];
            let tail = layout.tails[i];
            for hot in &mut cyclic[head..=tail] {
                *hot |= layout.cyclic[i];
            }
            // Each split encloses an expression that might not return normally.
            for r in head..tail {
                sets.join(0, exit(r));
                sets.join(0, enter(r + 1));
            }
            if let Some(pad) = block.unwind {
                sets.join(0, enter(layout.heads[graph::index(pad)]));
            }
            let normal = match &block.terminator {
                mir::Terminator::Goto(dest) => {
                    let d = graph::index(*dest);
                    if tail == layout.heads[d] && layout.incoming[d] == 1 {
                        continue;
                    }
                    true
                }
                mir::Terminator::Branch { cond, .. } => completes(cond),
                mir::Terminator::Switch { value, .. } => completes(value),
                _ => false,
            };
            if !normal {
                sets.join(0, exit(tail));
            }
            for dest in block.terminator.successors() {
                let next = enter(layout.heads[graph::index(dest)]);
                sets.join(if normal { exit(tail) } else { 0 }, next);
            }
        }
        let measured: BTreeSet<_> = layout.groups.keys().map(|(r, _)| *r).collect();
        // Eliminate an unmeasured flow by contracting its two junctions.
        for r in 0..regions {
            if !measured.contains(&r) {
                sets.join(enter(r), exit(r));
            }
        }
        let ends: Vec<_> = (0..regions)
            .map(|r| [sets.root(enter(r)), sets.root(exit(r))])
            .collect();
        let mut degree = vec![0; 2 * regions + 1];
        for r in measured {
            for v in ends[r] {
                degree[v] += 1;
            }
        }
        Self {
            ends,
            degree,
            cyclic,
            outside: sets.root(0),
        }
    }
}

struct Edge<'a> {
    ends: Ends,
    positions: &'a [Counter],
    cyclic: bool,
}

pub(super) fn relations(layout: &Layout, body: &mir::Body) -> BTreeMap<Counter, Relation> {
    let mut result = BTreeMap::new();
    let graph = Junctions::new(layout, body);
    let mut scopes = BTreeMap::<&Scope, Vec<Edge<'_>>>::new();
    for ((region, scope), positions) in &layout.groups {
        scopes.entry(scope).or_default().push(Edge {
            ends: graph.ends[*region],
            positions,
            cyclic: graph.cyclic[*region],
        });
    }
    for mut edges in scopes.into_values() {
        let mut degree = BTreeMap::<usize, usize>::new();
        for edge in &edges {
            for v in edge.ends {
                *degree.entry(v).or_default() += 1;
            }
        }
        let mut vertices = BTreeMap::from([(graph.outside, 0)]);
        for edge in &mut edges {
            for v in &mut edge.ends {
                // Another inline scope has an incident flow we cannot measure here.
                if degree[v] != graph.degree[*v] {
                    *v = graph.outside;
                }
                let next = vertices.len();
                *v = *vertices.entry(*v).or_insert(next);
            }
        }
        edges.sort_by_key(|e| (!e.cyclic, e.ends.contains(&0)));
        forest(&edges, vertices.len(), &mut result);
    }
    result
}

fn forest(edges: &[Edge<'_>], vertices: usize, result: &mut BTreeMap<Counter, Relation>) {
    let mut sets = Sets::new(vertices);
    let mut adjacent = vec![Vec::new(); vertices];
    let mut chords = Vec::new();
    for (i, edge) in edges.iter().enumerate() {
        let [a, b] = edge.ends;
        if sets.join(a, b) {
            adjacent[a].push((b, i));
            adjacent[b].push((a, i));
        } else {
            chords.push(i);
        }
    }
    let mut parent = vec![None; vertices];
    let mut depth = vec![0; vertices];
    for root in 0..vertices {
        if parent[root].is_some() {
            continue;
        }
        let mut stack = vec![root];
        while let Some(a) = stack.pop() {
            for &(b, i) in &adjacent[a] {
                if parent[a].is_some_and(|(p, _)| p == b) {
                    continue;
                }
                parent[b] = Some((a, i));
                depth[b] = depth[a] + 1;
                stack.push(b);
            }
        }
    }
    let mut terms = vec![(Vec::new(), Vec::new()); edges.len()];
    for chord in chords {
        let [mut a, mut b] = edges[chord].ends;
        // The chord goes a -> b. Its balancing tree path goes b -> a.
        while a != b {
            let from_b = depth[b] >= depth[a];
            let here = if from_b { &mut b } else { &mut a };
            let (up, tree) = parent[*here].expect("endpoints of a chord share a tree");
            let forward = edges[tree].ends[0] == *here;
            let (add, subtract) = &mut terms[tree];
            if forward == from_b {
                add.push(chord);
            } else {
                subtract.push(chord);
            }
            *here = up;
        }
    }
    for (edge, (add, subtract)) in edges.iter().zip(terms) {
        let point = |i: usize| edges[i].positions[0].clone();
        let relation = match (add.as_slice(), subtract.as_slice()) {
            ([], _) => None,
            ([a], []) => Some(Relation::Alias(point(*a))),
            ([a], [b]) => Some(Relation::Difference {
                total: point(*a),
                edge: point(*b),
            }),
            _ => Some(Relation::Flow {
                add: add.into_iter().map(point).collect(),
                subtract: subtract.into_iter().map(point).collect(),
            }),
        };
        for counter in edge.positions {
            if let Some(relation) = &relation {
                result.insert(counter.clone(), relation.clone());
            } else if counter != &edge.positions[0] {
                result.insert(counter.clone(), Relation::Alias(edge.positions[0].clone()));
            }
        }
    }
}
