//! Coverage and actual consumers of one feedback compilation.

use std::collections::BTreeMap;

use scoop_wire::{Decoder, Encoder, WireDecode, WireEncode, WireError};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FeedbackConsumer {
    Inline,
    StringFusion,
    BranchWeights,
    Receiver,
    SwitchWeights,
    CallableTarget,
    CopyLength,
    SampleInline,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UseSummary {
    pub matched_receiver_sites: usize,
    pub matched_functions: usize,
    pub matched_positions: usize,
    pub partial_positions: usize,
    pub missing_positions: usize,
    pub changed_positions: usize,
    pub consumers: BTreeMap<FeedbackConsumer, usize>,
    pub hot_calls: Vec<crate::HotCall>,
}

impl UseSummary {
    pub fn used(&self) -> bool {
        self.consumers.values().any(|&positions| positions != 0)
    }

    pub fn encode_optional(
        value: Option<&Self>,
        e: &mut Encoder,
    ) -> Result<(), scoop_wire::cbor::EncodeError> {
        e.array(u64::from(value.is_some()))?;
        if let Some(value) = value {
            value.encode(e)?;
        }
        Ok(())
    }

    pub fn decode_optional(d: &mut Decoder<'_>) -> Result<Option<Self>, WireError> {
        match d.array()? {
            0 => Ok(None),
            1 => Self::decode(d).map(Some),
            _ => Err(invalid(d)),
        }
    }
}

impl WireEncode for UseSummary {
    fn encode(&self, e: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        e.array(8)?;
        for value in [
            self.matched_functions,
            self.matched_positions,
            self.partial_positions,
            self.missing_positions,
            self.changed_positions,
            self.matched_receiver_sites,
        ] {
            e.unsigned(value as u64)?;
        }
        e.map(self.consumers.len() as u64)?;
        for (kind, count) in &self.consumers {
            e.unsigned(match kind {
                FeedbackConsumer::Inline => 1,
                FeedbackConsumer::StringFusion => 2,
                FeedbackConsumer::BranchWeights => 3,
                FeedbackConsumer::Receiver => 4,
                FeedbackConsumer::SwitchWeights => 5,
                FeedbackConsumer::CallableTarget => 6,
                FeedbackConsumer::CopyLength => 7,
                FeedbackConsumer::SampleInline => 8,
            })?;
            e.unsigned(*count as u64)?;
        }
        e.array(self.hot_calls.len() as u64)?;
        for call in &self.hot_calls {
            e.array(3)?;
            e.text(&call.caller)?;
            e.text(&call.callee)?;
            e.unsigned(call.count)?;
        }
        Ok(())
    }
}

impl WireDecode for UseSummary {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        if d.array()? != 8 {
            return Err(invalid(d));
        }
        let mut value = Self {
            matched_functions: count(d)?,
            matched_positions: count(d)?,
            partial_positions: count(d)?,
            missing_positions: count(d)?,
            changed_positions: count(d)?,
            matched_receiver_sites: count(d)?,
            consumers: BTreeMap::new(),
            hot_calls: Vec::new(),
        };
        for _ in 0..d.map()? {
            let kind = match d.unsigned()? {
                1 => FeedbackConsumer::Inline,
                2 => FeedbackConsumer::StringFusion,
                3 => FeedbackConsumer::BranchWeights,
                4 => FeedbackConsumer::Receiver,
                5 => FeedbackConsumer::SwitchWeights,
                6 => FeedbackConsumer::CallableTarget,
                7 => FeedbackConsumer::CopyLength,
                8 => FeedbackConsumer::SampleInline,
                _ => return Err(invalid(d)),
            };
            if value.consumers.insert(kind, count(d)?).is_some() {
                return Err(invalid(d));
            }
        }
        for _ in 0..d.array()? {
            if d.array()? != 3 {
                return Err(invalid(d));
            }
            value.hot_calls.push(crate::HotCall {
                caller: d.text()?.into(),
                callee: d.text()?.into(),
                count: d.unsigned()?,
            });
        }
        Ok(value)
    }
}

fn count(d: &mut Decoder<'_>) -> Result<usize, WireError> {
    usize::try_from(d.unsigned()?).map_err(|_| invalid(d))
}

fn invalid(d: &Decoder<'_>) -> WireError {
    WireError::new(
        scoop_wire::WireErrorKind::IntegerOutOfRange,
        d.path().clone(),
        Some(d.position()),
    )
}
