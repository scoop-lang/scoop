//! Read actual ELF stackmaps and their callable content fingerprints.

use scoop_slib::*;

use super::slib_support::{SlibObjects, candidates};
use super::*;

#[test]
fn elf_stackmaps_read_actual_roots_and_callables() {
    let directory = tempfile::tempdir().unwrap();
    for target in native_linux_targets().map(|target| target.id()) {
        let mut module = for_target(
            moving_gc::qualification::stackmap_qualification_module(),
            target,
        );
        module.target.output = scoop_lir::LirOutput::Library;
        let fixture = SlibObjects::new(module, directory.path());
        let objects = &fixture.objects;
        let verify = |objects: &[(SlibMemberId, Vec<u8>)]| {
            read_scoop_stackmaps_v1(
                fixture.builtins(objects),
                fixture
                    .emitted
                    .production
                    .registration_production()
                    .safepoints(),
                &candidates(objects),
            )
        };
        let verified = verify(objects).expect("real ELF stackmap roots");
        let callables = fixture.callables(verified.clone());
        assert_eq!(callables.fingerprints().len(), 3);
        assert_eq!(verified.records().len(), 3);
        let mut roots = verified
            .records()
            .iter()
            .map(|record| record.normalized().canonical().root_pair_count())
            .collect::<Vec<_>>();
        roots.sort();
        assert_eq!(roots, [0, 1, 2]);
    }
}
