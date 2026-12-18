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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LinearField {
    pub offset: u32,
    pub width: u8,
    pub kind: Column,
}
impl LinearLayout {
    pub fn project(data: &'static TargetDataLayout, ty: &T) -> Result<Option<Self>, Error> {
        if let T::WasmRecord(record) = ty {
            let geometry =
                StorageGeometryV1::new(data, record.size.into(), record.alignment.into())?;
            return Ok(Some(Self {
                geometry,
                fields: record.lanes().collect(),
            }));
        }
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
        let kind = columns::scalar_column(data, ty).expect("linear scalar has one Wasm column");
        Ok(Some(Self {
            geometry,
            fields: vec![LinearField {
                offset: 0,
                width: scalar.size_bytes() as u8,
                kind,
            }],
        }))
    }
}

/// Fields are indexed in declaration order. Each component's offset already
/// includes its containing field placement, including packed/unaligned fields.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ByteRecord {
    pub size: u32,
    pub alignment: u32,
    pub fields: Vec<Vec<LinearField>>,
}
impl ByteRecord {
    pub fn lanes(&self) -> impl Iterator<Item = LinearField> + '_ {
        (0..self.size).step_by(8).map(|offset| {
            let width = (self.size - offset).min(8) as u8;
            let kind = Column::Value(if width > 4 {
                Component::I64
            } else {
                Component::I32
            });
            LinearField {
                offset,
                width,
                kind,
            }
        })
    }

    pub fn declared(
        data: &'static TargetDataLayout,
        fields: Vec<T>,
        policy: StoragePlacementPolicyV1,
    ) -> Result<T, Error> {
        let mut layouts = Vec::with_capacity(fields.len());
        for field in &fields {
            let Some(layout) = LinearLayout::project(data, field)? else {
                return Ok(T::Aggregate(fields));
            };
            layouts.push(layout);
        }
        let shapes = layouts.iter().map(|l| l.geometry).collect::<Vec<_>>();
        let layout = crate::DeclaredStructGeometry::new(data, policy, &shapes)?;
        // Ordinary dense records can use their original scalar lanes directly.
        let mut cursor = 0;
        if policy == StoragePlacementPolicyV1::Ordinary
            && layout.fields.iter().zip(&shapes).all(|(placement, shape)| {
                let dense = placement.offset() == cursor || shape.size() == 0;
                cursor += shape.size();
                dense
            })
            && cursor == layout.storage.size()
        {
            return Ok(T::Aggregate(fields));
        }
        let fields = layouts
            .into_iter()
            .zip(&layout.fields)
            .map(|(mut field, placement)| {
                for part in &mut field.fields {
                    part.offset = u32::try_from(placement.offset() + u64::from(part.offset))
                        .map_err(|_| Error::SizeOverflow)?;
                }
                Ok(field.fields)
            })
            .collect::<Result<_, Error>>()?;
        Ok(T::WasmRecord(std::sync::Arc::new(Self {
            size: layout
                .storage
                .size()
                .try_into()
                .map_err(|_| Error::SizeOverflow)?,
            alignment: layout
                .storage
                .alignment()
                .get()
                .try_into()
                .map_err(|_| Error::SizeOverflow)?,
            fields,
        })))
    }
}
