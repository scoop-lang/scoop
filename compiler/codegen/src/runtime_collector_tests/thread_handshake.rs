use super::{compile_and_run_configuration, compile_and_run_with_flags, workspace_root};

#[test]
fn callback_leases_keep_moving_captures_alive_through_release_and_shutdown() {
    for optimization in ["-O0", "-O2"] {
        let output = compile_and_run_with_flags(
            &workspace_root(),
            "callback_registry_test",
            "runtime/tests/callback_registry_test.c",
            true,
            &["-DSCOOP_THREAD_TESTING", optimization],
        );
        assert!(
            output.status.success(),
            "{optimization}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let errors = String::from_utf8_lossy(&output.stderr);
        for diagnostic in [
            "invalid or stale callback cookie",
            "callback signature descriptor mismatch",
            "one-shot callback invoked more than once",
            "callback invocation after shutdown began",
            "invalid managed callback exit transition",
        ] {
            assert!(errors.contains(diagnostic), "{optimization}: {errors}");
        }
    }
}

#[test]
fn persistent_foreign_attachments_survive_callbacks_gc_and_thread_exit() {
    let output = compile_and_run_configuration(
        &workspace_root(),
        "foreign_attachment_lifetime_test",
        "runtime/tests/foreign_attachment_lifetime_test.c",
        true,
        false,
        &["-O2"],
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
