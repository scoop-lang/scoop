//! Explicit safepoint placement and complete root-plan construction.
//!
//! This pass runs after one function's CFG and physical LIR types are final.
//! It inserts managed entry/explicit-loop-header polls, computes backward liveness once,
//! and fills every protocol-specific root plan. Codegen consumes these plans;
//! it never rediscovers CFG safepoints or source liveness.

use std::collections::HashSet;

use la_arena::Arena;
use scoop_lir as lir;

use super::function::{LoweredFunction, MappedLoopHeaderPollTarget};
use super::storage::{lir_size_align, native_scan};
use super::{LoweringContext, StorageLoweringError, StorageResult};

mod direct_calls;
mod polls;

mod identity;
mod leaf;
mod plans;
mod release;
mod roots;
pub(crate) use release::validate as validate_release_bodies;

#[cfg(test)]
#[path = "tests/dataflow.rs"]
mod dataflow_tests;

use crate::control_flow::arena_index;
use identity::*;
use lir::dataflow::{
    ValueSlot as LiveValue, call_def, terminator_def, visit_instruction_defs,
    visit_instruction_uses, visit_terminator_uses,
};
use plans::*;
use polls::insert_polls;
use roots::RootSources;

#[derive(Debug, Default)]
pub(super) struct PendingSafepointSites {
    roles: Vec<lir::SafepointSiteRole>,
}

impl PendingSafepointSites {
    pub(super) fn allocate(&mut self, role: lir::SafepointSiteRole) -> lir::SafepointSiteRef {
        let index = u32::try_from(self.roles.len())
            .expect("one LIR function cannot contain more than u32::MAX safepoints");
        self.roles.push(role);
        lir::SafepointSiteRef::from_u32(index)
    }

    fn role(&self, site: lir::SafepointSiteRef) -> lir::SafepointSiteRole {
        self.roles[site.into_u32() as usize]
    }
}

pub(super) fn complete_function(
    context: &LoweringContext,
    mut lowered: LoweredFunction,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
    poll_signature: &lir::ScoopAbiSignature,
) -> StorageResult<lir::Function> {
    normalize(&mut lowered);
    finish(context, lowered, structs, enums, poll_signature, false)
}

fn normalize(lowered: &mut LoweredFunction) {
    crate::control_flow::normalize(&mut lowered.function, |blocks| {
        lowered.loop_header_polls = lowered
            .loop_header_polls
            .iter()
            .filter_map(|target| {
                blocks[arena_index(target.block())].map(MappedLoopHeaderPollTarget::new)
            })
            .collect();
    });
}

pub(super) fn complete_functions(
    context: &LoweringContext,
    mut functions: Vec<LoweredFunction>,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
    poll_signature: &lir::ScoopAbiSignature,
    optimization: lir::OptimizationMode,
) -> StorageResult<Vec<lir::Function>> {
    for function in &mut functions {
        normalize(function);
    }
    let leaves = if optimization == lir::OptimizationMode::Release {
        direct_calls::specialize(context, &mut functions, structs, enums)?
    } else {
        vec![false; functions.len()]
    };
    functions
        .into_iter()
        .zip(leaves)
        .map(|(f, leaf)| finish(context, f, structs, enums, poll_signature, leaf))
        .collect()
}

fn finish(
    context: &LoweringContext,
    mut lowered: LoweredFunction,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
    poll_signature: &lir::ScoopAbiSignature,
    known_leaf: bool,
) -> StorageResult<lir::Function> {
    let entry_kind = if matches!(
        lowered
            .function
            .execution
            .callable_body
            .identity_record()
            .key()
            .kind(),
        scoop_identity::CallableBodyKeyKind::RootGateway { .. }
            | scoop_identity::CallableBodyKeyKind::NativeAppGateway { .. }
            | scoop_identity::CallableBodyKeyKind::InitializationStartupGateway(_)
    ) {
        Some(lir::ManagedPollKind::Gateway)
    } else if known_leaf
        || leaf::summary(context, &lowered.function, structs, enums, false)?.is_some()
    {
        None
    } else {
        Some(lir::ManagedPollKind::Full)
    };
    insert_polls(
        &mut lowered.function,
        &lowered.loop_header_polls,
        &mut lowered.pending_safepoints,
        poll_signature,
        entry_kind,
    );
    annotate_root_plans(context, &mut lowered.function, structs, enums)?;
    assign_safepoint_identities(&mut lowered.function, &lowered.pending_safepoints);
    Ok(lowered.function)
}
