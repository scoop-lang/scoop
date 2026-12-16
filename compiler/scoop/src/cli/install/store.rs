//! File ownership for user-installed tools. The lock covers only the final update.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use scoop::BuildResult;
use scoop_identity::ConeCoordinate;
use scoop_manifest::DependencyCoordinateKey as Key;
use scoop_protocol::package::InstallEntriesV1;
use scoop_toolchain::{host_executable_name, valid_tool_name};
use serde::{Deserialize, Serialize};

use super::{DRIVER_NAME, config};

#[derive(Clone, Serialize, Deserialize)]
struct Installed {
    version: String,
    entries: InstallEntriesV1,
}
type Packages = BTreeMap<Key, Installed>;

fn describe(mut out: impl Write, key: &Key, package: &Installed) -> io::Result<()> {
    writeln!(out, "{key}:{}", package.version)?;
    if let Some(bin) = &package.entries.bin {
        writeln!(out, "    bin          {bin}")?;
    }
    if let Some(command) = &package.entries.subcommand {
        writeln!(out, "    subcommand   {DRIVER_NAME} {command}")?;
    }
    if let Some(generator) = &package.entries.generator {
        writeln!(out, "    generator    {generator}")?;
    }
    Ok(())
}

pub(super) fn paths(entries: &InstallEntriesV1) -> BuildResult<BTreeSet<PathBuf>> {
    let mut paths = BTreeSet::new();
    for (dir, prefix, entry) in [
        ("bin", "", &entries.bin),
        ("commands", "scoop-", &entries.subcommand),
        ("generators", "", &entries.generator),
    ] {
        if let Some(name) = entry {
            if !valid_tool_name(name) {
                return Err(config(format!(
                    "invalid [tool.install] entry name {name:?}"
                )));
            }
            paths.insert(Path::new(dir).join(host_executable_name(format!("{prefix}{name}"))));
        }
    }
    if paths.is_empty() {
        return Err(config(
            "[tool.install] must declare bin, subcommand or generator",
        ));
    }
    Ok(paths)
}

fn read(home: &Path) -> BuildResult<Packages> {
    let path = home.join("installed.json");
    match File::open(&path) {
        Ok(file) => serde_json::from_reader(io::BufReader::new(file))
            .map_err(|e| config(format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Packages::new()),
        Err(e) => Err(config(format!("{}: {e}", path.display()))),
    }
}

pub(super) fn list(home: &Path) -> BuildResult<()> {
    let mut out = io::stdout().lock();
    for (key, package) in read(home)? {
        describe(&mut out, &key, &package).map_err(config)?;
    }
    Ok(())
}

pub(super) fn install(
    home: &Path,
    coordinate: &ConeCoordinate,
    entries: InstallEntriesV1,
    executable: &Path,
) -> BuildResult<()> {
    let key = Key::from_coordinate(coordinate);
    let package = Installed {
        version: coordinate.version().to_owned(),
        entries,
    };
    replace(home, &key, Some((&package, executable)))?;
    let mut out = io::stdout().lock();
    write!(out, "Installed ").map_err(config)?;
    describe(&mut out, &key, &package).map_err(config)
}

pub(super) fn uninstall(home: &Path, key: &Key) -> BuildResult<()> {
    replace(home, key, None)?;
    writeln!(io::stdout().lock(), "Uninstalled {key}").map_err(config)
}

fn replace(home: &Path, key: &Key, next: Option<(&Installed, &Path)>) -> BuildResult<()> {
    fs::create_dir_all(home).map_err(config)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(home.join("install.lock"))
        .map_err(config)?;
    fs4::FileExt::lock(&lock).map_err(config)?;
    let mut packages = read(home)?;
    let previous = packages.remove(key);
    if previous.is_none() && next.is_none() {
        return Err(config(format!("{key} is not installed")));
    }
    let old = previous
        .as_ref()
        .map(|p| paths(&p.entries))
        .transpose()?
        .unwrap_or_default();
    let mut staged = Vec::new();
    if let Some((package, program)) = next {
        let new = paths(&package.entries)?;
        for (owner, other) in &packages {
            if let Some(collision) = new.intersection(&paths(&other.entries)?).next() {
                return Err(config(format!(
                    "{} is already installed by {owner}",
                    collision.display()
                )));
            }
        }
        for relative in new {
            let destination = home.join(&relative);
            if !old.contains(&relative) && destination.try_exists().map_err(config)? {
                return Err(config(format!(
                    "refusing to overwrite {}",
                    destination.display()
                )));
            }
            let directory = destination.parent().expect("tool has an entry directory");
            fs::create_dir_all(directory).map_err(config)?;
            let temporary = tempfile::NamedTempFile::new_in(directory)
                .map_err(config)?
                .into_temp_path();
            fs::copy(program, &temporary).map_err(config)?;
            staged.push((temporary, destination));
        }
        packages.insert(key.clone(), package.clone());
    }
    let mut record = tempfile::NamedTempFile::new_in(home).map_err(config)?;
    serde_json::to_writer_pretty(&mut record, &packages).map_err(config)?;
    record.flush().map_err(config)?;
    let backup = tempfile::tempdir_in(home).map_err(config)?;
    let mut saved = Vec::new();
    let mut created = Vec::new();
    scoop_process::check_interrupted().map_err(config)?;
    let result = (|| -> io::Result<()> {
        for relative in old {
            let path = home.join(relative);
            if path.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::IsADirectory,
                    format!("expected a tool file at {}", path.display()),
                ));
            }
            let held = backup.path().join(saved.len().to_string());
            match fs::rename(&path, &held) {
                Ok(()) => saved.push((held, path)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            }
        }
        for (temporary, path) in staged {
            temporary.persist_noclobber(&path).map_err(|e| e.error)?;
            created.push(path);
        }
        record
            .persist(home.join("installed.json"))
            .map_err(|e| e.error)?;
        Ok(())
    })();
    if let Err(error) = result {
        let mut failures = Vec::new();
        for path in created {
            if let Err(e) = fs::remove_file(&path) {
                failures.push(format!("{}: {e}", path.display()));
            }
        }
        for (held, path) in saved {
            if let Err(e) = fs::rename(held, &path) {
                failures.push(format!("{}: {e}", path.display()));
            }
        }
        if failures.is_empty() {
            return Err(config(format!("cannot update {key}: {error}")));
        }
        return Err(config(format!(
            "cannot update {key}: {error}; failed to restore {} (backups in {})",
            failures.join(", "),
            backup.keep().display()
        )));
    }
    Ok(())
}
