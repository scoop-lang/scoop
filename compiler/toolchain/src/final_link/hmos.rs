use super::elf::{GNU_ELF_LINKER_SYMBOLS, GnuElfLinkPlan};
use super::*;
use crate::hmos::SdkLibraries;

const OPTIONS: &[&str] = &[
    "-nostdlib",
    "-Wl,--exclude-libs,libc++_static.a:libc++abi.a:libunwind.a:libclang_rt.builtins.a",
    "-Wl,-rpath,$ORIGIN",
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HmosFinalLinkProfile {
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
    start_objects: Vec<PathBuf>,
    end_object: PathBuf,
}

impl HmosFinalLinkProfile {
    pub(super) fn resolve(
        startup: ValidatedCBridgeToolchainInvocation,
        options: &FinalLinkOptions,
        cxx: Option<crate::ValidatedCxxToolchain>,
        native_roots: Vec<PathBuf>,
    ) -> Result<Self, ToolchainError> {
        if options.mode == Some(LinkMode::Static) || options.unwind_prefix.is_some() {
            return Err(error(
                scoop_source::DiagnosticCode::E2301,
                "HMOS requires dynamic system libraries and the selected OHOS SDK unwinder",
            ));
        }
        let output = OutputConfiguration::resolve(startup.target(), options)?;
        let sdk = SdkLibraries::resolve(startup.native_sysroot().expect("HMOS sysroot"))?;
        let mut inputs = Vec::new();
        if cxx.is_some() {
            inputs.push(sdk.required(sdk.cxx.join("libc++_static.a"))?);
            inputs.push(sdk.required(sdk.cxx.join("libc++abi.a"))?);
        }
        inputs.push(sdk.required(sdk.cxx.join("libunwind.a"))?);
        inputs.push(sdk.required(sdk.compiler_rt.join("libclang_rt.builtins.a"))?);
        inputs.push(sdk.required(sdk.system.join("libc.so"))?);
        let mut start_objects = Vec::new();
        if output.kind() == FinalOutputKind::Executable {
            start_objects.push(sdk.required(sdk.system.join("Scrt1.o"))?);
        }
        start_objects.push(sdk.required(sdk.system.join("crti.o"))?);
        start_objects.push(sdk.required(sdk.compiler_rt.join("clang_rt.crtbegin.o"))?);
        let end_object = sdk.required(sdk.compiler_rt.join("clang_rt.crtend.o"))?;
        sdk.required(sdk.system.join("crtn.o"))?;
        let linker = crate::clang_sdk::llvm_tool("ld.lld", options.linker.as_deref())?;
        let libraries = inputs.clone();
        inputs.extend(start_objects.iter().cloned());
        inputs.push(end_object.clone());
        inputs.push(sdk.system.join("crtn.o"));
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
                start_objects,
                end_object,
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
        OPTIONS
            .iter()
            .copied()
            .chain(self.elf_plan().linker_args())
            .collect()
    }

    pub fn command(&self, scratch: &Path, output: &Path) -> Result<Command, ToolchainError> {
        let mut command = self.startup.driver_command();
        command
            .arg(crate::hmos::linker_argument(&self.data.linker))
            .args(OPTIONS)
            .env("TMPDIR", scratch);
        if self.data.output.kind() == FinalOutputKind::Executable {
            command.args(["-Xlinker", "--dynamic-linker=/lib/ld-musl-aarch64.so.1"]);
        }
        self.elf_plan()
            .configure_command(&mut command, scratch, output)?;
        command.args(&self.data.start_objects);
        Ok(command)
    }

    pub fn append_system_libraries(&self, command: &mut Command) {
        command
            .arg("-Wl,--start-group")
            .args(&self.data.libraries)
            .arg("-Wl,--end-group")
            .arg(&self.data.end_object)
            .arg(self.data.sdk.system.join("crtn.o"));
    }

    fn elf_plan(&self) -> GnuElfLinkPlan<'_> {
        GnuElfLinkPlan::new(
            &self.data.output,
            LinkMode::Dynamic,
            include_str!("../elf/lld-dynamic.ld"),
        )
    }
}

impl WireEncode for HmosFinalLinkProfile {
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
