use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{raw::RawSubproject, *};
use scoop_source::DiagnosticCode::{E2009, E2013, E2018};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SubprojectRole {
    Example,
    TestCone,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Subproject {
    pub role: SubprojectRole,
    pub name: String,
    pub path: ConeRelativePath,
    pub when: Option<crate::TargetCondition>,
    pub span: Range<usize>,
}

impl Subproject {
    pub fn matches(&self, target: &crate::SourceTarget<'_>) -> bool {
        self.when.as_ref().is_none_or(|when| when.matches(target))
    }
}

pub(crate) fn parse(
    examples: Option<Vec<RawSubproject>>,
    tests: Option<Vec<RawSubproject>>,
    has_cone: bool,
    catalog: &[crate::SourceTarget<'_>],
    schema: Range<usize>,
) -> Result<Vec<Subproject>, ManifestParseError> {
    if !has_cone && (examples.is_some() || tests.is_some()) {
        return Err(invalid(E2009, "subprojects require a parent Cone", schema));
    }
    let mut paths = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut result = Vec::new();
    for (role, entries) in [
        (SubprojectRole::Example, examples),
        (SubprojectRole::TestCone, tests),
    ] {
        for entry in entries.into_iter().flatten() {
            let path = parse::relative(entry.path)?;
            if path.value.as_str() == "." || !paths.insert(path.value.clone()) {
                return Err(invalid(
                    E2018,
                    "subproject requires a distinct child directory",
                    path.span,
                ));
            }
            let name = match entry.name {
                Some(name) => {
                    let value = name.get_ref();
                    if value.is_empty()
                        || value.contains(['/', '\\', '\0'])
                        || matches!(value.as_str(), "." | "..")
                    {
                        return Err(invalid(
                            E2018,
                            "subproject name must be a single nonempty path segment",
                            name.span(),
                        ));
                    }
                    name.into_inner()
                }
                None => path.value.as_str().rsplit('/').next().unwrap().to_owned(),
            };
            if !names.insert((role, name.clone())) {
                return Err(invalid(
                    E2018,
                    format!("duplicate subproject name {name:?}"),
                    path.span,
                ));
            }
            let when = entry
                .when
                .map(|when| {
                    when.get_ref()
                        .validate(catalog)
                        .map_err(|message| invalid(E2013, message, when.span()))?;
                    Ok::<_, ManifestParseError>(when.into_inner())
                })
                .transpose()?;
            result.push(Subproject {
                role,
                name,
                path: path.value,
                when,
                span: path.span,
            });
        }
    }
    Ok(result)
}
