//! Native entry points for managed functions. The binder's exact C function
//! type comes from the same LIR as the generated callback bridge.
use super::*;
use scoop_lir::{CReturnType, CType, TargetArchitecture};

type FieldNames<'a> = std::collections::HashMap<scoop_lir::PersistentFieldId, &'a str>;

pub(super) struct ExportNames<'a> {
    pub(super) prefix: &'a str,
    module: &'a Module,
    fields: &'a FieldNames<'a>,
}

fn identifier(name: &str) -> bool {
    !name.is_empty()
        && !name.as_bytes()[0].is_ascii_digit()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl ExportNames<'_> {
    pub(super) fn layout(&self, reference: scoop_lir::CStructRef) -> String {
        let record = &self.module.target.structs[reference.definition()];
        if identifier(&record.name) {
            record.name.clone()
        } else {
            format!("scoop_layout_{}", record.exact_type)
        }
    }

    pub(super) fn field(&self, id: scoop_lir::PersistentFieldId) -> Option<&str> {
        self.fields
            .get(&id)
            .copied()
            .filter(|name| identifier(name))
    }
}

fn convention(module: &Module, name: &str) -> Result<&'static str, CodegenError> {
    let arch = module.target.meta.target_profile.architecture();
    match (arch, name) {
        (_, "cdecl") => Ok(""),
        (TargetArchitecture::X86_64, "ms_abi") => Ok("__attribute__((ms_abi)) "),
        (TargetArchitecture::X86_64, "sysv_abi") => Ok("__attribute__((sysv_abi)) "),
        (TargetArchitecture::Aarch64, "aarch64_vector_pcs") => {
            Ok("__attribute__((aarch64_vector_pcs)) ")
        }
        _ => Err(CodegenError::internal(format!(
            "export calling convention `{name}` is not supported on {arch:?}"
        ))
        .with_code(scoop_source::DiagnosticCode::E1204)),
    }
}

/// Return the C declarations published in the artifact and their native
/// implementation. Register the cookie before releasing the callable.
pub fn render_c_exports<'a>(
    input: &scoop_lir::ConeLirOutput,
    fields: &FieldNames<'_>,
    exports: impl Iterator<Item = (&'a str, &'a str)>,
) -> Result<(String, String), CodegenError> {
    let module = input.module();
    let mut surface = CBridgeTypeSurface::empty();
    let mut bindings = Vec::new();
    for (name, cc) in exports {
        let binder = format!("scoop_bind_{name}");
        let callback = module
            .target
            .extern_functions
            .iter()
            .find_map(|(_, function)| {
                if function.native_symbol == binder
                    && let ExternFunctionKind::C { signature, .. } = &function.kind
                    && let [
                        CType::CodePointer {
                            signature: entry, ..
                        },
                        CType::DataPointer { .. },
                    ] = signature.params.as_slice()
                {
                    Some(entry.as_ref())
                } else {
                    None
                }
            })
            .ok_or_else(|| CodegenError::internal(format!("missing export binding for {name}")))?;
        surface.visit_types(module, &callback.params, &callback.return_type, true)?;
        bindings.push((name, convention(module, cc)?, callback));
    }
    let Some((prefix, ..)) = bindings.first().copied() else {
        return Ok(Default::default());
    };
    let renderer = CTypeRenderer::for_exports(
        surface.function_types(),
        ExportNames {
            prefix,
            module,
            fields,
        },
    );
    let mut header = layout::render_layout(module, &surface, &renderer)?;
    let mut source = String::from("extern void scoop_runtime_callback_bind_export(void *);\n");
    for (name, cc, signature) in bindings {
        let (cookie, args) = signature
            .params
            .split_last()
            .ok_or_else(|| CodegenError::internal("missing export context".into()))?;
        let params = args
            .iter()
            .enumerate()
            .map(|(i, ty)| renderer.declaration(ty, &format!("arg{i}")))
            .collect::<Result<Vec<_>, _>>()?;
        let list = if params.is_empty() {
            "void".into()
        } else {
            params.join(", ")
        };
        let declared =
            renderer.return_declaration(&signature.return_type, &format!("{cc}{name}({list})"))?;
        header.push_str(&format!("{declared};\n"));
        let mut params = params;
        params.push(renderer.declaration(cookie, "cookie")?);
        let entry = renderer.return_declaration(
            &signature.return_type,
            &format!("(*scoop_fn_{name})({})", params.join(", ")),
        )?;
        let call = (0..args.len())
            .map(|i| format!("arg{i}"))
            .chain(std::iter::once(format!("scoop_cookie_{name}")))
            .collect::<Vec<_>>()
            .join(", ");
        let ret = if matches!(signature.return_type, CReturnType::Void) {
            ""
        } else {
            "return "
        };
        source.push_str(&format!(
            r#"
typedef {entry};
static scoop_fn_{name} scoop_entry_{name};
static void *scoop_cookie_{name};

__attribute__((visibility("hidden")))
void scoop_bind_{name}(scoop_fn_{name} entry, void *cookie) {{
    scoop_runtime_callback_bind_export(cookie);
    scoop_cookie_{name} = cookie;
    __atomic_store_n(&scoop_entry_{name}, entry, __ATOMIC_RELEASE);
}}

__attribute__((visibility("default")))
{declared} {{
    scoop_fn_{name} entry = __atomic_load_n(&scoop_entry_{name}, __ATOMIC_ACQUIRE);
    if (!entry) __builtin_trap();
    {ret}entry({call});
}}
"#
        ));
    }
    let body = format!("{header}\n{source}");
    Ok((header, body))
}
