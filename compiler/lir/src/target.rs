//! Complete target layout data consumed while turning MIR values into physical LIR.
//!
//! Source integer identity remains target-independent. These scalar entries
//! describe backend storage only, including widths that source integers will
//! select once their semantic kind has already been fixed by an earlier
//! stage. The explicit profile also keeps data- and code-pointer qualification
//! separate even though the current target gives them the same layout.

use crate::{IntegerKind, PointerKind};

mod contract;
pub use contract::{
    ByteOrder, CAbiLoweringProfile, NativeSymbolNormalization, ScoopAbiClassifier,
    TargetProfileContract, TargetProfileFingerprint,
};

pub use scoop_identity::TargetProfileId;

/// LLVM scalar storage classes needed by LIR layout.
///
/// Signedness is deliberately absent: it affects operations and native ABI
/// classification, not the physical size or natural alignment of an LLVM
/// integer scalar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BackendScalarKind {
    I1,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
}

/// Coarse physical shape consumed by Scoop ABI planning.
///
/// Zero-sized values are classified before this point. Interface values carry
/// an object and immutable metadata; ordinary aggregates retain their layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScoopAbiValueShape {
    Scalar,
    Aggregate,
    Interface,
}

/// Passing convention selected for one non-zero-sized Scoop ABI value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScoopAbiPassing {
    Direct,
    DirectParts,
    Indirect,
}

/// Exact byte size and natural byte alignment of one backend scalar.
///
/// Construction checks the local nonzero size and alignment requirements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScalarLayout {
    size_bytes: u8,
    alignment_bytes: u8,
}

impl ScalarLayout {
    pub const fn new(size_bytes: u8, alignment_bytes: u8) -> Self {
        assert!(
            size_bytes > 0 && alignment_bytes.is_power_of_two(),
            "scalar layout requires nonzero size and power-of-two alignment"
        );
        Self {
            size_bytes,
            alignment_bytes,
        }
    }

    pub const fn size_bytes(self) -> u64 {
        self.size_bytes as u64
    }

    pub const fn alignment_bytes(self) -> u64 {
        self.alignment_bytes as u64
    }
}

/// Object representation used by the null value of a qualified pointer
/// family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerNullEncoding {
    AllZeroBits,
}

pub use scoop_identity::InternalPointerCarrier;

/// Complete representation qualification for one pointer family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PointerRepresentation {
    layout: ScalarLayout,
    null_encoding: PointerNullEncoding,
    carrier: InternalPointerCarrier,
}

impl PointerRepresentation {
    pub const fn new(
        layout: ScalarLayout,
        null_encoding: PointerNullEncoding,
        carrier: InternalPointerCarrier,
    ) -> Self {
        assert!(
            layout.size_bytes() == carrier.byte_size(),
            "pointer carrier width mismatch"
        );
        Self {
            layout,
            null_encoding,
            carrier,
        }
    }

    pub const fn layout(self) -> ScalarLayout {
        self.layout
    }

    pub const fn null_encoding(self) -> PointerNullEncoding {
        self.null_encoding
    }

    pub const fn carrier(self) -> InternalPointerCarrier {
        self.carrier
    }
}

/// The scalar table and the two address domains suffice to lay out byte storage.
/// A managed reference has no byte layout on engine-managed heaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TargetDataLayout {
    pub byte_order: ByteOrder,
    pub scalar_layouts: [ScalarLayout; 7],
    pub data_pointer: PointerRepresentation,
    pub code_pointer: PointerRepresentation,
}

impl TargetDataLayout {
    pub fn value_scalar(&self, ty: &crate::LirType) -> Option<ScalarLayout> {
        let kind = match ty {
            crate::LirType::I1 => crate::BackendScalarKind::I1,
            crate::LirType::I8 => crate::BackendScalarKind::I8,
            crate::LirType::I16 => crate::BackendScalarKind::I16,
            crate::LirType::I32 => crate::BackendScalarKind::I32,
            crate::LirType::F32 => crate::BackendScalarKind::F32,
            crate::LirType::F64 => crate::BackendScalarKind::F64,
            crate::LirType::I64 => crate::BackendScalarKind::I64,
            _ => return None,
        };
        Some(self.scalar_layout(kind))
    }

    pub const fn scalar_layout(&self, kind: BackendScalarKind) -> ScalarLayout {
        self.scalar_layouts[match kind {
            BackendScalarKind::I1 => 0,
            BackendScalarKind::I8 => 1,
            BackendScalarKind::I16 => 2,
            BackendScalarKind::I32 => 3,
            BackendScalarKind::I64 => 4,
            BackendScalarKind::F32 => 5,
            BackendScalarKind::F64 => 6,
        }]
    }

    pub const fn maximum_byte_extent(&self) -> u64 {
        match self.data_pointer.carrier() {
            InternalPointerCarrier::BitPreservingU32 => u32::MAX as u64,
            InternalPointerCarrier::BitPreservingU64 => u64::MAX,
        }
    }
}

/// Immutable LIR-facing projection of a complete target/backend profile.
///
/// The driver selects a complete description supplied by codegen target data.
/// This crate does not register or select concrete target implementations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LirTargetProfile {
    id: &'static TargetProfileId,
    description: &'static TargetLayoutDescription,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeObjectFormat {
    MachO64,
    Elf64,
    Coff64,
    Elf32,
    Wasm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub enum ObjectMachineV1 {
    Aarch64,
    X86_64,
    Arm,
    Wasm32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectHeaderAbiV1 {
    MachO64,
    ElfFlagsZero,
    CoffAmd64,
    ArmEabi5,
    WasmLinkingV2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectRelocationProfileV1 {
    MachOAarch64,
    MachOX86_64,
    ElfX86_64Rela,
    ElfAarch64Rela,
    CoffAmd64,
    ElfArmRel,
    Wasm,
}

/// Object-file unwind record forms emitted and consumed for an object target.
///
/// Machine-specific relocation rules are selected by the object target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectUnwindImageV1 {
    MachOAarch64CompactUnwindAndEhFrame,
    MachOX86_64CompactUnwindAndEhFrame,
    ElfEhFrame,
    CoffAmd64PdataXdata,
    Explicit,
}

impl ObjectUnwindImageV1 {
    pub const fn supports_exception_model(self, model: TargetExceptionModelV1) -> bool {
        matches!(
            (self, model),
            (Self::Explicit, TargetExceptionModelV1::Explicit)
                | (
                    Self::MachOAarch64CompactUnwindAndEhFrame
                        | Self::MachOX86_64CompactUnwindAndEhFrame
                        | Self::ElfEhFrame,
                    TargetExceptionModelV1::ItaniumDwarf
                )
                | (
                    Self::CoffAmd64PdataXdata,
                    TargetExceptionModelV1::ItaniumWindowsSeh
                )
        )
    }
}

/// A closed, complete object-file contract implemented by the current
/// readers and writers. This is object semantics, not an OS target registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectTargetProfileV1 {
    MachOAarch64,
    MachOX86_64,
    ElfX86_64,
    ElfAarch64,
    CoffAmd64,
    ElfArm,
    Wasm32,
}

impl ObjectTargetProfileV1 {
    pub const fn format(self) -> NativeObjectFormat {
        match self {
            Self::MachOAarch64 | Self::MachOX86_64 => NativeObjectFormat::MachO64,
            Self::ElfX86_64 | Self::ElfAarch64 => NativeObjectFormat::Elf64,
            Self::ElfArm => NativeObjectFormat::Elf32,
            Self::Wasm32 => NativeObjectFormat::Wasm,
            Self::CoffAmd64 => NativeObjectFormat::Coff64,
        }
    }

    pub const fn machine(self) -> ObjectMachineV1 {
        match self {
            Self::ElfArm => ObjectMachineV1::Arm,
            Self::Wasm32 => ObjectMachineV1::Wasm32,
            Self::MachOAarch64 | Self::ElfAarch64 => ObjectMachineV1::Aarch64,
            Self::MachOX86_64 | Self::ElfX86_64 | Self::CoffAmd64 => ObjectMachineV1::X86_64,
        }
    }

    pub const fn header_abi(self) -> ObjectHeaderAbiV1 {
        match self {
            Self::MachOAarch64 | Self::MachOX86_64 => ObjectHeaderAbiV1::MachO64,
            Self::ElfX86_64 | Self::ElfAarch64 => ObjectHeaderAbiV1::ElfFlagsZero,
            Self::ElfArm => ObjectHeaderAbiV1::ArmEabi5,
            Self::Wasm32 => ObjectHeaderAbiV1::WasmLinkingV2,
            Self::CoffAmd64 => ObjectHeaderAbiV1::CoffAmd64,
        }
    }

    pub const fn relocation_profile(self) -> ObjectRelocationProfileV1 {
        match self {
            Self::MachOAarch64 => ObjectRelocationProfileV1::MachOAarch64,
            Self::MachOX86_64 => ObjectRelocationProfileV1::MachOX86_64,
            Self::ElfX86_64 => ObjectRelocationProfileV1::ElfX86_64Rela,
            Self::ElfAarch64 => ObjectRelocationProfileV1::ElfAarch64Rela,
            Self::ElfArm => ObjectRelocationProfileV1::ElfArmRel,
            Self::Wasm32 => ObjectRelocationProfileV1::Wasm,
            Self::CoffAmd64 => ObjectRelocationProfileV1::CoffAmd64,
        }
    }

    pub const fn unwind_image(self) -> ObjectUnwindImageV1 {
        match self {
            Self::MachOAarch64 => ObjectUnwindImageV1::MachOAarch64CompactUnwindAndEhFrame,
            Self::MachOX86_64 => ObjectUnwindImageV1::MachOX86_64CompactUnwindAndEhFrame,
            Self::ElfX86_64 | Self::ElfAarch64 => ObjectUnwindImageV1::ElfEhFrame,
            Self::ElfArm | Self::Wasm32 => ObjectUnwindImageV1::Explicit,
            Self::CoffAmd64 => ObjectUnwindImageV1::CoffAmd64PdataXdata,
        }
    }

    /// LLVM emits a separate `DW.ref` constant for the callable's personality.
    pub const fn uses_indirect_elf_personality(self) -> bool {
        matches!(self, Self::ElfX86_64 | Self::ElfAarch64)
    }

    pub const fn symbol_normalization(self) -> NativeSymbolNormalization {
        match self {
            Self::MachOAarch64 | Self::MachOX86_64 => {
                NativeSymbolNormalization::MachOExternalUnderscore
            }
            Self::ElfX86_64 | Self::ElfAarch64 => NativeSymbolNormalization::ElfIdentity,
            Self::ElfArm => NativeSymbolNormalization::ElfIdentity,
            Self::Wasm32 => NativeSymbolNormalization::WasmIdentity,
            Self::CoffAmd64 => NativeSymbolNormalization::CoffIdentity,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TargetArchitecture {
    Aarch64,
    X86_64,
    Armv7,
    Wasm32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProcedureAbi {
    DarwinAarch64,
    Aapcs64,
    SysvAmd64,
    Win64,
    Aapcs32Vfp,
    WasmBasic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TargetExceptionModelV1 {
    ItaniumDwarf,
    ItaniumWindowsSeh,
    Explicit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TargetLayoutDescription {
    pub canonical_triple: &'static str,
    pub llvm_data_layout: &'static str,
    pub object_target: ObjectTargetProfileV1,
    pub architecture: TargetArchitecture,
    pub procedure_abi: ProcedureAbi,
    pub scoop_abi_classifier: ScoopAbiClassifier,
    pub exception_model: TargetExceptionModelV1,
    pub data_layout: TargetDataLayout,
    pub managed_pointer: ScalarLayout,
    pub metadata_pointer: ScalarLayout,
    pub stack_alignment: u64,
    pub maximum_managed_alignment: u64,
    pub maximum_managed_object_size: u64,
}

impl NativeObjectFormat {
    pub const fn is_elf(self) -> bool {
        matches!(self, Self::Elf32 | Self::Elf64)
    }

    pub fn wire_id(self) -> scoop_identity::ObjectFormatId {
        match self {
            Self::MachO64 => scoop_identity::ObjectFormatId::macho_relocatable(),
            Self::Wasm => scoop_identity::ObjectFormatId::wasm_relocatable(),
            Self::Elf32 | Self::Elf64 => scoop_identity::ObjectFormatId::elf_relocatable(),
            Self::Coff64 => scoop_identity::ObjectFormatId::coff_relocatable(),
        }
    }
}

impl LirTargetProfile {
    pub const fn new(
        id: &'static TargetProfileId,
        description: &'static TargetLayoutDescription,
    ) -> Self {
        Self { id, description }
    }
    pub const fn id(self) -> TargetProfileId {
        *self.id
    }
    pub const fn description(self) -> &'static TargetLayoutDescription {
        self.description
    }
    pub const fn native_object_format(self) -> NativeObjectFormat {
        self.description.object_target.format()
    }
    pub const fn object_target(self) -> ObjectTargetProfileV1 {
        self.description.object_target
    }
    pub const fn architecture(self) -> TargetArchitecture {
        self.description.architecture
    }
    pub const fn procedure_abi(self) -> ProcedureAbi {
        self.description.procedure_abi
    }
    pub const fn exception_model(self) -> TargetExceptionModelV1 {
        self.description.exception_model
    }
    pub fn wire_id(self) -> scoop_identity::TargetProfileWireId {
        scoop_identity::TargetProfileWireId::new(*self.id)
    }
    pub const fn contract(self) -> TargetProfileContract {
        TargetProfileContract::new(self)
    }
    pub fn fingerprint(self) -> Result<TargetProfileFingerprint, scoop_wire::HashError> {
        TargetProfileFingerprint::from_profile(self)
    }
    pub const fn canonical_llvm_data_layout(self) -> &'static str {
        self.description.llvm_data_layout
    }
    pub const fn data_layout(self) -> &'static TargetDataLayout {
        &self.description.data_layout
    }
    pub const fn scalar_layout(self, kind: BackendScalarKind) -> ScalarLayout {
        self.data_layout().scalar_layout(kind)
    }
    pub const fn float_layout(self, kind: crate::FloatKind) -> ScalarLayout {
        self.scalar_layout(match kind {
            crate::FloatKind::F32 => BackendScalarKind::F32,
            crate::FloatKind::F64 => BackendScalarKind::F64,
        })
    }
    pub const fn integer_layout(self, kind: IntegerKind) -> ScalarLayout {
        self.scalar_layout(kind.width().backend_scalar_kind())
    }
    pub const fn array_length_layout(self) -> ScalarLayout {
        self.scalar_layout(BackendScalarKind::I64)
    }

    pub const fn managed_pointer_layout(self) -> ScalarLayout {
        self.description.managed_pointer
    }
    pub const fn data_pointer(self) -> PointerRepresentation {
        self.data_layout().data_pointer
    }
    pub const fn code_pointer(self) -> PointerRepresentation {
        self.data_layout().code_pointer
    }
    pub const fn metadata_pointer_layout(self) -> ScalarLayout {
        self.description.metadata_pointer
    }
    pub const fn pointer_carrier(self, kind: PointerKind) -> crate::AbiCarrier {
        let width = match self.pointer_layout(kind).size_bytes() {
            4 => InternalPointerCarrier::BitPreservingU32,
            8 => InternalPointerCarrier::BitPreservingU64,
            _ => panic!("invalid pointer width in native profile"),
        };
        crate::AbiCarrier::Pointer(kind, width)
    }

    pub const fn pointer_layout(self, kind: PointerKind) -> ScalarLayout {
        match kind {
            PointerKind::Managed => self.managed_pointer_layout(),
            PointerKind::Raw => self.data_pointer().layout,
            PointerKind::Code => self.code_pointer().layout,
            PointerKind::Metadata => self.metadata_pointer_layout(),
        }
    }
}
