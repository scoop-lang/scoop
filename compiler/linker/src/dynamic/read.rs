use super::*;
use crate::{NativeSymbolKind, macho_exports::ExportTarget};
mod commands;
use object::{Object, ObjectKind, ObjectSection, read::macho::MachOFile64};

pub(crate) fn read(
    bytes: &[u8],
    input: NativeInputId,
    locator: &Path,
    profile: &ValidatedFinalLinkProfile,
    text: bool,
    system: bool,
) -> Result<Vec<Arc<DynamicProvider>>, LinkError> {
    if text {
        return scoop_toolchain::read_text_stubs(
            profile.target().architecture(),
            platform(profile)?,
            bytes,
            profile
                .startup_toolchain()
                .profile()
                .contract()
                .deployment()
                .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?
                .minimum_os(),
            system,
        )
        .map_err(|cause| error(cause.code(), cause))?
        .into_iter()
        .map(|record| {
            let id = DynamicProvider::id(input, &record.declared_install_name, profile)?;
            let (exports, dependencies) = super::stub::entries(
                record.exports,
                &record.previous_exports,
                record.reexports,
                system,
            );
            Ok(Arc::new(DynamicProvider {
                id,
                input,
                directive_only: false,
                declared_install_name: record.declared_install_name,
                install_name: record.install_name,
                current_version: record.current_version,
                compatibility_version: record.compatibility_version,
                exports,
                dependencies,
                rpaths: Vec::new(),
                locator: locator.to_owned(),
            }))
        })
        .collect();
    }
    let machine = scoop_slib::MachOArchitecture::for_target(profile.target().id())
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2301, cause))?;
    let file = MachOFile64::parse(bytes)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?;
    let endian = file.endian();
    if file.kind() != ObjectKind::Dynamic
        || !file.is_little_endian()
        || file.macho_header().cputype.get(endian) != machine.cpu_type()
        || file.macho_header().cpusubtype.get(endian) != machine.cpu_subtype()
    {
        return Err(error(
            scoop_source::DiagnosticCode::E2305,
            "native dynamic input must be a little-endian MH_DYLIB for the selected target",
        ));
    }
    let commands = commands::read(&file, bytes, profile)?;
    let mut exports = BTreeMap::new();
    for (name, export) in crate::macho_exports::read(commands.trie)? {
        let value = match export.target {
            ExportTarget::Reexport { ordinal, imported } => {
                if ordinal == 0 || ordinal > commands.dependencies.len() {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2305,
                        format!("native re-export {name} has invalid dependency ordinal {ordinal}"),
                    ));
                }
                DynamicExport::Reexport {
                    dependency: ordinal - 1,
                    imported,
                }
            }
            ExportTarget::Image {
                offset,
                thread_local,
            } => {
                let address = commands.base.checked_add(offset).ok_or_else(|| {
                    error(
                        scoop_source::DiagnosticCode::E2305,
                        "native export address overflow",
                    )
                })?;
                let section = file.sections().find(|section| {
                    address >= section.address() && address - section.address() < section.size()
                });
                let storage = if let Some(section) = section {
                    let kind = if thread_local {
                        NativeSymbolKind::ThreadLocal
                    } else if section.kind() == object::SectionKind::Text {
                        NativeSymbolKind::Function
                    } else {
                        NativeSymbolKind::Data
                    };
                    ExportStorage::Definition(NativeSymbolDefinition {
                        kind,
                        read_only: matches!(
                            section.kind(),
                            object::SectionKind::Text
                                | object::SectionKind::ReadOnlyData
                                | object::SectionKind::ReadOnlyString
                        ) || section
                            .segment_name()
                            .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?
                            == Some("__DATA_CONST"),
                        binding: crate::NativeSymbolBinding::from_weak(export.weak),
                    })
                } else if thread_local {
                    ExportStorage::InterfaceOnly
                } else {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2305,
                        format!("native export {name} is outside its image"),
                    ));
                };
                DynamicExport::Symbol {
                    interface: NativeExport {
                        kind: if thread_local {
                            SystemExportKind::ThreadLocal
                        } else {
                            SystemExportKind::Symbol
                        },
                        weak: export.weak,
                    },
                    storage,
                }
            }
            ExportTarget::Absolute => {
                return Err(error(
                    scoop_source::DiagnosticCode::E2305,
                    format!("native absolute export {name} has no function or data storage"),
                ));
            }
        };
        exports.insert(name, value);
    }
    let id = DynamicProvider::id(input, &commands.name, profile)?;
    Ok(vec![Arc::new(DynamicProvider {
        id,
        input,
        directive_only: false,
        declared_install_name: commands.name.clone(),
        install_name: commands.name,
        current_version: commands.current,
        compatibility_version: commands.compatibility,
        exports,
        dependencies: commands.dependencies,
        rpaths: commands.rpaths,
        locator: locator.to_owned(),
    })])
}
