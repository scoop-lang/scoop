use super::*;

pub(super) fn link(
    profile: &ValidatedFinalLinkProfile,
    inputs: &ProgramInputs<'_>,
    archives: &[PathBuf],
    candidate: &Path,
    keep_symbols: bool,
    dead_strip: bool,
    function_order: &[String],
) -> Result<(), LinkError> {
    let directory = candidate
        .parent()
        .expect("candidate is inside the link directory");
    let namespace = inputs.namespace.darwin()?;
    let sdk = directory.join("sdk");
    std::fs::create_dir(&sdk).map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let mut stubs = std::collections::BTreeMap::new();
    for (id, bytes) in &namespace.providers.stubs {
        let path = directory.join(format!("dynamic-{id}.tbd"));
        write_new(&path, bytes)?;
        stubs.insert(path, namespace.providers.providers[id].install_name.clone());
    }
    let ValidatedFinalLinkProfile::Darwin(darwin) = profile else {
        return Err(error(
            scoop_source::DiagnosticCode::ICE2201,
            "Darwin linking requires its selected target profile",
        ));
    };
    let mut command = darwin
        .command(&sdk, directory, candidate)
        .map_err(|cause| error(cause.code(), cause))?;
    // Bundle tools may extend load paths on deployment copies.
    darwin.linker_argument(&mut command, "-headerpad_max_install_names");
    // Native member autolinks were resolved to these exact inputs above.
    darwin.linker_argument(&mut command, "-ignore_auto_link");
    if !keep_symbols {
        darwin.linker_argument(&mut command, "-x");
        darwin.linker_argument(&mut command, "-S");
    }

    if dead_strip {
        darwin.linker_argument(&mut command, "-dead_strip");
    }

    if !function_order.is_empty() {
        let order_file = directory.join("profile.order");
        write_new(&order_file, function_order.join("\n").as_bytes())?;
        darwin.linker_argument(&mut command, "-order_file");
        darwin.linker_argument(&mut command, order_file);
    }

    for archive in archives {
        darwin.linker_argument(&mut command, "-force_load");
        darwin.linker_argument(&mut command, archive);
    }
    for argument in ["-alias", &inputs.string_target, "_scoop_td_String"] {
        darwin.linker_argument(&mut command, argument);
    }
    for path in &namespace.providers.rpaths {
        darwin.linker_argument(&mut command, "-rpath");
        darwin.linker_argument(&mut command, path);
    }
    command.args(stubs.keys());
    let result = command.scoop_output().map_err(|err| {
        error(
            scoop_source::DiagnosticCode::E2202,
            format!("cannot start Mach-O LLD: {err}"),
        )
    })?;
    if !result.status.success() {
        return Err(error(
            scoop_source::DiagnosticCode::E2304,
            format!(
                "Mach-O LLD failed: {}",
                String::from_utf8_lossy(&result.stderr)
            ),
        ));
    }
    Ok(())
}
