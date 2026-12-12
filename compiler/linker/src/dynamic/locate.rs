use super::*;
use crate::native_input::{NativeDependency, NativeFileKind};

#[derive(Clone, Copy)]
enum SearchOrigin<'a> {
    File,
    Sdk,
    Runpath(&'a Path),
}

pub(super) struct LocatedDependency {
    pub input: NativeDependency,
    pub runpath: Option<String>,
}

pub(super) fn dependency(
    parent: &DynamicProvider,
    dependency: &LoadDependency,
    roots: &[PathBuf],
    profile: &ValidatedFinalLinkProfile,
    observed: &mut Vec<PathBuf>,
) -> Result<Option<LocatedDependency>, LinkError> {
    let name = dependency.name.as_str();
    let mut paths = BTreeMap::new();
    let mut add = |priority: u8, path: PathBuf, origin| {
        let text = path.extension().is_some_and(|extension| extension == "tbd");
        paths.insert(
            (priority, path.clone()),
            (
                if text {
                    NativeFileKind::TextStub
                } else {
                    NativeFileKind::Dylib
                },
                origin,
            ),
        );
        if path
            .extension()
            .is_some_and(|extension| extension == "dylib")
        {
            paths.insert(
                (priority, path.with_extension("tbd")),
                (NativeFileKind::TextStub, origin),
            );
        }
    };
    if let Some(suffix) = name.strip_prefix("@loader_path/") {
        add(
            0,
            parent
                .locator
                .parent()
                .ok_or_else(|| {
                    error(
                        scoop_source::DiagnosticCode::E2305,
                        "dynamic provider has no directory",
                    )
                })?
                .join(suffix),
            SearchOrigin::File,
        );
    } else if let Some(suffix) = name.strip_prefix("@rpath/") {
        for (priority, group) in [roots, profile.default_library_roots()]
            .into_iter()
            .enumerate()
        {
            for root in group {
                add(
                    priority as u8,
                    root.join(suffix),
                    SearchOrigin::Runpath(root),
                );
            }
        }
        for root in &parent.rpaths {
            let all_roots = roots.iter().chain(profile.default_library_roots());
            add(
                2,
                loader_directory(root, parent, all_roots)?.join(suffix),
                SearchOrigin::File,
            );
        }
    } else if name.starts_with('/') {
        let path = Path::new(name);
        for (priority, group) in [roots, profile.default_library_roots()]
            .into_iter()
            .enumerate()
        {
            for root in group {
                add(
                    priority as u8,
                    root.join(name.trim_start_matches('/')),
                    SearchOrigin::File,
                );
                if let Some(basename) = path.file_name() {
                    add(priority as u8, root.join(basename), SearchOrigin::File);
                }
                if let Some((prefix, rest)) = name.split_once(".framework/")
                    && let Some(framework) = Path::new(prefix).file_name()
                {
                    add(
                        priority as u8,
                        root.join(format!("{}.framework/{rest}", framework.to_string_lossy())),
                        SearchOrigin::File,
                    );
                }
            }
        }
        if name.starts_with("/usr/lib/") || name.starts_with("/System/Library/") {
            let path = profile
                .startup_toolchain()
                .sdk_root()
                .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?
                .join(name.trim_start_matches('/'));
            add(2, path.with_extension("tbd"), SearchOrigin::Sdk);
        } else {
            add(2, path.to_owned(), SearchOrigin::File);
        }
    } else {
        return Err(error(
            scoop_source::DiagnosticCode::E2305,
            format!(
                "unsupported native load path {name:?} from {}",
                parent.install_name
            ),
        ));
    }
    let mut candidates = BTreeMap::<_, LocatedDependency>::new();
    let mut found = Vec::new();
    let mut previous_priority = 0;
    for ((priority, path), (kind, origin)) in paths {
        if priority != previous_priority && !candidates.is_empty() {
            break;
        }
        previous_priority = priority;
        observed.push(path.clone());
        match std::fs::symlink_metadata(&path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(error(
                    scoop_source::DiagnosticCode::E2201,
                    format!("dynamic dependency {}: {err}", path.display()),
                ));
            }
            Ok(_) => {}
        }
        let system = matches!(origin, SearchOrigin::Sdk);
        let file =
            crate::native_input::locate::read(&path, kind, profile, system).map_err(|err| {
                error(
                    err.code(),
                    format!(
                        "dynamic dependency {} from {}: {err}",
                        path.display(),
                        parent.install_name
                    ),
                )
            })?;
        let Ok(input) = file.into_dependency(name) else {
            continue;
        };
        found.push(path);
        if candidates
            .get(&input.file.id)
            .is_none_or(|previous| input.file.locator < previous.input.file.locator)
        {
            let runpath = match origin {
                SearchOrigin::Runpath(root) => Some(canonical_runpath(root)?),
                SearchOrigin::File | SearchOrigin::Sdk => None,
            };
            candidates.insert(input.file.id, LocatedDependency { input, runpath });
        }
    }
    if candidates.is_empty() && dependency.kind == LoadKind::Weak {
        return Ok(None);
    }
    if candidates.len() != 1 {
        return Err(error(
            if candidates.is_empty() {
                scoop_source::DiagnosticCode::E2302
            } else {
                scoop_source::DiagnosticCode::E2306
            },
            format!(
                "dynamic dependency {name} from {} has {} candidates: {found:?}",
                parent.install_name,
                candidates.len()
            ),
        ));
    }
    candidates.into_values().next().map(Some).ok_or_else(|| {
        error(
            scoop_source::DiagnosticCode::E2305,
            "dynamic dependency candidate disappeared",
        )
    })
}

fn loader_directory<'a>(
    value: &str,
    parent: &DynamicProvider,
    mut roots: impl Iterator<Item = &'a PathBuf>,
) -> Result<PathBuf, LinkError> {
    if value == "@loader_path" {
        return parent.locator.parent().map(Path::to_owned).ok_or_else(|| {
            error(
                scoop_source::DiagnosticCode::E2305,
                "dynamic provider has no parent",
            )
        });
    }
    if let Some(suffix) = value.strip_prefix("@loader_path/") {
        return Ok(parent
            .locator
            .parent()
            .ok_or_else(|| {
                error(
                    scoop_source::DiagnosticCode::E2305,
                    "dynamic provider has no parent",
                )
            })?
            .join(suffix));
    }
    if value.starts_with('/')
        && let Ok(directory) = std::fs::canonicalize(value)
        && roots.any(|root| std::fs::canonicalize(root).ok().as_ref() == Some(&directory))
    {
        return Ok(directory);
    }
    Err(error(
        scoop_source::DiagnosticCode::E2305,
        format!(
            "native provider {} has unexplained RPATH {value:?}",
            parent.install_name
        ),
    ))
}

fn canonical_runpath(root: &Path) -> Result<String, LinkError> {
    Ok(std::fs::canonicalize(root)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?
        .to_string_lossy()
        .into_owned())
}

pub(super) fn direct_runpath(
    provider: &DynamicProvider,
    roots: &[PathBuf],
    profile: &ValidatedFinalLinkProfile,
) -> Result<Option<String>, LinkError> {
    // SDK directives describe the runtime load name. The app hosts any
    // back-deployment library referenced through its own runpaths.
    if provider.directive_only || provider.install_name.starts_with('/') {
        return Ok(None);
    }
    let suffix = provider
        .install_name
        .strip_prefix("@rpath/")
        .ok_or_else(|| {
            error(
                scoop_source::DiagnosticCode::E2305,
                format!(
                    "direct dynamic provider has unsupported install name {}",
                    provider.install_name
                ),
            )
        })?;
    let mut matching = BTreeSet::new();
    for root in roots.iter().chain(profile.default_library_roots()) {
        if std::fs::canonicalize(root.join(suffix)).ok().as_ref() == Some(&provider.locator)
            || std::fs::canonicalize(root.join(suffix).with_extension("tbd"))
                .ok()
                .as_ref()
                == Some(&provider.locator)
        {
            matching.insert(canonical_runpath(root)?);
        }
    }
    matching.pop_first().map(Some).ok_or_else(|| {
        error(
            scoop_source::DiagnosticCode::E2305,
            format!(
                "install name {} cannot be located through an explicit library root",
                provider.install_name
            ),
        )
    })
}
