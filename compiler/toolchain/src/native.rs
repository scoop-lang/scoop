//! Native preprocessing and ordinary reusable object builds.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::ValidatedCBridgeToolchainInvocation;
use scoop_lir::{OptimizationMode, TargetProfileId};
use scoop_manifest::{ConeRelativePath, LoadedConeManifest, NativeConfig, NativeSourceLanguage};
use scoop_wire::Digest256;

use crate::ToolchainError;

/// The C, C++ and final SDK invocations must agree on the exception proposal.
pub fn emscripten_flags(cxx: bool) -> [&'static str; 2] {
    [
        if cxx {
            "-fwasm-exceptions"
        } else {
            "-sSUPPORT_LONGJMP=wasm"
        },
        "-sWASM_LEGACY_EXCEPTIONS=0",
    ]
}

mod command;
mod includes;
pub use includes::strip_native_include_observations;
mod objects;
pub use objects::{
    PreparedNativeObjects, native_configuration_key, prepare_native_objects, prepare_wasm_objects,
    selected_native_object_sources,
};
mod paths;
mod prepare;
mod toolchain;
pub use toolchain::NativeToolchain;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeSourceInput {
    path: ConeRelativePath,
    language: NativeSourceLanguage,
    preprocessed: Arc<[u8]>,
}

impl NativeSourceInput {
    pub fn new(
        path: ConeRelativePath,
        language: NativeSourceLanguage,
        preprocessed: Arc<[u8]>,
    ) -> Self {
        Self {
            path,
            language,
            preprocessed,
        }
    }

    pub fn path(&self) -> &ConeRelativePath {
        &self.path
    }

    pub fn language(&self) -> NativeSourceLanguage {
        self.language
    }

    pub fn preprocessed(&self) -> &[u8] {
        &self.preprocessed
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PreparedNativeInputs {
    units: Vec<NativeSourceInput>,
    observed_paths: BTreeSet<PathBuf>,
}

impl PreparedNativeInputs {
    pub fn units(&self) -> &[NativeSourceInput] {
        &self.units
    }
}

pub fn prepare_native_inputs(
    manifest: &LoadedConeManifest,
    target: TargetProfileId,
    compiler: &ValidatedCBridgeToolchainInvocation,
    optimization: OptimizationMode,
    sysroot: &Path,
    scratch: &Path,
) -> Result<PreparedNativeInputs, ToolchainError> {
    let compiler = NativeToolchain::resolve(compiler, manifest)?;
    prepare::prepare(manifest, target, &compiler, optimization, sysroot, scratch)
}

pub fn compile_native_source(
    input: &NativeSourceInput,
    config: &NativeConfig,
    compiler: &NativeToolchain,
    optimization: OptimizationMode,
    output: &Path,
) -> Result<(), ToolchainError> {
    command::compile(input, config, compiler, optimization, output)
}

fn split_sections(target: scoop_lir::LirTargetProfile, optimization: OptimizationMode) -> bool {
    optimization == OptimizationMode::Release
        && matches!(
            target.native_object_format(),
            scoop_lir::NativeObjectFormat::Elf64 | scoop_lir::NativeObjectFormat::Coff64
        )
}

fn error(code: scoop_source::DiagnosticCode, error: impl std::fmt::Display) -> ToolchainError {
    ToolchainError::new(code, format!("native compilation: {error}"))
}
