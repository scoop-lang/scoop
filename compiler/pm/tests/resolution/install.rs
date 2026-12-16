use std::{fs, path::Path, process::Command};

use scoop_identity::ConeCoordinate;
use scoop_process::CommandExt;
use scoop_protocol::package::{PackageMemberSelectionV1, PreparedConeV1, PreparedWorkspaceV1};

use super::{
    artifact::artifact,
    prepare::{command, failure, invoke, prepared, request},
    registry::{index, publish, publish_text},
    server::Server,
    support::*,
};

fn system_core(root: &Path) {
    artifact(
        &root.join("sysroot/lib/aarch64-apple-darwin/scoop.core.slib"),
        ConeCoordinate::reserved_core(),
        vec![],
        1,
    );
}

fn publish_local(root: &Path, home: &Path, project: &Path) {
    success(
        Command::new(env!("CARGO_BIN_EXE_scoop-pm"))
            .current_dir(project)
            .env("SCOOP_HOME", home)
            .env("SCOOP_PACKAGE_CACHE_DIR", root.join("cache"))
            .args(["publish", "--offline", "--registry", "local"])
            .output()
            .unwrap(),
    );
}

#[test]
fn install_selects_a_supported_release_and_refreshes_its_own_root() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    system_core(root);
    let server = Server::new();
    index(&server, "util", vec![publish(&server, "util", "1.0.0", "")]);
    let executable = |version: &str, targets: &str| {
        let manifest = cone("cli", version).replace("'library'", "'executable'");
        publish_text(
            &server,
            &format!(
                "{manifest}{targets}\n[dependencies]\n'org.example:util'='1.0.0'\n[tool.install]\nsubcommand='lint'\n"
            ),
        )
    };
    let mut withdrawn = executable("2.0.0", "");
    withdrawn.yanked = true;
    let mut versions = vec![
        executable("1.0.0", ""),
        executable("1.10.0", ""),
        executable("1.9.0", ""),
        withdrawn,
        executable("3.0.0", "supported-targets=['x86_64-unknown-linux-gnu']"),
        executable("4.0.0-rc.1", ""),
        publish(&server, "cli", "5.0.0", ""),
    ];
    index(&server, "cli", versions.clone());
    let select = |exact: Option<&str>| {
        let mut req = request(root, root);
        req.input = None;
        req.offline = false;
        req.members = PackageMemberSelectionV1::Install {
            key: "org.example:cli".parse().unwrap(),
            version: exact.map(str::to_owned),
            registry: Some(server.url.parse().unwrap()),
        };
        req
    };
    let first = prepared(root, &select(None));
    assert_eq!(first.resolutions[0].coordinate.version(), "1.10.0");
    assert_eq!(first.install.unwrap().subcommand.as_deref(), Some("lint"));
    assert!(
        first.resolutions[0]
            .nodes
            .iter()
            .any(|n| n.cone.coordinate().name() == "util")
    );
    assert!(
        first
            .lockfile
            .to_path_buf()
            .unwrap()
            .canonicalize()
            .unwrap()
            .starts_with(root.join("cache").canonicalize().unwrap())
    );
    assert!(!root.join("Cone.lock").exists());
    let explicit = prepared(root, &select(Some("4.0.0-rc.1")));
    assert_eq!(explicit.resolutions[0].coordinate.version(), "4.0.0-rc.1");
    for exact in ["2.0.0", "3.0.0", "5.0.0", "9.0.0"] {
        failure(
            invoke(root, &select(Some(exact))),
            "no installable executable",
        );
    }

    versions.push(executable("1.11.0", ""));
    index(&server, "cli", versions);
    let mut latest = select(None);
    let update = prepared(root, &latest);
    assert_eq!(update.resolutions[0].coordinate.version(), "1.11.0");
    let hits = server.count("/packages/org.example/cli.json");
    latest.offline = true;
    assert_eq!(prepared(root, &latest), update);
    assert_eq!(server.count("/packages/org.example/cli.json"), hits);
}

#[test]
fn offline_local_install_reads_source_and_native_archives_from_the_selected_home() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    system_core(root);
    let project = root.join("app");
    let manifest = cone("draw", "1.0.0").replace("'library'", "'executable'");
    write(
        &project.join("Cone.toml"),
        &format!(
            "{manifest}supported-targets=['aarch64-apple-darwin']\n[[native.libraries]]\nname='draw'\nkind='static'\nfiles={{'aarch64-apple-darwin'='native/libdraw.a'}}\n"
        ),
    );
    let mut req = request(root, root);
    req.input = None;
    req.members = PackageMemberSelectionV1::Install {
        key: "org.example:draw".parse().unwrap(),
        version: None,
        registry: Some("local".parse().unwrap()),
    };
    for name in ["first", "second"] {
        let home = root.join(name);
        write(&project.join("native/libdraw.a"), name);
        write(
            &project.join("src/main.scoop"),
            &format!("package {name}\n"),
        );
        publish_local(root, &home, &project);
        let output = command(root)
            .env("SCOOP_HOME", &home)
            .scoop_output_with_input(&serde_json::to_vec(&req).unwrap())
            .unwrap();
        let response: PreparedWorkspaceV1 = serde_json::from_str(&success(output)).unwrap();
        response.validate().unwrap();
        assert_eq!(response.install.unwrap().bin.as_deref(), Some("draw"));
        let node = response.resolutions[0]
            .nodes
            .iter()
            .find(|n| n.cone.coordinate().name() == "draw")
            .unwrap();
        let PreparedConeV1::Source {
            config,
            shared_source: true,
        } = &node.cone
        else {
            panic!("expected registry source")
        };
        let native = config.static_libraries["draw"].to_path_buf().unwrap();
        assert_eq!(fs::read_to_string(native).unwrap(), name);
        let source = config.root.to_path_buf().unwrap().join("src/main.scoop");
        assert_eq!(
            fs::read_to_string(source).unwrap(),
            format!("package {name}\n")
        );
    }
}

#[test]
fn local_tools_do_not_shadow_the_default_registry_or_capture_bare_dependencies() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    system_core(root);
    let home = root.join("home");
    let public = Server::new();
    let remote = cone("cli", "1.0.0").replace("'library'", "'executable'");
    index(&public, "cli", vec![publish_text(&public, &remote)]);
    index(&public, "util", vec![publish(&public, "util", "1.0.0", "")]);
    let project = root.join("project");
    let local = cone("cli", "2.0.0").replace("'library'", "'executable'");
    write(
        &project.join("Cone.toml"),
        &format!("{local}\n[dependencies]\n'org.example:util'='1.0.0'\n"),
    );
    publish_local(root, &home, &project);

    let config = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        home.join("config")
    };
    write(
        &config.join("scoop/config.toml"),
        &format!("[registry]\ndefault='{}'\n", public.url),
    );
    let resolve = |registry| {
        let mut req = request(root, root);
        req.input = None;
        req.offline = false;
        req.members = PackageMemberSelectionV1::Install {
            key: "org.example:cli".parse().unwrap(),
            version: None,
            registry,
        };
        let output = command(root)
            .env("HOME", &home)
            .env("SCOOP_HOME", &home)
            .env("APPDATA", &config)
            .env("XDG_CONFIG_HOME", &config)
            .scoop_output_with_input(&serde_json::to_vec(&req).unwrap())
            .unwrap();
        let response: PreparedWorkspaceV1 = serde_json::from_str(&success(output)).unwrap();
        response.validate().unwrap();
        response.resolutions.into_iter().next().unwrap()
    };
    assert_eq!(resolve(None).coordinate.version(), "1.0.0");
    let installed = resolve(Some("local".parse().unwrap()));
    assert_eq!(installed.coordinate.version(), "2.0.0");
    assert!(
        installed
            .nodes
            .iter()
            .any(|n| n.cone.coordinate().name() == "util")
    );
    assert_eq!(public.count("/packages/org.example/util.json"), 1);
}

#[test]
fn path_install_selects_a_single_executable_before_resolution() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    system_core(root);
    write(
        &root.join("Cone.toml"),
        "schema = 1\n[workspace]\nmembers=['alpha', 'beta']\n",
    );
    for name in ["alpha", "beta"] {
        write(
            &root.join(name).join("Cone.toml"),
            &cone(name, "1.0.0").replace("'library'", "'executable'"),
        );
    }
    let mut req = request(root, root);
    req.members = PackageMemberSelectionV1::InstallPath { member: None };
    failure(invoke(root, &req), "use -p group:name");
    assert!(!root.join("Cone.lock").exists());
    req.members = PackageMemberSelectionV1::InstallPath {
        member: Some("org.example:beta".parse().unwrap()),
    };
    let selected = prepared(root, &req);
    assert_eq!(selected.resolutions.len(), 1);
    assert_eq!(selected.install.unwrap().bin.as_deref(), Some("beta"));
}
