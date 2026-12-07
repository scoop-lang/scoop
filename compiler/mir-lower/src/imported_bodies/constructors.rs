//! Import constructor bodies whose lowering role specifies the exact field operations.
use super::*;

impl Lowerer {
    pub(super) fn lower_imported_constructors(
        &mut self,
        module: &hir::Module,
        bodies: &mut ImportedBodies,
    ) {
        for (source, declaration) in module.imported_dependency_callables.iter() {
            let Some(ImportedCallableTarget {
                entry:
                    ImportedCallableEntry::Scoop {
                        callable,
                        native_c: None,
                    },
                lowering_role,
                has_constructor_template,
                signature,
                ..
            }) = self.imported_dependency_callable_map.get(&source).cloned()
            else {
                continue;
            };
            let owner = match lowering_role {
                mir::MirCallableLoweringRoleV1::PrimaryValueConstructor { owner }
                | mir::MirCallableLoweringRoleV1::FieldwiseClassInitializer { owner } => owner,
                _ => {
                    if has_constructor_template {
                        bodies.unsupported.insert(callable);
                    }
                    continue;
                }
            };
            let scoop_identity::CallableTemplateOrigin::Constructor(constructor) =
                declaration.reference().declaration()
            else {
                unreachable!("selected constructor bodies retain their declaration");
            };
            let materialization = scoop_identity::CallableMaterialization::new(
                scoop_identity::CallableTemplateOwner::Constructor(constructor),
                scoop_identity::CallableMaterializationContext::NoSubstitution,
            );
            let gc_effect = self.external_callables[callable].gc_effect();
            let source_type = |exact| {
                module
                    .exact_type_identities
                    .type_for_identity(exact)
                    .expect("selected constructor signatures retain concrete HIR types")
            };
            let mut lowerer = self.body_lowerer(
                module,
                crate::local_values::BodyOwner::Imported(callable),
                materialization,
                mir::ImmortalObjectOwner::Callable(materialization),
            );
            let owner_ty = lowerer.lower_type(source_type(owner));
            let params = signature
                .receiver()
                .into_option()
                .into_iter()
                .chain(signature.parameters().iter().copied())
                .enumerate()
                .map(|(index, exact)| {
                    let ty = lowerer.lower_type(source_type(exact));
                    let name = format!("arg{index}");
                    let local = lowerer.locals.alloc(mir::Local {
                        debug_variable: Default::default(),
                        name: name.clone(),
                        ty: ty.clone(),
                        mutable: false,
                    });
                    mir::Param { name, ty, local }
                })
                .collect::<Vec<_>>();
            let locals = lowerer.locals;
            let (return_ty, statements) = match owner_ty {
                mir::Type::Struct(struct_id) => {
                    let args = params.iter().map(parameter_value).collect();
                    let value = smir::Expr::new(
                        owner_ty.clone(),
                        smir::ExprKind::StructInit { struct_id, args },
                    );
                    (
                        owner_ty,
                        vec![statement(smir::StatementKind::Return { value })],
                    )
                }
                mir::Type::Class(class) => {
                    let mir::ClassRepresentation::Declared(fields) =
                        &self.classes[class].representation
                    else {
                        continue;
                    };
                    let Some(stores) = initializer_body(&params, &fields.fields) else {
                        continue;
                    };
                    (mir::Type::Unit, stores)
                }
                _ => continue,
            };
            let body = cfg::lower(
                smir::Body {
                    locals,
                    statements,
                    coroutine_eh: None,
                },
                return_ty.clone(),
                &self.enums.defs,
                &self.classes,
            );
            if self.profiling.is_some() {
                bodies.call_sites.insert(callable, body.call_sites);
            }
            let body = body.body;
            bodies.functions.insert(
                callable,
                mir::Function {
                    inline_hint: false,
                    debug_origin: Default::default(),
                    name: "imported fieldwise constructor".into(),
                    gc_effect,
                    params,
                    return_ty,
                    body,
                },
            );
        }
    }
}

fn parameter_value(param: &mir::Param) -> smir::Expr {
    smir::Expr::local(param.local, param.ty.clone())
}

fn statement(kind: smir::StatementKind) -> smir::Statement {
    smir::Statement {
        debug_origin: Default::default(),
        span: hir::Span::new(0, 0),
        kind,
    }
}

fn initializer_body(params: &[mir::Param], fields: &[mir::Field]) -> Option<Vec<smir::Statement>> {
    let (receiver, arguments) = params.split_first()?;
    if arguments.len() > fields.len() {
        return None;
    }
    let mut stores = Vec::with_capacity(fields.len() + 1);
    for (index, field) in fields.iter().enumerate() {
        let value = if let Some(param) = arguments.get(index) {
            if param.ty != field.ty {
                return None;
            }
            parameter_value(param)
        } else {
            let mir::Type::Integer(kind) = field.ty else {
                return None;
            };
            let zero = mir::MirIntegerConstant::from_raw_bits(kind, 0)?;
            smir::Expr::new(field.ty.clone(), smir::ExprKind::IntegerLiteral(zero))
        };
        stores.push(statement(smir::StatementKind::FieldSet {
            object: parameter_value(receiver),
            index: u32::try_from(index).ok()?,
            value,
        }));
    }
    stores.push(statement(smir::StatementKind::Return {
        value: smir::Expr::unit(),
    }));
    Some(stores)
}
