use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use scoop::{BuildContext, BuildResult, BuildRootInput, ResolvedBuildGraph};
use scoop_process::CommandExt;
use scoop_protocol::package::{
    PACKAGE_PROTOCOL_VERSION, PREPARE_PROGRESS_ENV, PREPARE_PROGRESS_PREFIX, PrepareRequestV1,
    PreparedWorkspaceV1,
};
use scoop_protocol::{CompilationPurpose, HostPathCarrier};

use crate::cli::commands::{absolute, config};

pub(in crate::cli) use scoop::options::PackageOptions;

pub(in crate::cli) struct PrepareInput<'a> {
    pub install: Option<scoop_protocol::package::PackageMemberSelectionV1>,
    pub cwd: &'a Path,
    pub input: Option<PathBuf>,
    pub options: PackageOptions,
    pub executable: Option<PathBuf>,
    pub purpose: CompilationPurpose,
    pub require_native: bool,
    pub diagnostics: scoop::DiagnosticsPolicy,
    pub target: &'a str,
    pub sysroot: &'a Path,
    pub rebuild_cones: &'a [scoop_manifest::DependencyCoordinateKey],
    pub system_library_root: Option<&'a Path>,
    pub search: &'a [PathBuf],
}

pub(in crate::cli) enum Inputs {
    SingleFile {
        root: BuildRootInput,
        request: Box<PrepareRequestV1>,
        executable: PathBuf,
    },
    Workspace(Box<PreparedWorkspaceV1>),
}

impl Inputs {
    pub fn take_install(&mut self) -> Option<scoop_protocol::package::InstallEntriesV1> {
        match self {
            Self::SingleFile { .. } => None,
            Self::Workspace(prepared) => prepared.install.take(),
        }
    }

    pub fn target_root(&self, cwd: &Path, explicit: Option<PathBuf>) -> BuildResult<PathBuf> {
        match explicit {
            Some(path) => absolute(cwd, path),
            None => Ok(match self {
                Self::SingleFile { .. } => cwd.join("target"),
                Self::Workspace(prepared) => prepared
                    .workspace
                    .to_path_buf()
                    .map_err(config)?
                    .join("target"),
            }),
        }
    }

    pub fn graphs(self, context: BuildContext) -> BuildResult<Vec<ResolvedBuildGraph>> {
        let prepared = match self {
            Self::SingleFile {
                root,
                mut request,
                executable,
            } => {
                let loaded = scoop::LoadedBuildRoot::load(root, context.clone())?;
                let dependencies = loaded.single_file_dependencies();
                if dependencies.len() == 1 || request.purpose != CompilationPurpose::Production {
                    return loaded.resolve().map(|graph| vec![graph]);
                }
                request.members = scoop_protocol::package::PackageMemberSelectionV1::SingleFile {
                    dependencies: dependencies.to_vec(),
                };
                invoke(&request, executable, context.diagnostics)?
            }
            Self::Workspace(prepared) => prepared,
        };
        prepared
            .resolutions
            .into_iter()
            .map(|resolution| {
                let root = BuildRootInput::prepared(resolution).map_err(config)?;
                ResolvedBuildGraph::load(root, context.clone())
            })
            .collect()
    }
}

pub(in crate::cli) fn prepare(input: PrepareInput<'_>) -> BuildResult<Inputs> {
    let single_file = if let Some(source) = input.input.as_ref().filter(|path| {
        path.extension().is_some_and(|ext| ext == "scoop") && !input.cwd.join(path).is_dir()
    }) {
        if input.install.is_some() {
            return Err(config(
                "install --path requires a Cone directory or Cone.toml",
            ));
        }
        if input.options.selects_members() {
            return Err(config(
                "workspace member selection requires a manifest input",
            ));
        }
        Some(crate::cli::paths::single_file_root(
            input.cwd,
            source.clone(),
        )?)
    } else {
        None
    };
    let path = |path: &Path| HostPathCarrier::from_path(path).map_err(config);
    let request = PrepareRequestV1 {
        version: PACKAGE_PROTOCOL_VERSION,
        cwd: path(input.cwd)?,
        input: input
            .input
            .map(|value| absolute(input.cwd, value).and_then(|value| path(&value)))
            .transpose()?,
        members: input
            .install
            .unwrap_or_else(|| input.options.members.selection()),
        subprojects: input.options.members.subprojects.selection(),
        purpose: input.purpose,
        require_native: input.require_native,
        target: input.target.into(),
        sysroot: path(input.sysroot)?,
        rebuild_cones: input.rebuild_cones.to_vec(),
        system_library_root: input.system_library_root.map(path).transpose()?,
        artifact_roots: input
            .search
            .iter()
            .map(|value| path(value))
            .collect::<BuildResult<_>>()?,
        package_cache: input
            .options
            .package_cache
            .map(|value| absolute(input.cwd, value).and_then(|value| path(&value)))
            .transpose()?,
        lockfile: input
            .options
            .lockfile
            .map(|value| absolute(input.cwd, value).and_then(|value| path(&value)))
            .transpose()?,
        locked: input.options.locked || input.options.frozen,
        offline: input.options.offline || input.options.frozen,
    };
    let executable = super::executable(input.cwd, input.executable)?;
    if let Some(root) = single_file {
        return Ok(Inputs::SingleFile {
            root,
            request: Box::new(request),
            executable,
        });
    }
    invoke(&request, executable, input.diagnostics).map(Inputs::Workspace)
}

fn invoke(
    request: &PrepareRequestV1,
    executable: PathBuf,
    diagnostics: scoop::DiagnosticsPolicy,
) -> BuildResult<Box<PreparedWorkspaceV1>> {
    let request = serde_json::to_vec(request).map_err(config)?;
    let mut command = Command::new(&executable);
    command.arg("prepare");
    let output = match diagnostics {
        scoop::DiagnosticsPolicy::Human => {
            let mode = if scoop_process::interactive_stderr() {
                "tty"
            } else {
                "plain"
            };
            command
                .env(PREPARE_PROGRESS_ENV, mode)
                .scoop_output_with_input_and_stderr(&request, |pipe| {
                    relay_progress(BufReader::new(pipe), io::stderr())
                })
        }
        scoop::DiagnosticsPolicy::Structured => command
            .env_remove(PREPARE_PROGRESS_ENV)
            .scoop_output_with_input(&request),
    }
    .map_err(|error| {
        config(format!(
            "cannot run package manager {}: {error}",
            executable.display()
        ))
    })?;
    super::check_output(&output, "preparation")?;
    let response: PreparedWorkspaceV1 = serde_json::from_slice(&output.stdout).map_err(config)?;
    response.validate().map_err(config)?;
    Ok(Box::new(response))
}

// The PM emits one complete progress line per frame. Preserve all other bytes,
// including an unterminated diagnostic from a third-party package manager.
fn relay_progress(mut pipe: impl BufRead, mut output: impl Write) -> io::Result<Vec<u8>> {
    let mut diagnostics = Vec::new();
    let mut line = Vec::new();
    let mut active = false;
    loop {
        line.clear();
        if pipe.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if let Some(progress) = line.strip_prefix(PREPARE_PROGRESS_PREFIX.as_bytes()) {
            active = progress.ends_with(b"\r\n");
            let bytes = if active {
                &progress[..progress.len() - 1]
            } else {
                progress
            };
            let _ = output.write_all(bytes).and_then(|()| output.flush());
        } else {
            diagnostics.extend_from_slice(&line);
        }
    }
    if active {
        let _ = writeln!(output);
    }
    Ok(diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_displayed_without_altering_diagnostics() {
        let mut display = Vec::new();
        let stream = b"\x1eUpdating registry\n\x1e[= ] 50%\r\n\x1e[==] 100%\n{\"message\":\"bad\\u001einput\"}\nmore detail";
        let diagnostics = relay_progress(&stream[..], &mut display).unwrap();
        assert_eq!(display, b"Updating registry\n[= ] 50%\r[==] 100%\n");
        assert_eq!(
            diagnostics,
            b"{\"message\":\"bad\\u001einput\"}\nmore detail"
        );
    }

    #[test]
    fn interrupted_progress_leaves_the_cursor_on_a_new_line() {
        let mut display = Vec::new();
        let diagnostics = relay_progress(&b"\x1e1 MiB\r\n"[..], &mut display).unwrap();
        assert!(diagnostics.is_empty());
        assert_eq!(display, b"1 MiB\r\n");
    }
}
