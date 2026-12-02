//! Build one internal entry and replace the eligible calls to its source.
use std::collections::BTreeSet;

use scoop_identity::{
    CallableOwner, GeneratedCallableKey, PersistentFunctionId, StructuralDefinitionSiteRole,
    SyntheticLocalRole,
};

use super::{
    LocalValueRegistry, Reader, Site, forwards_object, index, is_local, mir, statement_call_mut,
};

impl Reader {
    pub(super) fn create(
        &self,
        module: &mut mir::Module,
        original: PersistentFunctionId,
        registry: &mut LocalValueRegistry,
    ) -> mir::FunctionId {
        let worker = module.functions.alloc(self.body.clone());
        let function = &mut module.functions[worker];
        let object = function.params[0].local;
        let mir::ClassRepresentation::Declared(class) = &module.classes[self.class].representation
        else {
            unreachable!()
        };
        let mut params = Vec::with_capacity(self.fields.len());
        for &field in &self.fields {
            let field = &class.fields[field as usize];
            let local = function.body.locals.alloc(mir::Local {
                debug_variable: Default::default(),
                name: field.name.clone(),
                ty: field.ty.clone(),
                mutable: false,
            });
            params.push(mir::Param {
                name: field.name.clone(),
                ty: field.ty.clone(),
                local,
            });
        }
        for (_, block) in function.body.blocks.iter_mut() {
            mir::visit_block_exprs_mut(block, &mut |expr| {
                if let mir::ExprKind::FieldAccess { receiver, index } = &expr.kind
                    && is_local(receiver, object)
                {
                    expr.kind = mir::ExprKind::Local(
                        params[self
                            .fields
                            .binary_search(index)
                            .expect("analyzed field projection")]
                        .local,
                    );
                }
            });
            for statement in &mut block.statements {
                if let Some(call) = statement_call_mut(statement)
                    && forwards_object(call, self.callee, object)
                {
                    call.target = mir::CallTarget::Direct(mir::Callee::User(worker));
                    call.args.splice(
                        ..1,
                        params
                            .iter()
                            .map(|p| mir::Expr::local(p.local, p.ty.clone())),
                    );
                }
            }
        }
        function.params.splice(..1, params);
        function.name = match self.callee {
            mir::Callee::External(id) => format!("external{}.$fields", index(id)),
            _ => format!("{}.$fields", function.name),
        };
        for (_, local) in function.body.locals.iter_mut() {
            local.debug_variable = Default::default();
        }
        let key = mir::GeneratedCallableRecord::from_key(GeneratedCallableKey::FieldReader {
            cone: module.cone,
            function: original,
        })
        .expect("generated field reader key is encodable");
        let subject = mir::CallableSignatureSubject::strong(CallableOwner::Generated(key.id()));
        module
            .meta
            .generated_callables
            .insert_new(mir::MirGeneratedCallableIdentity::new(
                worker, &key, subject,
            ));
        module
            .meta
            .callable_signatures
            .insert_new(mir::CallableSignatureRecord::new(
                subject,
                self.signature.clone(),
            ));
        let owner = scoop_identity::CallableMaterialization::new(
            scoop_identity::CallableTemplateOwner::Generated(key.id()),
            scoop_identity::CallableMaterializationContext::NoSubstitution,
        );
        registry.record_generated_parameters(worker, owner, &function.params, false);
        let parameters: BTreeSet<_> = function.params.iter().map(|p| p.local).collect();
        for (local, _) in function.body.locals.iter() {
            if !parameters.contains(&local) {
                registry.record_generated_local(
                    worker,
                    local,
                    owner,
                    StructuralDefinitionSiteRole::SyntheticValue,
                    SyntheticLocalRole::Temporary,
                );
            }
        }
        module.top_level.push(worker);
        worker
    }

    pub(super) fn replace_call(
        &self,
        module: &mut mir::Module,
        site: Site,
        worker: mir::FunctionId,
    ) {
        let mir::ClassRepresentation::Declared(class) = &module.classes[self.class].representation
        else {
            unreachable!()
        };
        let call = statement_call_mut(
            &mut module.functions[site.caller].body.blocks[site.block].statements[site.statement],
        )
        .expect("selected reader call");
        let object = call.args[0].clone();
        call.args.splice(
            ..1,
            self.fields.iter().map(|&index| {
                mir::Expr::new(
                    class.fields[index as usize].ty.clone(),
                    mir::ExprKind::FieldAccess {
                        receiver: Box::new(object.clone()),
                        index,
                    },
                )
            }),
        );
        call.target = mir::CallTarget::Direct(mir::Callee::User(worker));
    }
}
