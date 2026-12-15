use super::*;
use scoop_identity::ConeCoordinate;
use scoop_slib::{ConeKind, ConeRecord, ConeSourceForm};
use scoop_wire::sha256;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn key(seed: &[u8]) -> ConeCompileCacheKeyV1 {
    ConeCompileCacheKeyV1::from_digest(sha256(seed))
}

fn fixture() -> (Vec<u8>, CompileBuildRecordV1) {
    fixture_named("build-record")
}

fn fixture_named(name: &str) -> (Vec<u8>, CompileBuildRecordV1) {
    let archive = crate::test_artifacts::manifest_archive(
        scoop_target_data::DARWIN_AARCH64_LLVM_22_1,
        scoop_slib::ArtifactCapabilityProfile::CROSS_CONE_GENERIC,
        ConeRecord::new(
            ConeCoordinate::reserved_core(),
            ConeKind::Library,
            ConeSourceForm::Manifest,
        )
        .unwrap(),
        name,
        Vec::new(),
    );
    let summary = scoop_slib::read_artifact_manifest_summary(
        archive.as_bytes(),
        scoop_target_data::DARWIN_AARCH64_LLVM_22_1,
    )
    .unwrap();
    (
        archive.as_bytes().to_vec(),
        CompileBuildRecordV1 {
            summary,
            warnings: Vec::new(),
            used_generators: Vec::new(),
            compiler_inputs: Vec::new(),
            profile_use: None,
        },
    )
}

fn store(root: &Path) -> CompileCacheStoreV1 {
    CompileCacheStoreV1::new(&ArtifactCacheRoot::new(root.join("cache")).unwrap())
}

#[test]
fn published_result_is_reused_and_missing_output_requires_update() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(temp.path());
    let lock = store.acquire_exclusive(key(b"reuse")).unwrap();
    let (bytes, record) = fixture();
    let output = temp.path().join("output.slib");
    assert!(matches!(lock.lookup().unwrap(), CompileCacheLookupV1::Miss));
    std::fs::write(&output, &bytes).unwrap();
    let result = lock.publish(&output, record.clone()).unwrap();
    let CompileCacheLookupV1::Hit(reused) = lock.lookup().unwrap() else {
        panic!("published result missing")
    };
    assert_eq!(reused.artifact, result.artifact);
    assert_eq!(reused.record, record);
    std::fs::remove_file(&result.artifact).unwrap();
    assert!(matches!(lock.lookup().unwrap(), CompileCacheLookupV1::Miss));
    std::fs::write(&output, &bytes).unwrap();
    let rebuilt = lock.publish(&output, record).unwrap();
    assert_eq!(std::fs::read(rebuilt.artifact).unwrap(), bytes);
}

#[cfg(windows)]
#[test]
fn long_cache_paths_publish_reuse_and_replace_records() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp
        .path()
        .join("long-cache-directory-".repeat(4))
        .join("long-cache-directory-".repeat(4));
    let store = store(&root);
    let lock = store.acquire_exclusive(key(b"long-path")).unwrap();
    let path = store.entry_path(key(b"long-path")).join(RECORD_FILE);
    assert!(path.as_os_str().len() > 260);
    assert!(!path.to_string_lossy().starts_with(r"\\?\"));
    let output = temp.path().join("output.slib");
    for name in ["first", "replacement"] {
        let (bytes, record) = fixture_named(name);
        std::fs::write(&output, &bytes).unwrap();
        let result = lock.publish(&output, record.clone()).unwrap();
        let CompileCacheLookupV1::Hit(reused) = lock.lookup().unwrap() else {
            panic!("published long-path result missing")
        };
        assert_eq!(reused.record, record);
        assert_eq!(reused.artifact, result.artifact);
        assert_eq!(std::fs::read(&result.artifact).unwrap(), bytes);
    }
}

#[test]
fn failed_output_publication_does_not_publish_a_build_record() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(temp.path());
    let lock = store.acquire_exclusive(key(b"failed-output")).unwrap();
    let (_, record) = fixture();
    assert!(
        lock.publish(&temp.path().join("absent.slib"), record)
            .is_err()
    );
    assert!(matches!(lock.lookup().unwrap(), CompileCacheLookupV1::Miss));
}

#[test]
fn changed_result_keeps_the_previous_consumers_artifact_path() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(temp.path());
    let lock = store.acquire_exclusive(key(b"generator-update")).unwrap();
    let output = temp.path().join("candidate.slib");
    let (first, first_record) = fixture_named("first-generator-result");
    std::fs::write(&output, &first).unwrap();
    let first_entry = lock.publish(&output, first_record).unwrap();
    let (second, second_record) = fixture_named("changed-generator-result");
    std::fs::write(&output, &second).unwrap();
    let second_entry = lock.publish(&output, second_record).unwrap();
    assert_ne!(first_entry.artifact, second_entry.artifact);
    assert_ne!(first_entry.dumps_path(), second_entry.dumps_path());
    assert_eq!(std::fs::read(first_entry.artifact).unwrap(), first);
    assert_eq!(std::fs::read(&second_entry.artifact).unwrap(), second);
    let CompileCacheLookupV1::Hit(current) = lock.lookup().unwrap() else {
        panic!("published result")
    };
    assert_eq!(current.artifact, second_entry.artifact);
}

#[test]
fn concurrent_builds_produce_one_result_under_the_key_lock() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(temp.path());
    let (bytes, record) = fixture();
    let produced = Arc::new(AtomicUsize::new(0));
    std::thread::scope(|scope| {
        let handles = (0..4)
            .map(|index| {
                let store = &store;
                let bytes = &bytes;
                let record = record.clone();
                let produced = Arc::clone(&produced);
                let output = temp.path().join(format!("candidate-{index}.slib"));
                scope.spawn(move || {
                    let lock = store.acquire_exclusive(key(b"concurrent")).unwrap();
                    if let CompileCacheLookupV1::Hit(entry) = lock.lookup().unwrap() {
                        return entry.artifact;
                    }
                    produced.fetch_add(1, Ordering::SeqCst);
                    std::fs::write(&output, bytes).unwrap();
                    lock.publish(&output, record).unwrap().artifact
                })
            })
            .collect::<Vec<_>>();
        let paths = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>();
        assert!(paths.windows(2).all(|pair| pair[0] == pair[1]));
    });
    assert_eq!(produced.load(Ordering::SeqCst), 1);
}

#[test]
fn profiling_mapping_is_a_required_cached_output() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(temp.path());
    let lock = store.acquire_exclusive(key(b"profiling-output")).unwrap();
    let (bytes, mut record) = fixture();
    record.summary = record
        .summary
        .with_instrumentation(scoop_profile::Instrumentation::Generate);
    let output = temp.path().join("output.slib");
    let mapping = scoop_toolchain::profile_map_path(&output);
    std::fs::write(&output, bytes).unwrap();
    std::fs::write(&mapping, b"{}").unwrap();
    let result = lock.publish(&output, record).unwrap();
    let published_map = scoop_toolchain::profile_map_path(&result.artifact);
    assert!(published_map.is_file());
    assert!(matches!(
        lock.lookup().unwrap(),
        CompileCacheLookupV1::Hit(_)
    ));
    std::fs::remove_file(published_map).unwrap();
    assert!(matches!(lock.lookup().unwrap(), CompileCacheLookupV1::Miss));
}

#[cfg(unix)]
#[test]
fn inherited_descriptors_do_not_extend_compile_cache_locks() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(temp.path());
    let key = key(b"concurrent-spawn");

    // Like a child between fork and exec, keep the open file description alive.
    let reader = store.acquire_shared(key).unwrap();
    let _inherited_reader = reader.0.file.try_clone().unwrap();
    drop(reader);
    let writer = store
        .exclusive_available(key, false)
        .unwrap()
        .expect("a completed lookup must not defer compilation");

    let _inherited_writer = writer.0.file.try_clone().unwrap();
    drop(writer);
    assert!(store.shared_available(key, false).unwrap().is_some());
}

#[test]
fn shared_hits_and_competing_writers_recheck_the_locked_key() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(temp.path());
    let key = key(b"recheck");
    let reader = store.acquire_shared(key).unwrap();
    assert!(matches!(
        reader.lookup().unwrap(),
        CompileCacheLookupV1::Miss
    ));
    assert!(store.exclusive_available(key, false).unwrap().is_none());
    drop(reader);
    let writer = store.exclusive_available(key, false).unwrap().unwrap();
    assert!(store.shared_available(key, false).unwrap().is_none());
    let (bytes, record) = fixture();
    let output = temp.path().join("result.slib");
    std::fs::write(&output, bytes).unwrap();
    let result = writer.publish(&output, record).unwrap();
    drop(writer);
    let next = store.acquire_exclusive(key).unwrap();
    let CompileCacheLookupV1::Hit(entry) = next.lookup().unwrap() else {
        panic!("the competing writer must observe publication")
    };
    assert_eq!(entry.artifact, result.artifact);
    drop(next);
    let reader = store.acquire_shared(key).unwrap();
    assert!(matches!(
        reader.lookup().unwrap(),
        CompileCacheLookupV1::Hit(_)
    ));
}
