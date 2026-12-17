use super::*;

pub(super) struct ByteWrite<A> {
    pub profile: lir::CopySizeProfile,
    pub source: lir::ByteCopySource<A>,
    pub target: lir::Value,
    pub start: lir::Value,
    pub array_type: A,
}

impl<'a, T> FunctionLowerer<'a, T>
where
    Self: Operations<'a>,
{
    pub(super) fn lower_string_copy(
        &mut self,
        operation: &mir::StringCopyOperation<mir::Expr>,
        result: &mir::Type,
        site: Option<&mir::ProfileMarker>,
    ) -> StorageResult<lir::Value> {
        use lir::StringCopySource as Source;
        use mir::StringCopyOperation as Copy;
        let profile = site.filter(|_| operation.dynamic_write()).map_or(
            lir::CopySizeProfile::None,
            |marker| {
                let meta = &self.module.meta.profiling;
                let counter = marker.resolve(meta);
                if meta.instrumentation == scoop_profile::Instrumentation::Generate {
                    lir::CopySizeProfile::Record(Box::new(counter))
                } else if let Some(&(bytes, weights)) = meta.copy_length_hints.get(&counter) {
                    lir::CopySizeProfile::Size { bytes, weights }
                } else {
                    lir::CopySizeProfile::None
                }
            },
        );
        let source = match operation {
            Copy::Zeroed(length) => Source::Zeroed(self.lower_expr(length)?),
            Copy::Utf8 { pointer, length } => Source::Utf8 {
                pointer: self.lower_expr(pointer)?,
                length: self.lower_expr(length)?,
            },
            Copy::Slice { string, start, end } => Source::Slice {
                string: self.lower_expr(string)?,
                start: self.lower_expr(start)?,
                end: self.lower_expr(end)?,
            },
            Copy::FromBytes(array) => {
                let mir::Type::Class(class) = array.ty else {
                    unreachable!("String byte copies have an exact array source");
                };
                Source::Bytes {
                    array: self.lower_expr(array)?,
                    array_type: self.array_id(class),
                }
            }
            Copy::ToBytes(string) => Source::String(self.lower_expr(string)?),
            Copy::FromBytePrefix { array, length } => Source::BytePrefix {
                array_type: self.byte_copy_array_type(array),
                array: self.lower_expr(array)?,
                length: self.lower_expr(length)?,
            },
            Copy::StringIntoBytes {
                string,
                target,
                start,
            } => {
                let source = lir::ByteCopySource::String(self.lower_expr(string)?);
                let array_type = self.byte_copy_array_type(target);
                let target = self.lower_expr(target)?;
                let start = self.lower_expr(start)?;
                self.emit_byte_copy(ByteWrite {
                    profile,
                    source,
                    target,
                    start,
                    array_type,
                });
                return Ok(self.unit_value());
            }
            Copy::BytePrefixIntoBytes {
                source,
                target,
                length,
            } => {
                let source_type = self.byte_copy_array_type(source);
                let array = self.lower_expr(source)?;
                let array_type = self.byte_copy_array_type(target);
                let target = self.lower_expr(target)?;
                let length = self.lower_expr(length)?;
                let source = lir::ByteCopySource::Prefix {
                    array,
                    array_type: source_type,
                    length,
                };
                self.emit_byte_copy(ByteWrite {
                    profile,
                    source,
                    target,
                    start: lir::Value::IntegerConst(lir::LirIntegerConstant::Signed64(0)),
                    array_type,
                });
                return Ok(self.unit_value());
            }
            Copy::ByteRangeIntoBytes {
                source,
                source_offset,
                target,
                target_offset,
                length,
                overlapping,
            } => {
                let source_type = self.byte_copy_array_type(source);
                let array_type = self.byte_copy_array_type(target);
                let array = self.lower_expr(source)?;
                let source_offset = self.lower_expr(source_offset)?;
                let target = self.lower_expr(target)?;
                let start = self.lower_expr(target_offset)?;
                let length = self.lower_expr(length)?;
                self.emit_byte_copy(ByteWrite {
                    profile,
                    source: lir::ByteCopySource::Range {
                        array,
                        array_type: source_type,
                        start: source_offset,
                        length,
                        overlapping: *overlapping,
                    },
                    target,
                    start,
                    array_type,
                });
                return Ok(self.unit_value());
            }
            Copy::RawIntoBytes {
                pointer,
                length,
                target,
                start,
            } => {
                let pointer = self.lower_expr(pointer)?;
                let length = self.lower_expr(length)?;
                let array_type = self.byte_copy_array_type(target);
                let target = self.lower_expr(target)?;
                let start = self.lower_expr(start)?;
                self.emit_byte_copy(ByteWrite {
                    profile,
                    source: lir::ByteCopySource::Raw { pointer, length },
                    target,
                    start,
                    array_type,
                });
                return Ok(self.unit_value());
            }
        };
        let ty = self.value_type(result);
        let out = self.new_temp(ty);
        self.emit_string_copy(out, source, result);
        Ok(lir::Value::Temp(out))
    }
    fn byte_copy_array_type(&self, array: &mir::Expr) -> <Self as Operations<'a>>::ArrayId {
        let mir::Type::Class(class) = array.ty else {
            unreachable!("byte copies consume an exact byte array");
        };
        self.array_id(class)
    }

    pub(super) fn lower_string_byte(
        &mut self,
        operation: &mir::StringByteOperation<mir::Expr>,
    ) -> StorageResult<lir::Value> {
        Ok(match operation {
            mir::StringByteOperation::Read { string, index } => {
                let string = self.lower_expr(string)?;
                let index = self.lower_expr(index)?;
                let out = self.new_temp(lir::LirType::I8);
                self.push(lir::Instruction::StringByteLoad { out, string, index });
                lir::Value::Temp(out)
            }
            mir::StringByteOperation::Write {
                string,
                index,
                value,
            } => {
                let string = self.lower_expr(string)?;
                let index = self.lower_expr(index)?;
                let value = self.lower_expr(value)?;
                self.push(lir::Instruction::StringByteStore {
                    string,
                    index,
                    value,
                });
                self.unit_value()
            }
        })
    }

    pub(super) fn lower_string_concat(
        &mut self,
        parts: &[mir::StringConcatPart],
    ) -> StorageResult<lir::Value> {
        let parts = parts
            .iter()
            .map(|part| {
                Ok(match part {
                    mir::StringConcatPart::Value(value) => {
                        lir::StringConcatPart::Value(self.lower_expr(value)?)
                    }
                    mir::StringConcatPart::Literal(text) => {
                        lir::StringConcatPart::Literal(text.clone())
                    }
                })
            })
            .collect::<StorageResult<Vec<_>>>()?;
        let ty = self.value_type(&mir::Type::String);
        let out = self.new_temp(ty);
        self.emit_string_concat(out, parts);
        Ok(lir::Value::Temp(out))
    }
}
impl FunctionLowerer<'_> {
    pub(super) fn emit_copy_count(&mut self, profile: &lir::CopySizeProfile) {
        if let lir::CopySizeProfile::Record(site) = profile {
            self.push(lir::Instruction::ProfileCounter(
                scoop_profile::Observation {
                    step: std::num::NonZeroU32::MIN,
                    counter: (**site).clone(),
                    relation: None,
                },
            ));
        }
    }
}
