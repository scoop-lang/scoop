#[cfg(target_os = "linux")]
use super::compile_and_run_configuration;
use super::{compile_and_run_with_flags, workspace_root};

// Harmony uses ELF TLS; Darwin retires C TLS before pthread key destructors.
#[cfg(target_os = "linux")]
#[test]
fn persistent_foreign_attachments_survive_callbacks_gc_and_thread_exit() {
    let workspace = workspace_root();
    let attachment = workspace.join("sysroot/src/scoop.window/native/hmos/thread_attachment.c");
    let output = compile_and_run_configuration(
        &workspace,
        "foreign_attachment_lifetime_test",
        "runtime/tests/foreign_attachment_lifetime_test.c",
        true,
        false,
        &[
            "-O2",
            attachment
                .to_str()
                .expect("native test source path is UTF-8"),
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        b"persistent foreign attachments survive callbacks and GC and detach on thread exit\n"
    );
}

#[test]
fn explicit_full_requests_wait_past_minor_and_incremental_collection() {
    for optimization in ["-O0", "-O2"] {
        let output = compile_and_run_with_flags(
            &workspace_root(),
            "explicit_full_test",
            "runtime/tests/explicit_full_test.c",
            true,
            &["-DSCOOP_THREAD_TESTING", optimization],
        );
        assert!(
            output.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            output.stdout,
            b"explicit full requests wait past joined minors and mark slices and coalesce fulls\n"
        );
    }
}

#[test]
fn parked_threads_acknowledge_each_epoch_once_and_preserve_moving_roots() {
    for optimization in ["-O0", "-O2"] {
        let output = compile_and_run_with_flags(
            &workspace_root(),
            "parked_epoch_test",
            "runtime/tests/parked_epoch_test.c",
            true,
            &["-DSCOOP_THREAD_TESTING", optimization],
        );
        assert!(
            output.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            output.stdout,
            b"parked epochs, unrelated wakes, attachment and moving roots passed\n"
        );
    }
}

#[test]
fn native_safe_returns_and_silent_publication_preserve_moving_roots() {
    for flags in [
        vec!["-DSCOOP_THREAD_TESTING", "-O0"],
        vec!["-DSCOOP_THREAD_TESTING", "-O2"],
        vec!["-DSCOOP_THREAD_TESTING", "-DTEST_MINOR_GC", "-O0"],
        vec!["-DSCOOP_THREAD_TESTING", "-DTEST_MINOR_GC", "-O2"],
    ] {
        let output = compile_and_run_with_flags(
            &workspace_root(),
            "native_safe_handshake_test",
            "runtime/tests/native_safe_handshake_test.c",
            true,
            &flags,
        );
        assert!(
            output.status.success(),
            "{flags:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            output.stdout,
            b"native-safe return, publication and moving-root interleavings passed\n"
        );
    }
}
