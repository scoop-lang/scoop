use super::*;
use std::collections::HashMap;

impl Indices {
    pub(super) fn arrays(
        &mut self,
        heap: &BTreeMap<TypeRef, &HeapLayout>,
        group: &mut Vec<enc::SubType>,
    ) -> Result<(), Error> {
        let mut arrays = HashMap::new();
        for (&id, layout) in heap {
            let Some(columns) = &layout.columns else {
                continue;
            };
            let mut physical = Vec::new();
            let mut extra = Vec::new();
            for &col in columns {
                let array = if let Some(&existing) = arrays.get(&col) {
                    existing
                } else {
                    let ty = index(group.len())?;
                    let element_type = match col {
                        Column::Byte => enc::StorageType::I8,
                        Column::Short => enc::StorageType::I16,
                        Column::Value(v) => enc::StorageType::Val(self.ty(v)?),
                    };
                    let field = enc::FieldType {
                        element_type,
                        mutable: true,
                    };
                    group.push(dispatch::final_type(enc::CompositeInnerType::Array(
                        enc::ArrayType(field),
                    )));
                    arrays.insert(col, ty);
                    ty
                };
                physical.push((array, !matches!(col, Column::Value(_))));
                let reference = enc::RefType {
                    nullable: false,
                    heap_type: enc::HeapType::Concrete(array),
                };
                extra.push(enc::FieldType {
                    element_type: enc::StorageType::Val(ValType::Ref(reference)),
                    mutable: false,
                });
            }
            let enc::CompositeInnerType::Struct(ty) =
                &mut group[self.heap(id)? as usize].composite_type.inner
            else {
                return Err(Error::ConflictingHeapType(id));
            };
            ty.fields = ty.fields.iter().copied().chain(extra).collect();
            self.columns.insert(id, physical);
        }
        Ok(())
    }

    pub(super) fn array_new<'b>(
        &self,
        body: &'b mut enc::Function,
        id: TypeRef,
        count: u32,
        layout: &HeapLayout,
    ) -> Result<&'b mut enc::Function, Error> {
        let ty = self.heap(id)?;
        body.instruction(&Op::I32Const(self.nominal(id)?));
        body.instruction(&Op::LocalGet(count));
        for &field in layout.fields.iter().skip(1) {
            self.zero(body, field)?;
        }
        for &(column, _) in self
            .columns
            .get(&id)
            .ok_or(Error::ConflictingHeapType(id))?
        {
            body.instruction(&Op::LocalGet(count))
                .instruction(&Op::I32WrapI64)
                .instruction(&Op::ArrayNewDefault(column));
        }
        Ok(body.instruction(&Op::StructNew(ty)))
    }

    pub(super) fn column<'b>(
        &self,
        body: &'b mut enc::Function,
        id: TypeRef,
        column: u32,
        layout: &HeapLayout,
    ) -> Result<&'b mut enc::Function, Error> {
        let offset = index(1 + layout.fields.len())?;
        Ok(body.instruction(&Op::StructGet {
            struct_type_index: self.heap(id)?,
            field_index: offset.checked_add(column).ok_or(Error::IndexOverflow)?,
        }))
    }

    pub(super) fn access<'b>(
        &self,
        body: &'b mut enc::Function,
        id: TypeRef,
        n: u32,
        part: &Fragment,
    ) -> Result<&'b mut enc::Function, Error> {
        let &(ty, packed) = self
            .columns
            .get(&id)
            .and_then(|cols| cols.get(n as usize))
            .ok_or(Error::ConflictingHeapType(id))?;
        Ok(body.instruction(&match part {
            Fragment::ArrayRead(..) if packed => Op::ArrayGetU(ty),
            Fragment::ArrayRead(..) => Op::ArrayGet(ty),
            Fragment::ArrayWrite(..) => Op::ArraySet(ty),
            Fragment::ArrayCopy(..) => Op::ArrayCopy {
                array_type_index_dst: ty,
                array_type_index_src: ty,
            },
            _ => unreachable!("non-array instruction"),
        }))
    }
}
