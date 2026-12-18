//! MIR statement, exception-region, and terminator lowering.

use super::*;

impl<'a> FunctionLowerer<'a> {
    pub(super) fn native_statement(&mut self, statement: &'a mir::Statement) -> StorageResult<()> {
        match &statement.kind {
            mir::StatementKind::ProfileCounter(marker) => {
                if self.module.meta.profiling.instrumentation
                    == scoop_profile::Instrumentation::Generate
                {
                    self.push(lir::Instruction::ProfileCounter(
                        scoop_profile::Observation {
                            step: marker.step,
                            counter: marker.resolve(&self.module.meta.profiling),
                            relation: marker.relation.clone(),
                        },
                    ));
                }
            }
            mir::StatementKind::PublishReleaseReady { receiver, .. } => {
                let object = self.lower_expr(receiver)?;
                self.push(lir::Instruction::PublishReleaseReady { object });
            }
            mir::StatementKind::GlobalAssign { global, value } => {
                self.lower_global_assign(*global, value)?;
            }
            // `obj.field = value`: MIR carries the flattened field
            // index; LIR fixes it to the class layout's byte offset.
            mir::StatementKind::FieldSet {
                object,
                index,
                value,
            } => {
                let object_ty = object.ty.clone();
                let mir::Type::Class(class_id) = &object_ty else {
                    return Err(StorageLoweringError::InvalidRepresentation(
                        "field store requires a class receiver",
                    ));
                };
                let field_ty = &value.ty;
                let offset = self
                    .target
                    .projection
                    .class_layouts
                    .field_offset(*class_id, *index, field_ty)?;
                let object = self.lower_expr(object)?;
                let value = self.lower_expr(value)?;
                self.store_heap_value(object, offset, value, field_ty)?;
            }
            mir::StatementKind::AtomicFieldStore {
                kind,
                object,
                index,
                value,
            } => {
                let object_ty = object.ty.clone();
                let mir::Type::Class(class_id) = &object_ty else {
                    return Err(StorageLoweringError::InvalidRepresentation(
                        "atomic field store requires a class receiver",
                    ));
                };
                if !kind.is_atomic_state() {
                    return Err(StorageLoweringError::InvalidRepresentation(
                        "only coroutine state has atomic class storage",
                    ));
                }
                if value.ty != mir::Type::MachineScalar(*kind) {
                    return Err(StorageLoweringError::ClassFieldTypeMismatch {
                        class: *class_id,
                        index: *index,
                    });
                }
                let offset = self
                    .target
                    .projection
                    .class_layouts
                    .field_offset(*class_id, *index, &value.ty)?;
                let object = self.lower_expr(object)?;
                let value = self.lower_expr(value)?;
                let kind = machine_scalar_kind(*kind);
                self.push(lir::Instruction::MachineAtomicStore {
                    kind,
                    object,
                    offset,
                    value,
                });
            }
            mir::StatementKind::Eh(eh) => self.lower_eh_statement(eh)?,
            _ => unreachable!("shared statement reached native projection"),
        }
        Ok(())
    }

    fn lower_eh_statement(&mut self, statement: &mir::EhStatement) -> StorageResult<()> {
        match statement {
            mir::EhStatement::LandingPad { cleanup, state } => {
                let slots = self.target.exception_states[state];
                let record = self.new_temp(lir::LirType::ExceptionRecord);
                let raw = self.new_temp(lir::RAW_PTR);
                if *cleanup {
                    self.push(lir::Instruction::CleanupPad { record, raw });
                } else {
                    self.push(lir::Instruction::LandingPad { record, raw });
                }
                self.push(lir::Instruction::Store {
                    local: slots.record,
                    value: lir::Value::Temp(record),
                });
                self.push(lir::Instruction::Store {
                    local: slots.raw,
                    value: lir::Value::Temp(raw),
                });
            }
            mir::EhStatement::BeginCatch { state } => {
                let slots = self.target.exception_states[state];
                let exception = self.new_temp(lir::MANAGED_PTR);
                self.push(lir::Instruction::BeginCatch {
                    out: exception,
                    raw: lir::Value::Local(slots.raw),
                });
                self.push(lir::Instruction::Store {
                    local: slots.caught,
                    value: lir::Value::Temp(exception),
                });
            }
            mir::EhStatement::EndCatch => self.push(lir::Instruction::EndCatch),
            mir::EhStatement::Forward {
                source,
                destination,
            } => {
                let source = self.target.exception_states[source];
                let destination = self.target.exception_states[destination];
                for (source, destination) in [
                    (source.record, destination.record),
                    (source.raw, destination.raw),
                ] {
                    self.push(lir::Instruction::Store {
                        local: destination,
                        value: lir::Value::Local(source),
                    });
                }
            }
        }
        Ok(())
    }

    pub(super) fn native_terminator(&mut self, terminator: &mir::Terminator) -> StorageResult<()> {
        match terminator {
            mir::Terminator::Throw { exception, unwind } => {
                let value = self.lower_expr(exception)?;
                let value = self.reference_object(value, &exception.ty);
                if let Some(unwind) = unwind {
                    let normal = self.new_block("throw.normal");
                    let (call, _) = self.typed_runtime_call(
                        lir::RuntimeFunction::NoGc(lir::NoGcRuntimeFunction::Throw),
                        vec![value],
                    )?;
                    let site = self.invoke_site(
                        LoweredCallDestination::no_gc_runtime(lir::NoGcRuntimeFunction::Throw),
                        call,
                        normal,
                        self.block_map[unwind],
                    );
                    self.seal(lir::Terminator::Invoke { site });
                    self.enter(normal);
                    self.seal(lir::Terminator::Unreachable);
                } else {
                    self.push(lir::Instruction::Throw { exception: value });
                    self.seal(lir::Terminator::Unreachable);
                }
            }
            mir::Terminator::Rethrow { unwind, .. } => match unwind {
                Some(unwind) => {
                    let normal = self.new_block("rethrow.normal");
                    let (call, _) = self.typed_runtime_call(
                        lir::RuntimeFunction::NoGc(lir::NoGcRuntimeFunction::Rethrow),
                        Vec::new(),
                    )?;
                    let site = self.invoke_site(
                        LoweredCallDestination::no_gc_runtime(lir::NoGcRuntimeFunction::Rethrow),
                        call,
                        normal,
                        self.block_map[unwind],
                    );
                    self.seal(lir::Terminator::Invoke { site });
                    self.enter(normal);
                    self.seal(lir::Terminator::Unreachable);
                }
                None => {
                    self.emit_plain_call(
                        LoweredCallDestination::no_gc_runtime(lir::NoGcRuntimeFunction::Rethrow),
                        Vec::new(),
                    )?;
                    self.seal(lir::Terminator::Unreachable);
                }
            },
            mir::Terminator::Resume { state } => {
                self.seal(lir::Terminator::Resume {
                    exception: lir::Value::Local(self.target.exception_states[state].record),
                });
            }
            mir::Terminator::Trap { message } => {
                let trap = self.trap_block(message)?;
                self.seal(lir::Terminator::Br(trap));
            }
            _ => unreachable!("shared edge reached native projection"),
        }
        Ok(())
    }
}

impl<'a, T> FunctionLowerer<'a, T>
where
    Self: Operations<'a>,
{
    pub(super) fn lower_statement(
        &mut self,
        statement: &'a mir::Statement,
        interface_check: Option<lir::Value>,
    ) -> StorageResult<()> {
        match &statement.kind {
            mir::StatementKind::Expr(expr) => {
                self.lower_expr(expr)?;
            }
            mir::StatementKind::Call(effect) => match effect {
                mir::CallEffect::Unit(call) => {
                    let _ = self.call_value(call, &mir::Type::Unit, None)?;
                }
                mir::CallEffect::Value { destination, call } => {
                    let ty = self.mir_locals[*destination].ty.clone();
                    let value = self.call_value(call, &ty, Some(*destination))?;
                    self.store_value(*destination, value);
                }
            },
            // Initialization and assignment are both stores into the
            // local's stack slot.
            mir::StatementKind::ValDecl { local, init: value }
            | mir::StatementKind::Assign { local, value } => {
                let value = match interface_check {
                    Some(condition) => condition,
                    None => self.lower_expr(value)?,
                };
                self.store_value(*local, value);
            }
            // The language-level bounds check has already run.
            mir::StatementKind::ArraySet {
                array_type,
                array,
                index,
                field,
                value,
            } => {
                let array = self.lower_expr(array)?;
                let index = self.lower_expr(index)?;
                let value = self.lower_expr(value)?;
                self.array(
                    *array_type,
                    lir::ArrayAction::Set {
                        array,
                        index,
                        field: *field,
                        value,
                    },
                )?;
            }
            _ => self.target_statement(statement)?,
        }
        Ok(())
    }

    pub(super) fn lower_terminator(
        &mut self,
        terminator: &mir::Terminator,
        loop_unroll: Option<scoop_profile::LoopUnroll>,
        interface_check: Option<lir::Value>,
    ) -> StorageResult<()> {
        match terminator {
            mir::Terminator::Goto(target) => {
                self.seal(lir::Terminator::Br(self.block_map[target]));
            }
            mir::Terminator::Branch {
                weights,
                cond,
                then_block,
                else_block,
                ..
            } => {
                let mut targets = [self.block_map[then_block], self.block_map[else_block]];
                let mut weights = *weights;
                let cond = match (interface_check, &cond.kind, weights.as_mut()) {
                    (Some(condition), _, _) => condition,
                    (
                        None,
                        mir::ExprKind::Unary {
                            op: mir::UnOp::BoolNot,
                            operand,
                        },
                        Some(weights),
                    ) => {
                        targets.swap(0, 1);
                        weights.swap(0, 1);
                        self.lower_expr(operand)?
                    }
                    _ => self.lower_expr(cond)?,
                };
                self.seal(lir::Terminator::CondBr {
                    loop_unroll,
                    weights,
                    cond,
                    then_block: targets[0],
                    else_block: targets[1],
                });
            }
            mir::Terminator::Switch {
                weights,
                value,
                cases,
                otherwise,
                ..
            } => {
                let domain = match value.ty {
                    mir::Type::Integer(kind) => lir::SwitchDomain::Integer(integer_kind(kind)),
                    mir::Type::MachineScalar(mir::MachineScalarKind::EnumTag) => {
                        lir::SwitchDomain::EnumTag
                    }
                    _ => {
                        return Err(StorageLoweringError::InvalidRepresentation(
                            "invalid switch discriminant",
                        ));
                    }
                };
                let value = self.lower_expr(value)?;
                self.seal(lir::Terminator::Switch {
                    domain,
                    value,
                    weights: weights.clone(),
                    cases: cases
                        .iter()
                        .map(|(bits, id)| (*bits, self.block_map[id]))
                        .collect(),
                    otherwise: self.block_map[otherwise],
                });
            }
            mir::Terminator::Return { value } => {
                let value = match (&value.kind, self.returns_void) {
                    (mir::ExprKind::UnitLiteral, true) => None,
                    _ => {
                        let value = self.lower_expr(value)?;
                        (!self.returns_void).then_some(value)
                    }
                };
                self.seal(lir::Terminator::Return { value });
            }
            mir::Terminator::Unreachable => self.seal(lir::Terminator::Unreachable),
            _ => self.target_terminator(terminator)?,
        }
        Ok(())
    }
}
