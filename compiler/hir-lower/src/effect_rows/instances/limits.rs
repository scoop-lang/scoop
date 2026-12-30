//! Collect only upper bounds imposed by fixed callback consumers. Do not
//! solve a conditional emission backwards, or infer from a desired result.
use super::*;

impl Walk<'_> {
    pub(in crate::effect_rows) fn observe_callback_inputs(
        &mut self,
        inputs: &[Value],
        formal: &[Value],
    ) {
        if !self.lower.effect_rows.instances.collect_limits {
            return;
        }
        for (actual, expected) in inputs.iter().zip(formal) {
            let (Value::Function(a), Value::Function(b)) = (actual, expected) else {
                continue;
            };
            let upper = b.row.max();
            if upper == Fixed::all() || upper.is_symbolic() || b.row.parameters().next().is_some() {
                continue;
            }
            let Some((&variable, mask)) = a.row.transfers().next() else {
                continue;
            };
            if a.row != Row::param(variable).intersect(mask) {
                continue;
            }
            let Some(id) = variable.owner else { continue };
            let state = &self.lower.effect_rows;
            let Some(&owner) = state.instances.receivers.get(&id) else {
                continue;
            };
            if state.instances.interfaces.contains_key(&owner) {
                continue;
            }
            let start = state.declarations.get(&id).map_or(0, |d| d.bounds.len());
            let Some(position) = (variable.index as usize).checked_sub(start) else {
                continue;
            };
            // Only the original input is a reverse source. Locally masked
            // rows and partial applications are checked in the forward pass.
            if state.instances.layouts[&owner].get(position) != Some(mask) {
                continue;
            }
            self.lower
                .effect_rows
                .instances
                .limits
                .entry((owner, position))
                .and_modify(|old| *old = old.intersect(&upper))
                .or_insert(upper);
        }
    }
}

impl Lowerer {
    pub(in crate::effect_rows) fn start_callback_limits(&mut self) {
        self.effect_rows.instances.collect_limits =
            !self.effect_rows.instances.constructors.is_empty();
    }

    pub(in crate::effect_rows) fn finish_callback_limits(&mut self, results: &mut Contracts) {
        let effects: &mut State = &mut self.effect_rows;
        let state = &mut effects.instances;
        state.collect_limits = false;
        if state.limits.is_empty() {
            return;
        }
        for (&key, fields) in &state.constructors {
            let Constructor::Class(id) = key else {
                continue;
            };
            let owner = self.class_applications
                [self.classes[self.class_constructors[id].owner].self_application]
                .template;
            let Some(d) = effects.constructors.declarations.get_mut(&key) else {
                continue;
            };
            for field in fields {
                let Some(limit) = state.limits.get(&(owner, field.first)) else {
                    continue;
                };
                let Value::Function(callback) = &d.params[field.input] else {
                    continue;
                };
                let Some(&var) = callback.row.parameters().next() else {
                    continue;
                };
                let bound = d.bounds[&var].intersect(limit);
                d.bounds.insert(var, bound.clone());
                state.layouts.get_mut(&owner).unwrap()[field.first] = bound;
            }
            results
                .get_mut(&Node::Constructor(key))
                .unwrap()
                .bounds
                .clone_from(&d.bounds);
        }
        for (&id, owner) in &state.receivers {
            let c = results.get_mut(&Node::Function(id)).unwrap();
            let first = c.bounds.len() - c.receiver_rows as usize;
            for (bound, upper) in c.bounds.values_mut().skip(first).zip(&state.layouts[owner]) {
                bound.clone_from(upper);
            }
        }
    }
}
