//! Link each module with its own private dependency instances and imports.
use super::*;
mod windows;
use crate::namespace::NativeNamespace;
use crate::native_input::NativeInputId;
use crate::program::{InputObject, ObjectOrigin};
use scoop_identity::ConeIdentity;
use scoop_slib::ConeKind;
use scoop_source::DiagnosticCode as Code;
use std::collections::{BTreeMap, BTreeSet};

struct Component<'a> {
    path: PathBuf,
    objects: Vec<InputObject<'a>>,
    dependencies: BTreeSet<usize>,
    libraries: BTreeSet<NativeInputId>,
    hidden: BTreeSet<String>,
}

fn components<'a>(
    closure: &'a ProgramLinkClosure,
    inputs: &ProgramInputs<'a>,
    runtime: &RuntimeObjectSet,
    candidate: &Path,
    suffix: &str,
    modules: &crate::startup::ModuleImages,
) -> Result<Vec<Component<'a>>, LinkError> {
    let native: BTreeMap<_, _> = inputs.native.embedded_owners().collect();
    let elf = match &inputs.namespace {
        NativeNamespace::Elf(namespace) => Some(namespace),
        _ => None,
    };
    let mut result = Vec::new();
    let mut paths = BTreeSet::new();
    let artifacts: BTreeMap<_, _> = closure
        .artifacts()
        .map(|(a, _)| (a.identity(), a))
        .collect();
    for group in &modules.groups {
        let owner = group.owner;
        let path = if owner == ConeIdentity::CORE {
            candidate.with_file_name(format!("libscoop_runtime.{suffix}"))
        } else if owner == closure.root() {
            candidate.to_owned()
        } else {
            let name = artifacts[&owner].manifest().cone().coordinate().name();
            candidate.with_file_name(format!("lib{name}.{suffix}"))
        };
        let key = if suffix == "dll" {
            path.as_os_str().to_ascii_lowercase()
        } else {
            path.as_os_str().to_owned()
        };
        if !paths.insert(key) {
            return Err(error(
                Code::E2412,
                format!("conflicting shared library file {}", path.display()),
            ));
        }
        let mut component = Component {
            path,
            objects: Vec::new(),
            dependencies: group.imports.clone(),
            libraries: BTreeSet::new(),
            hidden: BTreeSet::new(),
        };
        let mut scope = crate::program::instance::ModuleScope::new(closure, owner, &group.cones);
        for (artifact, symbols) in closure.artifacts() {
            let cone = artifact.identity();
            if !group.cones.contains(&cone) {
                continue;
            }
            for member in symbols.members() {
                if group.selected.contains(cone, member.member()) {
                    component
                        .objects
                        .push(scope.object(artifact, member, inputs.target)?);
                }
            }
            if owner != ConeIdentity::CORE {
                for def in symbols.defined_symbols().owners() {
                    if group.selected.contains(cone, def.member())
                        && (cone != owner
                            || matches!(
                                def.owner(),
                                scoop_slib::LinkDefinitionOwnerV1::OdrDefinition(member)
                                    if !scope.shared_abi.contains(&member)
                            ))
                    {
                        component.hidden.insert(
                            std::str::from_utf8(def.symbol())
                                .map_err(|e| error(Code::E2409, e))?
                                .to_owned(),
                        );
                    }
                }
            }
            if let Some(elf) = elf {
                for r in symbols.requirements() {
                    if group.selected.contains(cone, r.member())
                        && let Some(library) = elf.shared_library(
                            std::str::from_utf8(r.symbol()).expect("validated symbol name"),
                        )
                    {
                        component.libraries.insert(library);
                    }
                }
            }
        }
        for object in &inputs.objects[inputs.runtime_position..] {
            let ObjectOrigin::Native(id) = object.origin else {
                continue;
            };
            let provider = native
                .get(&id.input())
                .copied()
                .unwrap_or(ConeIdentity::CORE);
            if !group.cones.contains(&provider) {
                continue;
            }
            component.objects.push(object.clone());
            let (info, _) = inputs.native.object(id)?;
            if provider != owner {
                component.hidden.extend(info.definitions.keys().cloned());
            }
            if let Some(elf) = elf {
                component.libraries.extend(
                    info.requirements
                        .iter()
                        .filter_map(|symbol| elf.shared_library(symbol)),
                );
            }
        }
        if owner == ConeIdentity::CORE
            && let Some(elf) = elf
        {
            component.libraries.extend(
                runtime
                    .objects()
                    .iter()
                    .flat_map(|object| &object.info().requirements)
                    .filter_map(|symbol| elf.shared_library(symbol)),
            );
        }
        if owner == closure.root() {
            component.dependencies.extend(0..result.len());
        }
        result.push(component);
    }
    Ok(result)
}

impl Component<'_> {
    fn hide(
        &self,
        cmd: &mut std::process::Command,
        path: &Path,
        darwin: bool,
    ) -> Result<(), LinkError> {
        if self.hidden.is_empty() {
            return Ok(());
        }
        let mut list = String::new();
        if darwin {
            for symbol in &self.hidden {
                list.push_str(symbol);
                list.push('\n');
            }
            cmd.arg("-unexported_symbols_list").arg(path);
        } else {
            list.push_str("{ local:\n");
            for symbol in &self.hidden {
                list.push_str(&format!("\"{symbol}\";\n"));
            }
            list.push_str("};\n");
            cmd.args(["-Xlinker", "--version-script", "-Xlinker"])
                .arg(path);
        }
        write_new(path, list.as_bytes())
    }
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
    pdb: Option<&Path>,
    keep_symbols: bool,
    input_paths: &mut Vec<PathBuf>,
) -> Result<Vec<PathBuf>, LinkError> {
    let directory = candidate.parent().expect("link directory");
    let mut files = match profile {
        ValidatedFinalLinkProfile::Linux(_) | ValidatedFinalLinkProfile::MobileElf(_) => {
            if profile
                .elf_inputs()
                .is_some_and(|elf| elf.mode == scoop_toolchain::LinkMode::Static)
            {
                return Err(error(
                    Code::E2001,
                    "dynamic-library requires --link-mode dynamic",
                ));
            }
            let plan = components(closure, inputs, runtime, candidate, "so", modules)?;
            for (i, component) in plan.iter().enumerate() {
                let scratch = directory.join(format!("linux-{i}"));
                let root = i + 1 == plan.len();
                let module = !root || closure.root_kind() == ConeKind::DynamicLibrary;
                let name = component.path.file_name().unwrap().to_string_lossy();
                let soname = module.then_some(name.as_ref());
                let mut cmd = match profile {
                    ValidatedFinalLinkProfile::Linux(linux) => {
                        linux.module_command(&scratch, &component.path, soname)?
                    }
                    ValidatedFinalLinkProfile::MobileElf(mobile) => {
                        mobile.module_command(&scratch, &component.path, soname)?
                    }
                    _ => unreachable!("ELF profiles"),
                };
                if module {
                    component.hide(&mut cmd, &directory.join(format!("private-{i}.map")), false)?;
                }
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
                match profile {
                    ValidatedFinalLinkProfile::Linux(linux) => {
                        linux.append_system_libraries(&mut cmd)
                    }
                    ValidatedFinalLinkProfile::MobileElf(mobile) => {
                        mobile.append_module_libraries(&mut cmd, module)
                    }
                    _ => unreachable!("ELF profiles"),
                }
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
            let plan = components(closure, inputs, runtime, candidate, "dylib", modules)?;
            let mut files = Vec::new();
            for (i, component) in plan.iter().enumerate() {
                let root = i + 1 == plan.len();
                let path = &component.path;
                let ios = darwin.platform() != scoop_target_data::ApplePlatform::MacOs;
                let file = path.file_name().unwrap().to_string_lossy();
                let name = if ios {
                    let stem = file.strip_suffix(".dylib").unwrap_or(&file);
                    format!("@rpath/{stem}.framework/{stem}")
                } else {
                    format!("@rpath/{file}")
                };
                let module = !root || closure.root_kind() == ConeKind::DynamicLibrary;
                let mut cmd =
                    darwin.module_command(&sdk, directory, path, module.then_some(&name))?;
                cmd.args(["-headerpad_max_install_names", "-ignore_auto_link"]);
                // Use the host's deployed runtime and contracts for plugins
                // loaded from separate build directories.
                if ios {
                    cmd.args([
                        "-rpath",
                        "@executable_path/Frameworks",
                        "-rpath",
                        "@loader_path/..",
                    ]);
                } else {
                    cmd.args(["-rpath", "@executable_path", "-rpath", "@loader_path"]);
                }
                // Native apps already have a one-entry export allowlist.
                // ld64 forbids combining it with an unexported-symbols list.
                if module {
                    component.hide(&mut cmd, &directory.join(format!("private-{i}.txt")), true)?;
                }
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
        ValidatedFinalLinkProfile::Windows(windows) => {
            let plan = components(closure, inputs, runtime, candidate, "dll", modules)?;
            windows::link(
                closure,
                &plan,
                inputs,
                runtime,
                startup,
                modules,
                profile,
                windows,
                directory,
                cache,
                pdb,
                keep_symbols,
                input_paths,
            )?
        }
        ValidatedFinalLinkProfile::Wasi(_) => {
            return Err(error(
                Code::E2001,
                "shared Scoop modules are unavailable on WASI",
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
