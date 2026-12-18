use super::*;

pub(super) fn materialize(
    context: &LoweringContext,
    roots: &IdentityRoots<'_>,
    module: &mir::Module,
    enums: &lir::EnumDefs,
    local_functions: &HashMap<mir::FunctionId, lir::LocalFunctionRef>,
    descriptors: &mut Arena<lir::TypeDescriptor>,
    refs: &mut TypeDescriptorRefs,
) -> StorageResult<()> {
    for function in crate::relations::required_function_types(module, roots) {
        let ty = mir::Type::Function(function);
        let runtime_type = runtime_type(module, &ty);
        let root = roots.for_type(&ty);
        let identity = lir::TypeDescriptorIdentity::new(runtime_type, root.clone())
            .expect("an exact function shape derives its structural descriptor identity");
        let instance_layout = lir::LayoutIdentity::managed_object(
            runtime_type.exact_type(),
            context.target_profile(),
            root,
        )
        .expect("an exact function shape derives its abstract instance layout");
        let vtable = lir::VtableRecord::new(&identity, Vec::new())
            .expect("an exact function shape derives its empty vtable identity");
        let descriptor = descriptors.alloc(lir::TypeDescriptor {
            release_policy: Default::default(),
            relations: crate::relations::signature(&module.function_types[function], |ty| {
                Ok(refs.for_type(ty))
            })?,
            diagnostic_name: mir::type_name(module, &ty),
            identity,
            instance_layout,
            instance_shape: lir::TypeInstanceShapeV1::abstract_ref(),
            inline_scan: lir::TypeDescriptorInlineScanV1::Null,
            parent: None,
            vtable,
            itables: Vec::new(),
        });
        refs.functions
            .insert(function, lir::TypeDescriptorRef::Local(descriptor));
    }
    for (closure, def) in module.closure_classes.iter() {
        if !roots.emits_closure(closure) {
            continue;
        }
        let (_, size, align, scan) = closure_shape(context, module, enums, def)?;
        let location = mir::GeneratedExactTypeLocation::Closure(closure);
        let runtime_type = generated_runtime_type(module, location);
        let root = roots.for_generated(location);
        let identity = lir::TypeDescriptorIdentity::new(runtime_type, root.clone())
            .expect("a closure exact type derives its descriptor identity");
        let instance_layout = lir::LayoutIdentity::managed_object(
            runtime_type.exact_type(),
            context.target_profile(),
            root,
        )
        .expect("a closure exact type derives its instance layout identity");
        assert_eq!(
            def.bridges.len(),
            1,
            "a closure has one fixed dynamic invoke"
        );
        let vtable = lir::VtableRecord::new(
            &identity,
            vec![lir::DispatchEntry {
                callable: lir::CallableRef::Local(
                    local_functions[&def.bridges[0].function].declaration(),
                ),
            }],
        )
        .expect("a closure exact type derives its dynamic invoke table");
        let descriptor = descriptors.alloc(lir::TypeDescriptor {
            release_policy: Default::default(),
            relations: Default::default(),
            diagnostic_name: def.name.clone(),
            identity,
            instance_layout,
            instance_shape: lir::TypeInstanceShapeV1::fixed_object(
                context.target_profile(),
                size,
                align,
                scan,
            )?,
            inline_scan: lir::TypeDescriptorInlineScanV1::Null,
            parent: Some(refs.functions[&def.function_type]),
            vtable,
            itables: Vec::new(),
        });
        refs.closures
            .insert(closure, lir::TypeDescriptorRef::Local(descriptor));
    }
    Ok(())
}
