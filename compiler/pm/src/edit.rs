//! Edit one member declaration without resolving its dependencies.

use scoop_manifest::DependencyCoordinateKey;
use toml_edit::{DocumentMut, Item, Table, Value};

use crate::{PmError, PmResult, Workspace, WorkspaceMember};

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum DependencySection {
    Production,
    Test,
    Build,
}

pub fn dependency(
    workspace: &Workspace,
    member: &WorkspaceMember,
    purpose: DependencySection,
    key: &DependencyCoordinateKey,
    replacement: Option<Value>,
) -> PmResult<bool> {
    let mut document = member
        .manifest_text
        .parse::<DocumentMut>()
        .map_err(|error| {
            PmError::new(
                scoop_source::DiagnosticCode::E2008,
                format!("{}: {error}", member.manifest.display()),
            )
        })?;
    let section = match purpose {
        DependencySection::Production => "dependencies",
        DependencySection::Test => "test-dependencies",
        DependencySection::Build => "build-dependencies",
    };
    let name = key.to_string();
    if let Some(mut value) = replacement {
        if !document.contains_key(section) {
            document[section] = Item::Table(Table::new());
        }
        let table = document[section].as_table_like_mut().ok_or_else(|| {
            PmError::new(
                scoop_source::DiagnosticCode::E2008,
                format!("{section} must be a table"),
            )
        })?;
        if let Some(previous) = table.get_mut(&name) {
            if let Some(when) = previous.get("when").cloned() {
                let mut fields = match value {
                    Value::InlineTable(table) => table,
                    version => {
                        let mut fields = toml_edit::InlineTable::new();
                        fields.insert("version", version);
                        fields
                    }
                };
                fields.insert(
                    "when",
                    when.into_value()
                        .expect("a validated condition is a TOML table"),
                );
                value = Value::InlineTable(fields);
            }
            if let Some(previous) = previous.as_value() {
                *value.decor_mut() = previous.decor().clone();
            }
            *previous = if let Some(previous) = previous.as_table() {
                let mut updated = Table::new();
                *updated.decor_mut() = previous.decor().clone();
                if let Some(position) = previous.position() {
                    updated.set_position(position);
                }
                if let Some(fields) = value.as_inline_table() {
                    for (key, value) in fields.iter() {
                        updated.insert(key, Item::Value(value.clone()));
                    }
                } else {
                    updated.insert("version", Item::Value(value));
                }
                Item::Table(updated)
            } else {
                Item::Value(value)
            };
        } else {
            table.insert(&name, Item::Value(value));
        }
    } else {
        let removed = document
            .get_mut(section)
            .and_then(Item::as_table_like_mut)
            .and_then(|table| table.remove(&name));
        if removed.is_none() {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2014,
                format!(
                    "{key} is not declared in [{section}] of {}",
                    member.manifest.display()
                ),
            ));
        }
    }
    let text = document.to_string();
    if text == member.manifest_text {
        return Ok(false);
    }
    workspace.validate_edited_member(member, &text)?;
    crate::cache::atomic_write(&member.manifest, text.as_bytes())?;
    Ok(true)
}
