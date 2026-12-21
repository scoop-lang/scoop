use super::*;
use scoop_linker::OutputLocation;

#[test]
fn changed_link_plan_replaces_published_output_and_unchanged_result_keeps_mtime() {
    let directory = tempfile::tempdir().unwrap();
    let previous = directory.path().join("previous-library");
    let current = directory.path().join("current-library");
    let native = directory.path().join("native-input");
    let published = directory.path().join("published-library");
    std::fs::write(&previous, "hidden entry").unwrap();
    std::fs::write(&current, "exported entry").unwrap();
    std::fs::write(&native, "unchanged SDK input").unwrap();
    let request = scoop_wire::sha256(b"same source graph and explicit options");
    let inputs = [NativeInputMetadata::read(&native).unwrap()];
    let plan =
        |text: &[u8]| ResolvedLinkPlanFingerprint::from_array(*scoop_wire::sha256(text).as_array());
    let before = publication_key(request, &inputs, plan(b"previous link options")).unwrap();
    let after = publication_key(request, &inputs, plan(b"updated link options")).unwrap();
    let output = OutputLocation::new(&published).unwrap();
    output.publish(&previous, Some(&before)).unwrap();
    output.publish(&current, Some(&after)).unwrap();
    assert_eq!(
        std::fs::read_to_string(&published).unwrap(),
        "exported entry"
    );

    let modified = std::fs::metadata(&published).unwrap().modified().unwrap();
    output.publish(&current, Some(&after)).unwrap();
    assert_eq!(
        std::fs::metadata(&published).unwrap().modified().unwrap(),
        modified
    );
}

#[cfg(windows)]
#[test]
fn long_final_result_records_publish_reuse_and_replace() {
    let directory = tempfile::tempdir().unwrap();
    let parent = directory
        .path()
        .join("native-app-result-".repeat(7))
        .join("native-app-result-".repeat(7));
    std::fs::create_dir_all(&parent).unwrap();
    let path = parent.join("result.json");
    assert!(path.as_os_str().len() > 260);
    assert!(!path.to_string_lossy().starts_with(r"\\?\"));
    let output = parent.join("libscoop_app.so");
    let debug = parent.join("libscoop_app.so.debug");
    std::fs::write(&output, "linked program").unwrap();
    std::fs::write(&debug, "debug file").unwrap();
    for result_key in [[1; 32], [2; 32]] {
        let executable = Executable {
            layout: scoop_linker::OutputLayout::File,
            path: output.clone(),
            runtime_index: Some(parent.join("runtime-index.json")),
            debug_file: Some(scoop_linker::DebugFile {
                kind: scoop_toolchain::DebugFileKind::Elf,
                path: debug.clone(),
            }),
            import_library: None,
            shared_files: Vec::new(),
            fingerprint: ResolvedLinkPlanFingerprint::from_array(result_key),
            result_key,
            native_outputs: Vec::new(),
        };
        record::save(&path, &executable, Vec::new()).unwrap();
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        let reused = record::load(&path).unwrap().unwrap();
        assert_eq!(reused.result_key, result_key);
        assert_eq!(reused.path, output);
        assert_eq!(reused.debug_file.unwrap().path, debug);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            modified
        );
    }
}
