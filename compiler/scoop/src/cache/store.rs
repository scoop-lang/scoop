use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use fs4::FileExt;
use scoop_wire::{Decoder, WireDecode};

use super::{COMPILE_CACHE_NAMESPACE, CompileBuildRecordV1, ConeCompileCacheKeyV1};
use crate::ArtifactCacheRoot;

mod error;

pub use error::*;
pub(crate) use scoop_process::open_build_lock;

const ARTIFACT_FILE: &str = "artifact.slib";
const RECORD_FILE: &str = "record.cbor";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompileCacheStoreV1 {
    namespace: PathBuf,
}

impl CompileCacheStoreV1 {
    pub fn new(root: &ArtifactCacheRoot) -> Self {
        Self {
            namespace: root.as_path().join(COMPILE_CACHE_NAMESPACE),
        }
    }

    pub fn namespace_path(&self) -> &Path {
        &self.namespace
    }

    pub fn entry_path(&self, key: ConeCompileCacheKeyV1) -> PathBuf {
        self.namespace.join(key.to_string())
    }

    fn open_key(&self, key: ConeCompileCacheKeyV1) -> Result<CacheKeyFile, CompileCacheStoreError> {
        let directory = self.namespace.join(".locks");
        std::fs::create_dir_all(&directory).map_err(|source| {
            CompileCacheStoreError::io(CacheIoOperation::CreateDirectory, &directory, source)
        })?;
        let path = directory.join(format!("{key}.lock"));
        let file = open_build_lock(&path)
            .map_err(|source| CompileCacheStoreError::io(CacheIoOperation::Open, &path, source))?;
        Ok(CacheKeyFile {
            entry: self.entry_path(key),
            file,
            path,
        })
    }

    pub fn acquire_shared(
        &self,
        key: ConeCompileCacheKeyV1,
    ) -> Result<SharedCompileCacheLock, CompileCacheStoreError> {
        let key = self.open_key(key)?;
        FileExt::lock_shared(&key.file).map_err(|e| key.lock_error(e))?;
        Ok(SharedCompileCacheLock(key))
    }

    pub fn acquire_exclusive(
        &self,
        key: ConeCompileCacheKeyV1,
    ) -> Result<ExclusiveCompileCacheLock, CompileCacheStoreError> {
        let key = self.open_key(key)?;
        FileExt::lock(&key.file).map_err(|e| key.lock_error(e))?;
        Ok(ExclusiveCompileCacheLock(key))
    }

    pub(crate) fn shared_available(
        &self,
        key: ConeCompileCacheKeyV1,
        wait: bool,
    ) -> Result<Option<SharedCompileCacheLock>, CompileCacheStoreError> {
        if wait {
            return self.acquire_shared(key).map(Some);
        }
        let key = self.open_key(key)?;
        let acquired = key.acquired(FileExt::try_lock_shared(&key.file))?;
        Ok(acquired.then_some(SharedCompileCacheLock(key)))
    }

    pub(crate) fn exclusive_available(
        &self,
        key: ConeCompileCacheKeyV1,
        wait: bool,
    ) -> Result<Option<ExclusiveCompileCacheLock>, CompileCacheStoreError> {
        if wait {
            return self.acquire_exclusive(key).map(Some);
        }
        let key = self.open_key(key)?;
        let acquired = key.acquired(FileExt::try_lock(&key.file))?;
        Ok(acquired.then_some(ExclusiveCompileCacheLock(key)))
    }
}

#[derive(Debug)]
struct CacheKeyFile {
    entry: PathBuf,
    file: File,
    path: PathBuf,
}

#[cfg(unix)]
impl Drop for CacheKeyFile {
    fn drop(&mut self) {
        // A concurrent spawn can inherit this open file description until exec.
        // Closing our descriptor alone can leave the next try_lock blocked.
        let _ = FileExt::unlock(&self.file);
    }
}

impl CacheKeyFile {
    fn lock_error(&self, error: std::io::Error) -> CompileCacheStoreError {
        CompileCacheStoreError::io(CacheIoOperation::Lock, &self.path, error)
    }

    fn acquired(
        &self,
        result: Result<(), fs4::TryLockError>,
    ) -> Result<bool, CompileCacheStoreError> {
        match result {
            Ok(()) => Ok(true),
            Err(fs4::TryLockError::WouldBlock) => Ok(false),
            Err(fs4::TryLockError::Error(source)) => Err(self.lock_error(source)),
        }
    }

    fn result_directory(&self, summary: &scoop_slib::ArtifactManifestSummaryV1) -> PathBuf {
        self.entry.join(summary.artifact_fingerprint().to_string())
    }

    fn lookup(&self) -> Result<CompileCacheLookupV1, CompileCacheStoreError> {
        let entry = &self.entry;
        let path = entry.join(RECORD_FILE);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(CompileCacheLookupV1::Miss);
            }
            Err(source) => {
                return Err(CompileCacheStoreError::io(
                    CacheIoOperation::Read,
                    path,
                    source,
                ));
            }
        };
        let mut decoder = Decoder::new(&bytes).map_err(CompileCacheStoreError::Decode)?;
        let record =
            CompileBuildRecordV1::decode(&mut decoder).map_err(CompileCacheStoreError::Decode)?;
        decoder.finish().map_err(CompileCacheStoreError::Decode)?;
        let artifact = self.result_directory(&record.summary).join(ARTIFACT_FILE);
        if !artifact.try_exists().map_err(|source| {
            CompileCacheStoreError::io(CacheIoOperation::Inspect, &artifact, source)
        })? {
            return Ok(CompileCacheLookupV1::Miss);
        }
        if record.summary.instrumentation() == scoop_profile::Instrumentation::Generate {
            let map = scoop_toolchain::profile_map_path(&artifact);
            if !map.try_exists().map_err(|source| {
                CompileCacheStoreError::io(CacheIoOperation::Inspect, &map, source)
            })? {
                return Ok(CompileCacheLookupV1::Miss);
            }
        }
        Ok(CompileCacheLookupV1::Hit(Box::new(CompileCacheEntryV1 {
            artifact,
            record,
        })))
    }
}

#[derive(Debug)]
pub struct SharedCompileCacheLock(CacheKeyFile);

impl SharedCompileCacheLock {
    pub fn path(&self) -> &Path {
        &self.0.path
    }

    pub fn lookup(&self) -> Result<CompileCacheLookupV1, CompileCacheStoreError> {
        self.0.lookup()
    }
}

#[derive(Debug)]
pub struct ExclusiveCompileCacheLock(CacheKeyFile);

impl ExclusiveCompileCacheLock {
    pub fn lookup(&self) -> Result<CompileCacheLookupV1, CompileCacheStoreError> {
        self.0.lookup()
    }

    pub(crate) fn result_directory(
        &self,
        summary: &scoop_slib::ArtifactManifestSummaryV1,
    ) -> PathBuf {
        self.0.result_directory(summary)
    }

    pub fn publish(
        &self,
        output: &Path,
        record: CompileBuildRecordV1,
    ) -> Result<CompileCacheEntryV1, CompileCacheStoreError> {
        let entry = self.0.entry.clone();
        std::fs::create_dir_all(&entry).map_err(|source| {
            CompileCacheStoreError::io(CacheIoOperation::CreateDirectory, &entry, source)
        })?;
        // tempfile passes both paths directly to the native Windows rename API.
        #[cfg(windows)]
        let entry = std::fs::canonicalize(&entry).map_err(|source| {
            CompileCacheStoreError::io(CacheIoOperation::Write, &entry, source)
        })?;
        let bytes = scoop_wire::encode(&record).map_err(CompileCacheStoreError::Encode)?;
        let mut temporary = tempfile::NamedTempFile::new_in(&entry).map_err(|source| {
            CompileCacheStoreError::io(CacheIoOperation::Write, &entry, source)
        })?;
        temporary.write_all(&bytes).map_err(|source| {
            CompileCacheStoreError::io(CacheIoOperation::Write, temporary.path(), source)
        })?;
        let result = self.result_directory(&record.summary);
        std::fs::create_dir_all(&result).map_err(|source| {
            CompileCacheStoreError::io(CacheIoOperation::CreateDirectory, &result, source)
        })?;
        let artifact = result.join(ARTIFACT_FILE);
        std::fs::rename(output, &artifact).map_err(|source| {
            CompileCacheStoreError::io(CacheIoOperation::Publish, &artifact, source)
        })?;
        if record.summary.instrumentation() == scoop_profile::Instrumentation::Generate {
            let map = scoop_toolchain::profile_map_path(&artifact);
            std::fs::rename(scoop_toolchain::profile_map_path(output), &map).map_err(|source| {
                CompileCacheStoreError::io(CacheIoOperation::Publish, &map, source)
            })?;
        }
        let path = entry.join(RECORD_FILE);
        temporary.persist(&path).map_err(|error| {
            CompileCacheStoreError::io(CacheIoOperation::Publish, path, error.error)
        })?;
        Ok(CompileCacheEntryV1 { artifact, record })
    }
}

#[derive(Debug)]
pub enum CompileCacheLookupV1 {
    Miss,
    Hit(Box<CompileCacheEntryV1>),
}

#[derive(Debug)]
pub struct CompileCacheEntryV1 {
    pub artifact: PathBuf,
    pub record: CompileBuildRecordV1,
}

impl CompileCacheEntryV1 {
    pub(crate) fn dumps_path(&self) -> PathBuf {
        self.artifact
            .parent()
            .expect("cache artifact has a result directory")
            .join("dumps")
    }
}

#[cfg(test)]
mod tests;
