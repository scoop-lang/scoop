use super::*;
use scoop_protocol::HostPathCarrier;
use serde::{Deserialize, Serialize};
use std::io::{BufReader, BufWriter, Write};

#[derive(Serialize, Deserialize)]
pub(super) struct Record {
    pub dependencies: dependencies::Dependencies,
    pub index: HostPathCarrier,
}

pub(super) fn load(
    path: &Path,
    target: &ResolvedTargetProfile,
) -> Result<Option<RuntimeBuildOutput>, RuntimeBuildError> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(error(scoop_source::DiagnosticCode::E2201, e)),
    };
    let record: Record = serde_json::from_reader(BufReader::new(file))
        .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?;
    if !record.dependencies.is_current()? {
        return Ok(None);
    }
    let index = record
        .index
        .to_path_buf()
        .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?;
    if !index
        .try_exists()
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?
    {
        return Ok(None);
    }
    let objects = RuntimeObjectSet::read_index(
        &index,
        target.lir_target(),
        target.c_bridge_toolchain().profile(),
    )
    .map_err(|cause| error(cause.code(), cause))?;
    for output in objects.input_paths() {
        if !output
            .try_exists()
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?
        {
            return Ok(None);
        }
    }
    Ok(Some(RuntimeBuildOutput {
        objects,
        index,
        cache_hit: true,
        input_paths: record.dependencies.input_paths()?,
    }))
}

pub(super) fn save(path: &Path, record: &Record) -> Result<(), RuntimeBuildError> {
    let parent = path.parent().unwrap();
    #[cfg(windows)]
    let parent = std::fs::canonicalize(parent)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let path = parent.join(path.file_name().unwrap());
    let mut file = tempfile::NamedTempFile::new_in(parent)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    {
        let mut writer = BufWriter::new(&mut file);
        serde_json::to_writer(&mut writer, record)
            .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?;
        writer
            .flush()
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    }
    file.persist(path)
        .map_err(|e| error(scoop_source::DiagnosticCode::E2201, e.error))?;
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn long_runtime_records_can_be_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let parent = directory
            .path()
            .join("runtime-cache-".repeat(8))
            .join("runtime-cache-".repeat(8));
        std::fs::create_dir_all(&parent).unwrap();
        let path = parent.join("record.json");
        assert!(path.as_os_str().len() > 260);
        assert!(!path.to_string_lossy().starts_with(r"\\?\"));
        for name in ["first.json", "updated.json"] {
            let index = parent.join(name);
            let record = Record {
                dependencies: dependencies::Dependencies::collect(Default::default()).unwrap(),
                index: HostPathCarrier::from_path(&index).unwrap(),
            };
            save(&path, &record).unwrap();
            let stored: Record =
                serde_json::from_reader(std::fs::File::open(&path).unwrap()).unwrap();
            assert_eq!(stored.index.to_path_buf().unwrap(), index);
        }
    }
}
