use crate::client::{Error, Result};
use crate::model::{Annotation, ConstructorKind, Field, Members, Property, Storage, Target};
use scoop_generator_protocol::SourceLocation;
use serde_json::Value;

pub(super) struct Column<'a> {
    pub(super) name: &'a str,
    pub(super) ty: &'a Value,
    pub(super) origin: &'a SourceLocation,
    pub(super) optional: bool,
    pub(super) default: bool,
    pub(super) config: Settings,
}

#[derive(Default)]
pub(super) struct Settings {
    pub(super) name: String,
    pub(super) required: bool,
    pub(super) emit_null: bool,
    pub(super) ignore: bool,
}

impl Settings {
    fn read(annotations: &[Annotation], id: &Value, optional: bool) -> Result<Self> {
        let Some(item) = annotations.iter().find(|a| a.annotation == *id) else {
            return Ok(Self::default());
        };
        let [name, required, emit_null, ignore] = item.arguments.as_slice() else {
            return Err(Error::at(&item.origin, "invalid DbColumn arguments"));
        };
        let scalar = |v: &Value| v["value"]["value"].clone();
        let settings = Self {
            name: serde_json::from_value(scalar(name))?,
            required: serde_json::from_value(scalar(required))?,
            emit_null: serde_json::from_value(scalar(emit_null))?,
            ignore: serde_json::from_value(scalar(ignore))?,
        };
        if settings.ignore && (!settings.name.is_empty() || settings.emit_null || settings.required)
        {
            return Err(Error::at(
                &item.origin,
                "DbColumn ignore cannot be combined with other settings",
            ));
        }
        if settings.emit_null && !optional {
            return Err(Error::at(
                &item.origin,
                "DbColumn emitNull requires an Option field",
            ));
        }
        Ok(settings)
    }
}

impl Members {
    fn row_storage(&self, target: &Target) -> Option<(&Field, Option<&Property>)> {
        match target {
            Target::Field { field } => {
                let field = self.fields.iter().find(|f| f.declaration == *field)?;
                Some((field, None))
            }
            Target::Property { property } => {
                let item = self
                    .properties
                    .iter()
                    .find(|p| p.declaration == *property)?;
                let field = self
                    .fields
                    .iter()
                    .find(|f| f.storage.property() == Some(*property))?;
                Some((field, Some(item)))
            }
            Target::Plain => None,
        }
    }

    pub(super) fn row_dependencies(&self) -> Vec<(String, Value)> {
        let Ok(primary) = self.primary(false) else {
            return Vec::new();
        };
        primary
            .parameters
            .iter()
            .filter_map(|p| {
                let (_, property) = self.row_storage(&p.target)?;
                if property
                    .is_some_and(|prop| prop.setter.is_some() || !prop.getter.access.accessible)
                {
                    return None;
                }
                Some((p.name.clone(), p.value_type.applied_type.clone()))
            })
            .collect()
    }

    pub(super) fn row_columns(
        &self,
        reading: bool,
        option: &Value,
        annotation: &Value,
    ) -> Result<Vec<Column<'_>>> {
        let primary = self
            .primary(false)
            .map_err(|_| Error::new("row generation requires a primary constructor"))?;
        if reading && !primary.access.accessible {
            return Err(Error::at(
                &primary.origin,
                "primary constructor is inaccessible to the row reader",
            ));
        }
        if reading
            && let Some(other) = self
                .constructors
                .iter()
                .find(|c| c.constructor_kind == ConstructorKind::Secondary && c.access.accessible)
        {
            return Err(Error::at(
                &other.origin,
                "row generation requires the primary constructor to be the only visible constructor",
            ));
        }
        let mut columns = Vec::new();
        let mut mapped = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for p in &primary.parameters {
            let optional = p.value_type.declaration_type["declaration"] == *option;
            let default = p.default().is_some();
            let config = if let Some((field, property)) = self.row_storage(&p.target) {
                mapped.insert(&field.declaration);
                let annotations = property.map_or(&field.annotations, |prop| &prop.annotations);
                let config = Settings::read(annotations, annotation, optional)?;
                if !config.ignore
                    && (matches!(field.storage, Storage::PropertyDelegate { .. })
                        || property.is_some_and(|prop| {
                            !prop.getter.is_storage()
                                || prop.setter.as_ref().is_some_and(|s| !s.is_storage())
                                || (!reading && !prop.getter.access.accessible)
                        }))
                {
                    return Err(Error::at(
                        &p.origin,
                        format!("column `{}` requires ordinary accessible storage", p.name),
                    ));
                }
                config
            } else {
                Settings {
                    ignore: true,
                    ..Default::default()
                }
            };
            if config.ignore && reading && !optional && !default {
                return Err(Error::at(
                    &p.origin,
                    format!(
                        "omitted parameter `{}` requires a default or Option",
                        p.name
                    ),
                ));
            }
            let key = if config.name.is_empty() {
                &p.name
            } else {
                &config.name
            };
            if !config.ignore && !names.insert(key.clone()) {
                return Err(Error::at(
                    &p.origin,
                    format!("duplicate database column `{key}`"),
                ));
            }
            columns.push(Column {
                name: &p.name,
                ty: &p.value_type.applied_type,
                origin: &p.origin,
                default,
                optional,
                config,
            });
        }
        if let Some(field) = self
            .fields
            .iter()
            .find(|f| !mapped.contains(&f.declaration))
        {
            return Err(Error::at(
                &field.origin,
                format!(
                    "stored member `{}` is outside the primary constructor; provide a row mapping",
                    field.name
                ),
            ));
        }
        Ok(columns)
    }
}
