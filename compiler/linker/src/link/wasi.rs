use super::*;
use scoop_toolchain::{DebugFileKind, WasiFinalLinkProfile};
use std::process::Command;
use wasmparser::{Chunk, ComponentExternalKind, Encoding, Parser, Payload};

pub(super) fn link(
    profile: &WasiFinalLinkProfile,
    scratch: &Path,
    candidate: &Path,
    archives: &[PathBuf],
    options: ProgramLinkOptions<'_>,
) -> Result<Option<DebugFile>, LinkError> {
    let run = |mut command: Command| {
        let result = command
            .arg("--whole-archive")
            .args(archives)
            .arg("--no-whole-archive")
            .args(profile.libraries())
            .scoop_output()
            .map_err(|err| error(scoop_source::DiagnosticCode::E2202, err))?;
        if !result.status.success() {
            return Err(error(
                scoop_source::DiagnosticCode::E2304,
                String::from_utf8_lossy(&result.stderr),
            ));
        }
        Ok(())
    };

    let mut command = profile.command(scratch, candidate);
    let Some(export) = profile.component_export() else {
        if !options.keep_symbols && !options.emit_debug_file {
            command.arg("--strip-all");
        }
        run(command)?;
        return Ok(None);
    };

    // wasm-component-ld owns its temporary core module. Request a separate
    // unstripped link only for DWARF, with the same CRT, inputs and memory layout.
    let debug = if options.emit_debug_file {
        let kind = DebugFileKind::Wasm;
        let path = kind.output_path(candidate);
        run(profile.core_command(scratch, &path))?;
        Some(DebugFile { kind, path })
    } else {
        None
    };
    if !options.keep_symbols {
        command.arg("--strip-all");
    } else if options.emit_debug_file {
        command.arg("--strip-debug");
    }
    run(command)?;
    let bytes =
        std::fs::read(candidate).map_err(|err| error(scoop_source::DiagnosticCode::E2201, err))?;
    if !exports_command(&bytes, export)
        .map_err(|err| error(scoop_source::DiagnosticCode::E2304, err))?
    {
        return Err(error(
            scoop_source::DiagnosticCode::E2304,
            format!("expected command component exporting {export}x; check the WASI SDK version"),
        ));
    }
    Ok(debug)
}

// Inspect only the outer interface. Nested core modules may be large.
fn exports_command(mut bytes: &[u8], prefix: &str) -> wasmparser::Result<bool> {
    let mut parser = Parser::new(0);
    while let Chunk::Parsed { consumed, payload } = parser.parse(bytes, true)? {
        bytes = &bytes[consumed..];
        match payload {
            Payload::Version {
                encoding: Encoding::Module,
                ..
            }
            | Payload::End(_) => break,
            Payload::ModuleSection {
                unchecked_range, ..
            }
            | Payload::ComponentSection {
                unchecked_range, ..
            } => {
                let Some(rest) = usize::try_from(unchecked_range.end - unchecked_range.start)
                    .ok()
                    .and_then(|len| bytes.get(len..))
                else {
                    return Ok(false);
                };
                bytes = rest;
            }
            Payload::ComponentExportSection(exports) => {
                for item in exports {
                    let item = item?;
                    if item.kind == ComponentExternalKind::Instance
                        && item
                            .name
                            .full_name()
                            .strip_prefix(prefix)
                            .is_some_and(|patch| patch.parse::<u32>().is_ok())
                    {
                        return Ok(true);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(false)
}
