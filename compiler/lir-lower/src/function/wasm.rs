//! Physical operations for the shared MIR function walk.
use super::*;
use crate::wasm::Projection;
use StorageLoweringError::InvalidRepresentation as Invalid;
use lir::wasm::{CallAbi, Execution, Field, Operation, Place, components};

mod atomics;
mod context;
mod exceptions;
mod globals;
mod references;
mod values;

struct Wasm<'a> {
    projection: &'a Projection,
    exceptions: exceptions::Handlers,
}

pub(crate) fn lower(
    module: &mir::Module,
    projection: &Projection,
    id: mir::FunctionId,
    body: scoop_identity::PersistentCallableBodyId,
    signature: CallAbi,
) -> StorageResult<lir::Function<Execution>> {
    let function = &module.functions[id];
    let frame = projection.frames.get(&id);
    let mut required = function.body.local_addresses().required;
    if let Some((places, _)) = frame {
        required.extend(places.locals.keys().copied());
    }
    let mut locals = Arena::new();
    let mut local_map = HashMap::new();
    for (i, param) in function.params.iter().enumerate() {
        if !required.contains(&param.local) {
            local_map.insert(param.local, LocalSlot::Param(i as u32));
        }
    }
    let mut cursor =
        lir::StorageLayoutCursorV1::new(projection.data, lir::StoragePlacementPolicyV1::Ordinary)?;
    let mut stable_cursor =
        lir::StorageLayoutCursorV1::new(projection.data, lir::StoragePlacementPolicyV1::Ordinary)?;
    for (id, local) in function.body.locals.iter() {
        if local_map.contains_key(&id) {
            continue;
        }
        let ty = projection.ty(module, &local.ty);
        let saved = frame.is_some_and(|(places, _)| places.locals.contains_key(&id));
        let place = if required.contains(&id) {
            let layout = projection.geometry(&ty)?;
            let alignment = layout.alignment().get();
            let storage = storage::bind_bytes(ty.clone(), layout.size(), alignment)?;
            let layout = if layout.size() == 0 {
                lir::StorageGeometryV1::new(projection.data, 1, alignment)?
            } else {
                layout
            };
            let owner = if saved {
                &mut stable_cursor
            } else {
                &mut cursor
            };
            let offset = u32::try_from(owner.push(layout)?.offset())
                .map_err(|_| Invalid("Wasm linear slot offset overflow"))?;
            match storage {
                lir::StorageLayout::NonZero(bytes) => Place::Linear { offset, bytes },
                lir::StorageLayout::ZeroSized(_) => Place::AddressToken { offset },
            }
        } else {
            Place::Components(components(&ty).map_err(Invalid)?)
        };
        let mut slot = lir::Local::new(&local.name, lir::LocalStorage::Wasm { ty, place });
        if saved {
            let lir::LocalStorage::Wasm {
                place: Place::Linear { offset, .. } | Place::AddressToken { offset },
                ..
            } = slot.storage()
            else {
                unreachable!("saved address must have a linear place")
            };
            let offset = u64::from(*offset);
            slot = slot.in_coroutine_frame(0, offset);
        }
        let local = locals.alloc(slot);
        local_map.insert(id, LocalSlot::Slot(local));
    }
    let frame_size = u32::try_from(cursor.finish()?.size())
        .ok()
        .and_then(|size| size.checked_next_multiple_of(16))
        .ok_or(Invalid("Wasm linear frame size overflow"))?;
    let stable = if let Some((places, base)) = frame {
        use lir::wasm::{StableFrame, StepCompletion as C};
        let step = &module.meta.coroutine_steps[places.step];
        let definition = &module.enums[step.completed().enum_id()];
        let completion = if let Some((_, payload)) = crate::metadata::niche_payload(definition) {
            if matches!(
                payload,
                mir::Type::Ptr(_) | mir::Type::FunPtr(_) | mir::Type::GcLeafFunPtr(_)
            ) {
                C::NonZero
            } else {
                C::NonNull
            }
        } else {
            C::Tag(step.completed().variant_index())
        };
        let size = stable_cursor
            .finish()?
            .size()
            .try_into()
            .map_err(|_| Invalid("stable coroutine frame size overflow"))?;
        Some(StableFrame {
            base: *base,
            size,
            completion,
        })
    } else {
        None
    };
    let (blocks, block_map, entry) = block_skeleton(function);
    let exceptions = exceptions::Handlers::new(function, projection, &mut locals, &block_map)?;
    let mut lowerer = FunctionLowerer {
        target: Wasm {
            projection,
            exceptions,
        },
        module,
        debug_variables: Vec::new(),
        current_origin: mir::DebugOrigin::Generated,
        mir_locals: &function.body.locals,
        local_map,
        locals,
        temps: Arena::new(),
        blocks,
        current: entry,
        block_map,
        current_unwind: None,
        block_count: 0,
        returns_void: function.return_ty == mir::Type::Unit,
        call_targets: Default::default(),
        current_sealed: false,
    };
    lowerer.copy_addressed_parameters(function, &required, entry);
    lowerer.lower_blocks(function, None)?;
    Ok(lir::Function {
        debug_origin: function.debug_origin.clone(),
        debug_name: function.name.clone(),
        debug_variables: lowerer.debug_variables,
        debug_signature: debug_signature(module, function),
        gc_effect: match function.gc_effect {
            mir::GcEffect::Managed => lir::GcEffect::Managed,
            mir::GcEffect::NoGc => lir::GcEffect::NoGc,
        },
        execution: Execution {
            stable,
            body,
            signature,
            frame_size,
        },
        call_targets: lowerer.call_targets,
        locals: lowerer.locals,
        temps: lowerer.temps,
        blocks: lowerer.blocks,
        entry,
    })
}

impl FunctionLowerer<'_, Wasm<'_>> {
    fn emit(&mut self, operation: Operation) {
        self.push(lir::Instruction::Wasm(operation));
    }

    fn field(&self, ty: &mir::Type, index: u32) -> StorageResult<Field> {
        let mir::Type::Class(id) = ty else {
            return Err(Invalid("GC field requires an object"));
        };
        self.target.projection.field(*id, index)
    }
}

impl<'a> Operations<'a> for FunctionLowerer<'a, Wasm<'a>> {
    type ArrayId = lir::wasm::HeapTypeId;
    fn array_id(&self, id: mir::ClassId) -> Self::ArrayId {
        self.target
            .projection
            .heap_id(self.module, &mir::Type::Class(id))
    }
    fn array(
        &mut self,
        class: mir::ClassId,
        mut action: lir::ArrayAction<Self::ArrayId>,
    ) -> StorageResult<()> {
        if let lir::ArrayAction::Set {
            array,
            index,
            value,
            field: Some(field),
        } = &mut action
        {
            let (_, element) = mir::array_type(self.module, &mir::Type::Class(class))
                .ok_or(Invalid("missing array element"))?;
            let ty = self.value_type(element);
            if matches!(ty, lir::LirType::WasmRecord(_)) {
                let source = self.new_temp(ty.clone());
                self.emit(Operation::Array {
                    owner: self.array_id(class),
                    action: lir::ArrayAction::Get {
                        out: source,
                        array: *array,
                        index: *index,
                    },
                });
                let out = self.new_temp(ty);
                self.emit(Operation::ReplaceBytes {
                    out,
                    source: lir::Value::Temp(source),
                    field: *field,
                    value: *value,
                });
                action = lir::ArrayAction::Set {
                    array: *array,
                    index: *index,
                    field: None,
                    value: lir::Value::Temp(out),
                };
            } else {
                *field = values::field_start(&ty, *field as usize)?;
            }
        }
        self.emit(Operation::Array {
            owner: self.array_id(class),
            action,
        });
        Ok(())
    }
    fn borrow(
        &mut self,
        source: mir::BorrowDataSource,
        object: lir::Value,
        action: data_borrow::BorrowAction,
    ) {
        use data_borrow::BorrowAction as A;
        let owner = match source {
            mir::BorrowDataSource::Array(class) => self.array_id(class),
            mir::BorrowDataSource::String => self
                .target
                .projection
                .heap_id(self.module, &mir::Type::String),
        };
        self.emit(match action {
            A::Begin(out) => Operation::BeginBorrow { owner, object, out },
            A::End(state) => Operation::EndBorrow {
                owner,
                object,
                state,
            },
            A::Pointer(out) => Operation::StructGet {
                out,
                object,
                field: Field { owner, index: 1 },
            },
            A::Length(out) => Operation::StructGet {
                out,
                object,
                field: Field { owner, index: 0 },
            },
        });
    }
    fn emit_byte_copy(&mut self, write: strings::ByteWrite<Self::ArrayId>) {
        self.emit(Operation::ByteCopy {
            source: write.source,
            target: write.target,
            start: write.start,
            owner: write.array_type,
        });
    }
    fn emit_string_copy(
        &mut self,
        out: lir::TempId,
        source: lir::StringCopySource<Self::ArrayId>,
        result: &mir::Type,
    ) {
        let owner = self.target.projection.heap_id(self.module, result);
        self.emit(Operation::StringCopy { out, source, owner });
    }
    fn emit_string_concat(&mut self, out: lir::TempId, parts: Vec<lir::StringConcatPart>) {
        let owner = self
            .target
            .projection
            .heap_id(self.module, &mir::Type::String);
        self.emit(Operation::Concat { out, parts, owner });
    }
    fn value_type(&mut self, ty: &mir::Type) -> lir::LirType {
        self.target.projection.ty(self.module, ty)
    }
    fn pointer_storage(&mut self, ty: &mir::Type) -> StorageResult<lir::StorageLayout> {
        let (size, alignment) = self.value_layout(ty)?;
        storage::bind_bytes(self.value_type(ty), size, alignment)
    }
    fn value_layout(&self, ty: &mir::Type) -> StorageResult<(u64, u64)> {
        let projection = self.target.projection;
        let layout = projection.geometry(&projection.ty(self.module, ty))?;
        Ok((layout.size(), layout.alignment().get()))
    }
    fn reference_object(&mut self, value: lir::Value, ty: &mir::Type) -> lir::Value {
        if matches!(ty, mir::Type::Interface(_)) {
            self.project(
                self.target.projection.ty(self.module, &mir::Type::Any),
                value,
                0,
            )
        } else {
            value
        }
    }
    fn make_aggregate(&mut self, ty: &mir::Type, elements: Vec<lir::Value>) -> lir::Value {
        let ty = self.value_type(ty);
        let out = self.new_temp(ty);
        self.push(lir::Instruction::MakeAggregate { out, elements });
        lir::Value::Temp(out)
    }
    fn target_expression(&mut self, expr: &mir::Expr) -> StorageResult<lir::Value> {
        let ty = self.value_type(&expr.ty);
        match &expr.kind {
            mir::ExprKind::StringConst(id) | mir::ExprKind::ArrayConst(id) => {
                let out = self.new_temp(ty);
                let id = *self
                    .target
                    .projection
                    .constants
                    .get(id)
                    .ok_or(Invalid("missing static object reference"))?;
                self.emit(Operation::Constant { out, id });
                Ok(lir::Value::Temp(out))
            }
            mir::ExprKind::FunctionAddress { callback } => {
                use mir::StaticCallbackTarget as Target;
                let p = self.target.projection;
                let target = match self.module.callback_bridges[*callback].target {
                    Target::Local { source, .. } => p.bodies.get(&source),
                    Target::External { source, .. } => p.external.get(&source),
                }
                .copied()
                .ok_or(Invalid("missing static function definition"))?;
                let out = self.new_temp(ty);
                self.emit(Operation::FunctionAddress { out, target });
                Ok(lir::Value::Temp(out))
            }
            mir::ExprKind::GlobalAddress { global, .. } => self.static_address(*global),
            mir::ExprKind::GlobalRead(global)
                if self.target.projection.linear_globals.contains(global) =>
            {
                let pointer = self.static_address(*global)?;
                self.raw_load(pointer, &expr.ty)
            }
            mir::ExprKind::GlobalRead(global) => {
                let out = self.new_temp(ty);
                let id = self.target.projection.globals[global];
                self.emit(Operation::StaticGet { out, id });
                Ok(lir::Value::Temp(out))
            }
            mir::ExprKind::Context(op) => self.context(op, &expr.ty),
            mir::ExprKind::CaughtException { state } => {
                Ok(lir::Value::Local(self.target.exceptions.states[state]))
            }
            mir::ExprKind::ClassAlloc { class_id } => {
                let heap = self.target.projection.heap
                    [&exact_type_record(self.module, &mir::Type::Class(*class_id)).id()];
                let out = self.new_temp(ty);
                self.emit(Operation::StructNew { out, heap });
                Ok(lir::Value::Temp(out))
            }
            mir::ExprKind::AtomicNew(initial) => {
                let value = self.lower_expr(initial)?;
                let heap = self.target.projection.heap_id(self.module, &expr.ty);
                let out = self.new_temp(ty);
                self.emit(Operation::StructNew { out, heap });
                let object = lir::Value::Temp(out);
                self.emit(Operation::StructSet {
                    object,
                    field: Field {
                        owner: heap,
                        index: 0,
                    },
                    value,
                });
                Ok(object)
            }
            mir::ExprKind::Atomic(op) => self.atomic(op),
            mir::ExprKind::AtomicFieldCompareExchange {
                kind,
                object,
                index,
                expected,
                replacement,
            } => self.compare_exchange_state(*kind, object, *index, expected, replacement),
            mir::ExprKind::AtomicFieldLoad {
                object: receiver,
                index,
                ..
            }
            | mir::ExprKind::FieldAccess { receiver, index } => {
                let object = self.lower_expr(receiver)?;
                if matches!(&receiver.ty, mir::Type::Tuple(_) | mir::Type::Struct(_)) {
                    let parts = self.value_type(&receiver.ty);
                    return self.project_field(ty, object, &parts, *index as usize);
                }
                let field = self.field(&receiver.ty, *index)?;
                let out = self.new_temp(ty);
                self.emit(Operation::StructGet { out, field, object });
                Ok(lir::Value::Temp(out))
            }
            mir::ExprKind::MaybeUninit { operation, .. } => match operation {
                mir::MaybeUninitOperation::Uninit => Ok(self.zero(ty)),
                mir::MaybeUninitOperation::Initialized(v)
                | mir::MaybeUninitOperation::AssumeInit(v) => {
                    let value = self.lower_expr(v)?;
                    Ok(self.project(ty, value, 0))
                }
            },
            mir::ExprKind::VariantConstruct { variant, fields } => {
                self.wrap_variant(&expr.ty, *variant, fields)
            }
            mir::ExprKind::EnumTag(operand) => self.enum_tag(operand),
            mir::ExprKind::VariantTest { operand, variant } => {
                let tag = self.enum_tag(operand)?;
                let out = self.new_temp(lir::LirType::I1);
                self.push(lir::Instruction::BinOp {
                    out,
                    op: lir::BinOp::MachineEq(lir::MachineScalarKind::EnumTag),
                    lhs: tag,
                    rhs: lir::Value::MachineScalar(lir::MachineScalarValue::EnumTag(
                        variant.variant_index(),
                    )),
                });
                Ok(lir::Value::Temp(out))
            }
            mir::ExprKind::EnumField {
                operand,
                variant,
                index,
            } => self.enum_field(ty, operand, *variant, *index),
            mir::ExprKind::VariantPayloadProject { operand, field } => self.enum_field(
                ty,
                operand,
                field.variant().variant_index(),
                field.field_index(),
            ),
            mir::ExprKind::Retype { operand, .. }
                if matches!(
                    (&operand.ty, &expr.ty),
                    (mir::Type::Enum(..), mir::Type::Integer(_))
                        | (mir::Type::Integer(_), mir::Type::Enum(..))
                ) =>
            {
                self.lower_expr(operand)
            }
            mir::ExprKind::Retype { operand, .. } => {
                let value = self.lower_expr(operand)?;
                let object = self.reference_object(value, &operand.ty);
                self.convert_reference(object, &expr.ty)
            }
            mir::ExprKind::IsInstance { operand, check_ty } => {
                let value = self.lower_expr(operand)?;
                let object = self.reference_object(value, &operand.ty);
                let target = self.target.projection.checked_type(self.module, check_ty)?;
                let out = self.new_temp(ty);
                self.emit(Operation::IsInstance {
                    out,
                    object,
                    target,
                });
                Ok(lir::Value::Temp(out))
            }
            mir::ExprKind::Box(operand) => self.boxed(operand, &expr.ty),
            mir::ExprKind::Unbox(operand) => self.unbox(operand, &expr.ty),
            mir::ExprKind::ClosureAlloc { class, captures } => self.closure(*class, captures),
            mir::ExprKind::ClosureCapture {
                closure,
                class,
                index,
            } => {
                let value = self.lower_expr(closure)?;
                let field = self.target.projection.captures[class][*index as usize];
                let object = self.cast(value, field.owner);
                let out = self.new_temp(ty);
                self.emit(Operation::StructGet { out, object, field });
                Ok(lir::Value::Temp(out))
            }
            _ => Err(Invalid("expression has no Wasm representation")),
        }
    }
    fn call_value(
        &mut self,
        call: &mir::Call,
        ty: &mir::Type,
        _destination: Option<mir::LocalId>,
    ) -> StorageResult<lir::Value> {
        use mir::RuntimeFn as R;
        let target = match call.target {
            mir::CallTarget::Direct(mir::Callee::Runtime(
                op @ (R::InitializationEnter
                | R::InitializationFail
                | R::InitializationSucceed
                | R::InitializationFailure
                | R::InitializationCycleMessage),
            )) => return self.initialization(op, call, ty),
            mir::CallTarget::Direct(mir::Callee::Runtime(R::ThrowablePrintStackTrace)) => {
                let [exception] = call.args.as_slice() else {
                    return Err(Invalid("expected one throwable"));
                };
                let object = self.lower_expr(exception)?;
                let owner = self
                    .target
                    .projection
                    .throwable
                    .ok_or(Invalid("missing Throwable identity"))?;
                self.emit(Operation::PrintTrace { object, owner });
                return Ok(self.unit_value());
            }
            mir::CallTarget::Direct(mir::Callee::Runtime(
                op @ (R::StringConcat
                | R::StringByteAt
                | R::StringByteLength
                | R::StringCharacterAtByte
                | R::StringCompare),
            )) => {
                let args = call
                    .args
                    .iter()
                    .map(|arg| self.lower_expr(arg))
                    .collect::<StorageResult<Vec<_>>>()?;
                let owner = self
                    .target
                    .projection
                    .heap_id(self.module, &mir::Type::String);
                let ty = self.value_type(ty);
                let out = self.new_temp(ty);
                match (op, args.as_slice()) {
                    (R::StringConcat, [left, right]) => self.emit_string_concat(
                        out,
                        vec![
                            lir::StringConcatPart::Value(*left),
                            lir::StringConcatPart::Value(*right),
                        ],
                    ),
                    (R::StringByteLength, [string]) => self.emit(Operation::StructGet {
                        out,
                        object: *string,
                        field: Field { owner, index: 0 },
                    }),
                    (R::StringByteAt, [string, index]) => {
                        self.push(lir::Instruction::StringByteLoad {
                            out,
                            string: *string,
                            index: *index,
                        })
                    }
                    (R::StringCharacterAtByte, [string, index]) => {
                        self.emit(Operation::Character {
                            out,
                            string: *string,
                            index: *index,
                        })
                    }
                    (R::StringCompare, [a, b]) => {
                        self.emit(Operation::Compare { out, a: *a, b: *b })
                    }
                    _ => return Err(Invalid("wrong String runtime signature")),
                }
                return Ok(lir::Value::Temp(out));
            }
            mir::CallTarget::Direct(mir::Callee::Runtime(mir::RuntimeFn::PrepareThrowable {
                ..
            })) => {
                // Stack capture is disabled on this profile. Preserve the original object.
                let [exception] = call.args.as_slice() else {
                    return Err(Invalid("expected one throwable"));
                };
                return self.lower_expr(exception);
            }
            mir::CallTarget::Direct(mir::Callee::Extern(id)) => {
                let ext = &self.module.extern_functions[id];
                if !matches!(ext.abi, mir::ExternAbi::Scoop) || !ext.library.is_empty() {
                    return Err(Invalid("native call on WebAssembly GC"));
                }
                if ext.native_symbol == scoop_identity::WASM_ALLOCATION_OVERFLOW
                    && call.args.is_empty()
                    && *ty == mir::Type::Unit
                {
                    self.emit(Operation::AllocationOverflow);
                    return Ok(self.unit_value());
                }
                let import = lir::wasm::HostImport::from_symbol(&ext.native_symbol)
                    .ok_or(Invalid("unknown WebAssembly host function"))?;
                if import.parameter_count() != call.args.len()
                    || (import != lir::wasm::HostImport::Exit
                        && import.returns_i32() == (*ty == mir::Type::Unit))
                {
                    return Err(Invalid("invalid WebAssembly host signature"));
                }
                let arguments = call
                    .operands()
                    .map(|arg| self.lower_expr(arg))
                    .collect::<StorageResult<_>>()?;
                let result = self.value_type(ty);
                let out = (*ty != mir::Type::Unit).then(|| self.new_temp(result));
                self.emit(Operation::Host {
                    out,
                    import,
                    arguments,
                });
                return Ok(out.map_or_else(|| self.unit_value(), lir::Value::Temp));
            }
            mir::CallTarget::Direct(mir::Callee::User(id)) => self.target.projection.bodies[&id],
            mir::CallTarget::Direct(mir::Callee::Monomorphized(id)) => {
                self.target.projection.bodies[&self.module.meta.instances[id].function]
            }
            mir::CallTarget::Direct(mir::Callee::External(id)) => {
                self.target.projection.external[&id]
            }
            mir::CallTarget::NativePointer { .. }
            | mir::CallTarget::Virtual { .. }
            | mir::CallTarget::Interface { .. }
            | mir::CallTarget::Closure { .. }
            | mir::CallTarget::FunctionBridge { .. } => return self.dispatch_call(call, ty),
            _ => return Err(Invalid("call has no Wasm destination")),
        };
        let arguments = call
            .operands()
            .map(|arg| self.lower_expr(arg))
            .collect::<StorageResult<_>>()?;
        let ty = self.value_type(ty);
        let out = (!components(&ty).map_err(Invalid)?.is_empty()).then(|| self.new_temp(ty));
        self.emit(Operation::Call {
            out,
            target,
            arguments,
        });
        Ok(match out {
            Some(id) => lir::Value::Temp(id),
            None => self.unit_value(),
        })
    }
    fn target_statement(&mut self, statement: &'a mir::Statement) -> StorageResult<()> {
        match &statement.kind {
            mir::StatementKind::GlobalAssign { global, value } => {
                let id = self.target.projection.globals[global];
                let ty = &value.ty;
                let value = self.lower_expr(value)?;
                if self.target.projection.linear_globals.contains(global) {
                    let pointer = self.static_address(*global)?;
                    self.raw_store(pointer, ty, value)?;
                } else {
                    self.emit(Operation::StaticSet { value, id });
                }
                Ok(())
            }
            mir::StatementKind::Eh(action) => self.exception_action(action),
            mir::StatementKind::AtomicFieldStore {
                object,
                index,
                value,
                ..
            }
            | mir::StatementKind::FieldSet {
                object,
                index,
                value,
            } => {
                let field = self.field(&object.ty, *index)?;
                let object = self.lower_expr(object)?;
                let value = self.lower_expr(value)?;
                self.emit(Operation::StructSet {
                    object,
                    field,
                    value,
                });
                Ok(())
            }
            _ => Err(Invalid("statement has no Wasm representation")),
        }
    }
    fn target_terminator(&mut self, term: &mir::Terminator) -> StorageResult<()> {
        match term {
            mir::Terminator::Throw { exception, unwind } => {
                let value = self.lower_expr(exception)?;
                let mut value = self.reference_object(value, &exception.ty);
                // Generated ensure functions carry a failed initialization
                // through an Any slot. Recover the original tag payload type
                // before either the direct edge or a cross-function throw.
                if matches!(exception.ty, mir::Type::Any | mir::Type::Interface(_)) {
                    let tag = self
                        .target
                        .projection
                        .throwable
                        .ok_or(Invalid("missing Throwable for throw"))?;
                    value = self.cast(value, tag);
                }
                self.raise(value, *unwind)
            }
            mir::Terminator::Rethrow { state, unwind } => self.raise(
                lir::Value::Local(self.target.exceptions.states[state]),
                *unwind,
            ),
            mir::Terminator::Resume { state } => self.raise(
                lir::Value::Local(self.target.exceptions.states[state]),
                None,
            ),
            mir::Terminator::Trap { .. } => {
                self.seal(lir::Terminator::Unreachable);
                Ok(())
            }
            _ => unreachable!("shared terminator reached Wasm projection"),
        }
    }
    fn begin_block(&mut self, id: mir::BlockId) {
        self.current = self.block_map[&id];
        self.current_sealed = false;
    }
    fn statement(
        &mut self,
        _block: mir::BlockId,
        _index: usize,
        statement: &'a mir::Statement,
    ) -> StorageResult<()> {
        self.lower_statement(statement, None)
    }
    fn exit(
        &mut self,
        _id: mir::BlockId,
        term: &mir::Terminator,
        hint: Option<scoop_profile::LoopUnroll>,
    ) -> StorageResult<()> {
        self.finish_protected_block()?;
        self.lower_terminator(term, hint, None)
    }
}
