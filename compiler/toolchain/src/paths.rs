use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

pub fn configured_cache_root(
    explicit: Option<PathBuf>,
    native_sysroot: Option<&Path>,
) -> Result<PathBuf, crate::ToolchainError> {
    explicit
        .or_else(|| std::env::var_os("SCOOP_CACHE_DIR").map(PathBuf::from))
        .or_else(default_cache)
        .map(|root| versioned_cache_root(root, native_sysroot))
        .ok_or_else(|| {
            crate::ToolchainError::new(
                scoop_source::DiagnosticCode::E2302,
                "no usable platform cache directory".to_owned(),
            )
            .with_help(
                scoop_source::DiagnosticCode::H2001,
                "provide --cache-dir or SCOOP_CACHE_DIR",
            )
        })
}

/// Select the cache namespace from release configuration, without inspecting tools.
pub fn versioned_cache_root(root: PathBuf, native_sysroot: Option<&Path>) -> PathBuf {
    let mut identity = std::env::var("SCOOP_TOOLCHAIN_ID")
        .unwrap_or_else(|_| crate::VERSION.to_owned())
        .into_bytes();
    // The explicit SDK selects both compilation headers and link inputs.
    if let Some(sdk) = native_sysroot {
        identity.push(0);
        identity.extend_from_slice(sdk.as_os_str().as_encoded_bytes());
    }
    root.join("toolchains")
        .join(scoop_wire::sha256(&identity).to_string())
}

pub fn scoop_home() -> Option<PathBuf> {
    std::env::var_os("SCOOP_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(|home| PathBuf::from(home).join(".scoop"))
        })
        .filter(|root| !root.as_os_str().is_empty())
        .and_then(|root| std::path::absolute(root).ok())
}

/// Names exposed in user bin, commands and generators must be single file names.
pub fn valid_tool_name(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

pub fn shared_commands_root() -> Option<PathBuf> {
    scoop_home().map(|root| root.join("commands"))
}

pub(crate) fn default_cache() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .map(|path| path.join("Scoop/Cache"));
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    if cfg!(target_os = "linux") {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .map(|path| path.join("scoop"))
            .or_else(|| home.map(|path| path.join(".cache/scoop")))
    } else {
        home.map(|path| path.join("Library/Caches/Scoop"))
    }
}

/// Build-time source layout for repository tests and maintenance tools.
pub fn development_workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("toolchain crate lives under compiler in the workspace")
        .to_owned()
}

pub fn configured_sysroot_root(
    explicit: Option<PathBuf>,
) -> Result<PathBuf, crate::ToolchainError> {
    if let Some(root) = explicit.or_else(|| std::env::var_os("SCOOP_SYSROOT").map(PathBuf::from)) {
        return Ok(root);
    }
    let executable = installed_executable()?;
    executable
        .parent()
        .and_then(Path::parent)
        .map(Path::to_owned)
        .ok_or_else(|| {
            crate::ToolchainError::new(
                scoop_source::DiagnosticCode::E2302,
                format!("cannot locate sysroot from {}", executable.display()),
            )
        })
}

pub fn installed_executable() -> Result<PathBuf, crate::ToolchainError> {
    std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|error| {
            crate::ToolchainError::new(
                scoop_source::DiagnosticCode::E2302,
                format!("cannot locate executable: {error}"),
            )
        })
}

pub fn host_executable_name(name: impl AsRef<OsStr>) -> OsString {
    let mut name = name.as_ref().to_owned();
    name.push(std::env::consts::EXE_SUFFIX);
    name
}

pub(crate) fn bundled_llvm_tool(name: &str) -> Result<PathBuf, crate::ToolchainError> {
    crate::installed_executable()?
        .parent()
        .and_then(Path::parent)
        .map(|root| {
            root.join("libexec/llvm/bin")
                .join(crate::host_executable_name(name))
        })
        .ok_or_else(|| {
            crate::ToolchainError::new(
                scoop_source::DiagnosticCode::E2302,
                "cannot locate the installed LLVM tools".into(),
            )
        })
}

pub fn installed_host_tool(name: &str) -> Result<PathBuf, crate::ToolchainError> {
    installed_executable().map(|path| path.with_file_name(host_executable_name(name)))
}

pub(crate) fn executable_path(program: &OsStr) -> PathBuf {
    let path = Path::new(program);
    if cfg!(windows) && path.extension().is_none() {
        path.with_extension("exe")
    } else {
        path.to_owned()
    }
}

/// Keep argv[0]'s driver spelling: resolving clang++'s symlink changes link defaults.
pub(crate) fn find_program(
    program: &OsStr,
    search_path: &OsStr,
) -> Result<PathBuf, crate::ToolchainError> {
    let program = executable_path(program);
    let candidate = if program.components().count() > 1 {
        program.is_file().then_some(program.clone())
    } else {
        std::env::split_paths(search_path)
            .map(|root| root.join(&program))
            .find(|path| path.is_file())
    };
    let candidate = candidate.ok_or_else(|| {
        crate::ToolchainError::new(
            scoop_source::DiagnosticCode::E2302,
            format!("native tool not found: {}", program.display()),
        )
    })?;
    std::path::absolute(dunce::simplified(&candidate))
        .map_err(|e| crate::ToolchainError::new(scoop_source::DiagnosticCode::E2201, e.to_string()))
}

pub fn development_runtime_root() -> PathBuf {
    development_workspace_root().join("runtime")
}

pub fn target_library_root(sysroot: &Path, target: scoop_lir::LirTargetProfile) -> PathBuf {
    library_root(sysroot, target.contract().canonical_triple())
}

pub fn library_root(sysroot: &Path, triple: &str) -> PathBuf {
    sysroot.join("lib").join(triple)
}

pub fn artifact_candidate_path(
    root: &Path,
    coordinate: &scoop_identity::ConeCoordinate,
) -> PathBuf {
    root.join(coordinate.group())
        .join(coordinate.name())
        .join(coordinate.version())
        .join("cone.slib")
}

/// Lookup for a library whose machine code will be rebuilt from source.
/// The installed ordinary library can describe its exact dependencies when a phase variant is absent.
pub fn rebuilt_library_lookup_root<'a>(root: &'a Path, name: &str) -> std::io::Result<&'a Path> {
    if (root.ends_with("profiling/instrumented") || root.ends_with("profiling/release"))
        && let Some(ordinary) = root.parent().and_then(Path::parent)
        && !root.join(format!("{name}.slib")).try_exists()?
    {
        return Ok(ordinary);
    }
    Ok(root)
}

/// Installed releases flatten Cone sources. Development checkouts keep the two library repositories.
pub fn sysroot_cone_source_paths<'a>(
    sysroot: &'a Path,
    name: &'a str,
) -> impl Iterator<Item = PathBuf> + 'a {
    ["src", "libraries/base/src", "libraries/ui/src"]
        .into_iter()
        .map(move |directory| sysroot.join(directory).join(name))
}

pub fn sysroot_library_path(
    sysroot: &Path,
    target: scoop_lir::CompilationTarget,
    coordinate: &scoop_identity::ConeCoordinate,
) -> PathBuf {
    library_root(sysroot, target.canonical_triple()).join(format!("{}.slib", coordinate.name()))
}

pub fn default_runtime_index(
    sysroot: &Path,
    target: scoop_lir::LirTargetProfile,
    enable_gc_stress: bool,
    enable_startup_stats: bool,
) -> PathBuf {
    target_library_root(sysroot, target)
        .join(match (enable_gc_stress, enable_startup_stats) {
            (false, false) => "runtime",
            (true, false) => "runtime-stress",
            (false, true) => "runtime-startup-stats",
            (true, true) => "runtime-stress-startup-stats",
        })
        .join("index.cbor")
}

/// Logical-to-physical counter mapping produced alongside an instrumented slib.
pub fn profile_map_path(artifact: &Path) -> PathBuf {
    let mut path = artifact.as_os_str().to_os_string();
    path.push(".profile.json");
    PathBuf::from(path)
}

pub fn default_profiling_runtime_index(
    sysroot: &Path,
    target: scoop_lir::LirTargetProfile,
    stress: bool,
    startup_stats: bool,
) -> PathBuf {
    let ordinary = default_runtime_index(sysroot, target, stress, startup_stats);
    target_library_root(sysroot, target)
        .join("profiling")
        .join(
            ordinary
                .parent()
                .expect("runtime directory")
                .file_name()
                .expect("runtime name"),
        )
        .join("index.cbor")
}

pub fn profiling_runtime_archive(sysroot: &Path, target: scoop_lir::LirTargetProfile) -> PathBuf {
    target_library_root(sysroot, target).join("profiling/runtime/profile.a")
}

/// Select a single system library set before package and artifact resolution.
pub fn system_library_root(
    sysroot: &Path,
    target: scoop_lir::CompilationTarget,
    instrumentation: scoop_protocol::Instrumentation,
    feedback: bool,
) -> PathBuf {
    let root = library_root(sysroot, target.canonical_triple());
    match instrumentation {
        scoop_protocol::Instrumentation::Off if feedback => root.join("profiling/release"),
        scoop_protocol::Instrumentation::Off => root,
        scoop_protocol::Instrumentation::Generate => root.join("profiling/instrumented"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_sysroots_select_distinct_toolchain_caches() {
        let work = tempfile::tempdir().unwrap();
        let root = |sdk| versioned_cache_root(work.path().join("cache"), sdk);
        let first = work.path().join("sdk-a");
        let second = work.path().join("sdk-b");
        assert_ne!(root(None), root(Some(&first)));
        assert_ne!(root(Some(&first)), root(Some(&second)));
    }

    #[test]
    fn rebuilt_library_uses_ordinary_metadata_only_for_missing_phase_variants() {
        let dir = tempfile::tempdir().unwrap();
        let phase = dir.path().join("profiling/instrumented");
        std::fs::create_dir_all(&phase).unwrap();
        std::fs::write(phase.join("ready.slib"), []).unwrap();
        assert_eq!(rebuilt_library_lookup_root(&phase, "ready").unwrap(), phase);
        assert_eq!(
            rebuilt_library_lookup_root(&phase, "ordinary").unwrap(),
            dir.path()
        );
        let custom = dir.path().join("overrides");
        assert_eq!(
            rebuilt_library_lookup_root(&custom, "ordinary").unwrap(),
            custom
        );
    }
}
