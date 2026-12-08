//! Producer choices for optional MIR rewrites. They do not affect the target ABI.

use std::{collections::BTreeSet, fmt, str::FromStr};

use scoop_wire::{Decoder, Encoder, WireDecode, WireEncode, WireError, WireErrorKind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Escape {
    Off,
    Local,
    Partial,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Calls {
    Off,
    Direct,
    Inline,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OptimizerPolicy {
    pub escape: Escape,
    pub calls: Calls,
    pub thread_jumps: bool,
    poll: u8,
    growth: u16,
    rounds: u8,
}

impl OptimizerPolicy {
    pub const RELEASE: Self = Self {
        escape: Escape::Partial,
        calls: Calls::Inline,
        thread_jumps: true,
        poll: 64,
        growth: 128,
        rounds: 3,
    };

    /// Apply a partial setting list to an already selected producer policy.
    pub fn with_overrides(mut self, input: &str) -> Result<Self, String> {
        let mut seen = BTreeSet::new();
        for item in input.split(',') {
            let (key, value) = item
                .split_once('=')
                .ok_or_else(|| format!("expected KEY=VALUE, got {item:?}"))?;
            if !seen.insert(key) {
                return Err(format!("duplicate optimizer setting {key:?}"));
            }
            match key {
                "escape" => {
                    self.escape = match value {
                        "off" => Escape::Off,
                        "local" => Escape::Local,
                        "partial" => Escape::Partial,
                        _ => return Err("escape expects off, local or partial".into()),
                    }
                }
                "calls" => {
                    self.calls = match value {
                        "off" => Calls::Off,
                        "direct" => Calls::Direct,
                        "inline" => Calls::Inline,
                        _ => return Err("calls expects off, direct or inline".into()),
                    }
                }
                "cfg" => {
                    self.thread_jumps = match value {
                        "basic" => false,
                        "threaded" => true,
                        _ => return Err("cfg expects basic or threaded".into()),
                    }
                }
                "poll" => {
                    self.poll = value
                        .parse()
                        .ok()
                        .filter(|n| matches!(n, 1 | 16 | 32 | 64))
                        .ok_or("poll expects 1, 16, 32 or 64")?
                }
                "inline-growth" => {
                    self.growth = value
                        .parse()
                        .ok()
                        .filter(|&n| n <= 384)
                        .ok_or("inline-growth expects 0..384")?
                }
                "rounds" => {
                    self.rounds = value
                        .parse()
                        .ok()
                        .filter(|&n| n > 0)
                        .ok_or("rounds expects 1..255")?
                }
                _ => return Err(format!("unknown optimizer setting {key:?}")),
            }
        }
        Ok(self)
    }

    pub const fn poll_interval(self) -> u32 {
        self.poll as u32
    }
    pub const fn inline_growth(self) -> usize {
        self.growth as usize
    }
    pub const fn rounds(self) -> usize {
        self.rounds as usize
    }
}

impl Default for OptimizerPolicy {
    fn default() -> Self {
        Self::RELEASE
    }
}

impl FromStr for OptimizerPolicy {
    type Err = String;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::RELEASE.with_overrides(input)
    }
}

impl fmt::Display for OptimizerPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let escape = match self.escape {
            Escape::Off => "off",
            Escape::Local => "local",
            Escape::Partial => "partial",
        };
        let calls = match self.calls {
            Calls::Off => "off",
            Calls::Direct => "direct",
            Calls::Inline => "inline",
        };
        let cfg = if self.thread_jumps {
            "threaded"
        } else {
            "basic"
        };
        write!(
            f,
            "escape={escape},calls={calls},cfg={cfg},poll={},inline-growth={},rounds={}",
            self.poll, self.growth, self.rounds
        )
    }
}

impl WireEncode for OptimizerPolicy {
    fn encode(&self, e: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        e.array(6)?;
        e.unsigned(match self.escape {
            Escape::Off => 0,
            Escape::Local => 1,
            Escape::Partial => 2,
        })?;
        e.unsigned(match self.calls {
            Calls::Off => 0,
            Calls::Direct => 1,
            Calls::Inline => 2,
        })?;
        e.unsigned(self.thread_jumps.into())?;
        e.unsigned(self.poll.into())?;
        e.unsigned(self.growth.into())?;
        e.unsigned(self.rounds.into())
    }
}

impl WireDecode for OptimizerPolicy {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        let error =
            |d: &Decoder<'_>, kind| WireError::new(kind, d.path().clone(), Some(d.position()));
        let actual = d.array()?;
        if actual != 6 {
            return Err(error(
                d,
                WireErrorKind::InvalidLength {
                    expected: 6,
                    actual,
                },
            ));
        }
        let escape = match d.unsigned()? {
            0 => Escape::Off,
            1 => Escape::Local,
            2 => Escape::Partial,
            tag => return Err(error(d, WireErrorKind::UnknownTag { tag })),
        };
        let calls = match d.unsigned()? {
            0 => Calls::Off,
            1 => Calls::Direct,
            2 => Calls::Inline,
            tag => return Err(error(d, WireErrorKind::UnknownTag { tag })),
        };
        let thread_jumps = match d.unsigned()? {
            0 => false,
            1 => true,
            tag => return Err(error(d, WireErrorKind::UnknownTag { tag })),
        };
        let poll = d.unsigned()?;
        let growth = d.unsigned()?;
        let rounds = d.unsigned()?;
        if !matches!(poll, 1 | 16 | 32 | 64) || growth > 384 || !(1..=255).contains(&rounds) {
            return Err(error(d, WireErrorKind::IntegerOutOfRange));
        }
        Ok(Self {
            escape,
            calls,
            thread_jumps,
            poll: poll as u8,
            growth: growth as u16,
            rounds: rounds as u8,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_through_text_and_compiler_protocol() {
        for input in [
            "escape=off,calls=direct,poll=16,cfg=threaded,inline-growth=0,rounds=1",
            "escape=local,calls=off,poll=1,cfg=basic,inline-growth=384,rounds=255",
            "poll=32",
            "escape=partial,calls=inline,poll=64",
        ] {
            let policy = input.parse::<OptimizerPolicy>().unwrap();
            assert_eq!(policy.to_string().parse(), Ok(policy));
            let bytes = scoop_wire::encode(&policy).unwrap();
            assert_eq!(scoop_wire::decode_canonical(&bytes), Ok(policy));
        }
        let mut expected = OptimizerPolicy::RELEASE;
        expected.escape = Escape::Local;
        assert_eq!("escape=local".parse(), Ok(expected));
    }

    #[test]
    fn invalid_settings_are_diagnostic() {
        for input in [
            "",
            "calls",
            "poll=8",
            "poll=65",
            "poll=16,poll=32",
            "cfg=all",
            "calls=fast",
            "escape=true",
            "rounds=0",
            "rounds=256",
            "inline-growth=385",
            "unknown=2",
            "poll=1,",
        ] {
            assert!(input.parse::<OptimizerPolicy>().is_err(), "{input}");
        }
    }
}
