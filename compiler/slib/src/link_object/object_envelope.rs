//! Native format facts shared by builtin object consumers.

use std::num::NonZeroU32;

use scoop_identity::TargetProfileId;

use super::MachORelocationShapeV1;

mod macho;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectRelocationTargetV1 {
    SymbolTableIndex(u32),
    SectionOrdinal(NonZeroU32),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectEnvelopeFormatV1 {
    target: TargetProfileId,
    object_target: scoop_lir::ObjectTargetProfileV1,
}

impl ObjectEnvelopeFormatV1 {
    pub(super) const fn new(
        target: TargetProfileId,
        object_target: scoop_lir::ObjectTargetProfileV1,
    ) -> Self {
        Self {
            target,
            object_target,
        }
    }

    pub const fn target(&self) -> TargetProfileId {
        self.target
    }

    pub const fn object_target(&self) -> scoop_lir::ObjectTargetProfileV1 {
        self.object_target
    }

    pub const fn machine(&self) -> scoop_lir::ObjectMachineV1 {
        self.object_target().machine()
    }

    pub const fn header_abi(&self) -> scoop_lir::ObjectHeaderAbiV1 {
        self.object_target().header_abi()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidatedObjectEnvelopeV1 {
    pub(super) byte_length: u64,
    pub(super) format: ObjectEnvelopeFormatV1,
    pub(super) sections: Vec<ObservedObjectSectionV1>,
    pub(super) symbols: Vec<ObservedObjectSymbolV1>,
    pub(super) relocations: Vec<ObservedObjectRelocationV1>,
}

impl ValidatedObjectEnvelopeV1 {
    pub const fn byte_length(&self) -> u64 {
        self.byte_length
    }
    pub const fn format(&self) -> &ObjectEnvelopeFormatV1 {
        &self.format
    }
    pub const fn target(&self) -> TargetProfileId {
        self.format.target()
    }
    pub fn sections(&self) -> &[ObservedObjectSectionV1] {
        &self.sections
    }
    pub fn symbols(&self) -> &[ObservedObjectSymbolV1] {
        &self.symbols
    }
    pub fn relocations(&self) -> &[ObservedObjectRelocationV1] {
        &self.relocations
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectSectionFlagsV1 {
    MachO(u32),
    Wasm,
    Elf {
        section_type: u32,
        flags: u64,
        entry_size: u64,
    },
    Coff {
        characteristics: u32,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObservedObjectSectionV1 {
    pub(super) segment_name: Vec<u8>,
    pub(super) section_name: Vec<u8>,
    pub(super) virtual_address: u64,
    pub(super) file_offset: Option<u64>,
    pub(super) flags: ObjectSectionFlagsV1,
    pub(super) byte_size: u64,
    pub(super) alignment_power: u32,
}

impl ObservedObjectSectionV1 {
    pub fn segment_name(&self) -> &[u8] {
        &self.segment_name
    }
    pub fn section_name(&self) -> &[u8] {
        &self.section_name
    }
    pub const fn flags(&self) -> ObjectSectionFlagsV1 {
        self.flags
    }
    pub const fn virtual_address(&self) -> u64 {
        self.virtual_address
    }
    pub(crate) const fn file_offset(&self) -> Option<u64> {
        self.file_offset
    }
    pub const fn byte_size(&self) -> u64 {
        self.byte_size
    }
    pub const fn alignment_power(&self) -> u32 {
        self.alignment_power
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectSymbolKindV1 {
    LocalSectionDefinition,
    ExternalStrongDefinition,
    ExternalWeakDefinition,
    ExternalUndefined,
    SectionBase,
    FileMetadata,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectSymbolAttributesV1 {
    MachO {
        no_dead_strip: bool,
        private_external: bool,
    },
    Wasm {
        size: u64,
        hidden: bool,
        weak: bool,
    },
    Elf {
        size: u64,
        info: u8,
        other: u8,
    },
    Coff {
        storage_class: u8,
        symbol_type: u16,
        auxiliary: CoffSymbolAuxiliaryV1,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoffSymbolAuxiliaryV1 {
    None,
    Section {
        selection: u8,
        associative_section: Option<NonZeroU32>,
    },
    WeakExternal {
        default_symbol: u32,
        search: u32,
    },
    /// Occupied COFF symbol-table slot, never a relocation target.
    AuxiliaryRecord,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObservedObjectSymbolV1 {
    pub(super) table_index: u32,
    pub(super) name: std::sync::Arc<[u8]>,
    pub(super) kind: ObjectSymbolKindV1,
    pub(super) section_ordinal: Option<NonZeroU32>,
    pub(super) value: u64,
    pub(super) attributes: ObjectSymbolAttributesV1,
}

impl ObservedObjectSymbolV1 {
    pub const fn table_index(&self) -> u32 {
        self.table_index
    }
    pub fn name(&self) -> &[u8] {
        &self.name
    }
    pub(super) const fn shared_name(&self) -> &std::sync::Arc<[u8]> {
        &self.name
    }
    pub const fn kind(&self) -> ObjectSymbolKindV1 {
        self.kind
    }
    pub const fn section_ordinal(&self) -> Option<NonZeroU32> {
        self.section_ordinal
    }
    pub const fn value(&self) -> u64 {
        self.value
    }
    pub const fn attributes(&self) -> ObjectSymbolAttributesV1 {
        self.attributes
    }
    pub const fn no_dead_strip(&self) -> bool {
        matches!(
            self.attributes,
            ObjectSymbolAttributesV1::MachO {
                no_dead_strip: true,
                ..
            }
        )
    }
    pub const fn private_external(&self) -> bool {
        match self.attributes {
            ObjectSymbolAttributesV1::MachO {
                private_external, ..
            } => private_external,
            ObjectSymbolAttributesV1::Elf { other, .. } => other & 3 == object::elf::STV_HIDDEN,
            ObjectSymbolAttributesV1::Wasm { hidden, .. } => hidden,
            ObjectSymbolAttributesV1::Coff { .. } => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectRelocationShapeV1 {
    MachO {
        machine: scoop_lir::ObjectMachineV1,
        shape: MachORelocationShapeV1,
    },
    SymbolWithAddend {
        machine: scoop_lir::ObjectMachineV1,
        kind: u32,
        target_symbol: u32,
        addend: i64,
        storage_width: u8,
    },
    Coff {
        machine: scoop_lir::ObjectMachineV1,
        kind: u16,
        target_symbol: u32,
        storage_width: u8,
    },
}

impl ObjectRelocationShapeV1 {
    pub const fn width_bytes(self) -> u8 {
        match self {
            Self::MachO { shape, .. } => shape.width_bytes(),
            Self::SymbolWithAddend { storage_width, .. } | Self::Coff { storage_width, .. } => {
                storage_width
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObservedObjectRelocationV1 {
    pub(super) containing_section_ordinal: NonZeroU32,
    pub(super) offset: u64,
    pub(super) encoded_value: u64,
    pub(super) shape: ObjectRelocationShapeV1,
}

impl ObservedObjectRelocationV1 {
    pub const fn containing_section_ordinal(&self) -> NonZeroU32 {
        self.containing_section_ordinal
    }
    pub const fn offset(&self) -> u64 {
        self.offset
    }
    pub const fn encoded_value(&self) -> u64 {
        self.encoded_value
    }
    pub const fn shape(&self) -> ObjectRelocationShapeV1 {
        self.shape
    }
}
