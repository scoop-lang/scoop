use std::fs;

use scoop_pm::sources::registry::{RegistryIndex, RegistryVersion, published_manifest};

use super::{server::Server, support::*};

pub(super) fn publish(
    server: &Server,
    name: &str,
    version: &str,
    dependencies: &str,
) -> RegistryVersion {
    let text = format!("{}\n[dependencies]\n{dependencies}\n", cone(name, version));
    publish_text(server, &text)
}

pub(super) fn publish_text(server: &Server, text: &str) -> RegistryVersion {
    let (coordinate, kind, dependencies, document) = published_manifest(text).unwrap();
    let name = coordinate.name();
    let version = coordinate.version();
    let bytes = single_file("Cone.toml", text.as_bytes());
    let location = format!("archives/{name}-{version}.tar.zst");
    let version = RegistryVersion {
        version: coordinate.version().into(),
        kind,
        dependencies,
        archive: location.clone(),
        sha256: scoop_wire::sha256(&bytes).to_string(),
        supported_targets: document
            .cone
            .unwrap()
            .supported_targets
            .map(|field| field.value),
        native_archives: Default::default(),
        yanked: false,
    };
    server.set(&format!("/{location}"), bytes);
    version
}

fn single_file(path: &str, bytes: &[u8]) -> Vec<u8> {
    let encoder = zstd::stream::Encoder::new(Vec::new(), 1).unwrap();
    let mut archive = tar::Builder::new(encoder);
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o644);
    header.set_size(bytes.len() as u64);
    header.set_cksum();
    archive.append_data(&mut header, path, bytes).unwrap();
    archive.into_inner().unwrap().finish().unwrap()
}

pub(super) fn index(server: &Server, name: &str, versions: Vec<RegistryVersion>) {
    index_group(server, "org.example", name, versions);
}

fn index_group(server: &Server, group: &str, name: &str, versions: Vec<RegistryVersion>) {
    server.set("/config.json", br#"{"format":2}"#.to_vec());
    server.set(
        &format!("/packages/{group}/{name}.json"),
        serde_json::to_vec(&RegistryIndex {
            format: 2,
            group: group.into(),
            name: name.into(),
            versions,
        })
        .unwrap(),
    );
}

#[test]
fn bare_transitive_dependency_uses_installed_coordinate_or_its_parent_registry() {
    use super::artifact::artifact;
    use scoop_identity::ConeCoordinate;
    use scoop_pm::lockfile::LockedSource;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let registry = Server::new();
    index(
        &registry,
        "codec",
        vec![
            publish(&registry, "codec", "1.0.0", ""),
            publish(&registry, "codec", "1.1.0", ""),
        ],
    );
    index(
        &registry,
        "image",
        vec![publish(
            &registry,
            "image",
            "1.0.0",
            "'org.example:codec'='1.0.0'",
        )],
    );
    let input = root.join("app");
    write(
        &input.join("Cone.toml"),
        &format!(
            "{}\n[dependencies]\n'org.example:image'={{version='1.0.0',registry='{}'}}\n",
            cone("app", "1.0.0"),
            registry.url
        ),
    );
    let resolve = |sdk: &str, mode: &str| {
        let mut args = vec![
            "resolve",
            "--target",
            "aarch64-apple-darwin",
            "--sysroot",
            sdk,
        ];
        if !mode.is_empty() {
            args.push(mode);
        }
        pm(root, &input, &args)
    };
    for (sdk, group, name, version) in [
        ("installed", "org.example", "codec", "1.0.0"),
        ("other-group", "other", "codec", "1.0.0"),
        ("other-name", "org.example", "different", "1.0.0"),
        ("other-version", "org.example", "codec", "2.0.0"),
        ("minimal", "org.example", "codec", ""),
    ] {
        let lib = input.join(sdk).join("lib/aarch64-apple-darwin");
        let core = artifact(
            &lib.join("scoop.core.slib"),
            ConeCoordinate::reserved_core(),
            vec![],
            1,
        );
        if !version.is_empty() {
            artifact(
                &lib.join("codec.slib"),
                ConeCoordinate::new(group, name, version).unwrap(),
                vec![core],
                2,
            );
        }
    }
    let source = || {
        lock(&input).resolutions[0]
            .nodes
            .iter()
            .find(|node| node.coordinate.name() == "codec")
            .unwrap()
            .source
            .clone()
    };
    success(resolve("installed", ""));
    assert!(matches!(source(), LockedSource::Sysroot { .. }));
    success(resolve("installed", "--frozen"));
    failure(resolve("minimal", "--locked"), "E2111");
    for sdk in ["minimal", "other-group", "other-name", "other-version"] {
        success(resolve(sdk, ""));
        assert!(
            matches!(source(), LockedSource::Registry { registry: url, .. } if url.as_str() == registry.url)
        );
        success(resolve(sdk, "--frozen"));
    }
    success(resolve("installed", "--offline"));
    assert!(matches!(source(), LockedSource::Sysroot { .. }));

    write(
        &input.join("Cone.toml"),
        &format!(
            "{}\n[dependencies]\n'org.example:image'={{version='1.0.0',registry='{url}'}}\n'org.example:codec'={{version='=1.1.0',registry='{url}'}}\n",
            cone("app", "1.0.0"),
            url = registry.url
        ),
    );
    success(resolve("installed", "--offline"));
    assert!(matches!(source(), LockedSource::Registry { .. }));
    success(resolve("installed", "--frozen"));
}

#[test]
fn registry_honors_spaced_no_proxy_entries() {
    let registry = Server::new();
    let proxy = Server::new();
    index(&registry, "a", vec![publish(&registry, "a", "1.0.0", "")]);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    core(root);
    app(
        root,
        "app",
        &format!(
            "'org.example:a'={{version='1.0.0',registry='{}'}}",
            registry.url
        ),
    );
    let resolve = |var: &str, exclusions: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_scoop-pm"))
            .current_dir(root.join("app"))
            .arg("resolve")
            .arg("--package-cache-dir")
            .arg(root.join("cache"))
            .env("ALL_PROXY", &proxy.url)
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .env(var, exclusions)
            .output()
            .unwrap()
    };
    assert!(!resolve("NO_PROXY", "localhost, 127.0.0.2").status.success());
    let proxied = proxy.total();
    assert!(proxied > 0);
    assert_eq!(registry.total(), 0);
    success(resolve("no_proxy", "localhost, \t127.0.0.1  , "));
    assert_eq!(proxy.total(), proxied);
    assert_eq!(registry.count("/config.json"), 1);
    assert_eq!(registry.count("/packages/org.example/a.json"), 1);
    assert_eq!(registry.count("/archives/a-1.0.0.tar.zst"), 1);
}

#[test]
fn real_registry_resolution_downloads_only_selected_versions_and_shares_across_projects() {
    let server = Server::new();
    let url = &server.url;
    let old = publish(
        &server,
        "a",
        "1.1.0",
        &format!("'org.example:json'={{version='1.0.0',registry='{url}'}}"),
    );
    let latest = publish(
        &server,
        "a",
        "1.2.0",
        &format!("'org.example:json'={{version='2.0.0',registry='{url}'}}"),
    );
    index(&server, "a", vec![old.clone(), latest.clone()]);
    let one = publish(&server, "json", "1.0.0", "");
    let two = publish(&server, "json", "2.0.0", "");
    index(&server, "json", vec![one, two]);
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    core(root);
    let dependencies = format!(
        "'org.example:a'={{version='1.0.0',registry='{url}'}}\n'org.example:json'={{version='1.0.0',registry='{url}'}}"
    );
    for name in ["first", "second"] {
        app(root, name, &dependencies);
        let output = pm(root, &root.join(name), &["resolve"]);
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(!log.contains(['\r', '\x1b', '\x1e']));
        if name == "first" {
            assert_eq!(log.matches("Updating").count(), 1);
            assert!(log.contains(url));
            assert!(log.contains("Downloading org.example:a:1.1.0"));
            assert!(log.contains("Downloaded 2 packages (2 archives, "));
            assert!(log.contains("B/s"));
        } else {
            assert!(!log.contains("Downloading"));
        }
        success(output);
    }
    assert_eq!(server.count("/archives/a-1.2.0.tar.zst"), 0);
    assert_eq!(server.count("/archives/json-2.0.0.tar.zst"), 0);
    assert_eq!(server.count("/archives/a-1.1.0.tar.zst"), 1);
    assert_eq!(server.count("/archives/json-1.0.0.tar.zst"), 1);
    let requests = server.total();
    let first = root.join("first");
    success(pm(root, &first, &["fetch", "--offline"]));
    success(pm(root, &first, &["resolve", "--locked"]));
    assert_eq!(server.total(), requests);
    let mut prepared_roots = Vec::new();
    for name in ["first", "second"] {
        let mut request = super::prepare::request(root, &root.join(name));
        request.target = scoop_toolchain::host_target_triple().unwrap().into();
        request.locked = true;
        let response = super::prepare::prepared(root, &request);
        let node = response.resolutions[0]
            .nodes
            .iter()
            .find(|node| node.cone.coordinate().name() == "a")
            .unwrap();
        let scoop_protocol::package::PreparedConeV1::Source {
            config,
            shared_source,
        } = &node.cone
        else {
            panic!()
        };
        assert!(shared_source);
        prepared_roots.push(config.root.to_path_buf().unwrap());
    }
    assert_eq!(prepared_roots[0], prepared_roots[1]);
    assert!(prepared_roots[0].starts_with(root.join("cache/registry-v6")));
    assert_eq!(server.total(), requests);
    let new = publish(
        &server,
        "a",
        "1.3.0",
        &format!("'org.example:json'={{version='1.0.0',registry='{url}'}}"),
    );
    index(&server, "a", vec![old.clone(), latest.clone(), new.clone()]);
    success(pm(root, &first, &["resolve"]));
    assert_eq!(server.total(), requests);
    let updated = success(pm(root, &first, &["update", "--package", "org.example:a"]));
    assert!(
        updated.contains("1.1.0")
            && updated.contains("1.3.0")
            && updated.contains("required by org.example:first"),
        "{updated}"
    );
    assert_eq!(
        lock(&first).resolutions[0]
            .nodes
            .iter()
            .find(|node| node.coordinate.name() == "a")
            .unwrap()
            .coordinate
            .version(),
        "1.3.0"
    );
    assert_eq!(server.count("/packages/org.example/json.json"), 2);
    let bytes = fs::read(first.join("Cone.lock")).unwrap();
    failure(
        pm(
            root,
            &first,
            &["update", "--package", "org.example:a", "--precise", "9.0.0"],
        ),
        "dependency resolution failed",
    );
    assert_eq!(fs::read(first.join("Cone.lock")).unwrap(), bytes);
    assert!(
        !String::from_utf8(bytes)
            .unwrap()
            .contains(root.to_str().unwrap())
    );
    let next = publish(
        &server,
        "a",
        "1.4.0",
        &format!("'org.example:json'={{version='1.0.0',registry='{url}'}}"),
    );
    index(&server, "a", vec![old, latest, new, next]);
    let path = first.join("Cone.toml");
    write(
        &path,
        &fs::read_to_string(&path).unwrap().replace(
            "'org.example:a'={version='1.0.0'",
            "'org.example:a'={version='1.4.0'",
        ),
    );
    success(pm(root, &first, &["resolve"]));
    assert_eq!(
        lock(&first).resolutions[0]
            .nodes
            .iter()
            .find(|node| node.coordinate.name() == "a")
            .unwrap()
            .coordinate
            .version(),
        "1.4.0"
    );
}

#[test]
fn registry_candidate_dependencies_follow_the_consumer_target() {
    let server = Server::new();
    let url = &server.url;
    let dep = publish(&server, "optional-backend", "1.0.0", "");
    index(&server, "optional-backend", vec![dep]);
    let parent = publish(
        &server,
        "parent",
        "1.0.0",
        &format!(
            "'org.example:optional-backend'={{version='1.0.0',registry='{url}',when={{os='linux',env='gnu'}}}}"
        ),
    );
    index(&server, "parent", vec![parent]);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    core(root);
    app(
        root,
        "app",
        &format!("'org.example:parent'={{version='1.0.0', registry='{url}'}}"),
    );
    let input = root.join("app");
    success(pm(
        root,
        &input,
        &["resolve", "--target", "aarch64-apple-darwin"],
    ));
    assert_eq!(
        server.count("/packages/org.example/optional-backend.json"),
        0
    );
    success(pm(
        root,
        &input,
        &["resolve", "--target", "x86_64-unknown-linux-gnu"],
    ));
    assert_eq!(
        server.count("/packages/org.example/optional-backend.json"),
        1
    );
    assert_eq!(server.count("/archives/optional-backend-1.0.0.tar.zst"), 1);
}

#[test]
fn registry_choices_and_locked_archives_follow_the_consuming_triple() {
    use scoop_pm::{lockfile::LockedSource, sources::registry::RegistryArchive};
    let server = Server::new();
    let (device, simulator) = ("aarch64-apple-ios", "aarch64-apple-ios-sim");
    let mut both = publish_text(
        &server,
        &format!(
            "{}supported-targets = ['{device}', '{simulator}']\n[[native.libraries]]\nname='draw'\nkind='static'\nfiles={{'{device}'='phone.a', '{simulator}'='sim.a'}}",
            cone("draw", "1.4.0")
        ),
    );
    for (target, path) in [(device, "phone.a"), (simulator, "sim.a")] {
        let bytes = single_file(path, target.as_bytes());
        let hash = scoop_wire::sha256(&bytes).to_string();
        server.set(&format!("/archives/{target}.tar.zst"), bytes);
        both.native_archives.insert(
            target.into(),
            RegistryArchive {
                archive: format!("archives/{target}.tar.zst"),
                sha256: hash,
            },
        );
    }
    let phone = publish_text(
        &server,
        &format!(
            "{}supported-targets = ['{device}']\n",
            cone("draw", "1.4.1")
        ),
    );
    index(&server, "draw", vec![both.clone(), phone.clone()]);
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    core(root);
    app(
        root,
        "app",
        &format!(
            "'org.example:draw' = {{version='^1.4.0', registry='{}'}}",
            server.url
        ),
    );
    let app_path = root.join("app");
    success(pm(root, &app_path, &["resolve", "--target", simulator]));
    assert_eq!(server.count(&format!("/{}", phone.archive)), 0);
    success(pm(root, &app_path, &["resolve", "--target", device]));
    let locks = lock(&app_path);
    for graph in locks.resolutions {
        let draw = graph
            .nodes
            .iter()
            .find(|node| node.coordinate.name() == "draw")
            .unwrap();
        let LockedSource::Registry { native, .. } = &draw.source else {
            panic!()
        };
        if graph.target == simulator {
            assert_eq!(draw.coordinate.version(), "1.4.0");
            assert_eq!(native.as_ref(), both.native_archives.get(simulator));
        } else {
            assert_eq!(draw.coordinate.version(), "1.4.1");
            assert!(native.is_none());
        }
    }
    failure(
        pm(
            root,
            &app_path,
            &[
                "update",
                "--target",
                simulator,
                "--package",
                "org.example:draw",
                "--precise",
                "1.4.1",
            ],
        ),
        "does not support target aarch64-apple-ios-sim",
    );
    for archive in both.native_archives.values() {
        assert_eq!(server.count(&format!("/{}", archive.archive)), 0);
    }
    let frozen = ["fetch", "--target", simulator, "--frozen"];
    let original = fs::read(app_path.join("Cone.lock")).unwrap();
    failure(
        pm(root, &app_path, &frozen),
        "native archive for org.example:draw:1.4.0",
    );
    success(pm(
        root,
        &app_path,
        &["metadata", "--target", simulator, "--offline", "--json"],
    ));
    let url = format!("/{}", both.native_archives[simulator].archive);
    assert_eq!(server.count(&url), 0);
    server.set(&url, b"wrong body".to_vec());
    failure(
        pm(root, &app_path, &["fetch", "--target", simulator]),
        "SHA-256 mismatch",
    );
    assert_eq!(fs::read(app_path.join("Cone.lock")).unwrap(), original);
    server.set(&url, single_file("sim.a", simulator.as_bytes()));
    let other = root.join("other");
    app(
        root,
        "other",
        &format!(
            "'org.example:draw' = {{version='=1.4.0', registry='{}'}}",
            server.url
        ),
    );
    success(pm(root, &other, &["resolve", "--target", simulator]));
    std::thread::scope(|scope| {
        for project in [&app_path, &other] {
            scope.spawn(move || success(pm(root, project, &["fetch", "--target", simulator])));
        }
    });
    success(pm(root, &app_path, &frozen));
    assert_eq!(server.count(&url), 2);
    assert_eq!(
        server.count(&format!("/{}", both.native_archives[device].archive)),
        0
    );
    success(pm(root, &other, &["resolve", "--target", device]));
    let output = pm(root, &other, &["fetch", "--target", device]);
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(log.contains(&format!("Downloading org.example:draw:1.4.0 ({device})")));
    assert!(log.contains("Downloaded 1 package (1 archive, "));
    success(output);
    let cached = pm(root, &other, &["fetch", "--target", device]);
    assert!(cached.stderr.is_empty());
    success(cached);
    assert_eq!(
        server.count(&format!("/{}", both.native_archives[device].archive)),
        1
    );
    assert_eq!(server.count(&format!("/{}", both.archive)), 1);
}
