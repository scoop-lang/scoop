//! Publish a portable companion directory without reading outputs on a hit.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::files::{self, available, error};
use super::{NativeCompanions, NativeLibraryOutput, NativeOutputsDescriptor};
use crate::ToolchainError;
use crate::build_record::{self, Record, values};

#[derive(Serialize, Deserialize)]
struct Publication {
    #[serde(with = "values::digest")]
    signature: scoop_wire::Digest256,
    outputs: Vec<NativeLibraryOutput>,
    #[serde(with = "values::paths")]
    required: Vec<PathBuf>,
}

pub fn publish_native_outputs(
    outputs: Vec<NativeLibraryOutput>,
    companions: &NativeCompanions,
    destination: &Path,
    cache: &Path,
) -> Result<Vec<NativeLibraryOutput>, ToolchainError> {
    let destination = std::path::absolute(destination).map_err(error)?;
    let key = build_record::fingerprint(
        &scoop_protocol::HostPathCarrier::from_path(&destination).map_err(error)?,
    )?;
    let directory = cache.join("native-publications-v2");
    let record = directory.join(format!("{key}.json"));
    if outputs.is_empty() && companions.is_empty() && !record.try_exists().map_err(error)? {
        return Ok(outputs);
    }
    let signature = build_record::fingerprint(&(&outputs, companions))?;
    let result = build_record::cached(
        &directory,
        key,
        |result: &Publication| Ok(result.signature == signature && available(&result.required)?),
        || {
            let mut outputs = outputs;
            companions.append_to(&mut outputs)?;
            let mut copies = BTreeMap::new();
            for output in &mut outputs {
                let mut add = |path: &Path,
                               role: &str,
                               archive: Option<&str>|
                 -> Result<PathBuf, ToolchainError> {
                    let root = destination.join(role);
                    let target = match archive {
                        Some(name) => root.join(format!("lib{name}.a")),
                        None => root.join(
                            path.file_name()
                                .ok_or_else(|| error("native output has no basename"))?,
                        ),
                    };
                    if let Some((previous, _)) =
                        copies.insert(target.clone(), (path.to_owned(), archive.is_some()))
                        && previous != path
                    {
                        return Err(error(format!(
                            "conflicting native output {}: {} and {}",
                            target.display(),
                            previous.display(),
                            path.display()
                        )));
                    }
                    Ok(target)
                };
                let relative = output
                    .binary
                    .strip_prefix(&output.library)
                    .map(Path::to_owned)
                    .ok();
                let archive_name = (output.kind()
                    == scoop_identity::NativeLibraryKind::StaticArchive)
                    .then_some(output.name.as_str());
                output.library = add(&output.library, "libraries", archive_name)?;
                output.binary = relative
                    .filter(|r| !r.as_os_str().is_empty())
                    .map_or_else(|| output.library.clone(), |r| output.library.join(r));
                for dependency in &mut output.dependencies {
                    let relative = dependency
                        .binary
                        .strip_prefix(&dependency.library)
                        .map(Path::to_owned)
                        .ok();
                    dependency.library = add(&dependency.library, "libraries", None)?;
                    dependency.binary = relative.filter(|r| !r.as_os_str().is_empty()).map_or_else(
                        || dependency.library.clone(),
                        |r| dependency.library.join(r),
                    );
                }
                for resource in &mut output.resources {
                    *resource = add(resource, "resources", None)?;
                }
            }
            let mut required = Vec::new();
            let mut inputs = companions
                .descriptors()
                .map(|path| build_record::Input::read(&path))
                .collect::<Result<Vec<_>, _>>()?;
            for (target, (source, file_only)) in &copies {
                let (paths, source_inputs) = files::publish(source, target, cache, *file_only)?;
                required.extend(paths);
                inputs.extend(source_inputs);
            }
            let mut relative = outputs.clone();
            for output in &mut relative {
                output.map_paths(|path| {
                    path.strip_prefix(&destination)
                        .map(Path::to_owned)
                        .map_err(error)
                })?;
            }
            let descriptor = destination.join("native-outputs.json");
            std::fs::create_dir_all(&destination).map_err(error)?;
            let candidate = tempfile::NamedTempFile::new_in(&destination).map_err(error)?;
            serde_json::to_writer_pretty(
                candidate.as_file(),
                &NativeOutputsDescriptor {
                    schema: 2,
                    outputs: relative,
                },
            )
            .map_err(error)?;
            candidate
                .persist(&descriptor)
                .map_err(|cause| error(cause.error))?;
            required.push(descriptor);
            retire(&record, &required)?;
            Ok(Record {
                inputs,
                result: Publication {
                    signature,
                    outputs,
                    required,
                },
            })
        },
    )?;
    Ok(result.result.outputs)
}

fn retire(record: &Path, required: &[PathBuf]) -> Result<(), ToolchainError> {
    let file = match std::fs::File::open(record) {
        Ok(file) => file,
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(cause) => return Err(error(cause)),
    };
    let previous: Record<Publication> = serde_json::from_reader(file).map_err(error)?;
    files::retire(previous.result.required, required)
}
