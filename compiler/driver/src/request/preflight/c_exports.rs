//! Generate reusable managed ingress adapters in the declaring file. They
//! share name resolution, C ABI classification, rooting and thread entry
//! with ordinary foreign callbacks. Only the outer native function has the
//! requested calling convention.
use super::*;
use std::fmt::Write;

fn exports(
    file: &scoop_ast::SourceFile,
) -> impl Iterator<Item = (&scoop_ast::FunctionDecl, scoop_hir_lower::CExport)> {
    file.declarations.iter().filter_map(|decl| {
        let scoop_ast::Decl::Function(f) = decl else {
            return None;
        };
        // HIR lowering emits source diagnostics for malformed annotations.
        scoop_hir_lower::c_export(f)
            .ok()
            .flatten()
            .map(|export| (f, export))
    })
}

#[derive(Default)]
pub(super) struct Expansion {
    pub(super) bindings: Vec<scoop_hir_lower::CExport>,
    origins: Vec<Origin>,
}

struct Origin {
    source: scoop_identity::SourceIdentity,
    adapter: std::ops::Range<usize>,
    function: scoop_source::Span,
}

impl Expansion {
    // A bad source type can also invalidate the generated binder and callback.
    // Report the declaration's diagnostic once, at the original location.
    pub(super) fn map_diagnostics(&self, diagnostics: &mut Vec<scoop_source::SourceDiagnostic>) {
        use scoop_source::{DiagnosticLocation, DiagnosticSeverity};
        for origin in &self.origins {
            let mut reported = diagnostics.iter().any(|d| {
                d.source() == Some(&origin.source)
                    && d.span() == Some(origin.function)
                    && d.severity == DiagnosticSeverity::Error
            });
            diagnostics.retain_mut(|d| {
                if let DiagnosticLocation::Source {
                    source,
                    span: Some(span),
                } = &mut d.location
                    && source == &origin.source
                    && origin.adapter.contains(&(span.start as usize))
                {
                    if d.severity == DiagnosticSeverity::Error {
                        if reported {
                            return false;
                        }
                        reported = true;
                    }
                    *span = origin.function;
                }
                true
            });
        }
    }
}

pub(super) fn expand(
    parsed: CurrentConeParsedSources,
) -> Result<(CurrentConeParsedSources, Expansion), CurrentConeSourceStageError> {
    let mut expanded = Expansion::default();
    let mut inputs = parsed.iter().map(|file| {
        let text = file.text().text();
        let mut generated = String::new();
        for (f, export) in exports(file.source().ast()) {
            let context = f.params.len();
            let start = text.len() + 1 + generated.len();
            let symbol = &export.symbol;
            let name = &text[f.name.span.start as usize..f.name.span.end as usize];
            let ty = |t: &scoop_ast::TypeRef| &text[t.span.start as usize..t.span.end as usize];
            let return_ty = f.return_ty.as_ref().map(ty).unwrap_or("Unit");
            let mut signature = f.params.iter().map(|p| ty(&p.ty)).collect::<Vec<_>>();
            signature.push("Ptr<Unit>");
            let callback = format!("({}) -> {return_ty}", signature.join(", "));
            let args = (0..f.params.len())
                .map(|i| format!("__scoopArg{i}"))
                .collect::<Vec<_>>()
                .join(", ");
            let params = if f.params.is_empty() {
                String::new()
            } else {
                format!(
                    "{} ->",
                    f.params
                        .iter()
                        .enumerate()
                        .map(|(i, p)| format!("__scoopArg{i}: {}", ty(&p.ty)))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            writeln!(
                &mut generated,
                r#"
@GCLeaf @Extern(name = "scoop_bind_{symbol}")
private fun __scoopBind_{symbol}(entry: FunPtr<{callback} !{{}}>, cookie: Ptr<Unit>) !{{}}
private fun __scoopInstall_{symbol}(): Int {{
    @Unsafe {{
        val cb = foreignCallback<{callback}>(
            {{ {params}
                @Unsafe {{ return@foreignCallback {name}({args}) }}
            }}, {context}L, ForeignCallbackMode.Reusable
        )
        __scoopBind_{symbol}(cb.function, cb.context)
    }}
    return 0
}}
private val __scoopRegistration_{symbol}: Int = __scoopInstall_{symbol}()
"#
            )
            .unwrap();
            expanded.bindings.push(export);
            expanded.origins.push(Origin {
                source: file.source().identity().clone(),
                adapter: start..text.len() + 1 + generated.len(),
                function: f.span,
            });
        }
        let source = if generated.is_empty() {
            file.text().source_text().clone()
        } else {
            format!("{text}\n{generated}").into()
        };
        CurrentConeSourceInput::new(
            file.source().identity(),
            source,
            file.diagnostic().display_locator(),
        )
        .with_role(file.source().role())
    });
    let first = inputs.next().expect("a Cone has sources");
    let rest = inputs.collect();
    if expanded.bindings.is_empty() {
        return Ok((parsed, expanded));
    }
    let parsed = parse_current_cone(NonEmptyVec::new(first, rest))
        .map_err(|source| CurrentConeSourceStageError::Parser(Box::new(source)))?;
    Ok((parsed, expanded))
}
