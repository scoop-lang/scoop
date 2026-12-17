use super::*;

fn constructed_projection() -> (Module, usize, scoop_lir::LocalId) {
    let mut module = enum_module();
    let shape = module.target.enums.iter().next().unwrap().0;
    let variant = module.target.enums.variant_ref(shape, 1).unwrap();
    let field = module.target.enums.variant_field_ref(variant, 0).unwrap();
    let index = append_variant_projection_function(
        &mut module,
        "known.variant.copy",
        LirType::Enum(shape),
        field,
        LirType::I64,
    );
    let first = test_local_with_types(
        &module.target.structs,
        &module.target.enums,
        "first",
        LirType::Enum(shape),
    );
    let second = test_local_with_types(
        &module.target.structs,
        &module.target.enums,
        "second",
        LirType::Enum(shape),
    );
    let function = &mut module.functions[index];
    let value = function.temps.alloc(Temp {
        ty: LirType::Enum(shape),
    });
    let first = function.locals.alloc(first);
    let second = function.locals.alloc(second);
    let matched = function.blocks.iter().nth(1).unwrap().0;
    function.blocks[function.entry].instructions = vec![
        Instruction::EnumWrap {
            out: value,
            variant,
            fields: vec![signed64(12)],
        },
        Instruction::Store {
            local: first,
            value: Value::Temp(value),
        },
        Instruction::Store {
            local: second,
            value: Value::Local(first),
        },
    ]
    .into();
    function.blocks[function.entry].terminator = Terminator::Br(matched);
    let Instruction::VariantPayloadProject { operand, .. } =
        &mut function.blocks[matched].instructions[0]
    else {
        panic!("projection block");
    };
    *operand = Value::Local(second);
    let mut blocks = Arena::default();
    for (_, block) in std::mem::take(&mut function.blocks).into_iter().take(2) {
        blocks.alloc(block);
    }
    function.blocks = blocks;
    (module, index, second)
}

#[test]
fn known_constructor_and_copies_allow_projection_after_dead_edge_removal() {
    let (module, _, _) = constructed_projection();
    let ir = ir_of(&module);
    assert!(ir.contains("variant_payload_field_ptr"));
    assert!(ir.contains("zeroinitializer, ptr %first,"), "{ir}");
    assert!(ir.contains("getelementptr i8, ptr %first, i64 8"), "{ir}");
}

#[test]
fn sysv_wide_enum_packs_only_the_scalar_prefix_at_its_actual_alignment() {
    let (mut module, _, _) = constructed_projection();
    let target = scoop_target_data::LINUX_X86_64_GNU_ID;
    module.target.meta = string_metadata_for(scoop_target_data::layout(target).unwrap());
    let profile =
        ValidatedBackendProfile::for_selection(scoop_target_data::selection(target).unwrap())
            .unwrap()
            .with_optimization(scoop_lir::OptimizationMode::Release);
    let machine = profile.create_target_machine().unwrap();
    let context = Context::create();
    let llvm = emit_llvm_module(&context, &module, &machine, profile).unwrap();
    llvm.verify().unwrap();
    let ir = llvm.print_to_string().to_string();
    assert!(ir.contains("zeroinitializer, ptr %first,"), "{ir}");
    assert!(
        ir.contains("store <2 x i64> <i64 1, i64 12>, ptr %first, align 8"),
        "{ir}"
    );
}
