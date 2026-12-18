use scoop_wire::{Decoder, Encoder, WireDecode, WireEncode, WireError};

use crate::{
    BinderUseListValidationError, CanonicalBinderUseListV1, DecodedCanonicalBinderUseListV1,
    SignatureTypeReferenceResolver,
};

/// Conditions inferred by the frontend from a callable's actual implementation.
/// Nominal bounds remain on the existing declaration interface.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GenericTemplatePredicatesV1 {
    no_gc: CanonicalBinderUseListV1,
    gc_free_pointees: crate::GcFreeConditions,
}

impl GenericTemplatePredicatesV1 {
    pub const fn new(
        no_gc: CanonicalBinderUseListV1,
        gc_free_pointees: crate::GcFreeConditions,
    ) -> Self {
        Self {
            no_gc,
            gc_free_pointees,
        }
    }

    pub const fn no_gc(&self) -> &CanonicalBinderUseListV1 {
        &self.no_gc
    }

    pub const fn gc_free_pointees(&self) -> &crate::GcFreeConditions {
        &self.gc_free_pointees
    }
}

impl WireEncode for GenericTemplatePredicatesV1 {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(2)?;
        encoder.field(1)?;
        self.no_gc.encode(encoder)?;
        encoder.field(2)?;
        self.gc_free_pointees.encode(encoder)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodedGenericTemplatePredicatesV1 {
    no_gc: DecodedCanonicalBinderUseListV1,
    gc_free_pointees: crate::GcFreeConditions<scoop_identity::DecodedSignatureTypeKey>,
}

impl DecodedGenericTemplatePredicatesV1 {
    pub fn resolve<R, E>(
        self,
        resolver: &mut R,
    ) -> Result<GenericTemplatePredicatesV1, BinderUseListValidationError<E>>
    where
        R: SignatureTypeReferenceResolver<E>,
    {
        Ok(GenericTemplatePredicatesV1::new(
            self.no_gc.resolve(resolver)?,
            self.gc_free_pointees.resolve(resolver)?,
        ))
    }
}

impl WireEncode for DecodedGenericTemplatePredicatesV1 {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.map(2)?;
        encoder.field(1)?;
        self.no_gc.encode(encoder)?;
        encoder.field(2)?;
        self.gc_free_pointees.encode(encoder)
    }
}

impl WireDecode for DecodedGenericTemplatePredicatesV1 {
    fn decode(decoder: &mut Decoder<'_>) -> Result<Self, WireError> {
        decoder.expect_map(2)?;
        Ok(Self {
            no_gc: decoder.field(1, DecodedCanonicalBinderUseListV1::decode)?,
            gc_free_pointees: decoder.field(2, crate::GcFreeConditions::decode)?,
        })
    }
}

/// Unlike effect predicates, a GC-free condition also determines which
/// source operation to diagnose at an instantiation site.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GcFreeConditions<K = scoop_identity::SignatureTypeKey>(pub Vec<(K, crate::GcFreeUse)>);

impl GcFreeConditions<scoop_identity::DecodedSignatureTypeKey> {
    pub(crate) fn resolve<R: SignatureTypeReferenceResolver<E>, E>(
        self,
        resolver: &mut R,
    ) -> Result<GcFreeConditions, BinderUseListValidationError<E>> {
        self.0
            .into_iter()
            .enumerate()
            .map(|(index, (key, reason))| {
                let key = key
                    .resolve(resolver)
                    .map_err(|error| BinderUseListValidationError::Reference { index, error })?;
                Ok((key, reason))
            })
            .collect::<Result<_, _>>()
            .map(GcFreeConditions)
    }
}

impl<K: WireEncode> WireEncode for GcFreeConditions<K> {
    fn encode(&self, e: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        use crate::GcFreeUse::*;
        e.array(self.0.len() as u64)?;
        for (key, reason) in &self.0 {
            e.array(2)?;
            key.encode(e)?;
            e.unsigned(match reason {
                Pointer => 1,
                SizeOf => 2,
                AlignOf => 3,
            })?;
        }
        Ok(())
    }
}
impl WireDecode for GcFreeConditions<scoop_identity::DecodedSignatureTypeKey> {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        use crate::GcFreeUse::*;
        d.decode_array(|d, _| {
            let actual = d.array()?;
            if actual != 2 {
                return Err(WireError::new(
                    scoop_wire::WireErrorKind::InvalidLength {
                        expected: 2,
                        actual,
                    },
                    d.path().clone(),
                    Some(d.position()),
                ));
            }
            let key = scoop_identity::DecodedSignatureTypeKey::decode(d)?;
            let reason = match d.unsigned()? {
                1 => Pointer,
                2 => SizeOf,
                3 => AlignOf,
                tag => {
                    return Err(WireError::new(
                        scoop_wire::WireErrorKind::UnknownTag { tag },
                        d.path().clone(),
                        Some(d.position()),
                    ));
                }
            };
            Ok((key, reason))
        })
        .map(Self)
    }
}
