use super::*;

mod storage;

impl FunctionLowerer<'_> {
    pub(super) fn lower_class_alloc(
        &mut self,
        class_id: &mir::ClassId,
    ) -> StorageResult<lir::Value> {
        let size = match &self
            .module
            .classes
            .values()
            .nth(u32::from(class_id.into_raw()) as usize)
            .ok_or(StorageLoweringError::MissingClass(*class_id))?
            .representation
        {
            mir::ClassRepresentation::Declared(_) => {
                self.target.projection.class_layouts.get(*class_id)?.size
            }
            mir::ClassRepresentation::Intrinsic(mir::IntrinsicClassRepresentation::Throwable) => {
                lir::throwable_instance_shape(self.target.projection.context.target_profile())?
                    .minimum_size()
            }
            mir::ClassRepresentation::Intrinsic(_) => {
                return Err(StorageLoweringError::InvalidRepresentation(
                    "source class allocation requires a source constructor",
                ));
            }
        };
        let td = self.td_ref(&mir::Type::Class(*class_id));
        let object = self.emit_plain_call(
            LoweredCallDestination::managed_runtime(lir::ManagedRuntimeFunction::Alloc),
            vec![
                td,
                lir::Value::MachineScalar(lir::MachineScalarValue::ByteSize(size)),
            ],
        )?;
        if self
            .target
            .projection
            .class_layouts
            .needs_stable_address(*class_id)
        {
            self.emit_plain_call(
                LoweredCallDestination::no_gc_runtime(lir::NoGcRuntimeFunction::StabilizeFrame),
                vec![object],
            )?;
        }
        Ok(object)
    }

    pub(super) fn lower_closure_alloc(
        &mut self,
        class: &mir::ClosureClassId,
        captures: &[mir::ClosureCaptureInit],
    ) -> StorageResult<lir::Value> {
        let def = &self.module.closure_classes[*class];
        let (capture_offsets, size, _, _) = closure_shape(
            self.target.projection.context,
            self.module,
            self.target.projection.enums,
            def,
        )?;
        assert_eq!(
            captures.len(),
            def.captures.len(),
            "ClosureAlloc initializes every capture field"
        );
        let td =
            lir::Value::TypeDescriptor(self.target.projection.type_descriptors.for_closure(*class));
        let object = self.emit_plain_call(
            LoweredCallDestination::managed_runtime(lir::ManagedRuntimeFunction::Alloc),
            vec![
                td,
                lir::Value::MachineScalar(lir::MachineScalarValue::ByteSize(size)),
            ],
        )?;
        let invoke_function = self.module.closure_invoke_functions[def.invoke].function;
        let invoke = self.new_temp(lir::CODE_PTR);
        self.push(lir::Instruction::FunctionAddress {
            out: invoke,
            target: lir::FunctionAddressTarget::Local(
                self.target.projection.local_function_map[&invoke_function],
            ),
        });
        let (invoke_offset, _) = self.target.projection.context.closure_prefix();
        self.store_at_offset(
            object,
            invoke_offset,
            lir::Value::Temp(invoke),
            lir::CODE_PTR,
        );
        let mut initialized = vec![false; def.captures.len()];
        for capture in captures {
            let field = usize::try_from(capture.field())
                .expect("a closure field index fits the target address space");
            let capture_ty = &def
                .captures
                .get(field)
                .expect("ClosureAlloc names an existing physical field")
                .ty;
            assert_eq!(
                &capture.value().ty,
                capture_ty,
                "ClosureAlloc capture type matches its storage field"
            );
            assert!(
                !std::mem::replace(&mut initialized[field], true),
                "ClosureAlloc initializes each physical field once"
            );
            let value = self.lower_expr(capture.value())?;
            self.store_heap_value(object, capture_offsets[field], value, capture_ty)?;
        }
        assert!(
            initialized.into_iter().all(|initialized| initialized),
            "ClosureAlloc initializes every physical field"
        );
        Ok(object)
    }

    pub(super) fn lower_closure_capture(
        &mut self,
        ty: &mir::Type,
        closure: &mir::Expr,
        class: &mir::ClosureClassId,
        index: &u32,
    ) -> StorageResult<lir::Value> {
        let def = &self.module.closure_classes[*class];
        let capture_ty = &def.captures[*index as usize].ty;
        assert_eq!(
            ty, capture_ty,
            "a closure capture read has its declared storage type"
        );
        let (capture_offsets, _, _, _) = closure_shape(
            self.target.projection.context,
            self.module,
            self.target.projection.enums,
            def,
        )?;
        let closure = self.lower_expr(closure)?;
        let value = self.load_heap_value(closure, capture_offsets[*index as usize], ty)?;
        if let lir::Value::Temp(temporary) = value
            && let mir::DebugOrigin::Source(location) = &self.current_origin
            && let Some(environment) = self
                .module
                .meta
                .closure_environments
                .iter()
                .find(|environment| environment.class() == *class)
            && let Some(declaration) = self.target.projection.debug_declarations.get(
                &environment.identity().fields()[*index as usize]
                    .value_record()
                    .id(),
            )
        {
            self.debug_variables.push(lir::DebugBinding {
                declaration: declaration.clone(),
                location: location.clone(),
                ty: exact_type_record(self.module, ty).id(),
                storage: lir::DebugStorage::Temporary(temporary),
                managed: ref_scan(
                    self.target.projection.context,
                    self.module,
                    self.target.projection.enums,
                    ty,
                    0,
                )?
                .contains_reference(),
                parameter: None,
            });
        }
        Ok(value)
    }

    pub(super) fn lower_field_access(
        &mut self,
        ty: &mir::Type,
        receiver: &mir::Expr,
        index: &u32,
    ) -> StorageResult<lir::Value> {
        let receiver_ty = receiver.ty.clone();
        let receiver = self.lower_expr(receiver)?;
        if let mir::Type::Class(class_id) = receiver_ty {
            let offset = self
                .target
                .projection
                .class_layouts
                .field_offset(class_id, *index, ty)?;
            self.load_heap_value(receiver, offset, ty)
        } else {
            let c_layout = matches!(receiver_ty, mir::Type::Struct(id)
                if self.target.projection.structs[struct_def_id(id)].is_c_layout());
            let out_ty = if c_layout {
                self.c_storage_type(ty)
            } else {
                self.value_type(ty)
            };
            let out = self.new_temp(out_ty);
            self.push(lir::Instruction::ExtractValue {
                out,
                aggregate: receiver,
                index: *index,
            });
            let value = lir::Value::Temp(out);
            Ok(if c_layout {
                self.restore_c_value(ty, value)
            } else {
                value
            })
        }
    }

    pub(super) fn lower_atomic_field_load(
        &mut self,
        kind: &mir::MachineScalarKind,
        object: &mir::Expr,
        index: &u32,
    ) -> StorageResult<lir::Value> {
        let object_ty = object.ty.clone();
        let mir::Type::Class(class_id) = &object_ty else {
            return Err(StorageLoweringError::InvalidRepresentation(
                "atomic field load requires a class receiver",
            ));
        };
        if !kind.is_atomic_state() {
            return Err(StorageLoweringError::InvalidRepresentation(
                "only coroutine state has atomic class storage",
            ));
        }
        let offset = self.target.projection.class_layouts.field_offset(
            *class_id,
            *index,
            &mir::Type::MachineScalar(*kind),
        )?;
        let object = self.lower_expr(object)?;
        let kind = machine_scalar_kind(*kind);
        let out = self.new_temp(lir::LirType::MachineScalar(kind));
        self.push(lir::Instruction::MachineAtomicLoad {
            out,
            kind,
            object,
            offset,
        });
        Ok(lir::Value::Temp(out))
    }

    pub(super) fn lower_atomic_field_compare_exchange(
        &mut self,
        kind: &mir::MachineScalarKind,
        object: &mir::Expr,
        index: &u32,
        expected: &mir::Expr,
        replacement: &mir::Expr,
    ) -> StorageResult<lir::Value> {
        let object_ty = object.ty.clone();
        let mir::Type::Class(class_id) = &object_ty else {
            return Err(StorageLoweringError::InvalidRepresentation(
                "atomic compare-exchange requires a class receiver",
            ));
        };
        if !kind.is_atomic_state() {
            return Err(StorageLoweringError::InvalidRepresentation(
                "only coroutine state has atomic class storage",
            ));
        }
        if expected.ty != mir::Type::MachineScalar(*kind)
            || replacement.ty != mir::Type::MachineScalar(*kind)
        {
            return Err(StorageLoweringError::ClassFieldTypeMismatch {
                class: *class_id,
                index: *index,
            });
        }
        let offset = self.target.projection.class_layouts.field_offset(
            *class_id,
            *index,
            &mir::Type::MachineScalar(*kind),
        )?;
        let object = self.lower_expr(object)?;
        let expected = self.lower_expr(expected)?;
        let replacement = self.lower_expr(replacement)?;
        let kind = machine_scalar_kind(*kind);
        let out = self.new_temp(lir::LirType::MachineScalar(kind));
        self.push(lir::Instruction::MachineAtomicCompareExchange {
            out,
            kind,
            object,
            offset,
            expected,
            replacement,
        });
        Ok(lir::Value::Temp(out))
    }
}
