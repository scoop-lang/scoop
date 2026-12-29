use super::*;

impl Parser {
    fn header_close(&self) -> Option<usize> {
        if !matches!(self.tokens.get(self.pos + 1)?.kind, TokenKind::LParen) {
            return None;
        }
        let mut depth = 0;
        for (index, token) in self.tokens.iter().enumerate().skip(self.pos + 1) {
            match token.kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(index);
                    }
                }
                TokenKind::Eof => break,
                _ => {}
            }
        }
        None
    }

    pub(crate) fn starts_handle_expression(&self) -> bool {
        self.header_close().is_some_and(|close| {
            matches!(
                self.tokens.get(close + 1).map(|token| &token.kind),
                Some(TokenKind::LBrace)
            )
        })
    }

    pub(crate) fn starts_using_declaration(&self) -> bool {
        if !matches!(&self.peek().kind, TokenKind::Ident(name) if name == "using") {
            return false;
        }
        let Some(close) = self.header_close() else {
            return false;
        };
        self.tokens
            .get(close + 1)
            .is_some_and(|token| match &token.kind {
                TokenKind::Fun
                | TokenKind::At
                | TokenKind::Suspend
                | TokenKind::Infix
                | TokenKind::Val
                | TokenKind::Var => true,
                TokenKind::Ident(name) => matches!(
                    name.as_str(),
                    "using"
                        | "operator"
                        | "public"
                        | "private"
                        | "protected"
                        | "internal"
                        | "open"
                        | "abstract"
                        | "override"
                        | "final"
                        | "inline"
                        | "tailrec"
                ),
                _ => false,
            })
    }

    pub(super) fn parse_handle_expression(&mut self) -> Result<Expr, Diagnostic> {
        self.with_node(SyntaxKind::HandleExpr, |parser| {
            let keyword = parser.bump();
            let items = parser.with_node(SyntaxKind::HandlerList, |parser| {
                parser.bump(); // `(` was established by lookahead.
                if matches!(parser.peek().kind, TokenKind::RParen) {
                    return Err(Diagnostic::at(
                        scoop_source::DiagnosticCode::E1117,
                        parser.peek().span,
                        "a handle expression requires at least one effect",
                    ));
                }
                Ok(parser
                    .parse_delimited_items(
                        crate::parser::ListKind::HandlerItems,
                        Self::parse_handler_item,
                    )
                    .items)
            })?;
            let body = parser.parse_block()?;
            Ok(Expr::Handle {
                span: Span::new(keyword.span.start, body.span.end),
                items,
                body,
            })
        })
    }

    fn parse_handler_item(&mut self) -> Result<scoop_ast::HandlerItem, Diagnostic> {
        self.with_node(SyntaxKind::HandlerItem, |parser| {
            let effect = parser.parse_effect_atom()?;
            let value = if matches!(parser.peek().kind, TokenKind::LParen) {
                parser.bump();
                if matches!(parser.peek().kind, TokenKind::RParen) {
                    return Err(Diagnostic::at(
                        scoop_source::DiagnosticCode::E1117,
                        parser.peek().span,
                        "a handler payload requires one expression; omit parentheses for a marker",
                    ));
                }
                let value = parser.parse_expr()?;
                parser.expect("`)` after one handler payload expression", |kind| {
                    matches!(kind, TokenKind::RParen)
                })?;
                Some(value)
            } else {
                None
            };
            let span = Span::new(effect.span.start, parser.tokens[parser.pos - 1].span.end);
            Ok(scoop_ast::HandlerItem {
                effect,
                value,
                span,
            })
        })
    }
}
