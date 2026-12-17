//! Closed host ABI. These names are shared by target checking and Wasm emission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WasmHostImport {
    Write,
    Flush,
    ArgCount,
    ArgSize,
    ArgRead,
    Exit,
    TestEvent,
}

impl WasmHostImport {
    pub fn from_symbol(symbol: &str) -> Option<Self> {
        let name = symbol.strip_prefix("scoop_host_")?;
        [
            Self::Write,
            Self::Flush,
            Self::ArgCount,
            Self::ArgSize,
            Self::ArgRead,
            Self::Exit,
            Self::TestEvent,
        ]
        .into_iter()
        .find(|i| i.name() == name)
    }
    pub const fn name(self) -> &'static str {
        match self {
            Self::Write => "write",
            Self::Flush => "flush",
            Self::ArgCount => "arg_count",
            Self::ArgSize => "arg_size",
            Self::ArgRead => "arg_read",
            Self::Exit => "exit",
            Self::TestEvent => "test_event",
        }
    }
    pub const fn parameters(self) -> &'static [WasmHostValue] {
        use WasmHostValue::*;
        match self {
            Self::Write | Self::ArgRead => &[Int, Bytes, UInt],
            Self::TestEvent => &[Bytes, UInt],
            Self::Exit | Self::Flush | Self::ArgSize => &[Int],
            Self::ArgCount => &[],
        }
    }

    pub const fn result(self) -> WasmHostValue {
        use WasmHostValue::*;
        match self {
            Self::ArgCount => Int,
            Self::ArgSize => UInt,
            Self::Exit => Nothing,
            Self::Write | Self::Flush | Self::ArgRead | Self::TestEvent => Unit,
        }
    }

    pub const fn parameter_count(self) -> usize {
        self.parameters().len()
    }

    pub const fn returns_i32(self) -> bool {
        matches!(self.result(), WasmHostValue::Int | WasmHostValue::UInt)
    }
}

/// The source signature distinguishes values which have the same i32 ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WasmHostValue {
    Int,
    UInt,
    Bytes,
    Unit,
    Nothing,
}

pub const WASM_ALLOCATION_OVERFLOW: &str = "scoop_wasm_allocation_overflow";
