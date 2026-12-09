//! Build and maintain the static files served by a registry.
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use scoop_identity::{ConeCoordinate, RequestedConeKind};
use sha2::{Digest, Sha256};

use crate::sources::registry::{
    RegistryArchive, RegistryDependency, RegistryVersion, archive, published_manifest,
};
use crate::{PmError, PmResult};

pub mod registry;

fn error(message: impl Into<String>) -> PmError {
    PmError::new(scoop_source::DiagnosticCode::E2121, message)
}

fn digest(path: &Path) -> PmResult<String> {
    let mut file = fs::File::open(path).map_err(|e| PmError::io(path, e))?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let count = file.read(&mut buffer).map_err(|e| PmError::io(path, e))?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(scoop_wire::Digest256::from_array(hash.finalize().into()).to_string())
}

fn archive_base(coordinate: &ConeCoordinate) -> String {
    format!(
        "archives/{}/{}/{}",
        coordinate.group(),
        coordinate.name(),
        coordinate.version()
    )
}

fn version_record(
    coordinate: &ConeCoordinate,
    kind: RequestedConeKind,
    dependencies: Vec<RegistryDependency>,
    supported_targets: Option<Vec<String>>,
    sha256: String,
    native: BTreeMap<String, String>,
) -> RegistryVersion {
    let base = archive_base(coordinate);
    RegistryVersion {
        version: coordinate.version().into(),
        kind,
        dependencies,
        supported_targets,
        archive: format!("{base}.tar.zst"),
        sha256,
        native_archives: native
            .into_iter()
            .map(|(triple, sha256)| {
                let archive = format!("{base}/{triple}.tar.zst");
                (triple, RegistryArchive { archive, sha256 })
            })
            .collect(),
        yanked: false,
    }
}

/// Use the same member set when receiving a native archive and when fetching it.
pub(crate) fn extract_native(
    input: &Path,
    root: &Path,
    expected: &std::collections::BTreeSet<PathBuf>,
) -> PmResult<()> {
    let files = archive::extract(input, root)?;
    if let Some(missing) = expected.difference(&files).next() {
        return Err(error(format!(
            "{} is missing {}",
            input.display(),
            missing.display()
        )));
    }
    if let Some(extra) = files.difference(expected).next() {
        return Err(error(format!(
            "{} contains undeclared file {}",
            input.display(),
            extra.display()
        )));
    }
    Ok(())
}
