//! Link-only lookup for GNU executables. Only the direct files are passed as
//! library operands. ld.bfd follows DT_NEEDED to read the remaining symbols.
use super::*;
use crate::namespace::ElfNamespace;
use crate::native_input::NativeInputs;
use scoop_source::DiagnosticCode as Code;
use std::borrow::Cow;
use std::collections::BTreeMap;

mod aliases;

fn bare_name(name: &str) -> bool {
    !name.contains('$') && Path::new(name).file_name() == Some(std::ffi::OsStr::new(name))
}

impl ElfNamespace {
    pub(super) fn stage_dependencies(
        &self,
        native: &NativeInputs,
        scratch: &Path,
        command: &mut std::process::Command,
    ) -> Result<(), LinkError> {
        // Lookup is relative to the link directory. A colon in an absolute
        // build path would otherwise split the linker's directory list.
        command
            .current_dir(scratch.parent().expect("ELF link directory"))
            .arg("-Wl,--no-allow-shlib-undefined")
            .args(["-Xlinker", "-rpath-link", "-Xlinker", "shared/needed"]);
        let lookup = scratch.join("needed");
        std::fs::create_dir(&lookup).map_err(|cause| error(Code::E2201, cause))?;

        // A module can be the only direct user of one of these libraries.
        // Include its dependencies even if the root uses no native DSO itself.
        let mut names = BTreeSet::new();
        for &id in &self.load_order {
            let name = self.lookup_name(id);
            if !names.insert(name.clone()) || self.system_libraries.contains_key(name.as_ref()) {
                return Err(error(
                    Code::E2306,
                    format!("conflicting ELF link-time providers for {name}"),
                ));
            }
            let bytes = self.link_snapshot(native, id)?;
            write_new(&lookup.join(name.as_ref()), &bytes)?;
        }
        for (name, library) in &self.system_libraries {
            if bare_name(name) {
                write_new(&lookup.join(name), &library.bytes)?;
            }
        }
        Ok(())
    }

    pub(super) fn lookup_name(&self, id: NativeInputId) -> Cow<'_, str> {
        let name = &self.providers[&id].name;
        if bare_name(name) {
            Cow::Borrowed(name)
        } else {
            // A SONAME can itself be an absolute or $ORIGIN-relative path.
            Cow::Owned(format!("scoop-{id}.so"))
        }
    }

    fn link_snapshot<'a>(
        &self,
        native: &'a NativeInputs,
        id: NativeInputId,
    ) -> Result<Cow<'a, [u8]>, LinkError> {
        let file = &native.files[&id];
        let bytes = &file.bytes[file.slice.clone()];
        let aliases: BTreeMap<_, _> = self.edges[&id]
            .iter()
            .filter_map(|edge| {
                let name = self.lookup_name(edge.provider);
                (name != edge.name).then_some((edge.name.as_str(), name))
            })
            .collect();
        if aliases.is_empty() {
            return Ok(Cow::Borrowed(bytes));
        }
        aliases::link_view(bytes, &aliases).map(Cow::Owned)
    }
}
