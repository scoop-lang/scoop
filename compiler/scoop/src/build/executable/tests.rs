use super::*;
use crate::materialize::OutputLocation;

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
