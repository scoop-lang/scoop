use super::elf::{GNU_ELF_LINKER_SYMBOLS, GnuElfLinkPlan};
use super::*;
use crate::mobile_sdk::{CrtObjects, SdkLibraries};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MobileElfFinalLinkProfile {
    startup: ValidatedCBridgeToolchainInvocation,
    pub(super) data: Discovery,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Discovery {
    pub(super) output: OutputConfiguration,
    pub(super) native_roots: Vec<PathBuf>,
    linker: PathBuf,
    cxx: Option<crate::ValidatedCxxToolchain>,
    sdk: SdkLibraries,
    inputs: Vec<PathBuf>,
    libraries: Vec<PathBuf>,
}

impl MobileElfFinalLinkProfile {
    pub(super) fn resolve(
        startup: ValidatedCBridgeToolchainInvocation,
        options: &FinalLinkOptions,
        cxx: Option<crate::ValidatedCxxToolchain>,
        native_roots: Vec<PathBuf>,
    ) -> Result<Self, ToolchainError> {
        if options.mode == Some(LinkMode::Static) || options.unwind_prefix.is_some() {
            return Err(error(
                scoop_source::DiagnosticCode::E2301,
                "mobile ELF targets require dynamic system libraries and the selected SDK unwinder",
            ));
        }
        let output = OutputConfiguration::resolve(startup.target(), options)?;
        let sdk = SdkLibraries::resolve(&startup, output.kind() == FinalOutputKind::Executable)?;
        let mut libraries = Vec::new();
        if cxx.is_some() {
            libraries.push(sdk.cxx.join("libc++_static.a"));
            libraries.push(sdk.cxx.join("libc++abi.a"));
        }
        libraries.push(sdk.unwind.clone());
        libraries.push(sdk.builtins.clone());
        if startup.target_os() == scoop_target_data::TargetOs::Android {
            libraries.push(sdk.system.join("libm.so"));
            libraries.push(sdk.system.join("libdl.so"));
        }
        libraries.push(sdk.system.join("libc.so"));
        let linker = crate::clang_sdk::llvm_tool("ld.lld", options.linker.as_deref())?;
        let mut inputs = libraries.clone();
        for crt in sdk.program.iter().chain([&sdk.library]) {
            for obj in crt.start.iter().chain(&crt.end) {
                if !inputs.contains(obj) {
                    inputs.push(obj.clone());
                }
            }
        }
        for path in &inputs {
            if !path.is_file() {
                return Err(error(
                    scoop_source::DiagnosticCode::E2302,
                    format!("missing mobile SDK input {}", path.display()),
                ));
            }
        }
        inputs.push(startup.compiler_driver().to_owned());
        inputs.push(linker.clone());
        Ok(Self {
            startup,
            data: Discovery {
                output,
                native_roots,
                linker,
                cxx,
                sdk,
                inputs,
                libraries,
            },
        })
    }

    pub fn startup_toolchain(&self) -> &ValidatedCBridgeToolchainInvocation {
        &self.startup
    }

    pub fn linker_driver(&self) -> &Path {
        &self.data.linker
    }

    pub fn cxx(&self) -> bool {
        self.data.cxx.is_some()
    }

    pub fn system_library_directory(&self) -> &Path {
        &self.data.sdk.system
    }

    pub fn elf_inputs(&self) -> ElfLinkInputs<'_> {
        ElfLinkInputs {
            mode: LinkMode::Dynamic,
            system_paths: &self.data.inputs,
            compatibility_providers: &["libc.a", "libc.so"],
            conflicting_unwind_prefixes: &["libgcc_s.so"],
            linker_defined_symbols: GNU_ELF_LINKER_SYMBOLS,
            include_library_rpaths: false,
            resolve_indirect: false,
        }
    }

    pub fn linker_args(&self) -> Vec<&'static str> {
        self.data
            .sdk
            .options
            .iter()
            .copied()
            .chain(self.elf_plan().linker_args())
            .collect()
    }

    pub fn command(&self, scratch: &Path, output: &Path) -> Result<Command, ToolchainError> {
        let mut command = self.module_command(scratch, output, None)?;
        // Shared module links already set this on every ELF image.
        if self.startup.target_os() == scoop_target_data::TargetOs::Hmos {
            command.arg("-Wl,-rpath,$ORIGIN");
        }
        Ok(command)
    }

    pub fn module_command(
        &self,
        scratch: &Path,
        output: &Path,
        module: Option<&str>,
    ) -> Result<Command, ToolchainError> {
        let mut command = self.startup.driver_command();
        command
            .arg(crate::mobile_sdk::linker_argument(&self.data.linker))
            .args(self.data.sdk.options)
            .env("TMPDIR", scratch);
        if module.is_none() && self.data.output.kind() == FinalOutputKind::Executable {
            command
                .arg("-Xlinker")
                .arg(format!("--dynamic-linker={}", self.data.sdk.interpreter));
        }
        self.elf_plan()
            .configure_module(&mut command, scratch, output, module)?;
        command.args(&self.crt_for(module.is_some()).start);
        Ok(command)
    }

    pub fn append_system_libraries(&self, command: &mut Command) {
        self.append_module_libraries(command, false);
    }

    fn crt_for(&self, module: bool) -> &CrtObjects {
        let sdk = &self.data.sdk;
        if !module && let Some(program) = &sdk.program {
            return program;
        }
        &sdk.library
    }

    pub fn append_module_libraries(&self, command: &mut Command, module: bool) {
        command
            .arg("-Wl,--start-group")
            .args(&self.data.libraries)
            .arg("-Wl,--end-group")
            .args(&self.crt_for(module).end);
    }

    fn elf_plan(&self) -> GnuElfLinkPlan<'_> {
        GnuElfLinkPlan::new(
            &self.data.output,
            LinkMode::Dynamic,
            include_str!("../elf/lld-dynamic.ld"),
        )
    }
}

impl WireEncode for MobileElfFinalLinkProfile {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(5)?;
        encoder.field(1)?;
        self.startup.profile().contract().encode(encoder)?;
        encoder.field(2)?;
        self.data.output.encode(encoder)?;
        encoder.field(3)?;
        let arguments = self.linker_args();
        encoder.array(arguments.len() as u64)?;
        for argument in arguments {
            encoder.text(argument)?;
        }
        encoder.field(4)?;
        scoop_wire::sha256(self.elf_plan().metadata_script().as_bytes()).encode(encoder)?;
        encoder.field(5)?;
        match &self.data.cxx {
            Some(cxx) => {
                encoder.array(1)?;
                cxx.fingerprint().encode(encoder)
            }
            None => encoder.array(0),
        }
    }
}
