use super::*;
use scoop_toolchain::WindowsFinalLinkProfile;

pub(super) struct Component<'a> {
    pub exports: Option<&'a str>,
    pub images: &'a Path,
    pub imports: Vec<PathBuf>,
    pub runtime: bool,
}

pub(super) fn link(
    profile: &WindowsFinalLinkProfile,
    inputs: &ProgramInputs<'_>,
    archives: &[PathBuf],
    candidate: &Path,
    pdb: Option<&Path>,
    keep_symbols: bool,
    component: Option<Component<'_>>,
) -> Result<Vec<PathBuf>, LinkError> {
    let crate::namespace::NativeNamespace::Coff(namespace) = &inputs.namespace else {
        return Err(error(
            scoop_source::DiagnosticCode::ICE2201,
            "PE link requires a COFF namespace",
        ));
    };
    // CreateProcessW can reject a deeply nested cache or output directory as
    // its working directory. Keep the short response name independent of it.
    let scratch = tempfile::Builder::new()
        .prefix("scoop-pe-")
        .tempdir()
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let directory = scratch.path();
    let mut paths = archives.to_vec();
    let mut arguments: Vec<_> = archives
        .iter()
        .flat_map(|archive| profile.whole_archive_arguments(archive))
        .collect();
    if let Some(module) = &component {
        arguments.push(module.images.as_os_str().to_owned());
        paths.push(module.images.to_owned());
        arguments.extend(module.imports.iter().map(|p| p.as_os_str().to_owned()));
        paths.extend(module.imports.iter().cloned());
    }
    let selected = namespace.selected();
    for file in inputs
        .native
        .ordered_files()
        .into_iter()
        .filter(|file| selected.contains(&file.id))
    {
        let id = file.id;
        let path = directory.join(format!("{id}.lib"));
        write_new(&path, &file.bytes[file.slice.clone()])?;
        arguments.push(path.as_os_str().to_owned());
        paths.push(path);
    }
    response::write_linker_arguments(
        directory,
        arguments.iter().map(|argument| argument.as_os_str()),
        cfg!(windows) || profile.microsoft(),
    )?;
    let module_exports = component.as_ref().and_then(|m| m.exports);
    let mut command = if let Some(exports) = module_exports {
        profile.module_command(directory, candidate, exports)
    } else if profile.import_library_path(candidate).is_some() {
        profile.command(directory, candidate)
    } else {
        profile.command_with_subsystem(directory, candidate, inputs.windows_subsystem)
    }
    .map_err(|cause| error(cause.code(), cause))?;
    if component.as_ref().is_some_and(|module| !module.runtime) {
        profile.configure_shared_imports(&mut command)?;
    }
    profile.append_system_libraries(&mut command);
    profile.configure_outputs(&mut command, pdb, keep_symbols);
    if profile.microsoft() {
        profile.linker_arg(&mut command, format!("@{}", response::FILE_NAME));
    } else {
        // Keep the response file for LLD's host quoting rules. A standalone
        // @ argument is expanded earlier by Clang's GNU response parser.
        command.arg(format!("-Wl,@{}", response::FILE_NAME));
    }
    if component.as_ref().is_none_or(|module| module.runtime) {
        let argument = format!(
            "/alternatename:{}={}",
            inputs.symbol("scoop_td_String"),
            inputs.string_target
        );
        profile.linker_arg(
            &mut command,
            if profile.microsoft() {
                argument
            } else {
                format!("--Xlink={argument}")
            },
        );
    }
    profile.trace(&mut command);
    let output = command.scoop_output().map_err(|err| {
        error(
            scoop_source::DiagnosticCode::E2202,
            format!("cannot start PE linker: {err}"),
        )
    })?;
    if !output.status.success() {
        return Err(error(
            scoop_source::DiagnosticCode::E2304,
            format!(
                "PE linker failed: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        ));
    }
    if module_exports.is_none() && profile.import_library_path(candidate).is_some() {
        use object::Object;
        let bytes = std::fs::read(candidate)
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
        let image = object::File::parse(bytes.as_slice())
            .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2302, cause))?;
        let exports = image
            .exports()
            .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2302, cause))?;
        if exports.len() != 1 || exports[0].name() != b"scoop_app_init" {
            return Err(error(
                scoop_source::DiagnosticCode::E2305,
                "native-app DLL must export only scoop_app_init",
            )
            .with_help(
                scoop_source::DiagnosticCode::H2303,
                "remove explicit native exports",
            ));
        }
    }
    Ok(profile.traced_inputs(&output, directory, &paths))
}
