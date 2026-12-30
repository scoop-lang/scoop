//! A variant has its own payload slots. A value of the enum carries only
//! its type arguments, so fields from different alternatives cannot alias.
use super::declarations::Binder;
use super::*;

impl Lowerer {
    pub(crate) fn variant_effect_contract(
        &mut self,
        variant: &ast::VariantDecl,
    ) -> Option<Box<wire::Contract<TypeId>>> {
        use ast::VariantDeclKind as Kind;
        let mut binder = Binder::default();
        let params: Vec<Value> = match &variant.kind {
            Kind::Unit | Kind::Constant(_) => return None,
            Kind::Positional(items) => items
                .iter()
                .map(|item| self.effect_value(&item.ty, &mut binder, false))
                .collect(),
            Kind::Named(fields) | Kind::Constructor(fields) => fields
                .iter()
                .map(|field| {
                    let value = self.effect_value(&field.ty, &mut binder, false);
                    if matches!(field.syntax, ast::ParameterSyntax::Vararg { .. }) {
                        Value::group(vec![value]).invariant()
                    } else {
                        value
                    }
                })
                .collect(),
        };
        if params.iter().all(|v| matches!(v, Value::Plain)) {
            return None;
        }
        Some(Box::new(
            Contract {
                receiver_rows: 0,
                binding_access: Vec::new(),
                params,
                result: Value::Plain,
                row: Row::empty(),
                normal: Cond::always(),
                bounds: BTreeMap::new(),
            }
            .export(),
        ))
    }

    pub(super) fn variant_payload_index(&self, field: hir::EnumVariantFieldApplication) -> usize {
        let owner = self.enum_applications[field.variant.owner].template;
        if let Some(loaded) = self.loaded_enum_definitions.get(&owner) {
            loaded
                .field_index(self.enum_variant_index(field.variant) as usize, field.field)
                .expect("the selected payload belongs to the imported variant")
        } else {
            self.enum_member_identities
                .as_ref()
                .and_then(|members| members.field_declaration(field.field))
                .expect("the selected payload belongs to the current variant")
                .local_index() as usize
        }
    }

    pub(super) fn variant_slot(
        &mut self,
        application: hir::EnumVariantApplication,
        index: usize,
    ) -> (TypeId, Value) {
        let owner = &self.enum_applications[application.owner];
        let variant = &self.enum_definition(owner.template).variants
            [self.enum_variant_index(application) as usize];
        let ty = variant.fields[index].ty;
        let Some(contract) = variant.effect_contract.as_deref() else {
            return (ty, Value::Plain);
        };
        let value = Value::import(&contract.params[index]);
        let args = owner.arguments.clone();
        (ty, value.instantiate_types(self, &args))
    }
}

impl Walk<'_> {
    pub(super) fn variant_payload(
        &mut self,
        variant: hir::EnumVariantApplication,
        index: usize,
        subject: &Value,
    ) -> Value {
        let (ty, mut slot) = self.lower.variant_slot(variant, index);
        if !matches!(subject, Value::Plain) {
            self.lower.apply_value_arguments(ty, &mut slot, subject);
        }
        slot
    }

    pub(super) fn construct_variant(
        &mut self,
        variant: hir::EnumVariantApplication,
        args: &[hir::Expr],
        expr: &hir::Expr,
    ) -> Flow {
        let (mut flow, values) = self.arguments(args);
        let slots = (0..values.len())
            .map(|index| self.lower.variant_slot(variant, index))
            .collect::<Vec<_>>();
        let arguments = &self.lower.enum_applications[variant.owner].arguments;
        let mut parameters = arguments
            .iter()
            .map(|ty| self.lower.erased_value(*ty))
            .collect::<Vec<_>>();

        // Generic positions belong to the owning enum. Infer the projection
        // from all producing fields before checking any consuming fields.
        let mut invariant = false;
        if parameters.iter().any(|v| !matches!(v, Value::Plain)) {
            let mut sources = vec![None; parameters.len()];
            let mut consumers = vec![None; parameters.len()];
            for ((ty, _), value) in slots.iter().zip(&values) {
                self.lower
                    .collect_generic_values(*ty, value, true, &mut sources);
                self.lower
                    .collect_generic_values(*ty, value, false, &mut consumers);
            }
            let origin = expr.origin.definition();
            let supplied = self
                .lower
                .effect_rows
                .type_arguments
                .get(&(origin.context, origin.span));
            for (index, view) in parameters.iter_mut().enumerate() {
                if matches!(view, Value::Plain) {
                    continue;
                }
                let explicit = supplied
                    .map(|v| v.field(index))
                    .filter(|v| !matches!(v, Value::Plain));
                invariant |= consumers[index].is_some();
                // A variant omitting T delivers no T. A consumer alone
                // must accept the full declared view of T.
                let candidate = explicit.or_else(|| sources[index].take());
                if candidate.is_none() && consumers[index].is_none() {
                    *view = Value::Bottom;
                } else if let Some(value) = candidate.filter(|v| !matches!(v, Value::Plain)) {
                    *view = value;
                }
            }
        }
        let view = Value::group(parameters);
        for (((ty, mut slot), value), arg) in slots.into_iter().zip(&values).zip(args) {
            if !matches!(view, Value::Plain) {
                self.lower.apply_value_arguments(ty, &mut slot, &view);
            }
            self.check_value(value, &slot, arg.span);
        }
        flow.value = if invariant { view.invariant() } else { view };
        flow
    }
}
