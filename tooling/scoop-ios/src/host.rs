use std::{collections::BTreeSet, path::Path};

use anyhow::{Result, anyhow};
use scoop_manifest::package::ToolMetadata;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize)]
#[serde(variant_identifier, rename_all = "kebab-case")]
enum HostFeature {
    OpenUrl,
    NotificationResponse,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct HostConfig {
    host_features: BTreeSet<HostFeature>,
}

impl HostConfig {
    pub fn from_member(manifest: &Path, metadata: Option<&ToolMetadata>) -> Result<Self> {
        let Some(table) = metadata else {
            return Ok(Self::default());
        };
        // The PM sends a standalone table. Only its name span refers to the original manifest.
        toml::from_str(&table.toml).map_err(|error| {
            anyhow!(
                "{}: invalid [tool.ios] at bytes {}..{}: {}",
                manifest.display(),
                table.span.start,
                table.span.end,
                error.message()
            )
        })
    }

    pub fn scene_host(&self) -> String {
        let mut on_connect = String::new();
        let mut open_urls = "";
        if self.host_features.contains(&HostFeature::OpenUrl) {
            on_connect
                .push_str("        self.scene(scene, openURLContexts: options.urlContexts)\n");
            open_urls = include_str!("../templates/open-url.swift.inc");
        }
        if self
            .host_features
            .contains(&HostFeature::NotificationResponse)
        {
            on_connect.push_str(include_str!("../templates/notification-response.swift.inc"));
        }
        include_str!("../templates/ScoopSceneHost.swift.in")
            .replace("//__CONNECTION_EVENTS__\n", &on_connect)
            .replace("//__OPEN_URL_METHOD__\n", open_urls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(fields: &str) -> Result<HostConfig> {
        HostConfig::from_member(
            Path::new("Cone.toml"),
            Some(&ToolMetadata {
                toml: fields.to_owned(),
                span: 0..3,
            }),
        )
    }

    #[test]
    fn emits_only_the_selected_scene_callbacks() {
        let baseline = HostConfig::from_member(Path::new("Cone.toml"), None)
            .unwrap()
            .scene_host();
        assert_eq!(parse("").unwrap().scene_host(), baseline);
        assert_eq!(parse("host-features = []").unwrap().scene_host(), baseline);
        for (features, url, notification) in [
            ("[]", false, false),
            ("['open-url']", true, false),
            ("['notification-response']", false, true),
            ("['open-url', 'notification-response']", true, true),
        ] {
            let source = parse(&format!("host-features = {features}"))
                .unwrap()
                .scene_host();
            assert_eq!(source.contains("openURLContexts contexts:"), url);
            assert_eq!(source.contains("options.urlContexts"), url);
            assert_eq!(
                source.contains("options.notificationResponse"),
                notification
            );
        }
        assert_eq!(
            parse("host-features = ['open-url', 'notification-response']")
                .unwrap()
                .scene_host(),
            parse("host-features = ['notification-response', 'open-url', 'open-url']")
                .unwrap()
                .scene_host()
        );
    }

    #[test]
    fn diagnoses_invalid_ios_options() {
        for (fields, expected) in [
            ("features = []", "unknown field"),
            ("host-features = 'open-url'", "sequence"),
            ("host-features = [1]", "invalid type"),
            ("host-features = [{ open-url = {} }]", "invalid type"),
            ("host-features = ['open-uri']", "open-uri"),
        ] {
            let error = parse(fields).unwrap_err().to_string();
            assert!(
                error.contains("Cone.toml: invalid [tool.ios] at bytes 0..3"),
                "{error}"
            );
            assert!(error.contains(expected), "{error}");
        }
    }
}
