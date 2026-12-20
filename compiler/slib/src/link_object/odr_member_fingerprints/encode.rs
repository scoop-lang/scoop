use super::*;
use scoop_wire::{Encoder, WireEncode};

pub(super) struct RegistrationAbi {
    pub(super) group: OdrGroupId,
    pub(super) member: OdrMemberId,
    pub(super) table: RegistrationTableV1,
    pub(super) target: scoop_lir::LirTargetProfile,
}

impl WireEncode for RegistrationAbi {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(4)?;
        encoder.field(1)?;
        self.group.encode(encoder)?;
        encoder.field(2)?;
        self.member.encode(encoder)?;
        encoder.field(3)?;
        OdrMemberRole::RegistrationRecord.encode(encoder)?;
        encoder.field(4)?;
        let kind = match self.table {
            RegistrationTableV1::StaticStorage => 1,
            RegistrationTableV1::ImmortalObject => 2,
            RegistrationTableV1::InitializationUnit => 3,
            RegistrationTableV1::Type => 4,
            RegistrationTableV1::Callable => 5,
        };
        let version = scoop_lir::RUNTIME_METADATA_ABI_VERSION_V1;
        let size = self
            .table
            .descriptor_size(self.target.metadata_pointer_layout().size_bytes() as u32);
        encoder.map(3)?;
        encoder.field(0)?;
        encoder.unsigned(kind)?;
        encoder.field(1)?;
        encoder.unsigned(u64::from(version))?;
        encoder.field(2)?;
        encoder.unsigned(size)
    }
}
