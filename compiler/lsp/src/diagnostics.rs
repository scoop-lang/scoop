use lsp_server::{ErrorCode, ResponseError};
use lsp_types::{Diagnostic, Location, Uri};
use scoop_analysis::{
    AnalysisSnapshot, DeclarationAnalysisError, ProjectAnalysisError, SemanticSession, SourceId,
    SourceInput,
};

use crate::{convert, initialize::Settings};

pub(crate) fn collect(
    snapshot: &AnalysisSnapshot,
    source_id: SourceId,
    source: &SourceInput,
    uri: &Uri,
    settings: Settings,
    semantics: &mut SemanticSession,
) -> Result<Vec<Diagnostic>, ResponseError> {
    let parsed = source
        .parse()
        .map_err(|error| convert::error(ErrorCode::RequestFailed, error))?;
    let mut diagnostics = Vec::new();
    for diagnostic in parsed.diagnostics() {
        if let Some(diagnostic) =
            convert::diagnostic(&source.text, diagnostic, settings.encoding, |note| {
                let Some(span) = note.span() else {
                    return Ok(None);
                };
                Ok(Some(Location {
                    uri: uri.clone(),
                    range: convert::range(&source.text, span, settings.encoding)?,
                }))
            })?
        {
            diagnostics.push(diagnostic);
        }
    }
    let semantic = semantic(snapshot, source_id, semantics)?;
    for diagnostic in &semantic {
        if let Some(diagnostic) =
            convert::diagnostic(&source.text, diagnostic, settings.encoding, |note| {
                let Some((note_source, note_span)) = note.source().zip(note.span()) else {
                    return Ok(None);
                };
                let Some(project) = snapshot.workspace.project_for_source(source_id) else {
                    return Ok(None);
                };
                convert::location(
                    snapshot,
                    project,
                    &scoop_hir::SemanticSourceLocation {
                        source: note_source.clone(),
                        span: note_span,
                    },
                    settings,
                )
            })?
        {
            diagnostics.push(diagnostic);
        }
    }
    diagnostics.sort_by(|a, b| {
        a.range
            .start
            .cmp(&b.range.start)
            .then(a.range.end.cmp(&b.range.end))
            .then(a.message.cmp(&b.message))
    });
    diagnostics.dedup();
    Ok(diagnostics)
}

pub(crate) fn semantic(
    snapshot: &AnalysisSnapshot,
    source_id: SourceId,
    semantics: &mut SemanticSession,
) -> Result<Vec<scoop_source::SourceDiagnostic>, ResponseError> {
    semantic_result(semantics.diagnostics(snapshot, source_id))
}

fn semantic_result(
    result: Result<Vec<scoop_source::SourceDiagnostic>, ProjectAnalysisError>,
) -> Result<Vec<scoop_source::SourceDiagnostic>, ResponseError> {
    match result {
        Ok(diagnostics) => Ok(diagnostics),
        Err(
            ProjectAnalysisError::ConfigurationUnavailable
            | ProjectAnalysisError::SourceDependencyUnavailable { .. },
        ) => Ok(Vec::new()),
        Err(
            ProjectAnalysisError::Cancelled
            | ProjectAnalysisError::Declarations(DeclarationAnalysisError::Cancelled),
        ) => Err(convert::error(
            ErrorCode::RequestCanceled,
            "analysis revision changed",
        )),
        Err(ProjectAnalysisError::Internal { code, message }) => Err(ResponseError {
            code: ErrorCode::InternalError as i32,
            message,
            data: Some(serde_json::json!({"code": code})),
        }),
        Err(
            ProjectAnalysisError::Artifact(message) | ProjectAnalysisError::Dependency(message),
        ) => Err(convert::error(ErrorCode::RequestFailed, message)),
        Err(error) => Err(convert::error(
            ErrorCode::RequestFailed,
            format!("{error:?}"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_internal_diagnostic_keeps_its_identifier_and_stops_analysis() {
        let error = semantic_result(Err(ProjectAnalysisError::Internal {
            code: scoop_source::DiagnosticCode::ICE0501.into(),
            message: "invalid HIR".into(),
        }))
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::InternalError as i32);
        assert_eq!(error.message, "invalid HIR");
        assert_eq!(error.data.unwrap()["code"], "ICE0501");
        assert_eq!(
            convert::error(ErrorCode::InternalError, "query")
                .data
                .unwrap()["code"],
            "ICE2502"
        );
    }
}
