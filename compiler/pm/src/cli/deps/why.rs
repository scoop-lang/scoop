use std::collections::{BTreeMap, VecDeque};

use scoop_identity::ConeCoordinate;
use scoop_manifest::package::format;
use scoop_pm::{
    catalog::BuildDependencies,
    lockfile::{LockedResolution, LockedSource},
    resolve::ResolveRequest,
    resolver::Solution,
};
use serde::Serialize;

use super::*;

#[derive(Serialize)]
struct Explanation {
    #[serde(with = "format::coordinate")]
    root: ConeCoordinate,
    purpose: Purpose,
    target: String,
    #[serde(with = "format::coordinate")]
    selected: ConeCoordinate,
    source: LockedSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    generator: Option<String>,
    requirements: Vec<Requirement>,
}

#[derive(Serialize)]
struct Requirement {
    #[serde(with = "format::coordinate")]
    from: ConeCoordinate,
    #[serde(with = "format::coordinates")]
    path: Vec<ConeCoordinate>,
    versions: Vec<String>,
    source: String,
    test: bool,
    origins: Vec<Origin>,
}

#[derive(Serialize)]
struct Origin {
    path: HostPathCarrier,
    span: std::ops::Range<usize>,
}

pub(super) fn execute(args: DepsArgs, key: DependencyCoordinateKey) -> PmResult<()> {
    let cwd = std::env::current_dir()
        .map_err(|error| PmError::new(scoop_source::DiagnosticCode::E2201, error.to_string()))?;
    let request = ResolveRequest {
        require_native: false,
        cwd,
        input: args.members.input,
        subprojects: args.members.subprojects.selection(),
        members: if args.members.workspace {
            MemberSelection::All
        } else if args.members.package.is_empty() {
            MemberSelection::Default
        } else {
            MemberSelection::Packages(args.members.package)
        },
        purpose: args.purpose,
        target: args
            .target
            .map(Ok)
            .unwrap_or_else(|| scoop_toolchain::host_target_triple().map(str::to_owned))
            .map_err(|error| PmError::new(error.code(), error.to_string()))?,
        sysroot: scoop_toolchain::configured_sysroot_root(args.sysroot)
            .map_err(|error| PmError::new(error.code(), error.to_string()))?,
        rebuild_cones: Default::default(),
        system_library_root: None,
        artifact_roots: args.cone_path,
        package_cache: args.package_cache_dir,
        lockfile: args.lockfile,
        lock_mode: scoop_pm::resolve::LockMode::Locked,
        progress: None,
        offline: true,
        update: None,
        precise: None,
    };
    let result = scoop_pm::resolve::inspect(request)?;
    let mut resolutions = Vec::new();
    for root in &result.roots {
        explain(
            &root.resolution,
            &root.solution,
            &root.build_dependencies,
            &key,
            None,
            vec![],
            &mut resolutions,
        )?;
    }
    if resolutions.is_empty() {
        return Err(PmError::new(
            scoop_source::DiagnosticCode::E2114,
            format!("{key} is not in any selected locked graph"),
        ));
    }
    if args.members.json {
        #[derive(Serialize)]
        struct Output {
            format: u32,
            resolutions: Vec<Explanation>,
        }
        print_line(format_args!(
            "{}",
            serde_json::to_string_pretty(&Output {
                format: 1,
                resolutions
            })
            .map_err(|error| PmError::new(
                scoop_source::DiagnosticCode::ICE2501,
                error.to_string()
            ))?
        ))?;
    } else {
        for explanation in resolutions {
            print_explanation(&explanation)?;
        }
    }
    Ok(())
}

fn explain(
    graph: &LockedResolution,
    solution: &Solution,
    tools: &BuildDependencies,
    key: &DependencyCoordinateKey,
    incoming: Option<(&str, &scoop_pm::resolver::Requirement)>,
    mut prefix: Vec<ConeCoordinate>,
    results: &mut Vec<Explanation>,
) -> PmResult<()> {
    prefix.push(graph.root_coordinate.clone());
    let mut paths = BTreeMap::from([(solution.root.clone(), prefix)]);
    let mut queue = VecDeque::from([solution.root.clone()]);
    while let Some(parent) = queue.pop_front() {
        for edge in &solution.packages[&parent].dependencies {
            if !paths.contains_key(&edge.key) {
                let mut path = paths[&parent].clone();
                path.push(solution.packages[&edge.key].coordinate.clone());
                paths.insert(edge.key.clone(), path);
                queue.push_back(edge.key.clone());
            }
        }
    }
    for node in &graph.nodes {
        let owner = DependencyCoordinateKey::from_coordinate(&node.coordinate);
        for (name, child) in &node.build_dependencies {
            let tool = &tools[&owner][name];
            explain(
                child,
                &tool.solution,
                &tool.build_dependencies,
                key,
                Some((name, &tool.requirement)),
                paths[&owner].clone(),
                results,
            )?;
        }
    }
    let Some(selected) = solution.packages.get(key) else {
        return Ok(());
    };
    let mut requirements = Vec::new();
    if key == &solution.root
        && let Some((_, edge)) = incoming
    {
        let path = paths[key].clone();
        requirements.push(requirement(path, edge)?);
    }
    for (parent, candidate) in &solution.packages {
        for edge in candidate
            .dependencies
            .iter()
            .filter(|edge| &edge.key == key)
        {
            let mut path = paths[parent].clone();
            path.push(selected.coordinate.clone());
            requirements.push(requirement(path, edge)?);
        }
    }
    results.push(Explanation {
        generator: incoming.map(|(name, _)| name.to_owned()),
        root: graph.root_coordinate.clone(),
        purpose: graph.purpose,
        target: graph.target.clone(),
        selected: selected.coordinate.clone(),
        source: graph
            .nodes
            .iter()
            .find(|node| node.coordinate == selected.coordinate)
            .expect("selected package has a locked node")
            .source
            .clone(),
        requirements,
    });
    Ok(())
}

fn requirement(
    path: Vec<ConeCoordinate>,
    edge: &scoop_pm::resolver::Requirement,
) -> PmResult<Requirement> {
    let origins = edge
        .origins
        .iter()
        .map(|origin| {
            Ok(Origin {
                path: HostPathCarrier::from_path(&origin.manifest).map_err(|error| {
                    PmError::new(scoop_source::DiagnosticCode::ICE2501, error.to_string())
                })?,
                span: origin.span.clone(),
            })
        })
        .collect::<PmResult<_>>()?;
    Ok(Requirement {
        from: path[path.len() - 2].clone(),
        path,
        versions: edge.versions.iter().map(ToString::to_string).collect(),
        source: edge.source.to_string(),
        test: edge.test,
        origins,
    })
}

fn print_explanation(value: &Explanation) -> PmResult<()> {
    print_line(format_args!(
        "{} [{} / {}]",
        value.root, value.purpose, value.target
    ))?;
    print_line(format_args!(
        "  {} ({}): locked selection",
        value.selected, value.source
    ))?;
    if let Some(name) = &value.generator {
        print_line(format_args!("    [build] generator {name}"))?;
    } else if value.root == value.selected {
        print_line(format_args!("    selected workspace root"))?;
    }
    for requirement in &value.requirements {
        let path = requirement
            .path
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" -> ");
        let versions = if requirement.versions.is_empty() {
            "source version".into()
        } else {
            requirement.versions.join(" and ")
        };
        let test = if requirement.test { " [test]" } else { "" };
        print_line(format_args!(
            "    {path}{test}: requires {versions} from {}",
            requirement.source
        ))?;
        for origin in &requirement.origins {
            let path = origin.path.to_path_buf().map_err(|error| {
                PmError::new(scoop_source::DiagnosticCode::ICE2501, error.to_string())
            })?;
            print_line(format_args!(
                "      {} (bytes {}..{})",
                path.display(),
                origin.span.start,
                origin.span.end
            ))?;
        }
    }
    Ok(())
}
