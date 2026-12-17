//! A struct's first field is a module-local nominal type number. It
//! distinguishes source classes even when the engine merges their shapes.
use super::*;
use std::collections::BTreeSet;

pub(super) fn order(heap: &BTreeMap<TypeRef, &HeapLayout>) -> Result<Vec<TypeRef>, Error> {
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::with_capacity(heap.len());
    for &ty in heap.keys() {
        let mut chain = Vec::new();
        let mut next = Some(ty);
        while let Some(id) = next {
            if !seen.insert(id) {
                if chain.contains(&id) {
                    return Err(Error::ConflictingHeapType(id));
                }
                break;
            }
            chain.push(id);
            next = heap.get(&id).ok_or(Error::MissingHeapType(id))?.base;
        }
        ordered.extend(chain.into_iter().rev());
    }
    Ok(ordered)
}

impl Indices {
    pub(super) fn subtype(&self, layout: &HeapLayout) -> Result<enc::SubType, Error> {
        let mut fields = vec![enc::FieldType {
            element_type: enc::StorageType::Val(ValType::I32),
            mutable: false,
        }];
        for &ty in &layout.fields {
            fields.push(enc::FieldType {
                element_type: enc::StorageType::Val(self.ty(ty)?),
                mutable: true,
            });
        }
        Ok(enc::SubType {
            is_final: false,
            supertype_idxs: layout
                .base
                .into_iter()
                .map(|id| self.heap(id))
                .collect::<Result<_, _>>()?,
            composite_type: enc::CompositeType {
                inner: enc::CompositeInnerType::Struct(enc::StructType {
                    fields: fields.into_boxed_slice(),
                }),
                shared: false,
                descriptor: None,
                describes: None,
            },
        })
    }

    pub(super) fn construct<'b>(
        &self,
        body: &'b mut enc::Function,
        id: TypeRef,
        layout: &HeapLayout,
    ) -> Result<&'b mut enc::Function, Error> {
        let ty = self.heap(id)?;
        body.instruction(&Op::I32Const(self.nominal(id)?));
        for field in &layout.fields {
            self.zero(body, *field)?;
        }
        Ok(body.instruction(&Op::StructNew(ty)))
    }

    pub(super) fn zero(&self, body: &mut enc::Function, field: MemberType) -> Result<(), Error> {
        body.instruction(&match field {
            MemberType::I32 => Op::I32Const(0),
            MemberType::I64 => Op::I64Const(0),
            MemberType::F32 => Op::F32Const(0.0f32.into()),
            MemberType::F64 => Op::F64Const(0.0f64.into()),
            MemberType::Ref(r) => Op::RefNull(enc::HeapType::Concrete(self.heap(r.heap)?)),
        });
        Ok(())
    }

    pub(super) fn matches<'b>(
        &self,
        body: &'b mut enc::Function,
        heap: &BTreeMap<TypeRef, &HeapLayout>,
        target: TypeRef,
        local: u32,
    ) -> Result<&'b mut enc::Function, Error> {
        body.instruction(&Op::I32Const(0));
        for &ty in heap.keys() {
            let mut next = Some(ty);
            while let Some(current) = next {
                let layout = heap[&current];
                if current == target || layout.dispatch.contains_key(&target) {
                    body.instruction(&Op::LocalGet(local));
                    body.instruction(&Op::I32Const(self.nominal(ty)?));
                    body.instruction(&Op::I32Eq);
                    body.instruction(&Op::I32Or);
                    break;
                }
                next = layout.base;
            }
        }
        Ok(body)
    }
}
