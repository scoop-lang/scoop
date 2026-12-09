use super::*;
use crate::{Workspace, WorkspaceMember, cache::PackageCache, lockfile::Lockfile};
use std::io::Write;

mod files;
mod manifest;
mod paths;

pub struct PackagePlan {
    pub coordinate: ConeCoordinate,
    pub manifest: String,
    shared: BTreeMap<PathBuf, PathBuf>,
    native: BTreeMap<String, BTreeMap<PathBuf, PathBuf>>,
    kind: RequestedConeKind,
    dependencies: Vec<RegistryDependency>,
    supported: Option<Vec<String>>,
}

impl PackagePlan {
    pub fn new(
        member: &WorkspaceMember,
        cache: &PackageCache,
        lock: Option<&Lockfile>,
        output: &Path,
        offline: bool,
    ) -> PmResult<Self> {
        let config = crate::resolve::config::registry(cache)?;
        let mut table =
            manifest::standalone(member, cache, lock, config.registry.as_ref(), offline)?;
        let files = files::Files::collect(member, output)?;
        paths::rewrite(&mut table, &files)?;
        let manifest = toml::to_string_pretty(&table).map_err(|e| error(e.to_string()))?;
        let (coordinate, kind, dependencies, document) = published_manifest(&manifest)?;
        let mut shared = files.entries;
        let mut native = BTreeMap::new();
        let targets = document.native.archive_members();
        for (target, members) in &targets {
            let mut inputs = BTreeMap::new();
            for name in members {
                let input = shared.get(name).filter(|p| p.is_file()).ok_or_else(|| {
                    error(format!(
                        "missing static library for {target}: {}",
                        name.display()
                    ))
                })?;
                inputs.insert(name.clone(), input.clone());
            }
            native.insert(target.clone(), inputs);
        }
        for files in targets.values() {
            for file in files {
                shared.remove(file);
            }
        }
        let supported = document
            .cone
            .and_then(|cone| cone.supported_targets.map(|f| f.value));
        Ok(Self {
            coordinate,
            manifest,
            shared,
            native,
            kind,
            dependencies,
            supported,
        })
    }

    pub fn list(&self, mut output: impl Write) -> PmResult<()> {
        let mut write = || -> std::io::Result<()> {
            writeln!(output, "Cone.toml\n{}", self.manifest)?;
            writeln!(output, "{}.tar.zst\n  Cone.toml", self.coordinate.version())?;
            for name in self.shared.keys() {
                writeln!(output, "  {}", name.display())?;
            }
            for (triple, files) in &self.native {
                writeln!(output, "{}/{triple}.tar.zst", self.coordinate.version())?;
                for name in files.keys() {
                    writeln!(output, "  {}", name.display())?;
                }
            }
            Ok(())
        };
        write().map_err(|e| error(e.to_string()))
    }

    pub fn write(
        &self,
        output: &Path,
        cache: &PackageCache,
        verify: impl FnOnce(&Path) -> PmResult<()>,
    ) -> PmResult<PathBuf> {
        let directory = output
            .join(self.coordinate.group())
            .join(self.coordinate.name());
        fs::create_dir_all(&directory).map_err(|e| PmError::io(&directory, e))?;
        let stage = tempfile::tempdir_in(&directory).map_err(|e| PmError::io(&directory, e))?;
        let version = self.coordinate.version();
        let source = format!("{version}.tar.zst");
        let common = stage.path().join(&source);
        write_archive(&common, &self.shared, Some(self.manifest.as_bytes()))?;
        let mut hashes = BTreeMap::new();
        let mut paths = Vec::new();
        for (target, files) in &self.native {
            let name = Path::new(version).join(format!("{target}.tar.zst"));
            let path = stage.path().join(&name);
            write_archive(&path, files, None)?;
            hashes.insert(target.clone(), digest(&path)?);
            paths.push(name);
        }
        let record = version_record(
            &self.coordinate,
            self.kind,
            self.dependencies.clone(),
            self.supported.clone(),
            digest(&common)?,
            hashes,
        );
        let preview = PathBuf::from(format!("{version}.json"));
        super::registry::write_json(&stage.path().join(&preview), &record)?;
        verify(&common)?;
        let lock = directory.join(version);
        let _guard = cache.lock("package-output", lock.as_os_str().as_encoded_bytes())?;
        paths.extend([preview, PathBuf::from(&source)]);
        for name in paths {
            let destination = directory.join(&name);
            let parent = destination.parent().expect("package file has a parent");
            fs::create_dir_all(parent).map_err(|e| PmError::io(parent, e))?;
            fs::rename(stage.path().join(name), &destination)
                .map_err(|e| PmError::io(&destination, e))?;
        }
        Ok(directory.join(source))
    }

    pub fn unpack_check(&self, source: &Path, target: &str, root: &Path) -> PmResult<()> {
        if self
            .supported
            .as_ref()
            .is_some_and(|targets| !targets.iter().any(|t| t == target))
        {
            return Err(error(format!(
                "{} does not support check target {target}",
                self.coordinate
            )));
        }
        crate::sources::registry::archive::extract(source, root)?;
        if let Some(files) = self.native.get(target) {
            let archive = source
                .parent()
                .expect("packaged source")
                .join(self.coordinate.version())
                .join(format!("{target}.tar.zst"));
            crate::sources::registry::archive::extract_native(
                &archive,
                root,
                &files.keys().cloned().collect(),
            )?;
        }
        Ok(())
    }
}

fn write_archive(
    path: &Path,
    entries: &BTreeMap<PathBuf, PathBuf>,
    manifest: Option<&[u8]>,
) -> PmResult<()> {
    let parent = path.parent().expect("archive directory");
    fs::create_dir_all(parent).map_err(|e| PmError::io(parent, e))?;
    let write = || -> std::io::Result<()> {
        let output = fs::File::create(path)?;
        let mut archive = tar::Builder::new(zstd::Encoder::new(output, 3)?);
        if let Some(text) = manifest {
            append(
                &mut archive,
                Path::new("Cone.toml"),
                text.len() as u64,
                false,
                text,
            )?;
        }
        for (name, source) in entries {
            let info = fs::metadata(source)?;
            if info.is_dir() {
                append(&mut archive, name, 0, true, std::io::empty())?;
            } else {
                append(
                    &mut archive,
                    name,
                    info.len(),
                    false,
                    fs::File::open(source)?,
                )?;
            }
        }
        archive.into_inner()?.finish()?;
        Ok(())
    };
    write().map_err(|e| PmError::io(path, e))
}

fn append<W: Write>(
    archive: &mut tar::Builder<W>,
    name: &Path,
    length: u64,
    directory: bool,
    input: impl Read,
) -> std::io::Result<()> {
    let mut header = tar::Header::new_gnu();
    header.set_size(length);
    header.set_mode(if directory { 0o755 } else { 0o644 });
    header.set_entry_type(if directory {
        tar::EntryType::Directory
    } else {
        tar::EntryType::Regular
    });
    header.set_mtime(0);
    header.set_uid(0);
    header.set_gid(0);
    header.set_cksum();
    archive.append_data(&mut header, name, input)
}
