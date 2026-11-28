use super::*;
use object::{Object, ObjectSymbol};
use scoop_process::CommandExt;

#[test]
fn long_link_archive_cache_publishes_and_reuses_real_objects() {
    let directory = tempfile::tempdir().unwrap();
    let cache = directory
        .path()
        .join("native app 缓存 cache-".repeat(7))
        .join("native app 缓存 cache-".repeat(7));
    assert!(cache.as_os_str().len() > 260);
    assert!(!cache.to_string_lossy().starts_with(r"\\?\"));
    let source = directory.path().join("entry.c");
    let object = directory.path().join("entry.o");
    std::fs::write(&source, "int scoop_app_init(void) { return 0; }\n").unwrap();
    let clang = std::env::var_os("SCOOP_TEST_CLANG").unwrap_or_else(|| "clang".into());
    let output = std::process::Command::new(&clang)
        .args(["-target", "aarch64-unknown-linux-ohos", "-c"])
        .arg(&source)
        .arg("-o")
        .arg(&object)
        .scoop_output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = std::fs::read(&object).unwrap();
    let target = scoop_target_data::HMOS_AARCH64;
    let first = build(target, Some(&bytes), &[], &cache).unwrap();
    assert_eq!(first.len(), 1);
    let archive = std::fs::read(&first[0]).unwrap();
    let parsed = object::read::archive::ArchiveFile::parse(archive.as_slice()).unwrap();
    let members = parsed.members().map(Result::unwrap).collect::<Vec<_>>();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].data(archive.as_slice()).unwrap(), bytes);
    let modified = std::fs::metadata(&first[0]).unwrap().modified().unwrap();
    let second = build(target, Some(&bytes), &[], &cache).unwrap();
    assert_eq!(std::fs::canonicalize(&second[0]).unwrap(), first[0]);
    assert_eq!(
        std::fs::metadata(&second[0]).unwrap().modified().unwrap(),
        modified
    );

    super::super::response::write_paths(directory.path(), &first).unwrap();
    let library = directory.path().join("libscoop_app.so");
    let linker =
        PathBuf::from(clang).with_file_name(scoop_toolchain::host_executable_name("ld.lld"));
    let output = std::process::Command::new(linker)
        .current_dir(directory.path())
        .args([
            "-shared",
            "--whole-archive",
            "@objects.rsp",
            "--no-whole-archive",
            "-o",
        ])
        .arg(&library)
        .scoop_output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = std::fs::read(library).unwrap();
    let linked = object::File::parse(bytes.as_slice()).unwrap();
    assert_eq!(linked.architecture(), object::Architecture::Aarch64);
    assert!(
        linked
            .dynamic_symbols()
            .any(|symbol| symbol.name().unwrap() == "scoop_app_init")
    );
}
