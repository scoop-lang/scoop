use super::*;

#[test]
fn constant_bytes_resolve_imported_intrinsics_and_preserve_complete_payloads() {
    let inputs = Arc::new(Inputs::default());
    let output = lower(
        r#"
        import includeBytes as embed
        const val path: String = "invalid-utf8"
        public const val bytes: Array<Int8> = embed(path)
        public fun read(): Array<Int8> = bytes
        public fun <T> generic(value: T): Array<Int8> = bytes
        public fun defaulted(value: Array<Int8> = bytes): Array<Int8> = value
        val stored: Array<Int8> = bytes
        "#,
        inputs.clone(),
    )
    .expect("embedded bytes are compiler-produced immutable constants");
    let module = output.export.module();
    let (property, definition) = module
        .properties
        .iter()
        .find(|(_, p)| p.name == "bytes")
        .unwrap();
    assert!(
        matches!(&definition.representation, hir::PropertyRepresentation::Const {
        value: hir::HirConstantImage::ByteArray(bytes)
    } if bytes == b"ok\xff")
    );
    let read = module
        .functions
        .iter()
        .find(|(_, f)| f.name == "read")
        .unwrap()
        .1;
    let hir::FunctionKind::User(body) = &read.kind else {
        panic!("ordinary body")
    };
    let [statement] = body.statements.as_slice() else {
        panic!("one constant return")
    };
    let hir::StatementKind::Return { value } = &statement.kind else {
        panic!("return")
    };
    assert!(matches!(&value.kind, hir::ExprKind::ByteArrayConstant {
        bytes, owner: hir::ConstantObjectOwner::Property(owner)
    } if bytes == b"ok\xff" && *owner == property));
    assert_eq!(*inputs.queries.lock().unwrap(), ["invalid-utf8"]);
}

#[test]
fn byte_array_constants_do_not_admit_ordinary_array_factories() {
    let inputs = Arc::new(Inputs::default());
    let errors = lower(
        r#"
        public fun factory(): Array<Int8> = includeBytes("invalid-utf8")
        public const val invalid: Array<Int8> = factory()
        "#,
        inputs,
    )
    .err()
    .expect("ordinary calls remain nonconstant");
    assert!(
        errors
            .iter()
            .any(|error| error.code == scoop_source::DiagnosticCode::E1518)
    );
}
