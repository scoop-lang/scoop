//! A stored callback is read through its declared contract. For generic
//! owners the same contract is instantiated at every read and write.
use super::*;
use crate::defaults::DefaultOverrideSource;
use hir::ImportedCallableSource;
use scoop_identity::{CallableTemplateOrigin, PersistentFieldId, PersistentPropertyId};

#[derive(Clone, Default)]
pub(super) struct Storage {
    environments: HashMap<PersistentFieldId, Vec<hir::BindingId>>,
    values: HashMap<hir::PropertyId, Value>,
    pub(super) inferred: HashSet<hir::PropertyId>,
    mutable: HashSet<hir::PropertyId>,
    fields: HashMap<PersistentFieldId, hir::PropertyId>,
    imported_fields: HashMap<hir::SourceNominalId, Vec<Value>>,
    imported_globals: HashMap<PersistentPropertyId, Value>,
}

impl Lowerer {
    pub(super) fn index_capture_fields(&mut self) {
        for (&owner, local) in self.local_types.clone().iter() {
            if let crate::Owner::Class(class) = owner
                && let Some(field) = self.captured_environment_field(class)
            {
                let id = self.class_field_identity(field);
                self.effect_rows
                    .storage
                    .environments
                    .insert(id, local.capture_bindings());
            }
        }
    }

    pub(super) fn apply_value_arguments(&self, ty: TypeId, payload: &mut Value, arguments: &Value) {
        if let Value::Instance(base, _) = payload {
            self.apply_value_arguments(ty, base, arguments);
            return;
        }
        let (parts, invariant) = match &self.types[ty] {
            hir::Type::Param(parameter) => {
                let value = arguments.field(parameter.into_raw() as usize);
                // A nominal bound may have already fixed this parameter's
                // callback slots. Keep the formal view so the call checks
                // both directions before the callee can read or write them.
                if !matches!(value, Value::Plain) && !matches!(payload, Value::Invariant(_)) {
                    *payload = value;
                }
                return;
            }
            hir::Type::Function(id) | hir::Type::FunPtr(id) | hir::Type::GcLeafFunPtr(id) => {
                let function = match payload {
                    Value::Group(group) | Value::Invariant(group) => group.first_mut(),
                    value => Some(value),
                };
                if let Some(Value::Function(contract)) = function {
                    let ty = &self.function_types[*id];
                    for (&part, value) in ty.parameters().zip(&mut contract.params) {
                        self.apply_value_arguments(part, value, arguments);
                    }
                    self.apply_value_arguments(ty.return_type, &mut contract.result, arguments);
                }
                return;
            }
            hir::Type::Tuple(parts) => (parts.to_vec(), false),
            _ => {
                let Some(app) = self.nominal_application(ty) else {
                    return;
                };
                (app.arguments, !matches!(self.types[ty], hir::Type::Enum(_)))
            }
        };
        let values = parts
            .into_iter()
            .enumerate()
            .map(|(i, ty)| {
                let mut field = payload.field(i);
                self.apply_value_arguments(ty, &mut field, arguments);
                field
            })
            .collect();
        let fields = Value::group(values);
        *payload = if invariant {
            fields.invariant()
        } else {
            fields
        };
    }

    pub(crate) fn infer_callback_storage(
        &mut self,
        id: hir::PropertyId,
        ty: &ast::TypeRef,
        mutable: bool,
    ) {
        if self.has_contract(ty) {
            return;
        }
        let direct = matches!(ty.kind, ast::TypeRefKind::Function(_));
        let optional = matches!(&ty.kind,ast::TypeRefKind::Nullable(t) if matches!(t.kind,ast::TypeRefKind::Function(_)));
        if mutable && (direct || optional) {
            self.effect_rows.storage.mutable.insert(id);
        } else if !mutable && (direct || optional) {
            self.infer_storage_effects(id);
        }
    }

    pub(super) fn inferred_writable(&self, source: ValueSource) -> bool {
        matches!(source,ValueSource::Property(id) if self.effect_rows.storage.mutable.contains(&id))
    }

    pub(crate) fn infer_storage_effects(&mut self, property: hir::PropertyId) {
        self.effect_rows.storage.inferred.insert(property);
    }

    pub(crate) fn resolve_storage_effects(&mut self, property: hir::PropertyId, ty: &ast::TypeRef) {
        let value = self.effect_value(ty, &mut declarations::Binder::default(), false);
        if value != Value::Plain {
            self.effect_rows.storage.values.insert(property, value);
        }
    }

    pub(super) fn prepare_storage_contracts(&mut self) {
        for (id, property) in self.properties.clone().iter() {
            // Primary parameters use the constructor's input, not the
            // synthetic initializer syntax used to declare the property.
            if let hir::PropertyRepresentation::Stored(stored) = &property.representation
                && let hir::PropertyBacking::ClassField { field, .. } = stored.backing
                && matches!(
                    self.class_fields[field].source,
                    hir::ClassFieldSource::PrimaryParameter { .. }
                )
            {
                self.effect_rows.storage.mutable.remove(&id);
                self.effect_rows.storage.inferred.remove(&id);
            }
            if self.effect_rows.storage.mutable.contains(&id) {
                if property.access.declared == hir::DeclaredVisibility::Private
                    && matches!(property.owner, hir::PropertyOwner::Class(_))
                    && matches!(
                        property.representation,
                        hir::PropertyRepresentation::Stored(_)
                    )
                    && self.property_functions(property.capability) == [None, None]
                {
                    self.infer_storage_effects(id);
                } else {
                    self.effect_rows.storage.mutable.remove(&id);
                }
            }
            if self.effect_rows.storage.inferred.contains(&id)
                && self.erased_value(property.ty) == Value::Plain
            {
                self.effect_rows.storage.inferred.remove(&id);
            }
            if !property.overrides.is_empty() {
                self.register_accessor_overrides(property);
            }
            if let hir::PropertyRepresentation::NativeStorage { storage } = property.representation
                && matches!(
                    self.globals[storage].storage,
                    hir::GlobalStorage::Extern { .. }
                )
                && let Some(result) = self.effect_rows.storage.values.get(&id).cloned()
            {
                let getter = Contract {
                    receiver_rows: 0,
                    binding_access: Vec::new(),
                    params: Vec::new(),
                    result,
                    row: Row::empty(),
                    normal: Cond::always(),
                    bounds: BTreeMap::new(),
                };
                self.effect_rows
                    .native_storage_contracts
                    .insert(storage, getter.export());
            }
            let hir::PropertyRepresentation::Stored(stored) = &property.representation else {
                continue;
            };
            let identity = match stored.backing {
                hir::PropertyBacking::TopLevelGlobal { .. } => continue,
                hir::PropertyBacking::ClassField { field, .. } => self.class_field_identity(field),
                hir::PropertyBacking::StructField { owner, index } => {
                    let hir::FieldRef::StructField { field, .. } =
                        self.struct_field_reference(self.structs[owner].self_application, index)
                    else {
                        unreachable!("a struct property has a struct field")
                    };
                    field
                }
            };
            self.effect_rows.storage.fields.insert(identity, id);
        }
    }

    pub(super) fn external_global_value(
        &mut self,
        property: PersistentPropertyId,
        ty: TypeId,
        span: Span,
    ) -> Value {
        if let Some(value) = self.effect_rows.storage.imported_globals.get(&property) {
            return value.clone();
        }
        let record = self.dependencies.as_ref().and_then(|deps| {
            let getter = deps
                .property_declaration(hir::PropertyDeclarationId::Property(property))?
                .accessors()
                .getter();
            deps.callable_declaration(CallableTemplateOrigin::Accessor(getter))
                .ok()?
                .interface()
                .effect_contract()
                .cloned()
        });
        let value = match record {
            Some(record) => {
                self.import_effects(Some(record), &BTreeMap::new(), span)
                    .result
            }
            None => self.erased_value(ty),
        };
        self.effect_rows
            .storage
            .imported_globals
            .insert(property, value.clone());
        value
    }

    fn imported_primary_fields(&mut self, owner: hir::SourceNominalId, span: Span) -> &[Value] {
        if !self
            .effect_rows
            .storage
            .imported_fields
            .contains_key(&owner)
        {
            let (primary, parameters) =
                if let Some(definition) = self.loaded_struct_definitions.get(&owner) {
                    let details = definition.declaration.interface.declaration_details();
                    (
                        details.primary_value_constructor(),
                        definition.definition.type_params.clone(),
                    )
                } else {
                    let definition = &self.loaded_class_definitions[&owner];
                    let details = definition.declaration.interface.declaration_details();
                    (
                        details
                            .class_primary_constructor()
                            .map(|primary| primary.constructor()),
                        definition.definition.type_params.clone(),
                    )
                };
            let record = primary.and_then(|id| {
                self.dependencies
                    .as_ref()?
                    .callable_declaration(CallableTemplateOrigin::Constructor(id))
                    .ok()?
                    .interface()
                    .effect_contract()
                    .cloned()
            });
            // Struct fields and an effect's payload correspond to primary parameters.
            // Reuse the checked signature and erase any fresh call-site rows
            // back to their declared bounds for the shared storage view.
            let bindings = self.query_signature_bindings(parameters.len(), &parameters);
            let contract = self.import_effects(record, &bindings, span);
            let limits = contract
                .bounds
                .into_iter()
                .map(|(key, bound)| (key, Row::fixed(bound)))
                .collect();
            let fields = contract
                .params
                .iter()
                .map(|param| param.substitute(&limits))
                .collect();
            self.effect_rows
                .storage
                .imported_fields
                .insert(owner, fields);
        }
        &self.effect_rows.storage.imported_fields[&owner]
    }

    fn property_functions(&self, capability: hir::PropertyCapability) -> [Option<FunctionId>; 2] {
        use hir::PropertyAccessorImplementation as Accessor;
        let function = |accessor| match accessor {
            Accessor::StorageBody(id) | Accessor::Body(id) | Accessor::AbstractSlot(id) => Some(id),
            Accessor::Constant | Accessor::Storage => None,
        };
        [
            function(self.property_getters[capability.getter()].implementation),
            capability
                .setter()
                .and_then(|setter| function(self.property_setters[setter].implementation)),
        ]
    }

    fn register_accessor_overrides(&mut self, property: &hir::Property) {
        let functions = self.property_functions(property.capability);
        for base in &property.overrides {
            match *base {
                hir::PropertyReference::Local(id) => {
                    let inherited = self.property_functions(self.properties[id].capability);
                    for (child, parent) in functions.into_iter().zip(inherited) {
                        let (Some(child), Some(parent)) = (child, parent) else {
                            continue;
                        };
                        let registered = self.override_default_sources.get(&child).is_some_and(|sources| {
                            sources.iter().any(|source| {
                                matches!(source,DefaultOverrideSource::Local { function, .. } if *function == parent)
                            })
                        });
                        if !registered {
                            self.effect_rows.overrides.push((child, parent));
                        }
                    }
                }
                hir::PropertyReference::Imported { owner, declaration } => {
                    let record = self
                        .dependencies
                        .as_ref()
                        .and_then(|deps| {
                            deps.property_declaration(hir::PropertyDeclarationId::Property(
                                declaration,
                            ))
                        })
                        .expect("a selected property has its dependency declaration");
                    let inherited = [
                        Some(record.accessors().getter()),
                        record.accessors().setter(),
                    ];
                    for (child, parent) in functions.into_iter().zip(inherited) {
                        let (Some(child), Some(parent)) = (child, parent) else {
                            continue;
                        };
                        let declaration = CallableTemplateOrigin::Accessor(parent);
                        let sources = self.override_default_sources.entry(child).or_default();
                        let registered = sources.iter().any(|source| {
                            matches!(source,DefaultOverrideSource::Imported { declaration: id, .. } if *id == declaration)
                        });
                        if !registered {
                            sources.push(DefaultOverrideSource::Imported { declaration, owner });
                        }
                    }
                }
            }
        }
    }
}

impl Walk<'_> {
    pub(super) fn infer_field_initializer(
        &mut self,
        field: hir::InitializingClassFieldRef,
        actual: &Value,
        span: Span,
    ) -> bool {
        let Some(&property) = self.lower.effect_rows.storage.fields.get(&field.field) else {
            return false;
        };
        self.infer_initializer(property, actual, span)
    }

    pub(super) fn infer_initializer(
        &mut self,
        property: hir::PropertyId,
        actual: &Value,
        span: Span,
    ) -> bool {
        if !self.lower.effect_rows.storage.inferred.contains(&property) {
            return false;
        }
        // A constructor can quantify rows unavailable to the getter. Store
        // only a single checked contract that every reader can instantiate.
        let source = ValueSource::Property(property);
        let value = if actual.bound_by(&BTreeMap::new()) {
            actual.clone()
        } else {
            let erased = self.lower.erased_value(self.lower.properties[property].ty);
            self.check_value(actual, &erased, span);
            erased
        };
        if let Some(published) = self.captures.get(&source) {
            self.check_value(&value, published, span);
        }
        let value = if self.lower.inferred_writable(source)
            && let Some(previous) = self.values.get(&source)
        {
            previous.join(&value).unwrap_or_else(|| {
                self.problem(
                    DiagnosticCode::E1132,
                    span,
                    "incompatible callback writes require an explicit effect contract".into(),
                );
                self.lower.erased_value(self.lower.properties[property].ty)
            })
        } else {
            value
        };
        self.values.insert(source, value);
        true
    }

    pub(super) fn infer_field_write(
        &mut self,
        field: &hir::FieldRef,
        actual: &Value,
        span: Span,
    ) -> bool {
        if let hir::FieldRef::ClassField { field, .. } = field
            && let Some(&id) = self.lower.effect_rows.storage.fields.get(field)
            && self.lower.inferred_writable(ValueSource::Property(id))
        {
            self.infer_initializer(id, actual, span)
        } else {
            false
        }
    }

    fn stored_value(&mut self, property: hir::PropertyId) -> Option<Value> {
        let storage = &self.lower.effect_rows.storage;
        if !storage.inferred.contains(&property) {
            return storage.values.get(&property).cloned();
        }
        let source = ValueSource::Property(property);
        if !self.lower.inferred_writable(source)
            && let Some(value) = self.values.get(&source)
        {
            return Some(value.clone());
        }
        self.reads.insert(source);
        Some(self.captures.get(&source).cloned().unwrap_or(Value::Bottom))
    }

    pub(super) fn global_value(&mut self, id: hir::GlobalId) -> Value {
        let global = &self.lower.globals[id];
        let (property, ty) = (global.property, global.ty);
        self.stored_value(property)
            .unwrap_or_else(|| self.lower.erased_value(ty))
    }

    pub(super) fn initializing_field_value(
        &mut self,
        field: hir::InitializingClassFieldRef,
    ) -> Value {
        self.field_value(&hir::FieldRef::ClassField {
            owner: field.owner,
            field: field.field,
        })
    }

    // Both reads and writes use the same instantiation of the declared field
    // type. Runtime TypeIds alone cannot distinguish two callback rows.
    pub(super) fn receiver_field_value(
        &mut self,
        receiver: &Value,
        reference: &hir::FieldRef,
        write: bool,
        span: Span,
    ) -> Value {
        // A local class carries the same bindings a lexical function would
        // capture. Its hidden tuple must follow those edges of the SCC.
        if let hir::FieldRef::ClassField { field, .. } = *reference
            && let Some(bindings) = self.lower.effect_rows.storage.environments.get(&field)
        {
            return Value::group(
                bindings
                    .iter()
                    .map(|&binding| {
                        let key = ValueSource::Local(binding);
                        self.reads.insert(key);
                        self.captures.get(&key).cloned().unwrap_or(Value::Bottom)
                    })
                    .collect(),
            );
        }
        let mut value = self.declared_field(reference, span);
        if let hir::FieldRef::ClassField { owner, .. } = *reference
            && self.lower.is_payload_effect(owner)
        {
            self.record_payload_access(owner, write);
            self.project_payload(owner, &mut value, None);
            return value;
        }
        if let hir::FieldRef::ClassField { owner, field } = *reference
            && let Some(&property) = self.lower.effect_rows.storage.fields.get(&field)
            && let hir::PropertyOwner::Object(object) = self.lower.properties[property].owner
            && matches!(
                self.lower.objects[object].kind,
                hir::ObjectKind::Companion(_)
            )
        {
            let ty = self.lower.properties[property].ty;
            self.check_companion_access(owner, ty, receiver, &mut value, write, span);
            return value;
        }
        if let hir::FieldRef::ClassField { field, .. } = *reference
            && let Some(&property) = self.lower.effect_rows.storage.fields.get(&field)
        {
            receiver.field_rows(property, self.lower, &mut value);
        }
        if !matches!(receiver.arguments(), Value::Group(_) | Value::Invariant(_)) {
            return value;
        }
        let (owner, field) = match *reference {
            hir::FieldRef::ClassField { owner, field }
            | hir::FieldRef::StructField { owner, field } => (owner, field),
            hir::FieldRef::TupleIndex(i) => return receiver.field(i as usize),
        };
        let ty = if let Some(&property) = self.lower.effect_rows.storage.fields.get(&field) {
            self.lower.properties[property].ty
        } else {
            let Some(app) = self.lower.nominal_application(owner) else {
                return value;
            };
            let Some(loaded) = self.lower.loaded_struct_definitions.get(&app.template) else {
                return value;
            };
            loaded.definition.semantic_fields()
                [loaded.field_index(field).expect("resolved struct field")]
            .ty
        };
        self.lower.apply_value_arguments(ty, &mut value, receiver);
        value
    }

    // A binding's ordinary type arguments determine a single storage view.
    // Only the positions supplied by those arguments lose their rows. Fixed
    // callbacks on the payload declaration retain their checked contract.
    pub(super) fn project_payload(&self, key: TypeId, value: &mut Value, explicit: Option<&Value>) {
        let hir::Type::Class(id) = self.lower.types[key] else {
            unreachable!("a payload binding is a class application");
        };
        let app = &self.lower.class_applications[id];
        if app.arguments.is_empty() {
            return;
        }
        let erased;
        let arguments = if let Some(explicit) = explicit {
            explicit
        } else {
            erased = self.lower.erased_value(key);
            &erased
        };
        if !matches!(arguments, Value::Plain) {
            let ty = self.lower.class_definition(app.template).fields[0].ty;
            self.lower.apply_value_arguments(ty, value, arguments);
        }
    }

    fn declared_field(&mut self, reference: &hir::FieldRef, span: Span) -> Value {
        let (owner, field) = match *reference {
            hir::FieldRef::StructField { owner, field } => (owner, field),
            hir::FieldRef::ClassField { owner, field } if self.lower.is_payload_effect(owner) => {
                (owner, field)
            }
            _ => return self.field_value(reference),
        };
        let app = self
            .lower
            .nominal_application(owner)
            .expect("field has a nominal owner");
        let (index, ty) = if let Some(definition) =
            self.lower.loaded_struct_definitions.get(&app.template)
        {
            let index = definition
                .field_index(field)
                .expect("resolved struct field");
            (index, definition.definition.semantic_fields()[index].ty)
        } else if let Some(definition) = self.lower.loaded_class_definitions.get(&app.template) {
            let index = definition
                .field_index(field)
                .expect("resolved effect payload");
            (index, definition.definition.fields[index].ty)
        } else {
            return self.field_value(reference);
        };
        let ty = self.lower.instantiate_ty(ty, &app.arguments);
        let erased = self.lower.erased_value(ty);
        if erased == Value::Plain {
            return erased;
        }
        let value = self
            .lower
            .imported_primary_fields(app.template, span)
            .get(index)
            .cloned()
            .unwrap_or(Value::Plain);
        if value == Value::Plain {
            return erased;
        }
        value.instantiate_types(self.lower, &app.arguments)
    }

    pub(super) fn field_value(&mut self, reference: &hir::FieldRef) -> Value {
        let (owner, field) = match *reference {
            hir::FieldRef::ClassField { owner, field }
            | hir::FieldRef::StructField { owner, field } => (owner, field),
            hir::FieldRef::TupleIndex(_) => return Value::Plain,
        };
        let Some(&property) = self.lower.effect_rows.storage.fields.get(&field) else {
            return Value::Plain;
        };
        let arguments = self
            .lower
            .nominal_application(owner)
            .expect("a field has a nominal owner")
            .arguments;
        let Some(value) = self.stored_value(property) else {
            let ty = self.lower.properties[property].ty;
            let ty = self.lower.instantiate_ty(ty, &arguments);
            return self.lower.erased_value(ty);
        };
        if arguments.is_empty() {
            return value;
        }
        value.instantiate_types(self.lower, &arguments)
    }
}
