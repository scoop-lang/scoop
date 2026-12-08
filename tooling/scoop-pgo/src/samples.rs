//! Native Linux sampling against an ordinary Release image and its debug companion.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use object::Object;
use scoop::{
    BuildProfile,
    options::{DumpScope, Emit, MessageFormat},
};
use scoop_process::CommandExt;
use scoop_protocol::{DebugInfoLevel, IrTemplateExport};
use serde::{Deserialize, Serialize};

use crate::{
    Result,
    args::{self, Common, Optimize, Parsed},
    build::{self, Output},
    data::{self, Dataset, SavedBuild},
    process::Tools,
};

mod convert;
mod mapping;
const TARGET: &str = "x86_64-unknown-linux-gnu";

#[derive(Serialize, Deserialize)]
struct Record {
    schema: u32,
    elf_build_id: String,
    build: SavedBuild,
}

fn elf_id(path: &Path) -> Result<String> {
    let bytes = fs::read(path)?;
    let file = object::File::parse(bytes.as_slice())?;
    if file.format() != object::BinaryFormat::Elf
        || file.architecture() != object::Architecture::X86_64
    {
        return Err(format!("expected a Linux x86-64 ELF image: {}", path.display()).into());
    }
    let id = file
        .build_id()?
        .filter(|id| !id.is_empty())
        .ok_or_else(|| format!("ELF image has no build ID: {}", path.display()))?;
    Ok(id.iter().map(|b| format!("{b:02x}")).collect())
}

pub(super) fn prepare(parsed: &Parsed, common: &Common, cwd: &Path) -> Result<()> {
    args::validate_fixed_modes(common, &parsed.provided)?;
    let tools = Tools::resolve(&parsed.cli, None, cwd)?;
    let mut options = common.build.clone().normalized(cwd)?;
    let target = options
        .target
        .as_deref()
        .unwrap_or(scoop_toolchain::host_target_triple()?);
    if target != TARGET {
        return Err(format!("sample-build supports {TARGET}, requested {target}").into());
    }
    if options.debug_info == Some(DebugInfoLevel::None) {
        return Err("sample-build requires line tables or full debug information".into());
    }
    options.debug_info.get_or_insert(DebugInfoLevel::LineTables);
    options.native.keep_symbols = true;
    options.profile = Some(BuildProfile::Release);
    options.message_format = MessageFormat::Json;
    if !parsed.provided.contains("export_ir") {
        options.export_ir = IrTemplateExport::Full;
    }
    // Select the same prebuilt library root in both phases, including when the
    // regular installation supplies the Release libraries without a PGO component.
    options
        .system_library_root
        .get_or_insert_with(|| tools.sysroot.join("lib").join(TARGET));
    let dataset = Dataset::open(cwd.join(&common.data_dir))?;
    let output = Output::prepare(common, &dataset, "release", TARGET, cwd)?;
    let mut dump = common.clone();
    if !matches!(common.emit, None | Some(Emit::Symbols | Emit::All)) {
        return Err(
            "sample-build needs symbol observations; use --emit symbols or --emit all".into(),
        );
    }
    dump.emit.get_or_insert(Emit::Symbols);
    dump.dump_scope.get_or_insert(DumpScope::Sources);
    let scratch = tempfile::tempdir_in(&dataset.root)?;
    let reports = common
        .dump_dir
        .as_ref()
        .map(|p| cwd.join(p))
        .unwrap_or_else(|| scratch.path().to_owned());
    dump.dump_dir = Some(reports.clone());
    let result = build::run(
        &tools,
        &options,
        &dump,
        &output,
        cwd,
        parsed.cli.enable_gc_stress,
        parsed.cli.enable_startup_stats,
    )?;
    let id = elf_id(&output.staging)?;
    let debug = scoop_toolchain::DebugFileKind::Elf.output_path(&output.staging);
    if elf_id(&debug)? != id {
        return Err("ELF and separate DWARF image have different build IDs".into());
    }
    let nodes = result.record["observations"]["nodes"]
        .as_array()
        .ok_or("build omitted source observations")?;
    let sources = nodes.iter().filter(|n| n["origin"] != "prebuilt");
    if matches!(dump.dump_scope, Some(DumpScope::Root)) && sources.clone().count() > 1 {
        return Err("sample-build with source dependencies requires --dump-scope sources".into());
    }
    let maps = sources
        .map(|n| {
            let cone = n["identity"]
                .as_str()
                .ok_or("missing compiled Cone identity")?;
            let file = reports.join(cone).join("symbols.json");
            if !file.is_file() {
                return Err(format!("missing Release symbol report {}", file.display()).into());
            }
            Ok(file)
        })
        .collect::<Result<Vec<_>>>()?;
    if maps.is_empty() {
        return Err("Release build produced no source symbol reports".into());
    }
    let maps = dataset
        .save_maps(data::BuildMaps::Symbols, &result.build_id, &maps)?
        .into_iter()
        .map(|path| dataset.root.join(path))
        .collect();
    let binary = output.publish()?;
    let record = Record {
        schema: 1,
        elf_build_id: id,
        build: SavedBuild {
            schema: data::SCHEMA,
            driver: data::path(&tools.driver)?,
            invocation: result.invocation,
            build_id: result.build_id,
            maps,
            collect_receivers: false,
            output: data::path(&binary)?,
        },
    };
    let path = dataset.root.join("sample-build.json");
    data::write_json(&path, &record)?;
    eprintln!(
        "Release image {} with build record {}",
        binary.display(),
        path.display()
    );
    Ok(())
}

pub(super) fn optimize(parsed: &Parsed, args: &Optimize, cwd: &Path) -> Result<()> {
    args::validate_fixed_modes(&args.common, &parsed.provided)?;
    let record_path = cwd.join(
        args.sample_build
            .as_ref()
            .expect("sample optimize selected"),
    );
    let perf = cwd.join(
        args.perf_data
            .as_ref()
            .ok_or("sample optimize requires --perf-data")?,
    );
    let root = if parsed.provided.contains("data_dir") {
        cwd.join(&args.common.data_dir)
    } else {
        record_path
            .parent()
            .ok_or("sample record needs a parent")?
            .to_owned()
    };
    let dataset = Dataset::open(root)?;
    let record: Record = data::read_json(&record_path)?;
    if record.schema != 1 {
        return Err(format!("unsupported sample build schema {}", record.schema).into());
    }
    let saved = &record.build;
    let tools = Tools::resolve(&parsed.cli, Some(saved), cwd)?;
    let mut options = args::overlay(
        &saved.invocation.options,
        args.common.build.clone(),
        &parsed.provided,
        cwd,
        parsed.optimizer_override.as_deref(),
    )?;
    if options
        .target
        .as_deref()
        .unwrap_or(scoop_toolchain::host_target_triple()?)
        != TARGET
        || saved.invocation.options.rebuild_cones != options.rebuild_cones
    {
        return Err(
            "sample feedback requires the training target and the same --rebuild-cone selection"
                .into(),
        );
    }
    options.profile = Some(BuildProfile::Release);
    options.profile_use = Some(convert::update(
        &dataset.root,
        &record_path,
        &record,
        &perf,
        &tools,
    )?);
    options.profile_use_required = true;
    options.message_format = MessageFormat::Json;
    let output = Output::prepare(&args.common, &dataset, "optimized", TARGET, cwd)?;
    let result = build::run(
        &tools,
        &options,
        &args.common,
        &output,
        cwd,
        saved.invocation.enable_gc_stress,
        saved.invocation.enable_startup_stats,
    )?;
    crate::workflow::compatible(&saved.invocation, &result.invocation)?;
    let binary = output.publish()?;
    data::write_json(
        &dataset.root.join("sample-optimization.json"),
        &serde_json::json!({
            "output": data::path(&binary)?, "elf_build_id":record.elf_build_id,
            "profile_use":result.record["profile_use"],"observations":result.record["observations"],
            "invocation":result.invocation,
        }),
    )?;
    eprintln!(
        "Optimized {} with CPU samples from {}",
        binary.display(),
        perf.display()
    );
    Ok(())
}
