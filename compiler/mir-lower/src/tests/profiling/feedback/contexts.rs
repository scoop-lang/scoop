use super::*;

#[test]
fn hot_cold_and_unobserved_inline_copies_make_separate_decisions() {
    let mut h = Harness::new();
    let (int, boolean, unit) = (h.int, h.boolean, h.unit);
    let large = arithmetic_helper(&mut h, 55);
    let mut locals = Arena::new();
    let input = locals.alloc(local("value", int));
    let active = locals.alloc(local("active", boolean));
    let helper = h.user_fn_full(
        "helper",
        vec![],
        vec![param("value", int, input), param("active", boolean, active)],
        unit,
        hir::Body {
            locals,
            statements: vec![stmt(hir::StatementKind::While {
                loop_kind: hir::LoopKind::While,
                target: hir::LoopId::from_raw(0),
                condition_setup: vec![],
                cond: local_ref(active, boolean),
                body: vec![expr_stmt(call_typed(
                    large,
                    vec![local_ref(input, int)],
                    int,
                ))],
            })],
        },
    );
    h.functions[helper].signature.inline_hint = true;
    let mut locals = Arena::new();
    let input = locals.alloc(local("value", int));
    let active = locals.alloc(local("active", boolean));
    let outer_call = expr_stmt(call_typed(
        helper,
        vec![local_ref(input, int), local_ref(active, boolean)],
        unit,
    ));
    h.user_fn_full(
        "outer",
        vec![],
        vec![param("value", int, input), param("active", boolean, active)],
        unit,
        hir::Body {
            locals,
            statements: vec![outer_call.clone(), outer_call.clone(), outer_call],
        },
    );
    let main = empty_main(&mut h);
    let source = h.finish(main);
    let mut training = lower_profile(&source, ProfilingInput::Generate, false);
    let selected = mir::SelectedExternalMirSet::empty(training.cone);
    crate::optimization::run(&mut training, &selected, MirOptimizationOptions::RELEASE);
    let outer = layout(&training, "outer");
    let helper = layout(&training, "helper").key;
    let sites = outer
        .positions
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kind == PositionKind::Call)
        .map(|(i, _)| Location {
            body: outer.key,
            position: i as u32,
        })
        .collect::<Vec<_>>();
    assert_eq!(sites.len(), 3);
    let (_, function) = training
        .functions
        .iter()
        .find(|(_, f)| f.name == "outer")
        .unwrap();
    let counters = function.body.blocks.iter().flat_map(|(_, b)| &b.statements).filter_map(|s| {
        let mir::StatementKind::ProfileCounter(origin) = &s.kind else { return None };
        let counter = origin.resolve(&training.meta.profiling);
        (counter.location.body == helper &&
            matches!(&counter.inlined_at[..], [InlineOrigin::Call(site)] if sites[..2].contains(site))).then_some(counter)
    }).collect();
    let record = Record::new("outer".into(), outer.key, counters);
    assert!(!record.counters.is_empty());
    let mut counts: Vec<_> = record
        .counters
        .iter()
        .map(|c| {
            let hot = c.inlined_at == [InlineOrigin::Call(sites[0])];
            match layout(&training, "helper").positions[c.location.position as usize].kind {
                PositionKind::Entry => 100,
                PositionKind::Call if hot => 3200,
                _ => 0,
            }
        })
        .collect();
    assert!(record.has_dedicated_entry());
    counts.push(100);
    let rows = [IndexedRecord {
        memop_sizes: Vec::new(),
        name: b"outer".to_vec(),
        hash: record.hash,
        counts,
    }];
    let map = ProfileMap {
        receivers: None,
        schema: scoop_profile::SCHEMA,
        target: "test".into(),
        bodies: training.meta.profiling.plans.clone(),
        records: vec![record],
    };
    let data = std::sync::Arc::new(Feedback::from_records("test", &[map], &rows).unwrap());
    let mut used = lower_profile(&source, ProfilingInput::Use(&data), false);
    let report = crate::optimization::run_observed(&mut used, MirOptimizationOptions::RELEASE);
    let decisions = report
        .events
        .iter()
        .filter_map(|e| {
            if used.functions[e.site.function].name != "outer" {
                return None;
            }
            let OptimizationDecision::Inline {
                target: mir::CallTarget::Direct(mir::Callee::User(id)),
                outcome,
                heat,
                ..
            } = &e.decision
            else {
                return None;
            };
            if used.functions[*id].name != "large" {
                return None;
            }
            Some((
                &e.site.profile_inlined_at,
                heat.profile?.frequency,
                *outcome,
            ))
        })
        .collect::<Vec<_>>();
    assert!(
        decisions
            .iter()
            .any(
                |(path, frequency, outcome)| path.as_slice() == [InlineOrigin::Call(sites[0])]
                    && frequency.is_ok_and(|f| (f.calls, f.entries) == (3200, 100))
                    && *outcome == InlineOutcome::Inlined
            ),
        "{decisions:?}"
    );
    assert!(
        decisions
            .iter()
            .any(
                |(path, frequency, outcome)| path.as_slice() == [InlineOrigin::Call(sites[1])]
                    && frequency.is_ok_and(|f| (f.calls, f.entries) == (0, 100))
                    && *outcome != InlineOutcome::Inlined
            ),
        "{decisions:?}"
    );
    assert!(
        decisions.iter().any(|(path, frequency, _)| path.as_slice()
            == [InlineOrigin::Call(sites[2])]
            && *frequency == Err(scoop_profile::MissingCount::UnmatchedContext)),
        "{decisions:?}"
    );
}
