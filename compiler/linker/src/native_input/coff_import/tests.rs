use super::*;
use object::read::archive::ArchiveFile;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Command;

#[test]
fn windows_import_library_filename_does_not_replace_the_runtime_dll_name() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let clang = PathBuf::from(
        std::env::var_os("SCOOP_TEST_CLANG")
            .expect("SCOOP_TEST_CLANG is required for Windows import validation"),
    );
    let source = root.join("provider.c");
    let object = root.join("provider.obj");
    let dll = root.join("actual-runtime.dll");
    let library = root.join("different-link-input.lib");
    std::fs::write(
        &source,
        "__declspec(dllexport) int native_answer(void) { return 42; }\n",
    )
    .unwrap();
    checked(
        Command::new(&clang)
            .args([
                "--target=x86_64-pc-windows-msvc",
                "-c",
                "-Wall",
                "-Wextra",
                "-Werror",
            ])
            .arg(&source)
            .arg("-o")
            .arg(&object),
    );
    checked(
        Command::new(clang.with_file_name("lld-link.exe"))
            .args(["/dll", "/noentry", "/nodefaultlib", "/machine:x64"])
            .arg(format!("/out:{}", dll.display()))
            .arg(format!("/implib:{}", library.display()))
            .arg(&object),
    );
    let target = scoop_target_data::layout(scoop_target_data::WINDOWS_X86_64_MSVC_UCRT).unwrap();
    let bytes = std::fs::read(&library).unwrap();
    let archive = ArchiveFile::parse(bytes.as_slice()).unwrap();
    let mut found = false;
    for member in archive.members() {
        let member = member.unwrap();
        let payload = member.data(bytes.as_slice()).unwrap();
        if object::FileKind::parse(payload).ok() != Some(object::FileKind::CoffImport) {
            continue;
        }
        let import = CoffImport::read(payload, target).unwrap();
        if import.symbol == "native_answer" {
            assert_eq!(import.dll, "actual-runtime.dll");
            assert!(import.definition("native_answer").is_some());
            assert!(import.definition("__imp_native_answer").is_some());
            found = true;
        }
    }
    assert!(found, "the real import library contains native_answer");

    let path: Vec<u16> = dll
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let module = LoadLibraryW(path.as_ptr());
        assert!(!module.is_null(), "the native Windows loader opens the DLL");
        let address = GetProcAddress(module, c"native_answer".as_ptr());
        assert!(!address.is_null());
        let answer: unsafe extern "C" fn() -> i32 = std::mem::transmute(address);
        assert_eq!(answer(), 42);
        assert_ne!(FreeLibrary(module), 0);
    }
}

fn checked(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}
