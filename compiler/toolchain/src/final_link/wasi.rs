//! WASI Preview 1 commands own memory and export _start.
use super::*;
pub(super) const FLAGS: &[&str] = &[
    "--fatal-warnings",
    "--gc-sections",
    "-z",
    "stack-size=1048576",
];
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WasiFinalLinkProfile {
    pub(super) startup: ValidatedCBridgeToolchainInvocation,
    pub(super) native_roots: Vec<PathBuf>,
    pub(super) linker: PathBuf,
    inputs: [PathBuf; 3],
}
impl WasiFinalLinkProfile {
    pub(super) fn resolve(
        startup: ValidatedCBridgeToolchainInvocation,
        options: &FinalLinkOptions,
        cxx: Option<crate::ValidatedCxxToolchain>,
        native_roots: Vec<PathBuf>,
    ) -> Result<Self, ToolchainError> {
        if options.output_kind != FinalOutputKind::Executable
            || options.mode == Some(LinkMode::Dynamic)
            || options.unwind_prefix.is_some()
            || cxx.is_some()
        {
            return Err(error(
                scoop_source::DiagnosticCode::E2301,
                "WASI requires a static command and the WASI C SDK",
            ));
        }
        OutputConfiguration::resolve(startup.target(), options)?;
        let linker = crate::clang_sdk::llvm_tool("wasm-ld", options.linker.as_deref())?;
        let root = startup.native_sysroot().expect("WASI SDK").join("lib");
        let libraries = ["wasm32-wasip1", "wasm32-wasi"]
            .into_iter()
            .map(|name| root.join(name))
            .find(|p| p.join("crt1-command.o").is_file())
            .ok_or_else(|| {
                error(
                    scoop_source::DiagnosticCode::E2302,
                    format!("missing WASI command CRT under {}", root.display()),
                )
            })?;
        // A self-contained target SDK may ship builtins next to libc. With
        // wasi-sdk they live in the Clang resource directory instead.
        let bundled = libraries.join("libclang_rt.builtins-wasm32.a");
        let builtins = if bundled.is_file() {
            bundled
        } else {
            startup.compiler_builtins_archive()?
        };
        let inputs = [
            libraries.join("crt1-command.o"),
            libraries.join("libc.a"),
            builtins,
        ];
        if let Some(missing) = inputs.iter().find(|path| !path.is_file()) {
            return Err(error(
                scoop_source::DiagnosticCode::E2302,
                format!("missing WASI linker input {}", missing.display()),
            ));
        }
        Ok(Self {
            startup,
            native_roots,
            linker,
            inputs,
        })
    }
    pub fn inputs(&self) -> &[PathBuf; 3] {
        &self.inputs
    }
    pub fn command(&self, scratch: &Path, output: &Path) -> Result<Command, ToolchainError> {
        let mut command = Command::new(&self.linker);
        command
            .env("TMPDIR", scratch)
            .args(FLAGS)
            .arg("-o")
            .arg(output)
            .arg(&self.inputs()[0]);
        Ok(command)
    }
}
impl WireEncode for WasiFinalLinkProfile {
    fn encode(&self, e: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        e.array(2)?;
        self.startup.profile().contract().encode(e)?;
        e.array(FLAGS.len() as u64)?;
        for flag in FLAGS {
            e.text(flag)?;
        }
        Ok(())
    }
}
