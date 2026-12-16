use super::*;
use scoop_source::DiagnosticCode::{E2008, E2012};
use serde::{Deserialize, Serialize};
use toml::{Spanned, Value};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Author {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct PackageMetadata {
    #[serde(flatten)]
    pub text: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authors: Option<Vec<Author>>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ConeMetadata {
    pub values: PackageMetadata,
    pub inherited: BTreeMap<String, Range<usize>>,
}

fn web_url(value: &str) -> bool {
    url::Url::parse(value)
        .is_ok_and(|url| matches!(url.scheme(), "https" | "http") && url.has_host())
}

fn nonempty(value: &str) -> bool {
    !value.trim().is_empty() && !value.contains('\0')
}

impl ConeMetadata {
    pub(super) fn insert(
        &mut self,
        key: &str,
        field: Spanned<Value>,
        workspace: bool,
    ) -> Result<(), ManifestParseError> {
        let span = field.span();
        let value = field.into_inner();
        let error = |reason: &str| invalid(E2008, format!("{key}: {reason}"), span.clone());
        let shared = matches!(
            key,
            "license" | "repository" | "homepage" | "documentation" | "authors"
        );
        if workspace && !shared {
            return Err(invalid(
                E2008,
                format!("workspace.cone cannot define {key:?}"),
                span,
            ));
        }
        if !workspace
            && shared
            && value.as_table().is_some_and(|table| {
                table.len() == 1 && table.get("workspace").and_then(Value::as_bool) == Some(true)
            })
        {
            self.inherited.insert(key.to_owned(), span);
            return Ok(());
        }

        match key {
            "categories" | "keywords" => {
                let terms: Vec<String> = value
                    .try_into()
                    .map_err(|_| error("expected an array of strings"))?;
                if terms.iter().any(|s| !nonempty(s)) {
                    return Err(error("entries must not be blank"));
                }
                if key == "keywords" {
                    self.values.keywords = terms;
                } else {
                    self.values.categories = terms;
                }
            }
            "authors" => {
                let authors: Vec<Author> = value.try_into().map_err(|_| {
                    error("expected an array of authors with name and optional email and url")
                })?;
                for author in &authors {
                    if !nonempty(&author.name) {
                        return Err(error("author name must not be blank"));
                    }
                    if let Some(email) = &author.email
                        && (email.contains(char::is_whitespace)
                            || !email.split_once('@').is_some_and(|(local, domain)| {
                                nonempty(local) && nonempty(domain) && !domain.contains('@')
                            }))
                    {
                        return Err(error("invalid author email"));
                    }
                    if author.url.as_deref().is_some_and(|s| !web_url(s)) {
                        return Err(error("expected an HTTP(S) author URL"));
                    }
                }
                self.values.authors = Some(authors);
            }
            _ => {
                let Value::String(text) = value else {
                    return Err(error("expected a string"));
                };
                if !nonempty(&text) {
                    return Err(error("expected non-blank text"));
                }
                match key {
                    "description" if text.contains(['\r', '\n']) => {
                        return Err(error("expected a single line"));
                    }
                    "homepage" | "documentation" if !web_url(&text) => {
                        return Err(error("expected an HTTP(S) URL"));
                    }
                    "repository" if url::Url::parse(&text).is_err() => {
                        return Err(error("expected a repository URL"));
                    }
                    "readme" if PathBuf::from(&text).is_absolute() => {
                        return Err(invalid(E2012, "readme must be a relative path", span));
                    }
                    _ => (),
                }
                self.values.text.insert(key.to_owned(), text);
            }
        }
        Ok(())
    }
}
