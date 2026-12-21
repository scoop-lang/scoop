//! WASI commands use the CRT and libraries for exactly one preview.
use super::*;

const FLAGS: &[&str] = &[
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
    wasm_ld: PathBuf,
    crt: PathBuf,
    libraries: Vec<PathBuf>,
}

fn library_directory(root: &Path, triple: &str) -> Result<PathBuf, ToolchainError> {
    let path = root.join("lib").join(triple);
    if path.join("crt1-command.o").is_file() {
        return Ok(path);
    }
    if triple == "wasm32-wasip1" {
        let legacy = root.join("lib/wasm32-wasi");
        if legacy.join("crt1-command.o").is_file() {
            return Ok(legacy);
        }
    }
    Err(error(
        scoop_source::DiagnosticCode::E2302,
        format!(
            "missing WASI command CRT for {triple} in {}",
            path.display()
        ),
    ))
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
        let target =
            scoop_target_data::definition(startup.target().id()).expect("registered WASI target");
        let root = startup.native_sysroot().expect("WASI SDK");
        let dir = library_directory(root, target.canonical())?;
        let component = target.env != "p1";
        let linker = crate::clang_sdk::llvm_tool(
            if component {
                "wasm-component-ld"
            } else {
                "wasm-ld"
            },
            options.linker.as_deref(),
        )?;
        // Use the same LLD for the component and its standalone DWARF module.
        let wasm_ld = if component {
            let paired = linker.with_file_name(crate::host_executable_name("wasm-ld"));
            crate::clang_sdk::llvm_tool("wasm-ld", Some(&paired))?
        } else {
            linker.clone()
        };
        let mut libraries = Vec::new();
        if target.env == "p3" {
            libraries.push(dir.join("libpthread.a"));
        }
        libraries.push(dir.join("libc.a"));
        // Installed targets include builtins next to libc. A development
        // wasi-sdk keeps them outside share/wasi-sysroot, under lib/clang.
        let bundled = dir.join("libclang_rt.builtins-wasm32.a");
        let resource = root.parent().and_then(Path::parent).map(|prefix| {
            prefix
                .join("lib/clang/23/lib")
                .join(target.llvm_triple)
                .join("libclang_rt.builtins.a")
        });
        libraries.push(if bundled.is_file() {
            bundled
        } else if let Some(path) = resource.filter(|path| path.is_file()) {
            path
        } else {
            startup.compiler_builtins_archive()?
        });
        if let Some(missing) = libraries.iter().find(|path| !path.is_file()) {
            return Err(error(
                scoop_source::DiagnosticCode::E2302,
                format!(
                    "missing WASI linker input for {}: {}",
                    target.canonical(),
                    missing.display()
                ),
            ));
        }
        Ok(Self {
            startup,
            native_roots,
            linker,
            wasm_ld,
            crt: dir.join("crt1-command.o"),
            libraries,
        })
    }

    pub fn crt(&self) -> &Path {
        &self.crt
    }

    pub fn libraries(&self) -> &[PathBuf] {
        &self.libraries
    }

    pub fn component_export(&self) -> Option<&'static str> {
        match scoop_target_data::definition(self.startup.target().id())
            .expect("registered WASI target")
            .env
        {
            "p2" => Some("wasi:cli/run@0.2."),
            "p3" => Some("wasi:cli/run@0.3."),
            _ => None,
        }
    }

    pub(super) fn flags(&self) -> Vec<&'static str> {
        let mut flags = FLAGS.to_vec();
        if self.startup.target() == scoop_target_data::WASM32_WASIP3 {
            flags.push("--cooperative-threading");
        }
        flags
    }

    fn configure(&self, mut command: Command, scratch: &Path, output: &Path) -> Command {
        command
            .env("TMPDIR", scratch)
            .args(self.flags())
            .arg("-o")
            .arg(output)
            .arg(&self.crt);
        command
    }

    pub fn core_command(&self, scratch: &Path, output: &Path) -> Command {
        self.configure(Command::new(&self.wasm_ld), scratch, output)
    }

    pub fn command(&self, scratch: &Path, output: &Path) -> Command {
        let mut command = Command::new(&self.linker);
        if self.component_export().is_some() {
            command
                .arg("--wasm-ld-path")
                .arg(&self.wasm_ld)
                .args(["--wasi-adapter", "none"]);
        }
        self.configure(command, scratch, output)
    }
}

impl WireEncode for WasiFinalLinkProfile {
    fn encode(&self, e: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        e.array(2)?;
        self.startup.profile().contract().encode(e)?;
        let flags = self.flags();
        e.array(flags.len() as u64)?;
        for flag in flags {
            e.text(flag)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_sdk_directory_is_only_a_preview_one_fallback() {
        let root = tempfile::tempdir().unwrap();
        let lib = root.path().join("lib/wasm32-wasi");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("crt1-command.o"), []).unwrap();
        assert_eq!(
            library_directory(root.path(), "wasm32-wasip1").unwrap(),
            lib
        );
        for t in ["wasm32-wasip2", "wasm32-wasip3"] {
            assert!(
                library_directory(root.path(), t)
                    .unwrap_err()
                    .to_string()
                    .contains(t)
            );
        }
    }
}
