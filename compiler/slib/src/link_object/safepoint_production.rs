//! Safepoint fingerprints from matched machine records.

use crate::link_object::{ScoopStackmapSetV1, StackmapRecordFingerprintV1};
use scoop_identity::{DigestNodeId, PersistentSafepointSiteId};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerifiedStrongSafepointFingerprintV1 {
    site: PersistentSafepointSiteId,
    stackmap_node: DigestNodeId,
    stackmap: StackmapRecordFingerprintV1,
}

impl VerifiedStrongSafepointFingerprintV1 {
    pub const fn site(self) -> PersistentSafepointSiteId {
        self.site
    }

    pub const fn stackmap_node(self) -> DigestNodeId {
        self.stackmap_node
    }

    pub const fn stackmap(self) -> StackmapRecordFingerprintV1 {
        self.stackmap
    }
}

/// Stackmap fingerprints from the already normalized machine-site records.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedStrongSafepointFingerprintSetV1 {
    production: ScoopStackmapSetV1,
    fingerprints: Vec<VerifiedStrongSafepointFingerprintV1>,
}

impl VerifiedStrongSafepointFingerprintSetV1 {
    pub const fn producer(&self) -> scoop_identity::ConeIdentity {
        self.production.producer()
    }

    pub const fn production(&self) -> &ScoopStackmapSetV1 {
        &self.production
    }

    pub fn fingerprints(&self) -> &[VerifiedStrongSafepointFingerprintV1] {
        &self.fingerprints
    }
}

pub fn compute_strong_safepoint_fingerprints_v1(
    production: ScoopStackmapSetV1,
) -> VerifiedStrongSafepointFingerprintSetV1 {
    let fingerprints = production
        .records()
        .iter()
        .map(|record| {
            let normalized = record.normalized();
            VerifiedStrongSafepointFingerprintV1 {
                site: normalized.canonical().site(),
                stackmap_node: record.stackmap_node(),
                stackmap: normalized.fingerprint(),
            }
        })
        .collect();
    VerifiedStrongSafepointFingerprintSetV1 {
        production,
        fingerprints,
    }
}
