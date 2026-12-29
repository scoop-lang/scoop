use super::*;

fn parse(body: &str) -> Result<PackageDocument, ManifestParseError> {
    parse_package_manifest(body, crate::test_catalog::SOURCE_TARGETS)
}

const CONE: &str = "schema = 1\n[cone]\ngroup = 'dev.example'\nname = 'app'\nversion = '0.1.0'\nkind = 'executable'\n";

#[test]
fn virtual_workspaces_do_not_silently_accept_build_inputs() {
    for fields in [
        "[[examples]]\npath='demo'",
        "[native]\ncxx = true",
        "[diagnostics]\nunhandled-throw = 'error'",
        "[windows]\nsubsystem = 'gui'",
        "[publish]\ninclude = ['src']",
        "[dependencies]\n'org.example:a' = '1.0.0'",
        "[tool.ios]\nfeatures = []",
    ] {
        assert!(
            parse(&format!(
                "schema = 1\n[workspace]\nmembers = []\n{fields}\n"
            ))
            .is_err()
        );
    }
}

#[test]
fn entry_exception_policy_is_shared_by_package_and_direct_manifest_parsing() {
    for (fields, deny) in [
        ("", false),
        ("[diagnostics]", false),
        ("[diagnostics]\nunhandled-throw = 'warning'", false),
        ("[diagnostics]\nunhandled-throw = 'error'", true),
    ] {
        let text = format!("{CONE}\n{fields}\n");
        let package = parse(&text).unwrap();
        let direct = crate::test_catalog::parse_cone_manifest(&text).unwrap();
        assert_eq!(package.diagnostics.deny_unhandled_throw(), deny);
        assert_eq!(direct.semantic().deny_unhandled_throw(), deny);
    }
    for invalid in ["unhandled-throw = 'ignore'", "unknown = 'warning'"] {
        let text = format!("{CONE}\n[diagnostics]\n{invalid}\n");
        assert!(parse(&text).is_err());
        assert!(crate::test_catalog::parse_cone_manifest(&text).is_err());
    }
}

#[test]
fn validates_owned_project_paths_names_and_conditions_at_the_declaration() {
    let doc = parse(&format!(
        "{CONE}\n[[examples]]\npath='examples/demo'\n[[test-cones]]\npath='consumers/demo'\n"
    ))
    .unwrap();
    let declared = format!("{CONE}\n[[examples]]\npath='examples/demo'\n");
    let standalone = crate::test_catalog::parse_cone_manifest(&declared).unwrap();
    assert_eq!(
        standalone.semantic(),
        crate::test_catalog::parse_cone_manifest(CONE)
            .unwrap()
            .semantic()
    );
    assert_eq!(doc.subprojects[0].name, "demo");
    assert_eq!(doc.subprojects[1].role, SubprojectRole::TestCone);
    for fields in [
        "[[examples]]\npath='.'",
        "[[test-cones]]\npath='../demo'",
        "[[examples]]\npath='a/demo'\n[[examples]]\npath='b/demo'",
        "[[examples]]\npath='a/demo'\n[[test-cones]]\npath='a/./demo'",
        "[[examples]]\npath='a/demo'\nname='a/b'",
        "[[examples]]\npath='a/demo'\nwhen={os='unknown-os'}",
    ] {
        let error = parse(&format!("{CONE}\n{fields}\n")).unwrap_err();
        assert!(error.span().is_some(), "{fields}");
    }
}

#[test]
fn windows_configuration_survives_package_binding_and_json_handoff() {
    let document = parse(&format!(
        "{CONE}\n[windows]\nsubsystem = 'gui'\nrc = '../resources/app.rc'\n"
    ))
    .unwrap();
    let manifest = crate::ParsedConeManifest::bind_package(
        &document,
        scoop_identity::ConeCoordinate::new("dev.example", "app", "0.1.0").unwrap(),
        &[],
        None,
    )
    .unwrap();
    let decoded: crate::ParsedConeManifest =
        serde_json::from_slice(&serde_json::to_vec(&manifest).unwrap()).unwrap();
    assert_eq!(
        decoded.semantic().windows().subsystem(),
        scoop_identity::WindowsSubsystem::Gui
    );
    assert_eq!(
        decoded.semantic().windows().rc().unwrap().as_str(),
        "../resources/app.rc"
    );
}

#[test]
fn parses_sources_without_selecting_dependency_versions() {
    let doc = parse(&format!("{CONE}\n[dependencies]\n\
        'org.example:json' = '1.4.0'\n\
        'dev.example:model' = {{ path = '../model' }}\n\
        'org.example:http' = {{ github = 'example/http', tag = 'v1.2.0', subdir = 'cones/http', version = '^1.2.0' }}\n\
        'org.vendor:codec' = {{ artifact = '../codec.slib', version = '=2.0.1' }}\n")).unwrap();
    let DependencyValue::Request(http) =
        &doc.dependencies[&"org.example:http".parse().unwrap()].value
    else {
        panic!()
    };
    let PackageSource::Git(git) = &http.source else {
        panic!()
    };
    assert_eq!(git.repository, "https://github.com/example/http.git");
    assert_eq!(git.reference, GitReference::Tag("v1.2.0".into()));
    assert_eq!(git.subdir.as_str(), "cones/http");
    assert_eq!(http.requirement.as_ref().unwrap().as_str(), "^1.2.0");
    assert_eq!(doc.dependencies.len(), 4);
}

#[test]
fn workspace_fields_retain_declaration_spans() {
    let text = "schema = 1\n[workspace]\nmembers = ['app']\n[workspace.cone]\ngroup = 'dev.example'\n[workspace.dependencies]\n'org.example:json' = '1.4.0'\n";
    let doc = parse(text).unwrap();
    assert!(doc.cone.is_none());
    let ws = doc.workspace.unwrap();
    assert_eq!(&text[ws.cone["group"].span.clone()], "'dev.example'");
    assert_eq!(ws.members[0].value.as_str(), "app");
    let inherited = parse("schema = 1\n[cone]\ngroup = { workspace = true }\nname = 'app'\nversion = { workspace = true }\nkind = 'library'\n[dependencies]\n'org.example:json' = { workspace = true }\n").unwrap();
    assert!(matches!(
        inherited.cone.unwrap().group,
        InheritableValue::Workspace { .. }
    ));
}

#[test]
fn rejects_invalid_dependency_shapes_at_the_declaration() {
    for value in [
        "{ path = '../a', git = 'https://example.org/a' }",
        "{ workspace = true, version = '1.0.0' }",
        "{ workspace = false }",
        "{ git = 'https://example.org/a', branch = 'main', rev = 'abc' }",
        "{ github = 'example/a', subdir = '../a' }",
        "{ github = 'https://github.com/example/a' }",
        "{ version = '1.0.0', branch = 'main' }",
        "{ artifact = 'a.slib', version = '1.0.0' }",
        "{ registry = 'https://example.org/' }",
        "{ version = '1.0.0', optional = true }",
        "'1.2'",
    ] {
        let text = format!("{CONE}[dependencies]\n'org.example:a' = {value}\n");
        let error = parse(&text).unwrap_err();
        assert_eq!(&text[error.span().unwrap().range()], value, "{error}");
    }
}

#[test]
fn checks_test_declaration_format_but_does_not_access_sources() {
    let text = format!(
        "{CONE}[test-dependencies]\n'org.example:test' = {{ path = '/does-not-exist', version = '1.0.0' }}\n"
    );
    assert_eq!(parse(&text).unwrap().test_dependencies.len(), 1);
    let duplicate = format!(
        "{CONE}[dependencies]\n'org.example:a' = '1.0.0'\n[test-dependencies]\n'org.example:a' = '1.0.0'\n"
    );
    assert!(matches!(
        parse(&duplicate).unwrap_err().kind(),
        ManifestParseErrorKind::DuplicateTestDependency(_)
    ));
}

#[test]
fn normalizes_registry_urls_and_reuses_source_and_native_validation() {
    assert_eq!(
        "HTTPS://EXAMPLE.ORG:443/index"
            .parse::<RegistryUrl>()
            .unwrap()
            .as_str(),
        "https://example.org/index/"
    );
    for url in [
        "file:///index",
        "https://user:password@example.org/",
        "https://example.org/?x",
        "https://example.org/#x",
    ] {
        assert!(url.parse::<RegistryUrl>().is_err());
    }
    let source = format!("{CONE}[[sources]]\npath = '../escape'\n");
    assert!(matches!(
        parse(&source).unwrap_err().kind(),
        ManifestParseErrorKind::InvalidSelection(..)
    ));
    let native = format!("{CONE}[native]\nc_flags = ['-o', 'out']\n");
    assert!(matches!(
        parse(&native).unwrap_err().kind(),
        ManifestParseErrorKind::InvalidNative(..)
    ));
}

#[test]
fn tool_tables_are_excluded_from_both_compiler_manifest_paths() {
    let base = parse(CONE).unwrap();
    let source = format!(
        "{CONE}\n[tool.bundle]\nidentifier = 'dev.example.app'\n\
         [tool.ios]\nhost-features = ['notification-response']\n\
         [tool.bundle.macos]\ninfo-plist = 'App.plist'\n"
    );
    let document = parse(&source).unwrap();
    let bundle = &document.tool["bundle"];
    let table: toml::Table = toml::from_str(&bundle.toml).unwrap();
    assert_eq!(table["identifier"].as_str(), Some("dev.example.app"));
    assert_eq!(table["macos"]["info-plist"].as_str(), Some("App.plist"));
    assert_eq!(&source[bundle.span.clone()], "bundle");
    let bind = |document: &PackageDocument| {
        crate::ParsedConeManifest::bind_package(
            document,
            scoop_identity::ConeCoordinate::new("dev.example", "app", "0.1.0").unwrap(),
            &[],
            None,
        )
        .unwrap()
    };
    assert_eq!(bind(&base), bind(&document));
    let direct = |s| crate::parse_cone_manifest(s, crate::test_catalog::SOURCE_TARGETS).unwrap();
    assert_eq!(direct(CONE), direct(&source));
}

#[test]
fn only_named_tables_belong_in_the_tool_namespace() {
    for fields in [
        "[tool]\nios = true",
        "[tool]\nios = []",
        "[tool]\nios = 2026-11-29",
        "[[tool.ios]]\nfeature = 'a'",
        "[bundle]\nschema = 1",
    ] {
        let source = format!("{CONE}\n{fields}\n");
        assert!(parse(&source).is_err(), "{fields}");
        assert!(
            crate::parse_cone_manifest(&source, crate::test_catalog::SOURCE_TARGETS).is_err(),
            "{fields}"
        );
    }
}

#[test]
fn conditional_dependency_syntax_is_checked_before_selection() {
    for condition in [
        "{os='not-an-os'}",
        "{arch=[] , env=[1]}",
        "{cpu='aarch64'}",
        "false",
    ] {
        let error = parse(&format!(
            "{CONE}[test-dependencies]\n'org.example:x'={{path='x',when={condition}}}"
        ))
        .unwrap_err();
        assert_eq!(
            error.code(),
            scoop_source::DiagnosticCode::E2013,
            "{condition}: {error}"
        );
        assert!(error.span().is_some());
    }
    for table in ["workspace.dependencies", "overrides"] {
        assert!(
            parse(&format!(
                "{CONE}[{table}]\n'org.example:x'={{path='x',when={{}}}}"
            ))
            .is_err()
        );
    }
    let declaration = "'org.example:x'={path='x',when={os=[]}}";
    assert!(
        parse(&format!(
            "{CONE}[dependencies]\n{declaration}\n[test-dependencies]\n{declaration}"
        ))
        .is_err()
    );
}

#[test]
fn supported_targets_require_distinct_canonical_triples() {
    let parse_targets = |targets| parse(&format!("{CONE}supported-targets = {targets}\n"));
    let doc = parse_targets("['aarch64-apple-darwin', 'x86_64-unknown-linux-musl']").unwrap();
    assert_eq!(doc.cone.unwrap().supported_targets.unwrap().value.len(), 2);
    for targets in [
        "[]",
        "['arm64-apple-darwin']",
        "['unknown']",
        "['aarch64-apple-darwin', 'aarch64-apple-darwin']",
    ] {
        let error = parse_targets(targets).unwrap_err();
        assert!(error.to_string().contains("supported-targets"));
        assert!(error.span().is_some());
    }
}

#[test]
fn static_files_cover_exactly_the_active_supported_targets() {
    let declaration = |kind: &str, files: &str| {
        format!(
            "{CONE}supported-targets = ['aarch64-apple-darwin', 'x86_64-unknown-linux-gnu']\n[[native.libraries]]\nname = 'draw'\nkind = '{kind}'\nwhen = {{os = 'linux'}}\nfiles = {files}\n"
        )
    };
    let file = "{x86_64-unknown-linux-gnu='native/libdraw.a'}";
    let parsed = parse(&declaration("static", file)).unwrap();
    let files: Vec<_> = parsed
        .native
        .static_files("x86_64-unknown-linux-gnu")
        .collect();
    assert_eq!(files[0].0, "draw");
    assert_eq!(files[0].1.as_str(), "native/libdraw.a");
    assert_eq!(
        parsed.native.static_files("aarch64-apple-darwin").count(),
        0
    );
    assert_eq!(
        parsed
            .native
            .compiler_projection()
            .static_files("x86_64-unknown-linux-gnu")
            .count(),
        0
    );
    for (kind, files) in [
        ("default", file),
        ("static", "{}"),
        ("static", "{x86_64-unknown-linux-gnu='../outside.a'}"),
        ("static", "{aarch64-apple-darwin='extra.a'}"),
        (
            "static",
            "{x86_64-unknown-linux-gnu='draw.a', x86_64-unknown-linux-musl='other.a'}",
        ),
    ] {
        let error = parse(&declaration(kind, files)).unwrap_err();
        assert!(error.span().is_some(), "{error}");
    }
    let conflicting = format!(
        "{}\n[[native.libraries]]\nname='draw'\nkind='static'\nwhen={{os='linux'}}\nfiles={{x86_64-unknown-linux-gnu='other.a'}}",
        declaration("static", file)
    );
    let error = parse(&conflicting).unwrap_err();
    assert!(error.to_string().contains("conflicting"), "{error}");
    assert!(error.span().is_some());
}

#[test]
fn structured_display_metadata_and_invalid_declarations() {
    let input = format!(
        "{CONE}{}",
        r##"
description = "SQLite 数据库"
categories = ["database", "storage"]
keywords = ["SQLite", "本地存储", "Δοκιμή"]
authors = [{ name = "Alice", email = "a@example.org" }, { name = "Team", url = "https://example.org" }]
long-description = """# Header
More **text**"""
documentation = "https://example.org/docs"
homepage = {workspace=true}
"##
    );
    let metadata = parse(&input).unwrap().cone.unwrap().metadata;
    assert_eq!(metadata.values.authors.unwrap()[1].name, "Team");
    assert_eq!(metadata.values.categories, ["database", "storage"]);
    assert_eq!(metadata.values.keywords[2], "Δοκιμή");
    assert!(metadata.values.text["long-description"].contains("**text**"));
    assert_eq!(
        &input[metadata.inherited["homepage"].clone()],
        "{workspace=true}"
    );
    for field in [
        "description=' '",
        "keywords='db'",
        "keywords=[' ']",
        "categories=[3]",
        "authors=['Person']",
        "authors=[{email='a@example.org'}]",
        "authors=[{name=' '}]",
        "authors=[{name='Team', url='file:///me'}]",
        "authors=[{name='Alex',email='bad'}]",
        "authors=[{name='Alex',extra=true}]",
        "documentation='invalid'",
        "homepage=3",
        "long-description={workspace=true}",
        "description=\"\"\"line\nbreak\"\"\"",
        "categories={workspace=true}",
        "repository='not a URL'",
    ] {
        let err = parse(&format!("{CONE}{field}")).unwrap_err();
        assert!(err.span().is_some(), "{field}");
    }
    assert!(parse("schema=1\n[workspace.cone]\nkeywords=['bad']").is_err());
}
