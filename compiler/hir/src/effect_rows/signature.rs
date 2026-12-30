use super::*;
use scoop_wire::cbor::EncodeError;
use scoop_wire::{Decoder, Encoder, WireDecode, WireEncode, WireError, WireErrorKind};
use std::collections::BTreeMap;

mod values;
pub use values::SignatureValues;

fn label_projector<'a, L, M: Copy + Ord + 'a, E>(
    labels: &'a mut Vec<L>,
    mut project: impl FnMut(&M) -> Result<L, E> + 'a,
) -> impl FnMut(&M) -> Result<Label, E> + 'a {
    let mut positions = BTreeMap::new();
    move |key| {
        if let Some(index) = positions.get(key) {
            return Ok(*index);
        }
        // Distinct TypeIds fit in the source arena's u32 domain.
        let index = Label(labels.len() as u32);
        labels.push(project(key)?);
        positions.insert(*key, index);
        Ok(index)
    }
}

/// A label in one declaration's signature type table. Separate from the
/// effect binder position even when both happen to have the same number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Label(u32);

/// Each referenced ordinary type is projected and resolved once, including
/// ancestors shared between multiple exception paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureContract<L> {
    labels: Vec<L>,
    contract: Contract<Label>,
}

impl<L> SignatureContract<L> {
    pub fn receiver_rows(&self) -> u32 {
        self.contract.receiver_rows
    }

    pub fn result_rows(&self) -> usize {
        match &self.contract.result {
            Value::Instance { rows, .. } => rows.len(),
            _ => 0,
        }
    }

    pub(crate) fn parameter_count(&self) -> usize {
        self.contract.params.len()
    }

    pub(crate) fn order_requirements(&mut self, order: &[usize]) {
        if order.iter().copied().ne(0..order.len()) {
            let source = &self.contract.requirements;
            self.contract.requirements = order.iter().map(|&i| source[i].clone()).collect();
        }
    }

    pub(crate) fn project<M: Ord + Copy, E>(
        source: &Contract<M>,
        project: impl FnMut(&M) -> Result<L, E>,
    ) -> Result<Self, E> {
        let mut labels = Vec::new();
        let contract = source.try_map(label_projector(&mut labels, project))?;
        Ok(Self { labels, contract })
    }

    pub(crate) fn resolve<M, E>(
        self,
        label: impl FnMut(L) -> Result<M, E>,
    ) -> Result<SignatureContract<M>, E> {
        Ok(SignatureContract {
            labels: self
                .labels
                .into_iter()
                .map(label)
                .collect::<Result<_, _>>()?,
            contract: self.contract,
        })
    }

    pub fn labels(&self) -> &[L] {
        &self.labels
    }

    pub fn map<M: Clone>(&self, mut label: impl FnMut(&L) -> M) -> Contract<M> {
        let Ok(value) = self.try_map(|key| Ok::<_, Infallible>(label(key)));
        value
    }

    pub fn try_map<M: Clone, E>(
        &self,
        label: impl FnMut(&L) -> Result<M, E>,
    ) -> Result<Contract<M>, E> {
        let labels = self
            .labels
            .iter()
            .map(label)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self.contract.map(|key| labels[key.0 as usize].clone()))
    }
}

impl WireEncode for Label {
    fn encode(&self, e: &mut Encoder) -> Result<(), EncodeError> {
        e.unsigned(u64::from(self.0))
    }
}

impl WireDecode for Label {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        d.u32().map(Self)
    }
}

impl<L: WireEncode> WireEncode for SignatureContract<L> {
    fn encode(&self, e: &mut Encoder) -> Result<(), EncodeError> {
        e.map(2)?;
        e.field(1)?;
        e.array(self.labels.len() as u64)?;
        for label in &self.labels {
            label.encode(e)?;
        }
        e.field(2)?;
        self.contract.encode(e)
    }
}

impl<L: WireDecode> WireDecode for SignatureContract<L> {
    fn decode(d: &mut Decoder<'_>) -> Result<Self, WireError> {
        d.expect_map(2)?;
        let labels = d.field(1, |d| d.decode_array(|d, _| L::decode(d)))?;
        let contract = d.field(2, |d| {
            let contract = Contract::decode(d)?;
            let scope = References {
                labels: labels.len(),
                parameters: contract.bounds.len(),
            };
            scope
                .check(&contract)
                .map_err(|kind| WireError::new(kind, d.path().clone(), Some(d.position())))?;
            Ok(contract)
        })?;
        Ok(Self { labels, contract })
    }
}

struct References {
    labels: usize,
    parameters: usize,
}

impl References {
    fn check(&self, contract: &Contract<Label>) -> Result<(), WireErrorKind> {
        if contract.receiver_rows as usize > contract.bounds.len() {
            return Err(WireErrorKind::InvalidLength {
                expected: contract.bounds.len() as u64,
                actual: contract.receiver_rows.into(),
            });
        }
        for bound in &contract.bounds {
            self.fixed(bound)?;
        }
        for row in &contract.requirements {
            self.row(row)?;
        }
        self.row(&contract.row)?;
        self.inputs(&contract.normal.hits)?;
        for value in &contract.params {
            self.value(value)?;
        }
        self.value(&contract.result)
    }

    fn value(&self, value: &Value<Label>) -> Result<(), WireErrorKind> {
        let children = match value {
            Value::Plain => return Ok(()),
            Value::Instance { arguments, rows } => {
                for row in rows {
                    self.row(row)?;
                }
                return self.value(arguments);
            }
            Value::Function {
                row,
                result,
                params,
            } => {
                self.row(row)?;
                self.value(result)?;
                params
            }
            Value::Group(values) | Value::Invariant(values) => values,
        };
        for child in children {
            self.value(child)?;
        }
        Ok(())
    }

    fn row(&self, row: &Row<Label>) -> Result<(), WireErrorKind> {
        self.fixed(&row.constant)?;
        self.inputs(&row.pass)?;
        for (param, trigger, output) in &row.emit {
            check_index(param.0, self.parameters)?;
            self.fixed(trigger)?;
            self.fixed(output)?;
        }
        Ok(())
    }

    fn inputs(&self, inputs: &[(Parameter, Fixed<Label>)]) -> Result<(), WireErrorKind> {
        for (param, set) in inputs {
            check_index(param.0, self.parameters)?;
            self.fixed(set)?;
        }
        Ok(())
    }

    fn fixed(&self, set: &Fixed<Label>) -> Result<(), WireErrorKind> {
        for case in &set.cases {
            for region in case
                .boundaries
                .iter()
                .chain(case.tests.iter().map(|(region, _)| region))
            {
                match region {
                    Region::Bindings | Region::Markers => (),
                    Region::Marker(label) | Region::Binding(label) => {
                        check_index(label.0, self.labels)?
                    }
                    Region::Exact(path) | Region::Family(path) => {
                        for label in path {
                            check_index(label.0, self.labels)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn check_index(index: u32, length: usize) -> Result<(), WireErrorKind> {
    if index as usize >= length {
        Err(WireErrorKind::InvalidIndex {
            index: u64::from(index),
            length: length as u64,
        })
    } else {
        Ok(())
    }
}
