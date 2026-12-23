use super::*;

#[cfg(target_os = "macos")]
mod resolution;

#[test]
fn package_selection_observes_files_but_ignores_build_state() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir_all(root.join("nested")).unwrap();
    std::fs::create_dir_all(root.join(".build")).unwrap();
    std::fs::write(root.join("nested/Main.swift"), "first").unwrap();
    #[cfg(unix)]
    let directory_times = [root.to_path_buf(), root.join("nested")].map(|path| {
        let directory = std::fs::File::open(path).unwrap();
        let modified = directory.metadata().unwrap().modified().unwrap();
        (directory, modified)
    });
    let selected = inputs::Selection::read(
        root.to_path_buf(),
        inputs::Rule::Package {
            cache: root.join("cache"),
        },
    )
    .unwrap();
    std::fs::write(root.join(".build/generated.swift"), "ignored").unwrap();
    std::fs::create_dir_all(root.join("cache")).unwrap();
    std::fs::write(root.join("cache/record.json"), "ignored").unwrap();
    assert!(selected.is_current().unwrap());
    std::fs::create_dir_all(root.join("nested/deeper")).unwrap();
    assert!(selected.is_current().unwrap());
    std::fs::write(root.join("nested/deeper/config.txt"), "selected").unwrap();
    // Directory timestamps can coincide when several entries change in one clock tick.
    #[cfg(unix)]
    for (directory, modified) in directory_times {
        directory.set_modified(modified).unwrap();
    }
    assert!(!selected.is_current().unwrap());
}

#[cfg(target_os = "macos")]
#[test]
fn swift_product_cache_preserves_link_results_for_resource_changes() {
    let temp = tempfile::tempdir().unwrap();
    let package = temp.path().join("package");
    let root = package.as_path();
    let support = temp.path().join("support");
    std::fs::create_dir_all(support.join("Sources/Support")).unwrap();
    std::fs::create_dir_all(support.join("Sources/CHelper/include")).unwrap();
    std::fs::write(
        support.join("Package.swift"),
        r#"// swift-tools-version: 6.3
import PackageDescription
let package = Package(name: "Support", products: [.library(name: "Support", targets: ["Support"])],
    targets: [.target(name: "Support", dependencies: ["CHelper"]), .target(name: "CHelper")])
"#,
    )
    .unwrap();
    std::fs::write(
        support.join("Sources/Support/Support.swift"),
        "import CHelper\npublic func support() -> Int32 { helper() }\n",
    )
    .unwrap();
    std::fs::write(
        support.join("Sources/CHelper/helper.c"),
        "#include <CHelper.h>\nint helper(void) { return EXTRA; }\n",
    )
    .unwrap();
    let header = support.join("Sources/CHelper/include/CHelper.h");
    std::fs::write(&header, "#define EXTRA 1\nint helper(void);\n").unwrap();
    std::fs::create_dir_all(root.join("Sources/Probe/Resources")).unwrap();
    std::fs::write(
        root.join("Package.swift"),
        r#"// swift-tools-version: 6.3
import PackageDescription
let package = Package(name: "Probe", platforms: [.macOS(.v14)],
    products: [.library(name: "Probe", type: .static, targets: ["Probe"])],
    traits: [.default(enabledTraits: ["UseZ"]), .trait(name: "UseZ"), .trait(name: "Disabled")],
    dependencies: [.package(path: "../support")],
    targets: [.target(name: "Probe", dependencies: [.product(name: "Support", package: "support")], resources: [.process("Resources")],
        linkerSettings: [.linkedLibrary("z", .when(configuration: .release, traits: ["UseZ", "Disabled"])),
            .linkedLibrary("DisabledLibrary", .when(traits: ["Disabled"])), .linkedFramework("Foundation")])])
"#,
    )
    .unwrap();
    std::fs::write(
        root.join("Sources/Probe/Probe.swift"),
        r#"import Foundation
import Support
@c(swift_probe)
public func probe(_ value: Int32) -> Int32 { Int32(String(value).utf8.count) + support() }
public func resource() -> URL { Bundle.module.bundleURL }
"#,
    )
    .unwrap();
    let resource = root.join("Sources/Probe/Resources/value.txt");
    std::fs::write(&resource, "first").unwrap();
    let target = crate::ResolvedTargetProfile::resolve_host().unwrap();
    let manifest = |framework: bool| {
        crate::parse_cone_manifest(&format!(
        "schema = 1\n[cone]\ngroup = 'swift.test'\nname = 'client'\nversion = '0.1.0'\nkind = 'library'\n[[native.swift]]\npackage = '.'\nproduct = 'Probe'\nlinkage = 'static'\ninputs = ['../support']\n{}",
        if framework { "format = 'framework'\nbundle_id = 'dev.scoop.probe'\n" } else { "" })).unwrap()
    };
    let request = |framework: bool| {
        let manifest = manifest(framework);
        let recipe = manifest
            .semantic()
            .native()
            .swift_libraries(target.id())
            .next()
            .unwrap();
        SwiftBuildRequest::new(
            root,
            recipe,
            target.child_request().unwrap(),
            OptimizationMode::Release,
            SwiftBuildOptions {
                locked: true,
                ..Default::default()
            },
            false,
            &temp.path().join("swift-cache"),
        )
        .unwrap()
    };
    let build = |request: &SwiftBuildRequest| match request.prepare(true).unwrap() {
        PreparedSwiftBuild::Pending(work) => {
            work.build(&target, NonZeroUsize::new(2).unwrap()).unwrap()
        }
        PreparedSwiftBuild::Complete(product) => *product,
        PreparedSwiftBuild::WaitingForLock => panic!("blocking preparation cannot wait"),
    };
    let request = request(false);
    let first = build(&request);
    let mut offline = request.clone();
    offline.options.offline = true;
    assert!(matches!(
        offline.prepare(false).unwrap(),
        PreparedSwiftBuild::Complete(_)
    ));
    let companion = temp.path().join("client.native");
    let publish = |product: &SwiftProduct| {
        crate::native_output::publish_native_outputs(
            vec![product.output.clone()],
            &Default::default(),
            &companion,
            &temp.path().join("publication-cache"),
        )
        .unwrap()
        .remove(0)
    };
    let published = publish(&first);
    let deploy = |product: &SwiftProduct| {
        crate::native_output::deploy_native_resources(
            std::slice::from_ref(&product.output),
            &temp.path().join("program/run"),
            &temp.path().join("publication-cache"),
        )
        .unwrap()
        .remove(0)
    };
    let deployed = deploy(&first);
    let resource_mtime = deployed.resources[0]
        .metadata()
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(
        deployed.resources[0].parent(),
        Some(temp.path().join("program").as_path())
    );
    assert_eq!(
        deploy(&first).resources[0]
            .metadata()
            .unwrap()
            .modified()
            .unwrap(),
        resource_mtime
    );
    let published_mtime = published.binary.metadata().unwrap().modified().unwrap();
    let description = std::fs::read_to_string(companion.join("native-outputs.json")).unwrap();
    let descriptor: crate::native_output::NativeOutputsDescriptor =
        serde_json::from_str(&description).unwrap();
    for mut output in descriptor.outputs {
        output
            .map_paths(|path| {
                assert!(
                    path.is_relative(),
                    "published path is absolute: {}",
                    path.display()
                );
                Ok(path.to_path_buf())
            })
            .unwrap();
    }
    assert!(!description.contains("producer_key"));
    assert_eq!(
        crate::native_output::read_native_outputs(&companion)
            .unwrap()
            .unwrap()[0]
            .binary,
        published.binary
    );
    std::fs::write(companion.join("user-note.txt"), "keep this file").unwrap();
    let hit = publish(&first);
    assert_eq!(
        hit.binary.metadata().unwrap().modified().unwrap(),
        published_mtime
    );
    assert!(first.output.binary.is_file());
    assert_eq!(first.output.resources.len(), 1);
    assert!(matches!(
        request.prepare(false).unwrap(),
        PreparedSwiftBuild::Complete(_)
    ));
    std::fs::write(&resource, "changed resource only").unwrap();
    let PreparedSwiftBuild::Pending(work) = offline.prepare(false).unwrap() else {
        panic!("changed input must invalidate");
    };
    assert!(
        work.build(&target, NonZeroUsize::new(2).unwrap())
            .unwrap_err()
            .to_string()
            .contains("no offline build mode")
    );
    let updated = build(&request);
    assert_eq!(first.link_key, updated.link_key);
    assert_eq!(first.output.binary, updated.output.binary);
    assert_ne!(first.deployment_key, updated.deployment_key);
    let resource_publication = publish(&updated);
    let deployed_updated = deploy(&updated);
    assert_eq!(deployed_updated.resources, deployed.resources);
    assert_ne!(
        deployed_updated.resources[0]
            .metadata()
            .unwrap()
            .modified()
            .unwrap(),
        resource_mtime
    );
    assert_eq!(
        resource_publication
            .binary
            .metadata()
            .unwrap()
            .modified()
            .unwrap(),
        published_mtime
    );
    let framework_manifest = manifest(true);
    let framework_request = SwiftBuildRequest::new(
        root,
        framework_manifest
            .semantic()
            .native()
            .swift_libraries(target.id())
            .next()
            .unwrap(),
        target.child_request().unwrap(),
        OptimizationMode::Release,
        SwiftBuildOptions {
            locked: true,
            ..Default::default()
        },
        false,
        &temp.path().join("swift-cache"),
    )
    .unwrap();
    let framework = build(&framework_request);
    assert!(
        framework
            .output
            .library
            .join("Resources/Info.plist")
            .is_file()
    );
    assert!(
        framework
            .output
            .library
            .join("Modules/Probe.swiftmodule")
            .is_dir()
    );
    assert!(matches!(
        framework_request.prepare(false).unwrap(),
        PreparedSwiftBuild::Complete(_)
    ));
    let published_framework = publish(&framework);
    assert!(!published.binary.exists());
    assert!(companion.join("user-note.txt").is_file());
    let framework_mtime = published_framework
        .binary
        .metadata()
        .unwrap()
        .modified()
        .unwrap();
    std::fs::write(&resource, "second resource change").unwrap();
    let updated_framework = build(&framework_request);
    assert_eq!(framework.output.binary, updated_framework.output.binary);
    assert_ne!(
        framework.output.resources,
        updated_framework.output.resources
    );
    let published_framework = publish(&updated_framework);
    assert_eq!(
        published_framework
            .binary
            .metadata()
            .unwrap()
            .modified()
            .unwrap(),
        framework_mtime
    );
    std::fs::write(header, "#define EXTRA 2026\nint helper(void);\n").unwrap();
    let header_changed = build(&request);
    assert_ne!(header_changed.link_key, updated.link_key);
    // An actual selected-file change invalidates production even if its inactive
    // branch would not change emitted code. There is no Swift semantic comparer.
    std::fs::write(
        root.join("Sources/Probe/New.swift"),
        "public let another = 42\n",
    )
    .unwrap();
    let PreparedSwiftBuild::Pending(pending) = request.prepare(false).unwrap() else {
        panic!("new source must invalidate");
    };
    assert!(matches!(
        request.prepare(false).unwrap(),
        PreparedSwiftBuild::WaitingForLock
    ));
    let changed = pending
        .build(&target, NonZeroUsize::new(2).unwrap())
        .unwrap();
    assert_ne!(changed.link_key, first.link_key);
    std::fs::write(root.join("Sources/Probe/New.swift"), "this is not Swift\n").unwrap();
    let PreparedSwiftBuild::Pending(pending) = request.prepare(false).unwrap() else {
        panic!("changed source must invalidate");
    };
    assert!(
        pending
            .build(&target, NonZeroUsize::new(2).unwrap())
            .is_err()
    );
    assert!(matches!(
        request.prepare(false).unwrap(),
        PreparedSwiftBuild::Pending(_)
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn deployment_changes_the_swift_build_key_before_tool_discovery() {
    let temp = tempfile::tempdir().unwrap();
    let manifest = crate::parse_cone_manifest(
        "schema = 1\n[cone]\ngroup = 'swift.test'\nname = 'client'\nversion = '0.1.0'\nkind = 'library'\n[[native.swift]]\npackage = '.'\nproduct = 'Probe'\nlinkage = 'static'",
    ).unwrap();
    for triple in [
        "aarch64-apple-darwin",
        "aarch64-apple-ios",
        "aarch64-apple-ios-sim",
    ] {
        let target = scoop_target_data::named_target(triple).unwrap();
        let library = manifest
            .semantic()
            .native()
            .swift_libraries(target.selection.target().id())
            .next()
            .unwrap();
        let key = |minor| {
            let version = scoop_lir::DarwinPackedVersionV1::from_components(26, minor, 0).unwrap();
            let request = TargetSelectionRequestV1::new(triple.into())
                .unwrap()
                .with_apple_minimum_os(Some(version));
            SwiftBuildRequest::new(
                temp.path(),
                library,
                request,
                OptimizationMode::Release,
                SwiftBuildOptions::default(),
                false,
                &temp.path().join("cache"),
            )
            .unwrap()
            .key()
        };
        assert_ne!(key(0), key(1), "{triple}");
    }
}
