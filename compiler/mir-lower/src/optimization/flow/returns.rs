//! Propagate exact factory results to dynamic receivers without copying the factory.

use std::cell::RefCell;
use std::collections::HashMap;

use super::{ActualType, Analysis, State, ValueFacts, mir};
use crate::imported_bodies::{ImportedBodies, InterfaceTargets};
use crate::optimization::allocation::{defined_local, local_alias, statement_alias};
use crate::optimization::{call, dispatch, graph::index};

#[derive(Clone, Copy)]
pub(in crate::optimization) struct ReturnBodies<'a> {
    pub templates: Option<&'a la_arena::Arena<mir::Function>>,
    pub imported: &'a ImportedBodies,
    pub selected: &'a mir::SelectedExternalMirSet,
    pub dispatch: &'a InterfaceTargets,
}

struct PreviousReturn {
    callee: mir::Callee,
    args: Vec<ValueFacts>,
    actual: Option<ActualType>,
}

pub(super) struct ReceiverReturns<'a> {
    bodies: ReturnBodies<'a>,
    needed: Vec<bool>,
    previous: RefCell<HashMap<mir::LocalId, PreviousReturn>>,
}

impl<'a> ReceiverReturns<'a> {
    pub fn new(function: &mir::Function, bodies: ReturnBodies<'a>) -> Self {
        let mut sources = vec![Vec::new(); function.body.locals.len()];
        let mut pending = Vec::new();
        for (_, block) in function.body.blocks.iter() {
            for statement in &block.statements {
                if let mir::StatementKind::Call(effect) = &statement.kind
                    && let Some(receiver) = call(effect).target.receiver().and_then(local_alias)
                {
                    pending.push(receiver);
                }
                if let Some(destination) = defined_local(statement)
                    && let Some(source) = statement_alias(statement)
                {
                    sources[index(destination)].push(source);
                }
            }
        }
        let mut needed = vec![false; sources.len()];
        while let Some(local) = pending.pop() {
            if !std::mem::replace(&mut needed[index(local)], true) {
                pending.extend(&sources[index(local)]);
            }
        }
        Self {
            bodies,
            needed,
            previous: RefCell::default(),
        }
    }

    pub fn actual(
        &self,
        analysis: &Analysis<'_>,
        destination: mir::LocalId,
        call: &mir::Call,
        state: &State,
    ) -> Option<ActualType> {
        if !self.needed[index(destination)] || analysis.addressed.contains(&destination) {
            return None;
        }
        let resolved;
        let call = if let Some(receiver) = call.target.receiver() {
            resolved = dispatch::direct_call(
                analysis.module,
                self.bodies.selected,
                self.bodies.dispatch,
                call,
                &analysis.function.body.locals[destination].ty,
                analysis.expression(receiver, state).actual,
            )?;
            &resolved
        } else {
            call
        };
        let mir::CallTarget::Direct(callee) = call.target else {
            return None;
        };
        let module = analysis.module;
        let locals = self.bodies.templates.unwrap_or(&module.functions);
        let function = match callee {
            mir::Callee::User(id) => &locals[id],
            mir::Callee::Monomorphized(id) => &locals[module.meta.instances[id].function],
            mir::Callee::External(id) => self.bodies.imported.functions.get(&id)?,
            _ => return None,
        };
        let args: Vec<_> = call
            .args
            .iter()
            .map(|arg| {
                let mut facts = analysis.expression(arg, state);
                facts.alias = None;
                facts
            })
            .collect();
        if let Some(last) = self.previous.borrow().get(&destination)
            && last.callee == callee
            && last.args == args
        {
            return last.actual;
        }
        // Analyze one stable body. Nested calls retain their declared result facts.
        let actual = Analysis::new(module, function, analysis.types)
            .with_arguments(&args)
            .returned_actual();
        self.previous.borrow_mut().insert(
            destination,
            PreviousReturn {
                callee,
                args,
                actual,
            },
        );
        actual
    }
}
