//! Resolve native definitions using the same Wasm linking records as .slib.
use super::*;
use scoop_slib::{
    BuiltinObjectSectionRoleV1 as Role, ObjectSymbolAttributesV1 as Attrs,
    ObjectSymbolKindV1 as Kind,
};

pub(super) fn read(
    bytes: &[u8],
    target: scoop_lir::TargetProfileId,
) -> Result<NativeObjectInfo, LinkError> {
    let sections = scoop_slib::read_generated_c_object_sections_v1(bytes, target)
        .map_err(|e| error(scoop_source::DiagnosticCode::E2305, e))?;
    let mut definitions = BTreeMap::new();
    let mut requirements = BTreeSet::new();
    for symbol in sections.envelope().symbols() {
        let name = std::str::from_utf8(symbol.name())
            .map_err(|e| error(scoop_source::DiagnosticCode::E2305, e))?;
        match symbol.kind() {
            Kind::ExternalUndefined
                if !matches!(symbol.attributes(), Attrs::Wasm { weak: true, .. }) =>
            {
                requirements.insert(name.to_owned());
            }
            Kind::ExternalStrongDefinition | Kind::ExternalWeakDefinition => {
                let ordinal = symbol.section_ordinal().ok_or_else(|| {
                    error(
                        scoop_source::DiagnosticCode::E2305,
                        "Wasm definition without a body or segment",
                    )
                })?;
                let role = sections.roles()[ordinal.get() as usize - 1];
                let definition = NativeSymbolDefinition {
                    kind: if role == Role::Text {
                        NativeSymbolKind::Function
                    } else {
                        NativeSymbolKind::Data
                    },
                    read_only: matches!(role, Role::ReadOnlyData | Role::CString),
                    binding: NativeSymbolBinding::from_weak(
                        symbol.kind() == Kind::ExternalWeakDefinition,
                    ),
                };
                if definitions.insert(name.to_owned(), definition).is_some() {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2305,
                        format!("duplicate Wasm definition {name}"),
                    ));
                }
            }
            _ => {}
        }
    }
    Ok(NativeObjectInfo {
        definitions,
        requirements,
        elf_hidden: BTreeSet::new(),
    })
}
