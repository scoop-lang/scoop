use std::{fs, path::Path};

use scoop_process::CommandExt;

use super::prepare::failure;
use super::{prepare::*, support::*};

pub(super) fn records(root: &Path) -> Vec<(std::path::PathBuf, std::time::SystemTime)> {
    let mut records: Vec<_> = fs::read_dir(root.join("cache/records/prepared-v2"))
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (entry.path(), entry.metadata().unwrap().modified().unwrap())
        })
        .collect();
    records.sort();
    records
}

#[test]
fn offline_prepare_expands_a_cached_registry_manifest_for_a_new_target() {
    use super::{registry, server::Server};
    use scoop_manifest::SourceSelection;
    use scoop_pm::cache::PackageCache;
    use scoop_protocol::package::PreparedConeV1;
    use scoop_toolchain::SOURCE_TARGETS;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let server = Server::new();
    let text = format!(
        "{}\n[[sources]]\npath='src'\n[[sources]]\npath='linux'\nwhen={{os='linux'}}\n[native]\ncxx=true\n",
        cone("portable", "1.0.0")
    );
    let version = registry::publish_text(&server, &text);
    registry::index(&server, "portable", vec![version.clone()]);
    core(root);
    app(
        root,
        "app",
        &format!(
            "'org.example:portable'={{version='1.0.0',registry='{}'}}",
            server.url
        ),
    );
    let input = root.join("app");
    success(pm(root, &input, &["resolve"]));
    let requests = server.total();

    // Write a registry-v6 record as produced before Android entered the catalog.
    let old: Vec<_> = SOURCE_TARGETS
        .iter()
        .copied()
        .filter(|t| t.os != "android")
        .collect();
    let document = scoop_manifest::package::parse_package_manifest(&text, &old).unwrap();
    let cache = PackageCache::resolve(root, Some(Path::new("cache"))).unwrap();
    let record = cache
        .registry(&server.url.parse().unwrap())
        .join("cache/org.example/portable/1.0.0.json");
    fs::write(
        &record,
        serde_json::to_vec(&serde_json::json!({
            "metadata": version, "manifest_text": text, "document": document,
        }))
        .unwrap(),
    )
    .unwrap();

    let android = SOURCE_TARGETS.iter().find(|t| t.os == "android").unwrap();
    let mut request = request(root, &input);
    request.target = android.triple.into();
    let first = prepared(root, &request);
    let node = first.resolutions[0]
        .nodes
        .iter()
        .find(|node| node.cone.coordinate().name() == "portable")
        .unwrap();
    let PreparedConeV1::Source { config, .. } = &node.cone else {
        panic!()
    };
    let manifest = config.manifest.semantic();
    let SourceSelection::Explicit(paths) = manifest.sources() else {
        panic!()
    };
    let selected: Vec<_> = paths
        .iter()
        .filter(|source| source.predicate().matches(android.id))
        .map(|source| source.path().as_str())
        .collect();
    assert_eq!(selected, ["src"]);
    assert!(manifest.native().cxx(android.id));

    let warm = records(root);
    request.locked = true;
    assert_eq!(prepared(root, &request), first);
    assert_eq!(records(root), warm);
    assert_eq!(server.total(), requests);
}

#[test]
fn concurrent_prepares_share_manifest_config_and_artifact_records() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    super::artifact::artifact(
        &root.join("sysroot/lib/aarch64-apple-darwin/scoop.core.slib"),
        scoop_identity::ConeCoordinate::reserved_core(),
        vec![],
        1,
    );
    write(&root.join("app/Cone.toml"), &cone("app", "1.0.0"));
    let configuration_root = root.join("configuration");
    let configuration = if cfg!(target_os = "macos") {
        configuration_root.join("Library/Application Support/scoop/config.toml")
    } else if cfg!(windows) {
        configuration_root.join("AppData/scoop/config.toml")
    } else {
        configuration_root.join(".config/scoop/config.toml")
    };
    write(&configuration, "[registry]\n");
    let requests: Vec<_> = (0..12)
        .map(|index| {
            let mut request = request(root, &root.join("app"));
            // Different preparation and lockfile keys still share parsed inputs.
            request.lockfile = Some(
                scoop_protocol::HostPathCarrier::from_path(
                    &root.join(format!("locks/{index}.lock")),
                )
                .unwrap(),
            );
            serde_json::to_vec(&request).unwrap()
        })
        .collect();
    let run = || {
        let start = std::sync::Barrier::new(requests.len());
        std::thread::scope(|scope| {
            let workers: Vec<_> = requests
                .iter()
                .map(|request| {
                    scope.spawn(|| {
                        start.wait();
                        let output = command(root)
                            .env("HOME", &configuration_root)
                            .env("APPDATA", configuration_root.join("AppData"))
                            .env("XDG_CONFIG_HOME", configuration_root.join(".config"))
                            .scoop_output_with_input(request)
                            .unwrap();
                        let response: scoop_protocol::package::PreparedWorkspaceV1 =
                            serde_json::from_str(&success(output)).unwrap();
                        response.validate().unwrap();
                        response.resolutions
                    })
                })
                .collect();
            let responses: Vec<_> = workers
                .into_iter()
                .map(|worker| worker.join().unwrap())
                .collect();
            assert!(responses.iter().all(|response| response == &responses[0]));
            assert_eq!(responses[0][0].nodes.len(), 2);
        });
    };
    run();
    let cached_inputs = || {
        ["manifests-v9", "config-v1", "artifacts-v1"]
            .into_iter()
            .map(|namespace| {
                let entries: Vec<_> = fs::read_dir(root.join("cache/records").join(namespace))
                    .unwrap()
                    .map(|entry| {
                        let entry = entry.unwrap();
                        (entry.path(), entry.metadata().unwrap().modified().unwrap())
                    })
                    .collect();
                assert_eq!(entries.len(), 1);
                entries
            })
            .collect::<Vec<_>>()
    };
    let before = cached_inputs();
    run();
    assert_eq!(cached_inputs(), before);
}

#[test]
fn prepare_reuses_configuration_after_source_edits_but_observes_new_workspace() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    core(root);
    app(root, "app", "");
    write(&root.join("app/src/main.scoop"), "fun main() {}\n");
    let mut request = request(root, &root.join("app"));
    let first = prepared(root, &request);
    let before = records(root);
    assert_eq!(before.len(), 2);
    write(
        &root.join("app/src/main.scoop"),
        "fun main() { println(42) }\n",
    );
    request.locked = true;
    assert_eq!(prepared(root, &request), first);
    assert_eq!(records(root), before);
    write(
        &root.join("Cone.toml"),
        "schema=1\n[workspace]\nmembers=['app']\n[overrides]\n'scoop:scoop.core'={path='core'}\n",
    );
    failure(invoke(root, &request), "no locked resolution");
    request.locked = false;
    let second = prepared(root, &request);
    assert_eq!(
        second.workspace.to_path_buf().unwrap(),
        fs::canonicalize(root).unwrap()
    );
    assert_eq!(second.resolutions[0].root, "app");
    assert_ne!(records(root), before);
}

#[test]
fn newly_created_user_configuration_invalidates_preparation() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    core(root);
    app(root, "app", "");
    let home = root.join("home");
    let configuration = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/scoop/config.toml")
    } else if cfg!(windows) {
        home.join("AppData/scoop/config.toml")
    } else {
        home.join(".config/scoop/config.toml")
    };
    let request = request(root, &root.join("app"));
    let invoke = || {
        command(root)
            .env("HOME", &home)
            .env("APPDATA", home.join("AppData"))
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .scoop_output_with_input(&serde_json::to_vec(&request).unwrap())
            .unwrap()
    };
    success(invoke());
    let before = records(root);
    success(invoke());
    assert_eq!(records(root), before);
    write(&configuration, "invalid TOML [");
    failure(invoke(), "config.toml");
    assert_eq!(records(root), before);
}

#[test]
fn newly_available_search_root_artifacts_invalidate_preparation() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(&root.join("app/Cone.toml"), &cone("app", "1.0.0"));
    let relative = "scoop/scoop.core/0.1.0/cone.slib";
    super::artifact::artifact(
        &root.join("one").join(relative),
        scoop_identity::ConeCoordinate::reserved_core(),
        vec![],
        1,
    );
    let mut request = request(root, &root.join("app"));
    request.artifact_roots = ["one", "two"]
        .into_iter()
        .map(|name| scoop_protocol::HostPathCarrier::from_path(&root.join(name)).unwrap())
        .collect();
    prepared(root, &request);
    let before = records(root);
    super::artifact::artifact(
        &root.join("two").join(relative),
        scoop_identity::ConeCoordinate::reserved_core(),
        vec![],
        2,
    );
    failure(invoke(root, &request), "ambiguous artifacts");
    assert_eq!(records(root), before);
}
