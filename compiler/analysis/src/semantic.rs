//! Worker-owned semantic results for the selected project inputs.

use std::rc::Rc;

use scoop_hir_lower::DeclarationAnalysis;
use scoop_identity::ConeIdentity;

use crate::{AnalysisSnapshot, Cancelled, DeclarationAnalysisError, SourceId};

mod call_hierarchy;
pub use call_hierarchy::{CallHierarchyDirection, CallHierarchyRelation};
mod change_signature;
pub use change_signature::{ParameterChange, SignaturePreparation};
mod dependencies;
mod diagnostics;
mod documentation;
mod extract_alias;
mod extract_declaration;
pub use extract_declaration::DeclarationExtraction;
mod extract_local;
mod implementations;
pub use implementations::{MemberHierarchy, MemberImplementationSearch, TypeImplementationSearch};
mod inline_function;
mod inline_local;
mod member_refactor;
pub use member_refactor::MemberRefactoring;
mod move_declaration;
mod organize_imports;
mod project;
mod references;
pub use references::ReferenceSearch;
mod rename;
pub use rename::{RenameError, RenamePreparation};
mod safe_delete;
pub use safe_delete::SafeDelete;
mod sources;
mod type_hierarchy;
pub use type_hierarchy::{TypeHierarchyDirection, TypeHierarchyNode, TypeHierarchyOrigin};

/// A single consumer revision, including optional source-provider documentation.
pub struct ExportView<'a> {
    pub world: scoop_hir::ImportedSemanticWorld<'a>,
    pub analysis: &'a mut DeclarationAnalysis,
    pub documentation: &'a std::collections::BTreeMap<
        ConeIdentity,
        std::sync::Arc<scoop_hir::SemanticDocumentation>,
    >,
}

#[derive(Clone, Debug)]
pub enum ProjectAnalysisError {
    Cancelled,
    MissingSource(SourceId),
    ConfigurationUnavailable,
    Internal {
        code: scoop_source::DiagnosticIdentifier,
        message: String,
    },
    SourceDependencyUnavailable {
        cone: ConeIdentity,
        diagnostics: Vec<scoop_source::SourceDiagnostic>,
    },
    Artifact(String),
    Dependency(String),
    Declarations(DeclarationAnalysisError),
}

impl ProjectAnalysisError {
    fn is_cancelled(&self) -> bool {
        matches!(
            self,
            Self::Cancelled | Self::Declarations(DeclarationAnalysisError::Cancelled)
        )
    }
}

impl From<Cancelled> for ProjectAnalysisError {
    fn from(_: Cancelled) -> Self {
        Self::Cancelled
    }
}

/// Each selected project and Cone retains its own current semantic arena.
#[derive(Default)]
pub struct SemanticSession {
    projects: Vec<project::ProjectSemantics>,
}

impl SemanticSession {
    fn for_edits(&self) -> Self {
        Self {
            projects: self
                .projects
                .iter()
                .map(project::ProjectSemantics::for_edits)
                .collect(),
        }
    }

    /// Current input hosts remain shared as additional bodies are queried on demand.
    pub fn compiler_inputs(
        &self,
        snapshot: &AnalysisSnapshot,
    ) -> Vec<std::sync::Arc<scoop_toolchain::CompileTimeInputs>> {
        self.projects
            .iter()
            .filter(|cached| snapshot.workspace.projects.contains(&cached.input))
            .flat_map(project::ProjectSemantics::compiler_inputs)
            .cloned()
            .collect()
    }

    pub fn declarations(
        &mut self,
        snapshot: &AnalysisSnapshot,
        source: SourceId,
        is_cancelled: impl Fn() -> bool + 'static,
    ) -> Result<Option<&mut DeclarationAnalysis>, &ProjectAnalysisError> {
        if snapshot.check_cancelled().is_err() || is_cancelled() {
            return Err(&ProjectAnalysisError::Cancelled);
        }
        let Some(project) = snapshot.workspace.project_for_source(source) else {
            return Ok(None);
        };
        let (current, _) = project
            .source_cone(source)
            .expect("the selected project contains the source");
        let revision = snapshot.clone();
        let check: Rc<dyn Fn() -> bool> =
            Rc::new(move || is_cancelled() || revision.check_cancelled().is_err());
        self.project_declarations(snapshot, project, current, check)
            .map(Some)
    }

    /// Borrow both views of the same source revision without loading the providers again.
    pub fn export_view(
        &mut self,
        snapshot: &AnalysisSnapshot,
        source: SourceId,
        is_cancelled: impl Fn() -> bool + 'static,
    ) -> Result<ExportView<'_>, ProjectAnalysisError> {
        self.declarations(snapshot, source, is_cancelled)
            .map_err(Clone::clone)?
            .ok_or(ProjectAnalysisError::ConfigurationUnavailable)?;
        let project = snapshot
            .workspace
            .project_for_source(source)
            .expect("analyzed project");
        let (current, _) = project.source_cone(source).expect("analyzed source");
        self.projects
            .iter_mut()
            .find(|cached| cached.input == *project)
            .expect("analyzed project")
            .export_view(current)
    }

    fn project_declarations(
        &mut self,
        snapshot: &AnalysisSnapshot,
        project: &crate::ProjectInput,
        current: ConeIdentity,
        check: Rc<dyn Fn() -> bool>,
    ) -> Result<&mut DeclarationAnalysis, &ProjectAnalysisError> {
        self.projects
            .retain(|cached| snapshot.workspace.projects.contains(&cached.input));
        let index = match self
            .projects
            .iter()
            .position(|cached| cached.input == *project)
        {
            Some(index) => index,
            None => {
                let state = project::ProjectSemantics::new(project.clone(), &check)
                    .map_err(|_| &ProjectAnalysisError::Cancelled)?;
                if check() {
                    return Err(&ProjectAnalysisError::Cancelled);
                }
                self.projects.push(state);
                self.projects.len() - 1
            }
        };
        self.projects[index].declarations(snapshot, current, check)
    }
}
