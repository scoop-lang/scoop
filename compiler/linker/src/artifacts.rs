use std::path::{Path, PathBuf};

use scoop_lir::ValidatedLirTargetSelection;
use scoop_slib::ProgramLinkClosure;
use scoop_toolchain::{FinalLinkOptions, ResolvedTargetProfile, ValidatedFinalLinkProfile};

use crate::{LinkError, ProgramLinkOutput, RuntimeObjectSet, error, link_program};

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests;

pub struct ArtifactLinkRequest {
    pub cache_dir: PathBuf,
    pub root_slib: PathBuf,
    pub dependency_slibs: Vec<PathBuf>,
    pub runtime_index: Option<PathBuf>,
    pub enable_gc_stress: bool,
    pub enable_startup_stats: bool,
    pub target: String,
    pub c_toolchain: scoop_toolchain::CToolchainOptions,
    pub final_link: scoop_toolchain::FinalLinkOptions,
    pub library_paths: Vec<PathBuf>,
    pub output: PathBuf,
}

impl ArtifactLinkRequest {
    pub fn link(&self) -> Result<ProgramLinkOutput, LinkError> {
        if let Some(scoop_lir::CompilationTarget::WasmGc(target)) =
            scoop_target_data::compilation_target(&self.target)
        {
            crate::check_wasm_link_options(
                &self.c_toolchain,
                &self.final_link,
                self.runtime_index.as_deref(),
                self.enable_gc_stress,
                self.enable_startup_stats,
            )?;
            let (root, deps) = open_inputs(&self.root_slib, &self.dependency_slibs, target.into())?;
            return crate::link_wasm(
                &root,
                &deps.iter().collect::<Vec<_>>(),
                target,
                &self.c_toolchain,
                crate::WasmInputs {
                    library_paths: &self.library_paths,
                    outputs: &[],
                    resources: &self.final_link.web_resources,
                },
                &self.output,
            );
        }
        let target = ResolvedTargetProfile::resolve_with(&self.target, &self.c_toolchain)
            .map_err(|cause| error(cause.code(), cause))?;
        let closure = read_program_artifacts(
            &self.root_slib,
            &self.dependency_slibs,
            target.lir_target_selection(),
        )?;
        let profile = resolve_program_link_profile(&closure, &target, &self.final_link)?;
        let runtime_index = match &self.runtime_index {
            Some(index) => index.clone(),
            None => {
                let sysroot =
                    scoop_toolchain::configured_sysroot_root(self.final_link.sysroot.clone())
                        .map_err(|cause| error(cause.code(), cause))?;
                scoop_toolchain::default_runtime_index(
                    &sysroot,
                    target.lir_target(),
                    self.enable_gc_stress,
                    self.enable_startup_stats,
                )
            }
        };
        let runtime = RuntimeObjectSet::read_index(
            &runtime_index,
            profile.target(),
            profile.startup_toolchain().profile(),
        )?;
        runtime.require_gc_stress(self.enable_gc_stress)?;
        runtime.require_startup_stats(self.enable_startup_stats)?;
        let mut linked = link_program(
            &closure,
            &runtime,
            &profile,
            crate::ProgramLinkOptions {
                keep_symbols: self.final_link.keep_symbols,
                emit_debug_file: self.final_link.emit_debug_file,
                enable_stack_trace: self.final_link.enable_stack_trace.unwrap_or(false),
                ..Default::default()
            },
            &self.library_paths,
            &self.output,
            &self.cache_dir,
        )?;
        linked.native_outputs = scoop_toolchain::native_output::deploy_native_resources(
            &linked.native_outputs,
            &linked.path,
            &self.cache_dir,
        )?;
        Ok(linked)
    }
}

pub fn read_program_artifacts(
    root: &Path,
    dependencies: &[PathBuf],
    target: ValidatedLirTargetSelection,
) -> Result<ProgramLinkClosure, LinkError> {
    let (root_file, dependency_files) = open_inputs(root, dependencies, target.into())?;
    let dependencies: Vec<_> = dependency_files.iter().collect();
    scoop_slib::read_program_link_closure(&root_file, &dependencies, target).map_err(|err| {
        error(
            err.code(),
            format!("program Link input {}: {err}", root.display()),
        )
    })
}

pub fn resolve_program_link_profile(
    closure: &ProgramLinkClosure,
    target: &ResolvedTargetProfile,
    options: &FinalLinkOptions,
) -> Result<ValidatedFinalLinkProfile, LinkError> {
    let mut options = options.clone();
    options.output_kind = match closure.root_kind() {
        scoop_slib::ConeKind::Executable => scoop_toolchain::FinalOutputKind::Executable,
        scoop_slib::ConeKind::NativeApp | scoop_slib::ConeKind::DynamicLibrary => {
            scoop_toolchain::FinalOutputKind::SharedLibrary
        }
        scoop_slib::ConeKind::Library => {
            return Err(error(
                scoop_source::DiagnosticCode::E2001,
                "final link requires executable or native-app root",
            ));
        }
    };
    let origins = closure
        .artifacts()
        .filter(|(artifact, _)| artifact.native_cxx())
        .map(|(artifact, _)| artifact.manifest().cone().coordinate().to_string())
        .collect::<Vec<_>>();
    if !origins.is_empty()
        && target.c_bridge_toolchain().native_environment()
            == scoop_target_data::NativeEnvironment::LinuxMusl
    {
        return Err(error(
            scoop_source::DiagnosticCode::E2301,
            format!(
                "C++ native runtime is not supported for Linux musl; required by {}",
                origins.join(", ")
            ),
        ));
    }
    let profile = target.final_link_with_cxx(&options, !origins.is_empty());
    profile.map_err(|mut err| {
        if !origins.is_empty() {
            err.0
                .push_str(&format!("; C++ required by {}", origins.join(", ")));
        }
        LinkError::from(err)
    })
}

fn open_inputs(
    root: &Path,
    dependencies: &[PathBuf],
    target: scoop_lir::CompilationTarget,
) -> Result<(scoop_slib::ArtifactFile, Vec<scoop_slib::ArtifactFile>), LinkError> {
    let read = |path: &Path| {
        scoop_slib::ArtifactFile::open(path, target).map_err(|err| {
            error(
                scoop_source::DiagnosticCode::E2201,
                format!("artifact {}: {err}", path.display()),
            )
        })
    };
    let root_file = read(root)?;
    let dependency_files = dependencies
        .iter()
        .map(|path| read(path))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((root_file, dependency_files))
}
