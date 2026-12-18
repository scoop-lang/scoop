use super::*;
use std::collections::HashMap;

/// Locals and parameters already carry their scans. Only instruction
/// temporaries need a storage lookup, shared by all sites in this CFG.
pub(super) struct RootSources<'a> {
    context: &'a LoweringContext,
    function: &'a lir::Function,
    structs: &'a lir::StructDefs,
    enums: &'a lir::EnumDefs,
    temporaries: HashMap<&'a lir::LirType, lir::RefScan>,
}

impl<'a> RootSources<'a> {
    pub(super) fn new(
        context: &'a LoweringContext,
        function: &'a lir::Function,
        structs: &'a lir::StructDefs,
        enums: &'a lir::EnumDefs,
    ) -> Self {
        Self {
            context,
            function,
            structs,
            enums,
            temporaries: HashMap::new(),
        }
    }

    pub(super) fn scan(&mut self, value: LiveValue) -> StorageResult<&lir::RefScan> {
        let invalid = || {
            StorageLoweringError::InvalidRepresentation(
                "root source is outside the function's parameters, locals or temporaries",
            )
        };
        match value {
            LiveValue::Param(index) => Ok(self
                .function
                .execution
                .signature
                .arguments()
                .get(index as usize)
                .ok_or_else(invalid)?
                .scan()),
            LiveValue::Local(id) => {
                let local = self
                    .function
                    .locals
                    .values()
                    .nth(arena_index(id))
                    .ok_or_else(invalid)?;
                Ok(local
                    .storage()
                    .value()
                    .map_or(&lir::RefScan::None, lir::NativeValue::scan))
            }
            LiveValue::Temp(id) => {
                let ty = &self
                    .function
                    .temps
                    .values()
                    .nth(arena_index(id))
                    .ok_or_else(invalid)?
                    .ty;
                Ok(match self.temporaries.entry(ty) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(native_scan(self.context, ty, self.structs, self.enums, 0)?)
                    }
                })
            }
        }
    }

    pub(super) fn caller_roots(
        &mut self,
        live: &HashSet<LiveValue>,
    ) -> StorageResult<Vec<lir::CallerRoot>> {
        let mut roots = Vec::new();
        for value in sorted_live(live) {
            if let Some(root) = self.caller_root(value)? {
                roots.push(root);
            }
        }
        Ok(roots)
    }

    fn caller_root(&mut self, value: LiveValue) -> StorageResult<Option<lir::CallerRoot>> {
        let scan = self.scan(value)?.clone();
        Ok(lir::NonEmptyRefScan::new(scan).map(|scan| lir::CallerRoot {
            source: root_source(value),
            scan,
        }))
    }

    pub(super) fn statepoint_live_set(
        &mut self,
        live: &HashSet<LiveValue>,
    ) -> StorageResult<lir::StatepointLiveSet> {
        self.live_set(live, |_| true)
    }

    pub(super) fn managed_call_live_set(
        &mut self,
        live: &HashSet<LiveValue>,
        arguments: &[lir::AbiCallArgument],
    ) -> StorageResult<lir::StatepointLiveSet> {
        let mut roots = live.clone();
        self.include_managed_operands(
            &mut roots,
            arguments.iter().map(|argument| argument.logical_value()),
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
        self.live_set(&roots, |value| restored.contains(&value))
    }

    fn live_set(
        &mut self,
        live: &HashSet<LiveValue>,
        restore: impl Fn(LiveValue) -> bool,
    ) -> StorageResult<lir::StatepointLiveSet> {
        let mut values = Vec::new();
        for value in sorted_live(live) {
            let scan = self.scan(value)?;
            let mut offsets = Vec::new();
            flatten_scan(scan, &mut offsets)?;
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
        &mut self,
        roots: &mut HashSet<LiveValue>,
        operands: impl IntoIterator<Item = lir::Value>,
    ) -> StorageResult<()> {
        for operand in operands {
            if let Some(value) = LiveValue::from_value(operand)
                && self.scan(value)?.contains_reference()
            {
                roots.insert(value);
            }
        }
        Ok(())
    }

    pub(super) fn exceptional_root_set(
        &mut self,
        site: &lir::ManagedInvokeSite,
        live_in: &[HashSet<LiveValue>],
    ) -> StorageResult<lir::ExceptionalRootSet> {
        let mut normal = live_in[arena_index(site.normal)].clone();
        if let Some(definition) = call_def(site.call.result()) {
            normal.remove(&definition);
        }
        let unwind = &live_in[arena_index(site.unwind)];
        let mut roots = normal.union(unwind).copied().collect::<HashSet<_>>();
        self.include_managed_operands(
            &mut roots,
            site.call
                .args()
                .iter()
                .map(|argument| argument.logical_value()),
        )?;
        let mut exceptional = Vec::new();
        for value in sorted_live(&roots) {
            if let Some(root) = self.caller_root(value)? {
                exceptional.push(lir::ExceptionalRoot {
                    root,
                    normal_live: normal.contains(&value),
                    unwind_live: unwind.contains(&value),
                });
            }
        }
        Ok(lir::ExceptionalRootSet::new(exceptional))
    }
}

fn sorted_live(live: &HashSet<LiveValue>) -> Vec<LiveValue> {
    let mut values = live.iter().copied().collect::<Vec<_>>();
    values.sort_unstable();
    values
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
