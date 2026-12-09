use super::*;
use scoop_manifest::package::PublishConfig;
use std::{collections::BTreeSet, path::Component};

pub(super) struct Files {
    pub entries: BTreeMap<PathBuf, PathBuf>,
    root: PathBuf,
    mappings: Vec<(PathBuf, PathBuf)>,
    omitted: BTreeSet<PathBuf>,
    output: PathBuf,
}

fn normalized(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in dunce::simplified(path).components() {
        match part {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            _ => result.push(part.as_os_str()),
        }
    }
    result
}

impl Files {
    pub fn collect(member: &WorkspaceMember, output: &Path) -> PmResult<Self> {
        let root = normalized(&member.directory);
        let output = normalized(output);
        let output = match output.parent() {
            Some(target_dir) if target_dir.starts_with(&root) && target_dir != root => {
                target_dir.to_owned()
            }
            _ => output,
        };
        let PublishConfig {
            include,
            exclude,
            files,
        } = &member.document.publish;
        let omitted = exclude.iter().map(|p| normalized(p.as_path())).collect();
        let mut result = Self {
            entries: BTreeMap::new(),
            root: root.clone(),
            mappings: Vec::new(),
            omitted,
            output,
        };
        let mut selected = BTreeSet::new();
        if let Some(list) = include {
            selected.extend(list.iter().map(|p| normalized(p.as_path())));
        } else {
            selected.insert(PathBuf::new());
        }
        let mut visited = BTreeSet::new();
        for path in selected {
            result.walk(&root.join(&path), &path, &mut visited, false)?;
        }
        for file in files {
            let from = normalized(&root.join(&file.from));
            let to = normalized(file.to.as_path());
            if to.as_os_str().is_empty()
                || result.excluded(&to)
                || to == Path::new("Cone.toml")
                || result
                    .mappings
                    .iter()
                    .any(|(_, dest)| dest.starts_with(&to) || to.starts_with(dest))
                || result.entries.keys().any(|entry| entry.starts_with(&to))
                || to
                    .ancestors()
                    .skip(1)
                    .filter_map(|dir| result.entries.get(dir))
                    .any(|p| p.is_file())
            {
                return Err(error(format!(
                    "conflicting or excluded publish.files destination {}",
                    to.display()
                )));
            }
            result.walk(&from, &to, &mut visited, true)?;
            if result.mappings.iter().any(|(src, _)| src == &from) {
                return Err(error(format!(
                    "ambiguous publish.files source {}",
                    from.display()
                )));
            }
            result.mappings.push((from, to));
        }
        if result.excluded(Path::new("Cone.toml")) {
            return Err(error("publish.exclude excludes Cone.toml"));
        }
        result.entries.remove(Path::new("Cone.toml"));
        Ok(result)
    }

    fn excluded(&self, path: &Path) -> bool {
        path.components().any(|part| {
            matches!(
                part.as_os_str().to_str(),
                Some(".git" | ".scoop" | "target" | "Cone.lock" | ".build")
            )
        }) || self.omitted.iter().any(|omit| path.starts_with(omit))
    }

    fn walk(
        &mut self,
        input: &Path,
        dest: &Path,
        parents: &mut BTreeSet<PathBuf>,
        mapped: bool,
    ) -> PmResult<()> {
        if self.excluded(dest) || input.starts_with(&self.output) {
            return Ok(());
        }
        let metadata = fs::metadata(input).map_err(|e| PmError::io(input, e))?;
        if !metadata.is_file() && !metadata.is_dir() {
            return Err(error(format!(
                "unsupported package input {}",
                input.display()
            )));
        }
        if !dest.as_os_str().is_empty()
            && let Some(previous) = self.entries.insert(dest.to_owned(), input.to_owned())
        {
            if !mapped && previous == input {
                return Ok(());
            }
            return Err(error(format!(
                "duplicate archive member {}",
                dest.display()
            )));
        }
        if metadata.is_dir() {
            let resolved = dunce::canonicalize(input).map_err(|e| PmError::io(input, e))?;
            if !parents.insert(resolved.clone()) {
                return Err(error(format!(
                    "package directory traversal cycle at {}",
                    input.display()
                )));
            }
            for item in fs::read_dir(input).map_err(|e| PmError::io(input, e))? {
                let item = item.map_err(|e| PmError::io(input, e))?;
                self.walk(&item.path(), &dest.join(item.file_name()), parents, mapped)?;
            }
            parents.remove(&resolved);
        }
        Ok(())
    }

    pub fn portable_path(&self, value: &str) -> PmResult<String> {
        let input = Path::new(value);
        if input.is_absolute() || value.contains('\\') || value.as_bytes().get(1) == Some(&b':') {
            return Err(error(format!(
                "package input requires a portable relative path: {value}"
            )));
        }
        let absolute = normalized(&self.root.join(input));
        let mapped = self
            .mappings
            .iter()
            .filter(|(src, _)| absolute.starts_with(src))
            .max_by_key(|(src, _)| src.components().count());
        let dest = match mapped {
            Some((src, to)) => {
                normalized(&to.join(absolute.strip_prefix(src).expect("matching mapping")))
            }
            None => absolute
                .strip_prefix(&self.root)
                .map_err(|_| {
                    error(format!(
                        "package input {value} requires a publish.files mapping"
                    ))
                })?
                .to_owned(),
        };
        if dest.as_os_str().is_empty() {
            return Ok(".".into());
        }
        if !self.entries.contains_key(&dest) && !self.entries.keys().any(|p| p.starts_with(&dest)) {
            return Err(error(format!(
                "package input {value} is missing or excluded at {}",
                dest.display()
            )));
        }
        dest.to_str()
            .map(|s| s.replace(std::path::MAIN_SEPARATOR, "/"))
            .ok_or_else(|| error(format!("package path is not UTF-8: {}", dest.display())))
    }
}
