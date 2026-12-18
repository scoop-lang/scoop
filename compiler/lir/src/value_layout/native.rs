//! Physical byte placement shared by lowering, scans and constant images.
use crate::{
    EnumDefs, EnumRepr, LirTargetProfile, LirType, StorageGeometryV1 as Geometry,
    StorageLayoutCursorV1, StoragePlacementPolicyV1, StructDefs, TypeInstanceShapeError as Error,
};

impl EnumRepr {
    pub fn size_align(&self, target: LirTargetProfile) -> (u64, u64) {
        match self {
            Self::Niche { kind, .. } => kind.layout(target),
            Self::Tagged { size, align, .. } => (*size, *align),
            Self::Integral { kind, .. } => {
                let layout = target.integer_layout(*kind);
                (layout.size_bytes(), layout.alignment_bytes())
            }
        }
    }
}

impl LirTargetProfile {
    pub fn native_geometry(
        self,
        ty: &LirType,
        structs: &StructDefs,
        enums: &EnumDefs,
    ) -> Result<Geometry, Error> {
        let data = self.data_layout();
        let (size, alignment) = match ty {
            LirType::Interface => return Ok(self.interface_layout().storage),
            LirType::Aggregate(fields) => {
                let mut cursor =
                    StorageLayoutCursorV1::new(data, StoragePlacementPolicyV1::Ordinary)?;
                for field in fields {
                    cursor.push(self.native_geometry(field, structs, enums)?)?;
                }
                return cursor.finish();
            }
            LirType::Struct(id) => {
                if id.into_raw().into_u32() as usize >= structs.len() {
                    return Err(Error::UnknownStruct);
                }
                (structs[*id].size, structs[*id].align)
            }
            LirType::Enum(id) => {
                if id.into_raw().into_u32() as usize >= enums.len() {
                    return Err(Error::UnknownEnum);
                }
                enums[*id].repr.size_align(self)
            }
            LirType::Ptr(kind) => {
                let layout = self.pointer_layout(*kind);
                (layout.size_bytes(), layout.alignment_bytes())
            }
            _ => {
                let layout = data.value_scalar(ty).ok_or(Error::NonNativeStorage)?;
                (layout.size_bytes(), layout.alignment_bytes())
            }
        };
        Geometry::new(data, size, alignment)
    }

    pub fn native_field_offsets(
        self,
        fields: &[LirType],
        structs: &StructDefs,
        enums: &EnumDefs,
    ) -> Result<Vec<u64>, Error> {
        let mut cursor =
            StorageLayoutCursorV1::new(self.data_layout(), StoragePlacementPolicyV1::Ordinary)?;
        fields
            .iter()
            .map(|ty| {
                Ok(cursor
                    .push(self.native_geometry(ty, structs, enums)?)?
                    .offset())
            })
            .collect()
    }
}
