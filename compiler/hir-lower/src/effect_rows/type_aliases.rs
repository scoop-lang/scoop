//! An alias is resolved once in its declaration scope. At a use, the
//! ordinary type resolver supplies its exact target and binder substitution.
//! Static callback contracts follow that substitution without changing TypeId.
use super::*;
use declarations::Binder;

#[derive(Clone)]
pub(super) struct Application {
    target: TypeId,
    outer: usize,
    contract: Option<Box<Contract>>,
}

fn alias_selector(ty: &ast::TypeRef) -> Option<(&ast::Ident, &[ast::TypeRef])> {
    use ast::TypeRefKind as T;
    match &ty.kind {
        T::Named(name) => Some((name, &[])),
        T::Generic(name, args)
        | T::AppliedMember {
            name,
            arguments: args,
            ..
        } => Some((name, args)),
        T::Qualified { path, arguments } => Some((path.last()?, arguments)),
        _ => None,
    }
}

impl Lowerer {
    pub(crate) fn type_alias_effect_contract(
        &mut self,
        target: &ast::TypeRef,
    ) -> Option<Box<wire::Contract<TypeId>>> {
        if !self.has_contract(target) {
            return None;
        }
        let mut binder = Binder::default();
        let result = self.effect_value(target, &mut binder, true);
        Some(Box::new(
            Contract {
                receiver_rows: 0,
                binding_access: Vec::new(),
                row: Row::empty(),
                normal: Cond::always(),
                bounds: binder.bounds,
                params: Vec::new(),
                result,
            }
            .export(),
        ))
    }

    pub(crate) fn import_alias_effect_contract(
        &mut self,
        record: &wire::SignatureContract<scoop_identity::SignatureTypeKey>,
        bindings: &crate::imported_core::ImportedTypeBindings,
        span: Span,
    ) -> Box<wire::Contract<TypeId>> {
        Box::new(
            self.import_effects(Some(record.clone()), bindings, span)
                .export(),
        )
    }

    pub(crate) fn record_alias_effects(
        &mut self,
        template: &crate::aliases::AliasTemplate,
        name: &ast::Ident,
        actual: &[TypeId],
    ) {
        if template.effect_contract.is_none()
            && actual.is_empty()
            && self.erased_value(template.target) == Value::Plain
        {
            return;
        }
        let contract = template
            .effect_contract
            .as_deref()
            .map(|source| Box::new(Contract::import(source).instantiate_types(self, actual)));
        self.effect_rows.type_aliases.insert(
            (self.current_file, name.span),
            Application {
                target: template.target,
                outer: template.outer_parameter_count,
                contract,
            },
        );
    }

    pub(super) fn alias_effect_value(
        &mut self,
        ty: &ast::TypeRef,
        binder: &mut Binder,
        generalize: bool,
    ) -> Option<Value> {
        let (name, args) = alias_selector(ty)?;
        let application = self
            .effect_rows
            .type_aliases
            .get(&(self.current_file, name.span))?;
        let mut value = if let Some(contract) = &application.contract {
            // An omitted outer callback row is fresh only at a direct
            // parameter. Nested and stored uses receive its upper bound.
            let substitution = contract
                .bounds
                .iter()
                .map(|(parameter, upper)| {
                    let row = if generalize {
                        Row::param(binder.fresh(upper.clone())).intersect(upper)
                    } else {
                        Row::fixed(upper.clone())
                    };
                    (*parameter, row)
                })
                .collect();
            contract.result.substitute(&substitution)
        } else {
            let mut value = self.erased_value(application.target);
            if let Value::Function(function) = &mut value
                && generalize
            {
                function.row = Row::param(binder.fresh(Fixed::all()));
            }
            value
        };
        let (target, outer) = (application.target, application.outer);
        if outer != 0 || !args.is_empty() {
            let host = match &ty.kind {
                ast::TypeRefKind::AppliedMember { owner, .. } if outer != 0 => {
                    self.effect_value(owner, binder, false)
                }
                _ => Value::Plain,
            };
            let mut arguments = (0..outer).map(|i| host.field(i)).collect::<Vec<_>>();
            arguments.extend(args.iter().map(|arg| self.effect_value(arg, binder, false)));
            self.apply_value_arguments(target, &mut value, &Value::group(arguments));
        }
        Some(value)
    }

    pub(super) fn has_contract(&self, ty: &ast::TypeRef) -> bool {
        use ast::TypeRefKind as T;
        if self.upper_value(ty).is_some() {
            return true;
        }
        if let Some((name, _)) = alias_selector(ty)
            && self
                .effect_rows
                .type_aliases
                .get(&(self.current_file, name.span))
                .is_some_and(|applied| applied.contract.is_some())
        {
            return true;
        }
        match &ty.kind {
            T::Function(f) => {
                f.effects.row.is_some()
                    || f.effects.forbids.is_some()
                    || f.parameters.iter().any(|ty| self.has_contract(ty))
                    || f.receiver
                        .as_deref()
                        .is_some_and(|ty| self.has_contract(ty))
                    || self.has_contract(&f.return_type)
            }
            T::Tuple(items)
            | T::Generic(_, items)
            | T::Qualified {
                arguments: items, ..
            } => items.iter().any(|ty| self.has_contract(ty)),
            T::AppliedMember {
                owner, arguments, ..
            } => self.has_contract(owner) || arguments.iter().any(|ty| self.has_contract(ty)),
            T::Nullable(inner) => self.has_contract(inner),
            _ => false,
        }
    }
}
