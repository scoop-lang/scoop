use std::fmt;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use scoop_identity::{ConeCoordinate, RequestedConeKind, SourceIdentity, SourceRole};
use scoop_lir::{BackendProfileFingerprint, TargetProfileFingerprint};
use scoop_manifest::SourceSelection;
use scoop_protocol::CompilationPurpose;
use scoop_slib::{
    ConeRecord, FingerprintAvailability, HirFingerprint, LirFingerprint, MirFingerprint,
    SemanticFingerprintRecord,
};
use scoop_wire::{Encoder, HashError, WireEncode, domain_separated_cbor_hash};

mod testing;
pub use testing::TestCompileConfiguration;

const CACHE_KEY_DOMAIN: &str = "scoop-cone-compile-cache-v22";

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ConeCompileCacheKeyV1([u8; 32]);

impl ConeCompileCacheKeyV1 {
    pub const fn as_array(&self) -> &[u8; 32] {
        &self.0
    }

    pub(crate) const fn from_digest(digest: scoop_wire::Digest256) -> Self {
        Self(*digest.as_array())
    }
}

impl WireEncode for ConeCompileCacheKeyV1 {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.bytes(&self.0)
    }
}

impl fmt::Display for ConeCompileCacheKeyV1 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceCacheInputV1 {
    source: SourceIdentity,
    path: PathBuf,
    byte_length: u64,
    modified: SystemTime,
    role: SourceRole,
}

impl SourceCacheInputV1 {
    pub(crate) fn new(source: &scoop_manifest::SelectedSource) -> Self {
        Self {
            source: source.identity().clone(),
            path: source.physical_path().to_path_buf(),
            byte_length: source.byte_length(),
            modified: source.modified(),
            role: source.role(),
        }
    }

    pub const fn source(&self) -> &SourceIdentity {
        &self.source
    }
}

impl WireEncode for SourceCacheInputV1 {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(5)?;
        encoder.field(1)?;
        self.source.encode(encoder)?;
        encoder.field(2)?;
        encoder.bytes(self.path.as_os_str().as_encoded_bytes())?;
        encoder.field(3)?;
        encoder.unsigned(self.byte_length)?;
        encoder.field(4)?;
        let (before_epoch, elapsed) = match self.modified.duration_since(UNIX_EPOCH) {
            Ok(elapsed) => (0, elapsed),
            Err(error) => (1, error.duration()),
        };
        encoder.array(3)?;
        encoder.unsigned(before_epoch)?;
        encoder.unsigned(elapsed.as_secs())?;
        encoder.unsigned(u64::from(elapsed.subsec_nanos()))?;
        encoder.field(5)?;
        encoder.unsigned(match self.role {
            SourceRole::Production => 1,
            SourceRole::Test => 2,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompileDependencyInputV1 {
    cone: ConeRecord,
    hir: HirFingerprint,
    mir: MirFingerprint,
    lir: LirFingerprint,
    publication: FingerprintAvailability<scoop_wire::Digest256>,
}

impl CompileDependencyInputV1 {
    pub(crate) const fn new(cone: ConeRecord, fingerprints: SemanticFingerprintRecord) -> Self {
        Self {
            cone,
            hir: fingerprints.hir(),
            mir: fingerprints.mir(),
            lir: fingerprints.lir(),
            publication: fingerprints.publication(),
        }
    }

    pub const fn cone(&self) -> &ConeRecord {
        &self.cone
    }

    pub const fn hir(&self) -> HirFingerprint {
        self.hir
    }

    pub const fn mir(&self) -> MirFingerprint {
        self.mir
    }

    pub const fn lir(&self) -> LirFingerprint {
        self.lir
    }
}

impl WireEncode for CompileDependencyInputV1 {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(5)?;
        encoder.field(1)?;
        self.cone.encode(encoder)?;
        encoder.field(2)?;
        self.hir.encode(encoder)?;
        encoder.field(3)?;
        self.mir.encode(encoder)?;
        encoder.field(4)?;
        self.lir.encode(encoder)?;
        encoder.field(5)?;
        self.publication.encode(encoder)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CurrentConeSemanticProjectionV1 {
    Manifest {
        input_root: Box<std::path::Path>,
        coordinate: ConeCoordinate,
        requested_kind: RequestedConeKind,
        deny_unhandled_throw: bool,
        dependencies: Vec<ConeCoordinate>,
        sources: SourceSelection,
        tests: Option<TestCompileConfiguration>,
        native: Option<Box<scoop_wire::Digest256>>,
    },
    SingleFile,
}

impl WireEncode for CurrentConeSemanticProjectionV1 {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        match self {
            Self::Manifest {
                input_root,
                coordinate,
                requested_kind,
                deny_unhandled_throw,
                dependencies,
                sources,
                tests,
                native,
            } => {
                encoder.map(8 + u64::from(*deny_unhandled_throw))?;
                encoder.field(0)?;
                encoder.unsigned(1)?;
                encoder.field(1)?;
                coordinate.encode(encoder)?;
                encoder.field(2)?;
                encode_requested_kind(*requested_kind, encoder)?;
                encoder.field(3)?;
                encode_array(dependencies, encoder)?;
                encoder.field(4)?;
                sources.encode(encoder)?;
                encoder.field(5)?;
                encoder.array(u64::from(native.is_some()))?;
                if let Some(key) = native {
                    key.encode(encoder)?;
                }
                encoder.field(6)?;
                encoder.array(u64::from(tests.is_some()))?;
                if let Some(tests) = tests {
                    tests.encode(encoder)?;
                }
                encoder.field(7)?;
                encoder.bytes(input_root.as_os_str().as_encoded_bytes())?;
                if *deny_unhandled_throw {
                    encoder.field(8)?;
                    encoder.unsigned(1)?;
                }
                Ok(())
            }
            Self::SingleFile => {
                encoder.map(3)?;
                encoder.field(0)?;
                encoder.unsigned(2)?;
                encoder.field(1)?;
                ConeCoordinate::reserved_single_file().encode(encoder)?;
                encoder.field(2)?;
                scoop_identity::NormalizedSourcePath::single_file().encode(encoder)
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConeCompileCacheInputV1 {
    cone: ConeRecord,
    current_semantic: CurrentConeSemanticProjectionV1,
    sources: Vec<SourceCacheInputV1>,
    dependencies: Vec<CompileDependencyInputV1>,
    lir_target: TargetProfileFingerprint,
    backend: BackendProfileFingerprint,
    apple_minimum_os: Option<scoop_lir::DarwinPackedVersionV1>,
    optimization: scoop_lir::OptimizationMode,
    optimizer: scoop_mir::optimizer::OptimizerPolicy,
    debug_info: scoop_lir::DebugInfoLevel,
    receiver_profile: scoop_manifest::ReceiverProfile,
    export_ir: scoop_protocol::IrTemplateExport,
    instrumentation: scoop_profile::Instrumentation,
    profile_optimizations: scoop_profile::ProfileOptimizations,
    profile_use: Option<PathBuf>,
    purpose: CompilationPurpose,
}

impl ConeCompileCacheInputV1 {
    pub(crate) const fn new(
        cone: ConeRecord,
        current_semantic: CurrentConeSemanticProjectionV1,
        sources: Vec<SourceCacheInputV1>,
        dependencies: Vec<CompileDependencyInputV1>,
        lir_target: TargetProfileFingerprint,
        backend: BackendProfileFingerprint,
        apple_minimum_os: Option<scoop_lir::DarwinPackedVersionV1>,
    ) -> Self {
        Self {
            cone,
            current_semantic,
            sources,
            dependencies,
            lir_target,
            backend,
            apple_minimum_os,
            optimization: scoop_lir::OptimizationMode::Debug,
            optimizer: scoop_mir::optimizer::OptimizerPolicy::RELEASE,
            debug_info: scoop_lir::DebugInfoLevel::None,
            receiver_profile: scoop_manifest::ReceiverProfile::Off,
            export_ir: scoop_protocol::IrTemplateExport::Default,
            instrumentation: scoop_profile::Instrumentation::Off,
            profile_optimizations: scoop_profile::ProfileOptimizations::NONE,
            profile_use: None,
            purpose: CompilationPurpose::Production,
        }
    }

    pub(crate) fn with_optimization(mut self, mode: scoop_lir::OptimizationMode) -> Self {
        self.optimization = mode;
        self
    }

    pub(crate) fn with_receiver_profile(
        mut self,
        profile: &scoop_manifest::ReceiverProfile,
    ) -> Self {
        self.receiver_profile = profile.clone();
        self
    }

    pub(crate) fn with_optimizer(mut self, policy: scoop_mir::optimizer::OptimizerPolicy) -> Self {
        self.optimizer = policy;
        self
    }

    pub(crate) fn with_debug_info(mut self, level: scoop_lir::DebugInfoLevel) -> Self {
        self.debug_info = level;
        self
    }

    pub(crate) fn with_profile_optimizations(
        mut self,
        options: scoop_profile::ProfileOptimizations,
    ) -> Self {
        self.profile_optimizations = options;
        self
    }

    pub(crate) fn with_profile_use(mut self, path: Option<PathBuf>) -> Self {
        self.profile_use = path;
        self
    }

    pub(crate) fn with_instrumentation(mut self, mode: scoop_profile::Instrumentation) -> Self {
        self.instrumentation = mode;
        self
    }

    pub(crate) fn with_export_ir(mut self, mode: scoop_protocol::IrTemplateExport) -> Self {
        self.export_ir = mode;
        self
    }

    pub(crate) fn with_purpose(mut self, purpose: CompilationPurpose) -> Self {
        self.purpose = purpose;
        self
    }

    pub fn key(&self) -> Result<ConeCompileCacheKeyV1, HashError> {
        domain_separated_cbor_hash(CACHE_KEY_DOMAIN, self).map(ConeCompileCacheKeyV1::from_digest)
    }

    pub const fn cone(&self) -> &ConeRecord {
        &self.cone
    }

    pub const fn current_semantic(&self) -> &CurrentConeSemanticProjectionV1 {
        &self.current_semantic
    }

    pub fn sources(&self) -> &[SourceCacheInputV1] {
        &self.sources
    }

    pub fn dependencies(&self) -> &[CompileDependencyInputV1] {
        &self.dependencies
    }
}

impl WireEncode for ConeCompileCacheInputV1 {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        let release = self.optimization == scoop_lir::OptimizationMode::Release;
        let feedback = release && self.receiver_profile != scoop_manifest::ReceiverProfile::Off;
        encoder.map(15 + u64::from(release) + u64::from(feedback))?;
        encoder.field(1)?;
        encoder.unsigned(1)?;
        encoder.field(2)?;
        self.cone.encode(encoder)?;
        encoder.field(3)?;
        self.current_semantic.encode(encoder)?;
        encoder.field(4)?;
        encode_array(&self.sources, encoder)?;
        encoder.field(5)?;
        encode_array(&self.dependencies, encoder)?;
        encoder.field(6)?;
        self.lir_target.encode(encoder)?;
        encoder.field(7)?;
        self.backend.encode(encoder)?;
        encoder.field(8)?;
        self.optimization.encode(encoder)?;
        encoder.field(9)?;
        self.purpose.encode(encoder)?;
        encoder.field(10)?;
        self.debug_info.encode(encoder)?;
        encoder.field(11)?;
        encoder.unsigned(u64::from(
            self.apple_minimum_os.map_or(0, |version| version.packed()),
        ))?;
        if feedback {
            encoder.field(12)?;
            self.receiver_profile.encode(encoder)?;
        }
        encoder.field(13)?;
        self.export_ir.encode(encoder)?;
        encoder.field(14)?;
        self.instrumentation.encode(encoder)?;
        encoder.field(15)?;
        let bits = self.profile_optimizations.bits();
        if let Some(path) = &self.profile_use {
            encoder.array(1 + u64::from(bits != 0))?;
            encoder.bytes(path.as_os_str().as_encoded_bytes())?;
            if bits != 0 {
                encoder.unsigned(bits)?;
            }
        } else if bits != 0 {
            encoder.array(1)?;
            encoder.unsigned(bits)?;
        } else {
            encoder.array(0)?;
        }
        if release {
            encoder.field(16)?;
            self.optimizer.encode(encoder)?;
        }
        encoder.field(17)?;
        scoop_lir::RuntimeAbiContract.encode(encoder)
    }
}

fn encode_requested_kind(
    kind: RequestedConeKind,
    encoder: &mut Encoder,
) -> Result<(), scoop_wire::cbor::EncodeError> {
    encoder.unsigned(match kind {
        RequestedConeKind::Library => 1,
        RequestedConeKind::Executable => 2,
        RequestedConeKind::NativeApp => 3,
        RequestedConeKind::DynamicLibrary => 4,
    })
}

fn encode_array<T: WireEncode>(
    values: &[T],
    encoder: &mut Encoder,
) -> Result<(), scoop_wire::cbor::EncodeError> {
    encoder.array(values.len() as u64)?;
    for value in values {
        value.encode(encoder)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
