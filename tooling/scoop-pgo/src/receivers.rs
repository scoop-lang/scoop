//! Interpret process-local probe IDs with the maps of the build that emitted them.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use scoop_profile::{
    InlineOrigin, ReceiverData, ReceiverDistribution, ReceiverLocation, ReceiverMap,
};
use serde::Deserialize;

use crate::{Result, data};

pub type Inputs = BTreeMap<Vec<PathBuf>, BTreeMap<PathBuf, u64>>;

#[derive(Deserialize)]
struct MapSection<T> {
    receivers: Option<T>,
}

pub fn configured(root: &Path, paths: &[PathBuf]) -> Result<bool> {
    for path in paths {
        let map: MapSection<serde::de::IgnoredAny> = data::read_json(&root.join(path))?;
        if map.receivers.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Clone, Eq, PartialEq)]
enum Probe {
    Missing,
    Ambiguous,
    Mapped(ReceiverLocation),
}

fn probes(maps: impl Iterator<Item = ReceiverMap>) -> BTreeMap<u64, Probe> {
    let mut by_probe = BTreeMap::<u64, Probe>::new();
    let mut by_call = BTreeMap::<ReceiverLocation, BTreeSet<u64>>::new();
    for map in maps {
        for site in map.sites {
            let binding = match site.call {
                Some(call)
                    if call
                        .inlined_at
                        .iter()
                        .all(|origin| matches!(origin, InlineOrigin::Call(_))) =>
                {
                    let location = ReceiverLocation {
                        cone: map.cone,
                        call,
                    };
                    by_call
                        .entry(location.clone())
                        .or_default()
                        .insert(site.probe);
                    Probe::Mapped(location)
                }
                _ => Probe::Missing,
            };
            by_probe
                .entry(site.probe)
                .and_modify(|old| {
                    if *old != binding {
                        *old = Probe::Ambiguous;
                    }
                })
                .or_insert(binding);
        }
    }
    for ids in by_call.values().filter(|ids| ids.len() > 1) {
        for id in ids {
            by_probe.insert(*id, Probe::Ambiguous);
        }
    }
    by_probe
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProcessFile {
    optimization: Observations,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observations {
    receivers: Vec<String>,
}

pub fn merge(inputs: &Inputs) -> Result<ReceiverData> {
    let mut counts = BTreeMap::<_, BTreeMap<u64, u64>>::new();
    let mut result = ReceiverData::default();
    for (maps, files) in inputs {
        let sections = maps
            .iter()
            .map(|map| data::read_json::<MapSection<ReceiverMap>>(map))
            .collect::<Result<Vec<_>>>()?;
        let probes = probes(sections.into_iter().filter_map(|map| map.receivers));
        for (path, &weight) in files {
            let content =
                fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let file: ProcessFile =
                toml::from_str(&content).map_err(|e| format!("{}: {e}", path.display()))?;
            for row in file.optimization.receivers {
                let (id, ty, hits) = scoop_manifest::parse_receiver_observation(&row)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                let hits = hits
                    .checked_mul(weight)
                    .ok_or("receiver observation count overflow")?;
                let total = match probes.get(&id) {
                    Some(Probe::Mapped(key)) => counts
                        .entry(key.clone())
                        .or_default()
                        .entry(ty)
                        .or_default(),
                    Some(Probe::Ambiguous) => &mut result.ambiguous_observations,
                    _ => &mut result.missing_observations,
                };
                *total = total
                    .checked_add(hits)
                    .ok_or("receiver observation count overflow")?;
            }
        }
    }
    result.sites = counts
        .into_iter()
        .map(|(location, types)| ReceiverDistribution { location, types })
        .collect();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_process_uses_its_build_map_and_only_unambiguous_sites_contribute() {
        let directory = tempfile::tempdir().unwrap();
        let make_map = |name: &str, position, extra: bool| {
            let call = |n| json!({"location": {"body": {"body": "12".repeat(32), "fingerprint": "fe".repeat(32)}, "position": n}, "inlined_at": []});
            let mut sites = vec![json!({"probe":1, "call":call(position)})];
            if extra {
                sites.extend([
                    json!({"probe":2, "call":call(8)}),
                    json!({"probe":2, "call":call(9)}),
                    json!({"probe":3, "call":null}),
                ]);
            }
            let path = directory.path().join(name);
            data::write_json(
                &path,
                &json!({"receivers": {"cone": "ab".repeat(32), "sites":sites}}),
            )
            .unwrap();
            path
        };
        let samples = |name: &str, rows: &str| {
            let path = directory.path().join(name);
            fs::write(&path, format!("[optimization]\nreceivers = [{rows}]\n")).unwrap();
            path
        };
        let inputs = Inputs::from([
            (
                vec![make_map("first.json", 5, true)],
                BTreeMap::from([
                    (
                        samples("a", r#""1 ff 99","1 22 1","2 22 7","3 22 2","4 22 6""#),
                        1,
                    ),
                    (samples("b", r#""1 ff 99","1 22 1""#), 1),
                ]),
            ),
            (
                vec![make_map("second.json", 6, false)],
                BTreeMap::from([(samples("c", r#""1 ff 17""#), 1)]),
            ),
        ]);
        let data = merge(&inputs).unwrap();
        assert_eq!(
            (data.missing_observations, data.ambiguous_observations),
            (8, 7)
        );
        assert_eq!(data.sites.len(), 2);
        assert_eq!(data.sites[0].location.call.location.position, 5);
        assert_eq!(
            data.sites[0].types,
            BTreeMap::from([(0x22, 2), (0xff, 198)])
        );
        assert_eq!(data.sites[1].location.call.location.position, 6);
        assert_eq!(data.sites[1].types[&0xff], 17);
    }
}
