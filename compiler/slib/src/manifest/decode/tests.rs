use scoop_identity::{CapabilityId, ConeCoordinate};
use scoop_lir::ValidatedLirTargetSelection;
use scoop_wire::{decode_canonical, encode};

use super::*;
use crate::{
    CompatibilityFingerprintKind, CompatibilityRecord, CompatibilitySchemaKind, ConeKind,
    ConeRecord, ConeSourceForm, HirFingerprint, LirFingerprint, ManifestSection, MemberPurposeSet,
    MemberStableKey, MirFingerprint, ProducerRecord, SemanticFingerprintRecord, SlibMember,
    SlibMemberRole,
};

fn members() -> Vec<SlibMember> {
    let cone = ConeCoordinate::reserved_core().identity().unwrap();
    [
        (
            MemberStableKey::HirMetadata,
            SlibMemberRole::HirMetadata,
            b"hir".as_slice(),
        ),
        (
            MemberStableKey::MirMetadata,
            SlibMemberRole::MirMetadata,
            b"mir".as_slice(),
        ),
        (
            MemberStableKey::LirMetadata,
            SlibMemberRole::LirMetadata,
            b"lir".as_slice(),
        ),
    ]
    .into_iter()
    .map(|(key, role, payload)| SlibMember::new(cone, key, role, payload.to_vec()).unwrap())
    .collect()
}

fn manifest(sections: Vec<ManifestSection>) -> BootstrapManifest {
    let compatibility = CompatibilityRecord::new(
        selection(),
        crate::ArtifactCapabilityProfile::Native,
        crate::test_macos_minimum(),
    )
    .unwrap();
    with_compatibility(compatibility, sections)
}

fn with_compatibility(
    compatibility: CompatibilityRecord,
    sections: Vec<ManifestSection>,
) -> BootstrapManifest {
    let image =
        if compatibility.artifact_profile() == &crate::ArtifactCapabilityProfile::Native.id() {
            crate::FingerprintAvailability::Available(crate::RuntimeImageFingerprint::from_array(
                [5; 32],
            ))
        } else {
            crate::FingerprintAvailability::Unavailable
        };
    BootstrapManifest::new(
        ProducerRecord::new("dev").unwrap(),
        compatibility,
        ConeRecord::new(
            ConeCoordinate::reserved_core(),
            ConeKind::Library,
            ConeSourceForm::Manifest,
        )
        .unwrap(),
        Vec::new(),
        &members(),
        SemanticFingerprintRecord::from_digests(
            HirFingerprint::from_array([1; 32]),
            MirFingerprint::from_array([2; 32]),
            LirFingerprint::from_array([3; 32]),
            crate::FingerprintAvailability::Available(crate::CodeFingerprint::from_array([4; 32])),
            image,
        ),
        sections,
        Default::default(),
    )
    .unwrap()
}

fn selection() -> ValidatedLirTargetSelection {
    scoop_target_data::DARWIN_AARCH64_LLVM_23_1
}

fn validate(
    decoded: DecodedBootstrapManifest,
) -> Result<BootstrapManifest, BootstrapManifestValidationError> {
    decoded.validate(selection())
}

#[test]
fn manifest_round_trips_through_untrusted_validation() {
    let expected = manifest(Vec::new());
    let decoded =
        decode_canonical::<DecodedBootstrapManifest>(&encode(&expected).unwrap()).unwrap();

    assert_eq!(validate(decoded), Ok(expected));
}

#[test]
fn manifest_rejects_other_schemas_and_checks_identity_compatibility() {
    let encoded = encode(&manifest(Vec::new())).unwrap();
    for manifest_schema in (1..=crate::manifest::MANIFEST_SCHEMA + 1)
        .filter(|s| *s != crate::manifest::MANIFEST_SCHEMA)
    {
        let mut decoded = decode_canonical::<DecodedBootstrapManifest>(&encoded).unwrap();
        decoded.manifest_schema = manifest_schema;
        assert_eq!(
            validate(decoded),
            Err(BootstrapManifestValidationError::UnsupportedSchema {
                kind: SchemaKind::Manifest,
                actual: manifest_schema,
            })
        );
    }

    let mut decoded = decode_canonical::<DecodedBootstrapManifest>(&encoded).unwrap();
    decoded.compatibility.set_identity_schema(1);
    assert_eq!(
        validate(decoded),
        Err(BootstrapManifestValidationError::Compatibility(
            CompatibilityValidationError::UnsupportedSchema {
                kind: CompatibilitySchemaKind::Identity,
                actual: 1,
            }
        ))
    );
}

#[test]
fn decoded_manifest_checks_language_abi_compatibility() {
    let encoded = encode(&manifest(Vec::new())).unwrap();
    let mut decoded = decode_canonical::<DecodedBootstrapManifest>(&encoded).unwrap();
    decoded.compatibility.corrupt_language_fingerprint();
    assert!(matches!(
        validate(decoded),
        Err(BootstrapManifestValidationError::Compatibility(
            CompatibilityValidationError::FingerprintMismatch {
                kind: CompatibilityFingerprintKind::LanguageAbi,
                ..
            }
        ))
    ));
}

#[test]
fn reader_rejects_wire_order_instead_of_sorting_it() {
    let encoded = encode(&manifest(Vec::new())).unwrap();
    let mut decoded = decode_canonical::<DecodedBootstrapManifest>(&encoded).unwrap();
    decoded.members.swap(0, 1);

    assert!(matches!(
        validate(decoded),
        Err(BootstrapManifestValidationError::NonIncreasingMember { .. })
    ));
}

#[test]
fn manifest_section_payload_uses_the_carrier_limit() {
    let section = ManifestSection::new(
        CapabilityId::new("org.scoop-lang.test", "opaque", 1).unwrap(),
        MemberPurposeSet::NONE,
        vec![0x55; 65],
    )
    .unwrap();
    let expected = manifest(vec![section]);

    let decoded =
        decode_canonical::<DecodedBootstrapManifest>(&encode(&expected).unwrap()).unwrap();

    assert_eq!(validate(decoded), Ok(expected));
}

#[test]
fn wasm_target_has_no_native_runtime_or_image_dependencies() {
    let wasm = scoop_target_data::WASM32_GC;
    let profile = crate::ArtifactCapabilityProfile::WasmGc;
    let record = CompatibilityRecord::new(wasm, profile, None).unwrap();
    let native = manifest(vec![]);
    assert_ne!(record.runtime_abi(), native.compatibility().runtime_abi());
    assert_ne!(
        record.target_profile(),
        native.compatibility().target_profile()
    );
    assert_ne!(
        record.backend_profile(),
        native.compatibility().backend_profile()
    );
    let gc = with_compatibility(record, vec![]);
    let bytes = crate::CanonicalSlibArchive::write_bootstrap(&gc, members()).unwrap();
    assert!(crate::DecodedSlibEnvelope::open(bytes.as_bytes(), wasm).is_ok());
    assert!(crate::DecodedSlibEnvelope::open(bytes.as_bytes(), selection()).is_err());
    let bytes = crate::CanonicalSlibArchive::write_bootstrap(&native, members()).unwrap();
    assert!(crate::DecodedSlibEnvelope::open(bytes.as_bytes(), wasm).is_err());
}
