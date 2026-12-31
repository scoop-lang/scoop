//! Per-image DLLs and import libraries. Imports are linked after local members.
use super::*;
use crate::NativeSymbolKind;
use scoop_identity::{ObjectDefinitionPlanOwner, StrongDefinitionRole};
use scoop_slib::LinkDefinitionOwnerV1;
use scoop_toolchain::WindowsFinalLinkProfile;
use std::fmt::Write;

fn exports(
    closure: &ProgramLinkClosure,
    component: &Component<'_>,
    index: usize,
    modules: &crate::startup::ModuleImages,
    runtime: &RuntimeObjectSet,
) -> Result<String, LinkError> {
    let mut names = BTreeMap::new();
    if index == 0 {
        for object in runtime.objects() {
            for (name, def) in &object.info().definitions {
                if name.starts_with("scoop_") && def.kind != NativeSymbolKind::ThreadLocal {
                    names.insert(name.clone(), def.kind);
                }
            }
        }
    }
    // The artifact already identifies the owner and role of each definition.
    // Don't parse or rebind the input objects a second time for the .def file.
    let group = &modules.groups[index];
    let (artifact, symbols) = closure
        .artifacts()
        .find(|(a, _)| a.identity() == group.owner)
        .expect("module owner belongs to the closure");
    let callable_odr: BTreeSet<_> = group
        .selected
        .definitions(group.owner)
        .iter()
        .filter_map(|id| {
            let plan = artifact.production().definitions[id];
            match plan.owner {
                ObjectDefinitionPlanOwner::Odr { member }
                    if plan.role == StrongDefinitionRole::CallableBody =>
                {
                    Some(member)
                }
                _ => None,
            }
        })
        .collect();
    for def in symbols.defined_symbols().owners() {
        if !group.selected.contains(group.owner, def.member()) {
            continue;
        }
        let name = std::str::from_utf8(def.symbol()).map_err(|e| error(Code::E2409, e))?;
        if component.hidden.contains(name) {
            continue;
        }
        let function = match def.owner() {
            LinkDefinitionOwnerV1::VerifierBoundary { .. } => continue,
            LinkDefinitionOwnerV1::StrongDefinition(owner) => {
                owner.role() == StrongDefinitionRole::CallableBody
            }
            LinkDefinitionOwnerV1::OdrDefinition(member) => callable_odr.contains(&member),
            LinkDefinitionOwnerV1::GeneratedBridge(_) => true,
            LinkDefinitionOwnerV1::ConeImage(_) => false,
        };
        names.insert(
            name.to_owned(),
            if function {
                NativeSymbolKind::Function
            } else {
                NativeSymbolKind::Data
            },
        );
    }
    for (_, name) in &group.exports {
        names.insert(name.clone(), NativeSymbolKind::Function);
    }
    for image in &group.images {
        names.insert(image.name.clone(), NativeSymbolKind::Data);
    }
    if index + 1 == modules.groups.len() {
        names.insert("scoop_module_v1".to_owned(), NativeSymbolKind::Data);
        names.insert("scoop_library_init".to_owned(), NativeSymbolKind::Function);
    }
    let mut result = String::new();
    for (name, kind) in names {
        let suffix = if kind == NativeSymbolKind::Function {
            ""
        } else {
            " DATA"
        };
        writeln!(result, "\"{name}\"{suffix}").unwrap();
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn link(
    closure: &ProgramLinkClosure,
    plan: &[Component<'_>],
    inputs: &ProgramInputs<'_>,
    runtime: &RuntimeObjectSet,
    startup: &[u8],
    modules: &crate::startup::ModuleImages,
    profile: &ValidatedFinalLinkProfile,
    windows: &WindowsFinalLinkProfile,
    directory: &Path,
    cache: &Path,
    pdb: Option<&Path>,
    keep_symbols: bool,
    input_paths: &mut Vec<PathBuf>,
) -> Result<Vec<PathBuf>, LinkError> {
    let mut files = Vec::new();
    for (i, component) in plan.iter().enumerate() {
        let root = i + 1 == plan.len();
        let module = !root || matches!(inputs.root, crate::program::ProgramEntry::Library);
        let definitions = module
            .then(|| exports(closure, component, i, modules, runtime))
            .transpose()?;
        let images = modules.compile(i, profile, directory)?;
        let mut archives = Vec::new();
        if i == 0 {
            archives.push(runtime.archive_path().to_owned());
        }
        if root || !component.objects.is_empty() {
            archives.extend(archive::build(
                profile.target(),
                root.then_some(startup),
                &component.objects,
                cache,
            )?);
        }
        let imports = component
            .dependencies
            .iter()
            .map(|&j| windows.module_import_path(&plan[j].path))
            .collect();
        input_paths.extend(pe::link(
            windows,
            inputs,
            &archives,
            &component.path,
            pdb.filter(|_| root),
            keep_symbols,
            Some(pe::Component {
                exports: definitions.as_deref(),
                images: &images,
                imports,
                runtime: i == 0,
            }),
        )?);
        if !root {
            files.push(component.path.clone());
            files.push(windows.module_import_path(&component.path));
        }
    }
    input_paths.sort();
    input_paths.dedup();
    Ok(files)
}
