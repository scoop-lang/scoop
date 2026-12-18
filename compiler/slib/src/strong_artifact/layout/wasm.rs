//! Wasm object members share the canonical archive, manifest, source and
//! dependency sections. The compile reader never opens the code member.
use super::{CrossConeLayoutArtifactWriteError as WriteError, SourceMetadataInput};
use crate::strong_artifact::{LayerAssembly, StrongArtifactSectionV1, build_section};
use crate::{
    ArtifactCapabilityProfile, BootstrapManifest, CanonicalSlibArchive, CodeFingerprint,
    CompatibilityRecord, CompileSectionDecodeError, ConeRecord, DecodedSlibEnvelope,
    DependencyRecord, FingerprintAvailability, LogicalMemberKey, MemberPurposeSet, MemberStableKey,
    MetadataLocation, ProducerRecord, SemanticFingerprintRecord, SlibMember, SlibMemberRole,
    SlibReadError, TestDirectory, compile_sections, lir_wasm_gc_capability,
};
use scoop_lir::wasm::{GcTarget, Interface, Members};
use scoop_wire::{decode_canonical, encode};

mod link;
use link::{DecodedPayload, Payload};
type Requirements = scoop_lir::CanonicalNativeExternalRequirementSurfaceV1<GcTarget>;

pub struct WasmArtifactInput<'section, 'ir> {
    pub producer: ProducerRecord,
    pub cone: ConeRecord,
    pub dependencies: Vec<DependencyRecord>,
    pub source: SourceMetadataInput<'section, 'ir>,
    pub members: &'section Members,
    pub objects: Vec<crate::UncompressedObjectMember>,
    pub libraries: Vec<scoop_lir::CanonicalNativeLibraryRequirementV1>,
    pub cxx: bool,
    pub tests: Option<&'section TestDirectory>,
}

#[derive(Debug)]
pub enum WasmArtifactError {
    Target,
    Cone,
    Compatibility(scoop_wire::HashError),
    Write(Box<WriteError>),
    Read(Box<SlibReadError>),
    Metadata(Box<CompileSectionDecodeError>),
    Code(scoop_wire::WireError),
    CodeDirectory,
    Contract(String),
}

impl From<WriteError> for WasmArtifactError {
    fn from(error: WriteError) -> Self {
        Self::Write(Box::new(error))
    }
}

impl std::fmt::Display for WasmArtifactError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Target => f.write_str("Wasm target mismatch"),
            Self::Cone => f.write_str("Wasm declaration and Cone ownership disagree"),
            Self::Compatibility(e) => e.fmt(f),
            Self::Write(e) => e.fmt(f),
            Self::Read(e) => e.fmt(f),
            Self::Metadata(e) => e.fmt(f),
            Self::Code(e) => e.fmt(f),
            Self::Contract(e) => f.write_str(e),
            Self::CodeDirectory => f.write_str("inconsistent Wasm definition directory"),
        }
    }
}
impl std::error::Error for WasmArtifactError {}

pub fn write_wasm_artifact(
    input: WasmArtifactInput<'_, '_>,
) -> Result<super::AssembledCrossConeLayoutArtifactV1, WasmArtifactError> {
    let WasmArtifactInput {
        producer,
        cone,
        dependencies,
        source,
        members,
        objects,
        mut libraries,
        cxx,
        tests,
    } = input;
    let target =
        scoop_target_data::wasm_gc_target(members.target).ok_or(WasmArtifactError::Target)?;
    let identity = cone.identity();
    if identity != members.cone {
        return Err(WasmArtifactError::Cone);
    }
    let compatibility = CompatibilityRecord::new(target, ArtifactCapabilityProfile::WasmGc, None)
        .map_err(WasmArtifactError::Compatibility)?;
    let (hir, mir) = source.assemble()?;
    let interface = build_section(
        StrongArtifactSectionV1::WasmInterface,
        MetadataLocation::Lir,
        lir_wasm_gc_capability(),
        MemberPurposeSet::COMPILE_AND_LINK,
        &members.interface,
    )
    .map_err(WriteError::from)?;
    let interface_digest = scoop_wire::sha256(interface.payload());
    let lir =
        LayerAssembly::new(MetadataLocation::Lir, vec![interface]).map_err(WriteError::from)?;
    let fingerprints = SemanticFingerprintRecord::from_metadata_sections(
        &compatibility,
        &dependencies,
        hir.sections(),
        mir.sections(),
        lir.sections(),
    )
    .map_err(WriteError::SemanticFingerprints)?;
    let native = &members.native_externals;
    libraries.extend_from_slice(native.link_requirements());
    let requirements =
        Requirements::from_wasm(target, identity, native.contracts(), &libraries, cxx)
            .map_err(link::contract_error)?;
    let code = encode(&members.code).map_err(|source| WriteError::Encoding {
        section: StrongArtifactSectionV1::WasmCode,
        source,
    })?;
    let native_objects = crate::member::encode_object_members(identity, objects)
        .map_err(WriteError::ObjectMembers)?;
    let fingerprint = link::fingerprint(interface_digest, &code, &requirements, &native_objects)?;
    let code = encode(&Payload {
        code: &code,
        contracts: native.contracts(),
        requirements: &requirements,
    })
    .map_err(|source| WriteError::Encoding {
        section: StrongArtifactSectionV1::WasmCode,
        source,
    })?;
    let key = MemberStableKey::LinkObject {
        verifier_capability: lir_wasm_gc_capability(),
        logical_key: LogicalMemberKey::new(b"code".to_vec()).expect("nonempty logical key"),
    };
    let code = SlibMember::new(identity, key, SlibMemberRole::LinkObject, code)
        .map_err(WriteError::ObjectMembers)?;
    let semantics = SemanticFingerprintRecord::from_digests(
        fingerprints.hir(),
        fingerprints.mir(),
        fingerprints.lir(),
        FingerprintAvailability::Available(fingerprint),
        FingerprintAvailability::Unavailable,
    );
    let mut members = vec![
        hir.into_member(identity).map_err(WriteError::from)?,
        mir.into_member(identity).map_err(WriteError::from)?,
        lir.into_member(identity).map_err(WriteError::from)?,
        code,
    ];
    members.extend(native_objects);
    let sections = tests
        .map(|directory| directory.section())
        .transpose()
        .map_err(WriteError::TestDirectory)?
        .into_iter()
        .collect();
    let manifest = BootstrapManifest::new(
        producer,
        compatibility,
        cone,
        dependencies,
        &members,
        semantics,
        sections,
        scoop_profile::Instrumentation::Off,
    )
    .map_err(WriteError::Manifest)?;
    let summary = crate::CrossConeArtifactSummary::from_layout(&manifest, target, tests.cloned());
    let archive =
        CanonicalSlibArchive::write_bootstrap(&manifest, members).map_err(WriteError::Archive)?;
    Ok(super::AssembledCrossConeLayoutArtifactV1 { archive, summary })
}

impl DecodedSlibEnvelope<'_, GcTarget> {
    pub fn wasm_library(&self) -> Result<scoop_lir::wasm::Library, WasmArtifactError> {
        Ok(scoop_lir::wasm::Library {
            provider: self.manifest().cone().identity(),
            target: self.target_selection().id,
            interface: self.wasm_interface()?,
        })
    }

    fn wasm_interface(&self) -> Result<Interface, WasmArtifactError> {
        let metadata = compile_sections::read_metadata(
            self,
            ArtifactCapabilityProfile::WasmGc,
            MetadataLocation::Lir,
        )
        .map_err(|e| WasmArtifactError::Metadata(Box::new(e)))?;
        compile_sections::decode_stage_section(
            &metadata,
            MetadataLocation::Lir,
            lir_wasm_gc_capability(),
        )
        .map_err(|e| WasmArtifactError::Metadata(Box::new(e)))
    }

    pub fn wasm_members(&self) -> Result<(Members, Requirements), WasmArtifactError> {
        let interface = self.wasm_interface()?;
        let mut entries = self
            .manifest()
            .members()
            .iter()
            .filter(|m| matches!(m.role(), SlibMemberRole::LinkObject));
        let record = entries.next().ok_or(WasmArtifactError::CodeDirectory)?;
        if entries.next().is_some() {
            return Err(WasmArtifactError::CodeDirectory);
        }
        let code = self
            .transient_member(record.id())
            .map_err(|e| WasmArtifactError::Read(Box::new(e)))?
            .ok_or(WasmArtifactError::CodeDirectory)?;
        let payload: DecodedPayload = decode_canonical(&code).map_err(WasmArtifactError::Code)?;
        let cone = self.manifest().cone().identity();
        let (native_externals, requirements, code) =
            payload.resolve(cone, self.target_selection())?;
        if code.functions.keys().ne(interface.definitions.keys()) {
            return Err(WasmArtifactError::CodeDirectory);
        }
        Ok((
            Members {
                native_externals,
                cone,
                target: self.target_selection().id,
                interface,
                code,
            },
            requirements,
        ))
    }
}
