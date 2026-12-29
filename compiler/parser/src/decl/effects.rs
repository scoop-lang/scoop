//! Package effects, effect applications, and callable row contracts.

use super::*;
use crate::parser::ListKind;
use scoop_ast::{
    EffectAliasDecl, EffectDecl, EffectItem, EffectRow, EffectSet, EffectSpec, TypeRef, TypeRefKind,
};
use scoop_source::DiagnosticCode;
use scoop_syntax::SyntaxKind;

impl Parser {
    pub(super) fn parse_effect_declaration(
        &mut self,
        prefix: MemberPrefix,
        alias: bool,
    ) -> Result<Decl, Diagnostic> {
        let (kind, target) = if alias {
            (SyntaxKind::EffectAliasDecl, "effectalias")
        } else {
            (SyntaxKind::EffectDecl, "effect")
        };
        self.require_unmodified_nominal_prefix(&prefix, target)?;
        if let Some(annotation) = prefix.annotations.first() {
            return Err(Diagnostic::at(
                DiagnosticCode::E1301,
                annotation.span,
                format!("annotations are not allowed on {target} declarations"),
            ));
        }
        self.with_node(kind, |parser| {
            let checkpoint = parser.checkpoint();
            let visibility = prefix.visibility;
            parser.record_declaration_prefix(visibility, scoop_ast::DeclarationHeaderKind::Effect);
            let keyword = parser.bump();
            let start = prefix.modifiers.start.unwrap_or(keyword.span.start);
            let is_required = matches!(&keyword.kind, TokenKind::Ident(word) if word == "required");
            if is_required {
                parser.bump();
            }
            let name = parser.expect_ident("effect name")?;
            parser.record_declaration_name(&name);
            let declaration = if alias {
                parser.expect("`=` in effectalias declaration", |kind| {
                    matches!(kind, TokenKind::Equal)
                })?;
                let target = parser.parse_effect_set(false)?;
                Decl::EffectAlias(EffectAliasDecl {
                    visibility,
                    name,
                    span: Span::new(start, target.span.end),
                    target,
                })
            } else {
                let type_params = parser.parse_type_params()?;
                let payload = if matches!(parser.peek().kind, TokenKind::LParen) {
                    parser.bump();
                    let ty = parser.parse_type_ref()?;
                    parser.expect("`)` after effect payload type", |kind| {
                        matches!(kind, TokenKind::RParen)
                    })?;
                    Some(ty)
                } else {
                    None
                };
                let handle_visibility = if matches!(parser.peek().kind, TokenKind::LBrace) {
                    parser.with_node(SyntaxKind::HandleVisibility, Self::parse_handle_visibility)?
                } else {
                    VisibilitySyntax::Omitted
                };
                Decl::Effect(EffectDecl {
                    visibility,
                    is_required,
                    name,
                    type_params,
                    payload,
                    handle_visibility,
                    span: Span::new(start, parser.tokens[parser.pos - 1].span.end),
                })
            };
            parser.record_declaration_source_span(declaration.span(), checkpoint);
            Ok(declaration)
        })
    }

    fn parse_handle_visibility(&mut self) -> Result<VisibilitySyntax, Diagnostic> {
        self.bump();
        let visibility = self.parse_visibility()?;
        if visibility == VisibilitySyntax::Omitted {
            return self.unexpected("visibility before `handle`");
        }
        self.expect(
            "`handle` after visibility",
            |kind| matches!(kind, TokenKind::Ident(word) if word == "handle"),
        )?;
        self.expect("`}` after `handle`", |kind| {
            matches!(kind, TokenKind::RBrace)
        })?;
        Ok(visibility)
    }

    /// Only the final name can be applied. The application shares the existing
    /// TypeRef representation, but is always resolved in the effect namespace.
    pub(crate) fn parse_effect_atom(&mut self) -> Result<TypeRef, Diagnostic> {
        self.with_node(SyntaxKind::EffectAtom, |parser| {
            let name = parser.parse_qualified_name("effect name")?;
            let (arguments, end) = parser.parse_nominal_arguments(name.span.end)?;
            let span = Span::new(name.span.start, end);
            let kind = if name.rest.is_empty() {
                if arguments.is_empty() {
                    TypeRefKind::Named(name.first)
                } else {
                    TypeRefKind::Generic(name.first, arguments)
                }
            } else {
                let path = std::iter::once(name.first)
                    .chain(name.rest.into_iter().map(|tail| tail.identifier))
                    .collect();
                TypeRefKind::Qualified { path, arguments }
            };
            Ok(TypeRef {
                annotations: Vec::new(),
                kind,
                span,
            })
        })
    }

    pub(crate) fn parse_effect_spec(&mut self, allow_open: bool) -> Result<EffectSpec, Diagnostic> {
        let start = self.peek().span.start;
        let row = if matches!(self.peek().kind, TokenKind::Bang) {
            Some(Box::new(self.with_node(
                SyntaxKind::EffectRow,
                |parser| {
                    parser.bump();
                    parser.parse_row_term(allow_open)
                },
            )?))
        } else {
            None
        };
        let forbids = if matches!(&self.peek().kind, TokenKind::Ident(word) if word == "forbids")
            && matches!(self.tokens[self.pos + 1].kind, TokenKind::LBrace)
        {
            Some(Box::new(self.with_node(
                SyntaxKind::Exclusion,
                |parser| {
                    parser.bump();
                    parser.parse_effect_set(false)
                },
            )?))
        } else {
            None
        };
        let span = (row.is_some() || forbids.is_some())
            .then(|| Span::new(start, self.tokens[self.pos - 1].span.end));
        Ok(EffectSpec { span, row, forbids })
    }

    pub(super) fn reject_open_without_body(&self, effects: &EffectSpec) -> Result<(), Diagnostic> {
        if let Some(EffectRow::Set(EffectSet {
            open: Some(span), ..
        })) = effects.row.as_deref()
        {
            return Err(Diagnostic::at(
                DiagnosticCode::E0201,
                *span,
                "an open effect row requires a body",
            ));
        }
        Ok(())
    }

    fn parse_row_term(&mut self, allow_open: bool) -> Result<EffectRow, Diagnostic> {
        match self.peek().kind {
            TokenKind::LBrace => self.parse_effect_set(allow_open).map(EffectRow::Set),
            TokenKind::LParen => self.with_node(SyntaxKind::RowExpression, |parser| {
                parser.bump();
                let start = parser.peek().span.start;
                let mut left = parser.parse_row_term(false)?;
                while matches!(parser.peek().kind, TokenKind::Plus | TokenKind::Minus) {
                    let op = parser.bump();
                    left = if matches!(op.kind, TokenKind::Plus) {
                        let right = parser.parse_row_term(false)?;
                        EffectRow::Union {
                            span: Span::new(start, parser.tokens[parser.pos - 1].span.end),
                            left: Box::new(left),
                            right: Box::new(right),
                        }
                    } else {
                        let right = parser.parse_effect_set(false)?;
                        EffectRow::Difference {
                            span: Span::new(start, right.span.end),
                            left: Box::new(left),
                            right,
                        }
                    };
                }
                parser.expect("`)` after effect row expression", |kind| {
                    matches!(kind, TokenKind::RParen)
                })?;
                Ok(left)
            }),
            _ => self
                .parse_qualified_name("effect row name, `{` or `(`")
                .map(EffectRow::Ref),
        }
    }

    fn parse_effect_set(&mut self, allow_open: bool) -> Result<EffectSet, Diagnostic> {
        self.with_node(SyntaxKind::EffectSet, |parser| {
            let start = parser
                .expect("`{` to start an effect set", |kind| {
                    matches!(kind, TokenKind::LBrace)
                })?
                .span
                .start;
            let mut open = None;
            let (items, end) = parser
                .parse_delimited_items(ListKind::EffectSet, |parser| {
                    if open.is_some() {
                        return Err(Diagnostic::at(
                            DiagnosticCode::E0201,
                            parser.peek().span,
                            "`..` must be the final item of an open effect row",
                        ));
                    }
                    if !matches!(parser.peek().kind, TokenKind::DotDot) {
                        return parser.parse_effect_atom().map(EffectItem::Atom).map(Some);
                    }
                    let dots = parser.bump().span;
                    if !matches!(parser.peek().kind, TokenKind::Comma | TokenKind::RBrace) {
                        return parser
                            .parse_qualified_name("row name after `..`")
                            .map(EffectItem::Spread)
                            .map(Some);
                    }
                    if !allow_open {
                        return Err(Diagnostic::at(
                            DiagnosticCode::E0201,
                            dots,
                            "a bare `..` is only allowed in an open effect row on a body",
                        ));
                    }
                    open = Some(dots);
                    Ok(None)
                })
                .into_parts();
            Ok(EffectSet {
                items: items.into_iter().flatten().collect(),
                open,
                span: Span::new(start, end),
            })
        })
    }
}
