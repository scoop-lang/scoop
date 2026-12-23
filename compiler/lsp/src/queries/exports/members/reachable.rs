//! Only follow public signature edges, never private layout/support records.
//! Domain-tagged IDs are matched against actual records in the locked world.
use super::input::Declaration;
use super::*;
use hir::{PublicMemberRefV1 as Member, SourceNominalId as Id};
use scoop_identity::{CallableTemplateOrigin as Callable, PropertyOwner, SignatureTypeKey as Key};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Reachable {
    pending: Vec<Id>,
    seen: BTreeSet<Id>,
    public: BTreeMap<Declaration, Id>,
    arguments: BTreeMap<Declaration, Id>,
}

impl Reachable {
    pub(super) fn lookup(&self, id: &Declaration, argument: bool) -> Option<Id> {
        self.public
            .get(id)
            .or_else(|| {
                if argument {
                    self.arguments.get(id)
                } else {
                    None
                }
            })
            .copied()
    }

    pub(super) fn collect(
        view: &View<'_>,
        world: &hir::ImportedSemanticWorld,
        provider: ConeIdentity,
    ) -> Result<Self, ResponseError> {
        let mut graph = Self::default();
        let api = &view.members.as_ref().expect("type query").api;
        for binding in world
            .direct_provider(provider)
            .expect("checked direct provider")
            .public_bindings()
        {
            view.check()?;
            match binding.target().persistent() {
                BindableEntity::Type(id) => graph.pending.push(Id::Concrete(id)),
                BindableEntity::GenericType(id) => graph.pending.push(Id::GenericTemplate(id)),
                BindableEntity::TypeAlias(id) => {
                    if let Some(alias) = world.type_alias(id) {
                        graph.visit(alias.expansion().target());
                        graph.binders(alias.record().type_parameters());
                    }
                }
                BindableEntity::Function(id) => graph.callable(world, Callable::Function(id)),
                BindableEntity::GenericFunction(id) => {
                    graph.callable(world, Callable::GenericFunction(id))
                }
                BindableEntity::Property(id) => graph.property(world, PropertyOwner::Property(id)),
                BindableEntity::ExtensionProperty(id) => {
                    graph.property(world, PropertyOwner::ExtensionProperty(id))
                }
                _ => {}
            }
        }
        while let Some(id) = graph.pending.pop() {
            view.check()?;
            if !graph.seen.insert(id) || !api.is_public(id) {
                continue;
            }
            let Some(nominal) = world.nominal(id) else {
                continue;
            };
            graph.public.insert(id.into(), id);
            let record = nominal.record();
            graph.binders(record.type_parameters());
            for condition in record.declaration_details().conditional_interfaces() {
                graph.visit(condition.interface());
                graph.binders(condition.parameters());
            }
            graph
                .pending
                .extend(record.declaration_details().children().values());
            for ty in record.exact_supertypes().values() {
                graph.visit(ty);
            }
            for &constructor in record.constructors().values() {
                graph.callable(world, Callable::Constructor(constructor));
            }
            for member in record.members().members() {
                match *member {
                    Member::Callable(c) => graph.callable(world, c),
                    Member::Property(p) => graph.property(world, p),
                }
            }
            if let hir::NominalSourceShapeV1::Enum(shape) = record.source_shape() {
                for field in shape.variants().iter().flat_map(|v| v.fields()) {
                    graph.visit(field.value_type());
                }
            }
        }
        // Arguments can also come from another directly importable public type.
        // They do not become lookup roots for the selected provider.
        for direct in world.direct_providers().filter(|p| p.id() != provider) {
            view.check()?;
            for binding in direct.public_bindings() {
                if let Some(id) = binding.target().source_nominal()
                    && !graph.seen.contains(&id)
                    && api.is_public(id)
                {
                    graph.arguments.insert(id.into(), id);
                }
            }
        }
        Ok(graph)
    }

    fn callable(&mut self, world: &hir::ImportedSemanticWorld, id: Callable) {
        let Some(c) = world.callable(id) else { return };
        let d = c.record().declaration_data();
        if d.declared_visibility() != hir::DeclaredVisibilityV1::Public {
            return;
        }
        self.binders(d.type_parameters());
        if let Some(receiver) = d.receiver() {
            self.visit(receiver)
        }
        for p in d
            .parameters()
            .parameters()
            .iter()
            .chain(d.context_parameters())
        {
            self.visit(p.value_type());
        }
        self.visit(d.result());
    }

    fn property(&mut self, world: &hir::ImportedSemanticWorld, id: PropertyOwner) {
        let Some(p) = world.property(id) else { return };
        if p.record().declaration_data().declared_visibility() != hir::DeclaredVisibilityV1::Public
        {
            return;
        }
        self.binders(p.record().type_parameters());
        if let Some(receiver) = p.record().receiver() {
            self.visit(receiver)
        }
        self.visit(p.record().value_type());
    }

    fn binders(&mut self, binders: &hir::CanonicalBinderListV1) {
        for p in binders.binders() {
            self.bounds(p.bounds(), p.excluded_interfaces());
            if let Some(c) = p.companion() {
                self.bounds(c.bounds(), c.excluded_interfaces());
            }
        }
    }

    fn bounds(
        &mut self,
        bounds: &hir::TypeParameterBoundsV1,
        excluded: &hir::CanonicalSignatureTypesV1,
    ) {
        if let hir::TypeParameterBoundsV1::Nominal(b) = bounds {
            for ty in b.class().into_iter().chain(b.interfaces().values()) {
                self.visit(ty)
            }
        }
        for ty in excluded.values() {
            self.visit(ty)
        }
    }

    fn visit(&mut self, ty: &Key) {
        match ty {
            Key::Nominal(id) => self.pending.push(Id::Concrete(*id)),
            Key::NominalApplication { origin, arguments } => {
                self.pending.push(Id::GenericTemplate(*origin));
                for t in arguments.as_slice() {
                    self.visit(t)
                }
            }
            Key::Tuple(items) => {
                for t in items.as_slice() {
                    self.visit(t)
                }
            }
            Key::RawPointer(t) | Key::Companion(t) => self.visit(t),
            Key::Function {
                receiver,
                parameters,
                result,
                ..
            } => {
                if let Some(t) = receiver {
                    self.visit(t)
                }
                for t in parameters {
                    self.visit(t)
                }
                self.visit(result);
            }
            Key::NativeFunctionPointer {
                parameters, result, ..
            }
            | Key::GcLeafNativeFunctionPointer {
                parameters, result, ..
            } => {
                for t in parameters {
                    self.visit(t)
                }
                self.visit(result);
            }
            Key::Binder { .. } => {}
        }
    }
}
