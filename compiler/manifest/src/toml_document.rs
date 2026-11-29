use toml_edit::{ImDocument, Item, Key, Table, TableLike};

use crate::{ManifestParseError, ManifestParseErrorKind};

pub(crate) fn parse(source: &str) -> Result<ImDocument<String>, ManifestParseError> {
    source.parse().map_err(|error: toml_edit::TomlError| {
        ManifestParseError::new(
            ManifestParseErrorKind::InvalidToml(error.to_string()),
            error.span(),
        )
    })
}

pub(crate) fn tool_tables(
    document: &Table,
) -> Result<Vec<(&Key, &dyn TableLike)>, ManifestParseError> {
    let Some((key, item)) = document.get_key_value("tool") else {
        return Ok(Vec::new());
    };
    let tools = table(key, item)?;
    tools
        .iter()
        .map(|(name, item)| {
            let key = tools.key(name).expect("iterated TOML key");
            Ok((key, table(key, item)?))
        })
        .collect()
}

fn table<'a>(key: &Key, item: &'a Item) -> Result<&'a dyn TableLike, ManifestParseError> {
    item.as_table_like().ok_or_else(|| {
        ManifestParseError::new(
            ManifestParseErrorKind::InvalidToml(format!(
                "expected a tool configuration table at {key}"
            )),
            key.span(),
        )
    })
}
