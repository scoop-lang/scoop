//! A single value order for function signatures, locals and GC arrays.
use super::*;
use crate::{LirType as T, PointerKind as P};

/// Each column is a GC array of scalar values or traced references.
/// A present, empty column list represents an array of zero-sized values.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Column<H = HeapTypeId> {
    Byte,
    Short,
    Value(Component<H>),
}
impl<H: Copy> Column<H> {
    /// Packed storage still produces a full i32 on the Wasm stack.
    pub fn component(self) -> Component<H> {
        match self {
            Self::Byte | Self::Short => Component::I32,
            Self::Value(c) => c,
        }
    }

    pub fn map<K>(self, f: impl FnOnce(H) -> K) -> Column<K> {
        match self {
            Self::Byte => Column::Byte,
            Self::Short => Column::Short,
            Self::Value(ty) => Column::Value(ty.map(f)),
        }
    }
}

fn address_component(pointer: crate::PointerRepresentation) -> Component {
    match pointer.carrier() {
        crate::InternalPointerCarrier::BitPreservingU32 => Component::I32,
        crate::InternalPointerCarrier::BitPreservingU64 => Component::I64,
    }
}

pub(super) fn scalar_column(data: &TargetDataLayout, ty: &T) -> Option<Column> {
    Some(match ty {
        T::I1 | T::I8 => Column::Byte,
        T::I16 => Column::Short,
        T::I32 => Column::Value(Component::I32),
        T::Ptr(P::Raw) => Column::Value(address_component(data.data_pointer)),
        T::Ptr(P::Code) => Column::Value(address_component(data.code_pointer)),
        T::I64 | T::MachineScalar(_) => Column::Value(Component::I64),
        T::F32 => Column::Value(Component::F32),
        T::F64 => Column::Value(Component::F64),
        T::EngineRef(r) => Column::Value(Component::Ref(*r)),
        _ => return None,
    })
}

fn visit(
    data: &TargetDataLayout,
    ty: &T,
    emit: &mut impl FnMut(Column),
) -> Result<(), &'static str> {
    match ty {
        T::Aggregate(parts) => {
            for part in parts {
                visit(data, part, emit)?;
            }
        }
        T::WasmRecord(record) => {
            for lane in record.lanes() {
                emit(lane.kind);
            }
        }
        _ => emit(
            scalar_column(data, ty)
                .ok_or("no Wasm component projection for a native physical type")?,
        ),
    }
    Ok(())
}

pub fn columns(data: &TargetDataLayout, ty: &T) -> Result<Vec<Column>, &'static str> {
    let mut out = Vec::new();
    visit(data, ty, &mut |column| out.push(column))?;
    Ok(out)
}

pub fn components(data: &TargetDataLayout, ty: &T) -> Result<Vec<Component>, &'static str> {
    let mut out = Vec::new();
    visit(data, ty, &mut |column| out.push(column.component()))?;
    Ok(out)
}

/// Validate the logical field even when the field itself has zero width.
pub fn field_start(data: &TargetDataLayout, ty: &T, field: usize) -> Result<u32, &'static str> {
    let T::Aggregate(fields) = ty else {
        return Err("field projection on a non-product");
    };
    if field >= fields.len() {
        return Err("invalid product field");
    }
    let mut start = 0u64;
    for part in &fields[..field] {
        visit(data, part, &mut |_| start += 1)?;
    }
    u32::try_from(start).map_err(|_| "Wasm field offset overflow")
}
