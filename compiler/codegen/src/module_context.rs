use super::*;

/// Module-level data function emission needs, bundled to keep
/// signatures small.
pub(crate) struct ModuleCtx<'a, 'ctx> {
    pub(crate) debug: Option<&'a crate::debug::DebugContext<'a, 'ctx>>,
    pub(crate) profile: ValidatedBackendProfile,
    pub(crate) profiling: bool,
    pub(crate) reuse_interface_values: bool,
    pub(crate) optimize_allocations: bool,
    pub(crate) optimize_reference_writes: bool,
    pub(crate) direct_array_regions: bool,
    pub(crate) allocation_initialization_limit: u64,
    pub(crate) optimize_tlab_range: bool,
    pub(crate) reuse_thread_addresses: bool,
    pub(crate) managed_address_space: ManagedAddressSpace,
    pub(crate) functions: &'a [Function],
    pub(crate) structs: &'a StructDefs,
    pub(crate) enums: &'a EnumDefs,
    pub(crate) extern_functions: &'a ExternFunctions,
    pub(crate) external_callables: &'a Arena<scoop_lir::ExternalCallable>,
    pub(crate) native_globals: &'a Arena<NativeGlobal>,
    pub(crate) native_global_bridges: &'a scoop_lir::NativeGlobalBridges,
    pub(crate) callback_bridges: &'a Arena<scoop_lir::CallbackBridge>,
    pub(crate) foreign_callback_families: &'a Arena<scoop_lir::ForeignCallbackFamily>,
    pub(crate) foreign_callback_bridges: &'a Arena<scoop_lir::ForeignCallbackBridge>,
    pub(crate) globals_arena: &'a Arena<Global>,
    pub(crate) globals: &'a BTreeMap<scoop_lir::GlobalId, GlobalValue<'ctx>>,
    pub(crate) initialization_units:
        &'a BTreeMap<scoop_lir::InitializationUnitId, GlobalValue<'ctx>>,
    pub(crate) arrays: &'a Arena<ArrayType>,
    pub(crate) array_tds: &'a BTreeMap<ArrayTypeId, GlobalValue<'ctx>>,
    pub(crate) type_descriptors: &'a Arena<scoop_lir::TypeDescriptor>,
    pub(crate) type_tds: &'a BTreeMap<scoop_lir::TypeDescriptorId, GlobalValue<'ctx>>,
    pub(crate) external_type_tds:
        &'a BTreeMap<scoop_lir::ExternalTypeDescriptorId, GlobalValue<'ctx>>,
    pub(crate) target_data: &'a inkwell::targets::TargetData,
}

fn compiler_root_source_key(source: scoop_lir::CallerRootSource) -> (u8, u32) {
    match source {
        scoop_lir::CallerRootSource::Param(index) => (0, index),
        scoop_lir::CallerRootSource::Local(id) => (1, id.into_raw().into_u32()),
        scoop_lir::CallerRootSource::Temp(id) => (2, id.into_raw().into_u32()),
    }
}

pub(crate) fn root_storage_sources(function: &Function) -> Vec<scoop_lir::CallerRootSource> {
    let mut sources = HashSet::new();
    for (_, block) in function.blocks.iter() {
        for instruction in &block.instructions {
            match instruction {
                Instruction::ManagedPoll { site } => {
                    sources.extend(site.live.as_slice().iter().map(|value| value.source));
                }
                Instruction::BoxValue { live, .. }
                | Instruction::ArrayAllocDynamic { live, .. }
                | Instruction::ArrayAlloc { live, .. }
                | Instruction::ArrayAssembly { live, .. }
                | Instruction::StringConcat { live, .. }
                | Instruction::StringCopy { live, .. }
                | Instruction::ArrayClone { live, .. } => {
                    sources.extend(live.as_slice().iter().map(|value| value.source));
                }
                Instruction::Call { site } => match site {
                    scoop_lir::CallSite::Managed(site) => {
                        sources.extend(site.live.as_slice().iter().map(|value| value.source));
                    }
                    scoop_lir::CallSite::NativeSafe(site) => {
                        sources.extend(site.roots.as_slice().iter().map(|root| root.source));
                    }
                    scoop_lir::CallSite::NativeBorrowed(site) => {
                        sources.extend(site.roots.as_slice().iter().map(|root| root.source));
                    }
                    scoop_lir::CallSite::NoGc(_)
                    | scoop_lir::CallSite::ReleaseScoop(_)
                    | scoop_lir::CallSite::NativeGcLeaf(_)
                    | scoop_lir::CallSite::ReleaseNativeLeaf(_) => {}
                },
                Instruction::NativeGlobalLoad { protocol, .. }
                | Instruction::NativeGlobalStore { protocol, .. }
                | Instruction::NativeGlobalAddress { protocol, .. } => {
                    sources.extend(protocol.roots().iter().map(|root| root.source));
                }
                _ => {}
            }
        }
    }
    for (_, block) in function.blocks.iter() {
        if let Terminator::Invoke {
            site: scoop_lir::InvokeSite::Managed(site),
        } = &block.terminator
        {
            sources.extend(site.roots.as_slice().iter().map(|root| root.root.source));
        }
    }
    let mut sources = sources.into_iter().collect::<Vec<_>>();
    sources.sort_by_key(|source| compiler_root_source_key(*source));
    sources
}

pub(crate) fn instruction_temp_defs(instruction: &Instruction) -> [Option<TempId>; 2] {
    let mut values = [None; 2];
    let mut slots = values.iter_mut();
    scoop_lir::dataflow::visit_instruction_defs(instruction, |definition| {
        if let scoop_lir::dataflow::ValueSlot::Temp(temp) = definition {
            *slots
                .next()
                .expect("only exception pads have two temporary results") = Some(temp);
        }
    });
    values
}

pub(crate) fn compiler_unwind_plan(
    function: &Function,
) -> (
    HashMap<scoop_lir::BlockId, Vec<&scoop_lir::CallerRoot>>,
    HashSet<scoop_lir::BlockId>,
) {
    let mut sources = HashMap::<_, HashMap<_, _>>::new();
    let mut blocks = HashSet::new();
    for (_, block) in function.blocks.iter() {
        {
            let Terminator::Invoke { site } = &block.terminator else {
                continue;
            };
            blocks.insert(site.unwind());
            if let scoop_lir::InvokeSite::Managed(site) = site {
                let entry = sources.entry(site.unwind).or_default();
                entry.extend(
                    site.roots
                        .as_slice()
                        .iter()
                        .filter(|root| root.unwind_live)
                        .map(|root| (root.root.source, &root.root)),
                );
            }
        }
    }
    let sources = sources
        .into_iter()
        .map(|(block, set)| {
            let mut set = set.into_values().collect::<Vec<_>>();
            set.sort_by_key(|root| compiler_root_source_key(root.source));
            (block, set)
        })
        .collect();
    (sources, blocks)
}
