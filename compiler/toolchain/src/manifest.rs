//! Manifest parsing uses the driver's actual source-condition target catalog.

use scoop_lir::TargetProfileId;
use scoop_manifest::{
    LoadedConeManifest, ManifestParseError, ManifestRootError, ManifestRootLocator,
    ParsedConeManifest, SourceTarget,
};

pub use scoop_target_data::SOURCE_CATALOG_KEY;

const fn source_projection(target: scoop_target_data::TargetDefinition) -> SourceTarget<'static> {
    SourceTarget {
        id: target.selection.target().id(),
        triple: target.canonical(),
        os: target.source_os(),
        arch: target.source_arch(),
        env: target.env,
    }
}

pub const SOURCE_TARGETS: &[SourceTarget<'static>] = &{
    let catalog = scoop_target_data::TARGETS;
    let wasm = scoop_target_data::WASM32_GC;
    let mut targets = [SourceTarget {
        id: wasm.id,
        triple: wasm.canonical,
        os: wasm.os,
        arch: wasm.arch,
        env: wasm.environment,
    }; scoop_target_data::TARGETS.len() + 1];
    let mut index = 0;
    while index < catalog.len() {
        targets[index] = source_projection(catalog[index]);
        index += 1;
    }
    targets
};

pub fn check_manifest_target(
    manifest: &ParsedConeManifest,
    target: scoop_lir::CompilationTarget,
) -> Result<(), crate::ToolchainError> {
    let scoop_lir::CompilationTarget::WasmGc(profile) = target else {
        return Ok(());
    };
    let config = manifest.semantic();
    let reason = if config.requested_kind() == scoop_manifest::RequestedConeKind::NativeApp {
        "native-app"
    } else if config.native().has_inputs(profile.id) {
        "native sources or libraries"
    } else if !matches!(
        config.receiver_profile(),
        scoop_manifest::ReceiverProfile::Off
    ) {
        "receiver profiling"
    } else {
        return Ok(());
    };
    Err(crate::ToolchainError::new(
        scoop_source::DiagnosticCode::E2001,
        format!("Wasm GC does not support {reason}"),
    ))
}

pub fn parse_cone_manifest(source: &str) -> Result<ParsedConeManifest, ManifestParseError> {
    scoop_manifest::parse_cone_manifest(source, SOURCE_TARGETS)
}

pub fn load_cone_manifest(
    locator: &ManifestRootLocator,
) -> Result<LoadedConeManifest, ManifestRootError> {
    scoop_manifest::load_cone_manifest(locator, SOURCE_TARGETS)
}

pub fn source_target(id: TargetProfileId) -> Result<SourceTarget<'static>, crate::ToolchainError> {
    SOURCE_TARGETS
        .iter()
        .find(|target| target.id == id)
        .copied()
        .ok_or_else(|| {
            crate::ToolchainError::new(
                scoop_source::DiagnosticCode::E2301,
                format!(
                    "unsupported source target {}/{}",
                    id.canonical_name(),
                    id.major_version()
                ),
            )
        })
}
