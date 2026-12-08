use scoop_wire::Digest256;

use super::*;

const TARGET: &str = "aarch64-apple-darwin";

fn key(number: u8) -> BodyKey {
    BodyKey {
        body: serde_json::from_str(&format!("\"{}\"", format!("{number:02x}").repeat(32))).unwrap(),
        fingerprint: Digest256::from_array([number; 32]).into(),
    }
}

fn body(key: BodyKey, kinds: &[PositionKind]) -> BodyLayout {
    BodyLayout {
        key,
        name: "display name does not identify a body".into(),
        positions: kinds.iter().map(|&kind| Position { kind }).collect(),
    }
}

fn at(body: BodyKey, position: u32) -> Location {
    Location { body, position }
}

fn counter(body: BodyKey, position: u32, inlined_at: Vec<Location>) -> Counter {
    Counter {
        location: at(body, position),
        inlined_at: inlined_at.into_iter().map(InlineOrigin::Call).collect(),
    }
}

fn inline_map() -> ProfileMap {
    let root = key(1);
    let callee = key(2);
    ProfileMap {
        receivers: None,
        schema: SCHEMA,
        target: TARGET.into(),
        bodies: vec![
            body(
                root,
                &[PositionKind::Entry, PositionKind::Call, PositionKind::Call],
            ),
            body(callee, &[PositionKind::Entry, PositionKind::Call]),
        ],
        records: vec![Record {
            name: "physical".into(),
            owner: Some(root),
            entry_counter: 0,
            block_counters: Vec::new(),
            direct_calls: Default::default(),
            copy_sites: Vec::new(),
            hash: 99,
            sources: (0..5).map(CounterSource::Increment).collect(),
            counters: vec![
                counter(root, 0, vec![]),
                counter(callee, 0, vec![at(root, 1)]),
                counter(callee, 1, vec![at(root, 1)]),
                counter(callee, 0, vec![at(root, 2)]),
                counter(callee, 1, vec![at(root, 2)]),
            ],
        }],
    }
}

fn counts(values: &[u64]) -> IndexedRecord {
    IndexedRecord {
        memop_sizes: Vec::new(),
        name: b"physical".to_vec(),
        hash: 99,
        counts: values.to_vec(),
    }
}

#[test]
fn inline_copies_pair_entries_and_calls_before_aggregation() {
    let map = inline_map();
    let feedback =
        Feedback::from_records(TARGET, &[map.clone(), map], &[counts(&[1, 10, 30, 20, 2])])
            .unwrap();
    assert_eq!(
        feedback.frequency(at(key(2), 1)),
        Ok(Frequency {
            calls: 32,
            entries: 30,
            partial: false
        })
    );
    assert_eq!(
        feedback.count(at(key(2), 0)),
        Count::Observed {
            value: 30,
            partial: false
        }
    );
}

#[test]
fn program_distribution_uses_only_measured_blocks_of_linked_records() {
    let mut map = inline_map();
    map.records[0].block_counters = vec![Some(1), Some(2), Some(4), None];
    let mut absent = map.records[0].clone();
    absent.name = "unlinked".into();
    map.records.push(absent);
    let read = |values: &[u64]| {
        Feedback::from_records(TARGET, &[map.clone(), map.clone()], &[counts(values)])
            .unwrap()
            .program
    };
    let program = read(&[40, 10, 10_000_000, 90, 0]);
    assert_eq!(program.measured_blocks, 3);
    assert_eq!(program.missing_blocks, 1);
    assert_eq!(program.zero_blocks, 1);
    assert_eq!(program.max_internal_count, 10_000_000);
    assert_eq!(program.measured_functions, 1);
    assert_eq!(program.max_function_count, 40);
    assert_eq!(program.percentiles.len(), 16);
    assert!(
        program
            .percentiles
            .iter()
            .all(|p| (p.min_count, p.blocks) == (10_000_000, 1))
    );
    let tied = read(&[8, 4, 4, 12, 1]);
    assert_eq!(tied.percentiles[0].blocks, 2);
    assert_eq!(tied.percentiles.last().unwrap().blocks, 3);
    assert_eq!(program.total_count, Some(10_000_010));
    assert_eq!(program.hot_threshold, Some(10_000_000));
    assert_eq!(program.cold_threshold, Some(10_000_000));
    let zero = read(&[99, 0, 0, 90, 0]);
    assert_eq!((zero.zero_blocks, zero.hot_threshold), (3, None));
    let wide = read(&[0, u64::MAX, u64::MAX, 0, 1]);
    assert_eq!(wide.total_count, None);
    assert_eq!(wide.hot_threshold, Some(u64::MAX));

    map.records[0].block_counters = vec![Some(1), Some(1)];
    assert!(Feedback::from_records(TARGET, &[map.clone()], &[]).is_err());
    map.records[0].block_counters = vec![Some(5)];
    assert!(Feedback::from_records(TARGET, &[map], &[]).is_err());
}

#[test]
fn physical_entries_exclude_inlined_calls_and_deduplicate_linked_copies() {
    let mut map = inline_map();
    let callee = key(2);
    let separate = Record::new("callee".into(), callee, vec![counter(callee, 0, vec![])]);
    let mut absent = separate.clone();
    absent.name = "unlinked".into();
    let wrapper = Record::from_observations(
        "wrapper".into(),
        None,
        None,
        [],
        [BlockObservation::Entry],
        [],
    );
    assert!(wrapper.has_dedicated_entry());
    assert_eq!(wrapper.physical_count(), 1);
    let records = [
        counts(&[1, 90, 90, 0, 0]),
        IndexedRecord {
            memop_sizes: Vec::new(),
            name: b"callee".to_vec(),
            hash: separate.hash,
            counts: vec![10],
        },
        IndexedRecord {
            memop_sizes: Vec::new(),
            name: b"wrapper".to_vec(),
            hash: wrapper.hash,
            counts: vec![0],
        },
    ];
    map.records.extend([separate, absent, wrapper]);
    let feedback = Feedback::from_records(TARGET, &[map.clone(), map], &records).unwrap();
    let independent: std::collections::BTreeMap<_, _> = feedback
        .physical_functions()
        .map(|(name, _, count)| (name, count))
        .collect();
    let observed = |value| Count::Observed {
        value,
        partial: false,
    };
    assert_eq!(independent["callee"], observed(10));
    assert_eq!(independent["wrapper"], observed(0));
    assert_eq!(
        independent["unlinked"],
        Count::Missing(MissingCount::MissingRecord)
    );
    assert_eq!(
        feedback.count(at(callee, 0)),
        Count::Observed {
            value: 100,
            partial: true
        }
    );
    assert_eq!(feedback.program.zero_blocks, 1);
}

#[test]
fn independent_entry_subtracts_only_uniquely_matched_removed_direct_calls() {
    let mut map = inline_map();
    let caller = key(1);
    let callee = key(2);
    let site = map.records[0].counters[2].clone();
    map.records[0].direct_calls.insert(2, callee.body);
    let record = Record::new("target".into(), callee, vec![counter(callee, 0, vec![])]);
    let raw = IndexedRecord {
        memop_sizes: Vec::new(),
        name: b"target".to_vec(),
        hash: record.hash,
        counts: vec![10],
    };
    map.records.push(record);
    let read = |n| {
        Feedback::from_records(
            TARGET,
            std::slice::from_ref(&map),
            &[counts(&[1, 90, n, 0, 0]), raw.clone()],
        )
        .unwrap()
    };
    let removed = |site| InlinedCall {
        target: callee.body,
        origin: Some((caller, site)),
    };
    let get = |n, inlined: &[InlinedCall]| {
        read(n)
            .entry_counts([callee], inlined)
            .get(&callee.body)
            .copied()
    };
    assert_eq!(get(7, &[]), Some(10));
    assert_eq!(get(7, &[removed(site.clone())]), Some(3));
    assert_eq!(get(10, &[removed(site.clone())]), Some(0));
    assert_eq!(get(11, &[removed(site.clone())]), None);
    assert_eq!(
        get(2, &[removed(site.clone()), removed(site.clone())]),
        None
    );
    let mut new_copy = site.clone();
    new_copy.inlined_at.push(InlineOrigin::Call(at(caller, 2)));
    assert_eq!(get(2, &[removed(new_copy)]), None);
    assert!(
        read(2)
            .entry_counts(
                [BodyKey {
                    fingerprint: key(3).fingerprint,
                    ..callee
                }],
                &[]
            )
            .is_empty()
    );
    map.records[0].direct_calls.insert(2, caller.body);
    let changed =
        Feedback::from_records(TARGET, &[map], &[counts(&[1, 90, 2, 0, 0]), raw]).unwrap();
    assert!(
        !changed
            .entry_counts([callee], &[removed(site)])
            .contains_key(&callee.body)
    );
}

#[test]
fn optimization_frequency_matches_only_the_observed_inline_stack() {
    let mut map = inline_map();
    let mut generated = map.records[0].counters[3..].to_vec();
    for counter in &mut generated {
        counter.inlined_at = vec![InlineOrigin::Generated(0)];
    }
    map.records[0].counters.extend(generated);
    map.records[0]
        .sources
        .extend((5..7).map(CounterSource::Increment));
    let feedback =
        Feedback::from_records(TARGET, &[map], &[counts(&[1, 100, 800, 20, 0, 1, 30])]).unwrap();
    let frequency = |path: Vec<Location>| feedback.scoped_frequency(&counter(key(2), 1, path));
    assert_eq!(
        frequency(vec![at(key(1), 1)]),
        Ok(Frequency {
            calls: 800,
            entries: 100,
            partial: false
        })
    );
    assert_eq!(
        frequency(vec![at(key(1), 2)]),
        Ok(Frequency {
            calls: 0,
            entries: 20,
            partial: false
        })
    );
    assert_eq!(frequency(vec![]), Err(MissingCount::UnmatchedContext));
    assert_eq!(
        frequency(vec![at(key(1), 1), at(key(1), 2)]),
        Err(MissingCount::UnmatchedContext)
    );
    let generated = Counter {
        location: at(key(2), 1),
        inlined_at: vec![InlineOrigin::Generated(0)],
    };
    assert_eq!(
        feedback.scoped_frequency(&generated),
        Err(MissingCount::GeneratedContext)
    );
    assert_eq!(
        feedback.frequency(generated.location),
        Ok(Frequency {
            calls: 830,
            entries: 121,
            partial: false
        })
    );
}

#[test]
fn missing_inline_counter_does_not_borrow_an_unrelated_denominator() {
    let mut map = inline_map();
    map.records[0].counters.pop();
    map.records[0].sources.pop();
    let feedback = Feedback::from_records(TARGET, &[map], &[counts(&[1, 10, 30, 20])]).unwrap();
    assert_eq!(
        feedback.frequency(at(key(2), 1)),
        Ok(Frequency {
            calls: 30,
            entries: 10,
            partial: true
        })
    );
    assert_eq!(
        feedback.count(at(key(2), 0)),
        Count::Observed {
            value: 30,
            partial: false
        }
    );
    assert_eq!(
        feedback.count(at(key(2), 1)),
        Count::Observed {
            value: 30,
            partial: true
        }
    );
}

#[test]
fn zeros_absence_and_changed_bodies_remain_distinct() {
    let map = inline_map();
    let zero = Feedback::from_records(
        TARGET,
        std::slice::from_ref(&map),
        &[counts(&[0, 0, 0, 0, 0])],
    )
    .unwrap();
    assert_eq!(
        zero.count(at(key(2), 1)),
        Count::Observed {
            value: 0,
            partial: false
        }
    );
    assert_eq!(zero.frequency(at(key(2), 1)), Err(MissingCount::ZeroEntry));
    let missing = Feedback::from_records(TARGET, &[map], &[]).unwrap();
    assert_eq!(
        missing.count(at(key(2), 1)),
        Count::Missing(MissingCount::MissingRecord)
    );
    assert_eq!(
        missing.count(at(key(9), 1)),
        Count::Missing(MissingCount::MissingBody)
    );
    let changed = BodyKey {
        fingerprint: key(9).fingerprint,
        ..key(2)
    };
    assert_eq!(
        missing.count(at(changed, 1)),
        Count::Missing(MissingCount::BodyChanged)
    );
}

#[test]
fn partial_records_and_overflow_are_reported_without_wrapping() {
    let mut map = inline_map();
    let mut second = map.records[0].clone();
    second.name = "unlinked".into();
    map.records.push(second);
    let feedback =
        Feedback::from_records(TARGET, &[map.clone()], &[counts(&[1, 10, 30, 20, 2])]).unwrap();
    assert_eq!(
        feedback.frequency(at(key(2), 1)),
        Ok(Frequency {
            calls: 32,
            entries: 30,
            partial: true
        })
    );
    assert_eq!(
        feedback.count(at(key(2), 1)),
        Count::Observed {
            value: 32,
            partial: true
        }
    );
    let overflow =
        Feedback::from_records(TARGET, &[map], &[counts(&[1, 1, u64::MAX, 1, 1])]).unwrap();
    assert_eq!(
        overflow.frequency(at(key(2), 1)),
        Err(MissingCount::Overflow)
    );
    assert_eq!(
        overflow.count(at(key(2), 1)),
        Count::Missing(MissingCount::Overflow)
    );
}

#[test]
fn disjoint_branch_record_coverage_cannot_form_a_measured_pair() {
    let body_key = key(1);
    let taken = counter(body_key, 1, vec![]);
    let other = counter(body_key, 2, vec![]);
    let records = [("first", taken.clone(), 99), ("second", other.clone(), 1)];
    let map = ProfileMap {
        receivers: None,
        schema: SCHEMA,
        target: TARGET.into(),
        bodies: vec![body(
            body_key,
            &[
                PositionKind::Entry,
                PositionKind::ThenEdge,
                PositionKind::ElseEdge,
            ],
        )],
        records: records
            .iter()
            .map(|(name, edge, _)| {
                Record::new(
                    name.to_string(),
                    body_key,
                    vec![counter(body_key, 0, vec![]), edge.clone()],
                )
            })
            .collect(),
    };
    let counts = map
        .records
        .iter()
        .zip(records)
        .map(|(record, (_, _, count))| IndexedRecord {
            memop_sizes: Vec::new(),
            name: record.name.as_bytes().to_vec(),
            hash: record.hash,
            counts: vec![100, count],
        })
        .collect::<Vec<_>>();
    let feedback = Feedback::from_records(TARGET, &[map], &counts).unwrap();
    assert_eq!(
        feedback.scoped_count(&taken),
        Count::Observed {
            value: 99,
            partial: true
        }
    );
    assert_eq!(
        feedback.scoped_count(&other),
        Count::Observed {
            value: 1,
            partial: true
        }
    );
}

#[test]
fn malformed_maps_fail_at_the_input_boundary() {
    let map = inline_map();
    let mut changed = map.clone();
    changed.records[0].counters.swap(0, 1);
    assert!(Feedback::from_records(TARGET, &[map.clone(), changed], &[]).is_err());
    assert!(Feedback::from_records(TARGET, std::slice::from_ref(&map), &[counts(&[1])]).is_err());
    let mut invalid = map.clone();
    invalid.records[0].counters[1].inlined_at[0] = InlineOrigin::Call(at(key(1), 0));
    assert!(Feedback::from_records(TARGET, &[invalid], &[]).is_err());
    let mut invalid = map.clone();
    let duplicate = invalid.records[0].counters[0].clone();
    invalid.records[0].counters.push(duplicate);
    assert!(Feedback::from_records(TARGET, &[invalid], &[]).is_err());
    let mut invalid = map;
    invalid.records[0].counters[0].location.position = 100;
    assert!(Feedback::from_records(TARGET, &[invalid], &[]).is_err());
    assert!(serde_json::from_str::<BodyId>("\"你好\"").is_err());
}

#[test]
fn sparse_counts_reconstruct_each_record_before_combining_inline_copies() {
    let k = key(4);
    let observations = || {
        let c = |i| counter(k, i, vec![]);
        [
            (c(0), None),
            (c(1), Some(Relation::Alias(c(0)))),
            (
                c(2),
                Some(Relation::Difference {
                    total: c(0),
                    edge: c(3),
                }),
            ),
            (c(3), None),
        ]
        .map(|(counter, relation)| Observation {
            step: std::num::NonZeroU32::MIN,
            counter,
            relation: relation.map(Box::new),
        })
    };
    let entry = counter(k, 0, vec![]);
    let one =
        Record::from_observations("one".into(), Some(k), Some(&entry), observations(), [], []);
    let two =
        Record::from_observations("two".into(), Some(k), Some(&entry), observations(), [], []);
    assert_eq!(one.physical_count(), 2);
    assert_ne!(
        one.hash,
        Record::new("one".into(), k, one.counters.clone()).hash
    );
    let map = ProfileMap {
        receivers: None,
        schema: SCHEMA,
        target: TARGET.into(),
        bodies: vec![body(
            k,
            &[
                PositionKind::Entry,
                PositionKind::Block,
                PositionKind::ThenEdge,
                PositionKind::ElseEdge,
            ],
        )],
        records: vec![one.clone(), two.clone()],
    };
    let record = |r: &Record, counts| IndexedRecord {
        memop_sizes: Vec::new(),
        name: r.name.as_bytes().into(),
        hash: r.hash,
        counts,
    };
    let feedback = Feedback::from_records(
        TARGET,
        std::slice::from_ref(&map),
        &[record(&one, vec![4, 5]), record(&two, vec![10, 3])],
    )
    .unwrap();
    assert_eq!(
        feedback.count(at(k, 1)),
        Count::Observed {
            value: 14,
            partial: false
        }
    );
    assert_eq!(
        feedback.count(at(k, 2)),
        Count::Observed {
            value: 7,
            partial: true
        }
    );
    let feedback = Feedback::from_records(
        TARGET,
        std::slice::from_ref(&map),
        &[record(&one, vec![0, 0]), record(&two, vec![0, 0])],
    )
    .unwrap();
    assert_eq!(
        feedback.count(at(k, 2)),
        Count::Observed {
            value: 0,
            partial: false
        }
    );
    let mut invalid = map;
    invalid.records[0].sources[2] = CounterSource::Difference { total: 0, edge: 2 };
    assert!(Feedback::from_records(TARGET, &[invalid], &[]).is_err());
}

#[test]
fn hot_call_order_keeps_strongest_neighbors_in_chains_and_cycles() {
    let edge = |caller: &str, callee: &str, count| HotCall {
        caller: caller.into(),
        callee: callee.into(),
        count,
    };
    let calls = [
        edge("a", "b", 100),
        edge("a", "x", 80),
        edge("b", "c", 90),
        edge("c", "a", 10),
        edge("a", "x", 80),
        edge("x", "y", 8),
        edge("z", "z", 100),
        edge("n", "m", 0),
    ];
    let order = function_order(&calls);
    assert!(order.windows(3).any(|seq| seq == ["a", "b", "c"]));
    assert!(order.windows(2).any(|seq| seq == ["x", "y"]));
    assert_eq!(order.len(), 5);
    assert_eq!(order, function_order(calls.iter().rev()));
}

#[test]
fn bounded_loop_profitability_uses_global_heat_and_measured_trip_count() {
    use crate::{HeatClass::*, LoopUnroll};
    assert_eq!(LoopUnroll::choose(10, 640, Hot), Some(LoopUnroll::Eight));
    assert_eq!(LoopUnroll::choose(10, 639, Hot), None);
    assert_eq!(LoopUnroll::choose(10, 640, Cold), Some(LoopUnroll::Compact));
    assert_eq!(LoopUnroll::choose(10, 39, Hot), Some(LoopUnroll::Compact));
    assert_eq!(LoopUnroll::choose(10, 40, Normal), None);
    assert_eq!(
        LoopUnroll::choose(u64::MAX, u64::MAX, Hot),
        Some(LoopUnroll::Compact)
    );
}

#[test]
fn flow_terms_use_wide_arithmetic_and_report_inconsistent_observations() {
    let source = CounterSource::Flow {
        add: vec![0, 1],
        subtract: vec![2],
    };
    assert_eq!(
        source.read(&[u64::MAX, 1, 1]),
        Count::Observed {
            value: u64::MAX,
            partial: false
        }
    );
    assert_eq!(
        source.read(&[u64::MAX, 1, 0]),
        Count::Missing(MissingCount::Overflow)
    );
    assert_eq!(
        source.read(&[1, 2, 4]),
        Count::Missing(MissingCount::InconsistentFlow)
    );
}
