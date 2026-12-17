//! Native source configuration; filesystem checks follow target selection.

use crate::ConditionalSourcePath;
use scoop_identity::TargetProfileId;
use std::path::{Path, PathBuf};

mod flags;
mod include;
mod language;
mod libraries;
mod parse;
mod swift;

pub use flags::{NativeCompileFlag, NativeIncludeFlag};
pub use include::NativeIncludePath;
pub use language::NativeSourceLanguage;
pub use libraries::NativeLibrary;
pub(crate) use parse::RawNativeConfig;
pub use swift::{SwiftLibrary, SwiftLibraryFormat, SwiftLinkage};

#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NativeConfig {
    sources: Vec<ConditionalSourcePath>,
    include: Vec<include::ConditionalInclude>,
    c_flags: Vec<NativeCompileFlag>,
    cxx_flags: Vec<NativeCompileFlag>,
    objc_flags: Vec<NativeCompileFlag>,
    cxx: crate::TargetPredicate,
    libraries: Vec<NativeLibrary>,
    swift: Vec<SwiftLibrary>,
}

impl NativeConfig {
    pub fn has_inputs(&self, target: TargetProfileId) -> bool {
        self.sources
            .iter()
            .any(|source| source.predicate().matches(target))
            || self
                .libraries
                .iter()
                .any(|library| library.predicate.matches(target))
            || self.swift_libraries(target).next().is_some()
            || self.cxx(target)
    }

    pub fn swift_libraries(&self, target: TargetProfileId) -> impl Iterator<Item = &SwiftLibrary> {
        self.swift
            .iter()
            .filter(move |library| library.predicate().matches(target))
    }

    /// The compiler consumes logical native requirements, never external build recipes.
    pub fn compiler_projection(&self) -> Self {
        let mut projected = self.clone();
        projected
            .libraries
            .extend(self.swift.iter().map(SwiftLibrary::requirement));
        for library in &mut projected.libraries {
            library.files.clear();
        }
        projected.swift.clear();
        projected
    }

    pub fn sources(&self) -> &[ConditionalSourcePath] {
        &self.sources
    }

    pub fn includes(&self, target: TargetProfileId) -> impl Iterator<Item = &NativeIncludePath> {
        self.include
            .iter()
            .filter(move |entry| entry.predicate.matches(target))
            .map(|entry| &entry.path)
    }

    pub fn include_paths<'a>(
        &'a self,
        target: TargetProfileId,
        cone_root: &'a Path,
        target_root: &'a Path,
    ) -> impl Iterator<Item = PathBuf> + 'a {
        self.includes(target)
            .map(|entry| entry.resolve(cone_root, target_root))
    }

    pub fn c_flags(&self) -> &[NativeCompileFlag] {
        &self.c_flags
    }

    pub fn cxx_flags(&self) -> &[NativeCompileFlag] {
        &self.cxx_flags
    }

    pub fn objc_flags(&self) -> &[NativeCompileFlag] {
        &self.objc_flags
    }

    pub fn cxx(&self, target: TargetProfileId) -> bool {
        self.cxx.matches(target)
    }
}

#[cfg(test)]
mod tests;
