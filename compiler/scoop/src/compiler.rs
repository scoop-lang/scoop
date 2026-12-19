use std::path::{Path, PathBuf};

use scoop_protocol::ScoopcProtocolCapabilityV1;

use crate::PairedScoopcLocator;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedPairedScoopc {
    executable: PathBuf,
}

impl ResolvedPairedScoopc {
    pub fn resolve(locator: &PairedScoopcLocator) -> Self {
        Self {
            executable: locator.as_path().to_path_buf(),
        }
    }

    pub fn executable_path(&self) -> &Path {
        &self.executable
    }

    pub fn protocol(&self) -> ScoopcProtocolCapabilityV1 {
        ScoopcProtocolCapabilityV1::current()
    }
}
