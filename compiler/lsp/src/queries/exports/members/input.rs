//! Decode the same type shapes returned by exports. Names and paths never
//! participate in identity or substitute for an unavailable declaration.
use super::{reachable::Reachable, *};
use hir::SourceNominalId as Id;
use scoop_hir_lower::ImportedParameter;
use scoop_identity::{
    CallingConvention, CoreBuiltinNominal, Effect, NonEmptyVec, SignatureTypeKey as Key,
};
use std::collections::BTreeMap;

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Type {
    #[serde(rename = "type")]
    Concrete {
        id: String,
    },
    #[serde(rename = "genericType")]
    Template {
        id: String,
    },
    Nominal {
        declaration: Declaration,
        arguments: Option<Vec<Type>>,
    },
    Unit,
    Any,
    Parameter {
        index: u32,
        name: String,
    },
    Companion {
        index: u32,
        name: String,
    },
    Pointer {
        pointee: Box<Type>,
    },
    Tuple {
        elements: Vec<Type>,
    },
    Function {
        suspend: bool,
        receiver: Option<Box<Type>>,
        parameters: Vec<Type>,
        result: Box<Type>,
    },
    NativeFunctionPointer(Native),
    GcLeafNativeFunctionPointer(Native),
}
#[derive(Clone, Deserialize)]
pub(crate) struct Native {
    #[serde(default)]
    suspend: bool,
    receiver: Option<Box<Type>>,
    parameters: Vec<Type>,
    result: Box<Type>,
}

#[derive(Clone, Copy, Eq, PartialEq, PartialOrd, Ord, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Type,
    GenericType,
}

#[derive(Clone, Eq, PartialEq, PartialOrd, Ord, Deserialize, serde::Serialize)]
pub(crate) struct Declaration {
    kind: Kind,
    id: String,
}

fn invalid(msg: &str) -> ResponseError {
    convert::error(ErrorCode::InvalidParams, msg)
}

impl From<Id> for Declaration {
    fn from(id: Id) -> Self {
        match id {
            Id::Concrete(id) => Self {
                kind: Kind::Type,
                id: id.to_string(),
            },
            Id::GenericTemplate(id) => Self {
                kind: Kind::GenericType,
                id: id.to_string(),
            },
        }
    }
}

impl Declaration {
    fn resolve(&self, scope: &Reachable, argument: bool) -> Result<Option<Id>, ResponseError> {
        if self.id.len() != 64 || !self.id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid("expected a 64-digit hexadecimal type ID"));
        }
        Ok(scope.lookup(
            &Self {
                kind: self.kind,
                id: self.id.to_ascii_lowercase(),
            },
            argument,
        ))
    }
}

impl Type {
    pub(super) fn nominal(
        &self,
        scope: &Reachable,
        api: &mut ImportedApi,
    ) -> Result<(Value, Option<ImportedType>), ResponseError> {
        let (declaration, arguments) = match self {
            Self::Nominal {
                declaration,
                arguments,
            } => (declaration.clone(), arguments.as_deref()),
            Self::Concrete { id } => (
                Declaration {
                    kind: Kind::Type,
                    id: id.clone(),
                },
                None,
            ),
            Self::Template { id } => (
                Declaration {
                    kind: Kind::GenericType,
                    id: id.clone(),
                },
                None,
            ),
            _ => return Err(invalid("members requires a nominal type or declaration ID")),
        };
        let key = json!(declaration);
        let Some(id) = declaration.resolve(scope, false)? else {
            return Ok((key, None));
        };
        let mut decoder = Decoder {
            scope,
            parameters: BTreeMap::new(),
        };
        let arguments = arguments.map(|args| decoder.list(args)).transpose()?;
        let ty = api
            .nominal(id, arguments.as_deref(), &decoder.parameters)
            .map_err(|e| invalid(&e.message))?;
        Ok((key, Some(ty)))
    }
}

struct Decoder<'a> {
    scope: &'a Reachable,
    parameters: BTreeMap<u32, ImportedParameter>,
}

impl Decoder<'_> {
    fn list(&mut self, args: &[Type]) -> Result<Vec<Key>, ResponseError> {
        args.iter().map(|arg| self.ty(arg)).collect()
    }

    fn ty(&mut self, ty: &Type) -> Result<Key, ResponseError> {
        Ok(match ty {
            Type::Concrete { .. } | Type::Template { .. } => {
                return Err(invalid("a type argument must include its full type shape"));
            }
            Type::Nominal {
                declaration,
                arguments,
            } => {
                let id = declaration
                    .resolve(self.scope, true)?
                    .ok_or_else(|| invalid("unavailable type argument"))?;
                let args = arguments.as_deref().unwrap_or_default();
                match id {
                    Id::Concrete(id) if args.is_empty() => Key::Nominal(id),
                    Id::GenericTemplate(origin) => Key::NominalApplication {
                        origin,
                        arguments: NonEmptyVec::new(self.list(args)?)
                            .map_err(|_| invalid("missing generic arguments"))?,
                    },
                    _ => return Err(invalid("unexpected nominal arguments")),
                }
            }
            Type::Unit => Key::Nominal(CoreBuiltinNominal::Unit.identity_record().id()),
            Type::Any => Key::Nominal(CoreBuiltinNominal::Any.identity_record().id()),
            Type::Parameter { index, name } | Type::Companion { index, name } => {
                let parameter =
                    self.parameters
                        .entry(*index)
                        .or_insert_with(|| ImportedParameter {
                            name: name.clone(),
                            requires_companion: false,
                        });
                if CanonicalIdentifier::new(name).is_err() || parameter.name != *name {
                    return Err(invalid("invalid or inconsistent type parameter"));
                }
                parameter.requires_companion |= matches!(ty, Type::Companion { .. });
                let key = Key::Binder {
                    depth: 0,
                    index: *index,
                };
                if matches!(ty, Type::Companion { .. }) {
                    Key::Companion(Box::new(key))
                } else {
                    key
                }
            }
            Type::Pointer { pointee } => Key::RawPointer(Box::new(self.ty(pointee)?)),
            Type::Tuple { elements } => Key::Tuple(
                NonEmptyVec::new(self.list(elements)?).map_err(|_| invalid("empty tuple"))?,
            ),
            Type::Function {
                suspend,
                receiver,
                parameters,
                result,
            } => Key::Function {
                effect: if *suspend {
                    Effect::Suspend
                } else {
                    Effect::Ordinary
                },
                receiver: receiver
                    .as_deref()
                    .map(|r| self.ty(r).map(Box::new))
                    .transpose()?,
                parameters: self.list(parameters)?,
                result: Box::new(self.ty(result)?),
            },
            Type::NativeFunctionPointer(f) | Type::GcLeafNativeFunctionPointer(f) => {
                if f.suspend || f.receiver.is_some() {
                    return Err(invalid("invalid native function pointer"));
                }
                let parameters = self.list(&f.parameters)?;
                let result = Box::new(self.ty(&f.result)?);
                let calling_convention = CallingConvention::C;
                if matches!(ty, Type::NativeFunctionPointer(_)) {
                    Key::NativeFunctionPointer {
                        calling_convention,
                        parameters,
                        result,
                    }
                } else {
                    Key::GcLeafNativeFunctionPointer {
                        calling_convention,
                        parameters,
                        result,
                    }
                }
            }
        })
    }
}
