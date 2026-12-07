use super::*;
use scoop_profile::HeatClass;

#[test]
fn equal_call_ratios_choose_only_the_globally_hot_caller() {
    let mut h = Harness::new();
    let int = h.int;
    let helper = arithmetic_helper(&mut h, 30);
    for name in ["rare", "frequent"] {
        let mut locals = Arena::new();
        let input = locals.alloc(local("input", int));
        h.user_fn_full(
            name,
            vec![],
            vec![param("input", int, input)],
            int,
            hir::Body {
                locals,
                statements: vec![stmt(hir::StatementKind::Return {
                    value: call_typed(helper, vec![local_ref(input, int)], int),
                })],
            },
        );
    }
    let main = empty_main(&mut h);
    let source = h.finish(main);
    let trained = lower_profile(&source, ProfilingInput::Generate, false);
    for hot_name in ["frequent", "rare"] {
        let data = feedback(&trained, |plan, _| match plan.name.as_str() {
            name if name == hot_name => 10_000_000,
            "large" => 10_000_010,
            "frequent" | "rare" => 10,
            _ => 0,
        });
        let mut module = lower_profile(&source, ProfilingInput::Use(&data), false);
        let report =
            crate::optimization::run_observed(&mut module, MirOptimizationOptions::RELEASE);
        let target = layout(&module, "large").key.body;
        let from: Vec<_> = module
            .meta
            .profiling
            .inlined_calls
            .iter()
            .filter(|call| call.target == target)
            .map(|call| {
                call.origin
                    .as_ref()
                    .expect("source call has a typed origin")
                    .0
            })
            .collect();
        assert_eq!(from, [layout(&module, hot_name).key]);
        for name in ["frequent", "rare"] {
            let hot = name == hot_name;
            let calls: Vec<_> = report
                .events
                .iter()
                .filter_map(|event| {
                    if module.functions[event.site.function].name != name {
                        return None;
                    }
                    let OptimizationDecision::Inline {
                        target: mir::CallTarget::Direct(mir::Callee::User(target)),
                        heat,
                        outcome,
                        ..
                    } = &event.decision
                    else {
                        return None;
                    };
                    (module.functions[*target].name == "large").then_some((heat, *outcome))
                })
                .collect();
            assert!(calls.iter().any(
                |(heat, outcome)| heat.profile.is_none() && *outcome != InlineOutcome::Inlined
            ));
            let (heat, outcome) = calls
                .iter()
                .find(|(heat, _)| heat.profile.is_some())
                .expect("feedback decision");
            let profile = heat.profile.unwrap();
            let freq = profile.frequency.unwrap();
            assert_eq!(freq.calls, freq.entries);
            assert_eq!(freq.calls, if hot { 10_000_000 } else { 10 });
            assert_eq!(
                profile.global,
                Some(if hot { HeatClass::Hot } else { HeatClass::Cold })
            );
            assert_eq!(
                *outcome == InlineOutcome::Inlined,
                hot,
                "{name}: {outcome:?}"
            );
        }
    }
}
