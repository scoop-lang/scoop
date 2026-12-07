use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};

pub fn root() -> Result<PathBuf> {
    let executable = env::current_exe()?;
    Ok(executable
        .parent()
        .and_then(Path::parent)
        .context("cannot locate the scoop-ios installation")?
        .to_owned())
}

pub fn driver() -> Result<PathBuf> {
    match env::var_os("SCOOP_EXECUTABLE") {
        Some(path) => Ok(std::path::absolute(path)?),
        None => Ok(root()?.join("bin/scoop")),
    }
}

pub fn run(command: &mut Command) -> Result<()> {
    let program = command.get_program().to_owned();
    let status = command
        .status()
        .with_context(|| format!("start {}", program.display()))?;
    ensure!(
        status.success(),
        "{} exited with {status}",
        program.display()
    );
    Ok(())
}

pub fn write_file(path: &Path, contents: &[u8]) -> Result<()> {
    let parent = path.parent().context("missing parent directory")?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(contents)?;
    file.persist(path)
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

pub fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(contents) => Ok(Some(contents)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}
