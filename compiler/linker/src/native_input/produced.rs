use scoop_identity::NativeLibraryKind;
use scoop_toolchain::NativeLibraryOutput;

use super::*;

/// Explicit source bindings take precedence over companion descriptors.
pub(crate) fn select(
    libraries: &crate::program::native::declarations::Libraries,
    library_paths: &[PathBuf],
    outputs: &[NativeLibraryOutput],
    descriptors: &mut Vec<PathBuf>,
) -> Result<Vec<NativeLibraryOutput>, LinkError> {
    use std::collections::BTreeSet;
    let selected_names: BTreeSet<_> = libraries
        .values()
        .map(|(key, _)| key.library().as_str())
        .collect();
    let source_names: BTreeSet<_> = outputs.iter().map(|output| output.name.as_str()).collect();
    let mut outputs = outputs.to_vec();
    if !selected_names.is_empty() {
        for root in library_paths {
            descriptors.push(root.join("native-outputs.json"));
            if let Some(entries) = scoop_toolchain::native_output::read_native_outputs(root)? {
                outputs.extend(entries.into_iter().filter(|output| {
                    selected_names.contains(output.name.as_str())
                        && !source_names.contains(output.name.as_str())
                }));
            }
        }
    }
    Ok(outputs)
}

#[derive(Default)]
pub(crate) struct Bindings(BTreeMap<String, (PathBuf, NativeFileKind)>);

impl Bindings {
    pub(crate) fn bind_outputs(
        &mut self,
        outputs: &[NativeLibraryOutput],
    ) -> Result<(), LinkError> {
        for output in outputs {
            let kind = match output.kind() {
                NativeLibraryKind::StaticArchive => NativeFileKind::Archive,
                NativeLibraryKind::Dynamic => NativeFileKind::Dylib,
                NativeLibraryKind::Framework => NativeFileKind::Framework,
                NativeLibraryKind::TargetDefault => {
                    unreachable!("produced libraries have an explicit kind")
                }
            };
            self.bind(&output.name, &output.binary, kind)?;
            for dependency in &output.dependencies {
                let kind = match dependency.kind() {
                    NativeLibraryKind::StaticArchive => NativeFileKind::Archive,
                    NativeLibraryKind::Dynamic => NativeFileKind::Dylib,
                    NativeLibraryKind::Framework => NativeFileKind::Framework,
                    NativeLibraryKind::TargetDefault => {
                        unreachable!("dependency has an explicit kind")
                    }
                };
                self.bind(&dependency.name, &dependency.binary, kind)?;
            }
        }
        Ok(())
    }

    fn bind(&mut self, name: &str, path: &Path, kind: NativeFileKind) -> Result<(), LinkError> {
        if let Some(previous) = self.0.insert(name.to_owned(), (path.to_owned(), kind))
            && previous != (path.to_owned(), kind)
        {
            return Err(error(
                scoop_source::DiagnosticCode::E2306,
                format!(
                    "conflicting explicit native outputs for {name}: {} and {}",
                    previous.0.display(),
                    path.display()
                ),
            ));
        }
        Ok(())
    }
}

impl Bindings {
    pub(crate) fn for_key(
        &self,
        key: &NativeLinkRequirementKey,
    ) -> Result<Option<(&Path, NativeFileKind)>, LinkError> {
        let Some((path, kind)) = self.0.get(key.library().as_str()) else {
            return Ok(None);
        };
        let compatible = matches!(
            (key.kind(), kind),
            (NativeLibraryKind::TargetDefault, _)
                | (NativeLibraryKind::StaticArchive, NativeFileKind::Archive)
                | (NativeLibraryKind::Dynamic, NativeFileKind::Dylib)
                | (NativeLibraryKind::Framework, NativeFileKind::Framework)
        );
        if !compatible {
            return Err(error(
                scoop_source::DiagnosticCode::E2306,
                format!(
                    "produced native library {} is incompatible with {:?}",
                    key.library().as_str(),
                    key.kind()
                ),
            ));
        }
        Ok(Some((path, *kind)))
    }
}

pub(super) fn read(
    path: &Path,
    kind: NativeFileKind,
    profile: &ValidatedFinalLinkProfile,
) -> Result<locate::LibraryResolution, LinkError> {
    Ok(locate::LibraryResolution {
        files: vec![locate::read(path, kind, profile, false)?],
        scripts: Vec::new(),
        system_alias: false,
    })
}
