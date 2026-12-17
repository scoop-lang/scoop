use super::*;

pub(super) fn live_value_ty(
    value: LiveValue,
    function: &lir::Function,
) -> StorageResult<&lir::LirType> {
    root_source(value)
        .storage_type(function)
        .ok_or(StorageLoweringError::InvalidRepresentation(
            "root source is outside the function's parameters, locals or temporaries",
        ))
}

pub(super) fn sorted_live(live: &HashSet<LiveValue>) -> Vec<LiveValue> {
    let mut values = live.iter().copied().collect::<Vec<_>>();
    values.sort_unstable();
    values
}

pub(super) fn caller_roots(
    context: &LoweringContext,
    live: &HashSet<LiveValue>,
    function: &lir::Function,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<Vec<lir::CallerRoot>> {
    let mut roots = Vec::new();
    for value in sorted_live(live) {
        if let Some(root) = caller_root(context, value, function, structs, enums)? {
            roots.push(root);
        }
    }
    Ok(roots)
}

pub(super) fn caller_root(
    context: &LoweringContext,
    value: LiveValue,
    function: &lir::Function,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<Option<lir::CallerRoot>> {
    let scan = native_scan(context, live_value_ty(value, function)?, structs, enums, 0)?;
    Ok(lir::NonEmptyRefScan::new(scan).map(|scan| lir::CallerRoot {
        source: root_source(value),
        scan,
    }))
}

pub(super) fn statepoint_live_set(
    context: &LoweringContext,
    live: &HashSet<LiveValue>,
    function: &lir::Function,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<lir::StatepointLiveSet> {
    live_set(context, live, function, structs, enums, |_| true)
}

pub(super) fn managed_call_live_set(
    context: &LoweringContext,
    live: &HashSet<LiveValue>,
    arguments: &[lir::AbiCallArgument],
    function: &lir::Function,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<lir::StatepointLiveSet> {
    let mut roots = live.clone();
    include_managed_operands(
        context,
        &mut roots,
        arguments.iter().map(|argument| argument.logical_value()),
        function,
        structs,
        enums,
    )?;
    let mut restored = live.clone();
    for argument in arguments {
        if let lir::AbiCallArgument::Indirect(_) = argument
            && let Some(value) = LiveValue::from_value(argument.logical_value())
        {
            // An AS0 by-value address does not expose its managed leaves to
            // RS4GC. Keep their explicit uses even when the source dies here.
            restored.insert(value);
        }
    }
    live_set(context, &roots, function, structs, enums, |value| {
        restored.contains(&value)
    })
}

fn live_set(
    context: &LoweringContext,
    live: &HashSet<LiveValue>,
    function: &lir::Function,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
    restore: impl Fn(LiveValue) -> bool,
) -> StorageResult<lir::StatepointLiveSet> {
    let mut values = Vec::new();
    for value in sorted_live(live) {
        let ty = live_value_ty(value, function)?;
        let scan = native_scan(context, ty, structs, enums, 0)?;
        let mut offsets = Vec::new();
        flatten_scan(&scan, &mut offsets)?;
        offsets.sort_unstable();
        offsets.dedup();
        if offsets.is_empty() {
            continue;
        }
        let leaves = lir::ManagedLeafPaths::new(
            offsets
                .into_iter()
                .map(|byte_offset| lir::ManagedLeafPath { byte_offset })
                .collect(),
        )
        .ok_or(StorageLoweringError::InvalidRepresentation(
            "managed leaf paths must be nonempty and strictly ordered",
        ))?;
        values.push(lir::StatepointLiveValue {
            source: root_source(value),
            leaves,
            restore: restore(value),
        });
    }
    lir::StatepointLiveSet::new(values).ok_or(StorageLoweringError::InvalidRepresentation(
        "statepoint sources must be strictly ordered",
    ))
}

pub(super) fn include_managed_operands(
    context: &LoweringContext,
    roots: &mut HashSet<LiveValue>,
    operands: impl IntoIterator<Item = lir::Value>,
    function: &lir::Function,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<()> {
    for operand in operands {
        if let Some(value) = LiveValue::from_value(operand)
            && native_scan(context, live_value_ty(value, function)?, structs, enums, 0)?
                .contains_reference()
        {
            roots.insert(value);
        }
    }
    Ok(())
}

pub(super) fn exceptional_root_set(
    context: &LoweringContext,
    site: &lir::ManagedInvokeSite,
    live_in: &[HashSet<LiveValue>],
    function: &lir::Function,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<lir::ExceptionalRootSet> {
    let mut normal = live_in[arena_index(site.normal)].clone();
    if let Some(definition) = call_def(site.call.result()) {
        normal.remove(&definition);
    }
    let unwind = &live_in[arena_index(site.unwind)];
    let mut roots = normal.union(unwind).copied().collect::<HashSet<_>>();
    include_managed_operands(
        context,
        &mut roots,
        site.call
            .args()
            .iter()
            .map(|argument| argument.logical_value()),
        function,
        structs,
        enums,
    )?;
    let mut exceptional = Vec::new();
    for value in sorted_live(&roots) {
        if let Some(root) = caller_root(context, value, function, structs, enums)? {
            exceptional.push(lir::ExceptionalRoot {
                root,
                normal_live: normal.contains(&value),
                unwind_live: unwind.contains(&value),
            });
        }
    }
    Ok(lir::ExceptionalRootSet::new(exceptional))
}

fn root_source(value: LiveValue) -> lir::CallerRootSource {
    match value {
        LiveValue::Param(index) => lir::CallerRootSource::Param(index),
        LiveValue::Local(id) => lir::CallerRootSource::Local(id),
        LiveValue::Temp(id) => lir::CallerRootSource::Temp(id),
    }
}

fn flatten_scan(scan: &lir::RefScan, offsets: &mut Vec<u64>) -> StorageResult<()> {
    match scan {
        lir::RefScan::None => {}
        lir::RefScan::References(references) => offsets.extend(references),
        lir::RefScan::Sequence(parts) => {
            for part in parts {
                flatten_scan(part, offsets)?;
            }
        }
        lir::RefScan::Array { .. } => {
            return Err(StorageLoweringError::InvalidRepresentation(
                "a statepoint leaf set cannot contain a variable object scan",
            ));
        }
    }
    Ok(())
}
