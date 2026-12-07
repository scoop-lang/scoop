mod compare;

use clap::{Args, ValueEnum};
use scoop_profile::{Count, Location, MissingCount};
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Args)]
pub(crate) struct SummaryArgs {
    /// Scoop index referencing an indexed LLVM profile and logical position maps.
    index: PathBuf,
    /// Compare distributions with a second Scoop index for the same target.
    #[arg(long)]
    compare: Option<PathBuf>,
    #[arg(long, value_enum, default_value = "human")]
    message_format: MessageFormat,
}

#[derive(Clone, Copy, ValueEnum)]
enum MessageFormat {
    Human,
    Json,
}

fn missing(reason: MissingCount) -> &'static str {
    match reason {
        MissingCount::MissingBody => "missing-body",
        MissingCount::BodyChanged => "body-changed",
        MissingCount::NotEmitted => "not-emitted",
        MissingCount::UnmatchedContext => "unmatched-inline-context",
        MissingCount::GeneratedContext => "generated-inline-context",
        MissingCount::MissingRecord => "missing-record",
        MissingCount::ZeroEntry => "zero-entry",
        MissingCount::InconsistentFlow => "inconsistent-flow",
        MissingCount::InvalidDifference => "invalid-difference",
        MissingCount::Overflow => "overflow",
    }
}

fn count(value: Count) -> Value {
    match value {
        Count::Observed { value, partial } => json!({"count": value, "partial": partial}),
        Count::Missing(reason) => json!({"count": null, "missing": missing(reason)}),
    }
}

fn summary(args: SummaryArgs) -> Result<(), Box<dyn std::error::Error>> {
    let loaded = scoopc::profiling::read_profile(&args.index, None)?;
    if let Some(samples) = &loaded.feedback.samples {
        if args.compare.is_some() {
            return Err("distribution comparison requires two exact profiles".into());
        }
        match args.message_format {
            MessageFormat::Json => {
                serde_json::to_writer(std::io::stdout().lock(), &samples.index)?;
                println!();
            }
            MessageFormat::Human => println!(
                "CPU samples for {}: {} call sites, {} ambiguous weight, {} unmapped weight",
                loaded.target,
                samples.weights.len(),
                samples.index.ambiguous_weight,
                samples.index.unmapped_weight
            ),
        }
        return Ok(());
    }
    if let Some(path) = args.compare {
        let candidate = scoopc::profiling::read_profile(&path, Some(&loaded.target))?;
        if candidate.feedback.samples.is_some() {
            return Err("distribution comparison requires two exact profiles".into());
        }
        let report = compare::report(&loaded, &candidate);
        let mut output = std::io::stdout().lock();
        match args.message_format {
            MessageFormat::Json => {
                serde_json::to_writer(&mut output, &report)?;
                writeln!(output)?;
            }
            MessageFormat::Human => {
                for name in ["entries", "branches", "receivers"] {
                    if let Some(value) = report[name]["overlap"].as_f64() {
                        writeln!(output, "{name}: {:.2}% overlap", value * 100.)?;
                    } else {
                        writeln!(output, "{name}: insufficient observations")?;
                    }
                }
            }
        }
        return Ok(());
    }
    let mut bodies = std::collections::BTreeMap::new();
    for body in loaded.maps.iter().flat_map(|map| &map.bodies) {
        bodies.entry(body.key).or_insert(body);
    }
    let mut output = std::io::stdout().lock();
    match args.message_format {
        MessageFormat::Json => {
            let records = bodies.values().map(|body| {
                let positions = body.positions.iter().enumerate().map(|(position, kind)| {
                    let location = Location { body: body.key, position: position as u32 };
                    let mut value = count(loaded.feedback.count(location));
                    value["position"] = json!(position);
                    value["kind"] = json!(kind.kind);
                    if kind.kind == scoop_profile::PositionKind::Call {
                        value["frequency"] = match loaded.feedback.frequency(location) {
                            Ok(f) => json!({"calls": f.calls, "entries": f.entries, "partial": f.partial}),
                            Err(reason) => json!({"missing": missing(reason)}),
                        };
                    }
                    value
                }).collect::<Vec<_>>();
                json!({"key": body.key, "name": body.name, "positions": positions})
            }).collect::<Vec<_>>();
            let functions: Vec<_> = loaded.feedback.physical_functions().map(|(symbol, body, entry)| {
                json!({"symbol": symbol, "body": body, "entry": count(entry)})
            }).collect();
            serde_json::to_writer(
                &mut output,
                &json!({"schema": 1, "kind": "profile-summary", "target": loaded.target,
                    "program": loaded.feedback.program, "functions": functions, "bodies": records, "receivers": loaded.feedback.receiver_coverage}),
            )?;
            writeln!(output)?;
        }
        MessageFormat::Human => {
            writeln!(
                output,
                "Scoop profile for {} ({} logical bodies)",
                loaded.target,
                bodies.len()
            )?;
            let program = &loaded.feedback.program;
            writeln!(
                output,
                "{} measured blocks ({} zero), {} unavailable",
                program.measured_blocks, program.zero_blocks, program.missing_blocks
            )?;
            for body in bodies.values() {
                match loaded.feedback.count(Location {
                    body: body.key,
                    position: 0,
                }) {
                    Count::Observed { value, partial } => writeln!(
                        output,
                        "{value:>12} {}{}",
                        body.name,
                        if partial { " (partial)" } else { "" }
                    )?,
                    Count::Missing(reason) => {
                        writeln!(output, "{:>12} {} ({})", "-", body.name, missing(reason))?
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn run(args: SummaryArgs) -> ExitCode {
    match summary(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
