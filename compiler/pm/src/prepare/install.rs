//! Select a published executable as a root, never as a library dependency.
use super::*;
use crate::{
    cache::PackageCache,
    resolve::config,
    sources::registry::{self, RegistryClient, RegistryVersion},
};
use scoop_manifest::package::RegistryUrl;
use scoop_protocol::package::InstallEntriesV1;
use scoop_source::DiagnosticCode;

pub(super) struct Selection {
    pub registry: RegistryUrl,
    pub version: RegistryVersion,
    pub config: config::LoadedConfig,
}

pub(super) fn select(
    key: &Key,
    exact: Option<&str>,
    registry: Option<RegistryUrl>,
    cache: &PackageCache,
    target: &str,
    offline: bool,
    progress: Option<&Progress>,
) -> PmResult<Selection> {
    let config = config::registry(cache)?;
    let registry = registry
        .or_else(|| config.registry.clone())
        .unwrap_or_default();
    let client = RegistryClient::new(cache, progress);
    let index = registry::load_index(&client, &registry, key, offline, true)?;
    let version = index
        .versions
        .into_iter()
        .filter(|v| v.kind == RequestedConeKind::Executable && !v.yanked)
        .filter(|v| {
            v.supported_targets
                .as_ref()
                .is_none_or(|targets| targets.iter().any(|t| t == target))
        })
        .filter_map(|v| {
            let semver = semver::Version::parse(&v.version).expect("validated registry version");
            let matches = exact.map_or(semver.pre.is_empty(), |text| text == v.version);
            matches.then_some((semver, v))
        })
        .max_by(|(a, left), (b, right)| {
            a.cmp_precedence(b)
                .then_with(|| right.version.cmp(&left.version))
        })
        .map(|(_, v)| v)
        .ok_or_else(|| {
            let version = exact.map(|s| format!(":{s}")).unwrap_or_default();
            PmError::new(
                DiagnosticCode::E2110,
                format!("no installable executable {key}{version} for {target} in {registry}"),
            )
        })?;
    Ok(Selection {
        registry,
        version,
        config,
    })
}

pub(crate) fn entries(input: &PackageInput) -> PmResult<InstallEntriesV1> {
    let PackageInput::Source { member, .. } = input else {
        return Err(PmError::new(
            DiagnosticCode::E2018,
            "install requires a source Cone",
        ));
    };
    let Some(tool) = member.document.tool.get("install") else {
        return Ok(InstallEntriesV1 {
            bin: Some(member.cone.coordinate.name().to_owned()),
            subcommand: None,
            generator: None,
        });
    };
    toml::from_str(&tool.toml).map_err(|e| {
        PmError::new(
            DiagnosticCode::E2008,
            format!("invalid [tool.install]: {e}"),
        )
        .at(crate::ManifestOrigin {
            manifest: member.manifest.clone(),
            span: tool.span.clone(),
        })
    })
}
