mod outbound;
use outbound::render_outbound_function;

use super::*;

mod exports;
pub use exports::render_c_exports;
mod layout;
mod render;

pub use layout::c_layout_assertions;
use layout::render_c_layout_assertions;
use render::{CBridgeTypeSurface, CTypeRenderer};

/// One logical bridge implementation within a generated C translation unit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GeneratedCBridgeSourceUnitV1 {
    unit: scoop_lir::GeneratedBridgeUnitId,
    source: String,
}

impl GeneratedCBridgeSourceUnitV1 {
    pub const fn unit(&self) -> scoop_lir::GeneratedBridgeUnitId {
        self.unit
    }

    pub fn source(&self) -> &str {
        &self.source
    }
}

/// The shared declarations and canonically ordered bridge implementations
/// compiled together for one LIR product.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GeneratedCBridgeSourceSetV1 {
    plan: scoop_lir::GeneratedBridgePlanSetV1,
    units: Vec<GeneratedCBridgeSourceUnitV1>,
    preamble: String,
}

impl GeneratedCBridgeSourceSetV1 {
    pub const fn plan(&self) -> &scoop_lir::GeneratedBridgePlanSetV1 {
        &self.plan
    }

    pub fn units(&self) -> &[GeneratedCBridgeSourceUnitV1] {
        &self.units
    }

    pub fn source(&self) -> String {
        let mut source = self.preamble.clone();
        for unit in &self.units {
            source.push_str(&format!("\n#line 1 \"{}.generated.c\"\n", unit.unit));
            source.push_str(&unit.source);
        }
        source
    }
}

/// Render shared C declarations and each logical bridge implementation.
/// Empty bridge plans produce no source.
pub fn render_c_bridge_source_set(
    input: &scoop_lir::ConeLirOutput,
) -> Result<GeneratedCBridgeSourceSetV1, CodegenError> {
    render_source_set(input.module(), input.foundation())
}

#[cfg(test)]
pub(crate) fn render_c_bridge_source_set_for_module(
    module: &Module,
) -> Result<GeneratedCBridgeSourceSetV1, CodegenError> {
    let foundation = scoop_lir::ConeLirFoundation::from_module(module).map_err(|error| {
        CodegenError::internal_cause(
            format!("cannot seal generated C bridge input: {error}"),
            error,
        )
    })?;
    render_source_set(module, &foundation)
}

fn render_source_set(
    module: &Module,
    foundation: &scoop_lir::ConeLirFoundation,
) -> Result<GeneratedCBridgeSourceSetV1, CodegenError> {
    let plan =
        scoop_lir::GeneratedBridgePlanSetV1::from_foundation(foundation).map_err(|error| {
            CodegenError::internal_cause(
                format!("cannot plan generated C bridge sources: {error}"),
                error,
            )
        })?;
    if plan.units().is_empty() {
        return Ok(GeneratedCBridgeSourceSetV1 {
            plan,
            units: Vec::new(),
            preamble: String::new(),
        });
    }
    let surface = CBridgeTypeSurface::for_bridges(module)?;
    let renderer = CTypeRenderer::new(surface.function_types());
    let mut preamble = render_c_layout_assertions(module, &surface)?;
    if !module.target.callback_bridges.is_empty() {
        render_callback_float_preamble(module, &mut preamble);
    }
    let mut units = Vec::with_capacity(plan.units().len());
    for unit_plan in plan.units() {
        units.push(GeneratedCBridgeSourceUnitV1 {
            unit: unit_plan.unit(),
            source: render_unit(module, unit_plan, &renderer)?,
        });
    }
    Ok(GeneratedCBridgeSourceSetV1 {
        plan,
        units,
        preamble,
    })
}

fn render_unit(
    module: &Module,
    plan: &scoop_lir::GeneratedBridgeUnitPlanV1,
    renderer: &CTypeRenderer<'_>,
) -> Result<String, CodegenError> {
    match *plan.unit_authority().key() {
        scoop_lir::GeneratedBridgeUnitKey::OutboundFunction(_, result) => {
            let function = module
                .target
                .extern_functions
                .iter()
                .find_map(|(_, function)| match &function.kind {
                    ExternFunctionKind::C {
                        call_plan: scoop_lir::CAbiCallPlan::StorageBridge { entry: bridge, .. },
                        signature,
                        ..
                    } if bridge.unit() == plan.unit() => {
                        Some((function, bridge.as_ref(), signature))
                    }
                    ExternFunctionKind::C { .. } | ExternFunctionKind::Scoop { .. } => None,
                })
                .ok_or_else(|| missing_unit_source(plan.unit()))?;
            render_outbound_function(renderer, function.0, function.1, function.2, result)
        }
        scoop_lir::GeneratedBridgeUnitKey::GlobalRead(_) => {
            let global = module
                .target
                .native_globals
                .iter()
                .find_map(|(_, global)| {
                    let bridge =
                        &module.target.native_global_bridges.gets[global.access.get()].identity;
                    (bridge.unit() == plan.unit()).then_some((global, bridge))
                })
                .ok_or_else(|| missing_unit_source(plan.unit()))?;
            render_native_global(
                module,
                renderer,
                global.0,
                global.1,
                NativeGlobalBridgeKind::Read,
            )
        }
        scoop_lir::GeneratedBridgeUnitKey::GlobalWrite(_) => {
            let global = module
                .target
                .native_globals
                .iter()
                .find_map(|(_, global)| {
                    let scoop_lir::NativeGlobalAccess::Mutable { set, .. } = global.access else {
                        return None;
                    };
                    let bridge = &module.target.native_global_bridges.sets[set].identity;
                    (bridge.unit() == plan.unit()).then_some((global, bridge))
                })
                .ok_or_else(|| missing_unit_source(plan.unit()))?;
            render_native_global(
                module,
                renderer,
                global.0,
                global.1,
                NativeGlobalBridgeKind::Write,
            )
        }
        scoop_lir::GeneratedBridgeUnitKey::GlobalAddress(_) => {
            let global = module
                .target
                .native_globals
                .iter()
                .find_map(|(_, global)| {
                    let bridge = &module.target.native_global_bridges.addresses
                        [global.access.address()]
                    .identity;
                    (bridge.unit() == plan.unit()).then_some((global, bridge))
                })
                .ok_or_else(|| missing_unit_source(plan.unit()))?;
            render_native_global(
                module,
                renderer,
                global.0,
                global.1,
                NativeGlobalBridgeKind::Address,
            )
        }
        scoop_lir::GeneratedBridgeUnitKey::StaticCallbackTrampoline { .. } => {
            let callback = module
                .target
                .callback_bridges
                .iter()
                .find_map(|(_, callback)| {
                    (callback.trampoline.entry().unit() == plan.unit()).then_some(callback)
                })
                .ok_or_else(|| missing_unit_source(plan.unit()))?;
            render_static_callback(module, renderer, callback)
        }
        scoop_lir::GeneratedBridgeUnitKey::CallbackTrampoline { .. } => {
            let callback = module
                .target
                .foreign_callback_bridges
                .iter()
                .find_map(|(_, callback)| {
                    (callback.trampoline.entry().unit() == plan.unit()).then_some(callback)
                })
                .ok_or_else(|| missing_unit_source(plan.unit()))?;
            render_foreign_callback(module, renderer, callback)
        }
    }
}

fn missing_unit_source(unit: scoop_lir::GeneratedBridgeUnitId) -> CodegenError {
    CodegenError::internal(format!(
        "generated bridge unit {unit} has no matching LIR source entity"
    ))
}

#[derive(Clone, Copy)]
enum NativeGlobalBridgeKind {
    Read,
    Write,
    Address,
}

fn render_native_global(
    module: &Module,
    renderer: &CTypeRenderer<'_>,
    global: &scoop_lir::NativeGlobal,
    bridge: &scoop_lir::GeneratedBridgeEntryIdentity,
    kind: NativeGlobalBridgeKind,
) -> Result<String, CodegenError> {
    let mut out = String::new();
    let storage_class = if global.thread_local {
        "_Thread_local "
    } else if module.target.meta.target_profile.native_object_format()
        == scoop_lir::NativeObjectFormat::Coff64
    {
        "__declspec(dllimport) "
    } else {
        ""
    };
    let declaration = renderer.declaration(&global.c_type, &global.native_symbol)?;
    out.push_str(&format!("extern {storage_class}{declaration};\n"));
    match kind {
        NativeGlobalBridgeKind::Read => out.push_str(&format!(
            "void {}(void *result) {{\n  __builtin_memcpy(result, &{}, sizeof({}));\n}}\n",
            bridge.symbol(), global.native_symbol, global.native_symbol
        )),
        NativeGlobalBridgeKind::Write => out.push_str(&format!(
            "void {}(const void *value) {{\n  __builtin_memcpy(&{}, value, sizeof({}));\n}}\n",
            bridge.symbol(), global.native_symbol, global.native_symbol
        )),
        NativeGlobalBridgeKind::Address => out.push_str(&format!(
            "void {}(void *result) {{\n  void *native_address = (void *)&{};\n  __builtin_memcpy(result, &native_address, sizeof(native_address));\n}}\n",
            bridge.symbol(), global.native_symbol
        )),
    }
    Ok(out)
}

fn callback_float_header(module: &Module) -> Option<&'static str> {
    // Embed the same implementation as the runtime. The SDK needs no private headers.
    use scoop_lir::ProcedureAbi;
    match module.target.meta.target_profile.procedure_abi() {
        ProcedureAbi::DarwinAarch64 => Some(include_str!(
            "../../../runtime/src/platform/arch/darwin_aarch64_float.h"
        )),
        ProcedureAbi::SysvAmd64 | ProcedureAbi::Win64 => Some(include_str!(
            "../../../runtime/src/platform/arch/x86_64_float.h"
        )),
        ProcedureAbi::WasmBasic | ProcedureAbi::Aapcs32Vfp | ProcedureAbi::Aapcs64 => None,
    }
}

fn render_callback_float_preamble(module: &Module, out: &mut String) {
    if let Some(header) = callback_float_header(module) {
        out.push_str(header);
    } else {
        let enter = scoop_lir::RuntimeAbiSymbolV1::FloatEnter.logical_symbol();
        let leave = scoop_lir::RuntimeAbiSymbolV1::FloatLeave.logical_symbol();
        out.push_str(&format!(
            "#include <fenv.h>\nextern uint64_t {enter}(fenv_t *saved);\nextern void {leave}(const fenv_t *saved, uint64_t control);\n"
        ));
    }
}

fn render_static_callback(
    module: &Module,
    renderer: &CTypeRenderer<'_>,
    callback: &scoop_lir::CallbackBridge,
) -> Result<String, CodegenError> {
    let mut out = String::new();
    let inline_float = callback_float_header(module).is_some();
    let bridge_symbol = match callback.bridge {
        scoop_lir::StaticCallbackTarget::Local(bridge) => module.functions
            [bridge.declaration().into_u32() as usize]
            .symbol()
            .to_string(),
        scoop_lir::StaticCallbackTarget::External(bridge) => module.target.meta.external_callables
            [bridge]
            .expected_symbol()
            .symbol()
            .to_string(),
    };
    let bridge_object_symbol = module
        .target
        .meta
        .target_profile
        .contract()
        .native_symbol_normalization()
        .compiler_generated_object_symbol(&bridge_symbol);
    let storage_bridge = format!(
        "scoop_callback_storage_bridge_{}",
        callback.trampoline.entry().unit()
    );
    let has_result = !callback.return_type.is_void();
    let mut storage_parameters = Vec::new();
    if has_result {
        storage_parameters.push("void *result".to_string());
    }
    storage_parameters.extend(
        callback
            .params
            .iter()
            .enumerate()
            .map(|(index, _)| format!("const void *arg{index}")),
    );
    if storage_parameters.is_empty() {
        storage_parameters.push("void".to_string());
    }
    out.push_str(&format!(
        "extern void {storage_bridge}({}) __asm__(\"{}\");\n",
        storage_parameters.join(", "),
        bridge_object_symbol
    ));

    let callback_parameters = render_named_parameters(renderer, &callback.params)?;
    let declarator = format!(
        "{}({callback_parameters})",
        callback.trampoline.entry().symbol()
    );
    out.push_str(&renderer.return_declaration(&callback.return_type, &declarator)?);
    out.push_str(" {\n");
    if inline_float {
        out.push_str("  ScoopFloatEnvironment saved_environment;\n  scoop_float_enter(&saved_environment);\n");
    } else {
        let enter = scoop_lir::RuntimeAbiSymbolV1::FloatEnter.logical_symbol();
        out.push_str(&format!(
            "  fenv_t saved_environment;\n  uint64_t saved_control = {enter}(&saved_environment);\n"
        ));
    }
    if has_result {
        let declaration = renderer.return_declaration(&callback.return_type, "result")?;
        out.push_str(&format!("  {declaration};\n"));
    }
    let mut storage_arguments = Vec::new();
    if has_result {
        storage_arguments.push("&result".to_string());
    }
    storage_arguments.extend((0..callback.params.len()).map(|index| format!("&arg{index}")));
    out.push_str(&format!(
        "  {storage_bridge}({});\n",
        storage_arguments.join(", ")
    ));
    if inline_float {
        out.push_str("  scoop_float_leave(&saved_environment);\n");
    } else {
        let leave = scoop_lir::RuntimeAbiSymbolV1::FloatLeave.logical_symbol();
        out.push_str(&format!("  {leave}(&saved_environment, saved_control);\n"));
    }
    if has_result {
        out.push_str("  return result;\n");
    }
    out.push_str("}\n");
    Ok(out)
}

fn render_foreign_callback(
    module: &Module,
    renderer: &CTypeRenderer<'_>,
    callback: &scoop_lir::ForeignCallbackBridge,
) -> Result<String, CodegenError> {
    let mut out = String::new();
    out.push_str(&format!(
        "extern uint32_t {}(void *context, const void *signature, void *result, const void *const *arguments);\n\n",
        scoop_lir::RuntimeAbiSymbolV1::CallbackInvoke.logical_symbol()
    ));
    let section = match module.target.meta.target_profile.native_object_format() {
        scoop_lir::NativeObjectFormat::MachO64 => "__TEXT,__scoop_sig".to_owned(),
        scoop_lir::NativeObjectFormat::Elf32
        | scoop_lir::NativeObjectFormat::Wasm
        | scoop_lir::NativeObjectFormat::Elf64 => {
            format!(".rodata.scoop_sig.{}", callback.trampoline.entry().unit())
        }
        scoop_lir::NativeObjectFormat::Coff64 => format!(
            ".rdata$scoop.signature.{}",
            callback.trampoline.entry().unit()
        ),
    };
    out.push_str(&format!(
        "const unsigned char {} __attribute__((section(\"{section}\"))) = 0;\n",
        callback.trampoline.signature_descriptor_symbol()
    ));
    let parameters = render_named_parameters(renderer, &callback.params)?;
    let declarator = format!("{}({parameters})", callback.trampoline.entry().symbol());
    out.push_str(&renderer.return_declaration(&callback.return_type, &declarator)?);
    out.push_str(" {\n");
    let has_result = !callback.return_type.is_void();
    if has_result {
        let declaration = renderer.return_declaration(&callback.return_type, "result")?;
        out.push_str(&format!("  {declaration} = {{0}};\n"));
    }
    let argument_indices = (0..callback.params.len())
        .filter(|index| *index != callback.context_index as usize)
        .collect::<Vec<_>>();
    if !argument_indices.is_empty() {
        out.push_str(&format!(
            "  const void *arguments[{}] = {{{}}};\n",
            argument_indices.len(),
            argument_indices
                .iter()
                .map(|index| format!("&arg{index}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    out.push_str(&format!(
        "  (void){}(arg{}, &{}, {}, {});\n",
        scoop_lir::RuntimeAbiSymbolV1::CallbackInvoke.logical_symbol(),
        callback.context_index,
        callback.trampoline.signature_descriptor_symbol(),
        if has_result { "&result" } else { "NULL" },
        if argument_indices.is_empty() {
            "NULL"
        } else {
            "arguments"
        }
    ));
    if has_result {
        out.push_str("  return result;\n");
    }
    out.push_str("}\n");
    Ok(out)
}

fn render_named_parameters(
    renderer: &CTypeRenderer<'_>,
    parameters: &[scoop_lir::CType],
) -> Result<String, CodegenError> {
    if parameters.is_empty() {
        return Ok("void".to_string());
    }
    parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| renderer.declaration(parameter, &format!("arg{index}")))
        .collect::<Result<Vec<_>, _>>()
        .map(|parameters| parameters.join(", "))
}
