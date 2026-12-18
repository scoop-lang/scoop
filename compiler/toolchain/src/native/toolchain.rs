use std::process::Command;

use scoop_manifest::NativeSourceLanguage;

use super::*;
use crate::ValidatedCxxToolchain;
use crate::native_driver::{NativeDriver, NativeDriverKind};

pub struct NativeToolchain(Driver);

enum Driver {
    Machine(Box<MachineDrivers>),
    Emscripten(scoop_lir::wasm::GcTarget, crate::CToolchainOptions),
}

struct MachineDrivers {
    c: ValidatedCBridgeToolchainInvocation,
    cxx: Option<ValidatedCxxToolchain>,
    windows_c: Option<NativeDriver>,
}

impl NativeToolchain {
    pub fn prepare(
        &self,
        manifest: &LoadedConeManifest,
        optimization: OptimizationMode,
        sysroot: &Path,
        scratch: &Path,
    ) -> Result<PreparedNativeInputs, ToolchainError> {
        prepare::prepare(manifest, self.id(), self, optimization, sysroot, scratch)
    }

    pub fn resolve(
        c: &ValidatedCBridgeToolchainInvocation,
        manifest: &LoadedConeManifest,
    ) -> Result<Self, ToolchainError> {
        Self::resolve_with(c, manifest, None, None)
    }

    pub fn resolve_target(
        target: &crate::ResolvedTargetProfile,
        manifest: &LoadedConeManifest,
    ) -> Result<Self, ToolchainError> {
        Self::resolve_with(
            target.c_bridge_toolchain(),
            manifest,
            target.native_c_driver(),
            target.native_cxx_driver(),
        )
    }

    pub fn resolve_with(
        c: &ValidatedCBridgeToolchainInvocation,
        manifest: &LoadedConeManifest,
        selected_c: Option<&Path>,
        selected_cxx: Option<&Path>,
    ) -> Result<Self, ToolchainError> {
        let cxx = manifest
            .parsed()
            .semantic()
            .native()
            .cxx(c.profile().contract().target().id());
        let windows_c = Self::needs_windows_c(c, manifest)?
            .then(|| {
                let default =
                    crate::windows_native::paired_driver(c, NativeSourceLanguage::C, selected_c);
                NativeDriver::from_discovery(crate::windows_native::discover(
                    c,
                    NativeSourceLanguage::C,
                    &default,
                )?)
            })
            .transpose()?;
        let paired_cxx = crate::windows_native::is_windows_target(c).then(|| {
            crate::windows_native::paired_driver(c, NativeSourceLanguage::Cxx, selected_c)
        });
        Ok(Self(Driver::Machine(Box::new(MachineDrivers {
            c: c.clone(),
            windows_c,
            cxx: cxx
                .then(|| {
                    ValidatedCxxToolchain::resolve_with(c, selected_cxx.or(paired_cxx.as_deref()))
                })
                .transpose()
                .map_err(|err| {
                    ToolchainError::new(
                        err.code(),
                        format!("{err}; C++ required by {}", manifest.coordinate()),
                    )
                })?,
        }))))
    }

    pub(super) fn emscripten(
        profile: scoop_lir::wasm::GcTarget,
        tools: &crate::CToolchainOptions,
    ) -> Self {
        Self(Driver::Emscripten(profile, tools.clone()))
    }

    pub(super) fn id(&self) -> TargetProfileId {
        match &self.0 {
            Driver::Machine(drivers) => drivers.c.target().id(),
            Driver::Emscripten(profile, _) => profile.id,
        }
    }

    pub(super) fn kind(&self, language: NativeSourceLanguage) -> NativeDriverKind {
        let Driver::Machine(drivers) = &self.0 else {
            return NativeDriverKind::Gnu;
        };
        match language {
            NativeSourceLanguage::ObjectiveC => NativeDriverKind::Gnu,
            NativeSourceLanguage::C => drivers
                .windows_c
                .as_ref()
                .map_or(NativeDriverKind::Gnu, NativeDriver::kind),
            NativeSourceLanguage::Cxx => drivers
                .cxx
                .as_ref()
                .map_or(NativeDriverKind::Gnu, ValidatedCxxToolchain::kind),
        }
    }

    fn needs_windows_c(
        c: &ValidatedCBridgeToolchainInvocation,
        manifest: &LoadedConeManifest,
    ) -> Result<bool, ToolchainError> {
        if !crate::windows_native::is_windows_target(c) {
            return Ok(false);
        }
        let config = manifest.parsed().semantic().native();
        let target_facts = crate::manifest::source_target(c.target().id())?;
        for source in config
            .sources()
            .iter()
            .filter(|s| s.predicate().matches(c.target().id()))
        {
            if config
                .source_language(source.path(), target_facts)
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2017, cause))?
                == NativeSourceLanguage::C
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn machine(&self) -> Option<&ValidatedCBridgeToolchainInvocation> {
        match &self.0 {
            Driver::Machine(drivers) => Some(&drivers.c),
            Driver::Emscripten(..) => None,
        }
    }

    pub(super) fn command(
        &self,
        language: NativeSourceLanguage,
        preprocessed: bool,
    ) -> Result<Command, ToolchainError> {
        let drivers = match &self.0 {
            Driver::Machine(drivers) => drivers,
            Driver::Emscripten(_, tools) => {
                return Ok(Command::new(
                    tools.emscripten_driver(language == NativeSourceLanguage::Cxx),
                ));
            }
        };
        match language {
            NativeSourceLanguage::C => Ok(drivers.windows_c.as_ref().map_or_else(
                || drivers.c.driver_command(),
                |driver| driver.command(&drivers.c, language, preprocessed),
            )),
            NativeSourceLanguage::ObjectiveC => Ok(drivers.c.driver_command()),
            NativeSourceLanguage::Cxx => drivers
                .cxx
                .as_ref()
                .map(|cxx| cxx.command_for_input(&drivers.c, preprocessed))
                .ok_or_else(|| {
                    error(
                        scoop_source::DiagnosticCode::E2017,
                        "C++ translation unit requires native.cxx = true",
                    )
                }),
        }
    }
}
