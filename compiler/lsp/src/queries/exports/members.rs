//! Structured inspection of public dependency types without a call site.
use super::*;
use hir::SemanticAnnotationTarget as Target;
use scoop_hir_lower::{ImportedApi, ImportedType};
use signature::{Types, nominal_id};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

mod extensions;
mod input;
mod metadata;
mod reachable;
mod signatures;

#[derive(Clone, Deserialize)]
pub(crate) struct MemberParams {
    #[serde(flatten)]
    pub common: Params,
    #[serde(flatten)]
    pub members: Members,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Members {
    #[serde(default)]
    pub types: Vec<input::Type>,
    #[serde(default)]
    member_names: BTreeSet<String>,
    #[serde(default)]
    pub include_extensions: bool,
}

type Docs = BTreeMap<ConeIdentity, Arc<hir::SemanticDocumentation>>;

pub(super) struct Inspector<'a> {
    api: ImportedApi,
    docs: &'a Docs,
    extensions: Option<Vec<extensions::Extension>>,
    names: BTreeSet<String>,
}

impl<'a> Inspector<'a> {
    pub(super) fn new(params: &Members, api: ImportedApi, docs: &'a Docs) -> Self {
        Self {
            api,
            docs,
            names: params.member_names.clone(),
            extensions: None,
        }
    }
}

impl<'a> View<'a> {
    fn inspector(&mut self) -> &mut Inspector<'a> {
        self.members.as_mut().expect("members query")
    }

    fn matches(&self, name: &str) -> bool {
        let names = &self.members.as_ref().expect("members query").names;
        names.is_empty() || names.contains(name)
    }

    pub(super) fn by_name(
        &mut self,
        binding: &hir::DirectImportedTargetBinding,
    ) -> Result<Option<Value>, ResponseError> {
        let api = &mut self.inspector().api;
        let ty = if let Some(id) = binding.target().source_nominal() {
            if !api.is_public(id) {
                return Ok(None);
            }
            api.nominal(id, None, &BTreeMap::new())
        } else if let BindableEntity::TypeAlias(id) = binding.target().persistent() {
            api.alias(id)
        } else {
            return Ok(None);
        }
        .map_err(|e| failed(format!("{}: {}", e.code, e.message)))?;
        self.inspect(ty).map(Some)
    }

    pub(super) fn by_type(
        &mut self,
        world: &hir::ImportedSemanticWorld,
        provider: ConeIdentity,
        types: Vec<input::Type>,
        items: &mut Vec<Value>,
    ) -> Result<(), ResponseError> {
        let scope = reachable::Reachable::collect(self, world, provider)?;
        for ty in types {
            self.check()?;
            let (declaration, ty) = ty.nominal(&scope, &mut self.inspector().api)?;
            let candidates = ty
                .map(|ty| self.inspect(ty))
                .transpose()?
                .into_iter()
                .collect::<Vec<_>>();
            items.push(json!({"declaration":declaration,"candidates":candidates}));
        }
        Ok(())
    }

    fn types(&mut self, binders: &hir::SemanticDeclarationBinders) -> Types<'_> {
        Types::imported(
            self.project,
            &mut self.members.as_mut().expect("members query").api,
            binders.clone(),
        )
    }

    fn inspect(&mut self, ty: ImportedType) -> Result<Value, ResponseError> {
        let mut types = self.types(&ty.binders);
        let mut value = json!({"type":types.ty(ty.ty)?,"typeParameters":types.constraints()?,"routes":[],
            "constructors":[],"properties":[],"methods":[],"fields":[],"variants":[]});
        for (index, source) in ty.input_indices.iter().enumerate() {
            value["typeParameters"][index]["inputIndex"] = json!(source);
        }
        if let Some(extensions) = self.applicable_extensions(&ty)? {
            value["extensions"] = Value::Array(extensions);
        }
        if let Some((id, origin)) = &ty.alias {
            value["alias"] = json!({"kind":"typeAlias","id":id.to_string()});
            self.metadata(
                &mut value["alias"],
                Target::Imported(hir::AnnotationTargetV1::TypeAlias(*id)),
                origin,
            )?;
        }
        let Some(info) = self
            .inspector()
            .api
            .members(&ty)
            .map_err(|e| failed(format!("{}: {}", e.code, e.message)))?
        else {
            // A public alias may also denote a function, tuple, or pointer.
            return Ok(value);
        };
        let nominal = info.nominal;
        let root = nominal.declaration;
        let binders = &ty.binders;
        self.metadata(&mut value, nominal.annotations, &nominal.origin)?;
        value["declaration"] = nominal_id(root);
        value["supertypes"] = json!(self.types(binders).list(info.supertypes)?);
        value["companion"] = json!(
            nominal
                .companion
                .map(|t| self.types(binders).ty(t))
                .transpose()?
        );
        let api = &self.inspector().api;
        let record = &api
            .catalog()
            .nominal_declaration(root)
            .ok_or_else(|| failed("missing nominal"))?
            .interface;
        let details = record.declaration_details();
        value["nestedTypes"] = json!(
            details
                .children()
                .values()
                .iter()
                .filter(|id| api.is_public(**id))
                .filter_map(|&id| api
                    .catalog()
                    .nominal_declaration(id)
                    .map(|decl| json!({"name":decl.name(),"declaration":nominal_id(id)})))
                .collect::<Vec<_>>()
        );
        value["modality"] = json!(match details.modality() {
            hir::NominalInheritanceModalityV1::Abstract => "abstract",
            hir::NominalInheritanceModalityV1::Open => "open",
            hir::NominalInheritanceModalityV1::Final => "final",
            hir::NominalInheritanceModalityV1::Interface => "interface",
        });
        let integral = match record.source_shape() {
            hir::NominalSourceShapeV1::Enum(shape) => match shape.representation() {
                hir::EnumRepresentation::Integral { kind, values } => Some((*kind, values.clone())),
                hir::EnumRepresentation::Algebraic => None,
            },
            _ => None,
        };
        value["integralType"] = json!(integral.as_ref().map(|(k, _)| k.canonical_name()));
        let mut methods = Vec::new();
        for (owner, m) in info.methods {
            self.check()?;
            if self.matches(&m.name) {
                let mut v = self.method(binders, &m)?;
                v["inherited"] = json!(owner != root);
                v["owner"] = nominal_id(owner);
                methods.push(v);
            }
        }
        value["methods"] = Value::Array(methods);
        let mut properties = Vec::new();
        for (owner, p) in info.properties {
            self.check()?;
            if !self.matches(&p.name) {
                continue;
            }
            let setter = p.setter.as_ref().filter(|a| a.access.domain.is_universal());
            let mut v = json!({"kind":"property","id":p.identity.to_string(),"name":p.name,
                "owner":nominal_id(owner),"inherited":owner!=root,"type":self.types(binders).ty(p.value_type.applied)?,
                "readable":true,"writable":setter.is_some(),"getter":self.accessor(&p.getter)?,
                "setter":setter.map(|a|self.accessor(a)).transpose()?});
            self.metadata(&mut v, p.annotations, &p.origin)?;
            properties.push(v);
        }
        value["properties"] = Value::Array(properties);
        let mut constructors = Vec::new();
        for c in info.constructors {
            self.check()?;
            let variant = match c.kind {
                hir::SemanticConstructorKind::Variant(id) => {
                    info.variants.iter().find(|v| v.identity == id)
                }
                _ => None,
            };
            if self.matches("constructor") || variant.is_some_and(|v| self.matches(&v.name)) {
                let mut constructor = self.constructor(binders, &c)?;
                if let Some(v) = variant {
                    constructor["name"] = json!(v.name);
                }
                constructors.push(constructor);
            }
        }
        value["constructors"] = Value::Array(constructors);
        for field in info.fields {
            if self.matches(&field.name) {
                let field = self.field(binders, &field)?;
                value["fields"]
                    .as_array_mut()
                    .expect("field array")
                    .push(field);
            }
        }
        let mut variants = Vec::new();
        for (index, variant) in info.variants.iter().enumerate() {
            self.check()?;
            if !self.matches(&variant.name) {
                continue;
            }
            let fields = variant
                .fields
                .iter()
                .map(|f| self.field(binders, f))
                .collect::<Result<Vec<_>, _>>()?;
            let mut v = json!({"kind":"enumVariant","id":variant.identity.to_string(),"name":variant.name,"fields":fields,
                "style":match variant.style {hir::VariantStyle::Unit=>"unit",hir::VariantStyle::Positional=>"positional",
                    hir::VariantStyle::Named=>"named",hir::VariantStyle::Constructor=>"constructor"},
                "value":integral.as_ref().map(|(kind,values)|metadata::integer(*kind,values[index]))});
            self.metadata(&mut v, variant.annotations, &variant.origin)?;
            variants.push(v);
        }
        value["variants"] = Value::Array(variants);
        Ok(value)
    }
}
