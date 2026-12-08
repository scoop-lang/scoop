//! Copy into existing byte storage without retaining interior pointers.

use super::*;
use scoop_lir::ByteCopySource;

impl<'ctx> FnEmitter<'_, 'ctx> {
    pub(super) fn emit_byte_copy(&mut self, instruction: &Instruction) -> Result<(), CodegenError> {
        let Instruction::ByteCopy {
            profile,
            source,
            target,
            start,
            array_type,
        } = instruction
        else {
            unreachable!("byte copy instruction dispatch is exhaustive");
        };
        let overlap = matches!(
            source,
            ByteCopySource::Range {
                overlapping: true,
                ..
            }
        );
        let length = match *source {
            ByteCopySource::String(string) => self.copy_byte_count(string)?,
            ByteCopySource::Prefix { length, .. }
            | ByteCopySource::Range { length, .. }
            | ByteCopySource::Raw { length, .. } => self.value(length)?.into_int_value(),
        };
        if let scoop_lir::CopySizeProfile::Record(site) = profile {
            let (record, llvm_record) = self
                .profile_counters
                .as_ref()
                .expect("a length probe belongs to a training record");
            let counter = record
                .counters
                .binary_search(site)
                .expect("memory site execution counter") as u32;
            let index = record
                .copy_sites
                .binary_search(&counter)
                .expect("mapped memory size site") as u32;
            llvm_record.observe_length(self.llvm, self.builder, index, length)?;
        }
        let source = match *source {
            ByteCopySource::String(string) => {
                self.byte_gep(self.value(string)?.into_pointer_value(), 24, "bytes.source")?
            }
            ByteCopySource::Prefix {
                array, array_type, ..
            }
            | ByteCopySource::Range {
                array, array_type, ..
            } => {
                let offset = self
                    .array_type(array_type)
                    .0
                    .layout
                    .instance()
                    .inline_offset();
                let data = self.byte_gep(
                    self.value(array)?.into_pointer_value(),
                    offset,
                    "bytes.source",
                )?;
                if let ByteCopySource::Range { start, .. } = *source {
                    let start = self.value(start)?.into_int_value();
                    // SAFETY: core checked the range. No safepoint intervenes.
                    unsafe {
                        self.builder.build_gep(
                            self.context.i8_type(),
                            data,
                            &[start],
                            "bytes.source.start",
                        )
                    }
                    .map_err(byte_copy_error)?
                } else {
                    data
                }
            }
            ByteCopySource::Raw { pointer, .. } => self.value(pointer)?.into_pointer_value(),
        };
        let offset = self
            .array_type(*array_type)
            .0
            .layout
            .instance()
            .inline_offset();
        let target = self.value(*target)?.into_pointer_value();
        let target = self.byte_gep(target, offset, "bytes.target")?;
        let start = self.value(*start)?.into_int_value();
        // SAFETY: the typed operation carries bounds checked by core.
        // No allocation, call, or safepoint separates either address from memcpy.
        let target = unsafe {
            self.builder
                .build_gep(self.context.i8_type(), target, &[start], "bytes.start")
        }
        .map_err(byte_copy_error)?;
        let copy = |length| {
            if overlap {
                self.builder.build_memmove(target, 1, source, 1, length)
            } else {
                self.builder.build_memcpy(target, 1, source, 1, length)
            }
            .map_err(byte_copy_error)
        };
        if let scoop_lir::CopySizeProfile::Size { bytes, weights } = profile {
            let constant = length.get_type().const_int(*bytes, false);
            let matches = self
                .builder
                .build_int_compare(inkwell::IntPredicate::EQ, length, constant, "bytes.usual")
                .map_err(byte_copy_error)?;
            let fast = self
                .context
                .append_basic_block(self.llvm_function, "bytes.fixed");
            let slow = self
                .context
                .append_basic_block(self.llvm_function, "bytes.dynamic");
            let done = self
                .context
                .append_basic_block(self.llvm_function, "bytes.done");
            let branch = self
                .builder
                .build_conditional_branch(matches, fast, slow)
                .map_err(byte_copy_error)?;
            set_branch_weights(self.context, branch, weights.iter().copied(), "bytes.usual")?;
            self.builder.position_at_end(fast);
            copy(constant)?;
            self.builder
                .build_unconditional_branch(done)
                .map_err(byte_copy_error)?;
            self.builder.position_at_end(slow);
            copy(length)?;
            self.builder
                .build_unconditional_branch(done)
                .map_err(byte_copy_error)?;
            self.builder.position_at_end(done);
        } else {
            copy(length)?;
        }
        Ok(())
    }
}

fn byte_copy_error(error: inkwell::builder::BuilderError) -> CodegenError {
    CodegenError::internal(format!("byte copy emission: {error}"))
}
