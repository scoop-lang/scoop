//! Normalize emitted ELF aliases without changing their owning storage.

use object::{ObjectSymbol, SectionIndex};

use super::*;
use crate::elf_object::ElfObject;

pub(super) fn materialize(
    bytes: &mut Vec<u8>,
    object_target: scoop_lir::ObjectTargetProfileV1,
    surface: &ObjectSymbolSurfaceV1,
    definitions: &[scoop_lir::ObjectDefinitionPlanId],
) -> Result<(), CodegenError> {
    let mut output = ElfObject::read(bytes, object_target)?;
    for definition in definitions {
        let plan = surface.plan(*definition).ok_or_else(|| {
            CodegenError::internal(format!("missing ELF atom definition {definition}"))
                .with_code(scoop_source::DiagnosticCode::ICE2302)
        })?;
        for boundary in plan.atom_boundaries() {
            existing_pair(&mut output, *boundary)?;
        }
    }
    output.relocatable_metadata()?;
    *bytes = output.finish()?;
    Ok(())
}

pub(crate) fn existing_pair(
    output: &mut ElfObject<'_>,
    boundary: AtomBoundarySymbolsV1,
) -> Result<SectionIndex, CodegenError> {
    let start_name = boundary.start().symbol();
    let end_name = boundary.end().symbol();
    let start = output.original_symbol(start_name.as_str()).ok_or_else(|| {
        CodegenError::internal(format!("missing ELF atom start `{start_name}`"))
            .with_code(scoop_source::DiagnosticCode::ICE2302)
    })?;
    let section = start.section_index().ok_or_else(|| {
        CodegenError::internal(format!("ELF atom `{start_name}` has no section"))
            .with_code(scoop_source::DiagnosticCode::ICE2302)
    })?;
    output.existing_boundary(start_name.as_str(), boundary.start().linkage(), false)?;
    output.existing_boundary(end_name.as_str(), boundary.end().linkage(), true)?;
    Ok(section)
}

// ARM already has sized function symbols and REL relocations. Only aliases of
// data atoms need their binding, visibility and end-marker size normalized.
pub(super) fn materialize32(
    bytes: &mut [u8],
    surface: &ObjectSymbolSurfaceV1,
    definitions: &[scoop_lir::ObjectDefinitionPlanId],
) -> Result<(), CodegenError> {
    use crate::elf_object::{binding, boundary_info, error};
    use object::{LittleEndian, Object, ObjectSection, elf};
    let input = object::read::elf::ElfFile32::<LittleEndian>::parse(&*bytes).map_err(error)?;
    let symtab = input
        .section_by_name(".symtab")
        .and_then(|section| section.file_range())
        .ok_or_else(|| error("missing ELF32 symbol table"))?;
    let mut changes = Vec::new();
    for id in definitions {
        let plan = surface
            .plan(*id)
            .ok_or_else(|| error("missing ELF32 data plan"))?;
        for boundary in plan.atom_boundaries() {
            for (request, end) in [(boundary.start(), false), (boundary.end(), true)] {
                let name = request.symbol();
                let symbol = input
                    .symbol_by_name(name.as_str())
                    .ok_or_else(|| error(format!("missing ELF32 boundary {name}")))?;
                let offset =
                    symtab.0 as usize + symbol.index().0 * size_of::<elf::Sym32<LittleEndian>>();
                changes.push((offset, binding(request.linkage())?, end));
            }
        }
    }
    for (offset, binding, end) in changes {
        let entry = bytes
            .get_mut(offset..offset + 16)
            .ok_or_else(|| error("invalid ELF32 symbol index"))?;
        entry[12] = boundary_info(binding, entry[12]);
        entry[13] = (entry[13] & !3) | elf::STV_HIDDEN;
        if end {
            entry[8..12].fill(0);
        }
    }
    Ok(())
}
