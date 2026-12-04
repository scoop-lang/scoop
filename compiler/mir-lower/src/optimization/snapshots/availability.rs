//! Intersect available materializations over normal and exceptional edges.

use super::*;

impl Boxes {
    pub(super) fn collect(module: &mir::Module, function: &mir::Function) -> Self {
        let mut result = Self::default();
        let mut versions = versions::Versions::new(&module.structs, &function.body);
        let incoming = versions.solve(function);
        let mut keys = BTreeMap::new();
        for ((id, block), state) in function.body.blocks.iter().zip(incoming) {
            let Some(mut state) = state else { continue };
            for (i, stmt) in block.statements.iter().enumerate() {
                let site = Site::statement(id, i);
                let outer =
                    assignment(stmt).is_some_and(|e| matches!(e.kind, mir::ExprKind::Box(_)));
                let mut uses = Uses::default();
                mir::visit_statement_exprs(stmt, &mut |e| {
                    result.operand(e, &mut uses, outer, &mut versions, &state, &mut keys);
                });
                if outer {
                    uses.producer = uses.operands[0];
                }
                if !uses.operands.is_empty() {
                    result.sites.insert(site, uses);
                }
                versions.write(site, stmt, &mut state);
            }
            let mut uses = Uses::default();
            mir::visit_terminator_exprs(&block.terminator, &mut |e| {
                result.operand(e, &mut uses, false, &mut versions, &state, &mut keys);
            });
            if !uses.operands.is_empty() {
                result.sites.insert(Site::end(id), uses);
            }
        }
        result
    }

    fn operand(
        &mut self,
        expr: &mir::Expr,
        uses: &mut Uses,
        outer: bool,
        names: &mut versions::Versions<'_>,
        state: &versions::State,
        keys: &mut BTreeMap<(versions::Id, mir::Type), BoxId>,
    ) {
        let mir::ExprKind::Box(payload) = &expr.kind else {
            return;
        };
        let key = if (outer && uses.operands.is_empty()) || total(payload) {
            names.read(payload, state).map(|value| {
                let id = *keys.entry((value, payload.ty.clone())).or_insert_with(|| {
                    let id = self.types.len();
                    self.types.push(expr.ty.clone());
                    if let Some(reset) = names.values[value].reset {
                        self.resets.entry(reset).or_default().push(id);
                    }
                    id
                });
                if self.types[id] != expr.ty {
                    self.types[id] = mir::Type::Any;
                }
                id
            })
        } else {
            None
        };
        uses.operands.push(key);
    }

    fn reset(&self, site: Site, live: &mut Available) {
        if let Some(values) = self.resets.get(&site) {
            for v in values {
                live.remove(v);
            }
        }
    }

    fn step(&self, site: Site, live: &mut Available) {
        if let Some(key) = self.sites.get(&site).and_then(|uses| uses.producer) {
            live.insert(key);
        }
        self.reset(site, live);
    }

    fn solve(&self, body: &mir::Body) -> Vec<Option<Available>> {
        let mut incoming = vec![None; body.blocks.len()];
        incoming[index(body.entry)] = Some(Available::new());
        let mut queue = VecDeque::from([body.entry]);
        let mut queued = vec![false; body.blocks.len()];
        while let Some(id) = queue.pop_front() {
            queued[index(id)] = false;
            let block = &body.blocks[id];
            let mut live = incoming[index(id)].clone().expect("reachable block");
            self.reset(Site::entry(id), &mut live);
            let mut unwind = block.unwind.map(|_| live.clone());
            for i in 0..block.statements.len() {
                self.step(Site::statement(id, i), &mut live);
                if let Some(old) = &mut unwind {
                    old.retain(|k| live.contains(k));
                }
            }
            let edges = block
                .terminator
                .successors()
                .map(|to| (to, &live))
                .chain(block.unwind.zip(unwind.as_ref()));
            for (to, facts) in edges {
                let changed = match &mut incoming[index(to)] {
                    Some(old) => {
                        let len = old.len();
                        old.retain(|k| facts.contains(k));
                        len != old.len()
                    }
                    empty => {
                        *empty = Some(facts.clone());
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

    pub(super) fn replacements(
        &self,
        body: &mir::Body,
    ) -> (BTreeSet<BoxId>, HashMap<Site, Available>) {
        let mut used = BTreeSet::new();
        let mut at = HashMap::new();
        for ((id, block), state) in body.blocks.iter().zip(self.solve(body)) {
            let Some(mut live) = state else { continue };
            self.reset(Site::entry(id), &mut live);
            for site in (0..block.statements.len())
                .map(|i| Site::statement(id, i))
                .chain(std::iter::once(Site::end(id)))
            {
                if let Some(uses) = self.sites.get(&site) {
                    let hits: Available = uses
                        .operands
                        .iter()
                        .flatten()
                        .copied()
                        .filter(|k| live.contains(k))
                        .collect();
                    if !hits.is_empty() {
                        used.extend(&hits);
                        at.insert(site, hits);
                    }
                }
                self.step(site, &mut live);
            }
        }
        (used, at)
    }
}
