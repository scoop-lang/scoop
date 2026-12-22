use std::path::Path;
use std::process::{Command, Stdio};

use scoop_lir::{OptimizationMode, TargetProfileId};
use scoop_manifest::{NativeCompileFlag, NativeConfig, NativeSourceLanguage};
use scoop_process::CommandExt;

use super::{NativeSourceInput, NativeToolchain, ToolchainError, error};
use crate::native_driver::NativeDriverKind;

fn driver_argument(kind: NativeDriverKind, language: NativeSourceLanguage, argument: &str) -> &str {
    if language != NativeSourceLanguage::Cxx {
        return argument;
    }
    match (kind, argument) {
        // clang-cl's /GR- disables RTTI data but still enables typeid.
        (NativeDriverKind::ClangCl, "-fno-rtti") => "/clang:-fno-rtti",
        (NativeDriverKind::ClangCl, "-frtti") => "/clang:-frtti",
        (NativeDriverKind::Msvc, "-fno-rtti") => "/GR-",
        (NativeDriverKind::Msvc, "-frtti") => "/GR",
        _ => argument,
    }
}

pub(super) fn base(
    compiler: &NativeToolchain,
    language: NativeSourceLanguage,
    optimization: OptimizationMode,
    preprocessed: bool,
) -> Result<Command, ToolchainError> {
    let mut command = compiler.command(language, preprocessed)?;
    let kind = compiler.kind(language);
    if kind.microsoft() {
        command.arg(match language {
            NativeSourceLanguage::C => "/std:c11",
            NativeSourceLanguage::Cxx => "/std:c++20",
            NativeSourceLanguage::ObjectiveC => {
                return Err(error(
                    scoop_source::DiagnosticCode::E2017,
                    "Objective-C sources require a Darwin target",
                ));
            }
        });
        command.arg(match optimization {
            OptimizationMode::Debug => "/Od",
            OptimizationMode::Release => "/O2",
        });
        if optimization == OptimizationMode::Debug {
            command.arg("/Z7");
        }
        return Ok(command);
    }
    command.env("SOURCE_DATE_EPOCH", "0").args([
        match language {
            NativeSourceLanguage::C | NativeSourceLanguage::ObjectiveC => "-std=c11",
            NativeSourceLanguage::Cxx => "-std=c++20",
        },
        match optimization {
            OptimizationMode::Debug => "-O0",
            OptimizationMode::Release => "-O2",
        },
    ]);
    if language == NativeSourceLanguage::ObjectiveC {
        command.arg("-fobjc-arc");
    }
    let Some(machine) = compiler.machine() else {
        command.args(super::emscripten_flags(
            language == NativeSourceLanguage::Cxx,
        ));
        return Ok(command);
    };
    if crate::windows_native::is_windows_target(machine) {
        if optimization == OptimizationMode::Debug {
            command.arg("-gcodeview");
        }
    } else {
        command.arg("-fPIC");
    }
    Ok(command)
}

pub(super) fn configure_preprocessor(
    command: &mut Command,
    config: &NativeConfig,
    target: TargetProfileId,
    language: NativeSourceLanguage,
    root: &Path,
    target_root: &Path,
    kind: NativeDriverKind,
) -> Result<(), ToolchainError> {
    for include in config.include_paths(target, root, target_root) {
        command
            .arg(if kind.microsoft() { "/I" } else { "-I" })
            .arg(dunce::simplified(&include));
    }
    for flag in config.flags(language) {
        match flag {
            NativeCompileFlag::Argument(argument) => {
                command.arg(driver_argument(kind, language, argument));
            }
            NativeCompileFlag::Include {
                kind: include,
                path,
            } => {
                let joined = root.join(path.as_path());
                let path = dunce::simplified(&joined);
                match (kind, include) {
                    (
                        NativeDriverKind::ClangCl | NativeDriverKind::Msvc,
                        scoop_manifest::NativeIncludeFlag::Search,
                    ) => {
                        command.arg("/I").arg(path);
                    }
                    (
                        NativeDriverKind::ClangCl | NativeDriverKind::Msvc,
                        scoop_manifest::NativeIncludeFlag::ForcedHeader,
                    ) => {
                        command.arg("/FI").arg(path);
                    }
                    (NativeDriverKind::ClangCl, _) => {
                        command
                            .arg(format!("/clang:{}", include.argument()))
                            .arg(crate::windows_native::joined("/clang:", path));
                    }
                    (NativeDriverKind::Msvc, _) => {
                        return Err(error(
                            scoop_source::DiagnosticCode::E2017,
                            format!(
                                "cl does not support native include option {}",
                                include.argument()
                            ),
                        ));
                    }
                    (NativeDriverKind::Gnu, _) => {
                        command.arg(include.argument()).arg(path);
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) fn run(
    command: &mut Command,
    source: &str,
) -> Result<std::process::Output, ToolchainError> {
    checked_output(
        command
            .scoop_output()
            .map_err(|cause| command_error(command, source, cause))?,
        source,
    )
}

fn command_error(command: &Command, source: &str, cause: std::io::Error) -> ToolchainError {
    error(
        scoop_source::DiagnosticCode::E2202,
        format!(
            "{source}: cannot run {}: {cause}",
            Path::new(command.get_program()).display()
        ),
    )
}

fn checked_output(
    output: std::process::Output,
    source: &str,
) -> Result<std::process::Output, ToolchainError> {
    if !output.status.success() {
        return Err(error(
            scoop_source::DiagnosticCode::E2203,
            format!(
                "{source}: {}",
                String::from_utf8_lossy(if output.stderr.is_empty() {
                    &output.stdout
                } else {
                    &output.stderr
                })
                .trim()
            ),
        ));
    }
    Ok(output)
}

pub(super) fn system_roots(
    compiler: &NativeToolchain,
    language: NativeSourceLanguage,
) -> Result<Vec<std::path::PathBuf>, ToolchainError> {
    if let Some(machine) = compiler.machine()
        && compiler.kind(language).microsoft()
    {
        return machine
            .windows_environment()
            .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?
            .includes
            .iter()
            .map(|p| {
                p.canonicalize()
                    .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))
            })
            .collect();
    }
    let output = run(
        compiler
            .command(language, false)?
            .args(["-E", "-v", "-x", language.input_name(), "-"])
            .stdin(Stdio::null()),
        "system include search",
    )?;
    let mut roots = Vec::new();
    let mut reading = false;
    for line in String::from_utf8_lossy(&output.stderr).lines() {
        if line.contains("#include <...> search starts here:") {
            reading = true;
        } else if line.contains("End of search list.") {
            break;
        } else if reading {
            let path = line.trim().trim_end_matches(" (framework directory)");
            roots.push(
                std::fs::canonicalize(path)
                    .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?,
            );
        }
    }
    if roots.is_empty() {
        return Err(error(
            scoop_source::DiagnosticCode::E2303,
            "selected C compiler did not report its system include directories",
        ));
    }
    // Apple Clang records SDKSettings.json alongside included headers.
    if let Some(machine) = compiler.machine()
        && let Ok(sdk) = machine.sdk_root()
    {
        roots.push(
            sdk.canonicalize()
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?,
        );
    }
    Ok(roots)
}

pub(super) fn compile(
    input: &NativeSourceInput,
    config: &NativeConfig,
    compiler: &NativeToolchain,
    optimization: OptimizationMode,
    output: &Path,
) -> Result<(), ToolchainError> {
    let directory_path = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let language = input.language();
    let mut command = base(compiler, language, optimization, true)?;
    let kind = compiler.kind(language);
    if compiler
        .machine()
        .is_some_and(|machine| super::split_sections(machine.target(), optimization))
    {
        command.args(if kind.microsoft() {
            ["/Gy", "/Gw"]
        } else {
            ["-ffunction-sections", "-fdata-sections"]
        });
    }
    for flag in config.flags(language) {
        if let NativeCompileFlag::Argument(argument) = flag
            && !argument.starts_with("-D")
            && !argument.starts_with("-U")
            && !argument.starts_with("/D")
            && !argument.starts_with("/U")
        {
            command.arg(driver_argument(kind, language, argument));
        }
    }
    command.current_dir(dunce::simplified(&directory_path));
    remap(&mut command, kind, &directory_path, "/scoop-native");
    if kind != NativeDriverKind::Msvc
        && compiler
            .machine()
            .is_some_and(crate::windows_native::is_windows_target)
    {
        // CodeView embeds the output name and the cc1 command independently
        // of prefix maps. Neither should contain the per-worker directory.
        if kind == NativeDriverKind::ClangCl {
            command.args(["/Brepro", "/clang:-gno-codeview-command-line"]);
        } else {
            command.args([
                "-mno-incremental-linker-compatible",
                "-gno-codeview-command-line",
            ]);
        }
        if optimization == OptimizationMode::Debug {
            command
                .arg("-Xclang")
                .arg(format!("-object-file-name={}.obj", input.path().as_str()));
        }
    }
    match kind {
        NativeDriverKind::Msvc => {
            let source = directory_path.join(match language {
                NativeSourceLanguage::C => "unit.i",
                NativeSourceLanguage::Cxx => "unit.ii",
                NativeSourceLanguage::ObjectiveC => {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2017,
                        "Objective-C sources require a Darwin target",
                    ));
                }
            });
            std::fs::write(&source, input.preprocessed())
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
            command
                .arg(if language == NativeSourceLanguage::C {
                    "/TC"
                } else {
                    "/TP"
                })
                .arg("/c")
                .arg(crate::windows_native::joined("/Fo", output));
            crate::windows_native::input(&mut command, kind, &source);
            run(&mut command, input.path().as_str())?;
        }
        NativeDriverKind::ClangCl | NativeDriverKind::Gnu => {
            if kind == NativeDriverKind::ClangCl {
                // Forward the language and stdin together; clang-cl places these
                // arguments after its own driver options.
                command
                    .arg("/c")
                    .arg(crate::windows_native::joined("/Fo", output))
                    .arg("/clang:-x")
                    .arg(format!("/clang:{}", language.preprocessed_name()))
                    .arg("/clang:-");
            } else {
                command
                    .args(["-x", language.preprocessed_name(), "-c", "-"])
                    .arg("-o")
                    .arg(output);
            }
            let output = command
                .scoop_output_with_input(input.preprocessed())
                .map_err(|cause| command_error(&command, input.path().as_str(), cause))?;
            checked_output(output, input.path().as_str())?;
        }
    }

    Ok(())
}

pub(super) fn remap(command: &mut Command, kind: NativeDriverKind, root: &Path, logical: &str) {
    let prefix = match kind {
        NativeDriverKind::Gnu => "-ffile-prefix-map=",
        NativeDriverKind::ClangCl => "/clang:-ffile-prefix-map=",
        NativeDriverKind::Msvc => "/pathmap:",
    };
    let mut argument = crate::windows_native::joined(prefix, dunce::simplified(root));
    argument.push("=");
    argument.push(logical);
    command.arg(argument);
}
