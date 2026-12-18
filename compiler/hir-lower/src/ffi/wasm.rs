//! Validate the engine host surface before an extern enters a callable body.
use scoop_hir as hir;
use scoop_identity::{ExternResult, WASM_ALLOCATION_OVERFLOW, WasmHostImport, WasmHostValue};

use crate::Lowerer;

impl Lowerer {
    pub(super) fn wasm_extern(&self, ext: &hir::ExternFunction) -> Result<(), String> {
        let symbol = &ext.native_symbol;
        if !ext.library.is_empty() {
            return Err(format!(
                "wasm32 GC does not support native extern `{symbol}`"
            ));
        }
        if ext.abi.is_c() {
            let scalar = |ty| {
                matches!(
                    self.types[ty],
                    hir::Type::Integer(hir::IntegerKind::SIGNED_32)
                ) || self.float_kind(ty).is_some()
            };
            return if ext.params.iter().copied().all(scalar)
                && matches!(ext.result, ExternResult::Direct(ty) if ty == self.unit || scalar(ty))
            {
                Ok(())
            } else {
                Err(format!("unsupported wasm32 GC C signature for `{symbol}`"))
            };
        }
        let (params, result) = if let Some(import) = WasmHostImport::from_symbol(symbol) {
            (import.parameters(), import.result())
        } else if symbol == WASM_ALLOCATION_OVERFLOW {
            (&[][..], WasmHostValue::Unit)
        } else {
            return Err(format!("unknown wasm32 GC host import `{symbol}`"));
        };
        if params.len() == ext.params.len()
            && params
                .iter()
                .zip(&ext.params)
                .all(|(&expected, &actual)| self.matches_host_type(expected, actual))
            && matches!(ext.result, ExternResult::Direct(actual) if self.matches_host_type(result,actual))
        {
            Ok(())
        } else {
            Err(format!("invalid signature for wasm32 GC import `{symbol}`"))
        }
    }

    fn matches_host_type(&self, expected: WasmHostValue, actual: hir::TypeId) -> bool {
        use hir::{IntegerKind as I, Type as T};
        match expected {
            WasmHostValue::Int => matches!(self.types[actual], T::Integer(I::SIGNED_32)),
            WasmHostValue::UInt => matches!(self.types[actual], T::Integer(I::UNSIGNED_32)),
            WasmHostValue::Bytes => matches!(self.types[actual], T::Ptr(element)
                if matches!(self.types[element], T::Integer(I::UNSIGNED_8))),
            WasmHostValue::Unit => actual == self.unit,
            WasmHostValue::Nothing => self.is_nothing_ty(actual),
        }
    }
}
