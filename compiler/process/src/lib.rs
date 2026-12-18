//! Scoped child-process I/O and interruption handling for compiler tools.
use std::io::{self, IsTerminal, Read, Write};
use std::ops::{Deref, DerefMut};
use std::process::{Child, ChildStderr, Command, ExitStatus, Output, Stdio};

#[cfg(unix)]
mod signals;
#[cfg(windows)]
#[path = "windows.rs"]
mod signals;

mod depfile;
pub use depfile::parse_make_dependencies;
mod lock;
pub use lock::open_build_lock;
mod workers;
pub use workers::{WorkerSlot, WorkerSlots};

/// Run the selected image with a distinct argv[0], inherited I/O and environment.
#[cfg(windows)]
pub fn run_program(
    executable: &std::path::Path,
    argv0: &std::path::Path,
    args: &[std::ffi::OsString],
    cwd: &std::path::Path,
) -> io::Result<ExitStatus> {
    initialize()?;
    signals::program::run(executable, argv0, args, cwd)
}

pub fn initialize() -> io::Result<()> {
    #[cfg(any(unix, windows))]
    signals::initialize()?;
    Ok(())
}

// Only the build driver owns a tree of noninteractive tools. Programs run by
// other commands may handle interrupts themselves or need to finish a report.
static BUILD_PROGRESS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub fn initialize_build(report_progress: bool) -> io::Result<()> {
    let _ = BUILD_PROGRESS.set(report_progress);
    initialize()
}

#[cfg(any(unix, windows))]
fn report_cancellation() {
    if BUILD_PROGRESS.get() == Some(&true) {
        let _ = writeln!(io::stderr().lock(), "{:>12} build", "Cancelling");
    }
}

#[cfg(any(unix, windows))]
fn finish_cancelled_build() {
    // Normally the driver reaps its tools, drops staging files and exits first.
    // A blocking cache lock or in-process work may prevent it from getting there.
    std::thread::sleep(std::time::Duration::from_millis(250));
    finish_interruption();
}

pub fn interrupted_signal() -> Option<i32> {
    #[cfg(any(unix, windows))]
    {
        signals::interrupted()
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

pub fn check_interrupted() -> io::Result<()> {
    if interrupted_signal().is_some() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "process interrupted",
        ))
    } else {
        Ok(())
    }
}

pub fn finish_interruption() {
    if let Some(signal) = interrupted_signal() {
        exit_with_signal(signal);
    }
}

pub fn exit_with_status(status: ExitStatus) -> ! {
    if let Some(code) = status.code() {
        std::process::exit(code);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            exit_with_signal(signal);
        }
    }
    std::process::exit(1)
}

fn exit_with_signal(signal: i32) -> ! {
    #[cfg(unix)]
    let _ = signal_hook::low_level::emulate_default_handler(signal);
    #[cfg(not(any(unix, windows)))]
    let _ = signal;
    #[cfg(windows)]
    std::process::exit(signal);
    #[cfg(not(windows))]
    std::process::exit(1)
}

pub fn interactive_stderr() -> bool {
    io::stderr().is_terminal()
        && std::env::var_os("CI").is_none()
        && std::env::var("TERM").as_deref() != Ok("dumb")
}

pub trait CommandExt {
    fn scoop_spawn(&mut self) -> io::Result<ToolChild>;
    /// Capture stdout/stderr for a noninteractive compiler tool.
    fn scoop_output(&mut self) -> io::Result<Output>;
    /// Send input while concurrently draining both output pipes.
    fn scoop_output_with_input(&mut self, input: &[u8]) -> io::Result<Output>;
    /// Drain stderr as it arrives, retaining the bytes needed for diagnostics.
    fn scoop_output_with_input_and_stderr(
        &mut self,
        input: &[u8],
        read_stderr: fn(ChildStderr) -> io::Result<Vec<u8>>,
    ) -> io::Result<Output>;
}

impl CommandExt for Command {
    fn scoop_spawn(&mut self) -> io::Result<ToolChild> {
        initialize()?;
        check_interrupted()?;
        #[cfg(any(unix, windows))]
        let child = signals::spawn(self)?;
        #[cfg(not(any(unix, windows)))]
        let child = self.spawn()?;
        Ok(ToolChild {
            child,
            registered: true,
        })
    }

    fn scoop_output(&mut self) -> io::Result<Output> {
        self.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .scoop_spawn()?
            .wait_with_output()
    }

    fn scoop_output_with_input(&mut self, input: &[u8]) -> io::Result<Output> {
        self.scoop_output_with_input_and_stderr(input, read_pipe)
    }

    fn scoop_output_with_input_and_stderr(
        &mut self,
        input: &[u8],
        read_stderr: fn(ChildStderr) -> io::Result<Vec<u8>>,
    ) -> io::Result<Output> {
        let mut child = self
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .scoop_spawn()?;
        let mut stdin = child.stdin.take().expect("stdin was configured as a pipe");
        std::thread::scope(|scope| {
            let writer = scope.spawn(move || stdin.write_all(input));
            let output = child.wait_with_stderr(read_stderr);
            let written = writer
                .join()
                .map_err(|_| io::Error::other("stdin writer panicked"))?;
            let output = output?;
            // A compiler may stop reading after diagnosing invalid input. Preserve
            // its diagnostic and exit status instead of replacing them with EPIPE.
            if output.status.success() {
                written?;
            }
            Ok(output)
        })
    }
}

pub struct ToolChild {
    child: Child,
    registered: bool,
}

impl Deref for ToolChild {
    type Target = Child;
    fn deref(&self) -> &Child {
        &self.child
    }
}
impl DerefMut for ToolChild {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl ToolChild {
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        #[cfg(any(unix, windows))]
        let status = signals::try_wait(&mut self.child, &mut self.registered)?;
        #[cfg(not(any(unix, windows)))]
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.registered = false;
        }
        Ok(status)
    }

    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        loop {
            if let Some(status) = self.try_wait()? {
                return Ok(status);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    pub fn wait_with_output(self) -> io::Result<Output> {
        self.wait_with_stderr(read_pipe)
    }

    fn wait_with_stderr(
        mut self,
        read_stderr: fn(ChildStderr) -> io::Result<Vec<u8>>,
    ) -> io::Result<Output> {
        drop(self.child.stdin.take());
        let stdout = self.child.stdout.take();
        let stderr = self.child.stderr.take();
        let stdout = std::thread::spawn(move || stdout.map_or_else(|| Ok(Vec::new()), read_pipe));
        let stderr = std::thread::spawn(move || stderr.map_or_else(|| Ok(Vec::new()), read_stderr));
        let status = self.wait()?;
        let stdout = stdout
            .join()
            .map_err(|_| io::Error::other("stdout reader panicked"))??;
        let stderr = stderr
            .join()
            .map_err(|_| io::Error::other("stderr reader panicked"))??;
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    }
}

impl Drop for ToolChild {
    fn drop(&mut self) {
        if self.registered {
            let _ = self.child.kill();
            let _ = self.wait();
        }
    }
}

fn read_pipe(mut pipe: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes)?;
    Ok(bytes)
}
