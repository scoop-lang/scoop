//! Physical operations for the shared MIR function walk.
use super::*;
use crate::wasm::{Bindings, Projection};
use StorageLoweringError::InvalidRepresentation as Invalid;
use lir::wasm::{CallPlans, Execution, Field, Operation, Place, components};

mod arrays;
mod atomics;
mod calls;
mod context;
mod exceptions;
mod globals;
mod references;
mod values;

struct Wasm<'a> {
    requests: &'a Bindings,
    plans: &'a CallPlans,
    projection: &'a Projection,
    exceptions: exceptions::Handlers,
    c_frame: u32,
}

pub(crate) fn lower(
    module: &mir::Module,
    projection: &Projection,
    requests: &Bindings,
    plans: &CallPlans,
    id: mir::FunctionId,
    body: scoop_identity::PersistentCallableBodyId,
) -> StorageResult<lir::Function<Execution>> {
    let signature = requests.definition(plans, body)?;
    let function = &module.functions[id];
    let frame = projection.frames.get(&id);
    let required = bindings::addresses(function, frame.map(|(p, _)| &p.locals)).required;
    let mut bindings = bindings::Bindings::new(function, &required);
    let mut cursor =
        lir::StorageLayoutCursorV1::new(projection.data, lir::StoragePlacementPolicyV1::Ordinary)?;
    let mut stable_cursor =
        lir::StorageLayoutCursorV1::new(projection.data, lir::StoragePlacementPolicyV1::Ordinary)?;
    for (id, local) in function.body.locals.iter() {
        if bindings.local_map.contains_key(&id) {
            continue;
        }
        let ty = projection.ty(module, &local.ty);
        let saved = frame.is_some_and(|(places, _)| places.locals.contains_key(&id));
        let place = if required.contains(&id) {
            let projection = projection.linear_layout(&ty)?;
            let layout = projection.geometry;
            let alignment = layout.alignment().get();
            let layout = if layout.size() == 0 {
                lir::StorageGeometryV1::new(layout.data_layout(), 1, alignment)?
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
            if projection.geometry.size() == 0 {
                Place::AddressToken { offset }
            } else {
                Place::Linear {
                    offset,
                    fields: projection.fields.into_boxed_slice(),
                }
            }
        } else {
            Place::Components(components(projection.data, &ty).map_err(Invalid)?)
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
        let local = bindings.locals.alloc(slot);
        bindings.local_map.insert(id, LocalSlot::Slot(local));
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
    let entry = bindings.entry;
    let exceptions = exceptions::Handlers::new(
        function,
        projection,
        &mut bindings.locals,
        &bindings.block_map,
    )?;
    let mut lowerer = bindings.begin(
        module,
        function,
        Wasm {
            requests,
            plans,
            projection,
            exceptions,
            c_frame: 0,
        },
    );
    lowerer.copy_addressed_parameters(function, &required, entry);
    lowerer.lower_blocks(function, None)?;
    let frame_size = frame_size
        .checked_add(lowerer.target.c_frame)
        .ok_or(Invalid("Wasm C frame size overflow"))?;
    Ok(lowerer.finish(function, entry, |_| Execution {
        stable,
        body,
        signature,
        frame_size,
    }))
}

impl FunctionLowerer<'_, Wasm<'_>> {
    fn emit(&mut self, operation: Operation) {
        self.push(lir::Instruction::Wasm(operation));
    }
}

impl<'a> fields::Fields for FunctionLowerer<'a, Wasm<'a>> {
    fn member(
        &mut self,
        aggregate: lir::Value,
        owner: &mir::Type,
        index: u32,
        ty: &mir::Type,
    ) -> StorageResult<lir::Value> {
        let parts = self.value_type(owner);
        let ty = self.value_type(ty);
        self.project_field(ty, aggregate, &parts, index as usize)
    }
    // No other thread can observe or interrupt these GC struct accesses.
    fn read_field(
        &mut self,
        field: fields::ObjectField<'_>,
        _: Option<lir::MachineScalarKind>,
    ) -> StorageResult<lir::Value> {
        let fields::ObjectField {
            class,
            index,
            ty,
            object,
        } = field;
        let field = self.target.projection.field(class, index)?;
        let ty = self.value_type(ty);
        let out = self.new_temp(ty);
        self.emit(Operation::StructGet { out, field, object });
        Ok(lir::Value::Temp(out))
    }
    fn write_field(
        &mut self,
        field: fields::ObjectField<'_>,
        _: Option<lir::MachineScalarKind>,
        value: lir::Value,
    ) -> StorageResult<()> {
        let object = field.object;
        let field = self.target.projection.field(field.class, field.index)?;
        self.emit(Operation::StructSet {
            object,
            field,
            value,
        });
        Ok(())
    }
    fn exchange_field(
        &mut self,
        field: fields::ObjectField<'_>,
        kind: lir::MachineScalarKind,
        expected: lir::Value,
        replacement: lir::Value,
    ) -> StorageResult<lir::Value> {
        let object = field.object;
        let field = self.target.projection.field(field.class, field.index)?;
        self.compare_exchange_state(kind, field, object, expected, replacement)
    }
}

impl<'a> Operations<'a> for FunctionLowerer<'a, Wasm<'a>> {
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
    fn pointer_storage(
        &mut self,
        ty: &mir::Type,
    ) -> StorageResult<lir::StorageLayout<lir::RawPointee>> {
        let ty = self.value_type(ty);
        let layout = self.target.projection.linear_layout(&ty)?;
        Ok(
            match storage::bind_bytes(
                ty,
                layout.geometry.size(),
                layout.geometry.alignment().get(),
            )? {
                lir::StorageLayout::ZeroSized(z) => lir::StorageLayout::ZeroSized(z),
                lir::StorageLayout::NonZero(bytes) => {
                    lir::StorageLayout::NonZero(lir::RawPointee::Linear {
                        bytes,
                        fields: layout.fields.into_boxed_slice(),
                    })
                }
            },
        )
    }
    fn value_layout(&self, ty: &mir::Type) -> StorageResult<(u64, u64)> {
        let projection = self.target.projection;
        let layout = projection
            .linear_layout(&projection.ty(self.module, ty))?
            .geometry;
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
            mir::ExprKind::ForeignCallbackRegister { bridge, closure } => {
                use task_context::ContextOps;
                let target = *self
                    .target
                    .requests
                    .callbacks
                    .get(bridge)
                    .ok_or(Invalid("missing managed callback entry"))?;
                let definition = &self.module.foreign_callback_bridges[*bridge];
                let one_shot = definition.mode
                    == self.module.foreign_callback_families[definition.family]
                        .modes
                        .one_shot();
                let closure = self.lower_expr(closure)?;
                let snapshot = self.current_task_field(0)?;
                let out = self.new_temp(ty);
                self.emit(Operation::RegisterCallback {
                    out,
                    target,
                    closure,
                    snapshot,
                    one_shot,
                });
                Ok(lir::Value::Temp(out))
            }
            mir::ExprKind::ForeignCallbackOperation {
                operation,
                callback,
            } => {
                use mir::ForeignCallbackOperation as Action;
                let callback = self.lower_expr(callback)?;
                match operation {
                    Action::Retain(_) => {
                        self.emit(Operation::RetainCallback { callback });
                        Ok(callback)
                    }
                    Action::Release(_) => {
                        self.emit(Operation::ReleaseCallback { callback });
                        Ok(self.zero(ty))
                    }
                    Action::State(_) | Action::Failure(_) => {
                        let out = self.new_temp(ty);
                        self.emit(if matches!(operation, Action::State(_)) {
                            Operation::CallbackState { out, callback }
                        } else {
                            Operation::CallbackFailure { out, callback }
                        });
                        Ok(lir::Value::Temp(out))
                    }
                }
            }
            mir::ExprKind::FunctionAddress { callback } => {
                let target = *self
                    .target
                    .requests
                    .addresses
                    .get(callback)
                    .ok_or(Invalid("missing static function entry"))?;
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
        self.wasm_call(call, ty)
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
