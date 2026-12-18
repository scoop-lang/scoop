//! Canonical transport for the Wasm layout section and relocatable code.
//! References keep their declared identity kind through decoding.
use super::*;
use crate::GcEffect;
use scoop_identity::{DecodedExactCallableSignature, DecodedPersistentId};
use scoop_wire::{
    Decoder, Encoder, WireDecode, WireEncode, WireError, WireErrorKind, cbor::EncodeError,
};
use std::collections::BTreeMap;

type Written = Result<(), EncodeError>;

fn error(d: &Decoder<'_>, kind: WireErrorKind) -> WireError {
    WireError::new(kind, d.path().clone(), Some(d.position()))
}

fn tuple(d: &mut Decoder<'_>, expected: u64) -> Result<(), WireError> {
    let actual = d.array()?;
    if actual != expected {
        return Err(error(d, WireErrorKind::InvalidLength { expected, actual }));
    }
    Ok(())
}

fn unknown(d: &Decoder<'_>, tag: u64) -> WireError {
    error(d, WireErrorKind::UnknownTag { tag })
}

fn sequence<T: WireEncode>(e: &mut Encoder, items: &[T]) -> Written {
    e.array(items.len() as u64)?;
    for value in items {
        value.encode(e)?;
    }
    Ok(())
}

fn table<K: WireEncode, V>(
    e: &mut Encoder,
    entries: &BTreeMap<K, V>,
    write: impl Fn(&mut Encoder, &V) -> Written,
) -> Written {
    e.array(entries.len() as u64)?;
    for (key, value) in entries {
        e.array(2)?;
        key.encode(e)?;
        write(e, value)?;
    }
    Ok(())
}

fn read_table<K: WireDecode + Ord, V>(
    d: &mut Decoder<'_>,
    read: impl Fn(&mut Decoder<'_>) -> Result<V, WireError>,
) -> Result<BTreeMap<K, V>, WireError> {
    let mut result = BTreeMap::new();
    for index in 0..d.array()? {
        d.index(index, |d| {
            tuple(d, 2)?;
            let key = K::decode(d)?;
            if let Some((previous, _)) = result.last_key_value()
                && previous >= &key
            {
                return Err(error(d, WireErrorKind::NonCanonicalCbor));
            }
            result.insert(key, read(d)?);
            Ok(())
        })?;
    }
    Ok(result)
}

impl WireEncode for MemberType {
    fn encode(&self, e: &mut Encoder) -> Written {
        let tag = match self {
            Self::I32 => 1,
            Self::I64 => 2,
            Self::F32 => 3,
            Self::F64 => 4,
            Self::Ref(r) => {
                e.array(2)?;
                e.unsigned(if r.nullable { 6 } else { 5 })?;
                return r.heap.encode(e);
            }
        };
        e.array(1)?;
        e.unsigned(tag)
    }
}

impl WireDecode for MemberType {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        let length = d.array()?;
        Ok(match (length, d.unsigned()?) {
            (1, 1) => Self::I32,
            (1, 2) => Self::I64,
            (1, 3) => Self::F32,
            (1, 4) => Self::F64,
            (2, tag @ (5 | 6)) => Self::Ref(HeapRef {
                heap: TypeRef::decode(d)?,
                nullable: tag == 6,
            }),
            (_, tag) => return Err(unknown(d, tag)),
        })
    }
}

fn types(d: &mut Decoder<'_>) -> Result<Vec<MemberType>, WireError> {
    d.decode_array(|d, _| MemberType::decode(d))
}

impl WireEncode for ValuePlan<TypeRef> {
    fn encode(&self, e: &mut Encoder) -> Written {
        e.array(2)?;
        e.unsigned(match self.conversion {
            Conversion::Identity => 0,
            Conversion::SignExtend8 => 1,
            Conversion::SignExtend16 => 2,
            Conversion::ZeroExtend8 => 3,
            Conversion::ZeroExtend16 => 4,
        })?;
        sequence(e, &self.components)
    }
}

impl WireDecode for ValuePlan<TypeRef> {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        tuple(d, 2)?;
        let conversion = match d.unsigned()? {
            0 => Conversion::Identity,
            1 => Conversion::SignExtend8,
            2 => Conversion::SignExtend16,
            3 => Conversion::ZeroExtend8,
            4 => Conversion::ZeroExtend16,
            tag => return Err(unknown(d, tag)),
        };
        Ok(Self {
            components: types(d)?,
            conversion,
        })
    }
}

impl WireEncode for Callable {
    fn encode(&self, e: &mut Encoder) -> Written {
        e.array(4)?;
        self.source.encode(e)?;
        e.unsigned(match self.effect {
            GcEffect::Managed => 1,
            GcEffect::NoGc => 2,
        })?;
        sequence(e, &self.abi.parameters)?;
        self.abi.result.encode(e)
    }
}

impl WireDecode for Callable {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        tuple(d, 4)?;
        let source = DecodedExactCallableSignature::decode(d)?;
        let effect = match d.unsigned()? {
            1 => GcEffect::Managed,
            2 => GcEffect::NoGc,
            tag => return Err(unknown(d, tag)),
        };
        let parameters = d.decode_array(|d, _| ValuePlan::decode(d))?;
        let result = ValuePlan::decode(d)?;
        Ok(Self {
            source,
            effect,
            abi: CallAbi { parameters, result },
        })
    }
}

impl WireEncode for Column<TypeRef> {
    fn encode(&self, e: &mut Encoder) -> Written {
        match self {
            Self::Byte => {
                e.array(1)?;
                e.unsigned(1)
            }
            Self::Short => {
                e.array(1)?;
                e.unsigned(2)
            }
            Self::Value(ty) => {
                e.array(2)?;
                e.unsigned(3)?;
                ty.encode(e)
            }
        }
    }
}
impl WireDecode for Column<TypeRef> {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        Ok(match (d.array()?, d.unsigned()?) {
            (1, 1) => Self::Byte,
            (1, 2) => Self::Short,
            (2, 3) => Self::Value(MemberType::decode(d)?),
            (_, tag) => return Err(unknown(d, tag)),
        })
    }
}
impl WireEncode for Interface {
    fn encode(&self, e: &mut Encoder) -> Written {
        e.array(7)?;
        sequence(e, &self.eager)?;
        table(e, &self.relations, |e, relation| {
            relation.encode_with(e, |operand, e| {
                e.array(u64::from(operand.is_some()))?;
                if let Some(ty) = operand {
                    ty.encode(e)?;
                }
                Ok(())
            })
        })?;
        table(e, &self.globals, |e, layout| {
            let len = match layout.storage {
                StaticStorage::Globals(_) => 1,
                StaticStorage::Linear { .. } => 3,
            };
            e.array(len + u64::from(matches!(layout.linkage, Linkage::Odr(_))))?;
            if let Linkage::Odr(group) = layout.linkage {
                group.encode(e)?;
            }
            match &layout.storage {
                StaticStorage::Globals(fields) => sequence(e, fields),
                StaticStorage::Linear { size, alignment } => {
                    e.unsigned(1)?;
                    e.unsigned((*size).into())?;
                    e.unsigned((*alignment).into())
                }
            }
        })?;
        match self.entry {
            None => e.array(0)?,
            Some(entry) => {
                e.array(1 + u64::from(entry.arguments.is_some()))?;
                entry.main.encode(e)?;
                if let Some(builder) = entry.arguments {
                    builder.encode(e)?;
                }
            }
        }
        table(e, &self.heap, |e, layout| {
            e.array(5)?;
            e.array(u64::from(layout.diagnostic_name.is_some()))?;
            if let Some(name) = &layout.diagnostic_name {
                e.text(name)?;
            }
            e.array(u64::from(layout.base.is_some()))?;
            if let Some(id) = layout.base {
                id.encode(e)?;
            }
            sequence(e, &layout.fields)?;
            e.array(u64::from(layout.columns.is_some()))?;
            if let Some(columns) = &layout.columns {
                sequence(e, columns)?;
            }
            table(e, &layout.dispatch, |e, methods| sequence(e, methods))
        })?;
        table(e, &self.definitions, |e, def| {
            match def.linkage {
                Linkage::Strong => e.array(1)?,
                Linkage::Odr(group) => {
                    e.array(2)?;
                    group.encode(e)?;
                }
            }
            def.callable.encode(e)
        })?;
        table(e, &self.imports, |e, callable| callable.encode(e))
    }
}

impl WireDecode for Interface {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        tuple(d, 7)?;
        let eager = d.decode_array(|d, _| BodyRef::decode(d))?;
        let relations = read_table(d, |d| {
            crate::TypeDescriptorRelations::decode_with(d, |d| match d.array()? {
                0 => Ok(None),
                1 => Ok(Some(TypeRef::decode(d)?)),
                tag => Err(unknown(d, tag)),
            })
        })?;
        let globals = read_table(d, |d| {
            let len = d.array()?;
            let linkage = match len {
                1 | 3 => Linkage::Strong,
                2 | 4 => Linkage::Odr(DecodedPersistentId::decode(d)?),
                tag => return Err(unknown(d, tag)),
            };
            let storage = if len > 2 {
                let tag = d.unsigned()?;
                if tag != 1 {
                    return Err(unknown(d, tag));
                }
                StaticStorage::Linear {
                    size: d.u32()?,
                    alignment: d.u32()?,
                }
            } else {
                StaticStorage::Globals(types(d)?)
            };
            Ok(StaticLayout { linkage, storage })
        })?;
        let entry = match d.array()? {
            0 => None,
            count @ (1 | 2) => Some(Entry {
                main: BodyRef::decode(d)?,
                arguments: (count == 2).then(|| BodyRef::decode(d)).transpose()?,
            }),
            tag => return Err(unknown(d, tag)),
        };
        let heap = read_table(d, |d| {
            tuple(d, 5)?;
            let diagnostic_name = match d.array()? {
                0 => None,
                1 => Some(d.text()?.to_owned()),
                tag => return Err(unknown(d, tag)),
            };
            let base = match d.array()? {
                0 => None,
                1 => Some(TypeRef::decode(d)?),
                tag => return Err(unknown(d, tag)),
            };
            let fields = types(d)?;
            let columns = match d.array()? {
                0 => None,
                1 => Some(d.decode_array(|d, _| Column::decode(d))?),
                tag => return Err(unknown(d, tag)),
            };
            let dispatch = read_table(d, |d| d.decode_array(|d, _| BodyRef::decode(d)))?;
            Ok(HeapLayout {
                diagnostic_name,
                base,
                fields,
                columns,
                dispatch,
            })
        })?;
        let definitions = read_table(d, |d| {
            let linkage = match d.array()? {
                1 => Linkage::Strong,
                2 => Linkage::Odr(DecodedPersistentId::decode(d)?),
                tag => return Err(unknown(d, tag)),
            };
            Ok(Definition {
                linkage,
                callable: Callable::decode(d)?,
            })
        })?;
        let imports = read_table(d, Callable::decode)?;
        Ok(Self {
            entry,
            eager,
            relations,
            globals,
            heap,
            definitions,
            imports,
        })
    }
}

impl WireEncode for Fragment {
    fn encode(&self, e: &mut Encoder) -> Written {
        match self {
            Self::Callback(op) => {
                e.array(2)?;
                e.unsigned(44)?;
                e.unsigned(*op as u64)
            }
            Self::CastNullable(id)
            | Self::Cast(id)
            | Self::ClassIndex(id)
            | Self::InterfaceTable(id) => {
                e.array(2)?;
                e.unsigned(match self {
                    Self::Cast(_) => 6,
                    Self::CastNullable(_) => 45,
                    Self::ClassIndex(_) => 7,
                    _ => 8,
                })?;
                id.encode(e)
            }
            Self::FunctionAddress(id) => {
                e.array(2)?;
                e.unsigned(34)?;
                id.encode(e)
            }
            Self::Indirect(signature) => {
                e.array(3)?;
                e.unsigned(35)?;
                sequence(e, &signature.parameters)?;
                signature.result.encode(e)
            }
            Self::Dispatch {
                view,
                slot,
                signature,
            } => {
                e.array(6)?;
                e.unsigned(10)?;
                e.unsigned(match view {
                    DispatchView::Virtual(_) => 1,
                    DispatchView::Interface(_) => 2,
                    DispatchView::Closure(_) => 3,
                })?;
                view.owner().encode(e)?;
                e.unsigned((*slot).into())?;
                sequence(e, &signature.parameters)?;
                signature.result.encode(e)
            }
            Self::Matches { target, local } => {
                e.array(3)?;
                e.unsigned(9)?;
                target.encode(e)?;
                e.unsigned((*local).into())
            }
            Self::PrintTrace { owner, local } => {
                e.array(3)?;
                e.unsigned(20)?;
                owner.encode(e)?;
                e.unsigned((*local).into())
            }
            Self::LiteralCopy(ty, bytes) => {
                e.array(3)?;
                e.unsigned(19)?;
                ty.encode(e)?;
                e.bytes(bytes)
            }
            Self::Constant(id) => {
                e.array(2)?;
                e.unsigned(18)?;
                id.encode(e)
            }
            Self::Bytes(bytes) => {
                e.array(2)?;
                e.unsigned(1)?;
                e.bytes(bytes)
            }
            Self::ArrayNew(id, i)
            | Self::Column(id, i)
            | Self::ArrayRead(id, i)
            | Self::ArrayWrite(id, i)
            | Self::ArrayCopy(id, i) => {
                e.array(3)?;
                e.unsigned(match self {
                    Self::ArrayNew(..) => 11,
                    Self::Column(..) => 12,
                    Self::ArrayRead(..) => 13,
                    Self::ArrayWrite(..) => 14,
                    _ => 15,
                })?;
                id.encode(e)?;
                e.unsigned((*i).into())
            }
            Self::StaticAddress(id)
            | Self::StaticGet(id)
            | Self::StaticSet(id)
            | Self::Enter(id)
            | Self::Finish(id, _)
            | Self::Cycle(id) => {
                e.array(2)?;
                e.unsigned(match self {
                    Self::StaticAddress(_) => 33,
                    Self::StaticGet(_) => 24,
                    Self::StaticSet(_) => 25,
                    Self::Enter(_) => 26,
                    Self::Finish(_, false) => 27,
                    Self::Finish(_, true) => 28,
                    _ => 29,
                })?;
                id.encode(e)
            }
            Self::ReserveLinear | Self::ReleaseLinear => {
                e.array(1)?;
                e.unsigned(if matches!(self, Self::ReserveLinear) {
                    31
                } else {
                    32
                })
            }
            Self::StackLoad | Self::StackStore | Self::StackAddress => {
                e.array(1)?;
                e.unsigned(match self {
                    Self::StackLoad => 41,
                    Self::StackStore => 42,
                    _ => 43,
                })
            }
            Self::C(symbol) => {
                e.array(2)?;
                e.unsigned(40)?;
                symbol.encode(e)
            }
            Self::Host(import) => {
                e.array(2)?;
                e.unsigned(30)?;
                e.unsigned(match import {
                    HostImport::Write => 1,
                    HostImport::Flush => 2,
                    HostImport::ArgCount => 3,
                    HostImport::ArgSize => 4,
                    HostImport::ArgRead => 5,
                    HostImport::Exit => 6,
                    HostImport::TestEvent => 7,
                })
            }
            Self::TaskLoad(id) | Self::TaskStore(id) | Self::ContextKey(id) => {
                e.array(2)?;
                e.unsigned(match self {
                    Self::TaskLoad(_) => 21,
                    Self::TaskStore(_) => 22,
                    _ => 23,
                })?;
                id.encode(e)
            }
            Self::Throw(id) | Self::Catch(id) => {
                e.array(2)?;
                e.unsigned(if matches!(self, Self::Throw(_)) {
                    16
                } else {
                    17
                })?;
                id.encode(e)
            }
            Self::StructNew(id) => {
                e.array(2)?;
                e.unsigned(2)?;
                id.encode(e)
            }
            Self::StructGet(id, index) | Self::StructSet(id, index) => {
                e.array(3)?;
                e.unsigned(if matches!(self, Self::StructGet(..)) {
                    3
                } else {
                    4
                })?;
                id.encode(e)?;
                e.unsigned((*index).into())
            }
            Self::Call(id) => {
                e.array(2)?;
                e.unsigned(5)?;
                id.encode(e)
            }
        }
    }
}

impl WireDecode for Fragment {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        Ok(match (d.array()?, d.unsigned()?) {
            (3, 20) => Self::PrintTrace {
                owner: TypeRef::decode(d)?,
                local: d.u32()?,
            },
            (3, 19) => Self::LiteralCopy(TypeRef::decode(d)?, d.owned_bytes()?),
            (2, 18) => Self::Constant(ConstantRef::decode(d)?),
            (2, 1) => Self::Bytes(d.owned_bytes()?),
            (2, 33) => Self::StaticAddress(StaticRef::decode(d)?),
            (2, 24) => Self::StaticGet(StaticRef::decode(d)?),
            (2, 25) => Self::StaticSet(StaticRef::decode(d)?),
            (2, 26) => Self::Enter(StaticRef::decode(d)?),
            (2, 27) => Self::Finish(StaticRef::decode(d)?, false),
            (2, 28) => Self::Finish(StaticRef::decode(d)?, true),
            (2, 29) => Self::Cycle(StaticRef::decode(d)?),
            (1, 31) => Self::ReserveLinear,
            (1, 32) => Self::ReleaseLinear,
            (2, 40) => Self::C(CRef::decode(d)?),
            (1, 41) => Self::StackLoad,
            (1, 42) => Self::StackStore,
            (1, 43) => Self::StackAddress,
            (2, 44) => {
                let tag = d.u32()?;
                Self::Callback(
                    *CallbackOp::ALL
                        .get(tag as usize)
                        .ok_or_else(|| unknown(d, tag.into()))?,
                )
            }
            (2, 45) => Self::CastNullable(TypeRef::decode(d)?),
            (2, 30) => Self::Host(match d.unsigned()? {
                1 => HostImport::Write,
                2 => HostImport::Flush,
                3 => HostImport::ArgCount,
                4 => HostImport::ArgSize,
                5 => HostImport::ArgRead,
                6 => HostImport::Exit,
                7 => HostImport::TestEvent,
                tag => return Err(unknown(d, tag)),
            }),
            (2, 21) => Self::TaskLoad(TypeRef::decode(d)?),
            (2, 22) => Self::TaskStore(TypeRef::decode(d)?),
            (2, 23) => Self::ContextKey(TypeRef::decode(d)?),
            (2, 16) => Self::Throw(TypeRef::decode(d)?),
            (2, 17) => Self::Catch(TypeRef::decode(d)?),
            (2, 2) => Self::StructNew(TypeRef::decode(d)?),
            (3, 11) => Self::ArrayNew(TypeRef::decode(d)?, d.u32()?),
            (3, 12) => Self::Column(TypeRef::decode(d)?, d.u32()?),
            (3, 13) => Self::ArrayRead(TypeRef::decode(d)?, d.u32()?),
            (3, 14) => Self::ArrayWrite(TypeRef::decode(d)?, d.u32()?),
            (3, 15) => Self::ArrayCopy(TypeRef::decode(d)?, d.u32()?),
            (3, 3) => Self::StructGet(TypeRef::decode(d)?, d.u32()?),
            (3, 4) => Self::StructSet(TypeRef::decode(d)?, d.u32()?),
            (2, 34) => Self::FunctionAddress(BodyRef::decode(d)?),
            (3, 35) => Self::Indirect(Box::new(CallAbi {
                parameters: d.decode_array(|d, _| ValuePlan::decode(d))?,
                result: ValuePlan::decode(d)?,
            })),
            (2, 5) => Self::Call(BodyRef::decode(d)?),
            (2, 6) => Self::Cast(TypeRef::decode(d)?),
            (2, 7) => Self::ClassIndex(TypeRef::decode(d)?),
            (2, 8) => Self::InterfaceTable(TypeRef::decode(d)?),
            (6, 10) => {
                let view = match d.unsigned()? {
                    1 => DispatchView::Virtual(TypeRef::decode(d)?),
                    2 => DispatchView::Interface(TypeRef::decode(d)?),
                    3 => DispatchView::Closure(TypeRef::decode(d)?),
                    tag => return Err(unknown(d, tag)),
                };
                let slot = d.u32()?;
                let parameters = d.decode_array(|d, _| ValuePlan::decode(d))?;
                let result = ValuePlan::decode(d)?;
                Self::Dispatch {
                    view,
                    slot,
                    signature: Box::new(CallAbi { parameters, result }),
                }
            }
            (3, 9) => Self::Matches {
                target: TypeRef::decode(d)?,
                local: d.u32()?,
            },
            (_, tag) => return Err(unknown(d, tag)),
        })
    }
}

impl WireEncode for Code {
    fn encode(&self, e: &mut Encoder) -> Written {
        e.array(4)?;
        table(e, &self.c_signatures, |e, abi| {
            e.array(2)?;
            sequence(e, &abi.parameters)?;
            abi.result.encode(e)
        })?;
        table(e, &self.globals, |e, init| {
            let (unit, values) = match init {
                StaticImage::Globals { unit, values } => (unit, values),
                StaticImage::Linear(bytes) => {
                    e.array(1)?;
                    return e.bytes(bytes);
                }
            };
            e.array(2)?;
            e.array(u64::from(unit.is_some()))?;
            if let Some(name) = unit {
                e.text(name)?;
            }
            e.array(values.len() as u64)?;
            for value in values {
                e.array(2)?;
                match value {
                    StaticValue::Bits(bits) => {
                        e.unsigned(1)?;
                        e.unsigned(*bits)?;
                    }
                    StaticValue::Constant(id) => {
                        e.unsigned(2)?;
                        id.encode(e)?;
                    }
                }
            }
            Ok(())
        })?;
        table(e, &self.constants, |e, constant| {
            e.array(3)?;
            constant.owner.encode(e)?;
            match &constant.data {
                ConstantData::Bytes(bytes) => {
                    e.unsigned(1)?;
                    e.bytes(bytes)
                }
                ConstantData::Files(files) => {
                    e.unsigned(2)?;
                    e.array(files.len() as u64)?;
                    for (path, bytes) in files {
                        e.array(2)?;
                        path.encode(e)?;
                        bytes.encode(e)?;
                    }
                    Ok(())
                }
            }
        })?;
        table(e, &self.functions, |e, function| {
            e.array(2)?;
            sequence(e, &function.locals)?;
            sequence(e, &function.code)
        })
    }
}

impl WireDecode for Code {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        tuple(d, 4)?;
        let c_signatures = read_table(d, |d| {
            tuple(d, 2)?;
            Ok(CallAbi {
                parameters: d.decode_array(|d, _| ValuePlan::decode(d))?,
                result: ValuePlan::decode(d)?,
            })
        })?;
        let globals = read_table(d, |d| {
            match d.array()? {
                1 => return Ok(StaticImage::Linear(d.owned_bytes()?)),
                2 => {}
                tag => return Err(unknown(d, tag)),
            }
            let unit = match d.array()? {
                0 => None,
                1 => Some(d.text()?.to_owned()),
                tag => return Err(unknown(d, tag)),
            };
            let values = d.decode_array(|d, _| {
                tuple(d, 2)?;
                Ok(match d.unsigned()? {
                    1 => StaticValue::Bits(d.unsigned()?),
                    2 => StaticValue::Constant(ConstantRef::decode(d)?),
                    tag => return Err(unknown(d, tag)),
                })
            })?;
            Ok(StaticImage::Globals { unit, values })
        })?;
        let constants = read_table(d, |d| {
            tuple(d, 3)?;
            let owner = TypeRef::decode(d)?;
            let data = match d.unsigned()? {
                1 => ConstantData::Bytes(d.owned_bytes()?),
                2 => ConstantData::Files(d.decode_array(|d, _| {
                    tuple(d, 2)?;
                    Ok((ConstantRef::decode(d)?, ConstantRef::decode(d)?))
                })?),
                tag => return Err(unknown(d, tag)),
            };
            Ok(Constant { owner, data })
        })?;
        let functions = read_table(d, |d| {
            tuple(d, 2)?;
            let locals = types(d)?;
            let code = d.decode_array(|d, _| Fragment::decode(d))?;
            Ok(FunctionMember { locals, code })
        })?;
        Ok(Self {
            c_signatures,
            functions,
            globals,
            constants,
        })
    }
}
