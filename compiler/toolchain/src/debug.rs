//! Host tools used only when producing an independent native debug file.

use std::path::{Path, PathBuf};

use crate::ToolchainError;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DebugFileKind {
    Dsym,
    Elf,
    Wasm,
    Pdb,
}

impl DebugFileKind {
    pub fn output_path(self, executable: &Path) -> PathBuf {
        let mut name = executable.as_os_str().to_os_string();
        name.push(match self {
            Self::Dsym => ".dSYM",
            Self::Elf | Self::Wasm => ".debug",
            Self::Pdb => ".pdb",
        });
        PathBuf::from(name)
    }
}

pub enum NativeDebugTools {
    Windows,
    Darwin {
        dsymutil: PathBuf,
        strip: PathBuf,
        codesign: PathBuf,
    },
    Wasm {
        objcopy: PathBuf,
    },
    Elf {
        objcopy: PathBuf,
    },
}

impl NativeDebugTools {
    pub fn resolve(target: scoop_lir::LirTargetProfile) -> Result<Self, ToolchainError> {
        let definition = scoop_target_data::definition(target.id())
            .filter(|definition| definition.selection.target() == target)
            .ok_or_else(|| {
                ToolchainError::new(
                    scoop_source::DiagnosticCode::E2301,
                    "a registered debug target is required".into(),
                )
            })?;
        match target.native_object_format() {
            scoop_lir::NativeObjectFormat::MachO64 if definition.apple_platform().is_some() => {
                let dsymutil = llvm_tool("dsymutil")?;
                let strip = PathBuf::from("/usr/bin/strip");
                let codesign = PathBuf::from("/usr/bin/codesign");
                Ok(Self::Darwin {
                    dsymutil,
                    strip,
                    codesign,
                })
            }
            scoop_lir::NativeObjectFormat::Wasm => Ok(Self::Wasm {
                objcopy: llvm_tool("llvm-objcopy")?,
            }),
            scoop_lir::NativeObjectFormat::Elf32 | scoop_lir::NativeObjectFormat::Elf64 => {
                Ok(Self::Elf {
                    objcopy: llvm_tool("llvm-objcopy")?,
                })
            }
            scoop_lir::NativeObjectFormat::Coff64
                if definition.os == scoop_target_data::TargetOs::Windows =>
            {
                Ok(Self::Windows)
            }
            format => Err(ToolchainError::new(
                scoop_source::DiagnosticCode::E2301,
                format!("no native debug tools for {:?}/{format:?}", definition.os),
            )),
        }
    }

    pub fn kind(&self) -> DebugFileKind {
        match self {
            Self::Windows => DebugFileKind::Pdb,
            Self::Darwin { .. } => DebugFileKind::Dsym,
            Self::Elf { .. } => DebugFileKind::Elf,
            Self::Wasm { .. } => DebugFileKind::Wasm,
        }
    }
}

fn llvm_tool(name: &str) -> Result<PathBuf, ToolchainError> {
    let mut candidates = Vec::new();
    let executable = crate::host_executable_name(name);
    if let Some(prefix) = std::env::var_os("LLVM_SYS_221_PREFIX") {
        candidates.push(PathBuf::from(prefix).join("bin").join(&executable));
    }
    candidates.push(crate::installed_host_tool(&format!("scoop-{name}"))?);
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|root| root.join(&executable)));
    }
    for candidate in candidates {
        let candidate = std::path::absolute(candidate).map_err(|error| {
            ToolchainError::new(
                scoop_source::DiagnosticCode::E2201,
                format!("debug tool path: {error}"),
            )
        })?;
        let exists = candidate.is_file();
        if exists {
            return Ok(candidate);
        }
    }
    Err(ToolchainError::new(
        scoop_source::DiagnosticCode::E2302,
        format!("debug tool {name} not found beside Scoop or on PATH"),
    )
    .with_help(
        scoop_source::DiagnosticCode::H2301,
        "set LLVM_SYS_221_PREFIX to the LLVM 22.1 installation",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use scoop_process::CommandExt;

    #[test]
    #[ignore = "requires host LLVM 22 debug tools"]
    fn host_objcopy_is_executable_for_an_elf_cross_target() {
        let NativeDebugTools::Elf { objcopy } =
            NativeDebugTools::resolve(scoop_target_data::HMOS_AARCH64).unwrap()
        else {
            panic!("HMOS requires ELF debug tools");
        };
        let output = std::process::Command::new(objcopy)
            .arg("--version")
            .scoop_output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("LLVM version 22."));
    }
}
