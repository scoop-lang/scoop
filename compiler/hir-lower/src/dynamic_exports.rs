//! Project a dynamic library's declarations before collecting names. Public
//! members keep the ordinary effective access domain of their owner. Only
//! explicitly exported top-level declarations have a cross-Cone domain.
use crate::Lowerer;
use scoop_ast as ast;
use scoop_hir as hir;
use scoop_source::DiagnosticCode as Code;
use std::collections::HashSet;

pub(crate) struct Boundary {
    imported: HashSet<hir::SourceNominalId>,
    c_functions: HashSet<(usize, u32)>,
}

#[derive(Debug)]
pub struct CExport {
    pub symbol: String,
    pub convention: String,
}

fn string(arg: &ast::AnnotationArg) -> Result<&str, String> {
    match &arg.value {
        ast::AnnotationLiteral::String(value) => Ok(value),
        _ => Err("`@Export` and `@CallingConvention` require string literals".into()),
    }
}

/// Decode an exported function's native surface for the driver and for
/// declaration diagnostics. The function body keeps its ordinary Scoop ABI.
pub fn c_export(function: &ast::FunctionDecl) -> Result<Option<CExport>, String> {
    let Some(annotation) = function
        .annotations
        .iter()
        .find(|a| a.name.single_text() == Some("Export"))
    else {
        return Ok(None);
    };
    let mut abi = None;
    let mut symbol = None;
    for (i, arg) in annotation.args.iter().enumerate() {
        let target = match arg.name.as_ref().map(|n| n.text.as_str()) {
            Some("abi") => &mut abi,
            None if i == 0 => &mut abi,
            Some("name") => &mut symbol,
            _ => return Err(
                "expected `@Export(abi = \"scoop\")` or `@Export(abi = \"c\", name = \"symbol\")`"
                    .into(),
            ),
        };
        if target.replace(string(arg)?).is_some() {
            return Err("duplicate argument to `@Export`".into());
        }
    }
    let mut convention = None;
    for annotation in &function.annotations {
        match annotation.name.single_text() {
            Some("Extern" | "Intrinsic") => {
                return Err("`@Export` requires a function definition".into());
            }
            Some("CallingConvention") => {
                let [arg] = annotation.args.as_slice() else {
                    return Err("expected one calling convention".into());
                };
                if arg.name.as_ref().is_some_and(|n| n.text != "name")
                    || convention.replace(string(arg)?).is_some()
                {
                    return Err("expected one `@CallingConvention`".into());
                }
            }
            _ => {}
        }
    }
    match abi.unwrap_or("scoop") {
        "scoop" if symbol.is_none() && convention.is_none() => return Ok(None),
        "scoop" => {
            return Err(
                "a native name or calling convention requires `@Export(abi = \"c\")`".into(),
            );
        }
        "c" => {}
        _ => return Err("unknown export ABI, expected `scoop` or `c`".into()),
    }
    let symbol = symbol.unwrap_or(&function.name.text);
    if symbol.is_empty()
        || symbol.as_bytes()[0].is_ascii_digit()
        || !symbol
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || symbol.starts_with("scoop_rt_")
        || symbol.starts_with("scoop_bind_")
        || symbol.starts_with("scoop_module_")
        || matches!(symbol, "scoop_library_init" | "scoop_app_init" | "main")
    {
        return Err(format!("invalid or reserved C export name `{symbol}`"));
    }
    let convention = convention.unwrap_or("cdecl");
    if !matches!(
        convention,
        "cdecl" | "aarch64_vector_pcs" | "ms_abi" | "sysv_abi"
    ) {
        return Err(format!(
            "unsupported export calling convention `{convention}`"
        ));
    }
    if function
        .params
        .iter()
        .any(|p| matches!(p.syntax, ast::ParameterSyntax::Vararg { .. }))
    {
        return Err("a C export cannot take variadic parameters".into());
    }
    if function.receiver_ty.is_some() || !function.context_parameters.is_empty() {
        return Err(
            "C exports require an ordinary top-level function without `using` parameters".into(),
        );
    }
    if function.return_ty.is_none() && matches!(function.body, ast::FunctionBody::Expr(_)) {
        return Err("a C export with an expression body requires an explicit return type".into());
    }
    Ok(Some(CExport {
        symbol: symbol.into(),
        convention: convention.into(),
    }))
}

pub(crate) fn project(
    files: &[&ast::SourceFile],
    world: &hir::ImportedSemanticWorld<'_>,
) -> Result<(Boundary, Vec<ast::SourceFile>), Vec<ast::Diagnostic>> {
    use ast::{Decl, DeclaredVisibility as Visibility, VisibilitySyntax as Syntax};
    let mut result = Vec::new();
    let mut boundary = Boundary {
        imported: world.shared_nominals().collect(),
        c_functions: HashSet::new(),
    };
    let mut names = HashSet::new();
    let mut errors = Vec::new();
    for (file, source) in files.iter().enumerate() {
        let mut source = (*source).clone();
        for decl in &mut source.declarations {
            let native = if let Decl::Function(f) = decl {
                match c_export(f) {
                    Ok(Some(export)) => {
                        if !names.insert(export.symbol.clone()) {
                            errors.push(ast::Diagnostic::at_file(
                                Code::E1302,
                                file,
                                f.name.span,
                                format!("duplicate C export `{}`", export.symbol),
                            ));
                        }
                        boundary.c_functions.insert((file, f.span.start));
                        f.annotations
                            .retain(|a| a.name.single_text() != Some("CallingConvention"));
                        true
                    }
                    Ok(None) => false,
                    Err(message) => {
                        errors.push(ast::Diagnostic::at_file(
                            Code::E1301,
                            file,
                            f.name.span,
                            message,
                        ));
                        continue;
                    }
                }
            } else {
                false
            };
            let is_function = matches!(decl, Decl::Function(_));
            let (annotations, access, allowed, generic) = match decl {
                Decl::Function(f) => (
                    &mut f.signature.annotations,
                    &mut f.signature.visibility,
                    true,
                    !f.signature.type_params.is_empty() || f.signature.is_suspend,
                ),
                Decl::Struct(d) => (
                    &mut d.header.annotations,
                    &mut d.header.visibility,
                    true,
                    !d.header.type_params.is_empty(),
                ),
                Decl::Class(d) => (
                    &mut d.header.annotations,
                    &mut d.header.visibility,
                    true,
                    !d.header.type_params.is_empty(),
                ),
                Decl::Enum(d) => (
                    &mut d.header.annotations,
                    &mut d.header.visibility,
                    true,
                    !d.header.type_params.is_empty(),
                ),
                Decl::Interface(d) => (
                    &mut d.header.annotations,
                    &mut d.header.visibility,
                    true,
                    !d.header.type_params.is_empty(),
                ),
                Decl::Object(d) => (
                    &mut d.header.annotations,
                    &mut d.header.visibility,
                    true,
                    false,
                ),
                Decl::Global(d) => (&mut d.annotations, &mut d.visibility, false, false),
                Decl::Effect(_) | Decl::EffectAlias(_) => continue,
                Decl::TypeAlias(d) => (&mut d.annotations, &mut d.visibility, false, false),
                Decl::AnnotationClass(d) => (&mut d.annotations, &mut d.visibility, false, false),
            };
            let public = matches!(
                access,
                Syntax::Explicit {
                    visibility: Visibility::Public,
                    ..
                }
            );
            let mut exported = false;
            annotations.retain(|a| {
                if a.name.single_text() != Some("Export") {
                    return true;
                }
                let error = if exported {
                    Some("duplicate `@Export`")
                } else if !allowed || !public || a.use_site.is_some() {
                    Some("`@Export` requires a public top-level type or function")
                } else if generic {
                    Some("generic and suspend declarations cannot be exported")
                } else if !is_function && !a.args.is_empty() {
                    Some("type exports use `@Export` without arguments")
                } else {
                    None
                };
                if let Some(message) = error {
                    errors.push(ast::Diagnostic::at_file(Code::E1301, file, a.span, message));
                }
                exported = true;
                false
            });
            if (!exported || native)
                && let Syntax::Explicit {
                    visibility: visibility @ Visibility::Public,
                    ..
                } = access
            {
                *visibility = Visibility::Internal;
            }
        }
        result.push(source);
    }
    if errors.is_empty() {
        Ok((boundary, result))
    } else {
        Err(errors)
    }
}

impl Lowerer {
    pub(crate) fn check_export_boundary(
        &mut self,
        access: &hir::DeclarationAccess,
        types: &[hir::TypeId],
        span: ast::Span,
        declaration: &str,
    ) -> bool {
        let Some(surface) = &self.dynamic_exports else {
            return false;
        };
        let is_c = surface
            .c_functions
            .contains(&(self.current_file, span.start));
        if !is_c && access.lookup.0 != hir::AccessDomain::universal() {
            return false;
        }
        let mut pending = types.to_vec();
        let mut seen = HashSet::new();
        let mut invalid = Vec::new();
        while let Some(ty) = pending.pop() {
            if !seen.insert(ty) {
                continue;
            }
            let owner = match self.types[ty] {
                hir::Type::Unit
                | hir::Type::String
                | hir::Type::Integer(_)
                | hir::Type::Boolean => continue,
                hir::Type::Ptr(inner) => {
                    pending.push(inner);
                    continue;
                }
                hir::Type::FunPtr(id) | hir::Type::GcLeafFunPtr(id) => {
                    let sig = &self.function_types[id];
                    pending.extend(sig.parameters().copied());
                    pending.push(sig.return_type);
                    continue;
                }
                hir::Type::Struct(id) => {
                    let app = &self.struct_applications[id];
                    if self.is_char_type(ty) || self.float_kind(ty).is_some() {
                        continue;
                    }
                    if self.struct_has_scalar_c_abi(app.template) {
                        pending.extend(app.arguments.iter().copied());
                        continue;
                    }
                    app.template
                }
                hir::Type::Class(id) => self.class_applications[id].template,
                hir::Type::Interface(id) => self.interface_applications[id].template,
                hir::Type::Enum(id) => self.enum_applications[id].template,
                hir::Type::Any
                | hir::Type::Tuple(_)
                | hir::Type::Function(_)
                | hir::Type::Param(_)
                | hir::Type::Companion(_) => {
                    invalid.push(ty);
                    continue;
                }
            };
            if !matches!(owner, hir::SourceNominalId::Concrete(_))
                || (!self.nominal_owners.contains_key(&owner) && !surface.imported.contains(&owner))
                || self.type_access_domain(ty) != hir::AccessDomain::universal()
            {
                invalid.push(ty);
            }
        }
        if is_c && invalid.is_empty() {
            // The final signature type is the result. Unit is void there only.
            for (index, &ty) in types.iter().enumerate() {
                if index + 1 == types.len() && matches!(self.types[ty], hir::Type::Unit) {
                    continue;
                }
                if let Some(reason) = self.c_ffi_type_error(ty) {
                    self.error(
                        Code::E1201,
                        span,
                        format!("C export {declaration} is not C-FFI-safe: {reason}"),
                    );
                    break;
                }
            }
        }
        for ty in invalid {
            self.error(Code::E0410, span, format!("`@Export` signature of {declaration} requires exported concrete types, found `{}`", self.type_name(ty)));
        }

        true
    }
}
