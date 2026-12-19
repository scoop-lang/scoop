//! Let the SDK supply the C system libraries and JS glue in one final link.
use super::*;
use scoop_process::CommandExt;
use std::process::Command;

pub(super) struct Link<'a> {
    pub bindings: crate::native_input::produced::Bindings,
    pub roots: &'a [std::path::PathBuf],
    pub inputs: &'a mut Vec<std::path::PathBuf>,
    pub directory: &'a Path,
    pub driver: &'a Path,
    pub libraries: &'a crate::program::native::declarations::Libraries,
    pub objects: &'a [scoop_slib::NativeLinkObject],
    pub imports: &'a Imports,
    pub plan: &'a mut String,
}

impl Link<'_> {
    pub fn run(&mut self, cxx: bool, share_table: bool) -> Result<(), LinkError> {
        let io = |e| error(DiagnosticCode::E2201, e);
        let scratch = self.directory.parent().expect("link output is staged");
        let driver = if self.driver.components().count() > 1 {
            std::path::absolute(self.driver).map_err(io)?
        } else {
            self.driver.to_owned()
        };
        self.plan
            .push_str(&format!("C link driver {}\n", driver.display()));
        let mut command = Command::new(&driver);
        command.current_dir(scratch).args([
            "--no-entry",
            "-O2",
            "-sMODULARIZE=1",
            "-sEXPORT_ES6=1",
            "-sALLOW_MEMORY_GROWTH=1",
            "-sMAX_WEBGL_VERSION=2",
            "-sABORTING_MALLOC=0",
            "-sEXPORTED_FUNCTIONS=@exports.json",
        ]);
        command.args(scoop_toolchain::emscripten_flags(cxx));
        if share_table {
            command.args([
                "-sALLOW_TABLE_GROWTH=1",
                "-sEXPORTED_RUNTIME_METHODS=wasmMemory,wasmTable",
                "-Wl,--export-table",
            ]);
        } else {
            command.arg("-sEXPORTED_RUNTIME_METHODS=wasmMemory");
        }
        let exports = self
            .imports
            .keys()
            .map(|symbol| format!("_{symbol}"))
            .chain(["_memalign".into(), "_free".into()])
            .collect::<std::collections::BTreeSet<_>>();
        fs::write(
            scratch.join("exports.json"),
            serde_json::to_vec(&exports).map_err(|e| error(DiagnosticCode::ICE2201, e))?,
        )
        .map_err(io)?;
        for (symbol, signature) in self.imports {
            self.plan
                .push_str(&format!("cdecl {symbol} {signature:?}\n"));
        }
        // Passing loose objects here would run unreferenced global constructors.
        if !self.objects.is_empty() {
            command.arg("-Wl,--start-lib");
            for (index, object) in self.objects.iter().enumerate() {
                let name = format!("unit-{index}.o");
                fs::write(scratch.join(&name), object.bytes()).map_err(io)?;
                self.plan
                    .push_str(&format!("{name} {}\n", object.source().as_str()));
                command.arg(name);
            }
            command.arg("-Wl,--end-lib");
        }
        let mut libraries = self.libraries.iter().collect::<Vec<_>>();
        libraries.sort_by_key(|(id, (key, _))| (key.grouping(), **id));
        for (_, (library, origins)) in libraries {
            let name = library.library().as_str();
            let origins = origins.join(", ");
            match library.kind() {
                scoop_identity::NativeLibraryKind::TargetDefault => {
                    command.arg(format!("-l{name}"));
                    self.plan
                        .push_str(&format!("SDK library {name} from {origins}\n"));
                }
                scoop_identity::NativeLibraryKind::StaticArchive => {
                    let path = if let Some((path, _)) = self.bindings.for_key(library)? {
                        path.to_owned()
                    } else {
                        let mut found = None;
                        for root in self.roots {
                            let path = root.join(format!("lib{name}.a"));
                            self.inputs.push(path.clone());
                            if path.try_exists().map_err(io)? {
                                if let Some(previous) = &found
                                    && path != *previous
                                {
                                    return Err(error(
                                        DiagnosticCode::E2306,
                                        format!(
                                            "ambiguous Wasm archive {name} from {origins}: {previous:?} and {}",
                                            path.display()
                                        ),
                                    ));
                                }
                                found = Some(path);
                            }
                        }
                        found.ok_or_else(|| {
                            error(
                                DiagnosticCode::E2306,
                                format!("missing Wasm archive {name} from {origins}"),
                            )
                        })?
                    };
                    self.plan.push_str(&format!(
                        "archive {name} from {origins}: {}\n",
                        path.display()
                    ));
                    command.arg(std::path::absolute(&path).map_err(io)?);
                    self.inputs.push(path);
                }
                _ => {
                    return Err(error(
                        DiagnosticCode::E2306,
                        format!("unsupported Wasm library {name} from {origins}"),
                    ));
                }
            }
        }
        command.arg("-o").arg(self.directory.join("native.mjs"));
        let result = command.scoop_output().map_err(|e| {
            error(
                DiagnosticCode::E2202,
                format!("cannot execute {}: {e}", driver.display()),
            )
        })?;
        if !result.status.success() {
            return Err(error(
                DiagnosticCode::E2306,
                format!(
                    "{} failed ({}) linking {}: {}",
                    driver.display(),
                    result.status,
                    self.libraries
                        .values()
                        .map(|(k, origins)| format!(
                            "{} from {}",
                            k.library().as_str(),
                            origins.join(", ")
                        ))
                        .collect::<Vec<_>>()
                        .join(", "),
                    String::from_utf8_lossy(&result.stderr).trim()
                ),
            ));
        }
        Ok(())
    }
}
