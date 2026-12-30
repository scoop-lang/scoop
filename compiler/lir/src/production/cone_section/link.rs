//! Only the saved production data used by the native program linker.
use super::*;
use crate::LinkDataError;
use scoop_identity::{
    ObjectDefinitionPlanId, ObjectDefinitionPlanOwner, PersistentSymbolRequest,
    StrongDefinitionEntity, StrongDefinitionRole,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub struct ProgramLinkDefinition {
    pub owner: ObjectDefinitionPlanOwner,
    pub entity: StrongDefinitionEntity,
    pub role: StrongDefinitionRole,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProgramLinkSafepoint {
    pub site: scoop_identity::PersistentSafepointSiteId,
    pub id: scoop_identity::SafepointId,
}

pub type ProgramLinkRegistrationTables =
    [Vec<(ObjectDefinitionPlanId, PersistentSymbolRequest)>; 5];

pub struct ProgramLinkProduction {
    pub definitions: BTreeMap<ObjectDefinitionPlanId, ProgramLinkDefinition>,
    pub safepoints: BTreeMap<scoop_identity::PersistentCallableBodyId, Vec<ProgramLinkSafepoint>>,
    pub image_symbol: PersistentSymbolRequest,
    pub trap_symbols: [PersistentSymbolRequest; 2],
    pub entry_symbol: Option<PersistentSymbolRequest>,
    pub initializations: Vec<crate::StrongInitializationUnitSemanticPlanV1>,
    pub registrations: ProgramLinkRegistrationTables,
    /// Context table order matches the ordered exact keys used in codegen.
    pub context_tables: BTreeMap<
        ObjectDefinitionPlanId,
        (
            PersistentSymbolRequest,
            Vec<scoop_identity::PersistentExactTypeId>,
        ),
    >,
}

impl DecodedConeProductionSectionV2 {
    pub fn read_link(
        self,
        foundation: &ConeLirFoundation,
        identities: &mut ValidatedIdentityGraph,
    ) -> Result<ProgramLinkProduction, LinkDataError> {
        let (image_symbol, trap_atoms) = self.image_plan.link_symbols(identities)?;
        let trap_symbols = foundation.link_trap_symbols(trap_atoms)?;
        let (registrations, initializations) = self
            .registration_production
            .link_registrations(foundation, identities)?;
        Ok(ProgramLinkProduction {
            definitions: foundation.link_definitions()?,
            context_tables: foundation.link_context_tables()?,
            safepoints: foundation.link_safepoints()?,
            image_symbol,
            trap_symbols,
            entry_symbol: self.entry_plan.link_symbol(identities)?,
            registrations,
            initializations,
        })
    }
}
