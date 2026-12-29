use crate::{FunctionId, Span, TypeId};

/// A task binding uses the nominal application of its effect as the exact
/// key. Marker declarations carry no runtime data or lookup operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectDeclaration<A = ()> {
    /// A set alias is resolved at its declaration and never acts as a key.
    Alias(A),
    Marker {
        handler: Option<crate::DeclaredVisibilityV1>,
        is_required: bool,
    },
    Payload {
        handler: crate::DeclaredVisibilityV1,
    },
}

pub type EffectDefinition<L> = EffectDeclaration<crate::effect_rows::Fixed<L>>;

impl<A> EffectDeclaration<A> {
    pub fn try_map_alias<B, E>(
        &self,
        map: impl FnOnce(&A) -> Result<B, E>,
    ) -> Result<EffectDeclaration<B>, E> {
        Ok(match self {
            Self::Marker {
                handler,
                is_required,
            } => EffectDeclaration::Marker {
                handler: *handler,
                is_required: *is_required,
            },
            Self::Payload { handler } => EffectDeclaration::Payload { handler: *handler },
            Self::Alias(set) => EffectDeclaration::Alias(map(set)?),
        })
    }

    pub fn kind(&self) -> EffectDeclaration {
        let Ok(kind) = self.try_map_alias(|_| Ok::<_, std::convert::Infallible>(()));
        kind
    }

    pub fn handler(&self) -> Option<crate::DeclaredVisibilityV1> {
        match self {
            Self::Alias(_) => None,
            Self::Marker { handler, .. } => *handler,
            Self::Payload { handler } => Some(*handler),
        }
    }

    /// Requiredness belongs to individual effect declarations. A set alias
    /// contributes its expanded members, never an independent requirement.
    pub fn is_required(&self) -> bool {
        match self {
            Self::Marker { is_required, .. } => *is_required,
            Self::Payload { .. } => true,
            Self::Alias(_) => false,
        }
    }
}

impl crate::Module {
    /// Inspect a resolved effect key after alias expansion and substitution.
    pub fn is_required_effect(&self, key: TypeId) -> bool {
        let crate::Type::Class(application) = self.types[key] else {
            return false;
        };
        self.class_definition(self.class_applications[application].template)
            .effect
            .as_ref()
            .is_some_and(EffectDeclaration::is_required)
    }
}

impl<A: scoop_wire::WireEncode> scoop_wire::WireEncode for EffectDeclaration<A> {
    fn encode(
        &self,
        encoder: &mut scoop_wire::Encoder,
    ) -> Result<(), scoop_wire::cbor::EncodeError> {
        let tag = match self {
            Self::Marker {
                is_required: false, ..
            } => 0,
            Self::Payload { .. } => 1,
            Self::Alias(set) => {
                encoder.array(2)?;
                encoder.unsigned(2)?;
                return set.encode(encoder);
            }
            Self::Marker {
                is_required: true, ..
            } => 3,
        };
        encoder.array(1 + u64::from(self.handler().is_some()))?;
        encoder.unsigned(tag)?;
        if let Some(handler) = self.handler() {
            handler.encode(encoder)?;
        }
        Ok(())
    }
}

impl<A: scoop_wire::WireDecode> scoop_wire::WireDecode for EffectDeclaration<A> {
    fn decode(decoder: &mut scoop_wire::Decoder<'_>) -> Result<Self, scoop_wire::WireError> {
        let length = decoder.array()?;
        let tag = decoder.unsigned()?;
        match (length, tag) {
            (1, 0 | 3) => Ok(Self::Marker {
                handler: None,
                is_required: tag == 3,
            }),
            (2, 0 | 3) => Ok(Self::Marker {
                handler: Some(crate::DeclaredVisibilityV1::decode(decoder)?),
                is_required: tag == 3,
            }),
            (2, 1) => Ok(Self::Payload {
                handler: crate::DeclaredVisibilityV1::decode(decoder)?,
            }),
            (2, 2) => Ok(Self::Alias(A::decode(decoder)?)),
            _ => Err(scoop_wire::WireError::new(
                scoop_wire::WireErrorKind::UnknownTag { tag },
                decoder.path().clone(),
                Some(decoder.position()),
            )),
        }
    }
}

/// Position in an ordered requirement list, independent of value parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContextParameterIndex(pub u32);

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ContextParameterLabel {
    Named(String),
    Unnamed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextParameter {
    pub label: ContextParameterLabel,
    pub ty: TypeId,
    pub span: Span,
}

/// A dependency member contract expressed in its nominal owner's binder domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedContextContract {
    pub declaration: crate::DefaultCallableDeclarationV1,
    pub name: String,
    pub parameters: Vec<TypeId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextRequirementOwner {
    Source(FunctionId),
    Imported(crate::DefaultCallableDeclarationV1),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContextDiagnostic {
    pub declaration: String,
    pub label: ContextParameterLabel,
}

impl scoop_wire::WireEncode for ContextDiagnostic {
    fn encode(
        &self,
        encoder: &mut scoop_wire::Encoder,
    ) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(2)?;
        encoder.field(1)?;
        encoder.text(&self.declaration)?;
        encoder.field(2)?;
        match &self.label {
            ContextParameterLabel::Named(name) => encoder.text(name),
            ContextParameterLabel::Unnamed => encoder.text("_"),
        }
    }
}

impl scoop_wire::WireDecode for ContextDiagnostic {
    fn decode(decoder: &mut scoop_wire::Decoder<'_>) -> Result<Self, scoop_wire::WireError> {
        decoder.expect_map(2)?;
        let declaration = decoder.field(1, |decoder| decoder.text().map(str::to_owned))?;
        let label = decoder.field(2, |decoder| decoder.text().map(str::to_owned))?;
        let label = if label == "_" {
            ContextParameterLabel::Unnamed
        } else {
            ContextParameterLabel::Named(label)
        };
        Ok(Self { declaration, label })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContextRequirementRef {
    pub declaration: ContextRequirementOwner,
    pub parameter: ContextParameterIndex,
    pub diagnostic: ContextDiagnostic,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DeclaredVisibilityV1;

    #[test]
    fn marker_requirement_and_handler_visibility_are_independent_on_the_wire() {
        type Effect = EffectDefinition<crate::effect_rows::Parameter>;
        for handler in [None, Some(DeclaredVisibilityV1::Internal)] {
            for is_required in [false, true] {
                let declaration = Effect::Marker {
                    handler,
                    is_required,
                };
                let encoded = scoop_wire::encode(&declaration).unwrap();
                let decoded = scoop_wire::decode_canonical::<Effect>(&encoded).unwrap();
                assert_eq!(decoded, declaration);
                assert_eq!(decoded.kind().is_required(), is_required);
                assert_eq!(decoded.kind().handler(), handler);
            }
        }
        let payload = Effect::Payload {
            handler: DeclaredVisibilityV1::Public,
        };
        let encoded = scoop_wire::encode(&payload).unwrap();
        let decoded = scoop_wire::decode_canonical::<Effect>(&encoded).unwrap();
        assert!(decoded.is_required());
        assert_eq!(decoded, payload);
    }
}
