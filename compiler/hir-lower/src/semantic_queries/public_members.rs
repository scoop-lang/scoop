//! Read-only inspection of an imported source API. Use the same receiver,
//! substitution, visibility and override selection as ordinary dependency calls.
use super::*;
use hir::{DeclaredVisibilityV1::Public, ImportedCallableSource, ImportedMemberLookup as Lookup};
use scoop_identity::{CallableTemplateOrigin as Callable, PersistentTypeAliasId};
use std::collections::{BTreeMap, BTreeSet};

mod extensions;
pub use extensions::ImportedExtensionProperty;

pub struct ImportedApi {
    lowerer: Lowerer,
}

pub struct ImportedParameter {
    pub name: String,
    pub requires_companion: bool,
}

pub struct ImportedType {
    /// Original binder indices when following an open type from another signature.
    pub input_indices: Vec<u32>,
    pub ty: hir::TypeId,
    pub binders: hir::SemanticDeclarationBinders,
    pub alias: Option<(PersistentTypeAliasId, hir::SemanticSourceLocation)>,
}

pub struct ImportedMembers {
    pub nominal: hir::SemanticNominalDescription,
    pub supertypes: Vec<hir::TypeId>,
    pub constructors: Vec<hir::SemanticConstructorDescription>,
    pub fields: Vec<hir::SemanticFieldDescription>,
    pub variants: Vec<hir::SemanticVariantDescription>,
    pub methods: Vec<(hir::SourceNominalId, hir::SemanticMethodDescription)>,
    pub properties: Vec<(hir::SourceNominalId, hir::SemanticPropertyDescription)>,
}

pub(super) fn failure(message: impl ToString) -> Diagnostic {
    Diagnostic::at(
        scoop_source::DiagnosticCode::E2505,
        Span::new(0, 0),
        message.to_string(),
    )
}

impl crate::DeclarationAnalysis {
    /// Keep query-only type applications, temporary binders and diagnostics out
    /// of subsequent editing requests. The clone shares the dependency catalog.
    pub fn imported_api(&self) -> ImportedApi {
        let mut lowerer = self.lowerer.clone();
        lowerer.in_semantic_query = true;
        ImportedApi { lowerer }
    }
}

impl ImportedApi {
    pub fn catalog(&self) -> &hir::ImportedDependencySelectionPlan {
        self.lowerer
            .dependencies
            .as_ref()
            .expect("an export view has dependencies")
    }

    pub fn is_public(&self, id: hir::SourceNominalId) -> bool {
        self.catalog().nominal_declaration(id).is_some_and(|decl| {
            self.lowerer
                .imported_nominal_access_domain(decl)
                .is_universal()
        })
    }

    pub fn describe_declaration_type(
        &mut self,
        binders: &hir::SemanticDeclarationBinders,
        ty: hir::TypeId,
    ) -> Result<hir::SemanticTypeDescription, Diagnostic> {
        self.lowerer
            .in_type_context(binders.into(), |lowerer| lowerer.describe_semantic_type(ty))
    }

    pub fn alias(&mut self, id: PersistentTypeAliasId) -> Result<ImportedType, Diagnostic> {
        let alias = self
            .catalog()
            .type_alias_declaration(id)
            .cloned()
            .ok_or_else(|| failure("missing exported type alias"))?;
        let origin = imported_location(alias.interface.definition_origin().origin())?;
        let (owner, ty) = self.lowerer.imported_alias_declaration_types(
            &alias.interface,
            &alias.expansion,
            origin.span,
        )?;
        Ok(ImportedType {
            input_indices: vec![],
            ty,
            binders: hir::SemanticDeclarationBinders {
                owner,
                callable: vec![],
            },
            alias: Some((id, origin)),
        })
    }

    /// Omitted arguments describe the original open declaration. A supplied
    /// signature is decoded through the ordinary imported-type resolver.
    pub fn nominal(
        &mut self,
        id: hir::SourceNominalId,
        arguments: Option<&[SignatureTypeKey]>,
        parameters: &BTreeMap<u32, ImportedParameter>,
    ) -> Result<ImportedType, Diagnostic> {
        if !self.is_public(id) {
            return Err(failure("unavailable public type"));
        }
        let lowerer = &mut self.lowerer;
        let mut owner = Vec::new();
        let ty = match id {
            hir::SourceNominalId::Concrete(id) => {
                if arguments.is_some_and(|args| !args.is_empty()) {
                    return Err(failure("unexpected type arguments"));
                }
                lowerer.imported_signature_type(&SignatureTypeKey::Nominal(id))
            }
            hir::SourceNominalId::GenericTemplate(_) => {
                let declared = lowerer
                    .nominal_declaration_parameters(id)
                    .map_err(|e| failure(e.diagnostic("exported type")))?;
                let args = if let Some(args) = arguments {
                    if args.len() != declared.len() {
                        return Err(failure("wrong number of type arguments"));
                    }
                    let mut bindings = crate::imported_core::ImportedTypeBindings::new();
                    for (&index, input) in parameters {
                        let param = lowerer.fresh_type_param(owner.len());
                        bindings.insert(
                            SignatureTypeKey::Binder { depth: 0, index },
                            lowerer.intern_type(hir::Type::Param(param)),
                        );
                        owner.push(hir::TypeParamDecl {
                            id: param,
                            name: input.name.clone(),
                            bounds: hir::TypeParamBounds::Unconstrained,
                            excluded_interfaces: vec![],
                            companion: input.requires_companion.then(|| hir::CompanionBounds {
                                bounds: hir::TypeParamBounds::Unconstrained,
                                excluded_interfaces: vec![],
                                span: Span::new(0, 0),
                            }),
                            requirements: vec![],
                            span: Span::new(0, 0),
                        });
                    }
                    let args = args
                        .iter()
                        .map(|arg| {
                            lowerer
                                .imported_signature_type_with_bindings(arg, &bindings)
                                .map_err(|e| failure(e.diagnostic("type argument")))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    if owner.is_empty()
                        && !lowerer.check_type_argument_kinds(
                            &declared,
                            &args,
                            Span::new(0, 0),
                            "queried type",
                        )
                    {
                        return Err(failure(
                            "type arguments do not satisfy the declaration bounds",
                        ));
                    }
                    args
                } else {
                    owner = declared;
                    owner
                        .iter()
                        .map(|param| lowerer.intern_type(hir::Type::Param(param.id)))
                        .collect()
                };
                lowerer.imported_nominal_application(id, args)
            }
        }
        .map_err(|e| failure(e.diagnostic("exported type")))?;
        Ok(ImportedType {
            input_indices: parameters.keys().copied().collect(),
            ty,
            binders: hir::SemanticDeclarationBinders {
                owner,
                callable: vec![],
            },
            alias: None,
        })
    }

    /// Release obligations refer to declaration binders. Resolve owner slots
    /// before projecting the type, including intrinsic receivers such as Ptr<T>.
    pub fn release_requirements(
        &mut self,
        method: &hir::SemanticMethodDescription,
    ) -> Result<Option<Vec<hir::TypeId>>, Diagnostic> {
        let hir::ReleaseCallability::NoTransition { requirements } = &method.release_callability
        else {
            return Ok(None);
        };
        let mut result = Vec::new();
        for id in requirements {
            let ty = if let Some(index) = method.owner_parameters.iter().position(|p| p.id == *id) {
                *self
                    .lowerer
                    .imported_owner_arguments(method.receiver.applied)
                    .get(index)
                    .ok_or_else(|| failure("missing release type argument"))?
            } else {
                self.lowerer.intern_type(hir::Type::Param(*id))
            };
            result.push(ty);
        }
        Ok(Some(result))
    }

    pub fn members(&mut self, ty: &ImportedType) -> Result<Option<ImportedMembers>, Diagnostic> {
        self.lowerer
            .in_type_context((&ty.binders).into(), |lowerer| {
                lowerer.public_members(ty.ty)
            })
    }
}

impl Lowerer {
    fn public_members(
        &mut self,
        receiver: hir::TypeId,
    ) -> Result<Option<ImportedMembers>, Diagnostic> {
        let Some(mut nominal) = self.describe_semantic_nominal(receiver)? else {
            return Ok(None);
        };
        nominal.companion = nominal.companion.filter(|&ty| {
            self.imported_nominal_owner(ty)
                .and_then(|id| self.dependencies.as_ref()?.nominal_declaration(id))
                .is_some_and(|decl| self.imported_nominal_access_domain(decl).is_universal())
        });
        let supertypes = self.direct_nominal_supertypes(receiver);
        let mut constructors = self
            .query_nominal_constructors(receiver)?
            .unwrap_or_default();
        constructors.retain(|c| c.access.domain.is_universal() && c.access.visibility == Public);
        let (fields, variants) = match self.query_nominal_fields(receiver)? {
            Some(shape) => (
                shape
                    .fields
                    .into_iter()
                    .filter(|f| f.storage == hir::NominalFieldStorage::Declared)
                    .collect(),
                shape.variants,
            ),
            None => (vec![], vec![]),
        };

        // Group the selected declarations by owner application. Query each
        // declaration only once, with the inherited owner's actual arguments.
        let mut selected = BTreeMap::<_, BTreeSet<_>>::new();
        for lookup in [Lookup::Methods, Lookup::PropertyGetters] {
            for candidate in self
                .imported_requirement_members(receiver, lookup)
                .map_err(failure)?
            {
                let interface = candidate.interface();
                let hir::PublicDeclarationOwnerV1::Nominal(owner) = interface.owner() else {
                    continue;
                };
                selected
                    .entry(owner)
                    .or_default()
                    .insert(interface.declaration());
            }
        }
        let mut methods = Vec::new();
        let mut properties = Vec::new();
        for (owner, ids) in selected {
            let ty = self
                .imported_member_owner_type(receiver, owner)
                .ok_or_else(|| failure("missing inherited declaration application"))?;
            if ids
                .iter()
                .any(|id| matches!(id, Callable::Function(_) | Callable::GenericFunction(_)))
            {
                for method in self.query_nominal_methods(ty)?.unwrap_or_default() {
                    if ids.contains(&method.identity) && method.access.domain.is_universal() {
                        methods.push((owner, method));
                    }
                }
            }
            if ids.iter().any(|id| matches!(id, Callable::Accessor(_))) {
                for property in self.query_nominal_properties(ty)?.unwrap_or_default() {
                    if ids.contains(&Callable::Accessor(property.getter.identity))
                        && property.lookup_domain.is_universal()
                        && property.getter.access.domain.is_universal()
                    {
                        properties.push((owner, property));
                    }
                }
            }
        }
        Ok(Some(ImportedMembers {
            nominal,
            supertypes,
            constructors,
            fields,
            variants,
            methods,
            properties,
        }))
    }
}
