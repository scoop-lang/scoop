use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use scoop_protocol::HostPathCarrier;
use serde::{Deserialize, Serialize};

use crate::{
    Result,
    data::{self, Dataset, Run},
    process::{self, Tools},
};

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Input {
    path: HostPathCarrier,
    length: u64,
    modified: std::time::SystemTime,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
struct State {
    schema: u32,
    target: String,
    inputs: Vec<Input>,
    #[serde(default)]
    run_weights: BTreeMap<String, u64>,
    /// Which training maps interpret the numeric probes of each process.
    #[serde(default)]
    receiver_groups: Vec<(Vec<HostPathCarrier>, Vec<HostPathCarrier>)>,
}

pub fn update(
    dataset: &Dataset,
    tools: &Tools,
    compiler: &Path,
    target: &str,
    weights: &[(String, NonZeroU64)],
) -> Result<PathBuf> {
    let runs = dataset.root.join("runs");
    if !runs.try_exists()? {
        return Err("no training runs; use instrument first".into());
    }
    let mut requested = BTreeMap::new();
    for (id, weight) in weights {
        if requested.insert(id.as_str(), weight.get()).is_some() {
            return Err(format!("duplicate --run-weight for {id}").into());
        }
    }
    let mut run_weights = BTreeMap::new();
    let mut raw = BTreeMap::new();
    let mut maps = BTreeSet::new();
    let mut receivers = crate::receivers::Inputs::new();
    for directory in fs::read_dir(runs)? {
        let directory = directory?;
        if !directory.file_type()?.is_dir() {
            continue;
        }
        let record = directory.path().join("run.json");
        if !record.try_exists()? {
            continue;
        }
        let mut run: Run = data::read_json(&record)?;
        data::check_schema(run.schema)?;
        for path in &run.raw {
            if !directory.path().join(path).try_exists()? {
                return Err(format!(
                    "training input is missing: {}",
                    directory.path().join(path).display()
                )
                .into());
            }
        }
        let id = directory.file_name();
        let selected = id.to_str().and_then(|id| requested.remove(id));
        let weight = selected.unwrap_or(1);
        let files = data::raw_files(&directory.path())?;
        if selected.is_some() && files.is_empty() {
            return Err(format!("training run {} has no samples", id.display()).into());
        }
        if weight != 1 {
            run_weights.insert(id.to_string_lossy().into_owned(), weight);
        }
        if files.is_empty() {
            continue;
        }
        if run.raw != files {
            run.raw = files;
            data::write_json(&record, &run)?;
        }
        raw.extend(
            run.raw
                .iter()
                .map(|path| (directory.path().join(path), weight)),
        );
        let run_maps = run
            .maps
            .iter()
            .map(|path| dataset.root.join(path))
            .collect::<Vec<_>>();
        if run.collect_receivers {
            receivers
                .entry(run_maps.clone())
                .or_default()
                .extend(run.raw.iter().map(|path| {
                    (
                        directory.path().join(path).with_file_name("receivers.toml"),
                        weight,
                    )
                }));
        }
        maps.extend(run_maps);
    }
    if let Some(id) = requested.keys().next() {
        return Err(format!("unknown training run {id}").into());
    }
    if raw.is_empty() {
        return Err("no runtime counters were collected; run the instrumented program using the recorded SCOOP_PROFILE_DIR".into());
    }
    let inputs = raw
        .keys()
        .chain(&maps)
        .chain(receivers.values().flat_map(|files| files.keys()))
        .map(|path| {
            let metadata =
                fs::metadata(path).map_err(|e| format!("profile input {}: {e}", path.display()))?;
            Ok(Input {
                path: data::path(path)?,
                length: metadata.len(),
                modified: metadata.modified()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let state = State {
        schema: data::SCHEMA,
        target: target.to_owned(),
        inputs,
        run_weights,
        receiver_groups: receivers
            .iter()
            .map(|(maps, files)| {
                Ok((
                    maps.iter().map(|p| data::path(p)).collect::<Result<_>>()?,
                    files.keys().map(|p| data::path(p)).collect::<Result<_>>()?,
                ))
            })
            .collect::<Result<_>>()?,
    };
    let merged = dataset.root.join("merged");
    let index = merged.join("profile.json");
    if merged.join("state.json").try_exists()? {
        let previous: State = data::read_json(&merged.join("state.json"))?;
        data::check_schema(previous.schema)?;
        // A removed run is still a missing prior merge input, not a request to drop samples.
        let current = state
            .inputs
            .iter()
            .map(|input| &input.path)
            .collect::<BTreeSet<_>>();
        for input in &previous.inputs {
            if !current.contains(&input.path) && !input.path.to_path_buf()?.try_exists()? {
                return Err(format!(
                    "training input is missing: {}",
                    input.path.to_path_buf()?.display()
                )
                .into());
            }
        }
        if previous == state
            && index.try_exists()?
            && (receivers.is_empty() || merged.join("receivers.json").try_exists()?)
            && merged.join("counts.profdata").try_exists()?
            && merged.join("summary.json").try_exists()?
        {
            return Ok(index);
        }
    }
    let stage = tempfile::Builder::new()
        .prefix(".merge-")
        .tempdir_in(&dataset.root)?;
    process::merge(tools, &raw, &stage.path().join("counts.profdata"))?;
    let receiver_file = if receivers.is_empty() {
        None
    } else {
        data::write_json(
            &stage.path().join("receivers.json"),
            &crate::receivers::merge(&receivers)?,
        )?;
        Some("receivers.json".to_owned())
    };
    let profile = scoop_profile::ProfileIndex {
        receivers: receiver_file,
        schema: scoop_profile::SCHEMA,
        target: target.to_owned(),
        counts: "counts.profdata".into(),
        maps: maps
            .into_iter()
            .map(|path| {
                let relative = path
                    .strip_prefix(&dataset.root)?
                    .to_str()
                    .ok_or("profile maps must have portable relative names")?;
                Ok(format!("../{}", relative.replace('\\', "/")))
            })
            .collect::<Result<_>>()?,
    };
    data::write_json(&stage.path().join("profile.json"), &profile)?;
    process::summary(
        compiler,
        &stage.path().join("profile.json"),
        &stage.path().join("summary.json"),
    )?;
    data::write_json(&stage.path().join("state.json"), &state)?;
    data::publish_directory(stage, &merged)?;
    Ok(index)
}
