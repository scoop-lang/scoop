use super::{NativeContent, NativeFile, NativeInputId};
use crate::dynamic::NativeDynamicProviderId;
use crate::{LinkError, error};

pub(crate) enum DependencyProvider {
    MachO(NativeDynamicProviderId),
    Elf(NativeInputId),
}

pub(crate) struct NativeDependency {
    pub file: NativeFile,
    pub provider: DependencyProvider,
}

impl NativeFile {
    /// A load name locates a file; it need not be the file's declared name.
    /// Only a multi-image input needs a named image within the selected file.
    pub(crate) fn into_dependency(self, name: &str) -> Result<NativeDependency, LinkError> {
        let provider = match &self.content {
            NativeContent::Dynamic(records) => {
                let record = if records.len() == 1 {
                    records.first()
                } else {
                    records
                        .iter()
                        .find(|record| record.declared_install_name == name)
                }
                .ok_or_else(|| {
                    error(
                        scoop_source::DiagnosticCode::E2305,
                        format!(
                            "dynamic input {} does not contain {name}",
                            self.locator.display()
                        ),
                    )
                })?;
                DependencyProvider::MachO(record.id)
            }
            NativeContent::ElfDynamic(_) => DependencyProvider::Elf(self.id),
            _ => {
                return Err(error(
                    scoop_source::DiagnosticCode::E2305,
                    format!("dynamic dependency {name} resolved to a static input"),
                ));
            }
        };
        Ok(NativeDependency {
            file: self,
            provider,
        })
    }
}
