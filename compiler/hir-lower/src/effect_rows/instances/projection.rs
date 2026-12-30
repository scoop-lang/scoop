//! Conversion to an interface binds only its unannotated first-order slots.
//! Use the conformance chosen by ordinary type checking, never a search for
//! classes that happen to implement the interface in the current program.
use super::*;
use hir::{Callable, CallableTarget as Target, InterfaceImplementationTarget as Implementation};

impl Lowerer {
    fn is_associated(&self, member: Member) -> bool {
        match member {
            Member::Local(slot) => {
                let method = &self.interface_method_entities[slot];
                let f = &self.functions[method.function];
                method.implementation == hir::InterfaceMemberImplementation::AbstractSlot
                    && method.role == hir::InterfaceMemberRole::Function
                    && self
                        .effect_rows
                        .declarations
                        .get(&method.function)
                        .is_none_or(|d| {
                            d.specified.is_none() && d.forbidden.is_empty() && d.bounds.is_empty()
                        })
                    && f.params
                        .iter()
                        .skip(1)
                        .all(|p| self.erased_value(p.ty) == Value::Plain)
                    && self.erased_value(f.return_ty) == Value::Plain
            }
            Member::Imported { owner, slot } => self
                .dependency_interface_definition(owner)
                .and_then(|iface| iface.methods.iter().find(|m| m.slot.id() == slot))
                .and_then(|m| m.declaration.effect_contract())
                .is_some_and(|c| c.receiver_rows() != 0),
        }
    }

    pub(super) fn index_associated_slots(&mut self) {
        let definitions = self
            .interfaces
            .iter()
            .map(|(_, d)| d.self_application)
            .chain(
                self.loaded_interface_definitions
                    .values()
                    .map(|d| d.definition.self_application),
            )
            .collect::<Vec<_>>();
        let mut layouts = Vec::new();
        for id in definitions {
            let app = &self.interface_applications[id];
            let owner = app.template;
            let ty = app.canonical_type;
            let slots = self
                .query_interface_requirements(ty)
                .into_iter()
                .map(|m| m.declaration)
                .filter(|&m| self.is_associated(m))
                .collect::<Vec<_>>();
            if !slots.is_empty() {
                layouts.push((owner, slots));
            }
        }
        for (owner, slots) in layouts {
            let state = &mut self.effect_rows.instances;
            for (i, &member) in slots.iter().enumerate() {
                if let Member::Local(m) = member {
                    let method = &self.interface_method_entities[m];
                    if self.interface_applications[self.interfaces[method.owner].self_application]
                        .template
                        == owner
                    {
                        state.associated.insert(method.function, i);
                        state.receivers.insert(method.function, owner);
                    }
                }
            }
            state.layouts.insert(owner, vec![Fixed::all(); slots.len()]);
            state.interfaces.insert(owner, slots);
        }
    }
}

fn same_member(a: Member, b: Member) -> bool {
    match (a, b) {
        (Member::Imported { slot: a, .. }, Member::Imported { slot: b, .. }) => a == b,
        _ => a == b,
    }
}

impl Walk<'_> {
    fn implementation_row(&mut self, from: TypeId, slot: Member, value: &Value, span: Span) -> Row {
        let Some(source) = self.lower.nominal_application(from) else {
            return Row::all();
        };
        if let Some(slots) = self
            .lower
            .effect_rows
            .instances
            .interfaces
            .get(&source.template)
        {
            return slots
                .iter()
                .position(|&m| same_member(m, slot))
                .map_or_else(Row::all, |i| value.instance_row(i));
        }
        let implementations = match self.lower.types[from] {
            hir::Type::Class(_) => {
                &self
                    .lower
                    .class_definition(source.template)
                    .interface_implementations
            }
            hir::Type::Struct(_) => {
                &self
                    .lower
                    .struct_definition(source.template)
                    .interface_implementations
            }
            hir::Type::Enum(_) => {
                &self
                    .lower
                    .enum_definition(source.template)
                    .interface_implementations
            }
            _ => return Row::all(),
        };
        let targets = implementations
            .iter()
            .flat_map(|i| &i.methods)
            .filter(|m| same_member(slot, m.member))
            .map(|m| m.target)
            .collect::<Vec<_>>();
        if targets.is_empty() {
            return Row::all();
        }
        let mut result = Row::empty();
        for target in targets {
            let target = match target {
                Implementation::Method(id) => Target::Local(Callable::Method(id)),
                Implementation::Imported(id) => Target::Dependency(id),
                Implementation::ImportedTemplate(id) => Target::Application(id),
                _ => return Row::all(),
            };
            let (mut c, _) = self.target(target, false, span);
            // An inherited method may refer to another receiver layout.
            // Only the declaring application can supply those positions.
            let own = self
                .lower
                .method_effect_owner(target)
                .and_then(|ty| self.lower.instance_owner(ty))
                == Some(source.template);
            c.bind_receiver(own.then_some(value));
            let row = if c.bounds.is_empty() {
                c.row
            } else {
                Row::fixed(c.row.max())
            };
            let row =
                row.resolve(|region| self.lower.instantiate_effect(region, &source.arguments));
            result = result.union(&row);
        }
        result
    }

    pub(in crate::effect_rows) fn project_instances(
        &mut self,
        from: TypeId,
        to: TypeId,
        value: &mut Value,
        span: Span,
    ) {
        if matches!(value, Value::Bottom) || self.lower.types_equal(from, to) {
            return;
        }
        let Some(owner) = self.lower.instance_owner(to) else {
            *value = value.arguments().clone();
            self.lower
                .project_nominal_value(from, to, value, span, self.check);
            return;
        };
        if self.lower.instance_owner(from) == Some(owner) {
            return;
        }
        let rows = self
            .lower
            .effect_rows
            .instances
            .interfaces
            .get(&owner)
            .cloned()
            .map(|slots| {
                slots
                    .into_iter()
                    .map(|slot| self.implementation_row(from, slot, value, span))
                    .collect::<Vec<_>>()
            });
        let mut base = value.arguments().clone();
        self.lower
            .project_nominal_value(from, to, &mut base, span, self.check);
        let arguments = base.arguments().clone();
        *value = if let Some(rows) = rows {
            Value::Instance(Box::new(arguments), rows)
        } else {
            self.lower.instance_view(owner, arguments)
        };
    }
}
