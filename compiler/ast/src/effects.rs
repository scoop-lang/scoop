//! Effect syntax. Names, applications and payload types are resolved in HIR.

use crate::{Expr, Ident, QualifiedNameSyntax, Span, TypeParamDecl, TypeRef, VisibilitySyntax};

#[derive(Debug, Clone, PartialEq)]
pub struct EffectDecl {
    pub visibility: VisibilitySyntax,
    /// The explicit modifier. Payload effects are also required when this is absent.
    pub is_required: bool,
    pub name: Ident,
    pub type_params: Vec<TypeParamDecl>,
    pub payload: Option<TypeRef>,
    /// Omission has distinct defaults for markers and data effects.
    pub handle_visibility: VisibilitySyntax,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EffectAliasDecl {
    pub visibility: VisibilitySyntax,
    pub name: Ident,
    pub target: EffectSet,
    pub span: Span,
}

/// A missing row is distinct from both `!{}` and `!{..}`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EffectSpec {
    /// The complete suffix, including punctuation and any enclosing parentheses.
    pub span: Option<Span>,
    pub row: Option<Box<EffectRow>>,
    pub forbids: Option<Box<EffectSet>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EffectRow {
    Set(EffectSet),
    Ref(QualifiedNameSyntax),
    Union {
        left: Box<EffectRow>,
        right: Box<EffectRow>,
        span: Span,
    },
    Difference {
        left: Box<EffectRow>,
        right: EffectSet,
        span: Span,
    },
}

impl EffectRow {
    pub fn span(&self) -> Span {
        match self {
            Self::Set(set) => set.span,
            Self::Ref(reference) => reference.span,
            Self::Union { span, .. } | Self::Difference { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EffectSet {
    pub items: Vec<EffectItem>,
    /// The bare trailing `..` of a body row, never a named expansion.
    pub open: Option<Span>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EffectItem {
    Atom(TypeRef),
    Spread(QualifiedNameSyntax),
}

#[derive(Debug, Clone, PartialEq)]
pub struct EffectConstraint {
    pub effect: TypeRef,
    pub parameter: Ident,
    pub span: Span,
}

/// One source-ordered `handle` item. A marker has no value expression.
#[derive(Debug, Clone, PartialEq)]
pub struct HandlerItem {
    pub effect: TypeRef,
    pub value: Option<Expr>,
    pub span: Span,
}
