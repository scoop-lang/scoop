//! A linear place and a borrowed element use the same checked offsets.
//! A GC reference never acquires a byte representation.
use super::*;
use crate::{
    LirType as T, StorageGeometryV1, StorageLayoutCursorV1, StoragePlacementPolicyV1,
    TypeInstanceShapeError as Error,
};

#[derive(Clone, Debug)]
pub struct BorrowLayout {
    pub element: LinearLayout,
    pub mutable: bool,
}
#[derive(Clone, Debug)]
pub struct LinearLayout {
    pub geometry: StorageGeometryV1,
    pub fields: Vec<LinearField>,
}
#[derive(Clone, Copy, Debug)]
pub struct LinearField {
    pub offset: u32,
    pub kind: Column,
}
impl LinearLayout {
    pub fn project(data: &'static TargetDataLayout, ty: &T) -> Result<Option<Self>, Error> {
        if let T::Aggregate(parts) = ty {
            let mut cursor = StorageLayoutCursorV1::new(data, StoragePlacementPolicyV1::Ordinary)?;
            let mut fields = vec![];
            for part in parts {
                let Some(child) = Self::project(data, part)? else {
                    return Ok(None);
                };
                let base = cursor.push(child.geometry)?.offset();
                for field in child.fields {
                    let offset = u32::try_from(base + u64::from(field.offset))
                        .map_err(|_| Error::SizeOverflow)?;
                    fields.push(LinearField { offset, ..field });
                }
            }
            return Ok(Some(Self {
                geometry: cursor.finish()?,
                fields,
            }));
        }
        let scalar = match ty {
            T::MachineScalar(_) => data.scalar_layout(crate::BackendScalarKind::I64),
            T::Ptr(crate::PointerKind::Raw) => data.data_pointer.layout(),
            T::Ptr(crate::PointerKind::Code) => data.code_pointer.layout(),
            _ => match data.value_scalar(ty) {
                Some(scalar) => scalar,
                None => return Ok(None),
            },
        };
        let geometry = StorageGeometryV1::new(data, scalar.size_bytes(), scalar.alignment_bytes())?;
        let kind = columns(ty).expect("linear scalar has one Wasm column")[0];
        Ok(Some(Self {
            geometry,
            fields: vec![LinearField { offset: 0, kind }],
        }))
    }
}
