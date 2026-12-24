use super::*;
use scoop_identity::{NativeLinkRequirementId, NativeLinkRequirementKey};

pub(crate) type Libraries =
    BTreeMap<NativeLinkRequirementId, (NativeLinkRequirementKey, Vec<String>)>;

pub(in crate::program) fn read(
    closure: &ProgramLinkClosure,
) -> Result<(BTreeMap<String, Declarations<'_>>, Libraries), LinkError> {
    let (declarations, mut libraries) = merge(closure.artifacts().map(|(artifact, symbols)| {
        (
            artifact.manifest().cone().coordinate(),
            symbols.native_requirements(),
        )
    }))?;
    for (artifact, symbols) in closure.artifacts() {
        let target = symbols.native_requirements().target();
        // Windows, Android and HMOS supply their C++ runtime through the selected final-link
        // profile and native object directives, rather than a Unix library name.
        let definition = scoop_target_data::definition(target.id()).ok_or_else(|| {
            error(
                scoop_source::DiagnosticCode::E2301,
                "unsupported native requirement target",
            )
        })?;
        let environment = definition.native_environment;
        if symbols.native_requirements().cxx()
            && !matches!(
                definition.os,
                scoop_target_data::TargetOs::Windows
                    | scoop_target_data::TargetOs::Hmos
                    | scoop_target_data::TargetOs::Android
            )
        {
            use scoop_identity::{
                CanonicalNativeLibraryName, NativeLibraryGrouping, NativeLibraryKind,
            };
            let name = match environment {
                scoop_target_data::NativeEnvironment::Darwin => "c++",
                scoop_target_data::NativeEnvironment::LinuxGnu => "stdc++",
                scoop_target_data::NativeEnvironment::LinuxMusl => {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2301,
                        "C++ native runtime is not supported for Linux musl",
                    ));
                }
                _ => {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2301,
                        "unsupported native C++ runtime target",
                    ));
                }
            };
            let key = NativeLinkRequirementKey::for_target(
                target.wire_id(),
                CanonicalNativeLibraryName::new(name)
                    .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2401, cause))?,
                NativeLibraryKind::Dynamic,
                NativeLibraryGrouping::Independent,
            );
            libraries
                .entry(
                    NativeLinkRequirementId::from_key(&key)
                        .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2401, cause))?,
                )
                .or_insert_with(|| (key, Vec::new()))
                .1
                .push(format!(
                    "{} (C++ runtime)",
                    artifact.manifest().cone().coordinate()
                ));
        }
    }
    Ok((declarations, libraries))
}

pub(crate) fn merge<'a, T: Copy + 'a>(
    inputs: impl IntoIterator<
        Item = (
            &'a scoop_identity::ConeCoordinate,
            &'a scoop_lir::CanonicalNativeExternalRequirementSurfaceV1<T>,
        ),
    >,
) -> Result<(BTreeMap<String, Declarations<'a>>, Libraries), LinkError> {
    let mut declarations: BTreeMap<String, Declarations<'_>> = BTreeMap::new();
    let mut libraries = Libraries::new();
    for (coordinate, surface) in inputs {
        for requirement in surface.contracts() {
            let symbol = String::from_utf8(
                requirement
                    .symbol_key()
                    .native_link_symbol()
                    .as_bytes()
                    .to_vec(),
            )
            .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2401, cause))?;
            let origin = format!(
                "{} (native declarations {:?})",
                coordinate,
                requirement.sources()
            );
            match declarations.get_mut(&symbol) {
                Some(existing) => {
                    existing.origins.push(origin);
                    if existing.contract != requirement.contract() && existing.difference.is_none()
                    {
                        existing.difference = Some(contracts::difference(
                            existing.contract,
                            requirement.contract(),
                        ));
                    }
                }
                None => {
                    declarations.insert(
                        symbol,
                        Declarations {
                            contract: requirement.contract(),
                            origins: vec![origin],
                            difference: None,
                        },
                    );
                }
            }
        }
        for record in surface.library_requirements() {
            let entry = libraries
                .entry(record.id())
                .or_insert_with(|| (record.key().clone(), Vec::new()));
            entry.1.push(coordinate.to_string());
        }
    }
    for (symbol, declarations) in &declarations {
        if let Some(difference) = &declarations.difference {
            return Err(error(
                scoop_source::DiagnosticCode::E2306,
                format!(
                    "native contract conflict for {symbol}: {difference}; origins: {}",
                    declarations.origins.join(", ")
                ),
            ));
        }
    }
    Ok((declarations, libraries))
}
