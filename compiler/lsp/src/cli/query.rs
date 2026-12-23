use super::error::{QueryError, QueryResult};
use scoop_source::DiagnosticCode as C;
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

use lsp_types::{DiagnosticSeverity, LogMessageParams, PublishDiagnosticsParams};
use serde::Serialize;
use serde_json::{Value, json};

use super::{Document, Query, QueryKind, client::Client};

pub(super) fn member_type(input: &str) -> Result<Value, String> {
    if let Some((kind @ ("type" | "genericType"), id)) = input.split_once(':') {
        return Ok(json!({"kind":kind,"id":id}));
    }
    serde_json::from_str(input).map_err(|e| format!("invalid nominal type JSON: {e}"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Output {
    schema: u32,
    kind: &'static str,
    pub query: &'static str,
    pub status: &'static str,
    position_encoding: &'static str,
    range_base: u32,
    pub result: Value,
    pub diagnostics: Vec<PublishDiagnosticsParams>,
    pub messages: Vec<LogMessageParams>,
}

enum PreparedQuery<'a> {
    Capabilities,
    WorkspaceSymbols(&'a str),
    Document {
        uri: String,
        text: String,
        manifest: bool,
        method: &'static str,
        params: Value,
    },
}

pub(super) fn execute(query: &Query) -> QueryResult<Output> {
    let (root, request) = query.kind.prepare(&query.project)?;
    let mut client = Client::start()?;
    let initialized = client.request("initialize", json!({
        "processId": std::process::id(),
        "capabilities": {
            "general": {"positionEncodings": [query.position_encoding.name()]},
            "workspace": {"workspaceEdit": {"documentChanges": true}},
            "textDocument": {
                "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
                "codeAction": {"codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}}}
            }
        },
        "workspaceFolders": root.as_ref().map(|path| file_uri(path).map(|uri| vec![json!({"uri": uri, "name": path.display().to_string()})])).transpose()?,
        "initializationOptions": {
            "target": query.target,
            "sysroot": absolute_option(&query.sysroot)?,
            "purpose": query.purpose,
            "packageManager": absolute_option(&query.package_manager)?,
            "packageCacheDir": absolute_option(&query.package_cache_dir)?,
            "lockfile": absolute_option(&query.lockfile)?,
            "artifactSearchRoots": query.cone_path.iter().map(std::path::absolute).collect::<io::Result<Vec<_>>>()?,
        }
    }))?;
    let negotiated = initialized["capabilities"]["positionEncoding"]
        .as_str()
        .unwrap_or("utf-16");
    if negotiated != query.position_encoding.name() {
        return Err(QueryError::new(
            C::ICE2501,
            format!(
                "server selected {negotiated} instead of {}",
                query.position_encoding.name()
            ),
        ));
    }
    client.notify("initialized", json!({}))?;
    let mut result = match request {
        PreparedQuery::Capabilities => initialized,
        PreparedQuery::WorkspaceSymbols(name) => {
            client.request("workspace/symbol", json!({"query": name}))?
        }
        PreparedQuery::Document {
            uri,
            text,
            manifest,
            method,
            params,
        } => {
            client.notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uri, "languageId": "scoop", "version": 1, "text": text,
                }}),
            )?;
            let value = match client.request(method, params) {
                Err(mut error)
                    if matches!(method, "scoop/exports" | "scoop/members")
                        && error.code == C::E2505.to_string() =>
                {
                    // Project loading diagnostics may arrive after the failed request.
                    if !manifest {
                        client.wait_diagnostics(&uri, 1)?;
                    }
                    client.finish()?;
                    error.diagnostics = client
                        .diagnostics
                        .values()
                        .filter(|params| !params.diagnostics.is_empty())
                        .cloned()
                        .collect();
                    return Err(error);
                }
                result => result?,
            };
            // Manifest diagnostics are published during project refresh.
            if !manifest {
                client.wait_diagnostics(&uri, 1)?;
            }
            value
        }
    };
    // Read notifications preceding the shutdown response before publishing the complete result.
    client.finish()?;
    let diagnostics: Vec<_> = client.diagnostics.values().cloned().collect();
    if matches!(query.kind, QueryKind::Diagnostics(_)) {
        result = serde_json::to_value(&diagnostics)?;
    }
    let partial = diagnostics.iter().any(|params| {
        params
            .diagnostics
            .iter()
            .any(|d| d.severity == Some(DiagnosticSeverity::ERROR))
    }) || !client.messages.is_empty();
    let empty = if matches!(query.kind, QueryKind::Diagnostics(_)) {
        diagnostics
            .iter()
            .all(|params| params.diagnostics.is_empty())
    } else if matches!(
        query.kind,
        QueryKind::Exports { .. } | QueryKind::Members { .. }
    ) {
        result["items"].as_array().is_some_and(|items| {
            items
                .iter()
                .all(|item| item["candidates"].as_array().is_some_and(Vec::is_empty))
        })
    } else {
        result.is_null()
            || result.as_array().is_some_and(Vec::is_empty)
            || result
                .get("items")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
            || result
                .get("signatures")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
    };
    Ok(Output {
        schema: 2,
        kind: "query",
        query: query.kind.name(),
        status: if partial {
            "partial"
        } else if empty {
            "empty"
        } else {
            "ok"
        },
        position_encoding: query.position_encoding.name(),
        range_base: 0,
        result,
        diagnostics,
        messages: std::mem::take(&mut client.messages),
    })
}

fn project_root(path: &Path) -> QueryResult<PathBuf> {
    let path = path
        .canonicalize()
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))?;
    let root = if path.file_name().is_some_and(|name| name == "Cone.toml") {
        path.parent()
            .ok_or_else(|| QueryError::new(C::E2503, "Cone.toml has no parent directory"))?
            .to_owned()
    } else {
        path
    };
    if !root.join("Cone.toml").is_file() {
        return Err(QueryError::new(
            C::E2503,
            format!(
                "{} has no Cone.toml; select a Cone project with --project",
                root.display()
            ),
        ));
    }
    Ok(root)
}

fn read_document(document: &Document) -> QueryResult<(String, String)> {
    let mut text = String::new();
    let path =
        if document.stdin {
            io::stdin().read_to_string(&mut text)?;
            // A new buffer may not exist yet; resolve its existing parent in the same way as disk files.
            match document.file.canonicalize() {
                Ok(path) => path,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    let path = std::path::absolute(&document.file)?;
                    let parent = path.parent().ok_or_else(|| {
                        QueryError::new(C::E2503, "document has no parent directory")
                    })?;
                    parent.canonicalize()?.join(path.file_name().ok_or_else(|| {
                        QueryError::new(C::E2503, "document requires a file name")
                    })?)
                }
                Err(error) => return Err(error.into()),
            }
        } else {
            let path = document.file.canonicalize()?;
            text = std::fs::read_to_string(&path)?;
            path
        };
    Ok((file_uri(&path)?, text))
}

fn file_uri(path: &Path) -> QueryResult<String> {
    url::Url::from_file_path(path)
        .map(String::from)
        .map_err(|()| {
            QueryError::new(
                C::E2503,
                format!("cannot represent {} as a file URI", path.display()),
            )
        })
}

fn absolute_option(path: &Option<PathBuf>) -> QueryResult<Option<PathBuf>> {
    path.as_ref()
        .map(std::path::absolute)
        .transpose()
        .map_err(Into::into)
}

impl QueryKind {
    fn name(&self) -> &'static str {
        match self {
            Self::Hover(_) => "hover",
            Self::Signature(_) => "signature",
            Self::Completion(_) => "completion",
            Self::Definition(_) => "definition",
            Self::TypeDefinition(_) => "type-definition",
            Self::Implementation(_) => "implementation",
            Self::SuperDeclarations(_) => "super-declarations",
            Self::Exports { .. } => "exports",
            Self::Members { .. } => "members",
            Self::References(_) => "references",
            Self::Symbols(_) => "symbols",
            Self::Diagnostics(_) => "diagnostics",
            Self::CodeActions(_) => "code-actions",
            Self::WorkspaceSymbols { .. } => "workspace-symbols",
            Self::Capabilities => "capabilities",
        }
    }

    fn prepare(&self, project: &Path) -> QueryResult<(Option<PathBuf>, PreparedQuery<'_>)> {
        let (method, document, mut params) = match self {
            Self::Capabilities => return Ok((None, PreparedQuery::Capabilities)),
            Self::WorkspaceSymbols { name } => {
                return Ok((
                    Some(project_root(project)?),
                    PreparedQuery::WorkspaceSymbols(name),
                ));
            }
            Self::Hover(p) => positioned("textDocument/hover", p),
            Self::Signature(p) => positioned("textDocument/signatureHelp", p),
            Self::Completion(p) => positioned("textDocument/completion", p),
            Self::Definition(p) => positioned("textDocument/definition", p),
            Self::TypeDefinition(p) => positioned("textDocument/typeDefinition", p),
            Self::Implementation(p) => positioned("textDocument/implementation", p),
            Self::SuperDeclarations(p) => positioned("scoop/superDeclarations", p),
            Self::Members {
                document,
                provider,
                names,
                package,
                types,
                member_names,
                include_extensions,
            } => (
                "scoop/members",
                document,
                json!({"provider":provider,"names":names,"package":package,"types":types,"memberNames":member_names,"includeExtensions":include_extensions}),
            ),
            Self::Exports {
                document,
                provider,
                names,
                package,
            } => (
                "scoop/exports",
                document,
                json!({"provider":provider,"names":names,"package":package}),
            ),
            Self::References(p) => {
                let (method, document, mut params) = positioned("textDocument/references", p);
                params["context"] = json!({"includeDeclaration": true});
                (method, document, params)
            }
            Self::CodeActions(p) => {
                let point = point(p);
                (
                    "textDocument/codeAction",
                    &p.document,
                    json!({
                        "range": {"start": point, "end": point},
                        "context": {"diagnostics": [], "only": ["quickfix"]},
                    }),
                )
            }
            // A cheap document query orders diagnostics after workspace refresh and didOpen.
            Self::Symbols(d) | Self::Diagnostics(d) => {
                ("textDocument/documentSymbol", d, json!({}))
            }
        };
        let root = project_root(project)?;
        let (uri, text) = read_document(document).map_err(|error| QueryError {
            message: format!("{}: {}", document.file.display(), error.message),
            ..error
        })?;
        params["textDocument"] = json!({"uri": uri});
        Ok((
            Some(root),
            PreparedQuery::Document {
                uri,
                text,
                method,
                params,
                manifest: document
                    .file
                    .file_name()
                    .is_some_and(|name| name == "Cone.toml"),
            },
        ))
    }
}

fn point(p: &super::Position) -> Value {
    json!({"line": p.line - 1, "character": p.column - 1})
}

fn positioned<'a>(
    method: &'static str,
    p: &'a super::Position,
) -> (&'static str, &'a Document, Value) {
    (method, &p.document, json!({"position": point(p)}))
}
