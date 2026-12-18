//! Bounded leaves return to an active caller without introducing a safepoint.

use super::*;

pub(super) const INSTRUCTION_LIMIT: usize = 64;

pub(super) struct Summary {
    pub cost: usize,
    pub calls: Vec<lir::LocalFunctionId>,
}

pub(super) fn summary(
    context: &LoweringContext,
    function: &lir::Function,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
    direct_calls: bool,
) -> StorageResult<Option<Summary>> {
    if function.gc_effect == lir::GcEffect::NoGc {
        return Ok(None);
    }
    let Some(summary) = bounded_path(function, direct_calls) else {
        return Ok(None);
    };
    let types = function
        .execution
        .signature
        .arguments()
        .iter()
        .map(|argument| argument.logical_storage_type())
        .chain(function.execution.signature.result().logical_storage_type())
        .chain(function.locals.values().map(|local| local.ty()))
        .chain(function.temps.values().map(|temp| &temp.ty));
    for ty in types {
        if lir_size_align(context, ty, structs, enums)?.0 > 64 {
            return Ok(None);
        }
    }
    Ok(Some(summary))
}

fn bounded_path(function: &lir::Function, direct_calls: bool) -> Option<Summary> {
    let mut calls = Vec::new();
    let mut visited = vec![false; function.blocks.len()];
    let mut current = function.entry;
    let mut instructions = 0usize;
    loop {
        if std::mem::replace(&mut visited[arena_index(current)], true) {
            return None;
        }
        let block = &function.blocks[current];
        instructions = instructions
            .saturating_add(block.instructions.len())
            .saturating_add(1);
        if instructions > INSTRUCTION_LIMIT {
            return None;
        }
        for instruction in &block.instructions {
            if bounded_instruction(instruction) {
                continue;
            }
            if direct_calls
                && let lir::Instruction::Call { site } = instruction
                && matches!(site, lir::CallSite::Managed(_))
                && let lir::CallDestination::Local(target) =
                    site.destination(&function.execution.call_targets)
            {
                calls.push(target);
            } else {
                return None;
            }
        }
        match block.terminator {
            lir::Terminator::Return { .. } => {
                return Some(Summary {
                    cost: instructions,
                    calls,
                });
            }
            lir::Terminator::Br(next) => current = next,
            _ => return None,
        }
    }
}

fn bounded_instruction(instruction: &lir::Instruction) -> bool {
    use lir::Instruction as I;
    matches!(
        instruction,
        I::ProfileCounter(_)
            | I::BinOp { .. }
            | I::UnaryOp { .. }
            | I::IntegerUnary { .. }
            | I::IntegerBinary { .. }
            | I::SafeIntegerDivRem { .. }
            | I::IntegerCompare { .. }
            | I::IntegerCompareTo { .. }
            | I::IntegerShift { .. }
            | I::IntegerConvert { .. }
            | I::FloatUnary { .. }
            | I::FloatBinary { .. }
            | I::FloatConversion { .. }
            | I::MakeZstValue { .. }
            | I::MakeAggregate { .. }
            | I::ExtractValue { .. }
            | I::HeapLoad { .. }
            | I::Store { .. }
    )
}
