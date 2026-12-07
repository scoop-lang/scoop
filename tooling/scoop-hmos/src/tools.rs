use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

pub fn executable(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

pub fn root() -> Result<PathBuf> {
    Ok(env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .context("cannot locate the scoop-hmos installation")?
        .to_owned())
}

pub fn driver() -> Result<PathBuf> {
    match env::var_os("SCOOP_EXECUTABLE") {
        Some(path) => Ok(std::path::absolute(path)?),
        None => {
            Ok(root()?
                .join("bin")
                .join(executable(if cfg!(windows) { "sco" } else { "scoop" })))
        }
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

pub fn output(command: &mut Command) -> Result<String> {
    let result = command
        .output()
        .with_context(|| format!("start {}", command.get_program().display()))?;
    let stdout = String::from_utf8(result.stdout).context("tool output is not UTF-8")?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    ensure!(
        result.status.success(),
        "{} exited with {}\n{stdout}{stderr}",
        command.get_program().display(),
        result.status
    );
    if !stderr.is_empty() {
        eprint!("{stderr}");
    }
    Ok(stdout)
}

pub fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

pub fn write_file(path: &Path, contents: &[u8]) -> Result<()> {
    if read_optional(path)?.as_deref() == Some(contents) {
        return Ok(());
    }
    let parent = path.parent().context("missing parent directory")?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(contents)?;
    file.persist(path)
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Local {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scoop_executable: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scoop_sysroot: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scoop_hmos_executable: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_line_tools: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub llvm_prefix: Option<PathBuf>,
}

impl Local {
    pub fn load(directory: &Path) -> Result<Self> {
        let path = directory.join("scoop.local.json");
        let mut value = match read_optional(&path)? {
            Some(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("read {}", path.display()))?,
            None => Self::default(),
        };
        value.apply_environment()?;
        Ok(value)
    }

    pub fn current() -> Result<Self> {
        let mut value = Self {
            scoop_executable: Some(driver()?),
            scoop_hmos_executable: Some(env::current_exe()?),
            ..Self::default()
        };
        value.apply_environment()?;
        Ok(value)
    }

    fn apply_environment(&mut self) -> Result<()> {
        for (key, setting) in [
            ("SCOOP_EXECUTABLE", &mut self.scoop_executable),
            ("SCOOP_SYSROOT", &mut self.scoop_sysroot),
            ("SCOOP_HMOS_EXECUTABLE", &mut self.scoop_hmos_executable),
            ("SCOOP_HMOS_HOME", &mut self.command_line_tools),
            ("LLVM_SYS_221_PREFIX", &mut self.llvm_prefix),
        ] {
            if let Some(path) = env::var_os(key) {
                *setting = Some(std::path::absolute(path)?);
            }
        }
        Ok(())
    }

    pub fn scoop(&self) -> Result<PathBuf> {
        self.scoop_executable.clone().map_or_else(driver, Ok)
    }

    pub fn configure_scoop(&self, command: &mut Command) {
        if let Some(path) = &self.scoop_sysroot {
            command.env("SCOOP_SYSROOT", path);
        }
        if let Some(path) = &self.llvm_prefix {
            command.env("LLVM_SYS_221_PREFIX", path);
        }
    }
}
