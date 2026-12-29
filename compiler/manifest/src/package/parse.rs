use toml::Spanned;

use super::*;
use raw::*;

pub fn parse_package_manifest(
    text: &str,
    catalog: &[crate::SourceTarget<'_>],
) -> Result<PackageDocument, ManifestParseError> {
    let document = crate::toml_document::parse(text)?;
    let mut tool = BTreeMap::new();
    for (key, fields) in crate::toml_document::tool_tables(&document)? {
        let fields = fields
            .iter()
            .map(|(name, item)| (name, item.clone()))
            .collect::<toml_edit::Table>();
        tool.insert(
            key.get().to_owned(),
            ToolMetadata {
                toml: toml_edit::DocumentMut::from(fields).to_string(),
                span: key.span().expect("parsed tool name has a source span"),
            },
        );
    }
    let raw: RawPackage = toml_edit::de::from_document(document).map_err(|error| {
        ManifestParseError::new(
            ManifestParseErrorKind::InvalidToml(error.to_string()),
            error.span(),
        )
    })?;
    if *raw.schema.get_ref() != 1 {
        return Err(ManifestParseError::new(
            ManifestParseErrorKind::UnsupportedSchema(*raw.schema.get_ref()),
            Some(raw.schema.span()),
        ));
    }
    if raw.cone.is_none() && raw.workspace.is_none() {
        return Err(invalid(
            scoop_source::DiagnosticCode::E2008,
            "manifest requires cone or workspace",
            raw.schema.span(),
        ));
    }
    if raw.cone.is_none()
        && (!raw.dependencies.is_empty()
            || !raw.test_dependencies.is_empty()
            || !raw.build_dependencies.is_empty()
            || raw.diagnostics.is_some()
            || raw.optimization.is_some()
            || raw.sources.is_some()
            || raw.test.sources.is_some()
            || raw.test.isolate.is_some())
    {
        return Err(invalid(
            scoop_source::DiagnosticCode::E2009,
            "a virtual workspace cannot declare Cone dependencies or sources",
            raw.schema.span(),
        ));
    }
    let subprojects = subprojects::parse(
        raw.examples,
        raw.test_cones,
        raw.cone.is_some(),
        catalog,
        raw.schema.span(),
    )?;
    let dependencies = dependency::declarations(raw.dependencies, catalog)?;
    let test_dependencies = dependency::declarations(raw.test_dependencies, catalog)?;
    for (key, declaration) in &test_dependencies {
        if dependencies.contains_key(key) {
            let span = declaration.span();
            return Err(ManifestParseError::new(
                ManifestParseErrorKind::DuplicateTestDependency(key.to_string()),
                Some(span.clone()),
            ));
        }
    }
    if let (None, Some((_, entry))) = (&raw.cone, tool.first_key_value()) {
        return Err(invalid(
            scoop_source::DiagnosticCode::E2009,
            "tool configuration requires a Cone member",
            entry.span.clone(),
        ));
    }
    let cone = raw.cone.map(|raw| cone(raw, catalog)).transpose()?;
    let supported = cone
        .as_ref()
        .and_then(|cone| cone.supported_targets.as_ref());
    let native = raw
        .native
        .parse(catalog, supported.map(|field| field.value.as_slice()))?;
    let windows = crate::windows::parse(
        raw.windows,
        cone.as_ref()
            .map_or(RequestedConeKind::Library, |cone| cone.kind),
    )?;
    let publish = publish(raw.publish)?;
    if cone.is_none() && (native != NativeConfig::default() || publish != PublishConfig::default())
    {
        return Err(invalid(
            scoop_source::DiagnosticCode::E2009,
            "a virtual workspace cannot declare native or publish inputs",
            raw.schema.span(),
        ));
    }
    Ok(PackageDocument {
        schema_span: raw.schema.span(),
        cone,
        workspace: raw.workspace.map(workspace).transpose()?,
        subprojects,
        registry: raw
            .registry
            .default
            .map(|value| {
                value.get_ref().parse().map_err(|message| {
                    invalid(scoop_source::DiagnosticCode::E2016, message, value.span())
                })
            })
            .transpose()?,
        dependencies,
        test_dependencies,
        build_dependencies: dependency::declarations(raw.build_dependencies, catalog)?,
        overrides: dependency::requests(raw.overrides, true)?,
        sources: crate::selection::parse_sources(raw.sources, catalog)?,
        test_sources: crate::selection::parse_sources(raw.test.sources, catalog)?,
        isolate_tests: raw.test.isolate.unwrap_or(false),
        native,
        diagnostics: raw.diagnostics.unwrap_or_default(),
        receiver_profile: crate::receivers::parse(raw.optimization)?,
        windows,
        publish,
        tool,
    })
}

fn cone(
    value: Spanned<RawCone>,
    catalog: &[crate::SourceTarget<'_>],
) -> Result<ConeDeclaration, ManifestParseError> {
    let span = value.span();
    let raw = value.into_inner();
    let kind = match raw.kind.get_ref().as_str() {
        "library" => RequestedConeKind::Library,
        "executable" => RequestedConeKind::Executable,
        "native-app" => RequestedConeKind::NativeApp,
        "dynamic-library" => RequestedConeKind::DynamicLibrary,
        value => {
            return Err(ManifestParseError::new(
                ManifestParseErrorKind::InvalidConeKind(value.to_owned()),
                Some(raw.kind.span()),
            ));
        }
    };
    let mut metadata = ConeMetadata::default();
    for (key, field) in [
        ("license", raw.license),
        ("repository", raw.repository),
        ("description", raw.description),
        ("long-description", raw.long_description),
        ("readme", raw.readme),
        ("homepage", raw.homepage),
        ("documentation", raw.documentation),
        ("authors", raw.authors),
        ("categories", raw.categories),
        ("keywords", raw.keywords),
    ] {
        if let Some(field) = field {
            metadata.insert(key, field, false)?;
        }
    }
    Ok(ConeDeclaration {
        span,
        group: inheritable(raw.group)?,
        name: field(raw.name),
        version: inheritable(raw.version)?,
        kind,
        kind_span: raw.kind.span(),
        supported_targets: super::parse_supported_targets(raw.supported_targets, catalog)?,
        metadata,
    })
}

fn workspace(raw: RawWorkspace) -> Result<WorkspaceDefinition, ManifestParseError> {
    let mut cone = BTreeMap::new();
    let mut metadata = ConeMetadata::default();
    for (key, field) in raw.cone {
        if matches!(key.as_str(), "group" | "version") {
            let span = field.span();
            let toml::Value::String(value) = field.into_inner() else {
                return Err(invalid(
                    scoop_source::DiagnosticCode::E2008,
                    format!("workspace.cone.{key} requires a string"),
                    span,
                ));
            };
            cone.insert(key, ManifestValue { value, span });
        } else {
            metadata.insert(&key, field, true)?;
        }
    }
    Ok(WorkspaceDefinition {
        metadata: metadata.values,
        members: raw
            .members
            .into_iter()
            .map(relative)
            .collect::<Result<_, _>>()?,
        default_members: raw
            .default_members
            .map(|values| values.into_iter().map(relative).collect::<Result<_, _>>())
            .transpose()?,
        cone,
        dependencies: dependency::requests(raw.dependencies, false)?,
    })
}

fn inheritable(value: Spanned<toml::Value>) -> Result<InheritableValue, ManifestParseError> {
    let span = value.span();
    match value.into_inner() {
        toml::Value::String(value) => Ok(InheritableValue::Value(ManifestValue { value, span })),
        toml::Value::Table(table)
            if table.len() == 1
                && table.get("workspace").and_then(toml::Value::as_bool) == Some(true) =>
        {
            Ok(InheritableValue::Workspace { span })
        }
        _ => Err(invalid(
            scoop_source::DiagnosticCode::E2008,
            "expected a string or { workspace = true }",
            span,
        )),
    }
}

fn field<T>(value: Spanned<T>) -> ManifestValue<T> {
    ManifestValue {
        span: value.span(),
        value: value.into_inner(),
    }
}

pub(super) fn relative(
    value: Spanned<String>,
) -> Result<ManifestValue<ConeRelativePath>, ManifestParseError> {
    Ok(ManifestValue {
        value: ConeRelativePath::new(value.get_ref()).map_err(|message| {
            invalid(scoop_source::DiagnosticCode::E2012, message, value.span())
        })?,
        span: value.span(),
    })
}

fn publish(raw: RawPublish) -> Result<PublishConfig, ManifestParseError> {
    let paths = |values: Vec<Spanned<String>>| {
        values
            .into_iter()
            .map(|value| relative(value).map(|value| value.value))
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(PublishConfig {
        include: raw.include.map(paths).transpose()?,
        exclude: paths(raw.exclude)?,
        files: raw
            .files
            .into_iter()
            .map(|value| {
                let from = path(value.from.get_ref()).map_err(|message| {
                    invalid(
                        scoop_source::DiagnosticCode::E2012,
                        message,
                        value.from.span(),
                    )
                })?;
                if from.is_absolute() {
                    return Err(invalid(
                        scoop_source::DiagnosticCode::E2012,
                        "publish.files.from must be a relative path",
                        value.from.span(),
                    ));
                }
                Ok(PublishFile {
                    from,
                    to: relative(value.to)?.value,
                })
            })
            .collect::<Result<_, ManifestParseError>>()?,
    })
}
