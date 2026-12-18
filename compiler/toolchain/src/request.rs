//! Same-host compiler requests retain the selected native tool locators.
use scoop_protocol::{HostPathCarrier, TargetSelectionRequestV1};

use crate::{CToolchainOptions, ResolvedTargetProfile, ToolchainError};

impl CToolchainOptions {
    pub fn emscripten_driver(&self, cxx: bool) -> &std::path::Path {
        if cxx {
            self.cxx_compiler
                .as_deref()
                .unwrap_or_else(|| std::path::Path::new("em++"))
        } else {
            self.compiler
                .as_deref()
                .unwrap_or_else(|| std::path::Path::new("emcc"))
        }
    }

    pub fn has_machine_options(&self) -> bool {
        self.native_sysroot.is_some() || self.deployment.explicit_argument().is_some()
    }

    pub fn request(&self, triple: String) -> Result<TargetSelectionRequestV1, ToolchainError> {
        let path = |value: &Option<std::path::PathBuf>| {
            value
                .as_deref()
                .map(|p| {
                    let p = if p.components().count() > 1 {
                        std::path::absolute(p).map_err(|e| {
                            ToolchainError::new(scoop_source::DiagnosticCode::E2201, e.to_string())
                        })?
                    } else {
                        p.to_owned()
                    };
                    HostPathCarrier::from_path(&p).map_err(|e| {
                        ToolchainError::new(scoop_source::DiagnosticCode::ICE2501, e.to_string())
                    })
                })
                .transpose()
        };
        let minimum = match crate::select_compilation_target(&triple)? {
            scoop_lir::CompilationTarget::Native(selection) => {
                self.deployment.minimum_os(selection.target())?
            }
            scoop_lir::CompilationTarget::WasmGc(_) => {
                if self.has_machine_options() {
                    return Err(ToolchainError::new(
                        scoop_source::DiagnosticCode::E2001,
                        "Wasm GC does not accept native sysroot or deployment options".into(),
                    ));
                }
                None
            }
        };
        Ok(TargetSelectionRequestV1::new(triple)
            .map_err(|error| {
                ToolchainError::new(scoop_source::DiagnosticCode::E2301, error.to_string())
            })?
            .with_apple_minimum_os(minimum)
            .with_native_toolchain(
                path(&self.compiler)?,
                path(
                    &self
                        .native_sysroot
                        .as_deref()
                        .map(std::path::absolute)
                        .transpose()
                        .map_err(|e| {
                            ToolchainError::new(scoop_source::DiagnosticCode::E2201, e.to_string())
                        })?,
                )?,
                path(&self.cxx_compiler)?,
            )
            .with_sysroot(path(
                &self
                    .sysroot
                    .as_deref()
                    .map(std::path::absolute)
                    .transpose()
                    .map_err(|e| {
                        ToolchainError::new(scoop_source::DiagnosticCode::E2201, e.to_string())
                    })?,
            )?))
    }

    pub fn from_request(request: &TargetSelectionRequestV1) -> Result<Self, ToolchainError> {
        let path = |value: Option<&HostPathCarrier>| {
            value
                .map(HostPathCarrier::to_path_buf)
                .transpose()
                .map_err(|error| {
                    ToolchainError::new(scoop_source::DiagnosticCode::E2502, error.to_string())
                })
        };
        let deployment = match request.apple_minimum_os() {
            Some(version) => {
                let target = crate::select_target(request.canonical_triple())?;
                crate::AppleDeploymentOptions::for_platform(
                    crate::c_bridge::apple_platform(target.target())?,
                    version,
                )
            }
            None => Default::default(),
        };
        Ok(Self {
            deployment,
            compiler: path(request.compiler())?,
            cxx_compiler: path(request.cxx_compiler())?,
            native_sysroot: path(request.native_sysroot())?,
            sysroot: path(request.sysroot())?,
        })
    }
}

impl ResolvedTargetProfile {
    pub fn resolve_request(request: &TargetSelectionRequestV1) -> Result<Self, ToolchainError> {
        if let Some(bytes) = request.resolved_toolchain() {
            let record: crate::native_invocation::ResolvedInvocation =
                serde_json::from_slice(bytes).map_err(|e| {
                    ToolchainError::new(
                        scoop_source::DiagnosticCode::E2502,
                        format!("C toolchain request: {e}"),
                    )
                })?;
            return record.into_target(request.canonical_triple(), request.apple_minimum_os());
        }
        Self::resolve_with(
            request.canonical_triple(),
            &CToolchainOptions::from_request(request)?,
        )
    }

    pub fn child_request(&self) -> Result<TargetSelectionRequestV1, ToolchainError> {
        let request =
            TargetSelectionRequestV1::new(self.canonical_triple().to_owned()).map_err(|error| {
                ToolchainError::new(scoop_source::DiagnosticCode::ICE2501, error.to_string())
            })?;
        let record = crate::native_invocation::ResolvedInvocation::from_target(self)?;
        Ok(request
            .with_apple_minimum_os(self.apple_minimum_os())
            .with_resolved_toolchain(serde_json::to_vec(&record).map_err(|e| {
                ToolchainError::new(
                    scoop_source::DiagnosticCode::ICE2501,
                    format!("C toolchain request: {e}"),
                )
            })?))
    }
}
