use super::*;
use scoop_slib::{TestCaseListing, TestContainerListing, TestSourceLocation};

fn directory() -> TestDirectory {
    let location = TestSourceLocation {
        path: "tests/cases.scoop".into(),
        line: 1,
        column: 1,
    };
    let case = |name: &str, ignored: bool| TestCaseListing {
        name: name.into(),
        display_name: format!("cone::Cases::{name}"),
        location: location.clone(),
        ignore_reason: ignored.then(String::new),
        use_process: !ignored,
    };
    TestDirectory {
        containers: vec![
            TestContainerListing {
                qualified_name: "Cases".into(),
                location: location.clone(),
                cases: vec![
                    case("first 雪", false),
                    case("ignored", true),
                    case("second", false),
                ],
            },
            TestContainerListing {
                qualified_name: "Empty".into(),
                location,
                cases: Vec::new(),
            },
        ],
    }
}

#[test]
fn selection_keeps_compiled_indices_and_removes_empty_groups() {
    let directory = directory();
    let report = select(&directory, None, false, Purpose::Run);
    assert_eq!(report.case_indices, [0, 2]);
    assert_eq!(report.containers[0].cases.len(), 3);
    let only_ignored = select(&directory, Some("ignored"), false, Purpose::Run);
    assert_eq!(
        only_ignored.empty_reason,
        Some("all matching tests ignored")
    );
    assert!(only_ignored.case_indices.is_empty());
    assert_eq!(only_ignored.containers[0].cases.len(), 1);
    for (filter, ignored, expected) in [
        (None, false, vec![0, 1, 2]),
        (Some("Cases::first 雪"), false, vec![0]),
        (Some("Cases::"), true, vec![1]),
        (Some(""), false, vec![0, 1, 2]),
        (Some("ignored"), false, vec![1]),
    ] {
        let selected = select(&directory, filter, ignored, Purpose::List);
        assert_eq!(selected.containers.len(), 1);
        assert_eq!(selected.containers[0].cases.len(), expected.len());
        assert_eq!(selected.case_indices, expected);
        assert_eq!(selected.empty_reason, None);
    }
}

#[test]
fn empty_selection_retains_its_reason_and_explicit_empty_run() {
    for (directory, filter, ignored, reason) in [
        (TestDirectory::default(), None, false, "no tests"),
        (directory(), Some("FIRST"), false, "no matching tests"),
        (directory(), Some("first"), true, "no ignored tests"),
    ] {
        let selected = select(&directory, filter, ignored, Purpose::List);
        assert!(selected.containers.is_empty());
        assert_eq!(selected.empty_reason, Some(reason));
        assert!(selected.case_indices.is_empty());
    }
}
