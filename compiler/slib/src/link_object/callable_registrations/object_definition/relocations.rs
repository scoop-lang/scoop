use super::*;
use crate::link_object::VerifiedMachORelocationShapeV1;

pub(in crate::link_object) fn canonicalize_relocations_with_associated_atoms(
    bytes: &[u8],
    member: &VerifiedMemberObjectRelocationIndexV1,
    atom: scoop_identity::ObjectDefinitionAtomId,
    closure: &VerifiedCurrentConeStrongRelocationClosureV1,
    requirements: &VerifiedObjectDefinitionRequirementSetV1,
    associated_atoms: &[DefinitionAtomRangeV1],
) -> Result<Vec<CanonicalObjectRelocationV1>, ObjectDefinitionRelocationFailureV1> {
    let mut output = Vec::new();
    let literal_pools = member.definitions().literal_pools();
    for (index, relocation) in member.relocations_for_atom(atom) {
        let bindings = closure.bindings_for_relocation(index, relocation);
        let mut binding_count = 0;
        let mut targets = Vec::new();
        let mut canonical_value = relocation.encoded_value();
        let mut form = relocation.shape().form();
        for (slot, target) in relocation_targets(relocation.shape()) {
            let target = match target {
                VerifiedRelocationTargetV1::LocalDefinition {
                    owner_atom: None,
                    section_ordinal,
                    value,
                    ..
                } => CanonicalRelocationTargetKindV1::Literal(
                    literal_pools.at(*section_ordinal, *value).ok_or(
                        ObjectDefinitionRelocationFailureV1::UnsupportedLocalOrSectionTarget,
                    )?,
                ),
                VerifiedRelocationTargetV1::LocalDefinition {
                    owner_atom: Some(target_atom),
                    section_ordinal,
                    value,
                    ..
                } => {
                    let range = associated_atoms
                        .iter()
                        .find(|range| range.atom() == *target_atom)
                        .ok_or(
                            ObjectDefinitionRelocationFailureV1::UnsupportedLocalOrSectionTarget,
                        )?;
                    if range.section_ordinal() != *section_ordinal
                        || *value < range.start()
                        || *value >= range.end()
                    {
                        return Err(
                            ObjectDefinitionRelocationFailureV1::UnsupportedLocalOrSectionTarget,
                        );
                    }
                    CanonicalRelocationTargetKindV1::OwningAssociatedAtomOffset {
                        atom: *target_atom,
                        role: range.atom_role(),
                        offset_within_atom: *value - range.start(),
                    }
                }
                VerifiedRelocationTargetV1::SectionBase {
                    section_ordinal, ..
                } if matches!(
                    form,
                    VerifiedObjectRelocationFormV1::SymbolWithAddend { .. }
                        | VerifiedObjectRelocationFormV1::Coff { .. }
                ) =>
                {
                    if let Some(literal) =
                        literal_pools.rebase_elf_section_literal(*section_ordinal, &mut form)
                    {
                        CanonicalRelocationTargetKindV1::Literal(literal)
                    } else {
                        // The atom at the section base supplies S. The form retains A and any PC bias.
                        let range = associated_atoms
                            .iter()
                            .find(|range| {
                                range.section_ordinal() == *section_ordinal
                                    && range.start() == 0
                                    && range.end() != 0
                            })
                            .ok_or(ObjectDefinitionRelocationFailureV1::UnsupportedLocalOrSectionTarget)?;
                        CanonicalRelocationTargetKindV1::OwningAssociatedAtomOffset {
                            atom: range.atom(),
                            role: range.atom_role(),
                            offset_within_atom: 0,
                        }
                    }
                }
                VerifiedRelocationTargetV1::SectionBase {
                    section_ordinal, ..
                } if matches!(
                    relocation.shape().form(),
                    VerifiedObjectRelocationFormV1::MachO {
                        form: VerifiedMachORelocationFormV1::Unsigned64,
                        ..
                    }
                ) =>
                {
                    let address = relocation.encoded_value();
                    let range = associated_atoms
                        .iter()
                        .find(|range| {
                            range.section_ordinal().get() == section_ordinal.get()
                                && range.start() <= address
                                && address < range.end()
                        })
                        .ok_or(
                            ObjectDefinitionRelocationFailureV1::UnsupportedLocalOrSectionTarget,
                        )?;
                    canonical_value = 0;
                    CanonicalRelocationTargetKindV1::OwningAssociatedAtomOffset {
                        atom: range.atom(),
                        role: range.atom_role(),
                        offset_within_atom: address - range.start(),
                    }
                }
                VerifiedRelocationTargetV1::SectionBase {
                    section_ordinal, ..
                } => {
                    let invalid =
                        || ObjectDefinitionRelocationFailureV1::UnsupportedLocalOrSectionTarget;
                    let VerifiedObjectRelocationFormV1::MachO {
                        form: VerifiedMachORelocationFormV1::X86_64PcRelative32 { kind },
                        ..
                    } = relocation.shape().form()
                    else {
                        return Err(invalid());
                    };
                    let site = associated_atoms
                        .iter()
                        .find(|range| range.atom() == atom)
                        .and_then(|range| {
                            range.start().checked_add(relocation.offset_within_atom())
                        })
                        .ok_or_else(invalid)?;
                    let address = kind
                        .section_target_address(relocation.encoded_value(), site)
                        .ok_or_else(invalid)?;
                    canonical_value = 0;
                    if let Some(literal) = literal_pools.at(*section_ordinal, address) {
                        CanonicalRelocationTargetKindV1::Literal(literal)
                    } else {
                        let range = associated_atoms
                            .iter()
                            .find(|range| {
                                range.section_ordinal() == *section_ordinal
                                    && range.start() <= address
                                    && address < range.end()
                            })
                            .ok_or_else(invalid)?;
                        CanonicalRelocationTargetKindV1::OwningAssociatedAtomOffset {
                            atom: range.atom(),
                            role: range.atom_role(),
                            offset_within_atom: address - range.start(),
                        }
                    }
                }
                VerifiedRelocationTargetV1::StrongDefinition { .. }
                | VerifiedRelocationTargetV1::ExternalUndefined { .. } => {
                    let binding = bindings
                        .iter()
                        .find(|binding| binding.target_slot() == slot)
                        .ok_or(ObjectDefinitionRelocationFailureV1::BindingCount)?;
                    binding_count += 1;
                    CanonicalRelocationTargetKindV1::Requirement(canonical_requirement(
                        binding,
                        requirements,
                    )?)
                }
            };
            targets.push(CanonicalRelocationTargetV1 { slot, target });
        }
        if bindings.len() != binding_count {
            return Err(ObjectDefinitionRelocationFailureV1::BindingCount);
        }
        targets.sort_unstable_by_key(|target| target.slot);
        output.push(CanonicalObjectRelocationV1 {
            offset_within_atom: relocation.offset_within_atom(),
            form: CanonicalObjectRelocationFormV1::Object(form),
            canonical_value,
            targets,
        });
    }
    output.sort_by_key(|relocation| relocation.offset_within_atom);
    for relocation in &output {
        let start = usize::try_from(relocation.offset_within_atom)
            .map_err(|_| ObjectDefinitionRelocationFailureV1::Range)?;
        let width = match relocation.form {
            CanonicalObjectRelocationFormV1::Absolute64 => 8,
            CanonicalObjectRelocationFormV1::Object(
                VerifiedObjectRelocationFormV1::SymbolWithAddend { storage_width, .. }
                | VerifiedObjectRelocationFormV1::Coff { storage_width, .. },
            ) => usize::from(storage_width),
            CanonicalObjectRelocationFormV1::Object(VerifiedObjectRelocationFormV1::MachO {
                form:
                    VerifiedMachORelocationFormV1::Unsigned64
                    | VerifiedMachORelocationFormV1::Subtractor64,
                ..
            }) => 8,
            _ => 4,
        };
        if bytes.get(start..start + width).is_none() {
            return Err(ObjectDefinitionRelocationFailureV1::Range);
        }
    }
    Ok(output)
}

fn relocation_targets(
    shape: &VerifiedObjectRelocationShapeV1,
) -> Vec<(RelocationTargetSlotV1, &VerifiedRelocationTargetV1)> {
    match shape {
        VerifiedObjectRelocationShapeV1::Coff { target, .. }
        | VerifiedObjectRelocationShapeV1::SymbolWithAddend { target, .. } => {
            vec![(RelocationTargetSlotV1::Single, target)]
        }
        VerifiedObjectRelocationShapeV1::MachO { shape, .. } => match shape {
            VerifiedMachORelocationShapeV1::Unsigned32 { target }
            | VerifiedMachORelocationShapeV1::X86_64PcRelative32 { target, .. }
            | VerifiedMachORelocationShapeV1::Unsigned64 { target }
            | VerifiedMachORelocationShapeV1::Branch26 { target }
            | VerifiedMachORelocationShapeV1::Page21 { target, .. }
            | VerifiedMachORelocationShapeV1::PageOffset12 { target, .. }
            | VerifiedMachORelocationShapeV1::GotLoadPage21 { target }
            | VerifiedMachORelocationShapeV1::GotLoadPageOffset12 { target }
            | VerifiedMachORelocationShapeV1::PointerToGot32 { target }
            | VerifiedMachORelocationShapeV1::TlvpLoadPage21 { target }
            | VerifiedMachORelocationShapeV1::TlvpLoadPageOffset12 { target } => {
                vec![(RelocationTargetSlotV1::Single, target)]
            }
            VerifiedMachORelocationShapeV1::Subtractor32 {
                minuend,
                subtrahend,
            }
            | VerifiedMachORelocationShapeV1::Subtractor64 {
                minuend,
                subtrahend,
            } => vec![
                (RelocationTargetSlotV1::Minuend, minuend),
                (RelocationTargetSlotV1::Subtrahend, subtrahend),
            ],
        },
    }
}

fn canonical_requirement(
    binding: &crate::link_object::StrongRelocationBindingV1,
    requirements: &VerifiedObjectDefinitionRequirementSetV1,
) -> Result<CanonicalObjectDefinitionRequirementV1, ObjectDefinitionRelocationFailureV1> {
    match binding.resolution() {
        StrongRelocationResolutionV1::ObjectLocalStrong { owner, .. } => match owner {
            LinkDefinitionOwnerV1::OdrDefinition(member) => {
                Ok(CanonicalObjectDefinitionRequirementV1::Legacy(
                    FinalUndefinedSymbolRequirementV1::OdrMember { member },
                ))
            }
            LinkDefinitionOwnerV1::StrongDefinition(owner) => {
                Ok(CanonicalObjectDefinitionRequirementV1::Legacy(
                    FinalUndefinedSymbolRequirementV1::IntraConeStrong { owner },
                ))
            }
            _ => Err(ObjectDefinitionRelocationFailureV1::UnsupportedObjectLocalOwner),
        },
        StrongRelocationResolutionV1::CurrentConeUndefinedStrong { .. }
        | StrongRelocationResolutionV1::ExternalCandidate { .. } => {
            let use_site = CanonicalUndefinedRelocationUseV1::from(binding);
            requirements
                .requirement_for(&use_site)
                .ok_or(ObjectDefinitionRelocationFailureV1::MissingUndefinedRequirement)
        }
    }
}
