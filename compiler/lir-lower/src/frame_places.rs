//! The MIR owner of every addressable coroutine local is target independent.
//! Targets choose a physical location for the same saved value.
use super::*;

pub(crate) struct FramePlaces {
    pub class: mir::ClassId,
    pub step: mir::CoroutineStepId,
    pub locals: HashMap<mir::LocalId, mir::CoroutineSavedValueId>,
}

pub(crate) fn addressed_frames(
    module: &mir::Module,
) -> impl Iterator<Item = (mir::FunctionId, FramePlaces)> + '_ {
    module
        .meta
        .coroutine_frames
        .iter()
        .filter_map(|(_, frame)| {
            let locals: HashMap<_, _> = frame
                .saved_values()
                .iter()
                .filter_map(|&id| {
                    let mir::CoroutineStorage::Place(local) =
                        module.meta.coroutine_saved_values[id].storage()
                    else {
                        return None;
                    };
                    Some((local, id))
                })
                .collect();
            if locals.is_empty() {
                return None;
            }
            let coroutine = &module.meta.coroutine_functions[frame.owner()];
            let mir::CoroutineLowering::StateMachine { driver, .. } = coroutine.lowering else {
                unreachable!("only a state machine owns a coroutine frame")
            };
            Some((
                driver,
                FramePlaces {
                    class: frame.class(),
                    step: coroutine.step,
                    locals,
                },
            ))
        })
}
