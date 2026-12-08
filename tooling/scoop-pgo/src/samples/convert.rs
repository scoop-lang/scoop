//! Reuse a converted recording until its actual image, DWARF, maps or perf data change.
use super::*;
use std::collections::BTreeMap;

#[derive(Eq, PartialEq, Serialize, Deserialize)]
struct State {
    schema: u32,
    inputs: BTreeMap<PathBuf, (u64, std::time::SystemTime)>,
}

fn verify_recording(text: &str, binary: &Path, id: &str) -> Result<()> {
    let mut found = false;
    for line in text.lines() {
        let Some((reported, image)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        if Path::new(image.trim()).file_name() != binary.file_name() {
            continue;
        }
        if !reported.eq_ignore_ascii_case(id) {
            return Err(format!(
                "perf build ID {reported} for {} differs from the recorded ELF {id}",
                image.trim()
            )
            .into());
        }
        found = true;
    }
    if !found {
        return Err(format!(
            "perf data contains no sampled mapping for {} with build ID {id}",
            binary.display()
        )
        .into());
    }
    Ok(())
}

fn output(command: &mut Command) -> Result<Vec<u8>> {
    let result = command.scoop_output()?;
    if !result.status.success() {
        return Err(format!(
            "{} failed ({}): {}",
            command.get_program().to_string_lossy(),
            result.status,
            String::from_utf8_lossy(&result.stderr)
        )
        .into());
    }
    Ok(result.stdout)
}

pub(super) fn update(
    root: &Path,
    record_path: &Path,
    record: &Record,
    perf: &Path,
    tools: &Tools,
) -> Result<PathBuf> {
    let binary = record.build.output.to_path_buf()?;
    let debug = scoop_toolchain::DebugFileKind::Elf.output_path(&binary);
    let dest = root.join("samples");
    let index = dest.join("profile.json");
    let state_path = dest.join("inputs.json");
    let inputs = [record_path, perf, binary.as_path(), debug.as_path()]
        .into_iter()
        .chain(record.build.maps.iter().map(PathBuf::as_path))
        .map(|p| {
            let stat = fs::metadata(p)?;
            Ok((p.to_owned(), (stat.len(), stat.modified()?)))
        })
        .collect::<Result<_>>()?;
    let state = State { schema: 1, inputs };
    if index.try_exists()?
        && state_path.try_exists()?
        && data::read_json::<State>(&state_path)? == state
    {
        return Ok(index);
    }
    if elf_id(&binary)? != record.elf_build_id || elf_id(&debug)? != record.elf_build_id {
        return Err("sample build ID differs from the current image or separate debug file".into());
    }
    let ids = output(
        Command::new("perf")
            .args(["buildid-list", "--with-hits", "-i"])
            .arg(perf),
    )?;
    verify_recording(std::str::from_utf8(&ids)?, &binary, &record.elf_build_id)?;
    let stage = tempfile::tempdir_in(root)?;
    let trace = tempfile::NamedTempFile::new_in(root)?;
    let status = Command::new("perf")
        .args(["script", "--show-mmap-events", "-F", "ip,brstack", "-i"])
        .arg(perf)
        .stdout(Stdio::from(trace.reopen()?))
        .scoop_spawn()?
        .wait()?;
    if !status.success() {
        return Err(format!("perf script failed: {status}").into());
    }
    let llvm = stage.path().join("counts.sampleprof");
    output(
        Command::new(tools.profgen()?)
            .arg("--binary")
            .arg(&binary)
            .arg("--debug-binary")
            .arg(&debug)
            .arg("--perfscript")
            .arg(trace.path())
            .arg("--format=extbinary")
            .arg("--output")
            .arg(&llvm),
    )?;
    let profile = output(
        Command::new(tools.profdata()?)
            .args(["show", "--sample", "--all-functions", "--show-format=json"])
            .arg(&llvm),
    )?;
    let mut maps = mapping::Maps::default();
    for path in &record.build.maps {
        maps.include(data::read_json(path)?);
    }
    let indexed = mapping::index(
        maps,
        serde_json::from_slice(&profile)?,
        record.elf_build_id.clone(),
    )?;
    eprintln!(
        "CPU samples: {} call sites, {} ambiguous weight, {} unmapped weight",
        indexed.sites.len(),
        indexed.ambiguous_weight,
        indexed.unmapped_weight
    );
    data::write_json(&stage.path().join("profile.json"), &indexed)?;
    data::write_json(&stage.path().join("inputs.json"), &state)?;
    data::publish_directory(stage, &dest)?;
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recording_must_identify_the_selected_image_unambiguously() {
        let image = Path::new("/tmp/a space/server");
        let id = "aabb";
        assert!(
            verify_recording(
                "dddd /lib/libc.so\naabb /deployed/a space/server\n",
                image,
                id
            )
            .is_ok()
        );
        assert!(verify_recording("aabb /tmp/other\n", image, id).is_err());
        assert!(verify_recording("aabb /x/server\n1122 /y/server\n", image, id).is_err());
    }
}
