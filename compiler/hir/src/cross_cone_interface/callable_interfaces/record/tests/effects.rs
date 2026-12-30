use super::*;
use crate::effect_rows::*;

fn sample() -> Contract<u32> {
    let fixed = |region| Fixed {
        cases: vec![Case {
            tests: vec![],
            boundaries: vec![region],
        }],
    };
    let trigger = fixed(Region::Family(vec![7]));
    let output = fixed(Region::Binding(7));
    let row = Row {
        constant: Fixed { cases: vec![] },
        pass: vec![(Parameter(0), fixed(Region::Markers))],
        emit: vec![(Parameter(0), trigger.clone(), output)],
    };
    Contract {
        params: vec![Value::Function {
            row: row.clone(),
            params: Vec::new(),
            result: Box::new(Value::Plain),
        }],
        receiver_rows: 1,
        result: Value::Instance {
            arguments: Box::new(Value::Plain),
            rows: vec![row.clone()],
        },
        requirements: vec![row.clone()],
        binding_access: vec![BindingAccess {
            read: true,
            write: false,
        }],
        row,
        normal: Condition {
            unconditional: false,
            hits: vec![(Parameter(0), trigger)],
        },
        bounds: vec![fixed(Region::Family(vec![]))],
    }
}

fn attach(
    original: &CallableInterfaceRecordV1,
    contract: &Contract<u32>,
) -> CallableInterfaceRecordV1 {
    let projected = SignatureContract::project(contract, |_| Ok::<_, ()>(binder(0))).unwrap();
    let declaration = original
        .declaration_data()
        .clone()
        .with_effect_contract(Some(projected));
    CallableInterfaceRecordV1::from_declaration(declaration, original.access()).unwrap()
}

#[test]
fn effect_contract_reuses_signature_labels_and_preserves_normal_conditions() {
    let fixture = Fixture::new();
    let original = fixture.record();
    let source = sample();
    let published = attach(&original, &source);
    let decoded = decode_record(&published)
        .resolve(&mut fixture.authority())
        .unwrap();
    assert_eq!(published, decoded);
    assert_eq!(decoded.declaration(), original.declaration());
    assert_eq!(decoded.parameters(), original.parameters());
    let contract = decoded.effect_contract().unwrap();
    assert_eq!(contract.labels(), &[binder(0)]);
    assert_eq!(contract.map(|_| 7), source);
    let mut changed = source;
    changed.normal.hits.clear();
    assert_ne!(
        encode(&published).unwrap(),
        encode(&attach(&original, &changed)).unwrap()
    );
}

#[test]
fn a_normal_condition_or_requirement_cannot_reference_an_unbound_parameter() {
    let mut condition = sample();
    condition.normal.hits[0].0 = Parameter(1);
    let mut requirement = sample();
    requirement.requirements[0].pass[0].0 = Parameter(1);
    let original = Fixture::new().record();
    for source in [condition, requirement] {
        let bytes = encode(&attach(&original, &source)).unwrap();
        let error = decode_canonical::<DecodedCallableInterfaceRecordV1>(&bytes).unwrap_err();
        assert_eq!(
            error.kind(),
            &WireErrorKind::InvalidIndex {
                index: 1,
                length: 1
            }
        );
    }
}
