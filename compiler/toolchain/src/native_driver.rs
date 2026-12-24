//! Native compiler invocation dialects and ordinary discovery output.
use crate::{ToolchainError, ValidatedCBridgeToolchainInvocation};
use scoop_protocol::HostPathCarrier;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum NativeCompilerFamily {
    Gcc,
    Clang,
    Msvc,
}

impl NativeCompilerFamily {
    pub(crate) fn from_gnu_macros(macros: &str) -> Result<Self, ToolchainError> {
        if macros
            .lines()
            .any(|line| line.starts_with("#define __clang__ "))
        {
            Ok(Self::Clang)
        } else if macros
            .lines()
            .any(|line| line.starts_with("#define __GNUC__ "))
        {
            Ok(Self::Gcc)
        } else {
            Err(ToolchainError::new(
                scoop_source::DiagnosticCode::E2303,
                "GNU-style native driver must be GCC or Clang".into(),
            ))
        }
    }
}

/// GNU-style C drivers select ISA features separately from the calling convention.
/// A cross GCC driver already has a configured target triple.
pub(crate) fn configure_gnu_target(
    command: &mut std::process::Command,
    target: scoop_lir::LirTargetProfile,
    family: NativeCompilerFamily,
) {
    use scoop_lir::{ProcedureAbi, TargetArchitecture};
    if family == NativeCompilerFamily::Clang {
        let triple = scoop_target_data::definition(target.id())
            .expect("registered target")
            .llvm_triple;
        command.arg(format!("--target={triple}"));
    }
    let isa: &[&str] = match target.architecture() {
        TargetArchitecture::X86_64 => &["-march=x86-64"],
        TargetArchitecture::Aarch64 => &["-march=armv8-a"],
        TargetArchitecture::Armv7 => &["-march=armv7-a", "-mfpu=vfpv3-d16"],
        TargetArchitecture::Wasm32 => &[],
    };
    command.args(isa);
    if target.procedure_abi() == ProcedureAbi::Aapcs32Vfp {
        command.arg("-mfloat-abi=hard");
    }
}

pub(crate) fn object_architecture(machine: scoop_lir::ObjectMachineV1) -> object::Architecture {
    use scoop_lir::ObjectMachineV1;
    match machine {
        ObjectMachineV1::Arm => object::Architecture::Arm,
        ObjectMachineV1::Aarch64 => object::Architecture::Aarch64,
        ObjectMachineV1::X86_64 => object::Architecture::X86_64,
        ObjectMachineV1::Wasm32 => object::Architecture::Wasm32,
    }
}

pub(crate) fn macro_number(macros: &str, name: &str) -> Result<u32, ToolchainError> {
    let prefix = format!("#define {name} ");
    macros
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| {
            ToolchainError::new(
                scoop_source::DiagnosticCode::E2303,
                format!("native compiler did not define numeric {name}"),
            )
        })
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum NativeDriverKind {
    /// GNU command-line syntax, used by both GCC and Clang.
    #[default]
    Gnu,
    ClangCl,
    Msvc,
}

impl NativeDriverKind {
    pub(crate) fn microsoft(self) -> bool {
        matches!(self, Self::ClangCl | Self::Msvc)
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct NativeDriverDiscovery {
    pub(crate) driver: HostPathCarrier,
    pub(crate) configuration: [u8; 32],
    #[serde(default)]
    pub(crate) kind: NativeDriverKind,
    pub(crate) family: NativeCompilerFamily,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct NativeDriver {
    #[serde(with = "crate::build_record::values::path")]
    path: PathBuf,
    #[serde(with = "crate::build_record::values::digest")]
    fingerprint: scoop_wire::Digest256,
    kind: NativeDriverKind,
    family: NativeCompilerFamily,
}

impl NativeDriver {
    pub(crate) fn from_discovery(discovery: NativeDriverDiscovery) -> Result<Self, ToolchainError> {
        Ok(Self {
            path: discovery.driver.to_path_buf().map_err(|e| {
                ToolchainError::new(scoop_source::DiagnosticCode::ICE2201, e.to_string())
            })?,
            fingerprint: crate::build_record::fingerprint(&discovery)?,
            kind: discovery.kind,
            family: discovery.family,
        })
    }
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
    pub(crate) fn fingerprint(&self) -> scoop_wire::Digest256 {
        self.fingerprint
    }
    pub(crate) fn kind(&self) -> NativeDriverKind {
        self.kind
    }
    pub(crate) fn command(
        &self,
        c: &ValidatedCBridgeToolchainInvocation,
        language: scoop_manifest::NativeSourceLanguage,
        preprocessed: bool,
    ) -> std::process::Command {
        if crate::windows_native::is_windows_target(c) {
            crate::windows_native::command(c, &self.path, self.kind, language, preprocessed)
        } else {
            let mut command = c.driver_command_for(&self.path, self.family);
            if !preprocessed && language == scoop_manifest::NativeSourceLanguage::Cxx {
                crate::mobile_sdk::configure_cxx(&mut command, c);
            }
            command
        }
    }
}
