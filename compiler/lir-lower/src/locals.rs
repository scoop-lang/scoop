use scoop_mir as mir;
use std::collections::HashSet;

/// Both operations need addressable storage. Only a source-visible pointer
/// can escape the call or independently modify the place.
pub(super) fn addresses(
    function: &mir::Function,
) -> (HashSet<mir::LocalId>, HashSet<mir::LocalId>) {
    let mut required = HashSet::new();
    let mut observable = HashSet::new();
    for (_, block) in function.body.blocks.iter() {
        mir::visit_block_exprs(block, &mut |expr| {
            if let mir::ExprKind::AddressOf { local, purpose, .. } = expr.kind {
                required.insert(local);
                if purpose == mir::LocalAddressUse::Observable {
                    observable.insert(local);
                }
            }
        });
    }
    (required, observable)
}
