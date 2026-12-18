//! Shared block walk. The representation owns the operands that need
//! physical storage, ABI decisions or target-specific effects.
use super::strings::ByteWrite;
use super::*;

pub(super) trait Operations<'a>: fields::Fields + task_context::ContextOps {
    type ArrayId;
    fn array_id(&self, id: mir::ClassId) -> Self::ArrayId;
    fn array(
        &mut self,
        class: mir::ClassId,
        action: lir::ArrayAction<Self::ArrayId>,
    ) -> StorageResult<()>;
    fn borrow(
        &mut self,
        source: mir::BorrowDataSource,
        object: lir::Value,
        action: data_borrow::BorrowAction,
    );
    fn emit_byte_copy(&mut self, write: ByteWrite<Self::ArrayId>);
    fn emit_string_copy(
        &mut self,
        out: lir::TempId,
        source: lir::StringCopySource<Self::ArrayId>,
        result: &mir::Type,
    );
    fn emit_string_concat(&mut self, out: lir::TempId, parts: Vec<lir::StringConcatPart>);
    fn value_type(&mut self, ty: &mir::Type) -> lir::LirType;
    fn pointer_storage(
        &mut self,
        ty: &mir::Type,
    ) -> StorageResult<lir::StorageLayout<lir::RawPointee>>;
    fn value_layout(&self, ty: &mir::Type) -> StorageResult<(u64, u64)>;
    fn reference_object(&mut self, value: lir::Value, ty: &mir::Type) -> lir::Value;
    fn make_aggregate(&mut self, ty: &mir::Type, elements: Vec<lir::Value>) -> lir::Value;
    fn target_expression(&mut self, expr: &mir::Expr) -> StorageResult<lir::Value>;
    fn call_value(
        &mut self,
        call: &mir::Call,
        ty: &mir::Type,
        destination: Option<mir::LocalId>,
    ) -> StorageResult<lir::Value>;
    fn target_statement(&mut self, statement: &'a mir::Statement) -> StorageResult<()>;
    fn target_terminator(&mut self, term: &mir::Terminator) -> StorageResult<()>;
    fn begin_block(&mut self, id: mir::BlockId);
    fn statement(
        &mut self,
        block: mir::BlockId,
        index: usize,
        statement: &'a mir::Statement,
    ) -> StorageResult<()>;
    fn exit(
        &mut self,
        id: mir::BlockId,
        term: &mir::Terminator,
        hint: Option<scoop_profile::LoopUnroll>,
    ) -> StorageResult<()>;
}

impl<'a, T> FunctionLowerer<'a, T>
where
    Self: Operations<'a>,
{
    pub(super) fn lower_blocks(
        &mut self,
        function: &'a mir::Function,
        loop_latches: Option<&std::collections::BTreeMap<mir::BlockId, scoop_profile::LoopUnroll>>,
    ) -> StorageResult<()> {
        for (id, block) in function.body.blocks.iter() {
            self.current_origin = mir::DebugOrigin::Generated;
            self.current_unwind = block.unwind.map(|next| self.block_map[&next]);
            self.begin_block(id);
            for (i, statement) in block.statements.iter().enumerate() {
                if self.current_sealed {
                    break;
                }
                self.current_origin = statement.debug_origin.clone();
                self.statement(id, i, statement)?;
            }
            if !self.current_sealed {
                self.current_origin = block.terminator_origin.clone();
                self.exit(
                    id,
                    &block.terminator,
                    loop_latches.and_then(|hints| hints.get(&id)).copied(),
                )?;
            }
            assert!(self.current_sealed, "every MIR block has a terminator");
        }
        Ok(())
    }
}

impl<'a> Operations<'a> for FunctionLowerer<'a> {
    type ArrayId = lir::ArrayTypeId;
    fn array_id(&self, id: mir::ClassId) -> Self::ArrayId {
        self.array_type_id(id)
    }
    fn array(
        &mut self,
        class: mir::ClassId,
        action: lir::ArrayAction<Self::ArrayId>,
    ) -> StorageResult<()> {
        self.native_array(class, action);
        Ok(())
    }
    fn borrow(
        &mut self,
        source: mir::BorrowDataSource,
        object: lir::Value,
        action: data_borrow::BorrowAction,
    ) {
        use data_borrow::BorrowAction as A;
        let instruction = match action {
            A::Begin(out) => lir::Instruction::PushPinFrame { out, object },
            A::End(frame) => lir::Instruction::PopPinFrame { frame },
            A::Pointer(out) => match source {
                mir::BorrowDataSource::Array(class) => lir::Instruction::ArrayDataPointer {
                    out,
                    object,
                    array_type: self.array_type_id(class),
                },
                mir::BorrowDataSource::String => lir::Instruction::StringDataPointer {
                    out,
                    object,
                    byte_offset: self.target.projection.context.string_layout().size,
                },
            },
            A::Length(out) => lir::Instruction::BorrowDataLength {
                out,
                object,
                byte_offset: self.target.projection.context.object_header_layout().size,
            },
        };
        self.push(instruction);
    }
    fn emit_byte_copy(&mut self, write: ByteWrite<Self::ArrayId>) {
        let ByteWrite {
            profile,
            source,
            target,
            start,
            array_type,
        } = write;
        self.emit_copy_count(&profile);
        self.push(lir::Instruction::ByteCopy {
            profile,
            source,
            target,
            start,
            array_type,
        });
    }
    fn emit_string_copy(
        &mut self,
        out: lir::TempId,
        source: lir::StringCopySource<Self::ArrayId>,
        result: &mir::Type,
    ) {
        let target = match result {
            mir::Type::String => lir::StringCopyTarget::String(
                self.target.projection.type_descriptors.for_type(result),
            ),
            mir::Type::Class(class) => lir::StringCopyTarget::Bytes(self.array_type_id(*class)),
            _ => unreachable!("String byte copies produce a String or exact byte array"),
        };

        let safepoint = self.new_safepoint(lir::SafepointSiteRole::ManagedCall);
        let overflow_message = self.trap_message("String copy size overflow");
        self.push(lir::Instruction::StringCopy {
            out,
            source,
            target,
            overflow_message,
            safepoint,
            live: lir::StatepointLiveSet::default(),
        });
    }

    fn emit_string_concat(&mut self, out: lir::TempId, parts: Vec<lir::StringConcatPart>) {
        let safepoint = self.new_safepoint(lir::SafepointSiteRole::ManagedCall);
        let overflow_message = self.trap_message("String size overflow");
        self.push(lir::Instruction::StringConcat {
            out,
            parts,
            overflow_message,
            descriptor: self
                .target
                .projection
                .type_descriptors
                .for_type(&mir::Type::String),
            safepoint,
            live: lir::StatepointLiveSet::default(),
        });
    }
    fn value_type(&mut self, ty: &mir::Type) -> lir::LirType {
        self.value_type(ty)
    }
    fn pointer_storage(
        &mut self,
        ty: &mir::Type,
    ) -> StorageResult<lir::StorageLayout<lir::RawPointee>> {
        self.pointer_storage(ty)
    }
    fn value_layout(&self, ty: &mir::Type) -> StorageResult<(u64, u64)> {
        self.value_layout(ty)
    }
    fn reference_object(&mut self, value: lir::Value, ty: &mir::Type) -> lir::Value {
        self.reference_object(value, ty)
    }
    fn make_aggregate(&mut self, ty: &mir::Type, elements: Vec<lir::Value>) -> lir::Value {
        self.make_aggregate(ty, elements)
    }
    fn target_expression(&mut self, expr: &mir::Expr) -> StorageResult<lir::Value> {
        self.native_expression(expr)
    }
    fn call_value(
        &mut self,
        call: &mir::Call,
        ty: &mir::Type,
        destination: Option<mir::LocalId>,
    ) -> StorageResult<lir::Value> {
        let slot = destination.and_then(|id| match self.local_map[&id] {
            LocalSlot::Slot(local) if self.target.fresh_results.contains(&local) => Some(local),
            _ => None,
        });
        self.lower_call(call, ty, slot)
    }
    fn target_statement(&mut self, statement: &'a mir::Statement) -> StorageResult<()> {
        self.native_statement(statement)
    }
    fn target_terminator(&mut self, term: &mir::Terminator) -> StorageResult<()> {
        self.native_terminator(term)
    }
    fn begin_block(&mut self, id: mir::BlockId) {
        self.enter(self.block_map[&id]);
        self.target
            .interface_tables
            .enter_mir(self.target.checks.incoming.remove(&id).unwrap_or_default());
    }
    fn statement(
        &mut self,
        block: mir::BlockId,
        index: usize,
        statement: &'a mir::Statement,
    ) -> StorageResult<()> {
        self.target.argument_slots.site = Some((block, index));
        let condition = if let Some(check) = self.target.checks.checks.get(&block)
            && matches!(check.location,interface_checks::Location::Statement(at) if at==index)
            && let mir::StatementKind::ValDecl { init: value, .. }
            | mir::StatementKind::Assign { value, .. } = &statement.kind
        {
            Some(self.checked_condition(value, check.entry)?)
        } else {
            None
        };
        self.lower_statement(statement, condition)?;
        self.target.argument_slots.site = None;
        self.target.interface_tables.written(statement);
        Ok(())
    }
    fn exit(
        &mut self,
        id: mir::BlockId,
        term: &mir::Terminator,
        hint: Option<scoop_profile::LoopUnroll>,
    ) -> StorageResult<()> {
        let condition = if let Some(check) = self.target.checks.checks.get(&id)
            && matches!(check.location, interface_checks::Location::Terminator)
            && let mir::Terminator::Branch { cond, .. } = term
        {
            Some(self.checked_condition(cond, check.entry)?)
        } else {
            None
        };
        self.lower_terminator(term, hint, condition)
    }
}
