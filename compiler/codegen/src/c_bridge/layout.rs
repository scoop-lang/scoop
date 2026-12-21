use super::render::{CBridgeTypeSurface, CTypeRenderer, c_struct_forward_declarations};
use super::*;

/// Generate the C declarations and static assertions used by the M12 C
/// bridge. Synthetic names intentionally do not expose Scoop source field
/// names; the bridge ABI promises byte layout, not a C-facing typedef API.
pub fn c_layout_assertions(module: &Module) -> Result<String, CodegenError> {
    let surface = CBridgeTypeSurface::for_module(module)?;
    render_c_layout_assertions(module, &surface)
}

pub(super) fn render_c_layout_assertions(
    module: &Module,
    surface: &CBridgeTypeSurface,
) -> Result<String, CodegenError> {
    render_layout(
        module,
        surface,
        &CTypeRenderer::new(surface.function_types()),
    )
}

pub(super) fn render_layout(
    module: &Module,
    surface: &CBridgeTypeSurface,
    renderer: &CTypeRenderer<'_>,
) -> Result<String, CodegenError> {
    fn visit(
        module: &Module,
        reference: scoop_lir::CStructRef,
        visiting: &mut HashSet<usize>,
        visited: &mut HashSet<usize>,
        order: &mut Vec<scoop_lir::CStructRef>,
    ) -> Result<(), CodegenError> {
        let id = reference.definition();
        let raw = arena_index(id);
        if visited.contains(&raw) {
            return Ok(());
        }
        if !visiting.insert(raw) {
            return Err(CodegenError::internal(format!(
                "recursive by-value C layout `{}`",
                module.target.structs[id].name
            )));
        }
        for field in module.target.structs.c(reference).fields {
            if let scoop_lir::CType::Struct(nested) = field.ty {
                visit(module, nested, visiting, visited, order)?;
            }
        }
        visiting.remove(&raw);
        visited.insert(raw);
        order.push(reference);
        Ok(())
    }

    let mut order = Vec::new();
    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    for (reference, _) in module.target.structs.iter_c() {
        if surface.defines_struct(reference) {
            visit(module, reference, &mut visiting, &mut visited, &mut order)?;
        }
    }

    let mut out = target_profile_assertions(module.target.meta.target_profile)?;
    out.push_str(&c_struct_forward_declarations(renderer, module, surface));
    out.push_str(&renderer.function_pointer_typedefs()?);
    for reference in order {
        let view = module.target.structs.c(reference);
        let definition = view.definition;
        let fields = view.fields;
        let name = renderer.layout(reference);
        if renderer.exporting() {
            let key = definition.exact_type;
            out.push_str(&format!(
                "#ifndef SCOOP_LAYOUT_{key}\n#define SCOOP_LAYOUT_{key}\n"
            ));
        }
        out.push_str(&format!(
            "struct __attribute__((packed, aligned({}))) {} {{\n",
            definition.align, name
        ));
        let mut cursor = 0u64;
        let mut padding_index = 0usize;
        for (field_index, field) in fields.iter().enumerate() {
            let padding = field.layout.offset.checked_sub(cursor).ok_or_else(|| {
                CodegenError::internal(format!(
                    "overlapping fields in C layout `{}`",
                    definition.name
                ))
            })?;
            if padding != 0 {
                out.push_str(&format!(
                    "  unsigned char _pad_{}[{}];\n",
                    padding_index, padding
                ));
                padding_index += 1;
            }
            let size = c_field_size(
                &module.target.structs,
                module.target.meta.target_profile,
                &field.ty,
            );
            let field_name = renderer.field(field.identity, field_index);
            let field_declaration = if module.target.meta.target_profile.procedure_abi()
                == scoop_lir::ProcedureAbi::Win64
                && let scoop_lir::CType::Struct(nested) = field.ty
                && module.target.structs[nested.definition()].align > field.layout.access_align
            {
                // MS record layout can force a nested type's alignment through
                // pack. Win64 passes a C aggregate by size, and the bridge
                // copies its storage without accessing individual members.
                format!("unsigned char {field_name}[{size}]")
            } else {
                renderer.declaration(&field.ty, &field_name)?
            };
            out.push_str(&format!("  {field_declaration};\n"));
            cursor = field.layout.offset + size;
        }
        let tail = definition.size.checked_sub(cursor).ok_or_else(|| {
            CodegenError::internal(format!("fields exceed C layout `{}`", definition.name))
        })?;
        if tail != 0 {
            out.push_str(&format!(
                "  unsigned char _pad_{}[{}];\n",
                padding_index, tail
            ));
        }
        out.push_str("};\n");
        out.push_str(&format!(
            "_Static_assert(sizeof({}) == {}, \"{} size\");\n",
            name, definition.size, name
        ));
        out.push_str(&format!(
            "_Static_assert(_Alignof({}) == {}, \"{} alignment\");\n",
            name, definition.align, name
        ));
        for (field_index, field) in fields.iter().enumerate() {
            out.push_str(&format!(
                "_Static_assert(offsetof({}, {}) == {}, \"{} field {} offset\");\n",
                name,
                renderer.field(field.identity, field_index),
                field.layout.offset,
                name,
                field_index
            ));
        }
        if renderer.exporting() {
            out.push_str("#endif\n");
        }
        out.push('\n');
    }
    Ok(out)
}

fn target_profile_assertions(profile: scoop_lir::LirTargetProfile) -> Result<String, CodegenError> {
    let data_pointer = profile.data_pointer();
    let code_pointer = profile.code_pointer();
    if data_pointer.null_encoding() != scoop_lir::PointerNullEncoding::AllZeroBits
        || code_pointer.null_encoding() != scoop_lir::PointerNullEncoding::AllZeroBits
    {
        return Err(CodegenError::internal(format!(
            "target profile `{}` has no qualified C pointer representation",
            profile.id().canonical_name(),
        )));
    }

    let data_layout = data_pointer.layout();
    let code_layout = code_pointer.layout();
    Ok(format!(
        "#include <limits.h>\n#include <stddef.h>\n#include <stdint.h>\n\n\
typedef void (*scoop_target_function_pointer)(void);\n\
_Static_assert(CHAR_BIT == 8, \"Scoop requires 8-bit bytes\");\n\
_Static_assert(UINTPTR_MAX == UINT{data_bits}_MAX, \"Scoop uintptr_t value width\");\n\
_Static_assert(sizeof(uintptr_t) == {data_size}, \"Scoop uintptr_t size\");\n\
_Static_assert(_Alignof(uintptr_t) == {data_align}, \"Scoop uintptr_t alignment\");\n\
_Static_assert(sizeof(void *) == {data_size}, \"Scoop data pointer size\");\n\
_Static_assert(_Alignof(void *) == {data_align}, \"Scoop data pointer alignment\");\n\
_Static_assert(sizeof(scoop_target_function_pointer) == {code_size}, \"Scoop function pointer size\");\n\
_Static_assert(_Alignof(scoop_target_function_pointer) == {code_align}, \"Scoop function pointer alignment\");\n\n",
        data_bits = data_layout.size_bytes() * u64::from(u8::BITS),
        data_size = data_layout.size_bytes(),
        data_align = data_layout.alignment_bytes(),
        code_size = code_layout.size_bytes(),
        code_align = code_layout.alignment_bytes(),
    ))
}

#[test]
fn ilp32_bridges_require_a_32_bit_uintptr() {
    for profile in [
        scoop_target_data::LINUX_ARMV7_GNU,
        scoop_target_data::LINUX_ARMV7_MUSL,
        scoop_target_data::WASM32_WASIP1,
        scoop_target_data::WASM32_WASIP2,
        scoop_target_data::WASM32_WASIP3,
    ] {
        let source = target_profile_assertions(profile).expect("ILP32 C layout");
        assert!(source.contains("_Static_assert(UINTPTR_MAX == UINT32_MAX"));
        assert!(source.contains("_Static_assert(sizeof(uintptr_t) == 4"));
    }
}
