//! Immutable direct package bindings shared by qualified source lookups.

use super::selector::{SelectorError, SelectorResult};
use super::*;
use crate::Lowerer;
use scoop_identity::{CanonicalIdentifier, PackagePath};

pub(super) type PublicImportSelections = Vec<Result<SelectorResult, SelectorError>>;
pub(super) type DirectPackageIndex = BTreeMap<PackagePath, Vec<DirectPackageBindings>>;

pub(super) type PackagePublicImports = BTreeMap<String, Vec<PackagePublicImport>>;

#[derive(Clone)]
pub(crate) struct PackagePublicImport {
    pub(crate) file: usize,
    pub(crate) span: ast::Span,
    pub(crate) binding: hir::DirectImportedTargetBinding,
}

pub(super) struct DirectPackageBindings {
    pub provider: scoop_identity::ConeIdentity,
    pub groups: Vec<hir::DirectNamedPublicBindingGroup>,
}

pub(crate) struct QualifiedPackagePrefix {
    pub(crate) current: Option<PackageId>,
    pub(crate) path: PackagePath,
}

impl QualifiedPackagePrefix {
    pub(crate) fn consumed(&self) -> usize {
        self.path.segments().len()
    }

    pub(crate) fn name(&self) -> String {
        self.path
            .segments()
            .iter()
            .map(|segment| segment.as_str())
            .collect::<Vec<_>>()
            .join(".")
    }
}

impl CurrentUnitImports {
    /// Select public dependency imports first so that every file sees the
    /// same package bindings. The file pass consumes these selections in
    /// source order, including failed selections and conflicting aliases.
    pub(super) fn select_public_imports(
        &mut self,
        lowerer: &mut Lowerer,
        files: &[ast::SourceHeaderInput<'_>],
        world: Option<&hir::ImportedSemanticWorld<'_>>,
    ) -> BTreeMap<usize, PublicImportSelections> {
        let mut selections = BTreeMap::<usize, PublicImportSelections>::new();
        let mut packages = HashMap::<PackageId, PackagePublicImports>::new();
        for (file, source) in files.iter().enumerate() {
            let Some(header) = source.complete() else {
                continue;
            };
            if !lowerer.source_is_current_cone(file) {
                continue;
            }
            for import in header.imports.iter().filter(|import| import.is_public()) {
                lowerer.current_file = file;
                let (path, name, span) = match import {
                    ast::ImportSyntax::Exact {
                        selector,
                        alias,
                        span,
                        ..
                    } => {
                        let name = alias.as_ref().map(|alias| &alias.name).unwrap_or_else(|| {
                            selector.segments().last().expect("non-empty selector")
                        });
                        (selector, Some(&name.text), *span)
                    }
                    ast::ImportSyntax::Star {
                        namespace, span, ..
                    } => (namespace, None, *span),
                };
                let selected = self.selector(lowerer, world, path, name.is_none());
                if let Ok(selection) = &selected
                    && let crate::namespace::TopLevelLookupLayer::CurrentPackage(package) =
                        lowerer.top_level_namespaces.source_namespace(file)
                {
                    let names = packages.entry(package).or_default();
                    let mut publish =
                        |name: &str, targets: &ast::NonEmptyVec<ImportedTargetBinding>| {
                            let bindings = names.entry(name.to_owned()).or_default();
                            bindings.extend(
                                targets
                                    .iter()
                                    .filter_map(ImportedTargetBinding::direct_binding)
                                    .cloned()
                                    .map(|binding| PackagePublicImport {
                                        file,
                                        span,
                                        binding,
                                    }),
                            );
                        };
                    match (selection, name) {
                        (SelectorResult::Targets(targets), Some(name)) => publish(name, targets),
                        (SelectorResult::Namespace { snapshot, .. }, None) => {
                            for (name, targets) in snapshot {
                                publish(name, targets);
                            }
                        }
                        _ => unreachable!("the selector shape matches its import"),
                    }
                }
                selections.entry(file).or_default().push(selected);
            }
        }
        self.public_imports = packages;
        selections
    }

    pub(crate) fn visible_public_imports<'a>(
        &'a self,
        lowerer: &'a Lowerer,
        package: Option<PackageId>,
        name: &str,
    ) -> impl Iterator<Item = &'a PackagePublicImport> {
        package
            .and_then(|package| self.public_imports.get(&package))
            .and_then(|names| names.get(name))
            .into_iter()
            .flatten()
            .filter(|import| lowerer.declaration_source_in_scope(import.file))
    }

    pub(super) fn collect_direct_packages(
        &mut self,
        world: Option<&hir::ImportedSemanticWorld<'_>>,
    ) {
        let mut packages = DirectPackageIndex::new();
        if let Some(world) = world {
            for path in world.direct_packages().paths() {
                let package = world
                    .direct_package(path)
                    .expect("an indexed package belongs to the same semantic world");
                let contributions = package
                    .provider_ids()
                    .map(|provider| DirectPackageBindings {
                        provider,
                        groups: package.snapshot_filtered(|candidate| candidate == provider),
                    })
                    .collect();
                // A package with only values still owns its prefix.
                packages.insert(path.clone(), contributions);
            }
        }
        self.direct_packages = std::sync::Arc::new(packages);
    }
}

impl Lowerer {
    pub(crate) fn package_import_layer(
        &self,
        package: &QualifiedPackagePrefix,
        name: &str,
        namespace: scoop_identity::BindingNamespace,
    ) -> ImportCandidateLayer {
        let bindings = self
            .imports
            .package_bindings(package.current, name)
            .into_iter()
            .filter(|id| {
                let binding = self.imports.binding(*id);
                self.declaration_source_in_scope(binding.file)
                    && binding.target.occupies_namespace(namespace)
            });
        let direct = self
            .imports
            .direct_packages
            .get(&package.path)
            .into_iter()
            .flatten()
            .filter(|contribution| self.dependency_in_source_scope(contribution.provider))
            .flat_map(|contribution| &contribution.groups)
            .filter(|group| group.namespace() == namespace && group.name().as_str() == name)
            .flat_map(|group| group.targets().iter().cloned());
        let reexports = self
            .imports
            .visible_public_imports(self, package.current, name)
            .map(|import| &import.binding)
            .filter(|binding| binding.binding_target().namespace() == namespace)
            .cloned();
        ImportCandidateLayer {
            kind: ImportLookupLayer::QualifiedPackage,
            bindings: self.imports.canonicalize(bindings),
            dependency_bindings: self
                .imports
                .canonicalize_dependencies(direct.chain(reexports)),
            suppressed_callables: Vec::new(),
            suppressed_values: Vec::new(),
        }
    }

    pub(crate) fn qualified_package_prefix<'a>(
        &self,
        path: impl IntoIterator<Item = &'a ast::Ident>,
    ) -> Option<QualifiedPackagePrefix> {
        let segments = path
            .into_iter()
            .map(|segment| {
                CanonicalIdentifier::new(&segment.text).expect("source identifiers are canonical")
            })
            .collect::<Vec<_>>();
        let (current, current_length) = self.top_level_namespaces.longest_package_prefix_names(
            self.current_file,
            segments.iter().map(CanonicalIdentifier::as_str),
        );
        let direct = (1..=segments.len()).rev().find_map(|length| {
            let prefix = PackagePath::from_segments(segments[..length].to_vec());
            self.imports
                .direct_packages
                .get_key_value(&prefix)
                .filter(|(_, contributions)| {
                    contributions
                        .iter()
                        .any(|contribution| self.dependency_in_source_scope(contribution.provider))
                })
                .map(|(path, _)| path)
        });
        if let Some(direct) = direct
            && direct.segments().len() >= current_length
        {
            return Some(QualifiedPackagePrefix {
                current: (direct.segments().len() == current_length).then_some(current),
                path: direct.clone(),
            });
        }
        (current_length != 0).then(|| QualifiedPackagePrefix {
            current: Some(current),
            path: PackagePath::from_segments(segments[..current_length].to_vec()),
        })
    }
}
