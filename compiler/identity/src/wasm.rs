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
    pub const fn parameter_count(self) -> usize {
        match self {
            Self::Write | Self::ArgRead => 3,
            Self::TestEvent => 2,
            Self::Exit | Self::Flush | Self::ArgSize => 1,
            Self::ArgCount => 0,
        }
    }
    pub const fn returns_i32(self) -> bool {
        matches!(self, Self::ArgCount | Self::ArgSize)
    }
}
