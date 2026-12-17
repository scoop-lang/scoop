use crate::{ArrayTypeId, TypeDescriptorRef, Value};

/// A source range whose UTF-8 and byte bounds were established by core.
/// Raw memory must remain stable across allocation; objects are relocated.
#[derive(Debug, Clone, Copy)]
pub enum StringCopySource<A = ArrayTypeId> {
    Zeroed(Value),
    Utf8 {
        pointer: Value,
        length: Value,
    },
    Slice {
        string: Value,
        start: Value,
        end: Value,
    },
    Bytes {
        array: Value,
        array_type: A,
    },
    BytePrefix {
        array: Value,
        array_type: A,
        length: Value,
    },
    String(Value),
}

impl<A> StringCopySource<A> {
    pub fn operands(self) -> impl Iterator<Item = Value> {
        match self {
            Self::Zeroed(length) => [Some(length), None, None],
            Self::Utf8 { pointer, length } => [Some(pointer), Some(length), None],
            Self::Slice { string, start, end } => [Some(string), Some(start), Some(end)],
            Self::Bytes { array, .. } | Self::String(array) => [Some(array), None, None],
            Self::BytePrefix { array, length, .. } => [Some(array), Some(length), None],
        }
        .into_iter()
        .flatten()
    }
}

#[derive(Debug, Clone, Copy)]
pub enum StringCopyTarget {
    String(TypeDescriptorRef),
    Bytes(ArrayTypeId),
}

/// Source bytes for a write into an existing managed byte array.
#[derive(Debug, Clone, Copy)]
pub enum ByteCopySource<A = ArrayTypeId> {
    String(Value),
    Prefix {
        array: Value,
        array_type: A,
        length: Value,
    },
    Range {
        array: Value,
        array_type: A,
        start: Value,
        length: Value,
        overlapping: bool,
    },
    Raw {
        pointer: Value,
        length: Value,
    },
}

impl<A> ByteCopySource<A> {
    pub fn operands(self) -> impl Iterator<Item = Value> {
        match self {
            Self::String(string) => [Some(string), None, None],
            Self::Prefix { array, length, .. } => [Some(array), Some(length), None],
            Self::Range {
                array,
                start,
                length,
                ..
            } => [Some(array), Some(start), Some(length)],
            Self::Raw { pointer, length } => [Some(pointer), Some(length), None],
        }
        .into_iter()
        .flatten()
    }
}

#[derive(Clone, Debug, Default)]
pub enum CopySizeProfile {
    #[default]
    None,
    Record(Box<scoop_profile::Counter>),
    Size {
        bytes: u64,
        weights: [u32; 2],
    },
}
