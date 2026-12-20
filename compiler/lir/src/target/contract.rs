use std::fmt;

use scoop_identity::TargetProfileWireId;
use scoop_wire::{Encoder, HashError, WireEncode, domain_separated_cbor_hash};

use super::{
    BackendScalarKind, InternalPointerCarrier, LirTargetProfile, PointerNullEncoding,
    PointerRepresentation, ScalarLayout,
};

const TARGET_PROFILE_DOMAIN: &str = "scoop-target-profile-contract-v1";

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ByteOrder {
    Little,
}

impl WireEncode for ByteOrder {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.unsigned(1)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ScoopAbiClassifier {
    TargetAggregateParts,
    Win64AggregatePartsAndIndirectInterfaceResult,
}

impl WireEncode for ScoopAbiClassifier {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        // Versions 16/17 encode target aggregate passing, spill and caller-copy alignment.
        encoder.unsigned(match self {
            Self::TargetAggregateParts => 16,
            Self::Win64AggregatePartsAndIndirectInterfaceResult => 17,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CAbiLoweringProfile {
    TargetClassifiedDirectOrSystemCBridge,
}

impl WireEncode for CAbiLoweringProfile {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.unsigned(3)
    }
}

pub use scoop_identity::NativeSymbolNormalization;

#[cfg(test)]
mod tests {
    use super::NativeSymbolNormalization;

    #[test]
    fn macho_normalizes_compiler_generated_symbols_for_raw_asm_labels() {
        assert_eq!(
            NativeSymbolNormalization::MachOExternalUnderscore
                .compiler_generated_object_symbol("scoop$1$cb$abc"),
            "_scoop$1$cb$abc"
        );
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TargetProfileContract {
    profile: LirTargetProfile,
}

impl TargetProfileContract {
    pub(super) const fn new(profile: LirTargetProfile) -> Self {
        Self { profile }
    }

    pub const fn canonical_triple(self) -> &'static str {
        self.profile.description().canonical_triple
    }

    pub const fn byte_order(self) -> ByteOrder {
        self.profile.data_layout().byte_order
    }

    pub const fn stack_alignment_bytes(self) -> u64 {
        self.profile.description().stack_alignment
    }

    pub const fn maximum_managed_alignment(self) -> u64 {
        self.profile.description().maximum_managed_alignment
    }

    pub const fn maximum_managed_object_size(self) -> u64 {
        self.profile.description().maximum_managed_object_size
    }

    pub const fn scoop_abi_classifier(self) -> ScoopAbiClassifier {
        self.profile.description().scoop_abi_classifier
    }

    pub const fn c_abi_lowering(self) -> CAbiLoweringProfile {
        CAbiLoweringProfile::TargetClassifiedDirectOrSystemCBridge
    }

    pub const fn native_symbol_normalization(self) -> NativeSymbolNormalization {
        self.profile.object_target().symbol_normalization()
    }

    pub const fn object_target(self) -> super::ObjectTargetProfileV1 {
        self.profile.object_target()
    }
}

impl WireEncode for TargetProfileContract {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(22)?;
        encoder.field(1)?;
        encoder.text(self.canonical_triple())?;
        encoder.field(2)?;
        encoder.text(self.profile.canonical_llvm_data_layout())?;
        encoder.field(3)?;
        self.profile
            .native_object_format()
            .wire_id()
            .encode(encoder)?;
        encoder.field(4)?;
        self.byte_order().encode(encoder)?;
        encoder.field(5)?;
        encode_scalar_layouts(encoder, self.profile)?;
        encoder.field(6)?;
        encode_scalar_layout(encoder, self.profile.managed_pointer_layout())?;
        encoder.field(7)?;
        encode_qualified_pointer_layout(encoder, self.profile.data_pointer())?;
        encoder.field(8)?;
        encode_qualified_pointer_layout(encoder, self.profile.code_pointer())?;
        encoder.field(9)?;
        encode_scalar_layout(encoder, self.profile.metadata_pointer_layout())?;
        encoder.field(10)?;
        encoder.unsigned(self.stack_alignment_bytes())?;
        encoder.field(11)?;
        encoder.unsigned(self.maximum_managed_alignment())?;
        encoder.field(12)?;
        encoder.unsigned(self.maximum_managed_object_size())?;
        encoder.field(13)?;
        self.scoop_abi_classifier().encode(encoder)?;
        encoder.field(14)?;
        self.c_abi_lowering().encode(encoder)?;
        encoder.field(15)?;
        self.native_symbol_normalization().encode(encoder)?;
        encoder.field(16)?;
        encoder.unsigned(match self.profile.architecture() {
            super::TargetArchitecture::Aarch64 => 1,
            super::TargetArchitecture::X86_64 => 2,
            super::TargetArchitecture::Armv7 => 3,
            super::TargetArchitecture::Wasm32 => 4,
        })?;
        encoder.field(17)?;
        encoder.unsigned(match self.profile.procedure_abi() {
            super::ProcedureAbi::DarwinAarch64 => 1,
            super::ProcedureAbi::SysvAmd64 => 2,
            super::ProcedureAbi::Win64 => 3,
            super::ProcedureAbi::Aapcs64 => 4,
            super::ProcedureAbi::Aapcs32Vfp => 5,
            super::ProcedureAbi::WasmBasic => 6,
        })?;
        encoder.field(18)?;
        encoder.unsigned(match self.profile.exception_model() {
            super::TargetExceptionModelV1::ItaniumDwarf => 1,
            super::TargetExceptionModelV1::ItaniumWindowsSeh => 2,
            super::TargetExceptionModelV1::Explicit => 3,
        })?;
        encoder.field(19)?;
        encoder.unsigned(match self.object_target().machine() {
            super::ObjectMachineV1::Aarch64 => 1,
            super::ObjectMachineV1::X86_64 => 2,
            super::ObjectMachineV1::Arm => 3,
            super::ObjectMachineV1::Wasm32 => 4,
        })?;
        encoder.field(20)?;
        encoder.unsigned(match self.object_target().header_abi() {
            super::ObjectHeaderAbiV1::MachO64 => 1,
            super::ObjectHeaderAbiV1::ElfFlagsZero => 2,
            super::ObjectHeaderAbiV1::CoffAmd64 => 3,
            super::ObjectHeaderAbiV1::ArmEabi5 => 4,
            super::ObjectHeaderAbiV1::WasmLinkingV2 => 5,
        })?;
        encoder.field(21)?;
        encoder.unsigned(match self.object_target().relocation_profile() {
            super::ObjectRelocationProfileV1::MachOAarch64 => 1,
            super::ObjectRelocationProfileV1::MachOX86_64 => 2,
            super::ObjectRelocationProfileV1::ElfX86_64Rela => 3,
            super::ObjectRelocationProfileV1::CoffAmd64 => 4,
            super::ObjectRelocationProfileV1::ElfAarch64Rela => 5,
            super::ObjectRelocationProfileV1::ElfArmRel => 6,
            super::ObjectRelocationProfileV1::Wasm => 7,
        })?;
        encoder.field(22)?;
        encoder.unsigned(match self.object_target().unwind_image() {
            super::ObjectUnwindImageV1::MachOAarch64CompactUnwindAndEhFrame => 1,
            super::ObjectUnwindImageV1::MachOX86_64CompactUnwindAndEhFrame => 2,
            super::ObjectUnwindImageV1::ElfEhFrame => 3,
            super::ObjectUnwindImageV1::CoffAmd64PdataXdata => 4,
            super::ObjectUnwindImageV1::Explicit => 5,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TargetProfileFingerprint([u8; 32]);

impl TargetProfileFingerprint {
    pub fn from_wasm(target: crate::wasm::GcTarget) -> Result<Self, HashError> {
        domain_separated_cbor_hash(TARGET_PROFILE_DOMAIN, target)
            .map(|digest| Self(*digest.as_array()))
    }

    pub fn from_profile(profile: LirTargetProfile) -> Result<Self, HashError> {
        let input = TargetProfileFingerprintInput {
            id: profile.wire_id(),
            contract: profile.contract(),
        };
        domain_separated_cbor_hash(TARGET_PROFILE_DOMAIN, &input)
            .map(|digest| Self(*digest.as_array()))
    }

    pub const fn as_array(&self) -> &[u8; 32] {
        &self.0
    }
}

impl WireEncode for TargetProfileFingerprint {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.bytes(&self.0)
    }
}

impl fmt::Display for TargetProfileFingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }
        Ok(())
    }
}

struct TargetProfileFingerprintInput {
    id: TargetProfileWireId,
    contract: TargetProfileContract,
}

impl WireEncode for TargetProfileFingerprintInput {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(2)?;
        encoder.field(1)?;
        self.id.encode(encoder)?;
        encoder.field(2)?;
        self.contract.encode(encoder)
    }
}

fn encode_scalar_layouts(
    encoder: &mut Encoder,
    profile: LirTargetProfile,
) -> Result<(), scoop_wire::cbor::EncodeError> {
    encoder.array(5)?;
    for (tag, kind) in [
        (1, BackendScalarKind::I1),
        (2, BackendScalarKind::I8),
        (3, BackendScalarKind::I16),
        (4, BackendScalarKind::I32),
        (5, BackendScalarKind::I64),
    ] {
        let layout = profile.scalar_layout(kind);
        encoder.map(3)?;
        encoder.field(1)?;
        encoder.unsigned(tag)?;
        encoder.field(2)?;
        encoder.unsigned(layout.size_bytes())?;
        encoder.field(3)?;
        encoder.unsigned(layout.alignment_bytes())?;
    }
    Ok(())
}

fn encode_scalar_layout(
    encoder: &mut Encoder,
    layout: ScalarLayout,
) -> Result<(), scoop_wire::cbor::EncodeError> {
    encoder.map(2)?;
    encoder.field(1)?;
    encoder.unsigned(layout.size_bytes())?;
    encoder.field(2)?;
    encoder.unsigned(layout.alignment_bytes())
}

fn encode_qualified_pointer_layout(
    encoder: &mut Encoder,
    representation: PointerRepresentation,
) -> Result<(), scoop_wire::cbor::EncodeError> {
    encoder.map(4)?;
    encoder.field(1)?;
    encoder.unsigned(representation.layout().size_bytes())?;
    encoder.field(2)?;
    encoder.unsigned(representation.layout().alignment_bytes())?;
    encoder.field(3)?;
    encoder.unsigned(match representation.null_encoding() {
        PointerNullEncoding::AllZeroBits => 1,
    })?;
    encoder.field(4)?;
    encoder.unsigned(match representation.carrier() {
        InternalPointerCarrier::BitPreservingU64 => 1,
        InternalPointerCarrier::BitPreservingU32 => 2,
    })
}

impl WireEncode for crate::wasm::GcTargetProfile {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.array(6)?;
        TargetProfileWireId::new(self.id).encode(encoder)?;
        encoder.text(self.canonical)?;
        self.layout.byte_order.encode(encoder)?;
        encoder.array(self.layout.scalar_layouts.len() as u64)?;
        for scalar in self.layout.scalar_layouts {
            encode_scalar_layout(encoder, scalar)?;
        }
        encode_qualified_pointer_layout(encoder, self.layout.data_pointer)?;
        encode_qualified_pointer_layout(encoder, self.layout.code_pointer)
    }
}
