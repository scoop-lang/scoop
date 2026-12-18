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
}

use lir::TypeDescriptorRelations as Relation;
use std::borrow::Cow;

/// All logical types may participate in nested signature tests. Only reachable
/// heap types have nominal numbers in the generated module.
pub(super) struct TypeTests<'a> {
    layouts: &'a BTreeMap<TypeRef, Cow<'a, HeapLayout>>,
    relations: BTreeMap<TypeRef, &'a Relation<Option<TypeRef>>>,
    accepted: BTreeMap<TypeRef, Vec<i32>>,
}

impl<'a> TypeTests<'a> {
    pub(super) fn new(
        objects: &'a [Members],
        layouts: &'a BTreeMap<TypeRef, Cow<'a, HeapLayout>>,
    ) -> Result<Self, Error> {
        let mut relations = BTreeMap::new();
        for object in objects {
            for (&id, relation) in &object.interface.relations {
                if let Some(previous) = relations.insert(id, relation)
                    && previous != relation
                {
                    return Err(Error::ConflictingHeapType(id));
                }
            }
        }
        Ok(Self {
            layouts,
            relations,
            accepted: BTreeMap::new(),
        })
    }

    fn conforms(
        &self,
        source: Option<TypeRef>,
        target: Option<TypeRef>,
        visiting: &mut BTreeSet<(TypeRef, TypeRef)>,
    ) -> Result<bool, Error> {
        let Some(target) = target else {
            return Ok(true);
        };
        let Some(source) = source else {
            return Ok(false);
        };
        if source == target || matches!(self.relations.get(&source), Some(Relation::Bottom)) {
            return Ok(true);
        }
        if !visiting.insert((source, target)) {
            return Err(Error::ConflictingHeapType(source));
        }
        let result = self.compare(source, target, visiting);
        visiting.remove(&(source, target));
        result
    }

    fn compare(
        &self,
        source: TypeRef,
        target: TypeRef,
        visiting: &mut BTreeSet<(TypeRef, TypeRef)>,
    ) -> Result<bool, Error> {
        let from = self.relations.get(&source).copied();
        let to = self.relations.get(&target).copied();
        if let (
            Some(Relation::Signature {
                is_suspend: left,
                parameters: a,
                result: x,
            }),
            Some(Relation::Signature {
                is_suspend: right,
                parameters: b,
                result: y,
            }),
        ) = (from, to)
        {
            if left != right || a.len() != b.len() {
                return Ok(false);
            }
            for (&param, &argument) in a.iter().zip(b) {
                if !self.conforms(argument, param, visiting)? {
                    return Ok(false);
                }
            }
            return self.conforms(*x, *y, visiting);
        }

        let layout = self
            .layouts
            .get(&source)
            .ok_or(Error::MissingHeapType(source))?;
        // The erased invoke bridge is callable on every closure of this arity.
        // Only an interface entry is evidence of nominal conformance.
        if matches!(to, Some(Relation::Interface { .. })) && layout.dispatch.contains_key(&target) {
            return Ok(true);
        }
        if let Some(Relation::Interface { parents }) = from {
            for &parent in parents {
                if self.conforms(parent, Some(target), visiting)? {
                    return Ok(true);
                }
            }
        }
        match layout.base {
            Some(parent) => self.conforms(Some(parent), Some(target), visiting),
            None => Ok(false),
        }
    }

    pub(super) fn emit<'b>(
        &mut self,
        body: &'b mut enc::Function,
        indices: &Indices,
        target: TypeRef,
        local: u32,
    ) -> Result<&'b mut enc::Function, Error> {
        if !self.accepted.contains_key(&target) {
            let mut matches = Vec::new();
            let mut visiting = BTreeSet::new();
            for (&ty, &number) in &indices.nominal {
                if self.conforms(Some(ty), Some(target), &mut visiting)? {
                    matches.push(number as i32);
                }
            }
            self.accepted.insert(target, matches);
        }
        body.instruction(&Op::I32Const(0));
        for &number in &self.accepted[&target] {
            body.instruction(&Op::LocalGet(local));
            body.instruction(&Op::I32Const(number));
            body.instruction(&Op::I32Eq);
            body.instruction(&Op::I32Or);
        }
        Ok(body)
    }
}
