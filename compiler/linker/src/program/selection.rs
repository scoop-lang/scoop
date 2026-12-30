//! Select complete physical implementations before invoking the native linker.

use super::*;
use scoop_identity::{
    ObjectDefinitionPlanId, ObjectDefinitionPlanOwner, OdrMemberId, StrongDefinitionRole,
};

mod reachable;
mod safepoints;

#[derive(Default)]
pub(crate) struct SelectedMembers {
    pub(crate) shared_runtime: bool,
    members: BTreeSet<(ConeIdentity, SlibMemberId)>,
    definitions: BTreeMap<ConeIdentity, BTreeSet<ObjectDefinitionPlanId>>,
}

impl SelectedMembers {
    pub(super) fn new<'a>(
        closure: &ProgramLinkClosure,
        native_references: impl Iterator<Item = &'a str> + Clone,
    ) -> Result<Self, LinkError> {
        let shared = closure
            .artifacts()
            .any(|(a, _)| a.manifest().cone().kind() == scoop_slib::ConeKind::DynamicLibrary);
        let mut selection = Self::select(closure, native_references.clone(), shared, None)?;
        // The host may have no compile-time plugin dependencies. Only a live
        // reference to the loader changes the provider order and core closure.
        if !shared
            && closure.artifacts().any(|(artifact, symbols)| {
                symbols.requirements().iter().any(|r| {
                    matches!(
                        r.symbol(),
                        b"scoop_module_load"
                            | b"_scoop_module_load"
                            | b"scoop_module_start"
                            | b"_scoop_module_start"
                    ) && selection.contains(artifact.identity(), r.member())
                })
            })
        {
            selection = Self::select(closure, native_references, true, None)?;
        }
        selection.check_safepoints(closure)?;
        Ok(selection)
    }

    pub(crate) fn for_module<'a>(
        closure: &ProgramLinkClosure,
        cones: &BTreeSet<ConeIdentity>,
        native_references: impl Iterator<Item = &'a str>,
    ) -> Result<Self, LinkError> {
        Self::select(closure, native_references, true, Some(cones))
    }

    fn select<'a>(
        closure: &ProgramLinkClosure,
        native_references: impl Iterator<Item = &'a str>,
        shared_runtime: bool,
        scope: Option<&BTreeSet<ConeIdentity>>,
    ) -> Result<Self, LinkError> {
        let mut result = Self {
            shared_runtime,
            ..Self::default()
        };
        let mut shared = BTreeSet::<OdrMemberId>::new();
        // A separately deployed dependency must keep its own ODR providers,
        // independent of the identities of future consumers.
        let artifacts = if shared_runtime {
            closure.artifacts().collect()
        } else {
            scoop_lir::link_selection::provider_order(closure.artifacts(), |(artifact, _)| {
                artifact.identity()
            })
        };
        for (artifact, symbols) in artifacts {
            let cone = artifact.identity();
            let selected = result.definitions.entry(cone).or_default();
            if scope.is_some_and(|cones| !cones.contains(&cone)) {
                continue;
            }
            let surface = &artifact.production().definitions;
            for member in symbols.members() {
                let scoop_slib::ProgramLinkMember::Scoop { definitions, .. } = member else {
                    // Generated-C objects have ordinary provider ownership.
                    result.members.insert((cone, member.member()));
                    continue;
                };
                let plans = definitions.iter().map(|definition| {
                    surface.get(definition).map(|plan| (*definition, plan)).ok_or_else(|| error(scoop_source::DiagnosticCode::E2409, format!(
                        "Cone {cone}: object member {} refers to missing definition {definition}", member.member()
                    )))
                }).collect::<Result<Vec<_>, _>>()?;
                let image = plans
                    .iter()
                    .any(|plan| plan.1.role == StrongDefinitionRole::ImageDescriptor);
                if image {
                    if plans.len() != 1 {
                        return Err(error(
                            scoop_source::DiagnosticCode::E2409,
                            format!(
                                "Cone {cone}: candidate image does not have an independent physical member"
                            ),
                        ));
                    }
                    continue;
                }
                let body = plans
                    .iter()
                    .find(|plan| plan.1.role == StrongDefinitionRole::CallableBody);
                let owner = match body {
                    Some(plan) => Some(plan.1.owner),
                    None if plans.len() == 1 => Some(plans[0].1.owner),
                    None => {
                        if plans.iter().all(|plan| {
                            plan.1.role == StrongDefinitionRole::DispatchTable
                                && matches!(plan.1.owner, ObjectDefinitionPlanOwner::Odr { .. })
                        }) {
                            // Complete interface arrays and their parent aliases
                            // share bytes and must be selected as one physical unit.
                            let members = plans
                                .iter()
                                .map(|plan| {
                                    let ObjectDefinitionPlanOwner::Odr { member } = plan.1.owner
                                    else {
                                        unreachable!("ODR dispatch group")
                                    };
                                    member
                                })
                                .collect::<Vec<_>>();
                            let present = members
                                .iter()
                                .filter(|member| shared.contains(member))
                                .count();
                            if present == members.len() {
                                continue;
                            }
                            if present != 0 {
                                return Err(error(
                                    scoop_source::DiagnosticCode::E2409,
                                    format!(
                                        "Cone {cone}: shared interface table storage has inconsistent physical grouping"
                                    ),
                                ));
                            }
                            shared.extend(members);
                            result.members.insert((cone, member.member()));
                            selected.extend(plans.iter().map(|plan| plan.0));
                            continue;
                        }
                        if plans.iter().any(|plan| {
                            matches!(plan.1.owner, ObjectDefinitionPlanOwner::Odr { .. })
                        }) {
                            return Err(error(
                                scoop_source::DiagnosticCode::E2409,
                                format!(
                                    "Cone {cone}: independent ODR definitions share a physical member"
                                ),
                            ));
                        }
                        None
                    }
                };
                if let Some(ObjectDefinitionPlanOwner::Odr { member }) = owner
                    && !shared.insert(member)
                {
                    continue;
                }
                result.members.insert((cone, member.member()));
                selected.extend(plans.iter().map(|plan| plan.0));
            }
        }
        result.retain_reachable(closure, native_references, scope)?;
        Ok(result)
    }

    pub(crate) fn contains(&self, cone: ConeIdentity, member: SlibMemberId) -> bool {
        self.members.contains(&(cone, member))
    }

    pub(crate) fn definitions(&self, cone: ConeIdentity) -> &BTreeSet<ObjectDefinitionPlanId> {
        &self.definitions[&cone]
    }
}
