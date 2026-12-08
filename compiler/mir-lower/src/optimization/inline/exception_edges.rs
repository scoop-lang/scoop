//! Keep native landing-pad entry separate from normal exception forwarding.

use super::{Target, index, mir};

#[derive(Clone, Copy)]
pub(super) struct Handler {
    pub state: mir::ExceptionStateId,
    pub continuation: mir::BlockId,
    pub cleanup: bool,
}

pub(super) fn separate_entries(
    function: &mut mir::Function,
    ancestry: &mut Vec<Vec<Target>>,
) -> Vec<(mir::BlockId, mir::BlockId)> {
    let ids = (0..function.body.blocks.len()).map(|i| mir::BlockId::from_raw((i as u32).into()));
    separate_entries_in(function, ancestry, ids)
}

pub(super) fn separate_entries_in(
    function: &mut mir::Function,
    ancestry: &mut Vec<Vec<Target>>,
    ids: impl IntoIterator<Item = mir::BlockId>,
) -> Vec<(mir::BlockId, mir::BlockId)> {
    let mut moved = Vec::new();
    for pad in ids {
        let block = &mut function.body.blocks[pad];
        if !matches!(
            block.statements.first().map(|s| &s.kind),
            Some(mir::StatementKind::Eh(mir::EhStatement::LandingPad { .. }))
        ) || (block.statements.len() == 1
            && matches!(block.terminator, mir::Terminator::Goto(_)))
        {
            continue;
        }
        let body = mir::BasicBlock {
            profile: None,
            name: format!("{}.body", block.name),
            statements: block.statements.split_off(1),
            terminator: std::mem::replace(&mut block.terminator, mir::Terminator::Unreachable),
            terminator_origin: block.terminator_origin.clone(),
            unwind: block.unwind,
        };
        let continuation = function.body.blocks.alloc(body);
        ancestry.push(ancestry[index(pad)].clone());
        function.body.blocks[pad].terminator = mir::Terminator::Goto(continuation);
        moved.push((pad, continuation));
    }
    moved
}

pub(super) fn handler(function: &mir::Function, pad: mir::BlockId) -> Handler {
    let block = &function.body.blocks[pad];
    let mir::StatementKind::Eh(mir::EhStatement::LandingPad { state, cleanup }) =
        block.statements[0].kind
    else {
        unreachable!("an unwind edge enters a native landing pad")
    };
    let mir::Terminator::Goto(continuation) = block.terminator else {
        unreachable!("native exception entry is separated before inline selection")
    };
    Handler {
        state,
        continuation,
        cleanup,
    }
}
