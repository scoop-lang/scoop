use super::*;
use scoop_wire::cbor::EncodeError;
use scoop_wire::{Decoder, Encoder, WireDecode, WireEncode, WireError, WireErrorKind};

fn invalid(d: &Decoder<'_>, kind: WireErrorKind) -> WireError {
    WireError::new(kind, d.path().clone(), Some(d.position()))
}

fn flag(d: &mut Decoder<'_>) -> Result<bool, WireError> {
    match d.unsigned()? {
        0 => Ok(false),
        1 => Ok(true),
        tag => Err(invalid(d, WireErrorKind::UnknownTag { tag })),
    }
}

fn tuple(d: &mut Decoder<'_>, expected: u64) -> Result<(), WireError> {
    let actual = d.array()?;
    if actual != expected {
        return Err(invalid(
            d,
            WireErrorKind::InvalidLength { expected, actual },
        ));
    }
    Ok(())
}

fn sequence<T: WireEncode>(e: &mut Encoder, values: &[T]) -> Result<(), EncodeError> {
    e.array(values.len() as u64)?;
    for value in values {
        value.encode(e)?;
    }
    Ok(())
}

impl WireEncode for Parameter {
    fn encode(&self, e: &mut Encoder) -> Result<(), EncodeError> {
        e.unsigned(u64::from(self.0))
    }
}

impl WireDecode for Parameter {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        d.u32().map(Self)
    }
}

impl<L: WireEncode> WireEncode for Region<L> {
    fn encode(&self, e: &mut Encoder) -> Result<(), EncodeError> {
        e.map(1)?;
        match self {
            Self::Markers => {
                e.field(1)?;
                e.array(0)
            }
            Self::Bindings => {
                e.field(2)?;
                e.array(0)
            }
            Self::Family(path) => {
                e.field(3)?;
                sequence(e, path)
            }
            Self::Marker(label) => {
                e.field(4)?;
                label.encode(e)
            }
            Self::Binding(label) => {
                e.field(5)?;
                label.encode(e)
            }
            Self::Exact(path) => {
                e.field(6)?;
                sequence(e, path)
            }
        }
    }
}

impl<L: WireDecode> WireDecode for Region<L> {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        d.expect_map(1)?;
        match d.peek_field()? {
            1 => d.field(1, |d| tuple(d, 0).map(|()| Self::Markers)),
            2 => d.field(2, |d| tuple(d, 0).map(|()| Self::Bindings)),
            3 => d.field(3, |d| d.decode_array(|d, _| L::decode(d)).map(Self::Family)),
            4 => d.field(4, L::decode).map(Self::Marker),
            5 => d.field(5, L::decode).map(Self::Binding),
            6 => d.field(6, |d| d.decode_array(|d, _| L::decode(d)).map(Self::Exact)),
            tag => Err(invalid(d, WireErrorKind::UnknownTag { tag })),
        }
    }
}

impl<L: WireEncode> WireEncode for Fixed<L> {
    fn encode(&self, e: &mut Encoder) -> Result<(), EncodeError> {
        e.array(self.cases.len() as u64)?;
        for case in &self.cases {
            e.array(2)?;
            e.array(case.tests.len() as u64)?;
            for (region, positive) in &case.tests {
                e.array(2)?;
                region.encode(e)?;
                e.unsigned(u64::from(*positive))?;
            }
            sequence(e, &case.boundaries)?;
        }
        Ok(())
    }
}

impl<L: WireDecode> WireDecode for Fixed<L> {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        let cases = d.decode_array(|d, _| {
            tuple(d, 2)?;
            Ok(Case {
                tests: d.decode_array(|d, _| {
                    tuple(d, 2)?;
                    Ok((Region::decode(d)?, flag(d)?))
                })?,
                boundaries: d.decode_array(|d, _| Region::decode(d))?,
            })
        })?;
        Ok(Self { cases })
    }
}

fn encode_inputs<L: WireEncode, P: WireEncode>(
    e: &mut Encoder,
    inputs: &[(P, Fixed<L>)],
) -> Result<(), EncodeError> {
    e.array(inputs.len() as u64)?;
    for (param, mask) in inputs {
        e.array(2)?;
        param.encode(e)?;
        mask.encode(e)?;
    }
    Ok(())
}

fn decode_inputs<L: WireDecode, P: WireDecode>(
    d: &mut Decoder<'_>,
) -> Result<Vec<(P, Fixed<L>)>, WireError> {
    d.decode_array(|d, _| {
        tuple(d, 2)?;
        Ok((P::decode(d)?, Fixed::decode(d)?))
    })
}

impl<L: WireEncode, P: WireEncode> WireEncode for Row<L, P> {
    fn encode(&self, e: &mut Encoder) -> Result<(), EncodeError> {
        e.map(3)?;
        e.field(1)?;
        self.constant.encode(e)?;
        e.field(2)?;
        encode_inputs(e, &self.pass)?;
        e.field(3)?;
        e.array(self.emit.len() as u64)?;
        for (param, trigger, output) in &self.emit {
            e.array(3)?;
            param.encode(e)?;
            trigger.encode(e)?;
            output.encode(e)?;
        }
        Ok(())
    }
}

impl<L: WireDecode, P: WireDecode> WireDecode for Row<L, P> {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        d.expect_map(3)?;
        Ok(Self {
            constant: d.field(1, Fixed::decode)?,
            pass: d.field(2, decode_inputs)?,
            emit: d.field(3, |d| {
                d.decode_array(|d, _| {
                    tuple(d, 3)?;
                    Ok((P::decode(d)?, Fixed::decode(d)?, Fixed::decode(d)?))
                })
            })?,
        })
    }
}

impl<L: WireEncode, P: WireEncode> WireEncode for Condition<L, P> {
    fn encode(&self, e: &mut Encoder) -> Result<(), EncodeError> {
        e.map(2)?;
        e.field(1)?;
        e.unsigned(u64::from(self.unconditional))?;
        e.field(2)?;
        encode_inputs(e, &self.hits)
    }
}

impl<L: WireDecode, P: WireDecode> WireDecode for Condition<L, P> {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        d.expect_map(2)?;
        Ok(Self {
            unconditional: d.field(1, flag)?,
            hits: d.field(2, decode_inputs)?,
        })
    }
}

impl<L: WireEncode> WireEncode for Value<L> {
    fn encode(&self, e: &mut Encoder) -> Result<(), EncodeError> {
        e.map(1)?;
        match self {
            Self::Plain => {
                e.field(1)?;
                e.array(0)
            }
            Self::Function {
                row,
                params,
                result,
            } => {
                e.field(2)?;
                e.array(3)?;
                row.encode(e)?;
                sequence(e, params)?;
                result.encode(e)
            }
            Self::Instance { arguments, rows } => {
                e.field(5)?;
                e.array(2)?;
                arguments.encode(e)?;
                sequence(e, rows)
            }
            Self::Invariant(values) => {
                e.field(4)?;
                sequence(e, values)
            }
            Self::Group(values) => {
                e.field(3)?;
                sequence(e, values)
            }
        }
    }
}

impl<L: WireDecode> WireDecode for Value<L> {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        d.expect_map(1)?;
        match d.peek_field()? {
            1 => d.field(1, |d| tuple(d, 0).map(|()| Self::Plain)),
            2 => d.field(2, |d| {
                tuple(d, 3)?;
                Ok(Self::Function {
                    row: Row::decode(d)?,
                    params: d.decode_array(|d, _| Self::decode(d))?,
                    result: Box::new(Self::decode(d)?),
                })
            }),
            5 => d.field(5, |d| {
                tuple(d, 2)?;
                Ok(Self::Instance {
                    arguments: Box::new(Self::decode(d)?),
                    rows: d.decode_array(|d, _| Row::decode(d))?,
                })
            }),
            4 => d.field(4, |d| {
                d.decode_array(|d, _| Self::decode(d)).map(Self::Invariant)
            }),
            3 => d.field(3, |d| {
                d.decode_array(|d, _| Self::decode(d)).map(Self::Group)
            }),
            tag => Err(invalid(d, WireErrorKind::UnknownTag { tag })),
        }
    }
}

impl<L: WireEncode> WireEncode for Contract<L> {
    fn encode(&self, e: &mut Encoder) -> Result<(), EncodeError> {
        e.map(7 + u64::from(!self.binding_access.is_empty()))?;
        e.field(1)?;
        sequence(e, &self.params)?;
        e.field(2)?;
        self.result.encode(e)?;
        e.field(3)?;
        self.row.encode(e)?;
        e.field(4)?;
        self.normal.encode(e)?;
        e.field(5)?;
        sequence(e, &self.bounds)?;
        e.field(6)?;
        sequence(e, &self.requirements)?;
        if !self.binding_access.is_empty() {
            e.field(7)?;
            e.array(self.binding_access.len() as u64)?;
            for access in &self.binding_access {
                e.unsigned(u64::from(access.read) | (u64::from(access.write) << 1))?;
            }
        }
        e.field(8)?;
        e.unsigned(u64::from(self.receiver_rows))
    }
}

impl<L: WireDecode> WireDecode for Contract<L> {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        let fields = d.map()?;
        if !matches!(fields, 7 | 8) {
            return Err(invalid(
                d,
                WireErrorKind::InvalidLength {
                    expected: 7,
                    actual: fields,
                },
            ));
        }
        Ok(Self {
            params: d.field(1, |d| d.decode_array(|d, _| Value::decode(d)))?,
            result: d.field(2, Value::decode)?,
            row: d.field(3, Row::decode)?,
            normal: d.field(4, Condition::decode)?,
            bounds: d.field(5, |d| d.decode_array(|d, _| Fixed::decode(d)))?,
            requirements: d.field(6, |d| d.decode_array(|d, _| Row::decode(d)))?,
            binding_access: if fields == 8 {
                d.field(7, |d| {
                    let accesses = d.decode_array(|d, _| {
                        let tag = d.unsigned()?;
                        if tag > 3 {
                            return Err(invalid(d, WireErrorKind::UnknownTag { tag }));
                        }
                        Ok(BindingAccess {
                            read: tag & 1 != 0,
                            write: tag & 2 != 0,
                        })
                    })?;
                    if accesses
                        .last()
                        .is_none_or(|access| !access.read && !access.write)
                    {
                        return Err(invalid(d, WireErrorKind::NonCanonicalCbor));
                    }
                    Ok(accesses)
                })?
            } else {
                Vec::new()
            },
            receiver_rows: d.field(8, |d| d.u32())?,
        })
    }
}
