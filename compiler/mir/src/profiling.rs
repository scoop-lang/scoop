//! Logical observations carried through MIR transformations.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use scoop_profile::{
    BodyLayout, Count, Counter, Feedback, FeedbackConsumer, Instrumentation, Location,
    MissingCount, PositionKind, UseSummary,
};

/// A compile-local reference into the complete profile layout table.
/// This index is never a persistent profile key.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ProfilePlanId(pub u32);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ProfileSite {
    pub plan: ProfilePlanId,
    pub position: u32,
}

#[derive(Clone, Debug)]
pub struct ProfileMarker {
    /// Logical visits represented by this single execution of the marker.
    pub step: std::num::NonZeroU32,
    /// Chosen after the last MIR rewrite, only for materialized training probes.
    pub relation: Option<Box<scoop_profile::Relation>>,
    pub site: ProfileSite,
    pub kind: PositionKind,
    /// Outermost call first; independent of debug-info availability.
    pub inlined_at: Vec<ProfileInlineOrigin>,
}

#[derive(Clone, Debug)]
pub enum ProfileInlineOrigin {
    Call(ProfileSite),
    Generated(u32),
}

impl ProfileMarker {
    pub fn statement(self) -> crate::Statement {
        crate::Statement {
            debug_origin: Default::default(),
            span: crate::SourceSpan::new(0, 0).expect("generated profile marker has an empty span"),
            kind: crate::StatementKind::ProfileCounter(self),
        }
    }

    pub fn resolve(&self, profiling: &MirProfiling) -> Counter {
        Counter {
            location: profiling.location(self.site),
            inlined_at: self
                .inlined_at
                .iter()
                .map(|site| match site {
                    ProfileInlineOrigin::Call(site) => {
                        scoop_profile::InlineOrigin::Call(profiling.location(*site))
                    }
                    ProfileInlineOrigin::Generated(copy) => {
                        scoop_profile::InlineOrigin::Generated(*copy)
                    }
                })
                .collect(),
        }
    }

    pub fn inline_at(&mut self, caller: Option<&Self>, copy: u32) {
        let mut path = match caller {
            Some(caller) => {
                let mut path = caller.inlined_at.clone();
                path.push(ProfileInlineOrigin::Call(caller.site));
                path
            }
            None => vec![ProfileInlineOrigin::Generated(copy)],
        };
        path.append(&mut self.inlined_at);
        self.inlined_at = path;
    }
}

#[derive(Debug, Default)]
pub struct MirProfiling {
    pub receiver_map: Option<scoop_profile::ReceiverMap>,
    pub copy_length_hints: BTreeMap<Counter, (u64, [u32; 2])>,
    pub guarded_callables: BTreeMap<scoop_profile::ReceiverLocation, scoop_profile::BodyId>,
    pub guarded_receivers: BTreeSet<scoop_profile::ReceiverLocation>,
    pub matched_receivers: BTreeSet<scoop_profile::ReceiverLocation>,
    pub instrumentation: Instrumentation,
    pub feedback: Option<Arc<Feedback>>,
    pub plans: Vec<BodyLayout>,
    pub sample_functions: Vec<scoop_profile::SampleFunction>,
    pub inlined_calls: Vec<scoop_profile::InlinedCall>,
    /// Preferences belong only to the full chunk's generated backedge.
    pub loop_latches:
        BTreeMap<crate::FunctionId, BTreeMap<crate::BlockId, scoop_profile::LoopUnroll>>,
    pub used: BTreeMap<FeedbackConsumer, BTreeSet<Location>>,
}

impl MirProfiling {
    pub fn use_summary(&self) -> Option<UseSummary> {
        let feedback = self.feedback.as_ref()?;
        let mut summary = UseSummary {
            matched_receiver_sites: self.matched_receivers.len(),
            ..Default::default()
        };
        let mut bodies = BTreeSet::new();
        if let Some(samples) = &feedback.samples {
            let plans: BTreeMap<_, _> = self
                .plans
                .iter()
                .map(|plan| (plan.key.body, plan))
                .collect();
            let mut matched = BTreeSet::new();
            for (site, _) in &samples.index.sites {
                if let Some(plan) = plans.get(&site.location.body.body) {
                    if plan.key == site.location.body {
                        matched.insert(plan.key);
                        summary.matched_positions += 1;
                    } else {
                        summary.changed_positions += 1;
                    }
                }
            }
            summary.matched_functions = matched.len();
        } else {
            for plan in &self.plans {
                if !bodies.insert(plan.key) {
                    continue;
                }
                let mut matched = false;
                for position in 0..plan.positions.len() {
                    let location = Location {
                        body: plan.key,
                        position: position as u32,
                    };
                    let count = feedback.count(location);
                    match count {
                        Count::Observed { partial, .. } => {
                            matched = true;
                            summary.matched_positions += 1;
                            summary.partial_positions += usize::from(partial);
                        }
                        Count::Missing(MissingCount::BodyChanged) => summary.changed_positions += 1,
                        Count::Missing(_) => summary.missing_positions += 1,
                    }
                }
                summary.matched_functions += usize::from(matched);
            }
        }
        summary.consumers = self
            .used
            .iter()
            .map(|(&kind, sites)| (kind, sites.len()))
            .collect();
        if !self.copy_length_hints.is_empty() {
            summary
                .consumers
                .insert(FeedbackConsumer::CopyLength, self.copy_length_hints.len());
        }
        if !self.guarded_callables.is_empty() {
            summary.consumers.insert(
                FeedbackConsumer::CallableTarget,
                self.guarded_callables.len(),
            );
        }
        if !self.guarded_receivers.is_empty() {
            summary
                .consumers
                .insert(FeedbackConsumer::Receiver, self.guarded_receivers.len());
        }
        Some(summary)
    }

    pub fn location(&self, site: ProfileSite) -> Location {
        Location {
            body: self.plans[site.plan.0 as usize].key,
            position: site.position,
        }
    }
}

impl crate::Module {
    /// Persistent machine identity of a direct Scoop callee, including imported bodies.
    pub fn profile_callee(&self, callee: crate::Callee) -> Option<scoop_profile::BodyId> {
        use scoop_identity::CallableDefinitionOwner;
        let owner = match callee {
            crate::Callee::User(id) => {
                CallableDefinitionOwner::try_from(self.meta.callable_signature_subject(id)?).ok()?
            }
            crate::Callee::Monomorphized(id) => {
                return self.profile_callee(crate::Callee::User(self.meta.instances[id].function));
            }
            crate::Callee::External(id) => CallableDefinitionOwner::from(
                self.meta.external_callables[id]
                    .reference()
                    .implementation(),
            ),
            crate::Callee::Extern(_) | crate::Callee::Runtime(_) => return None,
        };
        Some(scoop_profile::BodyId::from_key(&owner.body_key()))
    }
}

/// Original calls carry their source position as they move between blocks.
pub fn profile_call(block: &crate::BasicBlock, statement: usize) -> Option<&ProfileMarker> {
    match &block.statements.get(statement)?.kind {
        crate::StatementKind::Call(effect) => effect.call().profile.as_deref(),
        _ => None,
    }
}
