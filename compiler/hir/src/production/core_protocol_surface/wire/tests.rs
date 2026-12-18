use super::*;
use scoop_wire::{decode_canonical, encode};

#[test]
fn decoded_protocol_roles_reject_incompatible_wire_subjects() {
    let (surface, foundation) = test_support::standalone();
    let bytes = encode(&surface).unwrap();
    let decoded: DecodedCoreCompilerProtocolSurfaceV1 = decode_canonical(&bytes).unwrap();

    let mut wrong_nominal = decoded.clone();
    wrong_nominal.fundamental_types.0.entries.swap(9, 11);
    assert_eq!(
        wrong_nominal.validate_against(&foundation),
        Err(CoreCompilerProtocolSurfaceValidationError::RoleKindMismatch { index: 9 })
    );

    let mut wrong_member = decoded.clone();
    wrong_member.option_protocol.0.entries.swap(1, 2);
    assert_eq!(
        wrong_member.validate_against(&foundation),
        Err(CoreCompilerProtocolSurfaceValidationError::RoleKindMismatch { index: 1 })
    );

    let mut wrong_signature_type = decoded;
    wrong_signature_type
        .native_protocol
        .as_mut()
        .unwrap()
        .0
        .entries
        .swap(9, 10);
    assert_eq!(
        wrong_signature_type.validate_against(&foundation),
        Err(CoreCompilerProtocolSurfaceValidationError::RoleKindMismatch { index: 9 })
    );
}

#[test]
fn engine_gc_surface_keeps_common_pointer_roles_without_native_handles() {
    let (mut surface, foundation) = test_support::standalone();
    surface.native_protocol = None;
    let bytes = encode(&surface).unwrap();
    let decoded: DecodedCoreCompilerProtocolSurfaceV1 = decode_canonical(&bytes).unwrap();
    let imported = decoded.validate_against(&foundation).unwrap();
    assert_eq!(imported.ffi_protocol(), surface.ffi_protocol());
    assert!(imported.native_protocol().is_none());
    imported.validate_internal_relations().unwrap();
    imported.validate_fixed_intrinsic_signatures().unwrap();
}
