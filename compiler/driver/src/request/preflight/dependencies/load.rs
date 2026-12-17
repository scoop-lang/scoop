use scoop_lir::CompilationTarget;

use super::{
    ExplicitDependencyArtifactInput, ExplicitDependencyLoadError, ExplicitDependencyLoadOperation,
    ExplicitDependencyRole, LoadedExplicitDependencyArtifact, LoadedExplicitDependencyInputs,
};
use crate::HostArtifactLocator;

impl LoadedExplicitDependencyInputs {
    pub(crate) fn load(
        direct: &[HostArtifactLocator],
        support: &[HostArtifactLocator],
        target: impl Into<CompilationTarget>,
    ) -> Result<Self, ExplicitDependencyLoadError> {
        let target = target.into();
        let mut artifacts = Vec::with_capacity(direct.len() + support.len());
        for (role, locators) in [
            (ExplicitDependencyRole::Direct, direct),
            (ExplicitDependencyRole::Support, support),
        ] {
            for (index, locator) in locators.iter().enumerate() {
                let input = ExplicitDependencyArtifactInput {
                    role,
                    index,
                    path: locator.as_path().to_path_buf(),
                };
                artifacts.push(LoadedExplicitDependencyArtifact::load(input, target)?);
            }
        }
        Ok(Self { artifacts })
    }

    pub(in crate::request::preflight) fn append_direct(
        &mut self,
        locator: &HostArtifactLocator,
        target: impl Into<CompilationTarget>,
    ) -> Result<(), ExplicitDependencyLoadError> {
        let index = self
            .artifacts
            .iter()
            .filter(|artifact| artifact.input.role == ExplicitDependencyRole::Direct)
            .count();
        let input = ExplicitDependencyArtifactInput {
            role: ExplicitDependencyRole::Direct,
            index,
            path: locator.as_path().to_path_buf(),
        };
        let artifact = LoadedExplicitDependencyArtifact::load(input, target.into())?;
        self.artifacts.insert(index, artifact);
        Ok(())
    }
}

impl LoadedExplicitDependencyArtifact {
    fn load(
        input: ExplicitDependencyArtifactInput,
        target: CompilationTarget,
    ) -> Result<Self, ExplicitDependencyLoadError> {
        let artifact = scoop_slib::ArtifactFile::open(input.path(), target).map_err(|source| {
            ExplicitDependencyLoadError::Io {
                input: input.clone(),
                operation: ExplicitDependencyLoadOperation::Open,
                source,
            }
        })?;
        Ok(Self { input, artifact })
    }
}

#[cfg(test)]
mod tests;
