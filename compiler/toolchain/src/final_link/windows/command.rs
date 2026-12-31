use super::*;
use std::ffi::{OsStr, OsString};

impl WindowsFinalLinkProfile {
    pub fn command(&self, scratch: &Path, output: &Path) -> Result<Command, ToolchainError> {
        let subsystem = (self.data.output.kind() == FinalOutputKind::Executable)
            .then_some(scoop_identity::WindowsSubsystem::Console);
        self.build_command(scratch, output, subsystem, None)
    }

    pub fn command_with_subsystem(
        &self,
        scratch: &Path,
        output: &Path,
        subsystem: scoop_identity::WindowsSubsystem,
    ) -> Result<Command, ToolchainError> {
        if self.data.output.kind() != FinalOutputKind::Executable {
            return Err(error(
                scoop_source::DiagnosticCode::E2001,
                "Windows subsystem requires executable output",
            ));
        }
        self.build_command(scratch, output, Some(subsystem), None)
    }

    pub fn import_library_path(&self, output: &Path) -> Option<PathBuf> {
        (self.data.output.kind() == FinalOutputKind::SharedLibrary)
            .then(|| self.module_import_path(output))
    }

    pub fn module_import_path(&self, output: &Path) -> PathBuf {
        output.with_extension(if self.microsoft() { "lib" } else { "dll.a" })
    }

    pub fn configure_shared_imports(&self, command: &mut Command) -> Result<(), ToolchainError> {
        match self.data.linker_kind {
            LinkerKind::Microsoft => {
                return Err(error(
                    scoop_source::DiagnosticCode::E2001,
                    "shared Scoop modules require lld-link for Windows data imports",
                ));
            }
            LinkerKind::LldCoff => {
                for argument in [
                    "/auto-import",
                    "/runtime-pseudo-reloc",
                    "/include:scoop_import_initializer",
                ] {
                    self.linker_arg(command, argument);
                }
            }
            LinkerKind::LldMinGw => {
                self.linker_arg(command, "--enable-auto-import");
                self.linker_arg(command, "--enable-runtime-pseudo-reloc");
            }
        }
        Ok(())
    }

    pub fn module_command(
        &self,
        scratch: &Path,
        output: &Path,
        exports: &str,
    ) -> Result<Command, ToolchainError> {
        self.build_command(scratch, output, None, Some(exports))
    }

    fn build_command(
        &self,
        scratch: &Path,
        output: &Path,
        subsystem: Option<scoop_identity::WindowsSubsystem>,
        module_exports: Option<&str>,
    ) -> Result<Command, ToolchainError> {
        std::fs::create_dir_all(scratch)
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
        let environment = self
            .startup
            .windows_environment()
            .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?;
        let dll = subsystem.is_none();
        let mut command = if self.microsoft() {
            let mut command = environment.bare_command(&self.data.driver);
            command.args([environment.machine.clang_cl_target_arg(), "/nologo"]);
            if dll {
                command.arg("/LD");
            }
            command.arg("/MD");
            // LLVM's MSVC driver resolves -fuse-ld by basename. -B gives the
            // exact selected directory priority, including on cross hosts.
            command.arg(joined(
                "-fuse-ld=",
                self.data.linker.file_name().expect("linker filename"),
            ));
            command.arg(joined(
                "/clang:-B",
                self.data
                    .linker
                    .parent()
                    .expect("linker directory")
                    .as_os_str(),
            ));
            let mut libraries = OsString::new();
            for (index, path) in environment.libraries.iter().enumerate() {
                if index != 0 {
                    libraries.push(";");
                }
                libraries.push(dunce::simplified(path));
            }
            // A selected LIB prevents Clang from discovering a different SDK.
            command.env("LIB", libraries);
            for path in &environment.libraries {
                self.linker_arg(
                    &mut command,
                    joined("/libpath:", dunce::simplified(path).as_os_str()),
                );
            }
            command.arg(joined("/Fe", dunce::simplified(output).as_os_str()));
            // /Fe appends .exe to an extensionless name. Preserve the exact
            // requested output path at the linker boundary.
            self.linker_arg(
                &mut command,
                joined("/out:", dunce::simplified(output).as_os_str()),
            );
            command
        } else {
            let mut command = self.startup.driver_command_with(&self.data.driver);
            command.args([
                "-fuse-ld=lld",
                "-rtlib=compiler-rt",
                "-unwindlib=none",
                "-static",
            ]);
            command.arg(if dll { "-shared" } else { "-municode" });
            command.arg(joined(
                "--ld-path=",
                dunce::simplified(&self.data.linker).as_os_str(),
            ));
            if self.cxx() {
                command.arg("-stdlib=libc++");
            }
            command.arg("-o").arg(dunce::simplified(output));
            // The MinGW driver also adds .exe before invoking LLD.
            self.linker_arg(&mut command, "-o");
            self.linker_arg(&mut command, dunce::simplified(output));
            command
        };
        command
            .current_dir(dunce::simplified(scratch))
            .env("VSLANG", "1033")
            .env("TEMP", scratch)
            .env("TMP", scratch)
            .env("TMPDIR", scratch);
        for option in self.linker_args() {
            self.linker_arg(&mut command, option);
        }
        if dll {
            let import_library = self.module_import_path(output);
            if import_library == output {
                return Err(error(
                    scoop_source::DiagnosticCode::E2001,
                    "DLL and import library output paths must differ",
                ));
            }
            let exports = scratch.join("exports.def");
            let entries = module_exports.unwrap_or(super::super::output::NATIVE_APP_ENTRY);
            std::fs::write(&exports, format!("EXPORTS\n{entries}\n"))
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
            if self.microsoft() {
                self.linker_arg(
                    &mut command,
                    joined("/def:", dunce::simplified(&exports).as_os_str()),
                );
                self.linker_arg(
                    &mut command,
                    joined("/implib:", dunce::simplified(&import_library).as_os_str()),
                );
            } else {
                crate::windows_native::input(
                    &mut command,
                    crate::windows_native::kind(&self.data.driver),
                    &exports,
                );
                self.linker_arg(&mut command, "--exclude-all-symbols");
                self.linker_arg(&mut command, "--out-implib");
                self.linker_arg(&mut command, dunce::simplified(&import_library));
            }
        }
        if let Some(subsystem) = subsystem {
            if self.microsoft() {
                self.linker_arg(
                    &mut command,
                    match subsystem {
                        scoop_identity::WindowsSubsystem::Console => "/subsystem:console,10.0",
                        scoop_identity::WindowsSubsystem::Gui => "/subsystem:windows,10.0",
                    },
                );
                // Both PE subsystems enter the Unicode console-style C function.
                self.linker_arg(&mut command, "/entry:wmainCRTStartup");
            } else {
                command.arg(match subsystem {
                    scoop_identity::WindowsSubsystem::Console => "-mconsole",
                    scoop_identity::WindowsSubsystem::Gui => "-mwindows",
                });
            }
        }
        Ok(command)
    }

    /// One linker argument, without comma splitting or shell interpretation.
    pub fn linker_arg(&self, command: &mut Command, argument: impl AsRef<OsStr>) {
        if self.microsoft() {
            command
                .arg("/clang:-Xlinker")
                .arg(joined("/clang:", argument.as_ref()));
        } else {
            command.arg("-Xlinker").arg(argument);
        }
    }

    /// Load all members of one selected archive without changing other libraries.
    /// Microsoft LINK parses commas inside /WHOLEARCHIVE operands even when quoted;
    /// match the separately supplied input by its unique basename instead.
    pub fn whole_archive_arguments(&self, archive: &Path) -> Vec<OsString> {
        match self.data.linker_kind {
            LinkerKind::Microsoft => vec![
                archive.as_os_str().to_owned(),
                joined(
                    "/wholearchive:",
                    archive.file_name().expect("archive filename"),
                ),
            ],
            LinkerKind::LldCoff => vec![joined("/wholearchive:", archive.as_os_str())],
            LinkerKind::LldMinGw => vec![
                OsString::from("--whole-archive"),
                archive.as_os_str().to_owned(),
                OsString::from("--no-whole-archive"),
            ],
        }
    }

    pub fn append_system_libraries(&self, command: &mut Command) {
        crate::windows_native::input(
            command,
            crate::windows_native::kind(&self.data.driver),
            &self.data.unwind_prefix.join("lib/libunwind.a"),
        );
        command.arg(if self.microsoft() {
            "dbghelp.lib"
        } else {
            "-ldbghelp"
        });
    }

    pub fn configure_outputs(&self, command: &mut Command, pdb: Option<&Path>, keep_symbols: bool) {
        if let Some(pdb) = pdb {
            if self.microsoft() {
                self.linker_arg(command, "/debug:full");
                self.linker_arg(command, joined("/pdb:", dunce::simplified(pdb).as_os_str()));
                self.linker_arg(command, "/pdbaltpath:%_PDB%");
            } else {
                self.linker_arg(
                    command,
                    joined("--pdb=", dunce::simplified(pdb).as_os_str()),
                );
                self.linker_arg(
                    command,
                    joined(
                        "--Xlink=/pdbaltpath:",
                        pdb.file_name().expect("PDB filename"),
                    ),
                );
            }
        }
        if !self.microsoft() && !keep_symbols {
            self.linker_arg(command, "--strip-all");
        }
    }

    pub fn trace(&self, command: &mut Command) {
        self.linker_arg(
            command,
            match self.data.linker_kind {
                LinkerKind::Microsoft => "/verbose:lib",
                LinkerKind::LldCoff => "/verbose",
                LinkerKind::LldMinGw => "--verbose",
            },
        );
    }

    /// Actual libraries observed by this link, for the executable update record.
    pub fn traced_inputs(
        &self,
        output: &std::process::Output,
        scratch: &Path,
        explicit_inputs: &[PathBuf],
    ) -> Vec<PathBuf> {
        trace::inputs(output, scratch, explicit_inputs)
    }
}

fn joined(prefix: &str, value: &OsStr) -> OsString {
    let mut result = OsString::from(prefix);
    result.push(value);
    result
}
