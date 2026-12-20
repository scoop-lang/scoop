use super::*;
use scoop_lir::{CanonicalCBridgeFlagContractV1, CanonicalCBridgeFlagV1};
use scoop_process::CommandExt;

impl ValidatedCBridgeToolchainInvocation {
    pub fn object_compilation_command(&self, source: &Path, object: &Path) -> Command {
        let mut command = match &self.parameters {
            CBridgeCommandParameters::Darwin {
                sdk_root,
                minimum_os,
                platform,
                triple,
            } => canonical_object_compilation_command(
                &self.compiler_driver,
                sdk_root,
                triple,
                scoop_target_data::darwin_c_bridge_flags(self.target),
                format!("{}={minimum_os}", platform.minimum_version_flag()),
                self.environment(),
                self.optimization,
                source,
                object,
            ),
            CBridgeCommandParameters::Linux { .. }
            | CBridgeCommandParameters::ClangSysroot { .. } => {
                let mut command = self.driver_command();
                command
                    .arg("-std=c11")
                    .arg("-c")
                    .arg(source)
                    .arg("-o")
                    .arg(object)
                    .args([
                        self.optimization.c_flag(),
                        "-g0",
                        "-fno-common",
                        "-fno-ident",
                        "-fno-stack-protector",
                        "-fno-builtin",
                        "-ffunction-sections",
                        "-fdata-sections",
                    ]);
                if self.target.exception_model() != scoop_lir::TargetExceptionModelV1::Explicit {
                    command.args(["-funwind-tables", "-fasynchronous-unwind-tables"]);
                }
                if self.target.native_object_format() != scoop_lir::NativeObjectFormat::Wasm {
                    command.arg("-fPIC");
                }
                command
            }
            CBridgeCommandParameters::Windows(_) => {
                let mut command = self.driver_command();
                command
                    .args([
                        "-mno-incremental-linker-compatible",
                        "-fno-omit-frame-pointer",
                        "-mno-omit-leaf-frame-pointer",
                        "-std=c11",
                        self.optimization.c_flag(),
                        "-g0",
                        "-fno-common",
                        "-fno-ident",
                        "-fno-stack-protector",
                        "-fno-builtin",
                        "-ffunction-sections",
                        "-fdata-sections",
                    ])
                    .arg("-c")
                    .arg(source)
                    .arg("-o")
                    .arg(object);
                command
            }
        };
        command.env(
            "TMPDIR",
            object
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        );
        command
    }
}

#[allow(clippy::too_many_arguments)]
fn canonical_object_compilation_command(
    compiler: &Path,
    sdk_root: &Path,
    canonical_triple: &str,
    flags: CanonicalCBridgeFlagContractV1,
    minimum_os_argument: String,
    environment: CBridgeEnvironmentProjectionV1,
    optimization: scoop_lir::OptimizationMode,
    source: &Path,
    object: &Path,
) -> Command {
    let mut command = Command::new(compiler);
    command
        .env("LC_ALL", environment.locale())
        .env("LANG", environment.locale())
        .env("TZ", environment.timezone());
    for flag in flags.flags() {
        match flag {
            CanonicalCBridgeFlagV1::ExplicitCanonicalTarget => {
                command.args(["-target", canonical_triple]);
            }
            CanonicalCBridgeFlagV1::ExplicitResolvedSdkRoot => {
                command.arg("-isysroot").arg(sdk_root);
            }
            CanonicalCBridgeFlagV1::ExplicitMinimumDeployment => {
                command.arg(&minimum_os_argument);
            }
            CanonicalCBridgeFlagV1::C11 => {
                command.arg("-std=c11");
            }
            CanonicalCBridgeFlagV1::RelocatableObject => {
                command.arg("-c").arg(source).arg("-o").arg(object);
            }
            CanonicalCBridgeFlagV1::SelectedOptimization => {
                command.arg(optimization.c_flag());
            }
            CanonicalCBridgeFlagV1::NoDebugInformation => {
                command.arg("-g0");
            }
            CanonicalCBridgeFlagV1::NoCommonSymbols => {
                command.arg("-fno-common");
            }
            CanonicalCBridgeFlagV1::OmitCompilerIdentification => {
                command.arg("-fno-ident");
            }
            CanonicalCBridgeFlagV1::NoStackProtector => {
                command.arg("-fno-stack-protector");
            }
            CanonicalCBridgeFlagV1::PreserveAllFramePointers => {
                command.args(["-fno-omit-frame-pointer", "-mno-omit-leaf-frame-pointer"]);
            }
            CanonicalCBridgeFlagV1::UnwindTables => {
                command.arg("-funwind-tables");
            }
            CanonicalCBridgeFlagV1::AsynchronousUnwindTables => {
                command.arg("-fasynchronous-unwind-tables");
            }
            CanonicalCBridgeFlagV1::SeparateFunctionAndDataSections => {
                command.args(["-ffunction-sections", "-fdata-sections"]);
            }
            CanonicalCBridgeFlagV1::NoBuiltinSubstitution => {
                command.arg("-fno-builtin");
            }
            CanonicalCBridgeFlagV1::NativeElfTls => {
                command.arg("-fno-emulated-tls");
            }
            CanonicalCBridgeFlagV1::PositionIndependent => {
                command.arg("-fPIC");
            }
            CanonicalCBridgeFlagV1::Armv8ABaseline => {
                command.arg("-march=armv8-a");
            }
            CanonicalCBridgeFlagV1::X86_64Baseline => {
                command.arg("-march=x86-64");
            }
            CanonicalCBridgeFlagV1::WindowsSeh
            | CanonicalCBridgeFlagV1::WindowsCrt
            | CanonicalCBridgeFlagV1::Windows10Baseline
            | CanonicalCBridgeFlagV1::ReproducibleCoff => {
                unreachable!("Windows flags use the Windows command producer");
            }
        }
    }
    command
}

impl ValidatedCBridgeToolchainInvocation {
    pub fn compile_object(
        &self,
        source: &Path,
        object: &Path,
    ) -> Result<(), crate::ToolchainError> {
        let output = self
            .object_compilation_command(source, object)
            .scoop_output()
            .map_err(|error| {
                crate::ToolchainError::new(
                    scoop_source::DiagnosticCode::E2202,
                    format!(
                        "failed to run generated-C compiler `{}`: {error}",
                        self.compiler_driver().display()
                    ),
                )
            })?;
        if !output.status.success() {
            return Err(crate::ToolchainError::new(
                scoop_source::DiagnosticCode::E2203,
                format!(
                    "generated-C compilation failed (status {}): {}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr).trim()
                ),
            ));
        }
        Ok(())
    }
}
