use scoop_wire::{Decoder, Encoder, WireDecode, WireEncode, WireError};

use super::{decode_id_variant, decode_sum_header, decode_value_variant, encode_tag, unknown_tag};
use crate::{
    DecodedCallableMaterialization, DecodedPersistentId, DecodedPropertyOwner, ImmortalObjectKey,
    ImmortalObjectOwner, ImmortalObjectRole, PersistentCallableApplicationId,
    PersistentConstructorId, PersistentExtensionPropertyId, PersistentFunctionId,
    PersistentGeneratedCallableId, PersistentGenericFunctionId, PersistentIdResolver,
    PersistentInitializationUnitId, PersistentPropertyAccessorId, PersistentPropertyId,
    StructuralDefinitionPath,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DecodedImmortalObjectOwner {
    Callable(DecodedCallableMaterialization),
    Property(DecodedPropertyOwner),
    InitializationUnit(DecodedPersistentId<PersistentInitializationUnitId>),
}

impl DecodedImmortalObjectOwner {
    fn resolve<R, E>(self, resolver: &mut R) -> Result<ImmortalObjectOwner, E>
    where
        R: PersistentIdResolver<PersistentFunctionId, Error = E>
            + PersistentIdResolver<PersistentGenericFunctionId, Error = E>
            + PersistentIdResolver<PersistentConstructorId, Error = E>
            + PersistentIdResolver<PersistentPropertyAccessorId, Error = E>
            + PersistentIdResolver<crate::PersistentEnumVariantId, Error = E>
            + PersistentIdResolver<crate::PersistentExactTypeId, Error = E>
            + PersistentIdResolver<PersistentGeneratedCallableId, Error = E>
            + PersistentIdResolver<PersistentCallableApplicationId, Error = E>
            + PersistentIdResolver<PersistentInitializationUnitId, Error = E>
            + PersistentIdResolver<PersistentPropertyId, Error = E>
            + PersistentIdResolver<PersistentExtensionPropertyId, Error = E>,
    {
        match self {
            Self::Callable(owner) => owner.resolve(resolver).map(ImmortalObjectOwner::Callable),
            Self::Property(owner) => owner.resolve(resolver).map(ImmortalObjectOwner::Property),
            Self::InitializationUnit(id) => resolver
                .resolve(id)
                .map(ImmortalObjectOwner::InitializationUnit),
        }
    }
}

impl WireEncode for DecodedImmortalObjectOwner {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        match self {
            Self::Callable(owner) => encode_value_sum(encoder, 1, owner),
            Self::Property(owner) => encode_value_sum(encoder, 2, owner),
            Self::InitializationUnit(id) => encode_value_sum(encoder, 3, id),
        }
    }
}

impl WireDecode for DecodedImmortalObjectOwner {
    fn decode(decoder: &mut Decoder<'_>) -> Result<Self, WireError> {
        let (fields, tag) = decode_sum_header(decoder)?;
        match tag {
            1 => decode_value_variant(
                decoder,
                fields,
                DecodedCallableMaterialization::decode,
                Self::Callable,
            ),
            2 => decode_value_variant(
                decoder,
                fields,
                DecodedPropertyOwner::decode,
                Self::Property,
            ),
            3 => decode_id_variant(decoder, fields, Self::InitializationUnit),
            tag => Err(unknown_tag(decoder, tag)),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodedImmortalObjectKey {
    owner: DecodedImmortalObjectOwner,
    role: ImmortalObjectRole<DecodedPersistentId<crate::PersistentExactTypeId>>,
    path: StructuralDefinitionPath,
}

impl DecodedImmortalObjectKey {
    pub fn resolve<R, E>(self, resolver: &mut R) -> Result<ImmortalObjectKey, E>
    where
        R: PersistentIdResolver<PersistentFunctionId, Error = E>
            + PersistentIdResolver<PersistentGenericFunctionId, Error = E>
            + PersistentIdResolver<PersistentConstructorId, Error = E>
            + PersistentIdResolver<PersistentPropertyAccessorId, Error = E>
            + PersistentIdResolver<crate::PersistentEnumVariantId, Error = E>
            + PersistentIdResolver<crate::PersistentExactTypeId, Error = E>
            + PersistentIdResolver<PersistentGeneratedCallableId, Error = E>
            + PersistentIdResolver<PersistentCallableApplicationId, Error = E>
            + PersistentIdResolver<PersistentInitializationUnitId, Error = E>
            + PersistentIdResolver<PersistentPropertyId, Error = E>
            + PersistentIdResolver<PersistentExtensionPropertyId, Error = E>,
    {
        let owner = self.owner.resolve(resolver)?;
        match self.role {
            ImmortalObjectRole::TypeIdentity(id) => Ok(ImmortalObjectKey::reflection(
                owner,
                self.path,
                resolver.resolve(id)?,
                false,
            )),
            ImmortalObjectRole::DeclarationIdentity(id) => Ok(ImmortalObjectKey::reflection(
                owner,
                self.path,
                resolver.resolve(id)?,
                true,
            )),
            ImmortalObjectRole::ArrayConstant => {
                Ok(ImmortalObjectKey::array_constant(owner, self.path))
            }
            ImmortalObjectRole::StringConstant => {
                Ok(ImmortalObjectKey::string_constant(owner, self.path))
            }
        }
    }
}

impl WireEncode for DecodedImmortalObjectKey {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        self.role.encode_key(encoder, &self.owner, &self.path)
    }
}

impl WireDecode for DecodedImmortalObjectKey {
    fn decode(decoder: &mut Decoder<'_>) -> Result<Self, WireError> {
        let fields = decoder.map()?;
        let owner = decoder.field(1, DecodedImmortalObjectOwner::decode)?;
        let tag = decoder.field(2, Decoder::unsigned)?;
        let path = decoder.field(3, StructuralDefinitionPath::decode)?;
        super::expect_sum_length(decoder, fields, if matches!(tag, 3 | 4) { 4 } else { 3 })?;
        let role = match tag {
            1 => ImmortalObjectRole::StringConstant,
            2 => ImmortalObjectRole::ArrayConstant,
            3 => ImmortalObjectRole::TypeIdentity(decoder.field(4, DecodedPersistentId::decode)?),
            4 => ImmortalObjectRole::DeclarationIdentity(
                decoder.field(4, DecodedPersistentId::decode)?,
            ),
            _ => return Err(unknown_tag(decoder, tag)),
        };
        Ok(Self { owner, role, path })
    }
}

fn encode_value_sum(
    encoder: &mut Encoder,
    tag: u64,
    value: &impl WireEncode,
) -> Result<(), scoop_wire::cbor::EncodeError> {
    encoder.map(2)?;
    encode_tag(encoder, tag)?;
    encoder.field(1)?;
    value.encode(encoder)
}
