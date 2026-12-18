use super::*;

impl<'a> Arrays for FunctionLowerer<'a, Wasm<'a>> {
    type ArrayId = lir::wasm::HeapTypeId;
    fn array_id(&self, id: mir::ClassId) -> Self::ArrayId {
        self.target
            .projection
            .heap_id(self.module, &mir::Type::Class(id))
    }
    fn allocate_array(
        &mut self,
        class: mir::ClassId,
        out: lir::TempId,
        allocation: lir::ArrayAllocation<Self::ArrayId>,
    ) {
        self.emit(Operation::ArrayAllocate {
            owner: self.array_id(class),
            out,
            allocation,
        });
    }
    fn array_access(
        &mut self,
        class: mir::ClassId,
        access: lir::ArrayAccess<lir::ArrayField>,
    ) -> StorageResult<()> {
        use lir::{ArrayAccess as A, ArrayField, wasm::ColumnStart};
        let owner = self.array_id(class);
        let access = match access {
            A::Len { out, operand } => A::Len { out, operand },
            A::Get { out, array, index } => A::Get { out, array, index },
            A::Set {
                array,
                index,
                value,
                field,
            } => {
                let (field, value) = if let Some(ArrayField(field)) = field {
                    let (_, element) = mir::array_type(self.module, &mir::Type::Class(class))
                        .ok_or(Invalid("missing array element"))?;
                    let ty = self.value_type(element);
                    if matches!(ty, lir::LirType::WasmRecord(_)) {
                        let source = self.new_temp(ty.clone());
                        self.emit(Operation::ArrayAccess {
                            owner,
                            access: A::Get {
                                out: source,
                                array,
                                index,
                            },
                        });
                        let out = self.new_temp(ty);
                        self.emit(Operation::ReplaceBytes {
                            out,
                            source: lir::Value::Temp(source),
                            field,
                            value,
                        });
                        (None, lir::Value::Temp(out))
                    } else {
                        (
                            Some(ColumnStart(
                                lir::wasm::field_start(
                                    self.target.projection.data,
                                    &ty,
                                    field as usize,
                                )
                                .map_err(Invalid)?,
                            )),
                            value,
                        )
                    }
                } else {
                    (None, value)
                };
                A::Set {
                    array,
                    index,
                    value,
                    field,
                }
            }
        };
        self.emit(Operation::ArrayAccess { owner, access });
        Ok(())
    }
}
