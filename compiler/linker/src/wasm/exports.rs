//! Read only the sections needed to match the actual C exports to GC imports.
use super::*;
use scoop_lir::wasm::{Component, MemberType};
use wasmparser::{ExternalKind, Parser, Payload, TypeRef, ValType};

fn scalar(ty: &MemberType) -> Result<ValType, LinkError> {
    Ok(match ty {
        Component::I32 => ValType::I32,
        Component::I64 => ValType::I64,
        Component::F32 => ValType::F32,
        Component::F64 => ValType::F64,
        Component::Ref(_) => {
            return Err(error(
                DiagnosticCode::E2306,
                "managed reference in C signature",
            ));
        }
    })
}

pub(super) fn check(bytes: &[u8], expected: &Imports) -> Result<(), LinkError> {
    let malformed = |e| error(DiagnosticCode::E2306, e);
    let mut types = vec![];
    let mut functions = vec![];
    let mut exports = std::collections::BTreeMap::new();
    for item in Parser::new(0).parse_all(bytes) {
        match item.map_err(malformed)? {
            Payload::TypeSection(reader) => {
                for ty in reader.into_iter_err_on_gc_types() {
                    types.push(ty.map_err(malformed)?);
                }
            }
            Payload::ImportSection(reader) => {
                for import in reader.into_imports() {
                    if let TypeRef::Func(ty) | TypeRef::FuncExact(ty) =
                        import.map_err(malformed)?.ty
                    {
                        functions.push(ty);
                    }
                }
            }
            Payload::FunctionSection(reader) => {
                for ty in reader {
                    functions.push(ty.map_err(malformed)?);
                }
            }
            Payload::ExportSection(reader) => {
                for export in reader {
                    let entry = export.map_err(malformed)?;
                    if entry.kind == ExternalKind::Func {
                        exports.insert(entry.name, entry.index);
                    }
                }
                break;
            }
            _ => {}
        }
    }
    for (name, abi) in expected {
        let actual = exports
            .get(name.as_str())
            .and_then(|&i| functions.get(i as usize))
            .and_then(|&i| types.get(i as usize))
            .ok_or_else(|| {
                error(
                    DiagnosticCode::E2306,
                    format!("missing C function export {name} expected {abi:?}"),
                )
            })?;
        let params = abi
            .parameters
            .iter()
            .flat_map(|v| &v.components)
            .map(scalar)
            .collect::<Result<Vec<_>, _>>()?;
        let results = abi
            .result
            .components
            .iter()
            .map(scalar)
            .collect::<Result<Vec<_>, _>>()?;
        if actual.params() != params || actual.results() != results {
            return Err(error(
                DiagnosticCode::E2306,
                format!(
                    "C function export {name} has type {actual}, expected {params:?} -> {results:?}"
                ),
            ));
        }
    }
    Ok(())
}
