//! Source-ordered array operands shared by native and GC storage.
use super::*;

/// A declared struct field, before storage projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrayField(pub u32);

#[derive(Debug)]
pub enum ArrayAllocation<A, M = ()> {
    /// Long count after MIR's nonnegative guard. Native overflow needs
    /// a message global, whereas an engine trap carries no extra operand.
    Dynamic {
        count: Value,
        overflow_message: M,
    },
    Literal {
        elements: Vec<Value>,
    },
    Assembly {
        parts: Vec<ArrayAssemblyPart>,
        overflow_message: M,
    },
    Clone {
        operand: Value,
        source_type: A,
    },
}

impl<A, M> ArrayAllocation<A, M> {
    pub fn operands(&self) -> impl Iterator<Item = Value> + '_ {
        let (single, elements, parts): (_, &[Value], &[ArrayAssemblyPart]) = match self {
            Self::Dynamic { count, .. } | Self::Clone { operand: count, .. } => {
                (Some(*count), &[], &[])
            }
            Self::Literal { elements } => (None, elements, &[]),
            Self::Assembly { parts, .. } => (None, &[], parts),
        };
        single
            .into_iter()
            .chain(elements.iter().copied())
            .chain(parts.iter().map(|part| match part {
                ArrayAssemblyPart::CopyArray(value) | ArrayAssemblyPart::Element(value) => *value,
            }))
    }
}

/// A field write identifies a declared field on native or a column start
/// on Wasm. Whole-element stores and reads also cover zero-sized elements.
#[derive(Debug, Clone, Copy)]
pub enum ArrayAccess<F> {
    Len {
        out: TempId,
        operand: Value,
    },
    Get {
        out: TempId,
        array: Value,
        index: Value,
    },
    Set {
        array: Value,
        index: Value,
        field: Option<F>,
        value: Value,
    },
}

impl<F> ArrayAccess<F> {
    pub fn operands(&self) -> impl Iterator<Item = Value> {
        match self {
            Self::Len { operand, .. } => [Some(*operand), None, None],
            Self::Get { array, index, .. } => [Some(*array), Some(*index), None],
            Self::Set {
                array,
                index,
                value,
                ..
            } => [Some(*array), Some(*index), Some(*value)],
        }
        .into_iter()
        .flatten()
    }

    pub fn out(&self) -> Option<TempId> {
        match self {
            Self::Len { out, .. } | Self::Get { out, .. } => Some(*out),
            Self::Set { .. } => None,
        }
    }
}
