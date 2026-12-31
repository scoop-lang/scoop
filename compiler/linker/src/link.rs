use scoop_process::CommandExt;
use std::io::Write;
use std::path::{Path, PathBuf};

use scoop_slib::ProgramLinkClosure;
use scoop_toolchain::ValidatedFinalLinkProfile;
use scoop_wire::{Digest256, Encoder, WireEncode, domain_separated_cbor_hash, sha256};

use crate::{LinkError, RuntimeObjectSet, error, program::ProgramInputs, startup::StartupObject};

mod archive;
mod darwin;
mod debug;
pub use debug::{DebugFile, replace_bundle};
mod elf;
mod pe;
mod response;
mod shared;
mod wasi;

#[cfg(all(test, target_os = "macos"))]
mod swift_tests;
#[cfg(all(test, unix))]
mod tests;
#[cfg(all(test, windows, target_arch = "x86_64"))]
mod windows_tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResolvedLinkPlanFingerprint(Digest256);
impl ResolvedLinkPlanFingerprint {
    pub const fn as_array(&self) -> &[u8; 32] {
        self.0.as_array()
    }
    pub const fn from_array(bytes: [u8; 32]) -> Self {
        Self(Digest256::from_array(bytes))
    }
}
impl std::fmt::Display for ResolvedLinkPlanFingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ProgramLinkOptions<'a> {
    pub function_order: &'a [String],
    pub native_outputs: &'a [scoop_toolchain::NativeLibraryOutput],
    pub keep_symbols: bool,
    pub emit_debug_file: bool,
    pub enable_stack_trace: bool,
}

#[derive(Debug)]
pub struct ProgramLinkOutput {
    pub shared_files: Vec<PathBuf>,
    pub layout: crate::OutputLayout,
    pub path: PathBuf,
    pub debug_file: Option<DebugFile>,
    pub import_library: Option<PathBuf>,
    pub fingerprint: ResolvedLinkPlanFingerprint,
    pub plan_dump: String,
    /// Actual native files and lookup candidates used by this link.
    pub input_paths: Vec<PathBuf>,
    pub native_outputs: Vec<scoop_toolchain::NativeLibraryOutput>,
}

pub fn link_program(
    closure: &ProgramLinkClosure,
    runtime: &RuntimeObjectSet,
    profile: &ValidatedFinalLinkProfile,
    options: ProgramLinkOptions<'_>,
    library_paths: &[PathBuf],
    output: &Path,
    cache: &Path,
) -> Result<ProgramLinkOutput, LinkError> {
    let inputs = ProgramInputs::new(
        closure,
        runtime,
        profile,
        library_paths,
        options.native_outputs,
    )?;
    link_inputs(closure, runtime, profile, options, &inputs, output, cache)
}

fn link_inputs(
    closure: &ProgramLinkClosure,
    runtime: &RuntimeObjectSet,
    profile: &ValidatedFinalLinkProfile,
    options: ProgramLinkOptions<'_>,
    inputs: &ProgramInputs<'_>,
    output: &Path,
    cache: &Path,
) -> Result<ProgramLinkOutput, LinkError> {
    let output = std::path::absolute(output)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let parent = output.parent().ok_or_else(|| {
        error(
            scoop_source::DiagnosticCode::E2020,
            "final output has no parent directory",
        )
    })?;
    std::fs::create_dir_all(parent)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let directory = tempfile::Builder::new()
        .prefix(".scoop-link-")
        .tempdir_in(parent)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let modules = crate::startup::ModuleImages::new(closure, inputs, profile)?;
    let startup = StartupObject::build(
        inputs,
        modules.as_ref(),
        profile,
        options.enable_stack_trace,
        directory.path(),
    )?;
    let (cone_objects, native_objects) = inputs.objects.split_at(inputs.runtime_position);
    let mut shared_files = Vec::new();
    let archives = if modules.is_some() {
        Vec::new()
    } else {
        let mut archives =
            archive::build(profile.target(), Some(&startup.bytes), cone_objects, cache)?;
        archives.push(runtime.archive_path().to_owned());
        if !native_objects.is_empty() {
            archives.extend(archive::build(
                profile.target(),
                None,
                native_objects,
                cache,
            )?);
        }
        archives
    };
    let basename = output.file_name().ok_or_else(|| {
        error(
            scoop_source::DiagnosticCode::E2020,
            "final output has no basename",
        )
    })?;
    let candidate = directory.path().join(basename);
    let mut component_debug = None;
    let is_component = matches!(profile, ValidatedFinalLinkProfile::Wasi(wasi) if wasi.component_export().is_some());
    let debug_tools = (options.emit_debug_file && !is_component)
        .then(|| {
            scoop_toolchain::NativeDebugTools::resolve(profile.target()).map_err(LinkError::from)
        })
        .transpose()?;
    let candidate_pdb = (options.emit_debug_file
        && matches!(profile, ValidatedFinalLinkProfile::Windows(_)))
    .then(|| scoop_toolchain::DebugFileKind::Pdb.output_path(&candidate));
    let retain_symbols = options.keep_symbols || options.emit_debug_file;
    let dead_strip = profile
        .output_kind()
        .dead_strip(profile.target(), retain_symbols);
    // Windows can reject a deeply nested cache as the linker's working directory.
    let elf_scratch = if cfg!(windows)
        && matches!(
            profile,
            ValidatedFinalLinkProfile::Linux(_) | ValidatedFinalLinkProfile::MobileElf(_)
        ) {
        Some(
            tempfile::Builder::new()
                .prefix("scoop-elf-")
                .tempdir()
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?,
        )
    } else {
        None
    };
    let elf_directory = elf_scratch
        .as_ref()
        .map_or(directory.path(), |scratch| scratch.path());
    let mut link_input_paths = Vec::new();
    let function_order: Vec<_> = options
        .function_order
        .iter()
        .map(|symbol| inputs.symbol(symbol))
        .filter(|sym| {
            matches!(
                inputs.definitions.get(sym),
                Some(crate::program::DefinitionOwner::Scoop(_))
            )
        })
        .collect();
    match profile {
        _ if let Some(modules) = &modules => {
            shared_files = shared::link(
                closure,
                inputs,
                runtime,
                &startup.bytes,
                modules,
                profile,
                &candidate,
                cache,
                candidate_pdb.as_deref(),
                options.keep_symbols,
                &mut link_input_paths,
            )?;
        }
        ValidatedFinalLinkProfile::Darwin(_) => darwin::link(
            profile,
            inputs,
            &archives,
            &candidate,
            retain_symbols,
            dead_strip,
            &function_order,
        )?,
        ValidatedFinalLinkProfile::Wasi(wasi) => {
            component_debug = wasi::link(wasi, directory.path(), &candidate, &archives, options)?;
        }
        ValidatedFinalLinkProfile::Linux(linux) => {
            let mut command = linux
                .command(elf_directory, &candidate)
                .map_err(|cause| error(cause.code(), cause))?;
            elf::append_inputs(
                &mut command,
                inputs,
                elf_directory,
                &archives,
                retain_symbols,
                dead_strip,
            )?;
            linux.append_system_libraries(&mut command);
            elf::run(&mut command)?;
        }
        ValidatedFinalLinkProfile::MobileElf(mobile) => {
            let mut command = mobile
                .command(elf_directory, &candidate)
                .map_err(|cause| error(cause.code(), cause))?;
            elf::append_inputs(
                &mut command,
                inputs,
                elf_directory,
                &archives,
                retain_symbols,
                dead_strip,
            )?;
            mobile.append_system_libraries(&mut command);
            elf::run(&mut command)?;
        }
        ValidatedFinalLinkProfile::Windows(windows) => {
            link_input_paths = pe::link(
                windows,
                inputs,
                &archives,
                &candidate,
                candidate_pdb.as_deref(),
                options.keep_symbols,
                None,
            )?;
        }
    }
    let debug_file = debug_tools
        .as_ref()
        .map(|tools| debug::generate(tools, &candidate, options.keep_symbols))
        .transpose()?
        .or(component_debug);
    let profile_fingerprint = profile
        .fingerprint()
        .map_err(|cause| error(cause.code(), cause))?;
    let fingerprint = ResolvedLinkPlanFingerprint(
        domain_separated_cbor_hash(
            "scoop-resolved-link-plan-v14",
            &Plan {
                closure,
                runtime,
                inputs,
                startup: &startup,
                profile: profile_fingerprint,
                function_order: &function_order,
                keep_symbols: options.keep_symbols,
                dead_strip,
                debug_basename: (options.emit_debug_file
                    || profile.output_kind() == scoop_toolchain::FinalOutputKind::SharedLibrary)
                    .then_some(basename),
            },
        )
        .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?,
    );
    let plan_dump = dump(
        closure,
        runtime,
        inputs,
        &startup,
        modules.as_ref(),
        profile,
        options.keep_symbols,
    );
    let import_library = match profile {
        ValidatedFinalLinkProfile::Windows(windows) => windows
            .import_library_path(&candidate)
            .map(|candidate_library| {
                let destination = windows
                    .import_library_path(&output)
                    .expect("DLL profile has an import library");
                std::fs::rename(&candidate_library, &destination)
                    .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
                Ok::<_, LinkError>(destination)
            })
            .transpose()?,
        _ => None,
    };
    let debug_file = debug_file
        .map(|file| {
            let path = file.kind.output_path(&output);
            match file.kind {
                scoop_toolchain::DebugFileKind::Dsym => replace_bundle(&file.path, &path),
                scoop_toolchain::DebugFileKind::Wasm
                | scoop_toolchain::DebugFileKind::Elf
                | scoop_toolchain::DebugFileKind::Pdb => std::fs::rename(&file.path, &path),
            }
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
            Ok::<_, LinkError>(DebugFile {
                kind: file.kind,
                path,
            })
        })
        .transpose()?;
    for file in &mut shared_files {
        let destination = parent.join(file.file_name().expect("shared output name"));
        std::fs::rename(&*file, &destination)
            .map_err(|e| error(scoop_source::DiagnosticCode::E2201, e))?;
        *file = destination;
    }
    std::fs::rename(candidate, &output).map_err(|err| {
        error(
            scoop_source::DiagnosticCode::E2201,
            format!("cannot publish final output {}: {err}", output.display()),
        )
    })?;
    Ok(ProgramLinkOutput {
        shared_files,
        layout: crate::OutputLayout::File,
        native_outputs: inputs.native_outputs.clone(),
        path: output,
        debug_file,
        import_library,
        fingerprint,
        plan_dump,
        input_paths: inputs
            .native
            .input_paths()
            .into_iter()
            .chain(inputs.namespace.input_paths())
            .chain(link_input_paths)
            .collect(),
    })
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), LinkError> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    file.write_all(bytes)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))
}

struct Plan<'a> {
    function_order: &'a [String],
    closure: &'a ProgramLinkClosure,
    runtime: &'a RuntimeObjectSet,
    inputs: &'a ProgramInputs<'a>,
    startup: &'a StartupObject,
    profile: Digest256,
    keep_symbols: bool,
    dead_strip: bool,
    debug_basename: Option<&'a std::ffi::OsStr>,
}
impl WireEncode for Plan<'_> {
    fn encode(&self, e: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        e.map(13 + u64::from(!self.function_order.is_empty()))?;
        e.field(1)?;
        self.closure.root().encode(e)?;
        e.field(2)?;
        e.array(self.closure.artifacts().len() as u64)?;
        for (artifact, symbols) in self.closure.artifacts() {
            e.array(2)?;
            artifact.identity().encode(e)?;
            symbols.code_fingerprint().encode(e)?;
        }
        e.field(3)?;
        self.runtime.fingerprint().digest().encode(e)?;
        e.field(4)?;
        self.profile.encode(e)?;
        e.field(5)?;
        e.array(2)?;
        e.text(&self.startup.source)?;
        sha256(&self.startup.bytes).encode(e)?;
        e.field(6)?;
        e.array(self.inputs.objects.len() as u64)?;
        for input in &self.inputs.objects {
            e.array(2)?;
            e.text(&input.origin.to_string())?;
            input.digest().encode(e)?;
        }
        e.field(7)?;
        e.array(2)?;
        e.text(&self.inputs.string_target)?;
        e.text(&self.inputs.symbol("scoop_td_String"))?;
        e.field(8)?;
        self.inputs.native.encode(e)?;
        e.field(9)?;
        self.inputs.namespace.encode(e)?;
        e.field(10)?;
        e.unsigned(u64::from(self.keep_symbols))?;
        e.field(11)?;
        e.array(u64::from(self.debug_basename.is_some()))?;
        if let Some(name) = self.debug_basename {
            e.bytes(name.as_encoded_bytes())?;
        }
        e.field(12)?;
        self.inputs.windows_subsystem.encode(e)?;
        e.field(13)?;
        e.unsigned(u64::from(self.dead_strip))?;
        if !self.function_order.is_empty() {
            e.field(14)?;
            e.array(self.function_order.len() as u64)?;
            for symbol in self.function_order {
                e.text(symbol)?;
            }
        }
        Ok(())
    }
}

fn dump(
    closure: &ProgramLinkClosure,
    runtime: &RuntimeObjectSet,
    inputs: &ProgramInputs<'_>,
    startup: &StartupObject,
    modules: Option<&crate::startup::ModuleImages>,
    profile: &ValidatedFinalLinkProfile,
    keep_symbols: bool,
) -> String {
    let mut text = format!(
        "program-link v3\nsymbols={}\n",
        if keep_symbols { "keep" } else { "strip" }
    );
    for (artifact, symbols) in closure.artifacts() {
        text.push_str(&format!(
            "cone {} kind={:?} objects={}\n",
            artifact.manifest().cone().coordinate(),
            artifact.manifest().cone().kind(),
            symbols
                .members()
                .iter()
                .map(|object| {
                    let cone = artifact.identity();
                    let member = object.member();
                    match modules {
                        None => usize::from(inputs.selected.contains(cone, member)),
                        Some(modules) => modules
                            .groups
                            .iter()
                            .filter(|g| {
                                g.cones.contains(&cone) && g.selected.contains(cone, member)
                            })
                            .count(),
                    }
                })
                .sum::<usize>()
        ));
    }
    text.push_str(&format!(
        "runtime objects={}\nimages={} root={}\nalias {} -> {}\n",
        runtime.objects().len(),
        modules.map_or(inputs.images.len(), |m| m.count()),
        inputs.root,
        inputs.symbol("scoop_td_String"),
        inputs.string_target
    ));
    text.push_str(match profile {
        ValidatedFinalLinkProfile::Wasi(_) => "link inputs: WASI command, cone/member order, runtime, libc, builtins\n",
        ValidatedFinalLinkProfile::Darwin(_) => "link inputs: startup, cone/member order, runtime/object order, libSystem\n",
        ValidatedFinalLinkProfile::Linux(_) | ValidatedFinalLinkProfile::MobileElf(_) => "link inputs: startup, cone/member order, runtime/object order, native CRT/libc/LLVM unwind\n",
        ValidatedFinalLinkProfile::Windows(_) => "link inputs: Unicode startup, cone/member order, runtime/object order, COFF/import libraries, selected Windows CRT/LLVM unwind\n",
    });
    text.push_str(&inputs.native.dump());
    text.push_str(&inputs.namespace.dump());
    text.push_str("startup object references:\n");
    for symbol in &startup.references {
        text.push_str(&format!("  {symbol}\n"));
    }
    text.push_str(&startup.source);
    text
}
