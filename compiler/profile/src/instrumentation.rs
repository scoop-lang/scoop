use scoop_wire::{Decoder, Encoder, WireDecode, WireEncode, WireError, WireErrorKind};

use crate::Instrumentation;

impl WireEncode for Instrumentation {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.unsigned(match self {
            Self::Off => 1,
            Self::Generate => 2,
        })
    }
}

impl WireDecode for Instrumentation {
    fn decode(decoder: &mut Decoder<'_>) -> Result<Self, WireError> {
        match decoder.unsigned()? {
            1 => Ok(Self::Off),
            2 => Ok(Self::Generate),
            tag => Err(WireError::new(
                WireErrorKind::UnknownTag { tag },
                decoder.path().clone(),
                Some(decoder.position()),
            )),
        }
    }
}

/// Selection of physical increments in a training object.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum CounterLayout {
    #[default]
    Local = 0,
    Direct = 1,
    Tree = 2,
}

impl CounterLayout {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Direct => "direct",
            Self::Tree => "tree",
        }
    }
}

impl std::str::FromStr for CounterLayout {
    type Err = &'static str;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "local" => Ok(Self::Local),
            "direct" => Ok(Self::Direct),
            "tree" => Ok(Self::Tree),
            _ => Err("profile counter layout must be direct, local, or tree"),
        }
    }
}
