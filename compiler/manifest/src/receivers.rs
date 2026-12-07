//! Optional release feedback for dispatch in one source Cone.

use scoop_wire::{Encoder, WireEncode, cbor::EncodeError};
use serde::{Deserialize, Serialize};
use toml::Spanned;

use crate::{ManifestParseError, ManifestParseErrorKind};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum ReceiverProfile {
    #[default]
    Off,
    Collect,
    /// (call site, runtime type ID, observations), in canonical order.
    Use(Vec<(u64, u64, u64)>),
}

impl WireEncode for ReceiverProfile {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), EncodeError> {
        match self {
            Self::Off => encoder.unsigned(0),
            Self::Collect => encoder.unsigned(1),
            Self::Use(rows) => {
                encoder.array(rows.len() as u64)?;
                for &(site, receiver, count) in rows {
                    encoder.array(3)?;
                    encoder.unsigned(site)?;
                    encoder.unsigned(receiver)?;
                    encoder.unsigned(count)?;
                }
                Ok(())
            }
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub(crate) struct RawOptimization {
    collect_receivers: bool,
    receivers: Vec<String>,
}

pub(crate) fn parse(
    raw: Option<Spanned<RawOptimization>>,
) -> Result<ReceiverProfile, ManifestParseError> {
    let Some(raw) = raw else {
        return Ok(ReceiverProfile::Off);
    };
    let span = raw.span();
    let error = |reason: &str| {
        ManifestParseError::new(
            ManifestParseErrorKind::InvalidPackage(
                scoop_source::DiagnosticCode::E2009,
                reason.into(),
            ),
            Some(span.clone()),
        )
    };
    let raw = raw.into_inner();
    if raw.collect_receivers && raw.receivers.is_empty() {
        return Ok(ReceiverProfile::Collect);
    }
    let mut rows = Vec::with_capacity(raw.receivers.len());
    for row in raw.receivers {
        rows.push(parse_receiver_observation(&row).map_err(error)?);
    }
    rows.sort_unstable();
    Ok(if rows.is_empty() {
        ReceiverProfile::Off
    } else {
        ReceiverProfile::Use(rows)
    })
}

/// Decode the three-column observation shared by manifests and runtime output.
pub fn parse_receiver_observation(row: &str) -> Result<(u64, u64, u64), &'static str> {
    let mut parts = row.split_ascii_whitespace();
    let mut hex = || parts.next().and_then(|s| u64::from_str_radix(s, 16).ok());
    let (Some(site), Some(receiver), Some(count)) = (
        hex(),
        hex(),
        parts.next().and_then(|s| s.parse::<u64>().ok()),
    ) else {
        return Err(
            "receiver observation expects hexadecimal site, hexadecimal type and decimal count",
        );
    };
    if parts.next().is_some() || receiver == 0 || count == 0 {
        return Err("invalid receiver observation");
    }
    Ok((site, receiver, count))
}
