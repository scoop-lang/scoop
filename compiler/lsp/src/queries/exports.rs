//! Source-level function exports for code generators, resolved from a consumer.
use lsp_server::{ErrorCode, ResponseError};
use scoop_analysis::{
    AnalysisSnapshot, Cancellation, ProjectAnalysisError, ProjectInput, SemanticSession, SourceId,
};
use scoop_hir::{self as hir, DirectNamespaceLookupError as Lookup};
use scoop_hir_lower::DeclarationAnalysis;
use scoop_identity::{
    BindableEntity, BindingNamespace, CallableTemplateOrigin, CanonicalIdentifier, ConeIdentity,
    PackagePath,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::semantic;
use crate::{convert, initialize::Settings};
mod signature;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Params {
    pub text_document: lsp_types::TextDocumentIdentifier,
    provider: String,
    #[serde(default)]
    names: Vec<String>,
    package: Option<String>,
}

fn failed(message: impl ToString) -> ResponseError {
    convert::error(ErrorCode::RequestFailed, message)
}

fn segments(path: &str) -> Result<Vec<CanonicalIdentifier>, ResponseError> {
    path.split('.')
        .map(|name| {
            CanonicalIdentifier::new(name).map_err(|_| {
                convert::error(
                    ErrorCode::InvalidParams,
                    format!("invalid export path {path:?}"),
                )
            })
        })
        .collect()
}

fn package_name(path: &PackagePath) -> String {
    path.segments()
        .iter()
        .map(CanonicalIdentifier::as_str)
        .collect::<Vec<_>>()
        .join(".")
}

fn coordinate(project: &ProjectInput, id: ConeIdentity) -> Result<String, ResponseError> {
    project
        .cones
        .get(&id)
        .map(|c| c.coordinate().to_string())
        .ok_or_else(|| failed(format!("missing Cone {id} in export graph")))
}

pub(crate) fn query(
    snapshot: &AnalysisSnapshot,
    source: SourceId,
    params: Params,
    settings: Settings,
    semantics: &mut SemanticSession,
    cancellation: &Cancellation,
) -> Result<Value, ResponseError> {
    if let Some(package) = &params.package {
        if !params.names.is_empty() {
            return Err(convert::error(
                ErrorCode::InvalidParams,
                "names and package are mutually exclusive",
            ));
        }
        if !package.is_empty() {
            segments(package)?;
        }
    }
    let project = snapshot
        .workspace
        .project_for_source(source)
        .ok_or_else(|| failed("exports require a consumer project"))?;
    let (consumer, _) = project
        .source_cone(source)
        .ok_or_else(|| failed("missing consumer source"))?;
    let requested = cancellation.clone();
    let (world, analysis) = semantics
        .export_view(snapshot, source, move || requested.check().is_err())
        .map_err(|error| match error {
            ProjectAnalysisError::Cancelled
            | ProjectAnalysisError::Declarations(
                scoop_analysis::DeclarationAnalysisError::Cancelled,
            ) => semantic::cancelled(),
            ProjectAnalysisError::Artifact(message) | ProjectAnalysisError::Dependency(message) => {
                failed(message)
            }
            ProjectAnalysisError::Internal { code, message } => {
                failed(format!("{code}: {message}"))
            }
            _ => failed("consumer or dependency analysis unavailable; see project diagnostics"),
        })?;
    let provider = world
        .direct_providers()
        .map(|p| p.id())
        .find(|id| project.cones[id].coordinate().to_string() == params.provider)
        .ok_or_else(|| {
            failed(format!(
                "{} is not a direct dependency of {}",
                params.provider,
                project.cones[&consumer].coordinate()
            ))
        })?;
    let mut view = View {
        project,
        snapshot,
        analysis,
        settings,
        cancellation,
    };
    let mut items = Vec::new();
    if params.names.is_empty() {
        for path in world.direct_packages().paths() {
            view.check()?;
            let package = package_name(path);
            if params
                .package
                .as_ref()
                .is_some_and(|filter| filter != &package)
            {
                continue;
            }
            let groups = world
                .direct_package(path)
                .expect("indexed package")
                .snapshot_filtered(|id| id == provider);
            for group in groups {
                if group.namespace() != BindingNamespace::Value {
                    continue;
                }
                let name = group.name().as_str();
                let full = if package.is_empty() {
                    name.to_owned()
                } else {
                    format!("{package}.{name}")
                };
                let candidates = view.candidates(&world, group.targets().iter())?;
                if !candidates.is_empty() {
                    items.push(json!({"path":full,"candidates":candidates}));
                }
            }
        }
    } else {
        for path in params.names {
            view.check()?;
            let candidates = match world.resolve_provider_export(
                provider,
                &segments(&path)?,
                BindingNamespace::Value,
            ) {
                Ok(group) => view.candidates(&world, group.targets())?,
                Err(
                    Lookup::NoVisiblePackage
                    | Lookup::ExpectedBindingAfterPackage
                    | Lookup::MissingBinding { .. }
                    | Lookup::NotStaticOwner { .. },
                ) => Vec::new(),
                Err(error) => return Err(failed(format!("cannot resolve {path}: {error}"))),
            };
            items.push(json!({"path":path,"candidates":candidates}));
        }
    }
    Ok(
        json!({"schema":1,"consumer":coordinate(project,consumer)?,"provider":params.provider,
        "target":project.configuration.target.canonical_triple(),"items":items}),
    )
}

struct View<'a> {
    project: &'a ProjectInput,
    snapshot: &'a AnalysisSnapshot,
    analysis: &'a mut DeclarationAnalysis,
    settings: Settings,
    cancellation: &'a Cancellation,
}

impl View<'_> {
    fn check(&self) -> Result<(), ResponseError> {
        self.cancellation
            .check()
            .and_then(|_| self.snapshot.check_cancelled())
            .map_err(|_| semantic::cancelled())
    }

    fn candidates<'b>(
        &mut self,
        world: &hir::ImportedSemanticWorld,
        bindings: impl Iterator<Item = &'b hir::DirectImportedTargetBinding>,
    ) -> Result<Vec<Value>, ResponseError> {
        use hir::{DefaultCallableDeclarationV1 as D, PublicDeclarationOwnerV1 as Owner};
        let mut candidates = Vec::new();
        for binding in bindings {
            self.check()?;
            let (kind, id, callable, origin) = match binding.target().persistent() {
                BindableEntity::Function(id) => (
                    "function",
                    id.to_string(),
                    D::Function(id),
                    CallableTemplateOrigin::Function(id),
                ),
                BindableEntity::GenericFunction(id) => (
                    "genericFunction",
                    id.to_string(),
                    D::GenericFunction(id),
                    CallableTemplateOrigin::GenericFunction(id),
                ),
                _ => continue,
            };
            let owner = match world
                .callable(origin)
                .ok_or_else(|| failed("missing exported callable"))?
                .record()
                .owner()
            {
                Owner::TopLevel => json!({"kind":"topLevel"}),
                Owner::Extension => json!({"kind":"extension"}),
                Owner::Nominal(id) => {
                    json!({"kind":"nominal","declaration":signature::nominal_id(id)})
                }
            };
            let mut routes = Vec::new();
            for source in binding.sources() {
                let mut route = Vec::new();
                for &hop in source.route().hops() {
                    let key = world
                        .route_binding(hop)
                        .ok_or_else(|| failed("missing export route binding"))?
                        .key();
                    route.push(json!({"cone":coordinate(self.project,hop.exporter())?,"id":hop.binding().to_string(),
                        "package":package_name(key.package()),"name":key.name().as_str()}));
                }
                routes.push(route);
            }
            let s = self
                .analysis
                .imported_signature(callable)
                .map_err(|e| failed(format!("{}: {}", e.code, e.message)))?
                .ok_or_else(|| failed("unavailable exported function signature"))?;
            let mut value = signature::describe(self.project, self.analysis, &s)?;
            value["id"] = json!(id);
            value["kind"] = json!(kind);
            value["owner"] = owner;
            value["routes"] = json!(routes);
            value["declaringCone"] = json!(coordinate(self.project, s.origin.source.cone())?);
            value["location"] = json!(convert::definition_location(
                self.snapshot,
                self.project,
                &s.origin,
                self.settings
            )?);
            candidates.push(value);
        }
        Ok(candidates)
    }
}
