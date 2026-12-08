use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

pub(super) fn publish_map(map: &scoop_profile::ProfileMap, artifact: &Path) -> io::Result<PathBuf> {
    let destination = scoop_toolchain::profile_map_path(artifact);
    let parent = destination
        .parent()
        .ok_or_else(|| io::Error::other("profile map has no parent"))?;
    std::fs::create_dir_all(parent)?;
    // tempfile's rename uses the Windows API directly, which needs the extended path.
    let parent = std::fs::canonicalize(parent)?;
    let destination = parent.join(destination.file_name().expect("profile map basename"));
    let mut output = tempfile::NamedTempFile::new_in(&parent)?;
    {
        let mut writer = BufWriter::new(output.as_file_mut());
        serde_json::to_writer(&mut writer, map)?;
        writer.write_all(b"\n")?;
        writer.flush()?;
    }
    output.persist(&destination).map_err(|error| error.error)?;
    Ok(destination)
}
