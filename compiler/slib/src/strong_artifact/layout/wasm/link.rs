//! Link-only payload. Compile readers stop at the separate Wasm interface.
use super::*;
use scoop_identity::{
    ConeIdentity, DecodedNativeExternalContractRecord, DecodedNativeLinkRequirementKey,
    NativeExternalContractRecord,
};
use scoop_wire::{
    CanonicalHashStream, Decoder, Digest256, Encoder, WireDecode, WireEncode, WireError,
};

pub(super) fn contract_error(cause: impl std::fmt::Debug) -> WasmArtifactError {
    WasmArtifactError::Contract(format!("invalid Wasm C requirement: {cause:?}"))
}

pub(super) struct Payload<'a> {
    pub code: &'a [u8],
    pub contracts: &'a [NativeExternalContractRecord],
    pub requirements: &'a Requirements,
}

impl WireEncode for Payload<'_> {
    fn encode(&self, e: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        e.map(4)?;
        e.field(1)?;
        e.bytes(self.code)?;
        e.field(2)?;
        e.array(self.contracts.len() as u64)?;
        for contract in self.contracts {
            contract.encode(e)?;
        }
        e.field(3)?;
        let libraries = self.requirements.library_requirements();
        e.array(libraries.len() as u64)?;
        for library in libraries {
            library.key().encode(e)?;
        }
        e.field(4)?;
        e.unsigned(self.requirements.cxx().into())
    }
}

pub(super) struct DecodedPayload {
    code: scoop_lir::wasm::Code,
    contracts: Vec<DecodedNativeExternalContractRecord>,
    libraries: Vec<DecodedNativeLinkRequirementKey>,
    cxx: u64,
}

impl WireDecode for DecodedPayload {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        d.expect_map(4)?;
        Ok(Self {
            code: d.field(1, |d| decode_canonical(d.bytes()?))?,
            contracts: d.field(2, |d| {
                d.decode_array(|d, _| DecodedNativeExternalContractRecord::decode(d))
            })?,
            libraries: d.field(3, |d| {
                d.decode_array(|d, _| DecodedNativeLinkRequirementKey::decode(d))
            })?,
            cxx: d.field(4, Decoder::unsigned)?,
        })
    }
}

impl DecodedPayload {
    pub(super) fn resolve(
        self,
        producer: ConeIdentity,
        target: GcTarget,
    ) -> Result<
        (
            scoop_lir::NativeExternalMetadata,
            Requirements,
            scoop_lir::wasm::Code,
        ),
        WasmArtifactError,
    > {
        let contracts = self
            .contracts
            .into_iter()
            .map(|c| c.into_link_declaration().map_err(contract_error))
            .collect::<Result<_, _>>()?;
        let libraries = self
            .libraries
            .into_iter()
            .map(|l| {
                scoop_lir::CanonicalNativeLibraryRequirementV1::from_key(
                    l.validate().map_err(contract_error)?,
                )
                .map_err(contract_error)
            })
            .collect::<Result<_, _>>()?;
        let native = scoop_lir::NativeExternalMetadata::checked(contracts, libraries)
            .map_err(contract_error)?;
        if self.cxx > 1 {
            return Err(WasmArtifactError::CodeDirectory);
        }
        let requirements = Requirements::from_wasm(
            target,
            producer,
            native.contracts(),
            native.link_requirements(),
            self.cxx == 1,
        )
        .map_err(contract_error)?;
        Ok((native, requirements, self.code))
    }
}

pub(super) fn fingerprint(
    interface: Digest256,
    code: &[u8],
    requirements: &Requirements,
    objects: &[SlibMember],
) -> Result<CodeFingerprint, WasmArtifactError> {
    let contracts =
        crate::CanonicalNativeExternalContractCodeSetV1::from_requirement_surface(requirements)
            .map_err(contract_error)?;
    let mut hash = CanonicalHashStream::new();
    hash.update_byte_span(b"scoop-wasmgc-code-v1")
        .map_err(WasmArtifactError::Compatibility)?;
    hash.update_raw(interface.as_array());
    hash.update_byte_span(code)
        .map_err(WasmArtifactError::Compatibility)?;
    hash.update_canonical_cbor(&contracts)
        .map_err(WasmArtifactError::Compatibility)?;
    hash.update_raw(&[u8::from(requirements.cxx())]);
    for requirement in requirements.library_requirements() {
        hash.update_canonical_cbor(requirement)
            .map_err(WasmArtifactError::Compatibility)?;
    }
    for member in objects {
        if crate::is_native_link_object(member.record()) {
            hash.update_canonical_cbor(&member.record().id())
                .map_err(WasmArtifactError::Compatibility)?;
            hash.update_raw(member.record().sha256().as_array());
        }
    }
    Ok(CodeFingerprint::from_array(*hash.finalize().as_array()))
}
