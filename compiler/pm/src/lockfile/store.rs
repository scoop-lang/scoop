use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::{Path, PathBuf},
};

use super::*;
use crate::{
    PmError, PmResult,
    cache::{PackageCache, atomic_write},
};

enum StoredLock {
    Missing,
    Outdated,
    Current(Lockfile),
}

impl Lockfile {
    pub fn read(path: &Path) -> PmResult<Option<Self>> {
        Ok(match Self::load(path)? {
            StoredLock::Current(lock) => Some(lock),
            StoredLock::Missing | StoredLock::Outdated => None,
        })
    }

    fn load(path: &Path) -> PmResult<StoredLock> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(StoredLock::Missing);
            }
            Err(error) => return Err(PmError::io(path, error)),
        };
        let invalid = |error: &dyn std::fmt::Display| {
            PmError::new(
                scoop_source::DiagnosticCode::E2113,
                format!("{}: {error}", path.display()),
            )
        };
        // Old records can have an entirely different shape. Inspect the table
        // before deserializing nodes, without reading or parsing the file twice.
        let document = toml_edit::ImDocument::parse(text).map_err(|error| invalid(&error))?;
        if let Some(format) = document.get("format").and_then(|item| item.as_integer()) {
            if (1..i64::from(LOCK_FORMAT)).contains(&format) {
                return Ok(StoredLock::Outdated);
            }
            if format != i64::from(LOCK_FORMAT) {
                return Err(invalid(&format_args!(
                    "unsupported Cone.lock format {format}"
                )));
            }
        }
        let lock: Self = toml_edit::de::from_document(document).map_err(|error| invalid(&error))?;
        lock.validate().map_err(|error| invalid(&error))?;
        Ok(StoredLock::Current(lock))
    }

    pub fn resolution(
        &self,
        root: &str,
        purpose: Purpose,
        target: &str,
    ) -> Option<&LockedResolution> {
        self.resolutions.iter().find(|resolution| {
            resolution.root == root && resolution.purpose == purpose && resolution.target == target
        })
    }
}

/// Serialize updates to one lock file. The caller rechecks manifest inputs
/// before publishing while this transaction still owns the file lock.
pub struct LockTransaction {
    path: PathBuf,
    current: Lockfile,
    pub(crate) outdated: bool,
    _guard: File,
}

impl LockTransaction {
    pub fn open(path: &Path, cache: &PackageCache) -> PmResult<Self> {
        let directory = path.parent().ok_or_else(|| {
            PmError::new(
                scoop_source::DiagnosticCode::E2020,
                "lockfile has no parent directory",
            )
        })?;
        fs::create_dir_all(directory).map_err(|error| PmError::io(directory, error))?;
        let directory =
            fs::canonicalize(directory).map_err(|error| PmError::io(directory, error))?;
        let path = directory.join(path.file_name().ok_or_else(|| {
            PmError::new(
                scoop_source::DiagnosticCode::E2020,
                "lockfile has no filename",
            )
        })?);
        let guard = cache.lock("lockfiles", path.as_os_str().as_encoded_bytes())?;
        let stored = Lockfile::load(&path)?;
        let outdated = matches!(stored, StoredLock::Outdated);
        let current = match stored {
            StoredLock::Current(lock) => lock,
            StoredLock::Missing | StoredLock::Outdated => Lockfile::default(),
        };
        Ok(Self {
            path,
            current,
            outdated,
            _guard: guard,
        })
    }

    pub fn current(&self) -> &Lockfile {
        &self.current
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn publish(
        mut self,
        resolutions: Vec<LockedResolution>,
        members: &BTreeSet<String>,
    ) -> PmResult<Lockfile> {
        let original = self.current.clone();
        self.current
            .resolutions
            .retain(|resolution| members.contains(&resolution.root));
        for mut resolution in resolutions {
            resolution.validate()?;
            resolution.canonicalize();
            self.current.resolutions.retain(|existing| {
                (
                    existing.root.as_str(),
                    existing.purpose,
                    existing.target.as_str(),
                ) != (
                    resolution.root.as_str(),
                    resolution.purpose,
                    resolution.target.as_str(),
                )
            });
            self.current.resolutions.push(resolution);
        }
        self.current.resolutions.sort_by(|left, right| {
            (&left.root, left.purpose, &left.target).cmp(&(
                &right.root,
                right.purpose,
                &right.target,
            ))
        });
        if self.current != original {
            let text = toml::to_string_pretty(&self.current).map_err(|error| {
                PmError::new(scoop_source::DiagnosticCode::ICE2201, error.to_string())
            })?;
            atomic_write(&self.path, text.as_bytes())?;
        }
        Ok(self.current)
    }
}
