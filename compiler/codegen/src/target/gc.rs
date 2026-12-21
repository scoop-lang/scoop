//! Static choices shared by initial emission and the late statepoint passes.

use super::ValidatedBackendProfile;
use scoop_lir::{ManagedPollKind, OptimizationMode, StackRoots};
use scoop_target_data::MutatorStorage;

#[derive(Clone, Copy)]
pub(crate) enum Completion {
    Inline { clear_limit: u64 },
    NoGc,
}

#[derive(Clone, Copy)]
pub(crate) enum Reservation {
    Managed,
    Tlab(Completion),
}

#[derive(Clone, Copy)]
pub(crate) struct Allocation {
    pub direct_bump: bool,
    pub track_young: bool,
    completion: Completion,
}

impl Allocation {
    pub fn reserve(self, ineligible: bool, known_nursery: bool) -> Reservation {
        if ineligible {
            return Reservation::Managed;
        }
        Reservation::Tlab(if known_nursery {
            self.completion
        } else {
            Completion::NoGc
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArrayLookup {
    PageMap,
    Owner,
}

#[derive(Clone, Copy)]
pub(crate) struct Cards {
    pub arrays: ArrayLookup,
    pub inline_group_test: bool,
    pub guard_wide_stores: bool,
}

pub(crate) enum Barrier {
    Slot(u64),
    Range,
}

impl Barrier {
    pub fn for_offsets(offsets: &[u64]) -> Self {
        match offsets {
            [slot] => Barrier::Slot(*slot),
            _ => Barrier::Range,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThreadAddress {
    Global,
    Tls { cache: bool },
}

impl ThreadAddress {
    pub fn is_tls(self) -> bool {
        matches!(self, Self::Tls { .. })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Poll {
    GatewayOnly,
    Cooperative,
}

impl Poll {
    pub fn required(self, kind: ManagedPollKind) -> bool {
        self == Self::Cooperative || kind == ManagedPollKind::Gateway
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Roots {
    Machine { explicit_call_slots: bool },
    Explicit,
}

#[derive(Clone, Copy)]
pub(crate) struct GcCodegen {
    pub allocation: Allocation,
    pub cards: Cards,
    pub thread: ThreadAddress,
    pub poll: Poll,
    pub roots: Roots,
}

impl ValidatedBackendProfile {
    pub(crate) fn gc(self) -> GcCodegen {
        let tuning = self.tuning();
        let release = self.optimization() == OptimizationMode::Release;
        GcCodegen {
            allocation: Allocation {
                direct_bump: release && tuning.optimize_tlab_range,
                track_young: release,
                completion: if release && !cfg!(feature = "gc-call-finish") {
                    Completion::Inline {
                        clear_limit: tuning.allocation_initialization_limit,
                    }
                } else {
                    Completion::NoGc
                },
            },
            cards: Cards {
                arrays: if tuning.direct_array_regions {
                    ArrayLookup::Owner
                } else {
                    ArrayLookup::PageMap
                },
                inline_group_test: !cfg!(feature = "gc-call-groups"),
                guard_wide_stores: release,
            },
            thread: match self.mutator_storage {
                MutatorStorage::Single => ThreadAddress::Global,
                MutatorStorage::ThreadLocal => ThreadAddress::Tls {
                    cache: release && tuning.reuse_thread_addresses,
                },
            },
            poll: match self.mutator_storage {
                MutatorStorage::Single => Poll::GatewayOnly,
                MutatorStorage::ThreadLocal => Poll::Cooperative,
            },
            roots: match self.lir_target_selection.backend().contract().stack_roots {
                StackRoots::StackMap(_) => Roots::Machine {
                    explicit_call_slots: tuning.explicit_call_root_slots,
                },
                StackRoots::ExplicitFrames => Roots::Explicit,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_frames_keep_gateway_activation_with_either_thread_model() {
        for (target, tls) in [
            (scoop_target_data::LINUX_ARMV7_GNU, true),
            (scoop_target_data::WASM32_WASIP1, false),
        ] {
            let selection = scoop_target_data::definition(target.id())
                .unwrap()
                .selection;
            let gc = ValidatedBackendProfile::for_selection(selection)
                .unwrap()
                .with_optimization(OptimizationMode::Release)
                .gc();
            assert!(matches!(gc.roots, Roots::Explicit));
            assert_eq!(gc.thread.is_tls(), tls);
            assert!(gc.poll.required(ManagedPollKind::Gateway));
            assert_eq!(gc.poll.required(ManagedPollKind::Full), tls);
            assert!(matches!(
                gc.allocation.reserve(true, false),
                Reservation::Managed
            ));
            assert!(matches!(
                gc.allocation.reserve(false, false),
                Reservation::Tlab(Completion::NoGc)
            ));
            assert_eq!(
                matches!(
                    gc.allocation.reserve(false, true),
                    Reservation::Tlab(Completion::Inline { .. })
                ),
                !cfg!(feature = "gc-call-finish")
            );
        }
    }
}
