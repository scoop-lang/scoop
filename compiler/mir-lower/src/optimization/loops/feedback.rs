//! Estimate profitability before strip mining changes the loop's edge counts.

use std::collections::HashSet;

use scoop_profile::{Count, Counter, LoopUnroll};

use super::{Loop, header::Header, mir};
use crate::optimization::profile_counts::completes;

pub(super) struct Sources {
    duplicates: HashSet<Counter>,
}

impl Sources {
    pub(super) fn new(body: &mir::Body, profiling: &mir::MirProfiling) -> Self {
        let mut seen = HashSet::new();
        let mut duplicates = HashSet::new();
        let mut reached = HashSet::new();
        let mut pending = vec![body.entry];
        while let Some(id) = pending.pop() {
            if !reached.insert(id) {
                continue;
            }
            let block = &body.blocks[id];
            pending.extend(block.terminator.successors().chain(block.unwind));
            let mut record = |marker: &mir::ProfileMarker| {
                let counter = marker.resolve(profiling);
                if !seen.insert(counter.clone()) {
                    duplicates.insert(counter);
                }
            };
            if let Some(marker) = &block.profile {
                record(marker);
            }
            if let mir::Terminator::Branch {
                profile: Some(edges),
                ..
            } = &block.terminator
            {
                for edge in edges.iter() {
                    record(edge);
                }
            }
        }
        Self { duplicates }
    }

    pub(super) fn trip(
        &self,
        function: &mir::Function,
        profiling: &mir::MirProfiling,
        head: &Header,
        counted: &Loop,
    ) -> Option<mir::optimization_report::LoopTripFeedback> {
        let feedback = profiling.feedback.as_ref()?;
        let body = &function.body;
        let mir::Terminator::Branch {
            profile: Some(edges),
            ..
        } = &body.blocks[*head.chain.last()?].terminator
        else {
            return None;
        };
        let source = edges[0].resolve(profiling);
        let read = |marker: &mir::ProfileMarker| {
            let counter = marker.resolve(profiling);
            if counter.location.body != source.location.body
                || counter.inlined_at != source.inlined_at
                || self.duplicates.contains(&counter)
            {
                return None;
            }
            match feedback.scoped_count(&counter) {
                Count::Observed {
                    value,
                    partial: false,
                } => Some(value),
                _ => None,
            }
        };
        let taken = read(&edges[0])?;
        let header_visits = taken.checked_add(read(&edges[1])?)?;
        // The block marker counts its entry. It counts its goto exactly when
        // all intervening statements return normally.
        let goto_count = |id| {
            let block: &mir::BasicBlock = &body.blocks[id];
            if block.unwind.is_some()
                || !block
                    .statements
                    .iter()
                    .all(|statement| match &statement.kind {
                        mir::StatementKind::ValDecl { init: value, .. }
                        | mir::StatementKind::Assign { value, .. }
                        | mir::StatementKind::Expr(value) => completes(value),
                        _ => false,
                    })
            {
                return None;
            }
            read(block.profile.as_deref()?)
        };
        let (entries, backedges) =
            match (goto_count(head.preheader), goto_count(counted.body.latch)) {
                (Some(entries), Some(backedges))
                    if entries.checked_add(backedges)? == header_visits =>
                {
                    (entries, backedges)
                }
                (None, Some(backedges)) => (header_visits.checked_sub(backedges)?, backedges),
                (Some(entries), None) => (entries, header_visits.checked_sub(entries)?),
                _ => return None,
            };
        if backedges > taken || (entries == 0 && backedges != 0) {
            return None;
        }
        let heat = feedback.program.classify(backedges)?;
        Some(mir::optimization_report::LoopTripFeedback {
            function: function.name.clone(),
            header: counted.header,
            entries,
            backedges,
            heat,
            preference: LoopUnroll::choose(entries, backedges, heat),
        })
    }
}
