//! Ordinary type parameters in a binding may later become callback types.
//! Collect the required assignment directions while the type is symbolic.
//! At an application, check the chosen view and forward any remaining
//! parameter obligations to the caller.
use super::*;
use wire::BindingAccess;

impl Walk<'_> {
    // A generic companion is shared by applications differing only in
    // callback rows. Transfer the field's actual access direction to the
    // owner binders, using the erased owner application for its storage.
    pub(super) fn check_companion_access(
        &mut self,
        owner: TypeId,
        field: TypeId,
        receiver: &Value,
        shared: &mut Value,
        write: bool,
        span: Span,
    ) {
        if !self.lower.type_contains_param(field) {
            return;
        }
        let application = self
            .lower
            .nominal_application(owner)
            .expect("a companion has a backing class");
        let ty = self.lower.instantiate_ty(field, &application.arguments);
        self.forward_binding_access(
            ty,
            BindingAccess {
                read: !write,
                write,
            },
        );
        let mut view = shared.clone();
        self.lower
            .apply_value_arguments(field, shared, &self.lower.erased_value(owner));
        self.lower.apply_value_arguments(field, &mut view, receiver);
        if write {
            self.check_value(&view, shared, span);
        } else {
            self.check_value(shared, &view, span);
        }
    }

    pub(super) fn record_payload_access(&mut self, key: TypeId, write: bool) {
        if !self.lower.type_contains_param(key) {
            return;
        }
        let app = self
            .lower
            .nominal_application(key)
            .expect("an effect binding is nominal");
        let payload = self.lower.class_definition(app.template).fields[0].ty;
        let ty = self.lower.instantiate_ty(payload, &app.arguments);
        self.forward_binding_access(
            ty,
            BindingAccess {
                read: !write,
                write,
            },
        );
    }

    pub(super) fn merge_binding_access(&mut self, index: usize, access: BindingAccess) {
        if !access.read && !access.write {
            return;
        }
        if self.binding_access.len() <= index {
            self.binding_access
                .resize(index + 1, BindingAccess::default());
        }
        let slot = &mut self.binding_access[index];
        slot.read |= access.read;
        slot.write |= access.write;
    }

    pub(super) fn forward_binding_access(&mut self, ty: TypeId, access: BindingAccess) {
        if (!access.read && !access.write) || !self.lower.type_contains_param(ty) {
            return;
        }
        match self.lower.types[ty] {
            hir::Type::Param(index) => self.merge_binding_access(index.into_raw() as usize, access),
            hir::Type::Function(id) | hir::Type::FunPtr(id) | hir::Type::GcLeafFunPtr(id) => {
                let function = self.lower.function_types[id].clone();
                let reversed = BindingAccess {
                    read: access.write,
                    write: access.read,
                };
                for &param in function.parameters() {
                    self.forward_binding_access(param, reversed);
                }
                self.forward_binding_access(function.return_type, access);
            }
            hir::Type::Tuple(ref items) => {
                let elements = items.clone();
                for inner in elements {
                    self.forward_binding_access(inner, access);
                }
            }
            _ => {
                if let Some(app) = self.lower.nominal_application(ty) {
                    let inner = if matches!(self.lower.types[ty], hir::Type::Enum(_)) {
                        access
                    } else {
                        BindingAccess {
                            read: true,
                            write: true,
                        }
                    };
                    for argument in app.arguments {
                        self.forward_binding_access(argument, inner);
                    }
                }
            }
        }
    }

    pub(super) fn check_binding_access(
        &mut self,
        ty: TypeId,
        view: &Value,
        access: BindingAccess,
        span: Span,
    ) {
        if !self.check || (!access.read && !access.write) {
            return;
        }
        let shared = self.lower.erased_value(ty);
        if access.read && !shared.fits(view) {
            self.check_value(&shared, view, span);
        } else if access.write {
            self.check_value(view, &shared, span);
        }
    }
}
