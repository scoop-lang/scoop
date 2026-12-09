use std::collections::BTreeMap;

use scoop_identity::{
    CanonicalNativeLibraryName, CborIdentityRecord, NativeLibraryGrouping, NativeLibraryKind,
    NativeLinkRequirementId, NativeLinkRequirementKey, TargetProfileId, TargetProfileWireId,
};
use serde::Deserialize;
use toml::Spanned;

use super::NativeConfig;
use crate::{ConeRelativePath, ManifestParseError, ManifestParseErrorKind, TargetPredicate};

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NativeLibrary {
    #[serde(with = "crate::serde_record::library_name")]
    pub(super) name: CanonicalNativeLibraryName,
    #[serde(with = "crate::serde_record::LibraryKind")]
    pub(super) kind: NativeLibraryKind,
    pub(super) predicate: TargetPredicate,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) files: BTreeMap<String, ConeRelativePath>,
}

impl NativeConfig {
    pub fn static_files<'a>(
        &'a self,
        triple: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a ConeRelativePath)> {
        self.libraries.iter().filter_map(move |library| {
            library
                .files
                .get(triple)
                .map(|path| (library.name.as_str(), path))
        })
    }

    /// Regular files to deliver in each target archive.
    pub fn archive_members(
        &self,
    ) -> BTreeMap<String, std::collections::BTreeSet<std::path::PathBuf>> {
        let mut targets = BTreeMap::new();
        for library in &self.libraries {
            for (triple, path) in &library.files {
                targets
                    .entry(triple.clone())
                    .or_insert_with(std::collections::BTreeSet::new)
                    .insert(path.as_path().to_owned());
            }
        }
        targets
    }

    pub fn library_requirements(
        &self,
        target: TargetProfileId,
    ) -> Result<
        Vec<CborIdentityRecord<NativeLinkRequirementId, NativeLinkRequirementKey>>,
        scoop_wire::HashError,
    > {
        let mut selected = BTreeMap::new();
        let swift = self
            .swift_libraries(target)
            .map(super::SwiftLibrary::requirement);
        for library in self
            .libraries
            .iter()
            .filter(|library| library.predicate.matches(target))
            .cloned()
            .chain(swift)
        {
            let record = CborIdentityRecord::<NativeLinkRequirementId, _>::from_key(
                NativeLinkRequirementKey::for_target(
                    TargetProfileWireId::new(target),
                    library.name.clone(),
                    library.kind,
                    NativeLibraryGrouping::Independent,
                ),
            )?;
            selected.insert(record.id(), record);
        }
        Ok(selected.into_values().collect())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawNativeLibrary {
    name: Spanned<String>,
    kind: Option<Spanned<String>>,
    when: Option<BTreeMap<String, Spanned<toml::Value>>>,
    files: Option<Spanned<BTreeMap<String, Spanned<String>>>>,
}

fn parse(
    raw: RawNativeLibrary,
    catalog: &[crate::SourceTarget<'_>],
    supported: Option<&[String]>,
) -> Result<NativeLibrary, ManifestParseError> {
    let name = CanonicalNativeLibraryName::new(raw.name.get_ref())
        .map_err(|reason| error(&raw.name, reason))?;
    let kind = match raw.kind.as_ref().map(|kind| kind.get_ref().as_str()) {
        None | Some("default") => NativeLibraryKind::TargetDefault,
        Some("dynamic") => NativeLibraryKind::Dynamic,
        Some("static") => NativeLibraryKind::StaticArchive,
        Some("framework") => NativeLibraryKind::Framework,
        Some(_) => {
            return Err(error(
                raw.kind.as_ref().expect("explicit kind"),
                "expected default, dynamic, static or framework",
            ));
        }
    };
    let predicate = crate::selection::parse_predicate(raw.when, catalog)?;
    let mut files = BTreeMap::new();
    if let Some(mapping) = raw.files {
        if kind != NativeLibraryKind::StaticArchive {
            return Err(error(&raw.name, "files requires kind = static"));
        }
        if mapping.get_ref().is_empty() {
            return Err(error(&raw.name, "files must contain at least one target"));
        }
        let mut remaining = mapping.into_inner();
        for target in catalog.iter().filter(|target| {
            predicate.matches(target.id)
                && supported.is_none_or(|names| names.iter().any(|name| name == target.triple))
        }) {
            let value = remaining.remove(target.triple).ok_or_else(|| {
                error(
                    &raw.name,
                    format!("missing static library file for {}", target.triple),
                )
            })?;
            let path =
                ConeRelativePath::new(value.get_ref()).map_err(|reason| error(&value, reason))?;
            if path.as_str() == "." {
                return Err(error(&value, "expected a file under the Cone root"));
            }
            files.insert(target.triple.to_owned(), path);
        }
        if let Some((triple, value)) = remaining.first_key_value() {
            return Err(error(
                value,
                format!("unexpected static library target {triple:?}"),
            ));
        }
    }
    Ok(NativeLibrary {
        name,
        kind,
        predicate,
        files,
    })
}

pub(super) fn parse_all(
    rows: Vec<RawNativeLibrary>,
    catalog: &[crate::SourceTarget<'_>],
    supported: Option<&[String]>,
) -> Result<Vec<NativeLibrary>, ManifestParseError> {
    let mut bindings = BTreeMap::new();
    rows.into_iter()
        .map(|row| {
            let name = row.name.clone();
            let library = parse(row, catalog, supported)?;
            for (triple, path) in &library.files {
                if let Some(previous) =
                    bindings.insert((triple.clone(), library.name.clone()), path.clone())
                    && previous != *path
                {
                    return Err(error(
                        &name,
                        format!(
                            "conflicting files for {triple}: {} and {}",
                            previous.as_str(),
                            path.as_str()
                        ),
                    ));
                }
            }
            Ok(library)
        })
        .collect()
}

fn error(value: &Spanned<String>, reason: impl std::fmt::Display) -> ManifestParseError {
    ManifestParseError::new(
        ManifestParseErrorKind::InvalidNative(
            scoop_source::DiagnosticCode::E2017,
            format!("invalid native library {:?}: {reason}", value.get_ref()),
        ),
        Some(value.span()),
    )
}
