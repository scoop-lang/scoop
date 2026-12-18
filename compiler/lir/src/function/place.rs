use super::{LirType, NativeValue, ZeroSizedValue};

/// A logical value whose exact identity survives payload elision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogicalZstValue {
    exact: scoop_identity::PersistentExactTypeId,
    representation: ZeroSizedValue,
}

impl LogicalZstValue {
    pub const fn new(
        exact: scoop_identity::PersistentExactTypeId,
        representation: ZeroSizedValue,
    ) -> Self {
        Self {
            exact,
            representation,
        }
    }

    pub const fn exact(&self) -> scoop_identity::PersistentExactTypeId {
        self.exact
    }

    pub const fn representation(&self) -> &ZeroSizedValue {
        &self.representation
    }
}

/// The owner of a local's address, including zero-sized address tokens.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalPlaceLifetime {
    FunctionActivation,
    CoroutineFrame { parameter: u32, offset: u64 },
}

/// LIR owns the decision to allocate a value slot, an identity token, or no
/// storage. Codegen must never infer that decision from an LLVM empty struct.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LocalStorage {
    Wasm {
        ty: LirType,
        place: crate::wasm::Place,
    },
    LogicalZst(LogicalZstValue),
    AddressableZst(LogicalZstValue),
    NonZero(NativeValue),
    /// A typed binding to the caller-provided sret address. It owns no frame storage.
    IncomingResult(NativeValue),
}

impl LocalStorage {
    /// Linear locals have no component slots. Read them at the expression's
    /// evaluation point, before a later operand can write through an alias.
    pub const fn needs_value_snapshot(&self) -> bool {
        matches!(
            self,
            Self::Wasm {
                place: crate::wasm::Place::Linear { .. } | crate::wasm::Place::AddressToken { .. },
                ..
            }
        )
    }

    pub const fn ty(&self) -> &LirType {
        match self {
            Self::Wasm { ty, .. } => ty,
            Self::LogicalZst(value) | Self::AddressableZst(value) => {
                value.representation().storage_type()
            }
            Self::NonZero(value) | Self::IncomingResult(value) => value.storage_type(),
        }
    }

    pub const fn value(&self) -> Option<&NativeValue> {
        match self {
            Self::NonZero(value) | Self::IncomingResult(value) => Some(value),
            Self::Wasm { .. } | Self::LogicalZst(_) | Self::AddressableZst(_) => None,
        }
    }

    pub const fn is_zst(&self) -> bool {
        match self {
            Self::Wasm {
                place: crate::wasm::Place::Components(parts),
                ..
            } => parts.is_empty(),
            Self::Wasm {
                place: crate::wasm::Place::AddressToken { .. },
                ..
            }
            | Self::LogicalZst(_)
            | Self::AddressableZst(_) => true,
            Self::Wasm { .. } | Self::NonZero(_) | Self::IncomingResult(_) => false,
        }
    }
}

/// One semantic local, including locals that have no physical payload.
#[derive(Debug)]
pub struct Local {
    pub name: String,
    storage: LocalStorage,
    lifetime: LocalPlaceLifetime,
}

impl Local {
    pub fn new(name: impl Into<String>, storage: LocalStorage) -> Self {
        Self {
            name: name.into(),
            storage,
            lifetime: LocalPlaceLifetime::FunctionActivation,
        }
    }

    pub fn in_coroutine_frame(mut self, parameter: u32, offset: u64) -> Self {
        debug_assert!(
            matches!(&self.storage, LocalStorage::AddressableZst(_))
                || matches!(&self.storage,LocalStorage::Wasm{place:crate::wasm::Place::Linear{offset:at,..}|crate::wasm::Place::AddressToken{offset:at},..} if u64::from(*at)==offset)
                || matches!(&self.storage, LocalStorage::NonZero(value) if !value.scan().contains_reference())
        );
        self.lifetime = LocalPlaceLifetime::CoroutineFrame { parameter, offset };
        self
    }

    pub const fn lifetime(&self) -> LocalPlaceLifetime {
        self.lifetime
    }

    pub const fn ty(&self) -> &LirType {
        self.storage.ty()
    }

    pub const fn storage(&self) -> &LocalStorage {
        &self.storage
    }
}
