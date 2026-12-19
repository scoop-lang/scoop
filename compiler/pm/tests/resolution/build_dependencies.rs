use super::{prepare, support::*};
use std::fs;

fn generator(name: &str) -> String {
    cone(name, "1.0.0").replace("library", "executable") + "[tool.install]\ngenerator='model'\n"
}

#[test]
fn host_tools_are_scoped_to_the_declaring_member_and_locked_separately() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    core(root);
    let host = scoop_toolchain::host_target_triple().unwrap();
    let target = "wasm32-unknown-wasmgc";
    write(
        &root.join("Cone.toml"),
        "schema=1\n[workspace]\nmembers=['app','lib']\n[workspace.dependencies]\n'org.example:gen'={path='gen',version='1.0.0'}\n[overrides]\n'scoop:scoop.core'={path='core'}\n",
    );
    write(
        &root.join("app/Cone.toml"),
        &(cone("app", "1.0.0")
            + "[dependencies]\n'org.example:lib'={path='../lib'}\n'org.example:data'={path='../target-data'}\n"),
    );
    write(
        &root.join("lib/Cone.toml"),
        &(cone("lib", "1.0.0")
            + "[build-dependencies]\n'org.example:gen'={workspace=true,when={arch='wasm32'}}\n'org.example:ignored'={path='../missing',when={arch='x86_64'}}\n"),
    );
    write(
        &root.join("gen/Cone.toml"),
        &(generator("gen").replace(
            "[tool.install]",
            &format!("supported-targets=['{host}']\n[tool.install]"),
        ) + "[dependencies]\n'org.example:data'={path='../host-data'}\n"),
    );
    write(&root.join("host-data/Cone.toml"), &cone("data", "1.0.0"));
    write(&root.join("target-data/Cone.toml"), &cone("data", "2.0.0"));

    let mut request = prepare::request(root, &root.join("app"));
    request.target = target.into();
    let prepared = prepare::prepared(root, &request);
    let graph = &prepared.resolutions[0];
    assert!(
        graph
            .nodes
            .iter()
            .all(|n| n.cone.coordinate().name() != "gen")
    );
    assert!(
        graph
            .nodes
            .iter()
            .any(|n| n.cone.coordinate().version() == "2.0.0")
    );
    let lib = graph
        .nodes
        .iter()
        .find(|n| n.cone.coordinate().name() == "lib")
        .unwrap();
    assert!(
        graph
            .nodes
            .iter()
            .filter(|n| n.cone.coordinate().name() != "lib")
            .all(|n| n.build_dependencies.is_empty())
    );
    let tool = &lib.build_dependencies["model"];
    assert_eq!(tool.target, host);
    assert_eq!(tool.coordinate.name(), "gen");
    assert!(
        tool.nodes
            .iter()
            .any(|n| n.cone.coordinate().name() == "data"
                && n.cone.coordinate().version() == "1.0.0")
    );
    let why = success(pm(
        root,
        &root.join("app"),
        &["deps", "--why", "org.example:gen", "--target", target],
    ));
    assert!(
        why.contains("[build] generator model")
            && why.contains("org.example:lib:1.0.0 -> org.example:gen:1.0.0"),
        "{why}"
    );
    let locked = fs::read(root.join("Cone.lock")).unwrap();
    request.locked = true;
    assert_eq!(prepare::prepared(root, &request), prepared);
    write(&root.join("host-data/Cone.toml"), &cone("data", "1.2.0"));
    prepare::failure(prepare::invoke(root, &request), "resolution");
    assert_eq!(fs::read(root.join("Cone.lock")).unwrap(), locked);
    request.locked = false;
    prepare::prepared(root, &request);
    assert_ne!(fs::read(root.join("Cone.lock")).unwrap(), locked);
}

#[test]
fn invalid_build_dependencies_fail_before_lock_publication() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    core(root);
    let gen_path = root.join("gen/Cone.toml");
    let dep = "[build-dependencies]\n'org.example:gen'={path='../gen'}\n";
    app(root, "app", dep);
    let request = prepare::request(root, &root.join("app"));
    for (manifest, reason) in [
        (cone("gen", "1.0.0"), "executable build dependency"),
        (
            cone("gen", "1.0.0").replace("library", "executable"),
            "[tool.install].generator",
        ),
        (
            generator("gen").replace("model", "../model"),
            "[tool.install].generator",
        ),
        (generator("gen") + dep, "cycle in [build-dependencies]"),
    ] {
        write(&gen_path, &manifest);
        prepare::failure(prepare::invoke(root, &request), reason);
        assert!(!root.join("app/Cone.lock").exists());
    }
    write(&gen_path, &generator("gen"));
    write(&root.join("other/Cone.toml"), &generator("other"));
    app(
        root,
        "app",
        &format!("{dep}'org.example:other'={{path='../other'}}\n"),
    );
    prepare::failure(prepare::invoke(root, &request), "duplicate generator model");
    assert!(!root.join("app/Cone.lock").exists());
}
