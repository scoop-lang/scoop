//! Physical ABI carriers, with byte ranges independent of source field types.

use std::num::NonZeroU64;

use crate::FloatKind;

mod wire;

/// Compiler/runtime-internal pointer carrier admitted by a pointer profile.
///
/// This is not the Scoop source type `ULong` and does not grant a source-level
/// integer conversion. Each domain can round-trip its own address bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum InternalPointerCarrier {
    BitPreservingU32,
    BitPreservingU64,
}

impl InternalPointerCarrier {
    pub const fn byte_size(self) -> u64 {
        match self {
            Self::BitPreservingU32 => 4,
            Self::BitPreservingU64 => 8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PointerKind {
    Managed,
    Raw,
    Code,
    Metadata,
}

impl PointerKind {
    pub const fn dump(self) -> &'static str {
        match self {
            Self::Managed => "managed",
            Self::Raw => "raw",
            Self::Code => "code",
            Self::Metadata => "metadata",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AbiArrayElement {
    I64,
    F32,
    F64,
}

/// Arrays retain the AArch64 consecutive-register constraint. FloatPair is
/// the SysV SSE <2 x float> carrier, not two independently allocated scalars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AbiCarrier {
    Integer(u8),
    Float(FloatKind),
    Pointer(PointerKind, InternalPointerCarrier),
    FloatPair,
    Array { element: AbiArrayElement, count: u8 },
}

impl AbiCarrier {
    pub const fn byte_size(self) -> u64 {
        match self {
            Self::Integer(bits) => bits as u64 / 8,
            Self::Float(FloatKind::F32) => 4,
            Self::Float(FloatKind::F64) | Self::FloatPair => 8,
            Self::Pointer(_, width) => width.byte_size(),
            Self::Array { element, count } => {
                count as u64
                    * match element {
                        AbiArrayElement::F32 => 4,
                        AbiArrayElement::I64 | AbiArrayElement::F64 => 8,
                    }
            }
        }
    }

    fn is_valid(self) -> bool {
        match self {
            Self::Integer(bits) => bits > 0 && bits <= 128 && bits % 8 == 0,
            Self::Array {
                element: AbiArrayElement::I64,
                count,
            } => count == 2,
            Self::Array { count, .. } => (1..=4).contains(&count),
            Self::Float(_) | Self::Pointer(..) | Self::FloatPair => true,
        }
    }

    pub fn dump(self) -> String {
        match self {
            Self::Integer(bits) => format!("i{bits}"),
            Self::Float(FloatKind::F32) => "f32".into(),
            Self::Float(FloatKind::F64) => "f64".into(),
            Self::Pointer(kind, _) => format!("ptr<{}>", kind.dump()),
            Self::FloatPair => "<2xf32>".into(),
            Self::Array { element, count } => format!(
                "[{count}x{}]",
                match element {
                    AbiArrayElement::I64 => "i64",
                    AbiArrayElement::F32 => "f32",
                    AbiArrayElement::F64 => "f64",
                }
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AbiPart {
    carrier: AbiCarrier,
    byte_offset: u64,
    extent: NonZeroU64,
    alignment: NonZeroU64,
}

impl AbiPart {
    pub fn new(
        carrier: AbiCarrier,
        byte_offset: u64,
        extent: u64,
        alignment: u64,
    ) -> Result<Self, AbiCoercionError> {
        if !carrier.is_valid()
            || extent == 0
            || extent > carrier.byte_size()
            || (matches!(carrier, AbiCarrier::Pointer(..)) && extent != carrier.byte_size())
            || !alignment.is_power_of_two()
            || !byte_offset.is_multiple_of(alignment)
        {
            return Err(AbiCoercionError);
        }
        Ok(Self {
            carrier,
            byte_offset,
            extent: NonZeroU64::new(extent).ok_or(AbiCoercionError)?,
            alignment: NonZeroU64::new(alignment).ok_or(AbiCoercionError)?,
        })
    }

    pub const fn carrier(self) -> AbiCarrier {
        self.carrier
    }
    pub const fn byte_offset(self) -> u64 {
        self.byte_offset
    }
    pub const fn extent(self) -> u64 {
        self.extent.get()
    }
    pub const fn alignment(self) -> u64 {
        self.alignment.get()
    }
}

/// Supported targets use one grouped carrier or two eightbytes. This also
/// makes an empty direct-parts convention unrepresentable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AbiCoercion {
    One(AbiPart),
    Two([AbiPart; 2]),
    /// AAPCS64 HFA parameter with an explicit spill-area alignment.
    StackAligned {
        part: AbiPart,
        alignment: NonZeroU64,
    },
}

impl AbiCoercion {
    pub const fn parts(&self) -> &[AbiPart] {
        match self {
            Self::One(part) | Self::StackAligned { part, .. } => std::slice::from_ref(part),
            Self::Two(parts) => parts,
        }
    }

    pub const fn stack_alignment(self) -> Option<NonZeroU64> {
        match self {
            Self::StackAligned { alignment, .. } => Some(alignment),
            Self::One(_) | Self::Two(_) => None,
        }
    }

    pub fn is_interface(self, size: u64, alignment: u64) -> bool {
        let Self::Two([object, table]) = self else {
            return false;
        };
        matches!(
            object.carrier(),
            AbiCarrier::Pointer(PointerKind::Managed, _)
        ) && matches!(
            table.carrier(),
            AbiCarrier::Pointer(PointerKind::Metadata, _)
        ) && object.byte_offset() == 0
            && object.alignment().max(table.alignment()) == alignment
            && object.extent().checked_next_multiple_of(table.alignment())
                == Some(table.byte_offset())
            && table
                .byte_offset()
                .checked_add(table.extent())
                .and_then(|end| end.checked_next_multiple_of(alignment))
                == Some(size)
    }

    pub fn validate_storage(self, size: u64, alignment: u64) -> Result<(), AbiCoercionError> {
        let mut end = 0;
        for part in self.parts() {
            if part.byte_offset < end || part.alignment() > alignment {
                return Err(AbiCoercionError);
            }
            end = part
                .byte_offset
                .checked_add(part.extent())
                .ok_or(AbiCoercionError)?;
            if end > size {
                return Err(AbiCoercionError);
            }
        }
        Ok(())
    }

    pub fn has_managed_pointer(self) -> bool {
        self.parts()
            .iter()
            .any(|part| matches!(part.carrier, AbiCarrier::Pointer(PointerKind::Managed, _)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbiCoercionError;

impl std::fmt::Display for AbiCoercionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ABI carrier or byte range is invalid")
    }
}
impl std::error::Error for AbiCoercionError {}

/// How the caller provides one indirect argument and aligns its actual source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IndirectPassing {
    ByValue { alignment: NonZeroU64 },
    CallerCopy { alignment: NonZeroU64 },
}

impl IndirectPassing {
    pub const fn alignment(self) -> NonZeroU64 {
        match self {
            Self::ByValue { alignment } | Self::CallerCopy { alignment } => alignment,
        }
    }
}
