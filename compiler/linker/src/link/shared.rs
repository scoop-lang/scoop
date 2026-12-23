//! Partition the already selected program. A physical member travels with all
//! its code, unwind data and GC records, even when ODR selection picked a
//! definition from a different logical owner.
use super::*;
use crate::namespace::NativeNamespace;
use crate::native_input::NativeInputId;
use crate::program::{InputObject, ObjectOrigin};
use scoop_identity::ConeIdentity;
use scoop_slib::ConeKind;
use scoop_source::DiagnosticCode as Code;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

struct Component<'a> {
    path: PathBuf,
    objects: Vec<InputObject<'a>>,
    dependencies: BTreeSet<usize>,
    libraries: BTreeSet<NativeInputId>,
}

fn components<'a>(
    closure: &ProgramLinkClosure,
    inputs: &ProgramInputs<'a>,
    runtime: &RuntimeObjectSet,
    candidate: &Path,
    suffix: &str,
) -> Result<Vec<Component<'a>>, LinkError> {
    let mut paths = vec![candidate.with_file_name(format!("libscoop_runtime.{suffix}"))];
    let mut groups = BTreeMap::from([(ConeIdentity::CORE, 0usize)]);
    for (artifact, _) in closure.artifacts() {
        let cone = artifact.manifest().cone();
        if cone.kind() == ConeKind::DynamicLibrary && artifact.identity() != closure.root() {
            let name = cone.coordinate().name();
            let path = candidate.with_file_name(format!("lib{name}.{suffix}"));
            if paths.contains(&path) || path == candidate {
                return Err(error(
                    Code::E2412,
                    format!("conflicting shared library file for {}", cone.coordinate()),
                ));
            }
            groups.insert(artifact.identity(), paths.len());
            paths.push(path);
        }
    }
    if paths.contains(&candidate.to_owned()) {
        return Err(error(
            Code::E2412,
            "output and shared runtime paths coincide",
        ));
    }
    let root = paths.len();
    paths.push(candidate.to_owned());
    groups.insert(closure.root(), root);
    let native_groups: BTreeMap<_, _> = inputs
        .native
        .embedded_owners()
        .filter_map(|(id, cone)| groups.get(&cone).map(|&group| (id, group)))
        .collect();
    let mut indices = BTreeMap::new();
    let mut placement = Vec::new();
    for (i, object) in inputs.objects.iter().enumerate() {
        let group = match object.origin {
            ObjectOrigin::Cone { cone, member } => {
                indices.insert((cone, member), i);
                groups.get(&cone).copied().unwrap_or(root)
            }
            ObjectOrigin::Native(id) => native_groups.get(&id.input()).copied().unwrap_or(0),
        };
        placement.push(group);
    }
    let mut owners = BTreeMap::new();
    for (artifact, symbols) in closure.artifacts() {
        for def in symbols.defined_symbols().owners() {
            if let Some(&i) = indices.get(&(artifact.identity(), def.member())) {
                owners.insert(def.symbol(), i);
            }
        }
    }
    let elf = match &inputs.namespace {
        NativeNamespace::Elf(namespace) => Some(namespace),
        _ => None,
    };
    let mut libraries = Vec::new();
    let mut edges = vec![Vec::new(); placement.len()];
    for (artifact, symbols) in closure.artifacts() {
        for r in symbols.requirements() {
            let Some(&src) = indices.get(&(artifact.identity(), r.member())) else {
                continue;
            };
            if let Some(&dst) = owners.get(r.symbol()) {
                edges[src].push(dst);
            } else if let Some(elf) = elf
                && let Some(library) = elf
                    .shared_library(std::str::from_utf8(r.symbol()).expect("validated symbol name"))
            {
                libraries.push((src, library));
            }
        }
    }
    // Dependencies precede their users. Move a referenced implementation
    // earlier when its selected provider would otherwise need a reverse edge.
    let mut queue: VecDeque<_> = (0..placement.len()).collect();
    while let Some(src) = queue.pop_front() {
        for &dst in &edges[src] {
            if placement[dst] > placement[src] {
                placement[dst] = placement[src];
                queue.push_back(dst);
            }
        }
    }
    let mut result: Vec<_> = paths
        .into_iter()
        .map(|path| Component {
            path,
            objects: Vec::new(),
            dependencies: BTreeSet::new(),
            libraries: BTreeSet::new(),
        })
        .collect();
    // A moved member takes its native references with it. Native archive
    // members and the runtime have their own already-selected object indexes.
    if let Some(elf) = elf {
        for (src, library) in libraries {
            result[placement[src]].libraries.insert(library);
        }
        result[0].libraries.extend(
            runtime
                .objects()
                .iter()
                .flat_map(|object| &object.info().requirements)
                .filter_map(|symbol| elf.shared_library(symbol)),
        );
    }
    for (src, obj) in inputs.objects.iter().enumerate() {
        let group = placement[src];
        result[group].objects.push(obj.clone());
        if let Some(elf) = elf
            && let ObjectOrigin::Native(id) = obj.origin
        {
            let (info, _) = inputs.native.object(id)?;
            result[group].libraries.extend(
                info.requirements
                    .iter()
                    .filter_map(|symbol| elf.shared_library(symbol)),
            );
        }
        for &dst in &edges[src] {
            if placement[dst] != group {
                result[group].dependencies.insert(placement[dst]);
            }
        }
    }
    for component in &mut result[1..] {
        component.dependencies.insert(0);
    }
    // The startup object references registrations from every participating
    // module, including modules whose only observable work is initialization.
    result[root].dependencies.extend(0..root);
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn link(
    closure: &ProgramLinkClosure,
    inputs: &ProgramInputs<'_>,
    runtime: &RuntimeObjectSet,
    startup: &[u8],
    modules: &crate::startup::ModuleImages,
    profile: &ValidatedFinalLinkProfile,
    candidate: &Path,
    cache: &Path,
) -> Result<Vec<PathBuf>, LinkError> {
    let directory = candidate.parent().expect("link directory");
    let mut files = match profile {
        ValidatedFinalLinkProfile::Linux(linux) => {
            if linux.mode() == scoop_toolchain::LinkMode::Static {
                return Err(error(
                    Code::E2001,
                    "dynamic-library requires --link-mode dynamic",
                ));
            }
            let plan = components(closure, inputs, runtime, candidate, "so")?;
            for (i, component) in plan.iter().enumerate() {
                let scratch = directory.join(format!("linux-{i}"));
                let root = i + 1 == plan.len();
                let module = !root || closure.root_kind() == ConeKind::DynamicLibrary;
                let name = component.path.file_name().unwrap().to_string_lossy();
                let mut cmd = linux.module_command(
                    &scratch,
                    &component.path,
                    module.then_some(name.as_ref()),
                )?;
                cmd.arg(modules.compile(i, profile, directory)?);
                let mut archives = Vec::new();
                if i == 0 {
                    archives.push(runtime.archive_path().to_owned());
                    cmd.arg("-Xlinker")
                        .arg(format!("--defsym=scoop_td_String={}", inputs.string_target));
                }
                let entry = root.then_some(startup);
                if entry.is_some() || !component.objects.is_empty() {
                    archives.extend(archive::build(
                        profile.target(),
                        entry,
                        &component.objects,
                        cache,
                    )?);
                }
                elf::append_archives(&mut cmd, &scratch, &archives)?;
                cmd.args(["-Wl,-rpath,$ORIGIN", "-Wl,--push-state,--no-as-needed"]);
                for &dependency in &component.dependencies {
                    cmd.arg(&plan[dependency].path);
                }
                cmd.arg("-Wl,--pop-state");
                elf::append_native(
                    &mut cmd,
                    inputs,
                    &scratch,
                    Some(&component.libraries),
                    module,
                )?;
                // The driver also supplies default libraries (including C++
                // libraries) for modules which may not use any of them.
                cmd.arg("-Wl,--as-needed");
                linux.append_system_libraries(&mut cmd);
                elf::run(&mut cmd)?;
            }
            plan.into_iter()
                .take_while(|c| c.path != candidate)
                .map(|c| c.path)
                .collect()
        }
        ValidatedFinalLinkProfile::Darwin(darwin) => {
            let namespace = inputs.namespace.darwin()?;
            let sdk = directory.join("sdk");
            std::fs::create_dir(&sdk).map_err(|e| error(Code::E2201, e))?;
            let mut stubs = Vec::new();
            for (id, bytes) in &namespace.providers.stubs {
                let path = directory.join(format!("dynamic-{id}.tbd"));
                write_new(&path, bytes)?;
                stubs.push(path);
            }
            let plan = components(closure, inputs, runtime, candidate, "dylib")?;
            let mut files = Vec::new();
            for (i, component) in plan.iter().enumerate() {
                let root = i + 1 == plan.len();
                let path = &component.path;
                let name = format!(
                    "@loader_path/{}",
                    path.file_name().unwrap().to_string_lossy()
                );
                let module = !root || closure.root_kind() == ConeKind::DynamicLibrary;
                let mut cmd =
                    darwin.module_command(&sdk, directory, path, module.then_some(&name))?;
                cmd.args(["-headerpad_max_install_names", "-ignore_auto_link"]);
                cmd.arg(modules.compile(i, profile, directory)?);
                if i == 0 {
                    cmd.arg("-force_load").arg(runtime.archive_path());
                    cmd.args(["-alias", &inputs.string_target, "_scoop_td_String"]);
                }
                let entry = root.then_some(startup);
                if entry.is_some() || !component.objects.is_empty() {
                    for archive in
                        archive::build(profile.target(), entry, &component.objects, cache)?
                    {
                        cmd.arg("-force_load").arg(archive);
                    }
                }
                for &dependency in &component.dependencies {
                    cmd.arg("-needed_library").arg(&plan[dependency].path);
                }
                for rpath in &namespace.providers.rpaths {
                    cmd.arg("-rpath").arg(rpath);
                }
                let res = cmd
                    .args(&stubs)
                    .scoop_output()
                    .map_err(|e| error(Code::E2202, e))?;
                if !res.status.success() {
                    return Err(error(
                        Code::E2304,
                        format!(
                            "cannot link {}: {}",
                            path.display(),
                            String::from_utf8_lossy(&res.stderr)
                        ),
                    ));
                }
                if !root {
                    files.push(path.clone());
                }
            }
            files
        }
        _ => {
            return Err(error(
                Code::E2001,
                "shared Scoop modules require a Darwin or Linux native target",
            ));
        }
    };
    for (artifact, _) in closure.artifacts() {
        let cone = artifact.manifest().cone();
        if cone.kind() != ConeKind::DynamicLibrary {
            continue;
        }
        let root = artifact.identity() == closure.root();
        if !root && cone.native_header().is_empty() {
            continue;
        }
        let path = directory.join(format!("{}.h", cone.coordinate().name()));
        let init = if root {
            concat!(
                "int32_t scoop_library_init(void);\n",
                include_str!("../../../../runtime/include/scoop_modules.h")
            )
        } else {
            ""
        };
        let contents = format!(
            "#pragma once\n#include <stdint.h>\n#ifdef __cplusplus\nextern \"C\" {{\n#endif\n{init}{}\n#ifdef __cplusplus\n}}\n#endif\n",
            cone.native_header()
        );
        write_new(&path, contents.as_bytes())?;
        files.push(path);
    }
    Ok(files)
}
