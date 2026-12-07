//! Storage that is assigned once outside cycles can name equivalent copies.

use std::collections::HashSet;

use super::mir;
use crate::optimization::graph;

pub(in crate::optimization) fn locals(
    function: &mir::Function,
    addressed: &HashSet<mir::LocalId>,
) -> Vec<bool> {
    let body = &function.body;
    let cyclic = graph::cyclic_nodes(&graph::block_edges(body));
    mir::cfg::single_definition_locals(function, addressed, &cyclic)
}
