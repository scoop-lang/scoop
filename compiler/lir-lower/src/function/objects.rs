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
}
