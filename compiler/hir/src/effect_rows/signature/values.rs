use super::*;

/// Parent applications share their owner's ordinary type binders and have
/// no effect parameters of their own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureValues<L> {
    labels: Vec<L>,
    values: Vec<Value<Label>>,
}

impl<L> SignatureValues<L> {
    pub(crate) fn project<M: Copy + Ord, E>(
        source: &[Value<M>],
        project: impl FnMut(&M) -> Result<L, E>,
    ) -> Result<Self, E> {
        let mut labels = Vec::new();
        let values = {
            let mut label = label_projector(&mut labels, project);
            source
                .iter()
                .map(|value| value.try_map(&mut label))
                .collect::<Result<_, _>>()?
        };
        Ok(Self { labels, values })
    }

    pub(crate) fn resolve<M, E>(
        self,
        label: impl FnMut(L) -> Result<M, E>,
    ) -> Result<SignatureValues<M>, E> {
        Ok(SignatureValues {
            labels: self
                .labels
                .into_iter()
                .map(label)
                .collect::<Result<_, _>>()?,
            values: self.values,
        })
    }

    pub(crate) fn value_count(&self) -> usize {
        self.values.len()
    }

    pub fn labels(&self) -> &[L] {
        &self.labels
    }

    pub fn try_map<M: Clone, E>(
        &self,
        label: impl FnMut(&L) -> Result<M, E>,
    ) -> Result<Vec<Value<M>>, E> {
        let labels = self
            .labels
            .iter()
            .map(label)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self
            .values
            .iter()
            .map(|value| value.map(|key| labels[key.0 as usize].clone()))
            .collect())
    }
}

impl<L: WireEncode> WireEncode for SignatureValues<L> {
    fn encode(&self, e: &mut Encoder) -> Result<(), EncodeError> {
        e.map(2)?;
        e.field(1)?;
        e.array(self.labels.len() as u64)?;
        for label in &self.labels {
            label.encode(e)?;
        }
        e.field(2)?;
        e.array(self.values.len() as u64)?;
        for value in &self.values {
            value.encode(e)?;
        }
        Ok(())
    }
}

impl<L: WireDecode> WireDecode for SignatureValues<L> {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        d.expect_map(2)?;
        let labels = d.field(1, |d| d.decode_array(|d, _| L::decode(d)))?;
        let scope = References {
            labels: labels.len(),
            parameters: 0,
        };
        let values = d.field(2, |d| {
            d.decode_array(|d, _| {
                let value = Value::decode(d)?;
                scope
                    .value(&value)
                    .map_err(|kind| WireError::new(kind, d.path().clone(), Some(d.position())))?;
                Ok(value)
            })
        })?;
        Ok(Self { labels, values })
    }
}
