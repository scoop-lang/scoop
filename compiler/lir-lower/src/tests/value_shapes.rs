use super::*;

#[test]
fn logical_abi_operands_remain_distinct_when_native_carriers_match() {
    let mut builder = Builder::new();
    let a = builder.class("A", None, &[], vec![], vec![]);
    let b = builder.class("B", None, &[], vec![], vec![]);
    let first = builder.interface("First", &[]);
    let second = builder.interface("Second", &[]);
    let mut signature = |is_suspend, parameter| {
        builder.function_types.alloc(mir::FunctionType {
            receiver: None,
            is_suspend,
            parameter_types: vec![parameter],
            return_type: mir::Type::Unit,
        })
    };
    let normal = signature(false, mir::Type::Class(a));
    let different = signature(false, mir::Type::Class(b));
    let suspend = signature(true, mir::Type::Class(a));
    let main = builder.main(Arena::new(), Vec::new());
    let module = builder.finish(main);
    let context = LoweringContext::new(scoop_target_data::DARWIN_AARCH64);
    let structs = Default::default();
    let enums = Default::default();
    let mut planner = abi::prepare::SignatureBuilder::new(
        &context,
        &structs,
        &enums,
        representation::signatures(&module),
    );
    let parameters = [
        mir::Type::Integer(mir::IntegerKind::SIGNED_8),
        mir::Type::Integer(mir::IntegerKind::UNSIGNED_8),
        mir::Type::Class(a),
        mir::Type::Class(b),
        mir::Type::Interface(first),
        mir::Type::Interface(second),
        mir::Type::Function(normal),
        mir::Type::Function(different),
        mir::Type::Function(suspend),
        mir::Type::FunPtr(normal),
        mir::Type::GcLeafFunPtr(normal),
        mir::Type::Ptr(Box::new(mir::Type::Class(a))),
        mir::Type::Ptr(Box::new(mir::Type::Class(b))),
    ];
    let request = planner
        .mir_scoop(&module, &parameters, &parameters[0])
        .unwrap();
    let plan = &planner.input;
    let args = &plan.scoop[request].arguments;
    assert_eq!(args.len(), parameters.len());
    assert_eq!(plan.values.len(), parameters.len());
    assert!(
        matches!(plan.scoop[request].result, lir::LogicalAbiResult::Value(id) if id == args[0])
    );
    for (left, right) in [(0, 1), (2, 3), (4, 5), (6, 7), (6, 8), (9, 10), (11, 12)] {
        let x = &plan.values[args[left]].shape;
        let y = &plan.values[args[right]].shape;
        assert_ne!(x, y);
        assert_eq!(x.native_type(), y.native_type());
    }
    let lir::ValueShape::Function { signature, .. } = plan.values[args[8]].shape else {
        panic!("expected a suspension signature")
    };
    assert!(plan.signatures[signature].is_suspend);
    assert_eq!(
        plan.signatures[signature].parameters[0],
        plan.values[args[2]].shape
    );
    let physical = scoop_abi_plan::plan(plan).unwrap();
    assert_eq!(physical.scoop(request).arguments().len(), parameters.len());
}
