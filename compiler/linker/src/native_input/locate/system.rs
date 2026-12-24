use super::*;
use scoop_process::CommandExt;
use scoop_toolchain::{LinkMode, LinuxFinalLinkProfile};
use scoop_wire::sha256;

pub(super) fn find(
    key: &NativeLinkRequirementKey,
    profile: &ValidatedFinalLinkProfile,
    observed: &mut Vec<PathBuf>,
) -> Result<LibraryResolution, LinkError> {
    match profile {
        ValidatedFinalLinkProfile::Darwin(_) => darwin(key, profile, observed),
        ValidatedFinalLinkProfile::Wasi(wasi) => {
            if !matches!(
                key.kind(),
                NativeLibraryKind::TargetDefault | NativeLibraryKind::StaticArchive
            ) {
                return Err(missing(key, profile));
            }
            let name = key.library().as_str();
            let path = wasi.crt().with_file_name(format!("lib{name}.a"));
            observed.push(path.clone());
            if !path
                .try_exists()
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?
            {
                return Err(missing(key, profile));
            }
            Ok(LibraryResolution {
                files: vec![read(&path, NativeFileKind::Archive, profile, true)?],
                scripts: Vec::new(),
                system_alias: matches!(name, "c" | "m"),
            })
        }
        ValidatedFinalLinkProfile::Linux(linux) => linux_library(key, profile, linux),
        ValidatedFinalLinkProfile::MobileElf(mobile) => {
            mobile_library(key, profile, mobile, observed)
        }
        ValidatedFinalLinkProfile::Windows(windows) => {
            super::windows::system(key, profile, windows, observed)
        }
    }
}

fn darwin(
    key: &NativeLinkRequirementKey,
    profile: &ValidatedFinalLinkProfile,
    observed: &mut Vec<PathBuf>,
) -> Result<LibraryResolution, LinkError> {
    let sdk = profile
        .startup_toolchain()
        .sdk_root()
        .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?;
    let name = key.library().as_str();
    let library = sdk.join("usr/lib");
    let framework = sdk
        .join("System/Library/Frameworks")
        .join(format!("{name}.framework"));
    let dynamic = [
        (
            library.join(format!("lib{name}.tbd")),
            NativeFileKind::TextStub,
        ),
        (
            library.join(format!("lib{name}.dylib")),
            NativeFileKind::Dylib,
        ),
    ];
    let frameworks = [
        (
            framework.join(format!("{name}.tbd")),
            NativeFileKind::TextStub,
        ),
        (framework.join(name), NativeFileKind::Framework),
    ];
    let archive = (
        library.join(format!("lib{name}.a")),
        NativeFileKind::Archive,
    );
    let mut candidates: Vec<_> = match key.kind() {
        NativeLibraryKind::TargetDefault => dynamic
            .into_iter()
            .chain([archive])
            .chain(frameworks)
            .collect(),
        NativeLibraryKind::Dynamic => dynamic.into(),
        NativeLibraryKind::StaticArchive => vec![archive],
        NativeLibraryKind::Framework => frameworks.into(),
    };
    if name.starts_with("swift") && key.kind() != NativeLibraryKind::Framework {
        let swift = sdk.join("usr/lib/swift");
        if key.kind() != NativeLibraryKind::StaticArchive {
            candidates.push((
                swift.join(format!("lib{name}.tbd")),
                NativeFileKind::TextStub,
            ));
            candidates.push((
                swift.join(format!("lib{name}.dylib")),
                NativeFileKind::Dylib,
            ));
        }
        if key.kind() != NativeLibraryKind::Dynamic {
            candidates.push((swift.join(format!("lib{name}.a")), NativeFileKind::Archive));
        }
    }
    for (path, kind) in candidates {
        observed.push(path.clone());
        match std::fs::symlink_metadata(&path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(error(
                    scoop_source::DiagnosticCode::E2201,
                    format!("system native candidate {}: {err}", path.display()),
                ));
            }
            Ok(_) => {}
        }
        return Ok(LibraryResolution {
            files: vec![read(&path, kind, profile, true)?],
            scripts: Vec::new(),
            system_alias: false,
        });
    }
    if name.starts_with("swift") && key.kind() != NativeLibraryKind::Framework {
        let ValidatedFinalLinkProfile::Darwin(darwin) = profile else {
            unreachable!()
        };
        // Compatibility archives are toolchain inputs, not SDK system stubs.
        for root in darwin.swift_library_roots()? {
            if let Some(file) = super::explicit::find(key, &[root], profile, observed)? {
                return Ok(LibraryResolution {
                    files: vec![file],
                    scripts: Vec::new(),
                    system_alias: false,
                });
            }
        }
    }
    Err(missing(key, profile))
}

fn linux_library(
    key: &NativeLinkRequirementKey,
    profile: &ValidatedFinalLinkProfile,
    linux: &LinuxFinalLinkProfile,
) -> Result<LibraryResolution, LinkError> {
    let elf = linux.elf_inputs();
    let static_library =
        elf.mode == LinkMode::Static || key.kind() == NativeLibraryKind::StaticArchive;
    let directory = tempfile::Builder::new()
        .prefix("scoop-system-library-")
        .tempdir()
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let depfile = directory.path().join("lookup.d");
    let binary = directory.path().join("lookup");
    let mut command = linux.library_probe_command(&depfile);
    command
        .current_dir(directory.path())
        .args(if static_library {
            &["-r", "-Wl,-Bstatic"][..]
        } else {
            &["-shared", "-Wl,--no-as-needed"][..]
        });
    let name = key.library().as_str();
    // Exact filenames prevent GNU's -l: spelling from overriding an explicit kind.
    command
        .arg("-Xlinker")
        .arg(match key.kind() {
            NativeLibraryKind::StaticArchive => format!("-l:lib{name}.a"),
            NativeLibraryKind::Dynamic => format!("-l:lib{name}.so"),
            NativeLibraryKind::TargetDefault => format!("-l{name}"),
            NativeLibraryKind::Framework => {
                return Err(error(
                    scoop_source::DiagnosticCode::E2301,
                    "framework libraries require a Mach-O target",
                ));
            }
        })
        .arg("-o")
        .arg(&binary);
    let output = command
        .scoop_output()
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2202, cause))?;
    if !output.status.success() {
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        if diagnostic.contains("cannot find -l") || diagnostic.contains("unable to find library -l")
        {
            return Err(missing(key, profile));
        }
        return Err(error(
            scoop_source::DiagnosticCode::E2308,
            format!("system native library {name:?}: {}", diagnostic.trim()),
        ));
    }
    let mut result = LibraryResolution {
        files: Vec::new(),
        scripts: Vec::new(),
        system_alias: false,
    };
    let mut seen = std::collections::BTreeSet::new();
    for path in LinuxFinalLinkProfile::library_dependencies(&depfile, &binary)? {
        let path = path
            .canonicalize()
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
        if !seen.insert(path.clone()) {
            continue;
        }
        let bytes = std::fs::read(&path)
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
        let kind = if bytes.starts_with(b"!<arch>\n") {
            NativeFileKind::Archive
        } else if bytes.starts_with(b"\x7fELF") {
            if static_library {
                return Err(error(
                    scoop_source::DiagnosticCode::E2305,
                    format!("static native library {name:?} resolved to a dynamic input"),
                ));
            }
            NativeFileKind::SharedObject
        } else {
            std::str::from_utf8(&bytes)
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?;
            result.scripts.push((path, sha256(&bytes)));
            continue;
        };
        let file = super::read_bytes(path, bytes, kind, profile, true)?;
        if !elf.compatibility_providers.is_empty()
            && file.bytes.as_ref() == b"!<arch>\n"
            && matches!(file.content, NativeContent::System)
        {
            result.system_alias = true;
        }
        result.files.push(file);
    }
    if result.files.is_empty() {
        return Err(missing(key, profile));
    }
    Ok(result)
}

fn missing(key: &NativeLinkRequirementKey, profile: &ValidatedFinalLinkProfile) -> LinkError {
    error(
        scoop_source::DiagnosticCode::E2302,
        format!(
            "missing native library {:?} for {}; no candidate in explicit roots or the selected target's system libraries",
            key.library().as_str(),
            profile.canonical_triple()
        ),
    )
}

fn mobile_library(
    key: &NativeLinkRequirementKey,
    profile: &ValidatedFinalLinkProfile,
    mobile: &scoop_toolchain::MobileElfFinalLinkProfile,
    observed: &mut Vec<PathBuf>,
) -> Result<LibraryResolution, LinkError> {
    let requested = key.library().as_str();
    if key.kind() == NativeLibraryKind::Framework {
        return Err(missing(key, profile));
    }
    let alias = key.kind() != NativeLibraryKind::StaticArchive
        && match mobile.startup_toolchain().target_os() {
            scoop_target_data::TargetOs::Android => matches!(requested, "pthread" | "rt"),
            _ => matches!(requested, "m" | "pthread" | "dl" | "rt" | "util"),
        };
    let name = if alias { "c" } else { requested };
    let candidates = match key.kind() {
        NativeLibraryKind::StaticArchive => vec![(format!("lib{name}.a"), NativeFileKind::Archive)],
        NativeLibraryKind::Dynamic => vec![(format!("lib{name}.so"), NativeFileKind::SharedObject)],
        NativeLibraryKind::TargetDefault => vec![
            (format!("lib{name}.so"), NativeFileKind::SharedObject),
            (format!("lib{name}.a"), NativeFileKind::Archive),
        ],
        NativeLibraryKind::Framework => unreachable!("framework rejected above"),
    };
    for (file, kind) in candidates {
        let path = mobile.system_library_directory().join(file);
        observed.push(path.clone());
        if path
            .try_exists()
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?
        {
            return Ok(LibraryResolution {
                files: vec![read(&path, kind, profile, true)?],
                scripts: Vec::new(),
                system_alias: alias,
            });
        }
    }
    Err(missing(key, profile))
}
