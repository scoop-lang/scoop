use super::*;
use scoop_hir::effect_rows::Parameter;

type Set = Fixed<char>;
type Effects = Row<char, char>;
type Guard = Condition<char, char>;

fn exception(name: char) -> Set {
    Set::exact(vec![name])
}

fn apply(row: &Effects, input: &Set) -> Set {
    row.substitute(&BTreeMap::from([('E', Effects::fixed(input.clone()))]))
        .max()
}

#[test]
fn masks_keep_open_families_separate_from_an_exact_instance() {
    let family = Set::family(vec!['I']);
    let timeout = Set::family(vec!['I', 'T']);
    let exact = Set::exact(vec!['I']);
    let future = Set::exact(vec!['I', 'X']);
    let rest = family.minus(&timeout).minus(&exact);
    assert!(rest.intersect(&exact).is_empty());
    assert!(future.is_subset(&rest));
    assert_eq!(rest.union(&timeout).union(&exact), family);
    assert!(!Set::exceptions().is_subset(&family));
    assert!(Set::exact(vec![]).is_subset(&Set::exceptions()));
    assert!(
        !Set::all()
            .minus(&Set::bindings())
            .minus(&Set::exceptions())
            .is_empty()
    );
    assert!(Set::marker('X').intersect(&Set::binding('X')).is_empty());
    assert_eq!(Set::all().minus(&family).union(&family), Set::all());
}

#[test]
fn entry_requirements_retain_unknown_markers_after_finite_exclusions() {
    let required = |label: &char| *label == 'R';
    let known = Set::marker('R').union(&Set::marker('B'));
    let rest = Set::all()
        .minus(&Set::bindings())
        .minus(&Set::exceptions())
        .minus(&known);
    assert_eq!(known.requirements(required), Set::marker('R'));
    assert_eq!(rest.requirements(required), rest);
    assert!(!rest.requirements(required).is_empty());
    let binding = Set::symbolic_binding('T');
    assert_eq!(
        Set::symbolic_marker('B')
            .union(&binding)
            .union(&Set::exceptions())
            .requirements(required),
        binding,
    );
    let transaction = Set::symbolic_marker('R');
    assert_eq!(transaction.requirements(required), transaction);
}

#[test]
fn masks_leave_maybe_equal_applications_for_the_type_substitution() {
    let t = Set::symbolic_binding('T');
    let u = Set::symbolic_binding('U');
    let key = Set::binding('K');
    assert!(!t.intersect(&u).is_empty());
    assert!(!t.is_subset(&u));
    assert!(t.minus(&u).resolve(|_| key.clone()).is_empty());
    assert_eq!(t.intersect(&u).resolve(|_| key.clone()), key);
    assert_eq!(
        t.minus(&u).resolve(|k| Set::ground(k.clone())),
        Set::binding('T')
    );
    assert!(t.intersect(&Set::marker('K')).is_empty());
    let ty = Set::symbolic_family(vec!['I', 'T']);
    let exact = Set::symbolic_exact(vec!['I', 'T']);
    assert!(exact.is_subset(&ty));
    assert_eq!(
        exact.resolve(|k| match k {
            scoop_hir::effect_rows::Region::Family(_) => Set::family(vec!['I', 'X']),
            _ => Set::exact(vec!['I', 'X']),
        }),
        Set::exact(vec!['I', 'X'])
    );
}

#[test]
fn instantiation_rebuilds_exception_ancestry_in_every_position() {
    let slot = Set::symbolic_family(vec!['T']);
    let ancestor = Set::family(vec!['I']);
    let child = Set::exact(vec!['I', 'X']);
    let instantiate = |_: &scoop_hir::effect_rows::Region<char>| child.clone();
    let e = Effects::param('E');
    let only_uncaught = slot.minus(&ancestor);
    assert!(only_uncaught.resolve(instantiate).is_empty());
    assert!(e.hits(&only_uncaught).resolve(instantiate).is_never());
    let converted = e.emit(&slot, &slot);
    assert!(converted.resolve(instantiate).minus(&ancestor).is_empty());
    assert_eq!(apply(&converted.resolve(instantiate), &child), child);
    assert!(apply(&converted.resolve(instantiate), &exception('X')).is_empty());
}

#[test]
fn input_filters_and_output_filters_are_distinct() {
    let e = Effects::param('E');
    let (a, b, c) = (exception('A'), exception('B'), exception('C'));
    assert_eq!(e.minus(&a).union(&e.minus(&b)), e);
    assert!(e.minus(&a).emit(&a, &b).is_empty());
    let conversion = e.emit(&a, &b);
    assert_eq!(conversion.minus(&a), conversion);
    assert!(conversion.minus(&b).is_empty());
    let translate = e.minus(&a).union(&conversion);
    let second = e.minus(&b).union(&e.emit(&b, &c));
    let map = BTreeMap::from([('E', translate.clone())]);
    let composed = second.substitute(&map);
    assert_eq!(apply(&composed, &a), c);
    assert_eq!(apply(&composed, &b), c);
    assert_eq!(apply(&composed, &Set::empty()), Set::empty());
    assert_eq!(e.hits(&a).substitute(&map), Guard::never());
    assert_eq!(e.hits(&b).substitute(&map), e.hits(&a.union(&b)));
    assert_eq!(apply(&translate, &a.union(&c)), b.union(&c));
}

#[test]
fn inclusion_observes_each_input_and_preserves_its_identity() {
    let e = Effects::param('E');
    let (a, b) = (exception('A'), exception('B'));
    let convert = e.emit(&a, &b);
    assert!(convert.max().is_subset(&e.max()));
    assert_eq!(convert.violations(&e), b);
    let family = Set::family(vec!['I']);
    assert!(!e.emit(&family, &family).is_subset(&e));
    assert!(e.intersect(&family).is_subset(&e.emit(&family, &family)));
    assert_eq!(e.emit(&a, &a).stable(), e.intersect(&a));
    assert!(e.emit(&a, &a).is_subset(&e));
    assert!(!e.hits(&a).implies(&e.hits(&b)));
    assert!(e.hits(&a).implies(&e.hits(&a.union(&b))));
}

#[test]
fn stable_gate_groups_only_the_shared_part_of_outputs() {
    let e = Effects::param('E');
    let f = Effects::param('F');
    let (a, b, c, d) = (
        exception('A'),
        exception('B'),
        exception('C'),
        exception('D'),
    );
    let p = e.hits(&a);
    let q = f.hits(&b);
    let group = e.emit(&a, &c).union(&f.emit(&b, &c.union(&d)));
    assert_eq!(p.or(&q).gate(&p, Mode::Stable), p);
    assert_eq!(q.gate(&p, Mode::Stable), q);
    assert_eq!(
        group.gate(&p, Mode::Stable),
        e.emit(&a, &c).union(&f.emit(&b, &d))
    );
    assert_eq!(group.gate(&p, Mode::Recursive), group);
    assert!(group.gate(&Guard::never(), Mode::Stable).is_empty());
}

#[test]
fn stable_rows_remove_redundant_coverage_before_gating() {
    let e = Effects::param('E');
    let f = Effects::param('F');
    let (a, b) = (exception('A'), exception('B'));
    let redundant = Effects::fixed(b.clone()).union(&f).union(&e.emit(&a, &b));
    let canonical = Effects::fixed(b.clone()).union(&f.minus(&b));
    assert_eq!(redundant.stable(), canonical);
    let guarded = redundant.gate(&e.hits(&a), Mode::Stable);
    assert_eq!(guarded, f.minus(&b).union(&e.emit(&a, &b)));
    assert!(
        guarded
            .substitute(&BTreeMap::from([
                ('F', Effects::fixed(b)),
                ('E', Effects::empty())
            ]))
            .is_empty()
    );
}

#[test]
fn recursive_gate_keeps_covered_sources_and_combines_same_batch_updates() {
    let e = Effects::param('E');
    let (a, b, c) = (exception('A'), exception('B'), exception('C'));
    let p = e.hits(&a);
    let q = e.hits(&b);
    let inner = Guard::always().or(&p);
    let outer = Guard::always().or(&q);
    assert_eq!(inner.gate(&outer, Mode::Recursive), inner.or(&outer));
    assert_eq!(inner.gate(&outer, Mode::Stable), Guard::always());
    assert_eq!(
        Effects::fixed(c.clone()).gate(&p, Mode::Recursive),
        e.emit(&a, &c)
    );
    let recursive = e
        .union(&Effects::fixed(b.clone()))
        .gate(&p, Mode::Recursive);
    assert_eq!(recursive, e.union(&e.emit(&a, &b)));
    assert_eq!(recursive.max(), e.max());
    assert_ne!(recursive, e);
}

#[test]
fn mutually_recursive_return_conditions_converge_in_both_orders() {
    let e = Effects::param('E');
    let (a, b) = (exception('A'), exception('B'));
    let p = e.hits(&a);
    let q = e.hits(&b);
    let map = BTreeMap::from([('E', e.minus(&a).union(&e.emit(&a, &b)))]);
    for order in [[true, false], [false, true]] {
        let (mut f, mut g) = (Guard::never(), Guard::never());
        loop {
            let old = (f.clone(), g.clone());
            for evaluate_f in order {
                if evaluate_f {
                    f = f.or(&q).or(&g.substitute(&map));
                } else {
                    g = g.or(&f.gate(&p, Mode::Recursive));
                }
            }
            if old == (f.clone(), g.clone()) {
                break;
            }
        }
        assert_eq!(f, p.or(&q));
        assert_eq!(g, p.or(&q));
    }
}

#[test]
fn common_input_permissions_require_a_representable_intersection() {
    let e = Effects::param('E');
    let f = Effects::param('F');
    let (a, b) = (exception('A'), exception('B'));
    assert!(e.meet(&f).is_none());
    assert_eq!(e.meet(&Effects::fixed(a.clone())), Some(e.intersect(&a)));
    let left = e.union(&Effects::fixed(a.clone()));
    let right = f.union(&Effects::fixed(b.clone()));
    assert!(left.meet(&right).is_none());
    assert_eq!(
        left.intersect(&a.union(&b)).meet(&right),
        Some(f.intersect(&a).union(&e.intersect(&b)))
    );
}

#[test]
fn joint_inference_distinguishes_conflicts_ambiguity_and_mandatory_tails() {
    let (e, f) = (Effects::param('E'), Effects::param('F'));
    let io = Set::marker('I');
    let blocking = Set::marker('B');
    let inputs = [
        (Effects::empty(), e.clone()),
        (Effects::empty(), f.clone()),
        (Effects::fixed(blocking.clone()), e.union(&f)),
    ];
    let mut bounds = BTreeMap::from([('E', Set::all()), ('F', Set::all())]);
    assert!(matches!(
        infer(&bounds, &inputs).1,
        Some(InferenceError::Ambiguous { input: 2, .. })
    ));
    bounds.insert('E', Set::all().minus(&blocking));
    let (args, error) = infer(&bounds, &inputs);
    assert!(error.is_none());
    assert_eq!(args[&'F'], Effects::fixed(blocking.clone()));
    assert!(args[&'E'].is_empty());
    bounds.insert('F', Set::all().minus(&blocking));
    assert!(matches!(
        infer(&bounds, &inputs).1,
        Some(InferenceError::Conflict { input: 2, .. })
    ));
    let (args, error) = infer(
        &bounds,
        &[
            (Effects::fixed(io.clone()), e.clone()),
            (Effects::empty(), f.clone()),
            (Effects::fixed(io.clone()), e.union(&f)),
        ],
    );
    assert!(error.is_none());
    assert_eq!(args[&'E'], Effects::fixed(io));
    assert!(args[&'F'].is_empty());
}

#[test]
fn conditional_formals_are_checked_after_independent_inputs() {
    let e = Effects::param('E');
    let (a, b) = (exception('A'), exception('B'));
    let formal = e.minus(&a).union(&e.emit(&a, &b));
    let constraint = (Effects::fixed(b), formal);
    let bounds = BTreeMap::from([('E', Set::all())]);
    assert_eq!(
        infer(&bounds, std::slice::from_ref(&constraint)).1,
        Some(InferenceError::Missing('E'))
    );
    let (args, error) = infer(&bounds, &[(Effects::empty(), e), constraint]);
    assert!(args[&'E'].is_empty());
    assert!(matches!(
        error,
        Some(InferenceError::Postcheck { input: 1, .. })
    ));
}

#[test]
fn exported_bindings_round_trip_with_reordered_type_ids() {
    let e = Effects::param('E');
    let a = Set::family(vec!['I', 'T']);
    let b = Set::symbolic_binding('X').minus(&Set::binding('B'));
    let row = e.minus(&a).union(&e.emit(&a, &b));
    let wire = row.export(|l| Parameter(256 - *l as u32), |p| Parameter(*p as u32));
    let bytes = scoop_wire::encode(&wire).unwrap();
    let decoded: scoop_hir::effect_rows::Row<Parameter> =
        scoop_wire::decode_canonical(&bytes).unwrap();
    assert_eq!(wire, decoded);
    let loaded = Effects::import(
        &decoded,
        |k| char::from_u32(256 - k.0).unwrap(),
        |p| char::from_u32(p.0).unwrap(),
    );
    assert_eq!(row.stable(), loaded);
}

#[test]
fn normalization_and_inclusion_match_all_singleton_observations() {
    // A is one leaf. B contains both an exact B and a possible future
    // subclass X. Only a pass, not a full B -> B emission, distinguishes
    // the two members when interpreting this finite relation.
    let e = Effects::param('E');
    let a = exception('A');
    let b = Set::family(vec!['B']);
    let inputs = [
        Set::empty(),
        a.clone(),
        exception('B'),
        Set::exact(vec!['B', 'X']),
    ];
    let bits = |mask: &Set| {
        inputs[1..].iter().enumerate().fold(0u8, |out, (i, point)| {
            out | (u8::from(point.is_subset(mask)) << i)
        })
    };
    // The four columns are the expected outputs at zero, A, B, and X.
    let facts = [
        (Effects::fixed(a.clone()), [1, 1, 1, 1]),
        (Effects::fixed(b.clone()), [6, 6, 6, 6]),
        (e.intersect(&a), [0, 1, 0, 0]),
        (e.intersect(&b), [0, 0, 2, 4]),
        (e.emit(&a, &b), [0, 6, 0, 0]),
        (e.emit(&b, &a), [0, 0, 1, 1]),
        (e.emit(&b, &b), [0, 0, 6, 6]),
    ];
    let mut rows = Vec::new();
    for flags in 0..(1 << facts.len()) {
        let mut row = Effects::empty();
        let mut observation = [0u8; 4];
        for (i, (fact, columns)) in facts.iter().enumerate() {
            if flags & (1 << i) != 0 {
                row = row.union(fact);
                for (column, additional) in observation.iter_mut().zip(columns) {
                    *column |= additional;
                }
            }
        }
        let stable = row.stable();
        assert_eq!(stable, stable.stable());
        assert_eq!(
            inputs.each_ref().map(|p| bits(&apply(&stable, p))),
            observation
        );
        rows.push((row, observation));
    }
    for (row, outputs) in &rows {
        for (rhs, allowed) in &rows {
            let bad = outputs
                .iter()
                .zip(allowed)
                .fold(0, |all, (x, y)| all | (x & !y));
            assert_eq!(bits(&row.violations(rhs)), bad, "{row:?} vs {rhs:?}");
            assert_eq!(row.is_subset(rhs), bad == 0);
        }
    }
}
