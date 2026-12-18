//! Publish user outputs once for each completed build result.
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
            Self::WebApplication => &["app.mjs", "app.wasm", "native.mjs", "native.wasm"],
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
        self.publish_layout(source, result, OutputLayout::File)
    }

    pub fn publish_layout(
        &self,
        source: &Path,
        result: Option<&[u8; 32]>,
        layout: OutputLayout,
    ) -> io::Result<()> {
        scoop_process::check_interrupted()?;
        let _lock = self.lock()?;
        scoop_process::check_interrupted()?;
        let record = self.record_path();
        if let Some(result) = result {
            let previous = match std::fs::read(&record) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            if previous.as_deref() == Some(result) && layout.complete(&self.path)? {
                return Ok(());
            }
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
                    || !layout.files().iter().any(|name| entry.file_name() == *name)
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
            candidate.write_all(result)?;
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
        self.parent.join(format!(".scoop-output-{key}.record"))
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
