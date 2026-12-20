use super::*;
use scoop_identity::NativeLibraryKind;

mod explicit;
mod system;
mod windows;

pub(super) struct LibraryResolution {
    pub files: Vec<NativeFile>,
    pub scripts: Vec<(PathBuf, Digest256)>,
    pub system_alias: bool,
}

pub(super) fn library(
    key: &NativeLinkRequirementKey,
    roots: &[PathBuf],
    profile: &ValidatedFinalLinkProfile,
    observed: &mut Vec<PathBuf>,
) -> Result<LibraryResolution, LinkError> {
    for roots in [roots, profile.default_library_roots()] {
        if let Some(file) = explicit::find(key, roots, profile, observed)? {
            return Ok(LibraryResolution {
                files: vec![file],
                scripts: Vec::new(),
                system_alias: false,
            });
        }
    }
    system::find(key, profile, observed)
}

pub(crate) fn read(
    path: &Path,
    kind: NativeFileKind,
    profile: &ValidatedFinalLinkProfile,
    system: bool,
) -> Result<NativeFile, LinkError> {
    let bytes =
        std::fs::read(path).map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    read_bytes(
        std::fs::canonicalize(path)
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?,
        bytes,
        kind,
        profile,
        system,
    )
}

fn read_bytes(
    locator: PathBuf,
    bytes: Vec<u8>,
    kind: NativeFileKind,
    profile: &ValidatedFinalLinkProfile,
    system: bool,
) -> Result<NativeFile, LinkError> {
    // A framework is a container; its binary can be an ordinary archive.
    let kind = if kind == NativeFileKind::Framework && bytes.starts_with(b"!<arch>\n") {
        NativeFileKind::Archive
    } else {
        kind
    };
    let slice = if kind == NativeFileKind::TextStub
        || (kind == NativeFileKind::Archive && bytes.starts_with(b"!<arch>\n"))
    {
        0..bytes.len()
    } else {
        slice::select(&bytes, profile.target())?
    };
    let digest = sha256(&bytes);
    let id = NativeInputId::from_digest(digest, bytes.len() as u64, kind, profile)?;
    let object_digest = if slice == (0..bytes.len()) {
        digest
    } else {
        sha256(&bytes[slice.clone()])
    };
    let fixed_system = match (profile, kind) {
        (ValidatedFinalLinkProfile::Darwin(darwin), NativeFileKind::TextStub) if system => {
            let provider = darwin.system_provider();
            // SDK aliases such as libm select the already resolved libSystem interface.
            provider.files().iter().any(|file| {
                file.relative_path() == provider.root_stub()
                    && file.digest() == digest
                    && file.byte_len() == bytes.len() as u64
            })
        }
        (ValidatedFinalLinkProfile::Wasi(wasi), NativeFileKind::Archive) if system => wasi.inputs()
            [1..]
            .iter()
            .any(|path| path.canonicalize().ok().as_ref() == Some(&locator)),
        (_, NativeFileKind::Archive | NativeFileKind::SharedObject) => {
            profile.elf_inputs().is_some_and(|elf| {
                elf.system_paths
                    .iter()
                    .any(|path| path.canonicalize().ok().as_ref() == Some(&locator))
            })
        }
        _ => false,
    };
    let content = match kind {
        _ if fixed_system => NativeContent::System,
        NativeFileKind::Archive => {
            NativeContent::Archive(archive::read(&bytes, id, &slice, profile)?)
        }
        NativeFileKind::Object => {
            let index = NativeObjectInfo::read_with_toolchain(
                &bytes[slice.clone()],
                profile.startup_toolchain().profile(),
            )?;
            NativeContent::Object(index)
        }
        NativeFileKind::SharedObject => NativeContent::ElfDynamic(Arc::new(
            elf_dynamic::ElfDynamic::read(&bytes[slice.clone()], profile.id())?,
        )),
        NativeFileKind::Dylib | NativeFileKind::TextStub | NativeFileKind::Framework => {
            let records = crate::dynamic::read(
                &bytes[slice.clone()],
                id,
                &locator,
                profile,
                kind == NativeFileKind::TextStub,
                system,
            )?;
            if records.is_empty() {
                return Err(error(
                    scoop_source::DiagnosticCode::E2305,
                    "native dynamic input has no install-name records",
                ));
            }
            NativeContent::Dynamic(records)
        }
    };
    let object_path =
        (kind == NativeFileKind::Object && slice == (0..bytes.len())).then(|| locator.clone());
    Ok(NativeFile {
        id,
        object_digest,
        object_path,
        bytes: bytes.into(),
        slice,
        content,
        locator,
    })
}
