use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::NativeLibraryOutput;
use crate::ToolchainError;

/// Directories delivered with prebuilt dependencies, separate from library search paths.
#[derive(Default, Serialize)]
pub struct NativeCompanions {
    #[serde(with = "crate::build_record::values::paths")]
    roots: Vec<PathBuf>,
}

impl NativeCompanions {
    pub(super) fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    /// Return whether this artifact already supplies its dependency closure.
    pub fn include(&mut self, artifact: &Path) -> Result<bool, ToolchainError> {
        let root = artifact.with_extension("native");
        let descriptor = root.join("native-outputs.json");
        if !descriptor
            .try_exists()
            .map_err(|cause| error(format!("{}: {cause}", descriptor.display())))?
        {
            return Ok(false);
        }
        self.roots.push(root);
        Ok(true)
    }

    pub fn descriptors(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.roots
            .iter()
            .map(|root| root.join("native-outputs.json"))
    }

    /// Read descriptors only on a final link or publication cache miss.
    pub fn append_to(&self, outputs: &mut Vec<NativeLibraryOutput>) -> Result<(), ToolchainError> {
        for root in &self.roots {
            let Some(entries) = read_native_outputs(root)? else {
                continue;
            };
            for entry in entries {
                if let Some(other) = outputs.iter().find(|other| other.name == entry.name) {
                    if other.binary != entry.binary || other.kind() != entry.kind() {
                        return Err(ToolchainError::new(
                            scoop_source::DiagnosticCode::E2306,
                            format!(
                                "conflicting explicit native outputs for {}: {} and {}",
                                entry.name,
                                other.binary.display(),
                                entry.binary.display()
                            ),
                        ));
                    }
                } else {
                    outputs.push(entry);
                }
            }
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeOutputsDescriptor {
    pub schema: u32,
    pub outputs: Vec<NativeLibraryOutput>,
}

impl NativeLibraryOutput {
    pub(crate) fn map_paths(
        &mut self,
        mut map: impl FnMut(&Path) -> Result<PathBuf, ToolchainError>,
    ) -> Result<(), ToolchainError> {
        self.library = map(&self.library)?;
        self.binary = map(&self.binary)?;
        for dependency in &mut self.dependencies {
            dependency.library = map(&dependency.library)?;
            dependency.binary = map(&dependency.binary)?;
        }
        for path in &mut self.resources {
            *path = map(path)?;
        }
        Ok(())
    }
}

pub fn read_native_outputs(
    root: &Path,
) -> Result<Option<Vec<NativeLibraryOutput>>, ToolchainError> {
    let path = root.join("native-outputs.json");
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(cause) => return Err(error(format!("{}: {cause}", path.display()))),
    };
    let mut descriptor: NativeOutputsDescriptor =
        serde_json::from_reader(std::io::BufReader::new(file))
            .map_err(|cause| error(format!("{}: {cause}", path.display())))?;
    if descriptor.schema != 2 {
        return Err(error(format!(
            "{}: unsupported native output schema {}",
            path.display(),
            descriptor.schema
        )));
    }
    let mut names = std::collections::BTreeSet::new();
    for output in &mut descriptor.outputs {
        scoop_identity::CanonicalNativeLibraryName::new(&output.name).map_err(error)?;
        if !names.insert(output.name.clone()) {
            return Err(error(format!(
                "{}: duplicate native output {}",
                path.display(),
                output.name
            )));
        }
        for dependency in &output.dependencies {
            scoop_identity::CanonicalNativeLibraryName::new(&dependency.name).map_err(error)?;
        }
        output.map_paths(|relative| {
            if relative.as_os_str().is_empty()
                || relative
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
            {
                return Err(error(format!(
                    "{}: native output path must be a relative file or directory: {}",
                    path.display(),
                    relative.display()
                )));
            }
            Ok(root.join(relative))
        })?;
    }
    Ok(Some(descriptor.outputs))
}

fn error(cause: impl std::fmt::Display) -> ToolchainError {
    ToolchainError::new(scoop_source::DiagnosticCode::E2305, cause.to_string())
}
