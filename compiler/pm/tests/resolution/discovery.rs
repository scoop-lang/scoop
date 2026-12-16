use super::{server::Server, support::*};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn json_output(output: Output) -> Value {
    serde_json::from_str(&success(output)).unwrap()
}

fn local(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scoop-pm"))
        .current_dir(root)
        .env("SCOOP_HOME", root)
        .env("SCOOP_PACKAGE_CACHE_DIR", root.join("cache"))
        .args(args)
        .output()
        .unwrap()
}

fn publish(root: &Path, name: &str, version: &str, fields: &str) {
    let project = root.join(name);
    write(
        &project.join("Cone.toml"),
        &format!("{}{fields}", cone(name, version)),
    );
    write(&project.join("README.md"), "# README\nNot in search!");
    write(&project.join("src/lib.scoop"), "package org.example\n");
    success(local(
        root,
        &["publish", name, "--registry", "local", "--offline"],
    ));
}

#[test]
fn version_selection_search_and_info_use_the_selected_release() {
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let publish_sqlite = |version, fields| publish(root, "sqlite", version, fields);
    publish_sqlite(
        "1.9.0",
        "description='Older'\nsupported-targets=['x86_64-unknown-linux-gnu']",
    );
    publish_sqlite(
        "1.10.0",
        r#"
description="异步数据库"
categories=["database","storage"]
keywords=["SQL", "transactions", "本地存储"]
authors=[{name="开发组",email="dev@example.org"}]
supported-targets=["aarch64-apple-darwin"]
"#,
    );
    publish_sqlite(
        "2.0.0-beta.10",
        "description='Preview'\nlong-description='# Preview'",
    );
    publish_sqlite("2.0.0-beta.2", "description='Early preview'");
    publish(root, "another", "0.9.0", "description='SQLite HTTP Client'");
    let search = |terms: &[&str]| {
        let mut args = vec!["search", "--registry", "local", "--json"];
        args.extend_from_slice(terms);
        json_output(local(root, &args))["packages"].clone()
    };
    let info = |key| json_output(local(root, &["info", key, "--registry", "local", "--json"]));
    assert_eq!(search(&[])[0]["name"], "another");
    assert_eq!(search(&["sQlite"])[0]["name"], "sqlite");
    assert_eq!(search(&["ORG.EXAMPLE:SQLITE"])[0]["version"], "1.10.0");
    assert_eq!(search(&["HTTP client"])[0]["name"], "another");
    assert_eq!(
        search(&["数据库", "transactions", "--category", "Storage"])[0]["name"],
        "sqlite"
    );
    assert_eq!(
        search(&["本地存储", "sql", "database"])[0]["version"],
        "1.10.0"
    );
    assert_eq!(search(&["sql", "missing"]), json!([]));
    assert_eq!(search(&["README"]), json!([]));
    assert_eq!(search(&["--category", "data"]), json!([]));
    assert_eq!(
        search(&["sqlite", "--target", "x86_64-unknown-linux-gnu"])[0]["description"],
        "Older"
    );
    assert_eq!(
        search(&["sqlite", "--target", "aarch64-apple-ios"])[0]["version"],
        "2.0.0-beta.10"
    );
    assert_eq!(
        search(&["数据库", "--target", "aarch64-apple-ios"]),
        json!([])
    );
    assert_eq!(
        search(&["org.example:sqlite:1.9.0"])[0]["description"],
        "Older"
    );
    assert_eq!(
        search(&["org.example:sqlite:1.9.0", "--target", "aarch64-apple-ios"]),
        json!([])
    );
    let details = info("org.example:sqlite");
    assert_eq!(
        details["metadata"]["long-description"],
        "# README\nNot in search!"
    );
    assert_eq!(details["metadata"]["authors"][0]["name"], "开发组");
    assert_eq!(
        details["package"]["supported-targets"],
        json!(["aarch64-apple-darwin"])
    );
    assert_eq!(
        info("org.example:sqlite:2.0.0-beta.10")["metadata"]["long-description"],
        "# Preview"
    );
    let catalog = fs::read_to_string(root.join("registry/packages.json")).unwrap();
    let directory: Value = serde_json::from_str(&catalog).unwrap();
    assert_eq!(directory["packages"][1]["category"], "database");
    assert!(
        !catalog.contains("long-description")
            && !catalog.contains("README")
            && !catalog.contains("dependencies")
    );
    let sparse =
        fs::read_to_string(root.join("registry/packages/org.example/sqlite.json")).unwrap();
    assert!(!sparse.contains("description") && !sparse.contains("keywords"));
    let set = |op: &str, version: &str| {
        success(local(
            root,
            &[
                "registry",
                op,
                "--root",
                "registry",
                &format!("org.example:sqlite:{version}"),
            ],
        ));
    };
    set("yank", "1.10.0");
    assert_eq!(search(&["org.example:sqlite:1.10.0"]), json!([]));
    assert_eq!(info("org.example:sqlite")["package"]["version"], "1.9.0");
    assert_eq!(info("org.example:sqlite:1.10.0")["package"]["yanked"], true);
    for version in ["1.9.0", "2.0.0-beta.10", "2.0.0-beta.2"] {
        set("yank", version);
    }
    assert_eq!(search(&["org.example:sqlite"]), json!([]));
    failure(
        local(root, &["info", "org.example:sqlite", "--registry", "local"]),
        "yanked",
    );
    set("unyank", "1.10.0");
    let text = success(local(
        root,
        &["info", "org.example:sqlite", "--registry", "local"],
    ));
    assert!(
        text.contains("异步数据库") && text.contains("1.9.0 (yanked)") && text.contains("# README")
    );
    assert!(
        success(local(root, &["search", "--registry", "local", "数据库"]))
            .contains("org.example:sqlite:1.10.0")
    );
    assert!(!root.join("Cone.lock").exists() && !root.join("cache/registry-v6").exists());
}

#[test]
fn parallel_publication_and_reindex_use_complete_sparse_membership() {
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    std::thread::scope(|scope| {
        for name in ["client", "server", "tools", "codec"] {
            scope.spawn(move || publish(root, name, "1.0.0", "keywords=['http']"));
        }
    });
    let catalog = root.join("registry/packages.json");
    let initial = fs::read(&catalog).unwrap();
    let entries = serde_json::from_slice::<Value>(&initial).unwrap();
    assert_eq!(entries["packages"].as_array().unwrap().len(), 4);
    write(&catalog, r#"{"schema":1,"packages":[]}"#);
    failure(local(root, &["search", "--registry", "local"]), "reindex");
    success(local(root, &["registry", "reindex", "--root", "registry"]));
    assert_eq!(fs::read(&catalog).unwrap(), initial);
    let fields = "authors={workspace=true}";
    write(
        &root.join("bad/Cone.toml"),
        &format!("{}{fields}", cone("bad", "1.0.0")),
    );
    failure(local(root, &["members", "bad"]), "inherit authors");
}

fn directory(name: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({"schema":1,"search":1,"packages":[{
        "path":format!("packages/example/{name}.json"),"group":"example","name":name,
        "versions":[{"version":"1.0.0","kind":"library","yanked":false,"description":"Some text"}]
    }]}))
    .unwrap()
}

const CATALOG: &str = "/packages.json";

#[test]
fn http_cache_freshness_conditional_updates_isolation_and_project_files() {
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let server = Server::new();
    let other = Server::new();
    let manifest = format!(
        "{}[registry]\ndefault='{}'\n",
        cone("app", "1.0.0"),
        server.url
    );
    write(&root.join("Cone.toml"), &manifest);
    write(&root.join("Cone.lock"), "unrelated lock");
    let search = |args: &[&str]| {
        let mut full = vec!["search", "--json"];
        full.extend_from_slice(args);
        pm(root, root, &full)
    };
    failure(search(&["--offline"]), "not cached");
    assert_eq!(server.total(), 0);
    server.respond(
        CATALOG,
        "200 OK",
        "Cache-Control: public, max-age=3600\r\nETag: \"v1\"\r\n",
        directory("one"),
    );
    assert_eq!(json_output(search(&[]))["index"]["status"], "downloaded");
    assert_eq!(json_output(search(&[]))["index"]["status"], "cached");
    assert_eq!(
        json_output(search(&["--offline"]))["packages"][0]["name"],
        "one"
    );
    assert_eq!(server.total(), 1);
    server.respond(
        CATALOG,
        "304 Not Modified",
        "Cache-Control: max-age=0\r\n",
        vec![],
    );
    assert_eq!(
        json_output(search(&["--refresh"]))["index"]["status"],
        "revalidated"
    );
    assert!(server.last_headers().contains("if-none-match: \"v1\""));
    server.respond(
        CATALOG,
        "304 Not Modified",
        "Cache-Control: max-age=600\r\n",
        vec![],
    );
    assert_eq!(json_output(search(&[]))["index"]["status"], "revalidated");
    assert_eq!(json_output(search(&[]))["index"]["status"], "cached");
    assert_eq!(server.total(), 3);
    let modified = "Sun, 06 Nov 1994 08:49:37 GMT";
    server.respond(
        CATALOG,
        "200 OK",
        &format!("Last-Modified: {modified}\r\nCache-Control: max-age=100\r\nAge: 120\r\n"),
        directory("two"),
    );
    assert_eq!(
        json_output(search(&["--refresh"]))["packages"][0]["name"],
        "two"
    );
    server.respond(
        CATALOG,
        "200 OK",
        "Cache-Control: max-age=600\r\n",
        directory("three"),
    );
    assert_eq!(json_output(search(&[]))["packages"][0]["name"], "three");
    assert!(
        server
            .last_headers()
            .contains(&format!("if-modified-since: {}", modified.to_lowercase()))
    );
    assert!(!server.last_headers().contains("if-none-match"));
    other.set(CATALOG, directory("other"));
    assert_eq!(
        json_output(search(&["--registry", &other.url]))["packages"][0]["name"],
        "other"
    );
    assert_eq!(
        json_output(search(&["--offline"]))["packages"][0]["name"],
        "three"
    );
    let info = |args: &[&str]| {
        let mut full = vec!["info", "example:three", "--json"];
        full.extend_from_slice(args);
        pm(root, root, &full)
    };
    failure(info(&["--offline"]), "not cached");
    let detail = "/metadata/example/three/1.0.0.json";
    let data = json!({"schema":1, "group":"example", "name":"three", "version":"1.0.0",
        "metadata":{"long-description":"README"}});
    server.respond(
        detail,
        "200 OK",
        "Cache-Control: max-age=600\r\n",
        serde_json::to_vec(&data).unwrap(),
    );
    assert_eq!(
        json_output(info(&[]))["metadata"]["long-description"],
        "README"
    );
    assert_eq!(
        json_output(info(&["--offline"]))["detail"]["status"],
        "offline"
    );
    assert_eq!(server.count(CATALOG), 5);
    assert_eq!(server.count(detail), 1);
    assert_eq!(server.total(), 6);
    assert_eq!(
        fs::read_to_string(root.join("Cone.toml")).unwrap(),
        manifest
    );
    assert_eq!(
        fs::read_to_string(root.join("Cone.lock")).unwrap(),
        "unrelated lock"
    );
    assert!(!root.join("target").exists());
}

#[test]
fn failed_refresh_never_replaces_a_snapshot_or_advances_its_expiry() {
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let server = Server::new();
    let url = server.url.clone();
    let search = |args: &[&str]| {
        let mut full = vec!["search", "--registry", &url, "--json"];
        full.extend_from_slice(args);
        pm(root, root, &full)
    };
    let unavailable = || server.respond(CATALOG, "503 Unavailable", "", vec![]);
    let set = |policy: &str, age: u32| {
        server.respond(
            CATALOG,
            "200 OK",
            &format!("Cache-Control: {policy}\r\nAge: {age}\r\n"),
            directory("valid"),
        )
    };
    unavailable();
    failure(search(&[]), "cannot update");
    set("max-age=0, stale-if-error=3600", 0);
    success(search(&[]));
    unavailable();
    let fallback = search(&[]);
    assert!(String::from_utf8_lossy(&fallback.stderr).contains("warning"));
    assert_eq!(
        json_output(fallback)["index"],
        json!({"status":"fallback","stale":true})
    );
    server.set(CATALOG, b"{broken".to_vec());
    failure(search(&[]), "invalid discovery data");
    server.set(
        CATALOG,
        br#"{"schema":1,"search":1,"packages":[{"name":"partial"}]}"#.to_vec(),
    );
    failure(search(&[]), "invalid discovery data");
    assert_eq!(
        json_output(search(&["--offline"]))["packages"][0]["name"],
        "valid"
    );
    for policy in [
        "no-cache, max-age=3600",
        "must-revalidate, max-age=1",
        "max-age=0, stale-if-error=1",
    ] {
        set(policy, 120);
        success(search(&[]));
        unavailable();
        failure(search(&[]), "cannot update");
        assert_eq!(json_output(search(&["--offline"]))["index"]["stale"], true);
    }
    set("no-store, max-age=3600", 0);
    success(search(&[]));
    failure(search(&["--offline"]), "not cached");
    set("max-age=0", 0);
    success(search(&[]));
    drop(server);
    assert_eq!(json_output(search(&[]))["index"]["status"], "fallback");
}

#[test]
fn concurrent_first_search_and_revalidation_follow_header_changes() {
    use std::time::{Duration, SystemTime};
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let server = Server::new();
    let search = |more: &[&str]| {
        let mut args = vec!["search", "--registry", &server.url, "--json"];
        args.extend_from_slice(more);
        pm(root, root, &args)
    };
    let expires = httpdate::fmt_http_date(SystemTime::now() + Duration::from_secs(3600));
    server.respond(
        CATALOG,
        "200 OK",
        &format!("Expires: {expires}\r\nETag: \"one\"\r\n"),
        directory("first"),
    );
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| assert_eq!(json_output(search(&[]))["packages"][0]["name"], "first"));
        }
    });
    assert_eq!(server.total(), 1);
    server.respond(
        CATALOG,
        "304 Not Modified",
        "Cache-Control: no-cache\r\n",
        Vec::new(),
    );
    assert_eq!(
        json_output(search(&["--refresh"]))["index"]["status"],
        "revalidated"
    );
    server.respond(
        CATALOG,
        "304 Not Modified",
        "Cache-Control: no-store\r\n",
        Vec::new(),
    );
    assert_eq!(json_output(search(&[]))["packages"][0]["name"], "first");
    assert!(server.last_headers().contains("if-none-match: \"one\""));
    failure(search(&["--offline"]), "not cached");
    failure(search(&["--offline", "--refresh"]), "cannot be used with");
    assert_eq!(server.total(), 3);
}
