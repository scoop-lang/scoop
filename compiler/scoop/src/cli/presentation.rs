use std::io::{self, Write};
use std::path::Path;

use scoop::{BuildFailure, BuildFailureLocation, BuildOutcome, CompletedNodeOrigin, LinkOutcome};
use scoop_slib::ArtifactManifestSummaryV1;
use serde_json::{Value, json};

use super::args::MessageFormat;

mod check;
mod diagnostics;
mod format;
mod test_list;
mod test_report;

pub(super) struct Reporter(pub MessageFormat);

impl Reporter {
    pub fn diagnostics_policy(&self) -> scoop::DiagnosticsPolicy {
        match self.0 {
            MessageFormat::Human => scoop::DiagnosticsPolicy::Human,
            MessageFormat::Json => scoop::DiagnosticsPolicy::Structured,
        }
    }

    pub fn cleaned(&self, directory: &Path, removed: bool) -> io::Result<()> {
        match self.0 {
            MessageFormat::Human => {
                writeln!(io::stderr().lock(), "cleaned {}", directory.display())
            }
            MessageFormat::Json => write_json(&json!({
                "schema": 2, "kind": "clean", "target_dir": path_value(directory), "removed": removed,
            })),
        }
    }

    pub fn documented(&self, outcome: &scoop::DocumentOutcome) -> io::Result<()> {
        self.diagnostics(&outcome.warnings, &outcome.sources)?;
        match self.0 {
            MessageFormat::Human => writeln!(
                io::stderr().lock(),
                "documented {}",
                outcome.output.display()
            ),
            MessageFormat::Json => write_json(&json!({
                "schema": 2, "kind": "documentation", "output": path_value(&outcome.output),
                "rendered": outcome.rendered,
                "cones": outcome.cones.iter().map(|cone| json!({
                    "identity": cone.identity.to_string(), "output": path_value(&cone.output),
                })).collect::<Vec<_>>(),
                "observations": {
                    "child_invocations": outcome.compiled.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    "rendered_files": outcome.rendered_files.iter().map(|path| path_value(path)).collect::<Vec<_>>(),
                },
            })),
        }
    }

    pub fn failure(&self, failure: &BuildFailure) -> io::Result<()> {
        self.diagnostics(&failure.warnings, &failure.sources)?;
        if !failure.diagnostics.is_empty() {
            return self.diagnostics(&failure.diagnostics, &failure.sources);
        }
        let (origin, display, location) = match &failure.location {
            BuildFailureLocation::Source { path, span, text } => {
                return self.source_failure(failure, path, span.clone(), text);
            }
            BuildFailureLocation::None => (json!({"kind": "none"}), Value::Null, String::new()),
            BuildFailureLocation::Host { path, span } => {
                let start = span.as_ref().map(|span| span.start);
                let end = span.as_ref().map(|span| span.end);
                let location = match span {
                    Some(span) => format!("{}:{}..{}: ", path.display(), span.start, span.end),
                    None => format!("{}: ", path.display()),
                };
                (
                    json!({"kind": "host", "path": path_value(path), "start": start, "end": end}),
                    json!({"path": path_value(path)}),
                    location,
                )
            }
            BuildFailureLocation::Artifact { path, member } => (
                json!({"kind": "artifact", "path": path_value(path), "member": member}),
                json!({"path": path_value(path), "member": member}),
                format!("{}:{member}: ", path.display()),
            ),
        };
        match self.0 {
            MessageFormat::Json => write_json(&json!({
                "schema": 2, "kind": "diagnostic", "severity": "error", "code": failure.code,
                "phase": failure.phase.as_str(), "message": failure.message,
                "origin": origin, "notes": failure.notes.iter().map(|note| diagnostics::note_json(note, &failure.sources, &mut std::collections::BTreeMap::new())).collect::<Vec<_>>(), "display": display,
            })),
            MessageFormat::Human => {
                let mut output = io::stderr().lock();
                writeln!(
                    output,
                    "{}error[{}]: {}",
                    location, failure.code, failure.message
                )?;
                fn note(
                    output: &mut impl io::Write,
                    value: &scoop_protocol::DiagnosticNoteV1,
                    depth: usize,
                ) -> io::Result<()> {
                    writeln!(
                        output,
                        "{}{}[{}]: {}",
                        "  ".repeat(depth),
                        value.code().role().as_str(),
                        value.code(),
                        value.message()
                    )?;
                    for child in value.notes() {
                        note(output, child, depth + 1)?;
                    }
                    Ok(())
                }
                for value in &failure.notes {
                    note(&mut output, value, 1)?;
                }
                Ok(())
            }
        }
    }

    pub fn built(&self, outcome: &BuildOutcome) -> io::Result<()> {
        let build = outcome.artifacts();
        self.diagnostics(build.graph.warnings(), &build.sources)?;
        if let MessageFormat::Human = self.0 {
            return writeln!(
                io::stderr().lock(),
                "built {} ({})",
                build.output.display(),
                build.profile.as_str()
            );
        }
        Self::write_build_record(outcome, io::stderr().lock())
    }

    pub fn write_build_record(outcome: &BuildOutcome, mut output: impl Write) -> io::Result<()> {
        let build = outcome.artifacts();
        let root = build.graph.root();
        let dependencies = build
            .graph
            .artifacts()
            .iter()
            .filter(|node| node.cone() != root.cone())
            .map(|node| artifact(node.artifact().summary(), node.artifact_locator()))
            .collect::<Vec<_>>();
        let observations = build.graph.observations();
        let nodes = observations.nodes().iter().map(|node| json!({
            "identity": node.identity().to_string(),
            "origin": match node.origin() { CompletedNodeOrigin::Compiled => "compiled", CompletedNodeOrigin::CacheHit => "cache", CompletedNodeOrigin::Prebuilt => "prebuilt" },
            "cache_key": node.cache_key().map(|key| key.to_string()),
        })).collect::<Vec<_>>();
        let mut record = json!({
            "schema": 2, "kind": "library", "profile": build.profile.as_str(), "output": path_value(&build.output),
            "target": root.artifact().summary().target_selection().canonical_triple(),
            "native_outputs": build.native_outputs,
            "root": artifact(root.artifact().summary(), root.artifact_locator()), "dependencies": dependencies,
            "observations": { "nodes": nodes, "child_invocations": observations.child_invocations().iter().map(ToString::to_string).collect::<Vec<_>>() },
        });
        if let Some(invocation) = &build.invocation {
            record["invocation"] = json!(invocation);
        }
        if let Some(profile) = &build.profiling {
            record["profiling"] = json!({
                "maps": profile.maps.iter().map(|path| path_value(path)).collect::<Vec<_>>(),
                "missing_maps": profile.missing_maps.iter().map(|path| path_value(path)).collect::<Vec<_>>(),
                "uninstrumented_cones": profile.uninstrumented_cones,
            });
        }
        if let Some(profile_use) = &build.profile_use {
            record["profile_use"] = json!(profile_use);
        }
        if matches!(outcome, BuildOutcome::Artifact(_)) {
            record["kind"] = json!("artifact");
        }
        if let BuildOutcome::Executable { layout, .. } = outcome {
            record["output_layout"] = json!(layout);
            record["entry"] = path_value(&layout.entry(&build.output));
        }
        let product = match outcome {
            BuildOutcome::Executable {
                runtime_index,
                link_plan_fingerprint,
                ..
            } => Some((runtime_index.as_deref(), link_plan_fingerprint)),
            BuildOutcome::SharedLibrary {
                runtime_index,
                link_plan_fingerprint,
                ..
            } => Some((Some(runtime_index.as_path()), link_plan_fingerprint)),
            _ => None,
        };
        if let Some((runtime_index, link_plan_fingerprint)) = product {
            record["kind"] = json!(if root.artifact().summary().cone().kind()
                == scoop_slib::ConeKind::DynamicLibrary
            {
                let name = root.artifact().summary().cone().coordinate().name();
                record["slib"] = path_value(&build.output.with_file_name(format!("{name}.slib")));
                record["header"] = path_value(&build.output.with_file_name(format!("{name}.h")));
                "dynamic-library"
            } else if matches!(outcome, BuildOutcome::SharedLibrary { .. }) {
                "native-app"
            } else {
                "executable"
            });
            if let Some(index) = runtime_index {
                record["runtime_index"] = path_value(index);
            }
            record["link_plan_fingerprint"] = json!(link_plan_fingerprint.to_string());
            if let Some(directory) = root.artifact().summary().test_directory() {
                record["test_directory"] =
                    json!({ "containers": test_list::containers(directory) });
            }
        }
        serde_json::to_writer(&mut output, &record)?;
        writeln!(output)
    }

    pub fn linked(&self, outcome: &LinkOutcome, dump_plan: bool) -> io::Result<()> {
        match self.0 {
            MessageFormat::Human => {
                let mut stderr = io::stderr().lock();
                if dump_plan {
                    write!(stderr, "{}", outcome.link_plan)?;
                }
                writeln!(stderr, "linked {}", outcome.output.display())
            }
            MessageFormat::Json => {
                let mut record = json!({
                    "schema": 2, "kind": "link", "output": path_value(&outcome.output),
                    "native_outputs": outcome.native_outputs,
                    "root": artifact(&outcome.root.summary, &outcome.root.path),
                    "dependencies": outcome.dependencies.iter().map(|dependency| artifact(&dependency.summary, &dependency.path)).collect::<Vec<_>>(),
                    "link_plan_fingerprint": outcome.link_plan_fingerprint.to_string(),
                    "output_layout": outcome.layout,
                    "entry": path_value(&outcome.layout.entry(&outcome.output)),
                });
                if let Some(index) = &outcome.runtime_index {
                    record["runtime_index"] = path_value(index);
                }
                if dump_plan {
                    record["link_plan"] = json!(outcome.link_plan);
                }
                write_json(&record)
            }
        }
    }
}

fn artifact(summary: &ArtifactManifestSummaryV1, path: &Path) -> Value {
    let coordinate = summary.cone().coordinate();
    json!({
        "coordinate": { "group": coordinate.group(), "name": coordinate.name(), "version": coordinate.version() },
        "identity": summary.cone().identity().to_string(), "artifact_fingerprint": summary.artifact_fingerprint().to_string(),
        "path": path_value(path),
    })
}

fn write_json(value: &Value) -> io::Result<()> {
    let mut stderr = io::stderr().lock();
    serde_json::to_writer(&mut stderr, value)?;
    writeln!(stderr)
}

fn path_value(path: &Path) -> Value {
    if let Some(path) = path.to_str() {
        return json!(path);
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        json!({"encoding": "unix-bytes", "hex": path.as_os_str().as_bytes().iter().map(|byte| format!("{byte:02x}")).collect::<String>()})
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        json!({"encoding": "windows-wide", "units": path.as_os_str().encode_wide().collect::<Vec<_>>()})
    }
}
