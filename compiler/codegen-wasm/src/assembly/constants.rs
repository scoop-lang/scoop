//! Immutable byte objects and file tables are initialized from passive data
//! once per instance. No host import or user initializer runs here.
use super::*;

impl Indices {
    pub(super) fn constant<'b>(
        &self,
        body: &'b mut enc::Function,
        id: ConstantRef,
    ) -> Result<&'b mut enc::Function, Error> {
        let slot = *self.constants.get(&id).ok_or(Error::MissingConstant(id))?;
        Ok(body
            .instruction(&Op::GlobalGet(slot))
            .instruction(&Op::RefAsNonNull))
    }

    pub(super) fn initialize_constants(
        &self,
        constants: &BTreeMap<ConstantRef, &Constant>,
        heap: &BTreeMap<TypeRef, &HeapLayout>,
        globals: &mut enc::GlobalSection,
        data: &mut enc::DataSection,
    ) -> Result<enc::Function, Error> {
        let mut body = enc::Function::new([]);
        for constant in constants.values() {
            let ty = enc::HeapType::Concrete(self.heap(constant.owner)?);
            let val_type = ValType::Ref(enc::RefType {
                heap_type: ty,
                nullable: true,
            });
            globals.global(
                enc::GlobalType {
                    val_type,
                    mutable: true,
                    shared: false,
                },
                &enc::ConstExpr::ref_null(ty),
            );
        }
        for files in [false, true] {
            for (&symbol, constant) in constants {
                if files != matches!(constant.data, ConstantData::Files(_)) {
                    continue;
                }
                let id = constant.owner;
                let ty = self.heap(id)?;
                let columns = self
                    .columns
                    .get(&id)
                    .ok_or(Error::ConflictingHeapType(id))?;
                let length = index(match &constant.data {
                    ConstantData::Bytes(bytes) => bytes.len(),
                    ConstantData::Files(entries) => entries.len(),
                })?;
                body.instruction(&Op::I32Const(ty as i32))
                    .instruction(&Op::I64Const(length.into()));
                for &field in heap[&id].fields.iter().skip(1) {
                    self.zero(&mut body, field)?;
                }
                match &constant.data {
                    ConstantData::Bytes(bytes) => {
                        let &[(column, true)] = columns.as_slice() else {
                            return Err(Error::ConflictingHeapType(id));
                        };
                        let segment = data.len();
                        data.passive(bytes.iter().copied());
                        body.instruction(&Op::I32Const(0))
                            .instruction(&Op::I32Const(length as i32));
                        body.instruction(&Op::ArrayNewData {
                            array_type_index: column,
                            array_data_index: segment,
                        });
                        body.instruction(&Op::DataDrop(segment));
                    }
                    ConstantData::Files(entries) => {
                        if columns.len() != 2 {
                            return Err(Error::ConflictingHeapType(id));
                        }
                        for &(column, _) in columns {
                            body.instruction(&Op::I32Const(length as i32))
                                .instruction(&Op::ArrayNewDefault(column));
                        }
                        body.instruction(&Op::StructNew(ty))
                            .instruction(&Op::GlobalSet(self.constants[&symbol]));
                        for (i, &(path, bytes)) in entries.iter().enumerate() {
                            for (n, item) in [path, bytes].into_iter().enumerate() {
                                let Some(Constant {
                                    data: ConstantData::Bytes(_),
                                    ..
                                }) = constants.get(&item).copied()
                                else {
                                    return Err(Error::ConflictingConstant(item));
                                };
                                self.constant(&mut body, symbol)?;
                                self.column(&mut body, id, index(n)?, heap[&id])?;
                                body.instruction(&Op::I32Const(index(i)? as i32));
                                self.constant(&mut body, item)?;
                                body.instruction(&Op::ArraySet(columns[n].0));
                            }
                        }
                        continue;
                    }
                }
                body.instruction(&Op::StructNew(ty))
                    .instruction(&Op::GlobalSet(self.constants[&symbol]));
            }
        }
        body.instruction(&Op::End);
        Ok(body)
    }
}
