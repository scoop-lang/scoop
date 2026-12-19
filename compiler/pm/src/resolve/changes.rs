use super::*;

pub(super) fn describe(
    previous: Option<&LockedResolution>,
    current: &LockedResolution,
    solution: &Solution,
    tools: &crate::catalog::BuildDependencies,
) -> Vec<String> {
    let before: BTreeMap<_, _> = previous
        .into_iter()
        .flat_map(|graph| &graph.nodes)
        .map(|node| (Key::from_coordinate(&node.coordinate), node))
        .collect();
    let mut changes = Vec::new();
    for node in &current.nodes {
        let key = Key::from_coordinate(&node.coordinate);
        for (name, graph) in &node.build_dependencies {
            let old = before
                .get(&key)
                .and_then(|n| n.build_dependencies.get(name));
            let tool = &tools[&key][name];
            for change in describe(old, graph, &tool.solution, &tool.build_dependencies) {
                changes.push(format!("  {key} [build {name}] {change}"));
            }
        }
        if let Some(old) = before.get(&key) {
            for name in old
                .build_dependencies
                .keys()
                .filter(|name| !node.build_dependencies.contains_key(*name))
            {
                changes.push(format!("  {key}: removed generator {name}"));
            }
        }
        let message = match before.get(&key) {
            Some(old)
                if old.coordinate == node.coordinate
                    && old.source == node.source
                    && old.kind == node.kind =>
            {
                continue;
            }
            Some(old) => format!(
                "{key}: {} ({}) -> {} ({})",
                old.coordinate.version(),
                old.source,
                node.coordinate.version(),
                node.source
            ),
            None => format!(
                "{key}: added {} ({})",
                node.coordinate.version(),
                node.source
            ),
        };
        changes.push(message);
        for parent in solution.packages.values() {
            for edge in parent.dependencies.iter().filter(|edge| edge.key == key) {
                let versions = if edge.versions.is_empty() {
                    "declared source".into()
                } else {
                    edge.versions
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" and ")
                };
                changes.push(format!(
                    "  required by {}: {versions} from {}",
                    parent.coordinate, edge.source
                ));
            }
        }
    }
    for (key, node) in before {
        if !solution.packages.contains_key(&key) {
            changes.push(format!("{key}: removed {}", node.coordinate.version()));
        }
    }
    changes
}
