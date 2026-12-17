use std::fmt;

use scoop_identity::{
    ArtifactCapabilityProfileId, BackendProfileWireId, ManglingSchemaIdentity, TargetProfileWireId,
};
use scoop_lir::{
    BackendProfileFingerprint, CompilationTarget, RuntimeAbiContract, RuntimeAbiFingerprint,
    TargetProfileFingerprint,
};
use scoop_wire::{Encoder, HashError, WireEncode, domain_separated_cbor_hash};

use crate::{ArtifactCapabilityProfile, ArtifactCapabilityProfileFingerprint};

const LANGUAGE_ABI_DOMAIN: &str = "scoop-language-abi-contract-v1";
const COMPOSITE_IDENTITY_ABI_DOMAIN: &str = "scoop-composite-identity-abi-v1";
const INITIAL_SCHEMA: u64 = 1;
pub(crate) const IDENTITY_SCHEMA: u32 = 2;

macro_rules! typed_fingerprint {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name([u8; 32]);

        impl $name {
            pub const fn as_array(&self) -> &[u8; 32] {
                &self.0
            }
        }

        impl WireEncode for $name {
            fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
                encoder.bytes(&self.0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                for byte in self.0 {
                    write!(formatter, "{byte:02x}")?;
                }
                Ok(())
            }
        }
    };
}

typed_fingerprint!(LanguageAbiFingerprint);
typed_fingerprint!(CompositeIdentityAbiFingerprint);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct LanguageAbiContract;

impl LanguageAbiContract {
    pub fn fingerprint(self) -> Result<LanguageAbiFingerprint, HashError> {
        domain_separated_cbor_hash(LANGUAGE_ABI_DOMAIN, &self)
            .map(|digest| LanguageAbiFingerprint(*digest.as_array()))
    }
}

impl WireEncode for LanguageAbiContract {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(1)?;
        encoder.field(1)?;
        encoder.unsigned(3)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct IdentityAbiDescriptor {
    language_abi: LanguageAbiFingerprint,
    runtime_abi: RuntimeAbiFingerprint,
    mangling_schema: ManglingSchemaIdentity,
}

impl IdentityAbiDescriptor {
    pub fn current() -> Result<Self, HashError> {
        Ok(Self {
            language_abi: LanguageAbiContract.fingerprint()?,
            runtime_abi: RuntimeAbiContract.fingerprint()?,
            mangling_schema: ManglingSchemaIdentity,
        })
    }

    pub const fn language_abi(self) -> LanguageAbiFingerprint {
        self.language_abi
    }

    pub const fn runtime_abi(self) -> RuntimeAbiFingerprint {
        self.runtime_abi
    }

    pub const fn mangling_schema(self) -> ManglingSchemaIdentity {
        self.mangling_schema
    }

    pub fn fingerprint(self) -> Result<CompositeIdentityAbiFingerprint, HashError> {
        domain_separated_cbor_hash(COMPOSITE_IDENTITY_ABI_DOMAIN, &self)
            .map(|digest| CompositeIdentityAbiFingerprint(*digest.as_array()))
    }
}

impl WireEncode for IdentityAbiDescriptor {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(13)?;
        encoder.field(1)?;
        self.language_abi.encode(encoder)?;
        encoder.field(2)?;
        self.runtime_abi.encode(encoder)?;
        encoder.field(3)?;
        encoder.unsigned(u64::from(IDENTITY_SCHEMA))?;
        for field in 4..=5 {
            encode_initial_schema(encoder, field)?;
        }
        encoder.field(6)?;
        encoder.unsigned(2)?;
        encoder.field(7)?;
        self.mangling_schema.encode(encoder)?;
        for field in 8..=10 {
            encode_initial_schema(encoder, field)?;
        }
        for (field, location) in (11..=13).zip([
            crate::MetadataLocation::Hir,
            crate::MetadataLocation::Mir,
            crate::MetadataLocation::Lir,
        ]) {
            encoder.field(field)?;
            encoder.unsigned(u64::from(location.schema()))?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatibilityRecord {
    language_abi: LanguageAbiFingerprint,
    runtime_abi: RuntimeAbiFingerprint,
    mangling_schema: ManglingSchemaIdentity,
    apple_minimum_os: Option<scoop_lir::DarwinPackedVersionV1>,
    target_profile: TargetProfileWireId,
    target_fingerprint: TargetProfileFingerprint,
    backend_profile: BackendProfileWireId,
    backend_fingerprint: BackendProfileFingerprint,
    composite_identity_abi: CompositeIdentityAbiFingerprint,
    artifact_profile: ArtifactCapabilityProfileId,
    artifact_profile_fingerprint: ArtifactCapabilityProfileFingerprint,
}

impl CompatibilityRecord {
    pub fn new(
        selection: impl Into<CompilationTarget>,
        artifact_profile: ArtifactCapabilityProfile,
        apple_minimum_os: Option<scoop_lir::DarwinPackedVersionV1>,
    ) -> Result<Self, HashError> {
        let (descriptor, target_profile, target_fingerprint, backend_profile, backend_fingerprint) =
            match selection.into() {
                CompilationTarget::Native(selection) => {
                    let target = selection.target();
                    let backend = selection.backend();
                    (
                        IdentityAbiDescriptor::current()?,
                        target.wire_id(),
                        target.fingerprint()?,
                        backend.wire_id(),
                        backend.fingerprint()?,
                    )
                }
                CompilationTarget::WasmGc(target) => (
                    IdentityAbiDescriptor {
                        language_abi: LanguageAbiContract.fingerprint()?,
                        runtime_abi: RuntimeAbiFingerprint::wasm_gc()?,
                        mangling_schema: ManglingSchemaIdentity,
                    },
                    TargetProfileWireId::new(target.id),
                    TargetProfileFingerprint::from_wasm(target)?,
                    scoop_lir::wasm::backend_id(),
                    BackendProfileFingerprint::from_wasm()?,
                ),
            };
        Ok(Self {
            language_abi: descriptor.language_abi(),
            runtime_abi: descriptor.runtime_abi(),
            mangling_schema: descriptor.mangling_schema(),
            target_profile,
            apple_minimum_os,
            target_fingerprint,
            backend_profile,
            backend_fingerprint,
            composite_identity_abi: descriptor.fingerprint()?,
            artifact_profile: artifact_profile.id(),
            artifact_profile_fingerprint: artifact_profile.fingerprint()?,
        })
    }

    pub const fn language_abi(&self) -> LanguageAbiFingerprint {
        self.language_abi
    }

    pub const fn runtime_abi(&self) -> RuntimeAbiFingerprint {
        self.runtime_abi
    }

    pub const fn mangling_schema(&self) -> ManglingSchemaIdentity {
        self.mangling_schema
    }

    pub const fn apple_minimum_os(&self) -> Option<scoop_lir::DarwinPackedVersionV1> {
        self.apple_minimum_os
    }

    pub const fn target_profile(&self) -> &TargetProfileWireId {
        &self.target_profile
    }

    pub const fn target_fingerprint(&self) -> TargetProfileFingerprint {
        self.target_fingerprint
    }

    pub const fn backend_profile(&self) -> &BackendProfileWireId {
        &self.backend_profile
    }

    pub const fn backend_fingerprint(&self) -> BackendProfileFingerprint {
        self.backend_fingerprint
    }

    pub const fn composite_identity_abi(&self) -> CompositeIdentityAbiFingerprint {
        self.composite_identity_abi
    }

    pub const fn artifact_profile(&self) -> &ArtifactCapabilityProfileId {
        &self.artifact_profile
    }

    pub const fn artifact_profile_fingerprint(&self) -> ArtifactCapabilityProfileFingerprint {
        self.artifact_profile_fingerprint
    }
}

impl WireEncode for CompatibilityRecord {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(15)?;
        encoder.field(1)?;
        self.language_abi.encode(encoder)?;
        encoder.field(2)?;
        self.runtime_abi.encode(encoder)?;
        encoder.field(3)?;
        encoder.unsigned(u64::from(IDENTITY_SCHEMA))?;
        encoder.field(4)?;
        self.mangling_schema.encode(encoder)?;
        encoder.field(5)?;
        self.target_profile.encode(encoder)?;
        encoder.field(6)?;
        self.target_fingerprint.encode(encoder)?;
        encoder.field(7)?;
        self.backend_profile.encode(encoder)?;
        encoder.field(8)?;
        self.backend_fingerprint.encode(encoder)?;
        for (field, location) in (9..=11).zip([
            crate::MetadataLocation::Hir,
            crate::MetadataLocation::Mir,
            crate::MetadataLocation::Lir,
        ]) {
            encoder.field(field)?;
            encoder.unsigned(u64::from(location.schema()))?;
        }
        encoder.field(12)?;
        self.composite_identity_abi.encode(encoder)?;
        encoder.field(13)?;
        self.artifact_profile.encode(encoder)?;
        encoder.field(14)?;
        self.artifact_profile_fingerprint.encode(encoder)?;
        encoder.field(15)?;
        encoder.unsigned(u64::from(
            self.apple_minimum_os.map_or(0, |version| version.packed()),
        ))
    }
}

fn encode_initial_schema(
    encoder: &mut Encoder,
    field: u32,
) -> Result<(), scoop_wire::cbor::EncodeError> {
    encoder.field(field)?;
    encoder.unsigned(INITIAL_SCHEMA)
}

#[cfg(test)]
pub(crate) fn test_macos_minimum() -> Option<scoop_lir::DarwinPackedVersionV1> {
    Some(scoop_lir::DarwinPackedVersionV1::from_components(15, 0, 0).unwrap())
}

#[cfg(test)]
mod tests {

    use scoop_wire::encode;

    use super::*;

    #[test]
    fn language_runtime_and_composite_abi_have_fixed_vectors() {
        assert_eq!(hex(&encode(&LanguageAbiContract).unwrap()), "a10103");
        assert_eq!(
            LanguageAbiContract.fingerprint().unwrap().to_string(),
            "c946cc51f867b8d2fefcb1a1fb646164c5614dbf2c9281b97c6337ca642f3a1d"
        );
        assert_eq!(
            hex(&encode(&RuntimeAbiContract).unwrap()),
            "a301182602010302"
        );
        assert_eq!(
            RuntimeAbiContract.fingerprint().unwrap().to_string(),
            "40dd39e6b00fc8116daa55b15c98f23b4f2b992bd133cc351de80ec28ddd0cc6"
        );

        let descriptor = IdentityAbiDescriptor::current().unwrap();
        assert_eq!(
            hex(&encode(&descriptor).unwrap()),
            "ad015820c946cc51f867b8d2fefcb1a1fb646164c5614dbf2c9281b97c6337ca642f3a1d02582040dd39e6b00fc8116daa55b15c98f23b4f2b992bd133cc351de80ec28ddd0cc60302040105010602076d70657273697374656e742d7631080109010a010b040c040d04"
        );
        assert_eq!(
            descriptor.fingerprint().unwrap().to_string(),
            "4b3d9849083ebf21b28e4d99655150846d5bad47227b0179b4edcb70afdca733"
        );
    }

    #[test]
    fn compatibility_record_is_derived_from_the_only_registered_contracts() {
        let record = CompatibilityRecord::new(
            scoop_target_data::DARWIN_AARCH64_LLVM_22_1,
            ArtifactCapabilityProfile::Native,
            crate::test_macos_minimum(),
        )
        .unwrap();
        let encoded = encode(&record).unwrap();

        assert_eq!(encoded[0], 0xaf);
        assert_eq!(
            record.target_fingerprint().to_string(),
            "5ad2ffb045a712f6c0ae179909318a4b2edee244af4e070e01f862d4c36552f6"
        );
        assert_eq!(
            record.backend_fingerprint().to_string(),
            "7e317d89499785788da88f27b57bf5014a2d41b990d34851c6f9c390e5275bbd"
        );
        assert_eq!(
            record.artifact_profile_fingerprint(),
            ArtifactCapabilityProfile::Native.fingerprint().unwrap()
        );
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}
