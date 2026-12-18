//! Publish user outputs once for each completed build result.
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use fs4::FileExt;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutputLayout {
    File,
    WebApplication,
}

impl OutputLayout {
    pub fn files(self) -> &'static [&'static str] {
        match self {
            Self::File => &[],
            Self::WebApplication => &[
                "app.mjs",
                "app.wasm",
                "native.mjs",
                "native.wasm",
                "resources.json",
            ],
        }
    }

    pub fn entry(self, output: &Path) -> PathBuf {
        match self {
            Self::File => output.to_owned(),
            Self::WebApplication => output.join("app.mjs"),
        }
    }

    pub fn complete(self, output: &Path) -> io::Result<bool> {
        if !output.try_exists()? {
            return Ok(false);
        }
        for name in self.files() {
            if !output.join(name).try_exists()? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[derive(serde::Serialize, serde::Deserialize, PartialEq)]
struct Publication {
    result: [u8; 32],
    resources: BTreeMap<String, scoop_toolchain::NativeInputMetadata>,
}

pub struct OutputLocation {
    path: PathBuf,
    parent: PathBuf,
}

impl OutputLocation {
    pub fn new(path: &Path) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        let name = path
            .file_name()
            .ok_or_else(|| invalid("output has no file name"))?;
        let parent = path
            .parent()
            .ok_or_else(|| invalid("output has no parent"))?;
        std::fs::create_dir_all(parent)?;
        let parent = std::fs::canonicalize(parent)?;
        Ok(Self {
            path: parent.join(name),
            parent,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn parent(&self) -> &Path {
        &self.parent
    }

    pub fn publish(&self, source: &Path, result: Option<&[u8; 32]>) -> io::Result<()> {
        self.publish_resources(source, result, OutputLayout::File, &[])
    }

    pub fn publish_resources(
        &self,
        source: &Path,
        result: Option<&[u8; 32]>,
        layout: OutputLayout,
        resources: &[PathBuf],
    ) -> io::Result<()> {
        if !resources.is_empty() && layout != OutputLayout::WebApplication {
            return Err(invalid("--web-resource requires a mixed Wasm application"));
        }
        scoop_process::check_interrupted()?;
        let _lock = self.lock()?;
        scoop_process::check_interrupted()?;
        let record = self.record_path();
        let files = scoop_toolchain::native_output::resource_files(&self.path, resources.iter())
            .map_err(io::Error::other)?;
        let mut inputs = BTreeMap::new();
        for (destination, input) in &files {
            let name = destination
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or_else(|| invalid("web resource names must be UTF-8"))?;
            if layout.files().iter().any(|f| f.eq_ignore_ascii_case(name)) {
                return Err(invalid(format!(
                    "web resource conflicts with application file {name}"
                )));
            }
            inputs.insert(
                name.to_owned(),
                scoop_toolchain::NativeInputMetadata::read(input).map_err(io::Error::other)?,
            );
        }
        let previous: Option<Publication> = match File::open(&record) {
            Ok(file) => Some(serde_json::from_reader(file)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        if let Some(old) = &previous
            && Some(&old.result) == result
            && inputs == old.resources
            && layout.complete(&self.path)?
            && files.keys().try_fold(true, |present, path| {
                path.try_exists().map(|exists| present && exists)
            })?
        {
            return Ok(());
        }
        if layout == OutputLayout::WebApplication && self.path.try_exists()? {
            if !self.path.is_dir() {
                return Err(invalid(format!(
                    "web output is not a directory: {}",
                    self.path.display()
                )));
            }
            for entry in self.path.read_dir()? {
                let entry = entry?;
                if !entry.file_type()?.is_file()
                    || (!layout.files().iter().any(|name| entry.file_name() == *name)
                        && !previous.as_ref().is_some_and(|old| {
                            entry
                                .file_name()
                                .to_str()
                                .is_some_and(|name| old.resources.contains_key(name))
                        }))
                {
                    return Err(invalid(format!(
                        "refusing to replace unrelated output {}",
                        entry.path().display()
                    )));
                }
            }
        }
        if source.is_dir() {
            let staging = tempfile::Builder::new()
                .prefix(".scoop-bundle-")
                .tempdir_in(&self.parent)?;
            let candidate = staging.path().join("bundle");
            copy_directory(source, &candidate)?;
            if layout == OutputLayout::WebApplication {
                for (destination, input) in files {
                    let destination =
                        candidate.join(destination.file_name().expect("resource basename"));
                    std::fs::copy(&input, destination).map_err(|cause| {
                        io::Error::new(
                            cause.kind(),
                            format!("cannot deploy {}: {cause}", input.display()),
                        )
                    })?;
                }
                std::fs::write(
                    candidate.join("resources.json"),
                    serde_json::to_vec(&inputs.keys().collect::<Vec<_>>())?,
                )?;
            }
            scoop_process::check_interrupted()?;
            crate::replace_bundle(&candidate, &self.path)?;
        } else {
            let candidate = tempfile::NamedTempFile::new_in(&self.parent)?;
            std::fs::copy(source, candidate.path())?;
            scoop_process::check_interrupted()?;
            candidate.persist(&self.path).map_err(|error| error.error)?;
        }
        if let Some(result) = result {
            let mut candidate = tempfile::NamedTempFile::new_in(&self.parent)?;
            serde_json::to_writer(
                &mut candidate,
                &Publication {
                    result: *result,
                    resources: inputs,
                },
            )?;
            candidate.flush()?;
            candidate.persist(record).map_err(|error| error.error)?;
        } else {
            match std::fs::remove_file(record) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn record_path(&self) -> PathBuf {
        let key = scoop_wire::sha256(self.path.as_os_str().as_encoded_bytes());
        self.parent.join(format!(".scoop-output-v2-{key}.record"))
    }

    fn lock(&self) -> io::Result<File> {
        let digest = scoop_wire::sha256(
            self.path
                .file_name()
                .expect("resolved output has a name")
                .as_encoded_bytes(),
        );
        let file = scoop_process::open_build_lock(
            &self.parent.join(format!(".scoop-output-{digest}.lock")),
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        FileExt::lock(&file)?;
        Ok(file)
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn copy_directory(source: &Path, destination: &Path) -> io::Result<()> {
    std::fs::create_dir(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let destination = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_directory(&entry.path(), &destination)?;
        } else {
            std::fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_publish_preserves_old_bundle_on_conflict_or_copy_failure() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let app = temp.path().join("link");
        let layout = OutputLayout::WebApplication;
        std::fs::create_dir(&app)?;
        for file in layout.files() {
            std::fs::write(app.join(file), "code")?;
        }
        let output = OutputLocation::new(&temp.path().join("example.web"))?;
        let deploy = |file| output.publish_resources(&app, Some(&[1; 32]), layout, &[file]);
        let font = temp.path().join("font");
        std::fs::write(&font, "first")?;
        deploy(font)?;
        assert!(deploy(app.join("app.wasm")).is_err());
        let other = temp.path().join("other");
        assert!(deploy(other.clone()).is_err());
        assert_eq!(std::fs::read(output.path().join("font"))?, b"first");
        std::fs::write(&other, "replacement")?;
        deploy(other)?;
        assert_eq!(std::fs::read(output.path().join("other"))?, b"replacement");
        assert!(!output.path().join("font").try_exists()?);
        Ok(())
    }
}
