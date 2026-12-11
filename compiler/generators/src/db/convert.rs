use crate::client::{Context, Error, Result};
use crate::source::{Body, application, ident};
use scoop_generator_protocol::SourceLocation;
use serde_json::Value;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Direction {
    Read,
    Write,
}

impl Direction {
    pub(super) fn interface(self) -> &'static str {
        match self {
            Self::Read => "RowReader",
            Self::Write => "RowWriter",
        }
    }
}

pub(super) struct Mapping<'a, 'b> {
    pub(super) ctx: &'a mut Context<'b>,
    pub(super) direction: Direction,
    pub(super) row_interface: Value,
    pub(super) column_codec: Value,
    pub(super) dependencies: Vec<(String, Value)>,
}

impl Mapping<'_, '_> {
    fn row_type(&mut self, name: &str) -> String {
        self.ctx.import_type(&["scoop", "db", "row", name])
    }

    pub(super) fn convert(
        &mut self,
        body: &mut Body,
        ty: &Value,
        input: &str,
        origin: &SourceLocation,
    ) -> Result<String> {
        let column_type = application(&self.column_codec, ty);
        let mut injected = None;
        for (name, dep) in &self.dependencies {
            if self.ctx.subtype(dep, &column_type)? {
                if injected.is_some() {
                    return Err(Error::at(
                        origin,
                        "multiple matching ColumnCodec constructor dependencies",
                    ));
                }
                injected = Some(format!("this.{}", ident(name)));
            }
        }
        if let Some(codec) = injected {
            return Ok(self.custom(&codec, input));
        }

        let info = self.ctx.describe(ty)?;
        let shape = &info["shape"];
        if shape["origin"]["source"]["cone"] == self.ctx.core
            && let Some([name]) = shape["sourcePath"].as_array().map(Vec::as_slice)
            && let Some(name) = name.as_str()
            && ty["declaration"] == self.ctx.core_id(name)?
            && let Some(expr) = self.builtin(body, name, ty, input, origin)?
        {
            return Ok(expr);
        }

        let companion = &info["visibleCompanion"];
        if !companion.is_null() {
            if self.ctx.subtype(companion, &column_type)? {
                let ty = self.ctx.spelling(ty)?;
                return Ok(self.custom(&format!("{ty}.Companion"), input));
            }
            if self
                .ctx
                .subtype(companion, &application(&self.row_interface, ty))?
            {
                let ty = self.ctx.spelling(ty)?;
                return Ok(match self.direction {
                    Direction::Read => format!("{input}.readRecord({ty}.Companion)"),
                    Direction::Write => {
                        let row_value = self.row_type("RowValue");
                        let rows = self.row_type("Rows");
                        format!("{row_value}.Record({rows}.encodeToRow({input}, {ty}.Companion))")
                    }
                });
            }
        }
        let name: String = serde_json::from_value(info["name"].clone())?;
        Err(Error::at(
            origin,
            format!(
                "no database column mapping for `{name}`; provide a ColumnCodec or {} companion",
                self.direction.interface()
            ),
        ))
    }

    fn custom(&self, codec: &str, value: &str) -> String {
        let method = match self.direction {
            Direction::Write => "toValue",
            Direction::Read => "fromValue",
        };
        format!("{codec}.{method}({value})")
    }

    fn builtin(
        &mut self,
        body: &mut Body,
        name: &str,
        ty: &Value,
        input: &str,
        origin: &SourceLocation,
    ) -> Result<Option<String>> {
        if matches!(name, "Array" | "Option") {
            let child = &ty["arguments"][0];
            if name == "Array" && child["declaration"] == self.ctx.core_id("Int8")? {
                return Ok(Some(match self.direction {
                    Direction::Read => format!("{input}.readBytes()"),
                    Direction::Write => format!("{}.Bytes({input})", self.row_type("RowValue")),
                }));
            }
            let item = body.name();
            let convert = self.convert(body, child, &item, origin)?;
            let element = self.ctx.spelling(child)?;
            let call = match (self.direction, name) {
                (Direction::Read, "Array") => format!("{input}.readArray<{element}>"),
                (Direction::Read, _) => format!("{input}.readOptional<{element}>"),
                (Direction::Write, _) => {
                    let factory = if name == "Array" {
                        "sequence"
                    } else {
                        "nullable"
                    };
                    format!("{}.{factory}<{element}>({input})", self.row_type("Rows"))
                }
            };
            return Ok(Some(format!("{call} {{ {item} -> {convert} }}")));
        }
        let (variant, suffix) = match name {
            "Int8" | "Int16" | "Int" => ("Signed", ".toLong()"),
            "Long" => ("Signed", ""),
            "UInt8" | "UInt16" | "UInt" => ("Unsigned", ".toULong()"),
            "ULong" => ("Unsigned", ""),
            "Boolean" => ("Boolean", ""),
            "Float" => ("Float32", ""),
            "Double" => ("Float64", ""),
            "String" => ("Text", ""),
            "Char" => ("Text", ".toString()"),
            _ => return Ok(None),
        };
        Ok(Some(match self.direction {
            Direction::Read => format!("{input}.read{name}()"),
            Direction::Write => format!("{}.{variant}({input}{suffix})", self.row_type("RowValue")),
        }))
    }
}
