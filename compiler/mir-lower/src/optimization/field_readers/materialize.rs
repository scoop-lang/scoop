//! Build one internal entry and replace the eligible calls to its source.

use scoop_identity::{
    CallableMaterialization, GeneratedCallableKey, StructuralDefinitionSiteRole, SyntheticLocalRole,
};

use super::{LocalValueRegistry, Reader, Site, forwards_parameter, index, mir, statement_call_mut};

impl Reader {
    pub(super) fn create(
        &self,
        module: &mut mir::Module,
        original: CallableMaterialization,
        registry: &mut LocalValueRegistry,
    ) -> mir::FunctionId {
        let worker = module.functions.alloc(self.body.clone());
        let function = &mut module.functions[worker];
        let originals = std::mem::take(&mut function.params);
        let mut fields = std::collections::HashMap::new();
        for (param, projection) in originals.iter().zip(&self.parameters) {
            if let Some(projection) = projection {
                for (index, field) in &projection.fields {
                    let local = function.body.locals.alloc(mir::Local {
                        name: field.name.clone(),
                        ty: field.ty.clone(),
                        mutable: false,
                        debug_variable: Default::default(),
                    });
                    fields.insert((param.local, *index), local);
                    function.params.push(mir::Param {
                        name: field.name.clone(),
                        ty: field.ty.clone(),
                        local,
                    });
                }
            } else {
                function.params.push(param.clone());
            }
        }
        if let Some(plan) = &self.conditional {
            let projection = self
                .parameters
                .iter()
                .flatten()
                .find(|p| p.class.is_some())
                .expect("a conditional reader has a class argument");
            plan.apply(&mut function.body, &fields, &projection.fields);
        } else {
            for (_, block) in function.body.blocks.iter_mut() {
                for statement in &mut block.statements {
                    if let Some(call) = statement_call_mut(statement)
                        && forwards_parameter(call, self.callee, &originals, &self.parameters)
                    {
                        self.project_args(call);
                        call.target = mir::CallTarget::Direct(mir::Callee::User(worker));
                    }
                }
                mir::visit_block_exprs_mut(block, &mut |expr| {
                    replace_field(expr, &fields);
                });
            }
        }
        function.name = match self.callee {
            mir::Callee::External(id) => format!("external{}.$fields", index(id)),
            _ => format!("{}.$fields", function.name),
        };
        let key = GeneratedCallableKey::FieldReader {
            cone: module.cone,
            function: original,
        };
        super::super::private_calls::register(
            module,
            worker,
            key,
            self.signature.clone(),
            registry,
        );
        worker
    }

    fn project_args(&self, call: &mut mir::Call) {
        for (arg, projection) in std::mem::take(&mut call.args)
            .into_iter()
            .zip(&self.parameters)
        {
            if let Some(projection) = projection {
                call.args
                    .extend(projection.fields.iter().map(|(index, field)| {
                        mir::Expr::new(
                            field.ty.clone(),
                            mir::ExprKind::FieldAccess {
                                receiver: Box::new(arg.clone()),
                                index: *index,
                            },
                        )
                    }));
            } else {
                call.args.push(arg);
            }
        }
    }

    pub(super) fn replace_call(
        &self,
        module: &mut mir::Module,
        site: Site,
        worker: mir::FunctionId,
        registry: &mut LocalValueRegistry,
    ) {
        let owner = super::inline::owner(module, site.caller)
            .expect("a private reader has a source caller");
        let body = &mut module.functions[site.caller].body;
        let statement = &mut body.blocks[site.block].statements[site.statement];
        let span = statement.span;
        let debug_origin = statement.debug_origin.clone();
        let call = statement_call_mut(statement).expect("selected reader call");
        let mut snapshots = Vec::new();
        // With compound operands, keep every argument's observation in its
        // original position, including unused fields which can trap or allocate.
        if self
            .parameters
            .iter()
            .zip(&call.args)
            .any(|(p, a)| p.is_some() && !matches!(a.kind, mir::ExprKind::Local(_)))
        {
            for arg in &mut call.args {
                let ty = arg.ty.clone();
                let local = body.locals.alloc(mir::Local {
                    name: "$reader.arg".into(),
                    ty: ty.clone(),
                    mutable: false,
                    debug_variable: Default::default(),
                });
                registry.record_generated_local(
                    site.caller,
                    local,
                    owner,
                    StructuralDefinitionSiteRole::SyntheticValue,
                    SyntheticLocalRole::Temporary,
                );
                let init = std::mem::replace(arg, mir::Expr::local(local, ty));
                snapshots.push(mir::Statement {
                    span,
                    debug_origin: debug_origin.clone(),
                    kind: mir::StatementKind::ValDecl { local, init },
                });
            }
        }
        self.project_args(call);
        call.target = mir::CallTarget::Direct(mir::Callee::User(worker));
        body.blocks[site.block]
            .statements
            .splice(site.statement..site.statement, snapshots);
    }
}

pub(super) fn replace_field(
    expr: &mut mir::Expr,
    fields: &std::collections::HashMap<(mir::LocalId, u32), mir::LocalId>,
) {
    if let mir::ExprKind::FieldAccess { receiver, index } = &expr.kind
        && let mir::ExprKind::Local(object) = receiver.kind
        && let Some(local) = fields.get(&(object, *index))
    {
        expr.kind = mir::ExprKind::Local(*local);
    }
}
