//! Driver-owned generated-C compilation orchestration.

use std::path::Path;

use scoop_codegen::{CodegenError, EmittedGeneratedCBridgeObjectSetV1};
use scoop_toolchain::ValidatedCBridgeToolchainInvocation;

pub(crate) fn emit_c_bridge_object_set(
    input: &scoop_lir::ConeLirOutput,
    temporary_parent: &Path,
    invocation: &ValidatedCBridgeToolchainInvocation,
) -> Result<EmittedGeneratedCBridgeObjectSetV1, CodegenError> {
    invocation
        .validate_target(input.module().target.meta.target_profile)
        .map_err(|error| {
            CodegenError::internal_cause(
                format!("invalid generated-C toolchain projection: {error}"),
                error,
            )
        })?;
    scoop_codegen::emit_c_bridge_object_set(
        input,
        temporary_parent,
        invocation.profile(),
        |source, object| {
            invocation
                .compile_object(source, object)
                .map_err(compiler_failure)
        },
    )
}

fn compiler_failure(error: scoop_toolchain::ToolchainError) -> CodegenError {
    let code = error.code();
    CodegenError::tool(code, error.to_string(), error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scoop_source::DiagnosticCode as C;
    use scoop_toolchain::ToolchainError;

    #[test]
    fn c_compiler_failure_preserves_the_process_diagnostic_and_cause() {
        for code in [C::E2202, C::E2203] {
            let error = compiler_failure(ToolchainError::new(code, "compiler stderr".into()));
            assert_eq!(error.code(), code);
            assert_eq!(
                ToolchainError::in_chain(&error).unwrap().0,
                "compiler stderr"
            );
        }
    }
}
