use super::*;
use scoop_ast::{EffectConstraint, Ident, TypeConstraintSubject};

mod requirements;

impl Parser {
    /// `<T, U : Interface, ...>`. Nominal type parameters are permanently
    /// invariant, so declaration-site variance is rejected at the grammar
    /// boundary and never enters the AST.
    pub(super) fn parse_type_params(&mut self) -> Result<Vec<TypeParamDecl>, Diagnostic> {
        self.with_node(scoop_syntax::SyntaxKind::TypeParameterList, |parser| {
            parser.parse_type_params_inner()
        })
    }

    pub(super) fn parse_function_type_params(
        &mut self,
    ) -> Result<(Vec<TypeParamDecl>, Vec<Ident>), Diagnostic> {
        self.with_node(scoop_syntax::SyntaxKind::TypeParameterList, |parser| {
            if !matches!(parser.peek().kind, TokenKind::Less) {
                return Ok((Vec::new(), Vec::new()));
            }
            parser.bump();
            let mut effect_params = Vec::new();
            let list =
                parser.parse_delimited_items(crate::parser::ListKind::TypeParameters, |parser| {
                    if matches!(&parser.peek().kind, TokenKind::Ident(word) if word == "effect")
                        && matches!(
                            parser.tokens[parser.pos + 1].kind,
                            TokenKind::Ident(_) | TokenKind::EscapedIdent(_)
                        )
                    {
                        let name = parser.with_node(
                            scoop_syntax::SyntaxKind::EffectParameter,
                            |parser| {
                                let doc_start = parser.pos;
                                let start = parser.bump().span.start;
                                let name = parser.expect_ident("effect parameter name")?;
                                parser.record_declaration_name(&name);
                                parser.attach_documentation(
                                    doc_start,
                                    Span::new(start, name.span.end),
                                );
                                Ok::<_, Diagnostic>(name)
                            },
                        )?;
                        effect_params.push(name);
                        Ok(None)
                    } else {
                        parser.parse_type_parameter().map(Some)
                    }
                });
            Ok((list.items.into_iter().flatten().collect(), effect_params))
        })
    }

    fn parse_type_params_inner(&mut self) -> Result<Vec<TypeParamDecl>, Diagnostic> {
        if !matches!(self.peek().kind, TokenKind::Less) {
            return Ok(Vec::new());
        }
        self.bump();
        let (parameters, _) = self
            .parse_delimited_items(
                crate::parser::ListKind::TypeParameters,
                Self::parse_type_parameter,
            )
            .into_parts();
        Ok(parameters)
    }

    fn parse_type_parameter(&mut self) -> Result<TypeParamDecl, Diagnostic> {
        self.with_node(
            scoop_syntax::SyntaxKind::TypeParameter,
            Self::parse_type_parameter_inner,
        )
    }

    fn parse_type_parameter_inner(&mut self) -> Result<TypeParamDecl, Diagnostic> {
        let doc_start = self.pos;
        while matches!(&self.peek().kind, TokenKind::Ident(text) if text == "reified")
            && matches!(
                self.tokens[self.pos + 1].kind,
                TokenKind::Ident(_) | TokenKind::EscapedIdent(_) | TokenKind::In
            )
        {
            self.bump();
        }
        if matches!(self.peek().kind, TokenKind::In)
            || matches!(&self.peek().kind, TokenKind::Ident(text) if text == "out")
        {
            let token = self.bump();
            return Err(Diagnostic::at(
                scoop_source::DiagnosticCode::E0616,
                token.span,
                "nominal type parameters are invariant; declaration-site `in`/`out` is not supported",
            ));
        }
        let name = self.expect_ident("type parameter name")?;
        self.record_declaration_name(&name);
        let inline_bound = if matches!(self.peek().kind, TokenKind::Colon) {
            self.bump();
            Some(self.parse_type_bound()?)
        } else {
            None
        };
        let end = self.tokens[self.pos.saturating_sub(1)]
            .span
            .end
            .max(name.span.end);
        let documented = TypeParamDecl {
            span: Span::new(name.span.start, end),
            name,
            inline_bound,
        };
        self.attach_documentation(doc_start, documented.span);
        Ok(documented)
    }

    pub(super) fn parse_type_bound(&mut self) -> Result<TypeBound, Diagnostic> {
        match &self.peek().kind {
            TokenKind::Bang => {
                self.bump();
                self.parse_type_ref().map(TypeBound::ExcludedInterface)
            }
            TokenKind::Ident(text) if text == "value" => {
                self.bump();
                Ok(TypeBound::Kind(TypeParamKindBound::Value))
            }
            TokenKind::Ident(text) if text == "ref" => {
                self.bump();
                Ok(TypeBound::Kind(TypeParamKindBound::Ref))
            }
            _ => self.parse_type_ref().map(TypeBound::Upper),
        }
    }

    pub(super) fn parse_where_clause(&mut self) -> Result<Option<WhereClause>, Diagnostic> {
        self.with_node(scoop_syntax::SyntaxKind::WhereClause, |parser| {
            parser.parse_where_clause_inner(None)
        })
    }

    pub(super) fn parse_function_where_clause(
        &mut self,
        effects: &mut Vec<EffectConstraint>,
    ) -> Result<Option<WhereClause>, Diagnostic> {
        self.with_node(scoop_syntax::SyntaxKind::WhereClause, |parser| {
            parser.parse_where_clause_inner(Some(effects))
        })
    }

    fn parse_where_clause_inner(
        &mut self,
        mut effects: Option<&mut Vec<EffectConstraint>>,
    ) -> Result<Option<WhereClause>, Diagnostic> {
        let TokenKind::Ident(keyword) = &self.peek().kind else {
            return Ok(None);
        };
        if keyword != "where" {
            return Ok(None);
        }
        let start = self.bump().span.start;
        let mut constraints = Vec::new();
        let mut requirements = Vec::new();
        loop {
            if matches!(&self.peek().kind, TokenKind::Ident(text) if text == "requires")
                && matches!(
                    self.tokens[self.pos + 1].kind,
                    TokenKind::LParen | TokenKind::LBrace
                )
            {
                requirements.push(self.parse_member_requirements()?);
            } else if let Some(effects) = effects.as_mut()
                && self.starts_effect_constraint()
            {
                effects.push(self.with_node(
                    scoop_syntax::SyntaxKind::EffectConstraint,
                    |parser| {
                        let effect = parser.parse_effect_atom()?;
                        parser.expect("`!in` in effect constraint", |kind| {
                            matches!(kind, TokenKind::BangIn)
                        })?;
                        let parameter = parser.expect_ident("effect parameter name after `!in`")?;
                        Ok::<_, Diagnostic>(EffectConstraint {
                            span: Span::new(effect.span.start, parameter.span.end),
                            effect,
                            parameter,
                        })
                    },
                )?);
            } else {
                constraints.push(self.parse_type_constraint()?);
            }
            if !matches!(self.peek().kind, TokenKind::Comma) {
                break;
            }
            self.bump();
        }
        if constraints.is_empty() && requirements.is_empty() {
            return Ok(None);
        }
        let end = self.tokens[self.pos - 1].span.end;
        Ok(Some(WhereClause {
            constraints,
            requirements,
            span: Span::new(start, end),
        }))
    }

    fn starts_effect_constraint(&self) -> bool {
        let mut tokens = self.tokens[self.pos..].iter();
        while let Some(TokenKind::Ident(_) | TokenKind::EscapedIdent(_)) =
            tokens.next().map(|token| &token.kind)
        {
            match tokens.next().map(|token| &token.kind) {
                Some(TokenKind::Dot) => continue,
                Some(TokenKind::BangIn | TokenKind::Less) => return true,
                _ => break,
            }
        }
        false
    }

    fn parse_type_constraint(&mut self) -> Result<TypeConstraint, Diagnostic> {
        self.with_node(scoop_syntax::SyntaxKind::TypeConstraint, |parser| {
            parser.parse_type_constraint_inner()
        })
    }

    fn parse_type_constraint_inner(&mut self) -> Result<TypeConstraint, Diagnostic> {
        let parameter = self.expect_ident("type parameter name in `where` constraint")?;
        let start = parameter.span.start;
        let subject = if matches!(self.peek().kind, TokenKind::Dot) {
            self.bump();
            let member = self.expect_ident("`Companion` in projected constraint")?;
            if member.text != "Companion" {
                return Err(Diagnostic::at(
                    scoop_source::DiagnosticCode::E0618,
                    member.span,
                    "a dependent constraint only supports the `Companion` projection",
                ));
            }
            TypeConstraintSubject::Companion(parameter)
        } else {
            TypeConstraintSubject::Parameter(parameter)
        };
        self.expect("`:`", |kind| matches!(kind, TokenKind::Colon))?;
        let bound = self.parse_type_bound()?;
        Ok(TypeConstraint {
            span: Span::new(start, self.tokens[self.pos - 1].span.end),
            subject,
            bound,
        })
    }
}
