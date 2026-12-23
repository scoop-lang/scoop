use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scoop_process::CommandExt;

use crate::{Result, args::Cli, data::SavedBuild};

pub struct Tools {
    pub driver: PathBuf,
    pub sysroot: PathBuf,
    pub package_manager: PathBuf,
    llvm_profdata: Option<PathBuf>,
    llvm_profgen: Option<PathBuf>,
}

fn driver_path(
    explicit: Option<PathBuf>,
    saved: Option<&SavedBuild>,
    install: &Path,
) -> Result<PathBuf> {
    Ok(explicit
        .or_else(|| std::env::var_os("SCOOP_DRIVER").map(PathBuf::from))
        .or(saved.map(|saved| saved.driver.to_path_buf()).transpose()?)
        .unwrap_or_else(|| {
            install
                .join("bin")
                .join(if cfg!(windows) { "sco.exe" } else { "scoop" })
        }))
}

pub fn completion_pm(args: &clap::ArgMatches) -> Option<Command> {
    if let Some(pm) = args.get_one::<PathBuf>("package_manager") {
        return Some(Command::new(pm));
    }
    let exe = std::env::current_exe().ok()?;
    let driver = driver_path(
        args.get_one::<PathBuf>("scoop").cloned(),
        None,
        exe.ancestors().nth(4)?,
    )
    .ok()?;
    Some(Command::new(driver.with_file_name(
        scoop_toolchain::host_executable_name("scoop-pm"),
    )))
}

impl Tools {
    pub fn resolve(cli: &Cli, saved: Option<&SavedBuild>, cwd: &Path) -> Result<Self> {
        let exe = std::env::current_exe()?;
        let install = exe
            .ancestors()
            .nth(4)
            .ok_or("cannot locate command installation")?;
        let driver = driver_path(cli.scoop.clone(), saved, install)?;
        let driver = cwd.join(driver);
        let sysroot = cli
            .sysroot
            .clone()
            .or_else(|| std::env::var_os("SCOOP_SYSROOT").map(PathBuf::from))
            .or(saved
                .map(|saved| saved.invocation.sysroot.to_path_buf())
                .transpose()?)
            .unwrap_or_else(|| install.to_owned());
        let same_driver =
            saved.is_some_and(|saved| saved.driver.to_path_buf().is_ok_and(|path| path == driver));
        let package_manager = cli
            .package_manager
            .clone()
            .or(if same_driver {
                saved
                    .map(|saved| saved.invocation.package_manager.to_path_buf())
                    .transpose()?
            } else {
                None
            })
            .unwrap_or_else(|| {
                driver.with_file_name(scoop_toolchain::host_executable_name("scoop-pm"))
            });
        Ok(Self {
            driver,
            sysroot: cwd.join(sysroot),
            package_manager: cwd.join(package_manager),
            llvm_profdata: cli.llvm_profdata.as_ref().map(|path| cwd.join(path)),
            llvm_profgen: cli.llvm_profgen.as_ref().map(|path| cwd.join(path)),
        })
    }

    pub fn profdata(&self) -> Result<PathBuf> {
        self.llvm_tool("llvm-profdata", self.llvm_profdata.as_deref())
    }

    pub fn profgen(&self) -> Result<PathBuf> {
        self.llvm_tool("llvm-profgen", self.llvm_profgen.as_deref())
    }

    fn llvm_tool(&self, name: &str, explicit: Option<&Path>) -> Result<PathBuf> {
        if let Some(path) = explicit {
            return Ok(path.to_owned());
        }
        for candidate in [
            self.sysroot
                .join("libexec/llvm/bin")
                .join(scoop_toolchain::host_executable_name(name)),
            self.sysroot
                .join("bin")
                .join(scoop_toolchain::host_executable_name(format!(
                    "scoop-{name}"
                ))),
        ] {
            if candidate.try_exists()? {
                return Ok(candidate);
            }
        }
        Err(format!("paired {name} is missing from {}; install the matching host tools, or use --{name} for a development build",self.sysroot.display()).into())
    }
}

pub fn merge(
    tools: &Tools,
    raw: &std::collections::BTreeMap<PathBuf, u64>,
    output: &Path,
) -> Result<()> {
    use std::io::Write;
    let mut command = Command::new(tools.profdata()?);
    command
        .args(["merge", "--failure-mode=any", "--sparse=false", "-o"])
        .arg(output);
    for (path, weight) in raw {
        if *weight == 1 {
            command.arg(path);
        } else {
            let mut argument = std::ffi::OsString::from(format!("--weighted-input={weight},"));
            argument.push(path);
            command.arg(argument);
        }
    }
    let result = command
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped())
        .scoop_spawn()?
        .wait_with_output()?;
    std::io::stderr().write_all(&result.stderr)?;
    // LLVM 23 reports saturated counters on stderr even when the merge exits successfully.
    if String::from_utf8_lossy(&result.stderr)
        .lines()
        .any(|line| line == "counter overflow" || line.ends_with(": counter overflow"))
    {
        return Err("profile counter overflow while merging training runs".into());
    }
    if !result.status.success() {
        return Err(format!(
            "profile merge failed ({}); previous merged data was retained",
            result.status
        )
        .into());
    }
    Ok(())
}

pub fn summary(compiler: &Path, index: &Path, output: &Path) -> Result<()> {
    let result = Command::new(compiler)
        .arg("profile-summary")
        .arg(index)
        .args(["--message-format", "json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .scoop_spawn()?
        .wait_with_output()?;
    if !result.status.success() {
        use std::io::Write;
        std::io::stderr().write_all(&result.stderr)?;
        return Err(format!("profile summary failed ({})", result.status).into());
    }
    let _: serde_json::Value = serde_json::from_slice(&result.stdout)?;
    fs::write(output, &result.stdout)?;
    Ok(())
}
