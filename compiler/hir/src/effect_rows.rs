//! Static callable effects on the source side of HIR. These records carry
//! labels and quantified input positions, never solver state or machine ABI.

use std::convert::Infallible;

mod signature;
mod wire;
pub use signature::{SignatureContract, SignatureValues};

/// Position in a callable's effect binder list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Parameter(pub u32);

/// Exception paths begin immediately below Throwable. The empty path
/// designates Throwable itself. A family includes future subclasses.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Region<L> {
    Markers,
    Bindings,
    Family(Vec<L>),
    Marker(L),
    Binding(L),
    Exact(Vec<L>),
}

/// A branch of a fixed set. The tests describe any unresolved type
/// applications. Each boundary flips membership below its parent.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Case<L> {
    pub tests: Vec<(Region<L>, bool)>,
    pub boundaries: Vec<Region<L>>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fixed<L> {
    pub cases: Vec<Case<L>>,
}

/// A pass range is the part of the parameter that survives filtering.
/// Each emission records its input parameter, trigger and output.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Row<L, P = Parameter> {
    pub constant: Fixed<L>,
    pub pass: Vec<(P, Fixed<L>)>,
    pub emit: Vec<(P, Fixed<L>, Fixed<L>)>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Condition<L, P = Parameter> {
    pub unconditional: bool,
    pub hits: Vec<(P, Fixed<L>)>,
}

/// Nested value positions retain their own invocation contracts.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Value<L> {
    Plain,
    /// Positive rows in nominal declaration order, independent of generic arguments.
    Instance {
        arguments: Box<Value<L>>,
        rows: Vec<Row<L>>,
    },
    Function {
        row: Row<L>,
        params: Vec<Value<L>>,
        result: Box<Value<L>>,
    },
    Group(Vec<Value<L>>),
    Invariant(Vec<Value<L>>),
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BindingAccess {
    pub read: bool,
    pub write: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Contract<L> {
    /// Indexed by ordinary type parameter. Trailing unused positions are omitted.
    pub binding_access: Vec<BindingAccess>,
    /// Number of trailing row parameters provided by the method receiver.
    pub receiver_rows: u32,
    pub params: Vec<Value<L>>,
    pub result: Value<L>,
    pub row: Row<L>,
    pub normal: Condition<L>,
    pub bounds: Vec<Fixed<L>>,
    /// Flattened by type parameter, in the same order as its member requirements.
    pub requirements: Vec<Row<L>>,
}

impl<L> Region<L> {
    pub fn try_map<M, E>(&self, mut label: impl FnMut(&L) -> Result<M, E>) -> Result<Region<M>, E> {
        Ok(match self {
            Self::Markers => Region::Markers,
            Self::Bindings => Region::Bindings,
            Self::Marker(key) => Region::Marker(label(key)?),
            Self::Binding(key) => Region::Binding(label(key)?),
            Self::Family(path) => Region::Family(path.iter().map(label).collect::<Result<_, _>>()?),
            Self::Exact(path) => Region::Exact(path.iter().map(label).collect::<Result<_, _>>()?),
        })
    }
}

impl<L> Fixed<L> {
    pub fn try_map<M, E>(&self, mut label: impl FnMut(&L) -> Result<M, E>) -> Result<Fixed<M>, E> {
        let cases = self
            .cases
            .iter()
            .map(|case| {
                Ok(Case {
                    tests: case
                        .tests
                        .iter()
                        .map(|(test, positive)| Ok((test.try_map(&mut label)?, *positive)))
                        .collect::<Result<_, E>>()?,
                    boundaries: case
                        .boundaries
                        .iter()
                        .map(|region| region.try_map(&mut label))
                        .collect::<Result<_, E>>()?,
                })
            })
            .collect::<Result<_, E>>()?;
        Ok(Fixed { cases })
    }
}

impl<L, P> Row<L, P> {
    pub fn try_map_keys<M, Q, E>(
        &self,
        mut label: impl FnMut(&L) -> Result<M, E>,
        mut param: impl FnMut(&P) -> Result<Q, E>,
    ) -> Result<Row<M, Q>, E> {
        Ok(Row {
            constant: self.constant.try_map(&mut label)?,
            pass: self
                .pass
                .iter()
                .map(|(p, range)| Ok((param(p)?, range.try_map(&mut label)?)))
                .collect::<Result<_, E>>()?,
            emit: self
                .emit
                .iter()
                .map(|(p, trigger, output)| {
                    Ok((
                        param(p)?,
                        trigger.try_map(&mut label)?,
                        output.try_map(&mut label)?,
                    ))
                })
                .collect::<Result<_, E>>()?,
        })
    }
}

impl<L, P> Condition<L, P> {
    pub fn try_map_keys<M, Q, E>(
        &self,
        mut label: impl FnMut(&L) -> Result<M, E>,
        mut param: impl FnMut(&P) -> Result<Q, E>,
    ) -> Result<Condition<M, Q>, E> {
        Ok(Condition {
            unconditional: self.unconditional,
            hits: self
                .hits
                .iter()
                .map(|(p, trigger)| Ok((param(p)?, trigger.try_map(&mut label)?)))
                .collect::<Result<_, E>>()?,
        })
    }
}

impl<L> Value<L> {
    pub fn map<M>(&self, mut label: impl FnMut(&L) -> M) -> Value<M> {
        let Ok(value) = self.try_map(|key| Ok::<_, Infallible>(label(key)));
        value
    }

    pub fn try_map<M, E>(&self, mut label: impl FnMut(&L) -> Result<M, E>) -> Result<Value<M>, E> {
        self.map_inner(&mut label)
    }

    fn map_inner<M, E>(&self, label: &mut impl FnMut(&L) -> Result<M, E>) -> Result<Value<M>, E> {
        Ok(match self {
            Self::Plain => Value::Plain,
            Self::Instance { arguments, rows } => Value::Instance {
                arguments: Box::new(arguments.map_inner(label)?),
                rows: rows
                    .iter()
                    .map(|row| row.try_map_keys(&mut *label, |p| Ok(*p)))
                    .collect::<Result<_, _>>()?,
            },
            Self::Function {
                row,
                params,
                result,
            } => Value::Function {
                row: row.try_map_keys(&mut *label, |p| Ok(*p))?,
                params: params
                    .iter()
                    .map(|value| value.map_inner(label))
                    .collect::<Result<_, _>>()?,
                result: Box::new(result.map_inner(label)?),
            },
            Self::Invariant(values) => Value::Invariant(
                values
                    .iter()
                    .map(|v| v.map_inner(label))
                    .collect::<Result<_, _>>()?,
            ),
            Self::Group(values) => Value::Group(
                values
                    .iter()
                    .map(|value| value.map_inner(label))
                    .collect::<Result<_, _>>()?,
            ),
        })
    }
}

impl<L> Contract<L> {
    pub fn map<M>(&self, mut label: impl FnMut(&L) -> M) -> Contract<M> {
        let Ok(value) = self.try_map(|key| Ok::<_, Infallible>(label(key)));
        value
    }

    pub fn try_map<M, E>(
        &self,
        mut label: impl FnMut(&L) -> Result<M, E>,
    ) -> Result<Contract<M>, E> {
        Ok(Contract {
            receiver_rows: self.receiver_rows,
            binding_access: self.binding_access.clone(),
            params: self
                .params
                .iter()
                .map(|value| value.map_inner(&mut label))
                .collect::<Result<_, _>>()?,
            result: self.result.map_inner(&mut label)?,
            row: self.row.try_map_keys(&mut label, |p| Ok(*p))?,
            normal: self.normal.try_map_keys(&mut label, |p| Ok(*p))?,
            bounds: self
                .bounds
                .iter()
                .map(|bound| bound.try_map(&mut label))
                .collect::<Result<_, _>>()?,
            requirements: self
                .requirements
                .iter()
                .map(|row| row.try_map_keys(&mut label, |p| Ok(*p)))
                .collect::<Result<_, _>>()?,
        })
    }
}
