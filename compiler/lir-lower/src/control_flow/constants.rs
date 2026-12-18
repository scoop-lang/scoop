use std::collections::HashMap;

use super::*;

mod integers;
#[cfg(test)]
mod tests;
mod values;

use values::{boolean_value, known_result, known_value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KnownValue {
    Scalar(lir::Value),
    Variant(lir::LirVariantRef),
}

/// Propagate already evaluated constants along straight CFG chains before
/// assigning roots and sites. Joins and backedges begin with unknown facts.
pub(super) fn fold_constant_branches<E>(function: &mut lir::Function<E>) {
    if !function.blocks.values().any(|block| {
        matches!(
            block.terminator,
            lir::Terminator::CondBr { .. } | lir::Terminator::Switch { .. }
        )
    }) {
        return;
    }
    let mut address_taken = HashSet::new();
    for instruction in function
        .blocks
        .values()
        .flat_map(|block| &block.instructions)
    {
        match instruction {
            lir::Instruction::LocalAddress { local, .. } => {
                address_taken.insert(*local);
            }
            // Only an outbound C bridge can also take a local's address
            // directly. Its arguments are on the call, independent of the callee.
            lir::Instruction::Call { site } => {
                for arg in site.args() {
                    if let lir::Value::CArgumentStorage(storage) = arg.logical_value() {
                        address_taken.insert(storage.local());
                    }
                }
            }
            _ => {}
        }
    }
    let mut incoming = vec![0usize; function.blocks.len()];
    incoming[arena_index(function.entry)] = 1;
    for block in function.blocks.values() {
        for successor in block.terminator.successors() {
            incoming[arena_index(successor)] += 1;
        }
    }
    let starts = std::iter::once(function.entry)
        .chain(
            function
                .blocks
                .iter()
                .filter_map(|(id, _)| (incoming[arena_index(id)] != 1).then_some(id)),
        )
        .chain(function.blocks.iter().map(|(id, _)| id))
        .collect::<Vec<_>>();
    let mut visited = vec![false; function.blocks.len()];
    for mut id in starts {
        let mut constants = BlockConstants::default();
        while !visited[arena_index(id)] {
            visited[arena_index(id)] = true;
            let block = &mut function.blocks[id];
            for instruction in &block.instructions {
                constants.apply(instruction, &function.locals, &address_taken);
            }
            let target = match &block.terminator {
                lir::Terminator::CondBr {
                    cond,
                    then_block,
                    else_block,
                    ..
                } => boolean_value(*cond, &constants.values)
                    .map(|yes| if yes { *then_block } else { *else_block }),
                lir::Terminator::Switch {
                    domain,
                    value,
                    cases,
                    otherwise,
                    ..
                } => {
                    let bits = match known_value(*value, &constants.values) {
                        Some(KnownValue::Scalar(lir::Value::IntegerConst(i))) => Some(i.raw_bits()),
                        Some(KnownValue::Scalar(lir::Value::MachineScalar(
                            lir::MachineScalarValue::EnumTag(tag),
                        ))) => Some(u64::from(tag)),
                        _ => None,
                    };
                    bits.map(|bits| {
                        cases
                            .iter()
                            .find(|(key, _)| *key == domain.raw_bits(bits))
                            .map_or(*otherwise, |(_, id)| *id)
                    })
                }
                _ => None,
            };
            if let Some(target) = target {
                block.terminator = lir::Terminator::Br(target);
            }
            let lir::Terminator::Br(next) = block.terminator else {
                break;
            };
            if incoming[arena_index(next)] != 1 {
                break;
            }
            id = next;
        }
    }
}

#[derive(Default)]
struct BlockConstants {
    values: HashMap<LiveValue, KnownValue>,
    addresses: HashMap<LiveValue, lir::LocalId>,
}

impl BlockConstants {
    fn address(&self, value: lir::Value) -> Option<lir::LocalId> {
        self.addresses.get(&LiveValue::from_value(value)?).copied()
    }

    fn forget(&mut self, value: LiveValue) {
        self.values.remove(&value);
        self.addresses.remove(&value);
    }

    fn apply(
        &mut self,
        instruction: &lir::Instruction,
        locals: &Arena<lir::Local>,
        address_taken: &HashSet<lir::LocalId>,
    ) {
        let mut result = known_result(instruction, &self.values);
        let mut address = match *instruction {
            lir::Instruction::LocalAddress { out, local } => Some((LiveValue::Temp(out), local)),
            lir::Instruction::Store { local, value } => self
                .address(value)
                .map(|target| (LiveValue::Local(local), target)),
            lir::Instruction::ULongToPtr { out, value }
            | lir::Instruction::PtrToULong { out, value } => self
                .address(value)
                .map(|target| (LiveValue::Temp(out), target)),
            _ => None,
        };
        let mut clobber_addresses = false;
        match instruction {
            // The callee can write through an escaped pointer even when it
            // never allocates or polls. A poll alone cannot change a local.
            lir::Instruction::Call { .. }
            | lir::Instruction::NativeGlobalLoad { .. }
            | lir::Instruction::NativeGlobalStore { .. }
            | lir::Instruction::NativeGlobalAddress { .. }
            | lir::Instruction::Wasm(
                lir::wasm::Operation::Call { .. }
                | lir::wasm::Operation::Dispatch { .. }
                | lir::wasm::Operation::Indirect { .. }
                | lir::wasm::Operation::C { .. }
                | lir::wasm::Operation::Host { .. }
                | lir::wasm::Operation::PrintTrace { .. },
            ) => clobber_addresses = true,
            lir::Instruction::RawStore {
                pointer,
                value,
                pointee,
            } => {
                if let Some(local) = self
                    .address(*pointer)
                    .filter(|local| locals[*local].ty() == pointee.bytes().storage_type())
                {
                    let destination = LiveValue::Local(local);
                    result = known_value(*value, &self.values)
                        .filter(|value| matches!(value, KnownValue::Scalar(_)))
                        .map(|value| (destination, value));
                    address = self.address(*value).map(|target| (destination, target));
                    self.forget(destination);
                } else {
                    clobber_addresses = true;
                }
            }
            lir::Instruction::RawLoad {
                out,
                pointer,
                pointee,
            } => {
                if let Some(local) = self
                    .address(*pointer)
                    .filter(|local| locals[*local].ty() == pointee.bytes().storage_type())
                {
                    let source = lir::Value::Local(local);
                    let destination = LiveValue::Temp(*out);
                    result = known_value(source, &self.values)
                        .filter(|value| matches!(value, KnownValue::Scalar(_)))
                        .map(|value| (destination, value));
                    address = self.address(source).map(|target| (destination, target));
                }
            }
            _ => {}
        }
        if clobber_addresses {
            for local in address_taken {
                self.forget(LiveValue::Local(*local));
            }
        }
        // Calls and unboxing can also write a local result slot.
        visit_instruction_defs(instruction, |definition| self.forget(definition));
        if let Some((definition, value)) = result {
            self.values.insert(definition, value);
        }
        if let Some((definition, target)) = address {
            self.addresses.insert(definition, target);
        }
    }
}
