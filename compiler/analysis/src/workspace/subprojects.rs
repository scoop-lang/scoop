use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use scoop_manifest::{SourceSelection, SourceTarget};
use scoop_protocol::{CompilationPurpose, package::PackageMemberV1};

use super::{LoadError, ProjectConfiguration, package::PackageInputs};

pub(super) struct OpenMember {
    pub member: PackageMemberV1,
    pub directory: PathBuf,
    documents: Vec<PathBuf>,
}

impl OpenMember {
    fn new(member: PackageMemberV1, root: &Path) -> Result<Self, LoadError> {
        let directory = member
            .directory
            .to_path_buf()
            .map_err(|error| LoadError::new(scoop_source::DiagnosticCode::E2502, root, error))?;
        Ok(Self {
            member,
            directory,
            documents: Vec::new(),
        })
    }

    pub fn purposes(
        &self,
        configuration: &ProjectConfiguration,
        locked: Option<&[CompilationPurpose]>,
    ) -> Vec<CompilationPurpose> {
        use CompilationPurpose::{Production, Test};
        if let Some(purpose) = configuration.purpose {
            return vec![purpose];
        }
        if self.member.owner.is_none() {
            return locked.unwrap_or(&[Production]).to_vec();
        }
        let target = configuration.target.target().id();
        let mut production = false;
        let mut tests = false;
        for path in &self.documents {
            if path.extension().is_none_or(|ext| ext != "scoop") {
                continue;
            }
            let is_test = match &self.member.test_sources {
                SourceSelection::Default => path.starts_with(self.directory.join("tests")),
                SourceSelection::Explicit(entries) => entries.iter().any(|entry| {
                    entry.predicate().matches(target)
                        && path.starts_with(self.directory.join(entry.path().as_path()))
                }),
            };
            if is_test {
                tests = true;
            } else {
                production = true;
            }
        }
        match (production, tests) {
            (true, true) => vec![Production, Test],
            (_, true) => vec![Test],
            _ => vec![Production],
        }
    }
}

pub(super) fn open_members(
    members: impl Iterator<Item = PackageMemberV1>,
    documents: &BTreeSet<PathBuf>,
    package: &PackageInputs<'_>,
    configuration: &ProjectConfiguration,
    target: SourceTarget<'_>,
) -> Result<(Vec<OpenMember>, Vec<LoadError>), LoadError> {
    let mut ordinary = members
        .map(|member| OpenMember::new(member, &configuration.root))
        .collect::<Result<Vec<_>, _>>()?;
    for document in documents {
        if let Some(owner) = ordinary
            .iter_mut()
            .filter(|owner| document.starts_with(&owner.directory))
            .max_by_key(|owner| owner.directory.components().count())
        {
            owner.documents.push(document.clone());
        }
    }
    let mut pending: VecDeque<_> = ordinary.into_iter().map(|member| (member, true)).collect();
    let mut selected = Vec::new();
    let mut errors = Vec::new();
    while let Some((mut owner, initial)) = pending.pop_front() {
        let mut children = BTreeMap::<usize, Vec<PathBuf>>::new();
        owner.documents.retain(|path| {
            let relative = path
                .strip_prefix(&owner.directory)
                .expect("open document belongs to this member");
            let entry = owner
                .member
                .subprojects
                .iter()
                .enumerate()
                .filter(|(_, entry)| relative.starts_with(entry.path.as_path()))
                .max_by_key(|(_, entry)| entry.path.as_str().len());
            if let Some((index, entry)) = entry {
                if entry.matches(&target) {
                    children.entry(index).or_default().push(path.clone());
                }
                false
            } else {
                true
            }
        });
        for (index, documents) in children {
            let entry = &owner.member.subprojects[index];
            let root = owner.directory.join(entry.path.as_path());
            match package
                .subproject(&owner.member, entry, &owner.directory)
                .and_then(|member| OpenMember::new(member, &root))
            {
                Ok(mut member) => {
                    // File aliases use the physical directory in the PM response.
                    member.documents = documents
                        .into_iter()
                        .filter_map(|path| {
                            path.strip_prefix(&root)
                                .ok()
                                .map(|relative| member.directory.join(relative))
                        })
                        .collect();
                    pending.push_back((member, false));
                }
                Err(error) => errors.push(error),
            }
        }
        if initial || !owner.documents.is_empty() {
            selected.push(owner);
        }
    }
    Ok((selected, errors))
}
