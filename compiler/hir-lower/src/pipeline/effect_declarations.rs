//! Effect declarations reuse nominal identity, type argument substitution,
//! import visibility and the ordinary managed layout for a payload snapshot.
//! Only effect operations can construct or project these compiler-owned boxes.
use super::*;

pub(super) enum Declaration<'a> {
    Effect(&'a ast::EffectDecl),
    Alias(&'a ast::EffectAliasDecl),
}

pub(super) struct Carrier<'a> {
    pub(super) file: usize,
    pub(super) declaration: Declaration<'a>,
    pub(super) class: ast::ClassDecl,
}

pub(super) fn carriers<'a>(
    declarations: impl Iterator<Item = (usize, &'a ast::Decl)>,
) -> Vec<Carrier<'a>> {
    declarations
        .filter_map(|(file, decl)| {
            let (declaration, visibility, name, span, type_params, payload) = match decl {
                ast::Decl::Effect(effect) => (
                    Declaration::Effect(effect),
                    effect.visibility,
                    &effect.name,
                    effect.span,
                    effect.type_params.clone(),
                    effect.payload.as_ref(),
                ),
                ast::Decl::EffectAlias(alias) => (
                    Declaration::Alias(alias),
                    alias.visibility,
                    &alias.name,
                    alias.span,
                    Vec::new(),
                    None,
                ),
                _ => return None,
            };
            let public = ast::VisibilitySyntax::Explicit {
                visibility: ast::DeclaredVisibility::Public,
                span: name.span,
            };
            let parameters = payload
                .into_iter()
                .map(|ty| ast::PrimaryClassParameter {
                    annotations: Vec::new(),
                    name: ast::Ident {
                        text: "value".into(),
                        span: ty.span,
                    },
                    ty: ty.clone(),
                    member_visibility: Some(public),
                    is_override: false,
                    property: ast::PrimaryParameterProperty::Val,
                    syntax: ast::ParameterSyntax::Required,
                    span: ty.span,
                })
                .collect();
            let class = ast::ClassDecl {
                header: ast::ClassHeader {
                    annotations: Vec::new(),
                    visibility,
                    modifier: ast::ClassModifier::Final,
                    inner_span: None,
                    name: name.clone(),
                    type_params,
                    constructor: ast::ClassConstructorDecl::Declared(ast::PrimaryConstructorDecl {
                        annotations: Vec::new(),
                        visibility: public,
                        parameters,
                        effects: Default::default(),
                        span,
                    }),
                    supertypes: Vec::new(),
                    where_clause: None,
                    span,
                },
                members: Vec::new(),
                span,
            };
            Some(Carrier {
                file,
                declaration,
                class,
            })
        })
        .collect()
}

impl Lowerer {
    pub(super) fn bind_effect_declaration(&mut self, class: ClassId, effect: &ast::EffectDecl) {
        use hir::DeclaredVisibilityV1 as Visibility;
        if effect.name.text == "Throw" {
            self.error(
                scoop_source::DiagnosticCode::E1115,
                effect.name.span,
                "Throw is the language exception effect family".into(),
            );
        }
        let declared: Visibility = self.classes[class].access.declared.into();
        let handler = match effect.handle_visibility {
            ast::VisibilitySyntax::Omitted => None,
            ast::VisibilitySyntax::Explicit { visibility, span } => {
                let requested = match visibility {
                    ast::DeclaredVisibility::Public => Visibility::Public,
                    ast::DeclaredVisibility::Internal => Visibility::Internal,
                    ast::DeclaredVisibility::Private => Visibility::Private,
                    ast::DeclaredVisibility::Protected => Visibility::Protected,
                };
                if !matches!(
                    (declared, requested),
                    (_, Visibility::Private)
                        | (
                            Visibility::Internal | Visibility::Public,
                            Visibility::Internal
                        )
                        | (Visibility::Public, Visibility::Public)
                ) {
                    self.error(
                        scoop_source::DiagnosticCode::E0403,
                        span,
                        "handle visibility cannot exceed the effect's visibility".into(),
                    );
                }
                Some(requested)
            }
        };
        self.classes[class].definition.effect = Some(if effect.payload.is_some() {
            hir::EffectDeclaration::Payload {
                handler: handler.unwrap_or(declared),
            }
        } else {
            hir::EffectDeclaration::Marker {
                handler,
                is_required: effect.is_required,
            }
        });
    }
}
