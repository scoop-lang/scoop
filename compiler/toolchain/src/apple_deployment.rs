use scoop_lir::{DarwinPackedVersionV1, LirTargetProfile};
use scoop_target_data::ApplePlatform;

use crate::{ToolchainError, c_bridge::parse_darwin_version};

#[derive(Clone, Debug, Default, clap::Args, serde::Serialize, serde::Deserialize)]
pub struct AppleDeploymentOptions {
    /// Minimum macOS version for this product (major.minor[.patch]).
    #[arg(long, value_name = "VERSION", value_parser = parse_version, conflicts_with = "ios_deployment_target")]
    #[serde(with = "optional_version")]
    macos_deployment_target: Option<DarwinPackedVersionV1>,
    /// Minimum iOS version for this device or simulator product (major.minor[.patch]).
    #[arg(long, value_name = "VERSION", value_parser = parse_version)]
    #[serde(with = "optional_version")]
    ios_deployment_target: Option<DarwinPackedVersionV1>,
}

fn parse_version(value: &str) -> Result<DarwinPackedVersionV1, ToolchainError> {
    parse_darwin_version(value, "deployment target")
}

mod optional_version {
    use super::*;
    use serde::{Deserialize, Deserializer, Serializer};
    pub(super) fn serialize<S: Serializer>(
        version: &Option<DarwinPackedVersionV1>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match version {
            Some(value) => serializer.collect_str(value),
            None => serializer.serialize_none(),
        }
    }
    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<DarwinPackedVersionV1>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|value| parse_version(&value).map_err(serde::de::Error::custom))
            .transpose()
    }
}

impl AppleDeploymentOptions {
    pub fn explicit_argument(&self) -> Option<(&'static str, DarwinPackedVersionV1)> {
        self.macos_deployment_target
            .map(|value| ("--macos-deployment-target", value))
            .or_else(|| {
                self.ios_deployment_target
                    .map(|value| ("--ios-deployment-target", value))
            })
    }
    pub fn for_platform(platform: ApplePlatform, version: DarwinPackedVersionV1) -> Self {
        let mut options = Self::default();
        match platform {
            ApplePlatform::MacOs => options.macos_deployment_target = Some(version),
            ApplePlatform::Ios | ApplePlatform::IosSimulator => {
                options.ios_deployment_target = Some(version)
            }
        }
        options
    }

    /// Select the deployment before cache lookup, without discovering any native tools.
    pub fn minimum_os(
        &self,
        target: LirTargetProfile,
    ) -> Result<Option<DarwinPackedVersionV1>, ToolchainError> {
        let triple = target.contract().canonical_triple();
        let platform =
            scoop_target_data::definition(target.id()).and_then(|target| target.apple_platform());
        let macos = platform == Some(ApplePlatform::MacOs);
        let ios = matches!(
            platform,
            Some(ApplePlatform::Ios | ApplePlatform::IosSimulator)
        );
        for (version, applies, flag) in [
            (
                self.macos_deployment_target,
                macos,
                "--macos-deployment-target",
            ),
            (self.ios_deployment_target, ios, "--ios-deployment-target"),
        ] {
            if version.is_some() && !applies {
                return Err(ToolchainError::new(
                    scoop_source::DiagnosticCode::E2303,
                    format!("{flag} does not apply to target {triple}"),
                ));
            }
        }
        if let Some(version) = self.macos_deployment_target.or(self.ios_deployment_target) {
            return Ok(Some(version));
        }
        let Some(platform) = platform else {
            return Ok(None);
        };
        let variable = platform.deployment_variable();
        match std::env::var(variable) {
            Ok(value) => parse_darwin_version(&value, variable).map(Some),
            Err(std::env::VarError::NotPresent) => {
                let (_, baseline) = crate::DARWIN_DEPLOYMENT_BASELINES
                    .iter()
                    .find(|(canonical, _)| *canonical == triple)
                    .expect("registered Apple targets have a release baseline");
                parse_darwin_version(baseline, "deployment baseline").map(Some)
            }
            Err(std::env::VarError::NotUnicode(_)) => Err(ToolchainError::new(
                scoop_source::DiagnosticCode::E2303,
                format!("{variable} must be UTF-8 major.minor[.patch]"),
            )),
        }
    }
}
