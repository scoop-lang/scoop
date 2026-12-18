use super::*;
use scoop_manifest::{NativeCompileFlag, NativeSourceLanguage};

pub(super) fn configuration(
    manifest: &LoadedConeManifest,
    target: TargetProfileId,
    tools: Option<&crate::CToolchainOptions>,
    optimization: OptimizationMode,
    sysroot: &Path,
) -> Result<Digest256, ToolchainError> {
    let config = manifest.parsed().semantic().native();
    let target_facts = crate::manifest::source_target(target)?;
    let mut sources: Vec<_> = config
        .sources()
        .iter()
        .filter(|s| s.predicate().matches(target))
        .map(|s| {
            config
                .source_language(s.path(), target_facts)
                .map(|language| (s.path().as_str(), language.input_name()))
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2017, cause))
        })
        .collect::<Result<_, _>>()?;
    sources.sort();
    let flags = |language: NativeSourceLanguage| -> &[NativeCompileFlag] {
        if sources.iter().any(|(_, l)| *l == language.input_name()) {
            config.flags(language)
        } else {
            &[]
        }
    };
    let libraries = config
        .library_requirements(target)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2017, cause))?
        .iter()
        .map(scoop_wire::encode)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?;
    let include: Vec<_> = config
        .includes(target)
        .filter(|_| !sources.is_empty())
        .collect();
    let configuration = (
        HostPathCarrier::from_path(manifest.real_root())
            .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?,
        &sources,
        include,
        flags(NativeSourceLanguage::C),
        flags(NativeSourceLanguage::Cxx),
        flags(NativeSourceLanguage::ObjectiveC),
        config.cxx(target),
        libraries,
        scoop_wire::encode(&optimization)
            .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?,
        (!sources.is_empty())
            .then(|| HostPathCarrier::from_path(sysroot))
            .transpose()
            .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?,
        target_facts.triple,
    );
    let driver = |language: NativeSourceLanguage| {
        tools
            .filter(|_| sources.iter().any(|(_, l)| *l == language.input_name()))
            .map(|tools| {
                HostPathCarrier::from_path(
                    tools.emscripten_driver(language == NativeSourceLanguage::Cxx),
                )
            })
            .transpose()
            .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))
    };
    fingerprint(&(
        configuration,
        driver(NativeSourceLanguage::C)?,
        driver(NativeSourceLanguage::Cxx)?,
    ))
}
