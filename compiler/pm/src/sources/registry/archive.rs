use std::{
    collections::BTreeSet,
    io::{self, Read},
    path::Component,
};

use super::*;

pub(crate) fn extract(input: &Path, output: &Path) -> PmResult<BTreeSet<PathBuf>> {
    let file = fs::File::open(input).map_err(|error| PmError::io(input, error))?;
    let decoder =
        zstd::stream::read::Decoder::new(file).map_err(|error| PmError::io(input, error))?;
    let mut archive = tar::Archive::new(decoder);
    let mut entries = BTreeSet::new();
    let mut files = BTreeSet::new();
    for entry in archive
        .entries()
        .map_err(|error| PmError::io(input, error))?
    {
        let mut entry = entry.map_err(|error| PmError::io(input, error))?;
        let path = entry
            .path()
            .map_err(|error| PmError::io(input, error))?
            .into_owned();
        if path
            .components()
            .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
        {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2119,
                format!("archive path escapes the package: {}", path.display()),
            ));
        }
        let path: PathBuf = path
            .components()
            .filter_map(|part| match part {
                Component::Normal(part) => Some(part),
                _ => None,
            })
            .collect();
        let kind = entry.header().entry_type();
        if !kind.is_file() && !kind.is_dir() {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2119,
                format!("unsupported archive entry type: {}", path.display()),
            ));
        }
        if path.as_os_str().is_empty() && kind.is_dir() {
            continue;
        }
        if path.as_os_str().is_empty() || !entries.insert(path.clone()) {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2119,
                format!("duplicate or empty archive path: {}", path.display()),
            ));
        }
        let destination = output.join(&path);
        if kind.is_dir() {
            fs::create_dir_all(&destination).map_err(|error| PmError::io(&destination, error))?;
        } else {
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent).map_err(|error| PmError::io(parent, error))?;
            }
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&destination)
                .map_err(|error| PmError::io(&destination, error))?;
            files.insert(path);
            io::copy(&mut entry, &mut file).map_err(|error| PmError::io(&destination, error))?;
        }
    }
    // Read the compressed stream through its checksum/trailer after the tar end marker.
    io::copy(&mut archive.into_inner(), &mut io::sink())
        .map_err(|error| PmError::io(input, error))?;
    Ok(files)
}

pub(super) fn download(
    client: &RegistryClient<'_>,
    coordinate: &ConeCoordinate,
    target: Option<&str>,
    registry: &RegistryUrl,
    archive: &str,
    path: &Path,
    expected: &str,
) -> PmResult<()> {
    use sha2::{Digest, Sha256};
    use std::io::Write;

    let mut transfer = None;
    let mut response;
    let mut input: Box<dyn Read + '_> = if registry.is_local() {
        let source = client.cache.local_registry()?.join(archive);
        Box::new(fs::File::open(&source).map_err(|e| PmError::io(&source, e))?)
    } else {
        transfer = client
            .progress
            .map(|progress| progress.start(coordinate, target));
        response = super::http::get(&client.http, &archive_url(registry, archive)?)?;
        if let Some(transfer) = &mut transfer {
            transfer.set_total(response.body().content_length());
        }
        Box::new(response.body_mut().as_reader())
    };
    let mut output = fs::File::create(path).map_err(|error| PmError::io(path, error))?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let length = input.read(&mut buffer).map_err(|error| {
            PmError::new(
                scoop_source::DiagnosticCode::E2117,
                format!("cannot read {archive} from {registry}: {error}"),
            )
        })?;
        scoop_process::check_interrupted().map_err(|error| {
            PmError::new(scoop_source::DiagnosticCode::E2204, error.to_string())
        })?;
        if length == 0 {
            break;
        }
        digest.update(&buffer[..length]);
        output
            .write_all(&buffer[..length])
            .map_err(|error| PmError::io(path, error))?;
        if let Some(transfer) = &mut transfer {
            transfer.advance(length);
        }
    }
    if scoop_wire::Digest256::from_array(digest.finalize().into()).to_string() != expected {
        return Err(PmError::new(
            scoop_source::DiagnosticCode::E2118,
            format!("SHA-256 mismatch downloading {archive} from {registry}"),
        ));
    }
    output.flush().map_err(|error| PmError::io(path, error))?;
    if let Some(transfer) = transfer {
        transfer.finish();
    }
    Ok(())
}

/// Use the same member set when receiving a native archive and when fetching it.
pub(crate) fn extract_native(
    input: &Path,
    root: &Path,
    expected: &std::collections::BTreeSet<PathBuf>,
) -> PmResult<()> {
    let files = extract(input, root)?;
    if let Some(missing) = expected.difference(&files).next() {
        return Err(PmError::new(
            scoop_source::DiagnosticCode::E2119,
            format!("{} is missing {}", input.display(), missing.display()),
        ));
    }
    if let Some(extra) = files.difference(expected).next() {
        return Err(PmError::new(
            scoop_source::DiagnosticCode::E2119,
            format!(
                "{} contains undeclared file {}",
                input.display(),
                extra.display()
            ),
        ));
    }
    Ok(())
}
