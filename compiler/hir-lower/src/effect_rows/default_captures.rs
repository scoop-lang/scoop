//! A local in a default expression is owned by the definition site. The same
//! expression can be expanded into many callers, each with fresh bindings.

use super::*;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Default {
    Export(hir::ExportDefaultExprId),
    Local(crate::defaults::LocalDefaultExprId),
}

impl Lowerer {
    pub(super) fn default_capture_nodes(&self, captures: &Environment, nodes: &mut Vec<Node>) {
        if self.export_default_exprs.is_empty() && self.local_default_exprs.is_empty() {
            return;
        }
        let bindings = self
            .local_functions
            .iter()
            .flat_map(|(_, f)| &f.captures)
            .chain(self.lambdas.iter().flat_map(|(_, f)| &f.captures))
            .chain(
                self.anonymous_functions
                    .iter()
                    .flat_map(|(_, f)| &f.captures),
            )
            .map(|c| c.binding)
            .collect::<HashSet<_>>();
        let exported = self
            .export_default_exprs
            .iter()
            .map(|(id, d)| (Default::Export(id), &d.expression));
        let local = self
            .local_default_exprs
            .iter()
            .map(|(id, d)| (Default::Local(id), &d.body.expression));
        for (id, expression) in exported.chain(local) {
            if expression.locals.iter().any(|(_, local)| {
                bindings.contains(&local.binding)
                    && !captures.contains_key(&ValueSource::Local(local.binding))
            }) {
                nodes.push(Node::Default(id));
            }
        }
    }

    pub(super) fn analyze_default_captures(
        &mut self,
        id: Default,
        functions: &Contracts,
        captures: &Environment,
        mode: Mode,
    ) -> Analysis {
        let exported = self.export_default_exprs.clone();
        let local = self.local_default_exprs.clone();
        let expression = match id {
            Default::Export(id) => &exported[id].expression,
            Default::Local(id) => &local[id].body.expression,
        };
        self.current_file = expression.origin.file as usize;
        let mut walk = Walk::new(self, functions, &expression.locals, captures, mode, false);
        for param in &expression.value_parameters {
            let binding = ValueSource::Local(expression.locals[param.local].binding);
            walk.values.insert(binding, captures[&binding].clone());
        }
        let prefix = walk.prefix(
            &expression.statements,
            std::slice::from_ref(&expression.value),
        );
        let flow = prefix.then(walk.expr(&expression.value), mode);
        // Only captured values flow to lexical functions. The initializer's
        // execution still occurs at each call that omits this argument.
        Analysis {
            contract: Contract {
                receiver_rows: 0,
                binding_access: walk.binding_access,
                params: Vec::new(),
                result: Value::Plain,
                row: flow.row,
                normal: flow.fall,
                bounds: BTreeMap::new(),
            },
            values: walk.values,
            dependencies: walk.edges,
            captures: walk.reads,
        }
    }
}
