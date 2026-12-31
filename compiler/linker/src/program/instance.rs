//! Bind module-relative identity constants in a copy of a precompiled member.
//! All locations come from the producer's typed definition/atom records.
//! Native relocations, instruction bytes and user literals are left untouched.
use super::{InputObject, ObjectBytes, ObjectOrigin, image::instance};
use crate::{LinkError, error};
use scoop_identity::{
    ConeIdentity, ExactTypeKey, ImmortalObjectKey, ImmortalObjectRole, LayoutKey, LinkageClass,
    ObjectDefinitionPlanOwner, OdrMemberId, PersistentExactTypeId, PersistentSymbolRequest,
    RuntimeTypeId, ScanKey, SourceDeclarationKey, StrongDefinitionEntityKind as Entity,
    StrongDefinitionRole as Role, ValidatedIdentityGraph,
};
use scoop_slib::{ProgramLinkArtifact, ProgramLinkMember};
use scoop_source::DiagnosticCode::E2409;
use std::collections::{BTreeMap, BTreeSet};

mod binding;
pub(crate) use binding::{Binding, bind};

/// A specialization belongs to a private module if its template or any
/// argument does. A nominal reflection record describes only the template.
pub(crate) struct ModuleScope<'a> {
    closure: &'a scoop_slib::ProgramLinkClosure,
    owner: ConeIdentity,
    cones: &'a BTreeSet<ConeIdentity>,
    local_types: BTreeMap<PersistentExactTypeId, bool>,
    pub(crate) shared_abi: BTreeSet<OdrMemberId>,
}

impl<'a> ModuleScope<'a> {
    pub(crate) fn new(
        closure: &'a scoop_slib::ProgramLinkClosure,
        owner: ConeIdentity,
        cones: &'a BTreeSet<ConeIdentity>,
    ) -> Self {
        Self {
            closure,
            owner,
            cones,
            local_types: BTreeMap::new(),
            shared_abi: BTreeSet::new(),
        }
    }
    fn private(&self, cone: ConeIdentity) -> bool {
        cone != self.owner && self.cones.contains(&cone)
    }

    fn private_type(
        &mut self,
        graph: &ValidatedIdentityGraph,
        ty: PersistentExactTypeId,
        nominal: bool,
    ) -> Result<bool, LinkError> {
        if self.cones.len() == 1 {
            return Ok(false);
        }
        if !nominal && let Some(&local) = self.local_types.get(&ty) {
            return Ok(local);
        }
        let key = graph
            .canonical_key::<_, ExactTypeKey>(ty)
            .map_err(|e| error(E2409, e))?;
        // Imported nominal references carry only their typed id. The key
        // lives with the declaring artifact, not necessarily this member.
        let declaration = match key.as_ref() {
            ExactTypeKey::Nominal(id) => self.closure.artifacts().find_map(|(a, _)| {
                a.identities()
                    .canonical_key::<_, SourceDeclarationKey>(*id)
                    .ok()
            }),
            ExactTypeKey::NominalApplication { origin, .. } => {
                self.closure.artifacts().find_map(|(a, _)| {
                    a.identities()
                        .canonical_key::<_, SourceDeclarationKey>(*origin)
                        .ok()
                })
            }
            _ => None,
        };
        let mut local = declaration.is_some_and(|d| self.private(d.origin()));
        if nominal {
            return Ok(local);
        }
        for arg in key.exact_type_dependencies() {
            if local {
                break;
            }
            local = self.private_type(graph, arg, false)?;
        }
        self.local_types.insert(ty, local);
        Ok(local)
    }

    pub(crate) fn object<'b>(
        &mut self,
        artifact: &'b ProgramLinkArtifact,
        entry: &ProgramLinkMember,
        target: scoop_lir::LirTargetProfile,
    ) -> Result<InputObject<'b>, LinkError> {
        let member = entry.member();
        let directory = artifact.manifest().members();
        let pos = directory
            .binary_search_by_key(&member, |r| r.id())
            .map_err(|_| error(E2409, format!("missing member {member}")))?;
        let digest = directory[pos].sha256();
        let cone = artifact.identity();
        let mut fixups = Vec::new();
        let native = target.contract().native_symbol_normalization();
        let symbol = |request: PersistentSymbolRequest| {
            native.compiler_generated_object_symbol(request.symbol().as_str())
        };
        if self.owner != ConeIdentity::CORE
            && let ProgramLinkMember::Scoop { definitions, .. } = entry
        {
            let production = artifact.production();
            let graph = artifact.identities();
            for id in definitions {
                let plan = production.definitions[id];
                let weak = matches!(plan.owner, ObjectDefinitionPlanOwner::Odr { .. });
                let local = self.private(cone) || weak;
                let loc = || -> Result<String, LinkError> {
                    let key = plan
                        .entity
                        .primary_symbol_key(plan.role)
                        .ok_or_else(|| error(E2409, "missing instance symbol"))?;
                    let linkage = if weak {
                        LinkageClass::OdrWeak
                    } else {
                        LinkageClass::ConeStrong
                    };
                    Ok(symbol(
                        PersistentSymbolRequest::new(key, linkage).map_err(|e| error(E2409, e))?,
                    ))
                };
                // Imported classes and interface layouts can reference the
                // provider's scan program or exact descriptor directly.
                if cone == self.owner
                    && let ObjectDefinitionPlanOwner::Odr { member } = plan.owner
                {
                    let ty = match (plan.role, plan.entity.kind()) {
                        (Role::TypeDescriptor, Entity::ExactType(ty)) => Some(ty),
                        (Role::ScanProgram, Entity::Scan(scan)) => {
                            let scan = graph
                                .canonical_key::<_, ScanKey>(scan)
                                .map_err(|e| error(E2409, e))?;
                            let layout = graph
                                .canonical_key::<_, LayoutKey>(scan.layout())
                                .map_err(|e| error(E2409, e))?;
                            Some(layout.exact_type())
                        }
                        _ => None,
                    };
                    if let Some(ty) = ty
                        && !self.private_type(graph, ty, false)?
                    {
                        self.shared_abi.insert(member);
                        if target.native_object_format() == scoop_lir::NativeObjectFormat::MachO64 {
                            fixups.push((loc()?, Binding::ModuleDefinition));
                        }
                    }
                }
                match (plan.role, plan.entity.kind()) {
                    (Role::CallableBody, _) => {
                        if let Some((table, keys)) = production.context_tables.get(id) {
                            for (index, &ty) in keys.iter().enumerate() {
                                if self.private_type(graph, ty, false)? {
                                    fixups.push((symbol(*table), Binding::Context(index)));
                                }
                            }
                        }
                    }
                    (Role::ImmortalObject, Entity::ImmortalObject(immortal)) => {
                        let key = graph
                            .canonical_key::<_, ImmortalObjectKey>(immortal)
                            .map_err(|e| error(E2409, e))?;
                        let bind = match key.role() {
                            ImmortalObjectRole::TypeIdentity(ty) => {
                                self.private_type(graph, ty, false)?
                            }
                            ImmortalObjectRole::DeclarationIdentity(ty) => {
                                self.private_type(graph, ty, true)?
                            }
                            _ => false,
                        };
                        if bind {
                            fixups.push((loc()?, Binding::Reflection));
                        }
                    }
                    (Role::TypeDescriptor | Role::TypeRegistration, Entity::ExactType(ty))
                        if local =>
                    {
                        let exact = instance(self.owner, ty.as_array());
                        let short = RuntimeTypeId::for_instance(&exact)
                            .map_err(|e| error(E2409, e))?
                            .get();
                        if plan.role == Role::TypeDescriptor {
                            fixups.push((loc()?, Binding::Descriptor(short)));
                        } else {
                            fixups.push((
                                loc()?,
                                Binding::Registration {
                                    weak,
                                    short: Some(short),
                                },
                            ));
                        }
                    }
                    (
                        Role::RootRegistration
                        | Role::ImmortalRegistration
                        | Role::CallableRegistration
                        | Role::InitializationRegistration,
                        _,
                    ) if local => {
                        fixups.push((loc()?, Binding::Registration { weak, short: None }));
                    }
                    _ => {}
                }
            }
        }
        let bytes = if fixups.is_empty() {
            ObjectBytes::Artifact { artifact, member }
        } else {
            ObjectBytes::Instance {
                artifact,
                member,
                owner: self.owner,
                fixups,
            }
        };
        Ok(InputObject {
            origin: ObjectOrigin::Cone { cone, member },
            bytes,
            digest,
        })
    }
}
