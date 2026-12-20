//! Metadata pointer semantics without losing the native relocation form.

use super::{
    VerifiedMachORelocationFormV1 as MachForm, VerifiedMachORelocationShapeV1 as MachShape,
    VerifiedObjectRelocationFormV1 as Form, VerifiedObjectRelocationShapeV1 as Shape,
};
use crate::link_object::{coff::CoffRelocationKind, elf::ElfRelocationKind};

impl Form {
    pub fn is_absolute_pointer(self) -> bool {
        match self {
            Self::MachO {
                form: MachForm::Unsigned64,
                ..
            } => true,
            Self::Coff {
                machine,
                kind,
                storage_width,
            } => matches!(
                CoffRelocationKind::classify(machine, kind, storage_width),
                Some(CoffRelocationKind::Absolute64)
            ),
            Self::SymbolWithAddend {
                machine: scoop_lir::ObjectMachineV1::Wasm32,
                kind,
                storage_width: 4,
                ..
            } => {
                kind == wasmparser::RelocationType::MemoryAddrI32 as u32
                    || kind == wasmparser::RelocationType::TableIndexI32 as u32
            }
            Self::SymbolWithAddend {
                machine,
                kind,
                storage_width,
                ..
            } => matches!(
                ElfRelocationKind::classify(machine, kind, storage_width),
                Some(ElfRelocationKind::Absolute64 | ElfRelocationKind::Absolute32)
            ),
            _ => false,
        }
    }

    /// The ELF and Wasm readers normalize addends. COFF and Mach-O use the field.
    pub fn absolute_pointer_addend(self, encoded_field: u64) -> Option<i128> {
        if !self.is_absolute_pointer() {
            return None;
        }
        Some(match self {
            Self::MachO { .. } => i128::from(encoded_field),
            Self::Coff { .. } => i128::from(encoded_field as i64),
            Self::SymbolWithAddend { addend, .. } => i128::from(addend),
        })
    }

    pub fn absolute_pointer_address(self, encoded_field: u64, base: u64) -> Option<u64> {
        u64::try_from(i128::from(base) + self.absolute_pointer_addend(encoded_field)?).ok()
    }
}

impl Shape {
    /// Resolve an absolute pointer within this object, in section coordinates.
    pub fn absolute_pointer_local_address(
        &self,
        encoded_field: u64,
    ) -> Option<(std::num::NonZeroU32, u64)> {
        use super::VerifiedRelocationTargetV1 as Target;
        let (section, base) = match self.absolute_pointer_target()? {
            Target::LocalDefinition {
                section_ordinal,
                value,
                ..
            } => (*section_ordinal, *value),
            Target::SectionBase {
                section_ordinal, ..
            } => (*section_ordinal, 0),
            _ => return None,
        };
        Some((
            section,
            self.form().absolute_pointer_address(encoded_field, base)?,
        ))
    }

    pub fn absolute_pointer_target(&self) -> Option<&super::VerifiedRelocationTargetV1> {
        match self {
            Self::MachO {
                shape: MachShape::Unsigned64 { target },
                ..
            } => Some(target),
            Self::Coff { target, .. } | Self::SymbolWithAddend { target, .. }
                if self.form().is_absolute_pointer() =>
            {
                Some(target)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coff_absolute_pointers_use_signed_in_place_addends() {
        let absolute = Form::Coff {
            machine: scoop_lir::ObjectMachineV1::X86_64,
            kind: object::pe::IMAGE_REL_AMD64_ADDR64,
            storage_width: 8,
        };
        assert!(absolute.is_absolute_pointer());
        assert_eq!(absolute.absolute_pointer_address(17, 24), Some(41));
        assert_eq!(
            absolute.absolute_pointer_address(-17i64 as u64, 24),
            Some(7)
        );
        assert_eq!(absolute.absolute_pointer_address(-17i64 as u64, 0), None);
        assert_eq!(
            object::pe::IMAGE_REL_ARM64_ADDR32,
            object::pe::IMAGE_REL_AMD64_ADDR64,
        );
        assert!(
            !Form::Coff {
                machine: scoop_lir::ObjectMachineV1::Aarch64,
                kind: object::pe::IMAGE_REL_ARM64_ADDR32,
                storage_width: 8,
            }
            .is_absolute_pointer()
        );
        assert!(
            !Form::Coff {
                machine: scoop_lir::ObjectMachineV1::X86_64,
                kind: object::pe::IMAGE_REL_AMD64_ADDR32NB,
                storage_width: 4
            }
            .is_absolute_pointer()
        );
    }

    #[test]
    fn rela_signed_addends_are_separate_from_the_relocation_field() {
        let absolute = |addend| Form::SymbolWithAddend {
            machine: scoop_lir::ObjectMachineV1::X86_64,
            kind: object::elf::R_X86_64_64,
            addend,
            storage_width: 8,
        };
        assert_eq!(absolute(-8).absolute_pointer_address(0, 24), Some(16));
        assert_eq!(absolute(17).absolute_pointer_address(0, 24), Some(41));
        assert_eq!(absolute(0).absolute_pointer_addend(17), Some(0));
        assert_eq!(absolute(-8).absolute_pointer_address(0, 0), None);
        assert_eq!(absolute(1).absolute_pointer_address(0, u64::MAX), None);
        let macho = Form::MachO {
            machine: scoop_lir::ObjectMachineV1::Aarch64,
            form: MachForm::Unsigned64,
        };
        assert_eq!(macho.absolute_pointer_address(17, 24), Some(41));
        assert_eq!(macho.absolute_pointer_address(0, u64::MAX), Some(u64::MAX));
        for kind in [
            object::elf::R_X86_64_PC64,
            object::elf::R_X86_64_GOT64,
            object::elf::R_X86_64_TPOFF64,
        ] {
            assert!(
                !Form::SymbolWithAddend {
                    machine: scoop_lir::ObjectMachineV1::X86_64,
                    kind,
                    addend: 0,
                    storage_width: 8
                }
                .is_absolute_pointer()
            );
        }
    }

    #[test]
    fn elf_absolute_pointer_kinds_require_their_machine() {
        let shape = Shape::SymbolWithAddend {
            machine: scoop_lir::ObjectMachineV1::Aarch64,
            kind: object::elf::R_X86_64_64,
            addend: 0,
            storage_width: 8,
            target: super::super::VerifiedRelocationTargetV1::ExternalUndefined {
                table_index: 1,
                name: b"external".as_slice().into(),
            },
        };
        assert!(!shape.form().is_absolute_pointer());
        assert_eq!(shape.form().absolute_pointer_addend(0), None);
        assert_eq!(shape.absolute_pointer_target(), None);
    }
}
