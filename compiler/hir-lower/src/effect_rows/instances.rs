//! Finite, positive refinements of nominal values. A method's last binders
//! belong to its receiver. Bind them before inferring the call's own rows.
use super::*;
use hir::ImportedCallableSource;
use hir::{
    InterfaceMethodReference as Member, SourceContextConstructor as Constructor,
    SourceNominalId as Owner,
};

mod limits;
mod projection;

#[derive(Clone, Default)]
pub(super) struct Instances {
    layouts: HashMap<Owner, Vec<Fixed>>,
    pub(super) collect_limits: bool,
    limits: HashMap<(Owner, usize), Fixed>,
    interfaces: HashMap<Owner, Vec<Member>>,
    associated: HashMap<FunctionId, usize>,
    fields: HashMap<hir::PropertyId, FieldRows>,
    constructors: HashMap<Constructor, Vec<FieldRows>>,
    receivers: HashMap<FunctionId, Owner>,
}

#[derive(Clone, Copy)]
struct FieldRows {
    input: usize,
    first: usize,
    count: usize,
}

impl Instances {
    pub(super) fn has_layout(&self, owner: Owner) -> bool {
        self.layouts.contains_key(&owner)
    }
}

impl Value {
    pub(super) fn arguments(&self) -> &Self {
        if let Self::Instance(base, _) = self {
            base
        } else {
            self
        }
    }

    pub(super) fn set_arguments(&mut self, value: Self) {
        if let Self::Instance(base, _) = self {
            **base = value;
        } else {
            *self = value;
        }
    }

    pub(super) fn instance_row(&self, index: usize) -> Row {
        match self {
            Self::Instance(_, rows) => rows.get(index).cloned().unwrap_or_else(Row::all),
            Self::Bottom => Row::empty(),
            _ => Row::all(),
        }
    }

    pub(super) fn field_rows(&self, property: hir::PropertyId, lower: &Lowerer, value: &mut Self) {
        let Some(slot) = lower.effect_rows.instances.fields.get(&property) else {
            return;
        };
        if matches!(self, Self::Bottom) {
            *value = Self::Bottom;
        } else if let Self::Function(c) = value {
            c.row = self.instance_row(slot.first);
        } else {
            let rows = (slot.first..slot.first + slot.count)
                .map(|i| self.instance_row(i))
                .collect();
            *value = Self::Instance(Box::new(value.arguments().clone()), rows);
        }
    }
}

impl Contract {
    pub(super) fn receiver_value(&self, base: Value) -> Value {
        if self.receiver_rows == 0 {
            return base;
        }
        let rows = self
            .bounds
            .iter()
            .skip(self.bounds.len() - self.receiver_rows as usize)
            .map(|(p, upper)| Row::param(*p).intersect(upper))
            .collect();
        Value::Instance(Box::new(base), rows)
    }

    pub(super) fn bind_receiver(&mut self, value: Option<&Value>) {
        if self.receiver_rows == 0 {
            return;
        }
        let offset = self.bounds.len() - self.receiver_rows as usize;
        let keys = self.bounds.keys().skip(offset).copied().collect::<Vec<_>>();
        let mut args = Substitution::new();
        for (i, key) in keys.into_iter().enumerate() {
            let upper = self.bounds.remove(&key).unwrap();
            let row = value.map_or_else(Row::all, |v| v.instance_row(i));
            args.insert(key, row.intersect(&upper));
        }
        self.receiver_rows = 0;
        self.row = self.row.substitute(&args);
        self.normal = self.normal.substitute(&args);
        self.result = self.result.substitute(&args);
        for v in &mut self.params {
            *v = v.substitute(&args);
        }
    }
}

impl Lowerer {
    pub(super) fn instance_view(&self, owner: Owner, base: Value) -> Value {
        let Some(layout) = self.effect_rows.instances.layouts.get(&owner) else {
            return base;
        };
        Value::Instance(
            Box::new(base),
            layout.iter().cloned().map(Row::fixed).collect(),
        )
    }

    fn instance_owner(&self, ty: TypeId) -> Option<Owner> {
        match self.types[ty] {
            hir::Type::Interface(i) => Some(self.interface_applications[i].template),
            hir::Type::Class(c) => Some(self.class_applications[c].template),
            _ => None,
        }
    }

    pub(super) fn prepare_instances(&mut self) {
        self.index_associated_slots();
        // The primary result of an imported class is already in declaration order.
        for (&owner, class) in &self.loaded_class_definitions {
            let Some(primary) = class
                .declaration
                .interface
                .declaration_details()
                .class_primary_constructor()
            else {
                continue;
            };
            let Some(count) = self
                .dependencies
                .as_ref()
                .and_then(|d| {
                    d.callable_declaration(scoop_identity::CallableTemplateOrigin::Constructor(
                        primary.constructor(),
                    ))
                    .ok()
                })
                .and_then(|d| {
                    d.interface()
                        .effect_contract()
                        .map(wire::SignatureContract::result_rows)
                })
                .filter(|&n| n != 0)
            else {
                continue;
            };
            self.effect_rows
                .instances
                .layouts
                .insert(owner, vec![Fixed::all(); count]);
        }
        let mut seen = HashSet::new();
        for (id, _) in self.classes.clone().iter() {
            self.index_instance_fields(id, &mut seen);
        }
        let constructors = self.class_constructors.clone();
        for (id, c) in constructors.iter() {
            let key = Constructor::Class(id);
            if let Some(mut d) = self.effect_rows.constructors.declarations.remove(&key) {
                self.bind_instance_inputs(None, &mut d, c.parameters.iter().map(|p| p.ty));
                self.effect_rows.constructors.declarations.insert(key, d);
            }
        }
        for (id, f) in self.functions.clone().iter() {
            if !matches!(f.kind, hir::FunctionKind::User(_)) {
                continue;
            }
            if let Some(mut d) = self.effect_rows.declarations.remove(&id) {
                let offset = f.params.len().saturating_sub(d.params.len());
                self.bind_instance_inputs(
                    Some(id),
                    &mut d,
                    f.params.iter().skip(offset).map(|p| p.ty),
                );
                self.effect_rows.declarations.insert(id, d);
            }
            if let Some(method) = f.method
                && let hir::Type::Class(app) = self.types[method.owner]
                && let owner = self.class_applications[app].template
                && self.effect_rows.instances.layouts.contains_key(&owner)
            {
                self.effect_rows.instances.receivers.insert(id, owner);
            }
        }
    }

    fn bind_instance_inputs(
        &self,
        id: Option<FunctionId>,
        d: &mut Declaration,
        types: impl Iterator<Item = TypeId>,
    ) {
        for (value, ty) in d.params.iter_mut().zip(types) {
            let Some(layout) = self
                .instance_owner(ty)
                .and_then(|o| self.effect_rows.instances.layouts.get(&o))
            else {
                continue;
            };
            let rows = layout
                .iter()
                .map(|upper| {
                    let v = Var {
                        owner: id,
                        index: d.bounds.len() as u32,
                    };
                    d.bounds.insert(v, upper.clone());
                    Row::param(v).intersect(upper)
                })
                .collect();
            *value = Value::Instance(Box::new(value.arguments().clone()), rows);
        }
    }

    fn index_instance_fields(&mut self, id: hir::ClassId, seen: &mut HashSet<hir::ClassId>) {
        if !seen.insert(id) {
            return;
        }
        let classes = self.classes.clone();
        let class = &classes[id];
        if class.effect.is_some() {
            return;
        }
        let owner = self.class_applications[class.self_application].template;
        let constructors = self.class_constructors.clone();
        let Some((key, c)) = class.constructors.iter().find_map(|&key| {
            let c = &constructors[key];
            matches!(c.kind, hir::ClassConstructorKind::Primary { .. })
                .then_some((Constructor::Class(key), c))
        }) else {
            return;
        };
        let mut layout = Vec::new();
        let mut stored = Vec::new();
        for &field in &class.fields {
            let (property, parameter) = match self.class_fields[field].source {
                hir::ClassFieldSource::PrimaryParameter {
                    property,
                    parameter,
                } => (property, parameter),
                hir::ClassFieldSource::BodyProperty(property)
                    if self.effect_rows.storage.inferred.contains(&property) =>
                {
                    let hir::ClassConstructorKind::Primary {
                        common_initialization,
                        ..
                    } = &c.kind
                    else {
                        continue;
                    };
                    let identity = self.class_field_identity(field);
                    let Some(parameter) = common_initialization.iter().find_map(|step| {
                        if let hir::ClassInitializationStep::Field {
                            field, initializer, ..
                        } = step
                            && field.field == identity
                            && let hir::ExprKind::ConstructorParam(parameter) =
                                initializer.value.kind
                        {
                            Some(parameter)
                        } else {
                            None
                        }
                    }) else {
                        continue;
                    };
                    (property, parameter)
                }
                _ => continue,
            };
            if self.properties[property].capability.setter().is_some() {
                continue;
            }
            let Some(input) = c.parameters.iter().position(|p| p.id == parameter) else {
                continue;
            };
            let ty = c.parameters[input].ty;
            let first = layout.len();
            if let hir::Type::Function(_) = self.types[ty] {
                let Some(Value::Function(callback)) = self
                    .effect_rows
                    .constructors
                    .declarations
                    .get(&key)
                    .and_then(|d| d.params.get(input))
                else {
                    continue;
                };
                if callback.row.parameters().next().is_none() {
                    continue;
                }
                layout.push(callback.row.max());
            } else if let Some(inner) = self.instance_owner(ty) {
                if let hir::Type::Class(_) = self.types[ty]
                    && let Some(child) = self.source_class_id(inner)
                {
                    self.index_instance_fields(child, seen);
                }
                if let Some(nested) = self.effect_rows.instances.layouts.get(&inner) {
                    layout.extend(nested.iter().cloned());
                }
            }
            if layout.len() > first {
                let slot = FieldRows {
                    input,
                    first,
                    count: layout.len() - first,
                };
                self.effect_rows.instances.fields.insert(property, slot);
                stored.push(slot);
            }
        }
        if !layout.is_empty() {
            self.effect_rows.instances.layouts.insert(owner, layout);
            self.effect_rows.instances.constructors.insert(key, stored);
        }
    }

    pub(super) fn construction_result(&self, key: Constructor, params: &[Value]) -> Value {
        let Some(fields) = self.effect_rows.instances.constructors.get(&key) else {
            return Value::Plain;
        };
        let mut rows = Vec::new();
        for slot in fields {
            match &params[slot.input] {
                Value::Function(c) => rows.push(c.row.clone()),
                value => rows.extend((0..slot.count).map(|i| value.instance_row(i))),
            }
        }
        Value::Instance(Box::new(Value::Plain), rows)
    }

    pub(super) fn specialize_receiver(&self, id: FunctionId, c: &mut Contract) {
        let state = &self.effect_rows.instances;
        let Some(owner) = state.receivers.get(&id) else {
            return;
        };
        let layout = &state.layouts[owner];
        let start = c.bounds.len() as u32;
        c.receiver_rows = layout.len() as u32;
        for bound in layout {
            let v = Var {
                owner: Some(id),
                index: c.bounds.len() as u32,
            };
            c.bounds.insert(v, bound.clone());
        }
        if let Some(&i) = state.associated.get(&id) {
            c.row = Row::param(Var {
                owner: Some(id),
                index: start + i as u32,
            });
            for p in &self.functions[id].context_parameters {
                c.row = c.row.union(&Row::fixed(self.effect_label(p.ty)));
            }
        }
    }
}
