//! Bind native storage, call targets and collector-specific state once per
//! module. Ordinary definitions and release hooks share the same body walk.
use super::*;

pub(crate) enum Body<'a> {
    Function(mir::FunctionId),
    ReleaseHook(&'a mir::ReleaseHook),
}

pub(crate) struct Projection<'a> {
    pub(crate) module: &'a mir::Module,
    pub(crate) optimization: lir::OptimizationMode,
    pub(crate) debug_declarations: &'a debug::Declarations,
    pub(crate) context: &'a LoweringContext,
    pub(crate) global_map: &'a HashMap<mir::ImmortalConstId, lir::GlobalId>,
    pub(crate) storage_globals: &'a HashMap<mir::GlobalId, StorageGlobal>,
    /// Complete value layouts used to classify return conventions and scans.
    pub(crate) structs: &'a lir::StructDefs,
    /// Enum definitions with complete fixed value representations.
    pub(crate) enums: &'a lir::EnumDefs,
    pub(crate) class_layouts: &'a ClassLayouts<'a>,
    /// Complete class-application to array-metadata mapping produced before
    /// any function is lowered.
    pub(crate) array_types: &'a HashMap<mir::ClassId, lir::ArrayTypeId>,
    /// Complete typed TypeDescriptor graph built before body lowering.
    pub(crate) type_descriptors: &'a TypeDescriptorRefs,
    pub(crate) local_function_map: &'a HashMap<mir::FunctionId, lir::LocalFunctionRef>,
    pub(crate) function_signatures: &'a HashMap<mir::FunctionId, lir::ScoopAbiSignature>,
    pub(crate) external_callables: &'a Arena<lir::ExternalCallable>,
    pub(crate) external_callable_map:
        &'a HashMap<mir::ExternalCallableUseId, lir::ExternalCallableId>,
    pub(crate) callback_map: &'a HashMap<mir::CallbackBridgeId, lir::CallbackBridgeId>,
    pub(crate) extern_functions: &'a lir::ExternFunctions,
    pub(crate) extern_function_refs: &'a HashMap<mir::ExternFunctionId, LoweredExternFunctionRef>,
    pub(crate) bridge_signatures: &'a HashMap<lir::ExternFunctionId, lir::ScoopAbiSignature>,
    pub(crate) signatures: &'a abi::plans::Signatures,
}

impl Projection<'_> {
    pub(crate) fn lower(
        &self,
        globals: &mut Arena<lir::Global>,
        callable_body: lir::CallableBodyIdentity,
        body: Body<'_>,
    ) -> StorageResult<LoweredFunction> {
        let module = self.module;
        let optimization = self.optimization;
        let (function, signature, id) = match body {
            Body::Function(id) => (
                &module.functions[id],
                &self.function_signatures[&id],
                Some(id),
            ),
            Body::ReleaseHook(hook) => (
                &hook.code,
                self.signatures
                    .plans
                    .scoop(self.signatures.requests.release),
                None,
            ),
        };
        let known_receiver_class = id.and_then(|id| {
            module
                .meta
                .interface_adjusts
                .iter()
                .find(|adjust| adjust.function() == id)
                .map(|adjust| adjust.class())
        });
        let loop_latches = id.and_then(|id| module.meta.profiling.loop_latches.get(&id));
        let frame_places = id.and_then(|id| self.class_layouts.frame_places(id));
        let mir::LocalAddresses {
            required: address_taken,
            observable: observable_addresses,
        } = bindings::addresses(function, frame_places);
        let mut bindings = bindings::Bindings::new(function, &address_taken);
        let storage_plan =
            value_slots::Plan::new(function, signature, &observable_addresses, &address_taken);

        assert_eq!(
            function.params.len() + usize::from(callable_body.release_owner().is_some()),
            signature.logical_argument_count(),
            "preclassified function signature preserves logical arity"
        );
        for (param, abi_argument) in function.params.iter().zip(signature.arguments()) {
            assert_eq!(
                &lir_type(module, &param.ty),
                abi_argument.logical_storage_type(),
                "preclassified function parameter preserves its LIR storage type"
            );
        }

        // Address-observed coroutine locals bind directly to the hidden
        // frame parameter, including on resumption through the failure edge.

        for (mir_id, local) in function.body.locals.iter() {
            if bindings.local_map.contains_key(&mir_id) || storage_plan.root(mir_id) != mir_id {
                continue;
            }
            if storage_plan.in_register(mir_id) {
                let temp = bindings.temps.alloc(lir::Temp {
                    ty: lir_type(module, &local.ty),
                });
                bindings.local_map.insert(mir_id, LocalSlot::Register(temp));
                continue;
            }
            let place = if storage_plan.is_incoming(mir_id) {
                let lir::AbiReturn::Indirect(value) = signature.result() else {
                    unreachable!("sret plan requires an indirect result");
                };
                lir::Local::new(
                    &local.name,
                    lir::LocalStorage::IncomingResult(value.clone()),
                )
            } else {
                places::source_local(
                    self.context,
                    module,
                    local,
                    address_taken.contains(&mir_id),
                    self.structs,
                    self.enums,
                )?
            };
            let place = if let Some(&saved) = frame_places.and_then(|places| places.get(&mir_id)) {
                let owner = module.meta.coroutine_saved_values[saved].field().class();
                debug_assert_eq!(function.params[0].ty, mir::Type::Class(owner));
                place.in_coroutine_frame(0, self.class_layouts.place_offset(saved)?)
            } else {
                place
            };
            bindings
                .local_map
                .insert(mir_id, LocalSlot::Slot(bindings.locals.alloc(place)));
        }
        for (id, _) in function.body.locals.iter() {
            let root = storage_plan.root(id);
            if root != id {
                bindings.local_map.insert(id, bindings.local_map[&root]);
            }
        }
        let (fresh_results, argument_slots) = storage_plan.lower(&bindings.local_map);

        // Unit-returning functions are void at the LLVM level (DESIGN 2.4).
        let returns_void = matches!(signature.result(), lir::AbiReturn::UnitVoid);
        assert_eq!(returns_void, function.return_ty == mir::Type::Unit);
        if let Some(storage_type) = signature.result().logical_storage_type() {
            assert_eq!(
                storage_type,
                &lir_type(module, &function.return_ty),
                "preclassified function result preserves its LIR storage type"
            );
        }

        let mut entry = bindings.entry;
        let loop_header_polls = function
            .body
            .loop_headers
            .iter()
            .map(|target| {
                MappedLoopHeaderPollTarget::new(bindings.block_map[&target.native_poll()])
            })
            .collect();
        let mut pending_safepoints = safepoints::PendingSafepointSites::default();
        let mut lowerer = bindings.begin(
            module,
            function,
            Native {
                call_targets: Default::default(),
                projection: self,
                callable_body,
                gc_effect: function.gc_effect,
                known_receiver: known_receiver_class.map(|class| (function.params[0].local, class)),
                interface_tables: interface_tables::TableCache::new(
                    optimization,
                    address_taken.clone(),
                ),
                interface_queries: interface_queries::QueryCache::default(),
                loop_boxes: boxing::LoopBoxes::default(),
                globals,
                cstr_count: 0,
                pending_safepoints: &mut pending_safepoints,
                fresh_results,
                argument_slots,
                hidden_count: 0,
                trap_blocks: HashMap::new(),
                trap_messages: HashMap::new(),
                exception_states: HashMap::new(),
                checks: Default::default(),
            },
        );
        lowerer.debug_variables = self.debug_variables(function, signature, &lowerer);
        for (state, _) in function.body.exception_states.iter() {
            let slots = ExceptionSlots {
                record: lowerer.new_hidden_local(lir::LirType::ExceptionRecord)?,
                raw: lowerer.new_hidden_local(lir::RAW_PTR)?,
                caught: lowerer.new_hidden_local(lir::MANAGED_PTR)?,
            };
            lowerer.target.exception_states.insert(state, slots);
        }
        if optimization == lir::OptimizationMode::Release {
            entry = lowerer.prepare_interface_queries(function, &address_taken, entry)?;
            entry = lowerer.prepare_loop_boxes(function, &address_taken, entry)?;
        }
        lowerer.copy_addressed_parameters(function, &address_taken, entry);
        if optimization == lir::OptimizationMode::Release {
            lowerer.target.checks =
                interface_checks::Plan::new(module, &function.body, &address_taken, &mut lowerer)?;
        }
        lowerer.lower_blocks(function, loop_latches)?;
        Ok(LoweredFunction {
            function: lowerer.finish(function, entry, |target| lir::NativeExecution {
                call_targets: target.call_targets,
                callable_body: target.callable_body,
                signature: signature.clone(),
                safepoints: Default::default(),
            }),
            loop_header_polls,
            pending_safepoints,
        })
    }

    fn debug_variables(
        &self,
        function: &mir::Function,
        signature: &lir::ScoopAbiSignature,
        lowerer: &FunctionLowerer<'_>,
    ) -> Vec<lir::DebugBinding> {
        let module = self.module;
        let locals = &lowerer.locals;
        let local_map = &lowerer.local_map;
        function
            .body
            .locals
            .iter()
            .filter_map(|(local, definition)| {
                let mir::DebugVariable::Source {
                    declaration,
                    location,
                    parameter,
                } = &definition.debug_variable
                else {
                    return None;
                };
                Some(lir::DebugBinding {
                    declaration: declaration.clone(),
                    location: location.clone(),
                    ty: exact_type_record(module, &definition.ty).id(),
                    storage: match local_map[&local] {
                        LocalSlot::Param(index) => lir::DebugStorage::Parameter(index),
                        LocalSlot::Slot(id) => lir::DebugStorage::Local(id),
                        LocalSlot::Register(id) => lir::DebugStorage::Temporary(id),
                    },
                    managed: match local_map[&local] {
                        LocalSlot::Register(_) => false,
                        LocalSlot::Param(index) => signature.arguments()[index as usize]
                            .scan()
                            .contains_reference(),
                        LocalSlot::Slot(id) => match locals[id].storage() {
                            lir::LocalStorage::Wasm { .. } => unreachable!(
                                "native debug storage is bound by the native place planner"
                            ),
                            lir::LocalStorage::NonZero(value)
                            | lir::LocalStorage::IncomingResult(value) => {
                                value.scan().contains_reference()
                            }
                            lir::LocalStorage::LogicalZst(_)
                            | lir::LocalStorage::AddressableZst(_) => false,
                        },
                    },
                    parameter: parameter.or_else(|| {
                        function
                            .params
                            .iter()
                            .position(|param| param.local == local)
                            .map(|index| std::num::NonZeroU32::new(index as u32 + 1).unwrap())
                    }),
                })
            })
            .collect()
    }
}
