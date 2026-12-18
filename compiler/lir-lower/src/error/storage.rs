use scoop_lir as lir;

/// Fallible physical construction inside MIR-to-LIR lowering. No invalid
/// geometry is converted to a placeholder shape or deferred backend panic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StorageLoweringError {
    Replay(lir::StorageReplayError),
    Shape(lir::TypeInstanceShapeError),
    EnumGeometry(lir::EnumStorageGeometryErrorV1),
    Scan(lir::RefScanValidationError),
    ByteLayout(lir::ByteLayoutError),
    ValueBinding(lir::ValueBindingError),
    BoxDescriptor(lir::BoxDescriptorError),
    AbiClassification(lir::ScoopAbiClassificationError),
    MissingClass(scoop_mir::ClassId),
    MissingClassField {
        class: scoop_mir::ClassId,
        index: u32,
    },
    ClassFieldTypeMismatch {
        class: scoop_mir::ClassId,
        index: u32,
    },
    InvalidRepresentation(&'static str),
    Function {
        name: String,
        error: Box<StorageLoweringError>,
    },
}

pub(crate) type StorageResult<T> = Result<T, StorageLoweringError>;

macro_rules! from_error {
    ($type:ty, $variant:ident) => {
        impl From<$type> for StorageLoweringError {
            fn from(source: $type) -> Self {
                Self::$variant(source)
            }
        }
    };
}

from_error!(lir::StorageReplayError, Replay);
from_error!(lir::TypeInstanceShapeError, Shape);
from_error!(lir::EnumStorageGeometryErrorV1, EnumGeometry);
from_error!(lir::RefScanValidationError, Scan);
from_error!(lir::ByteLayoutError, ByteLayout);
from_error!(lir::ValueBindingError, ValueBinding);
from_error!(lir::BoxDescriptorError, BoxDescriptor);
from_error!(lir::ScoopAbiClassificationError, AbiClassification);

impl std::fmt::Display for StorageLoweringError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Function { name, error } => write!(formatter, "LIR lowering of {name}: {error}"),
            Self::MissingClass(class) => write!(
                formatter,
                "LIR object storage refers to missing class {class:?}"
            ),
            Self::MissingClassField { class, index } => write!(
                formatter,
                "LIR object storage refers to missing field {index} of class {class:?}"
            ),
            Self::ClassFieldTypeMismatch { class, index } => write!(
                formatter,
                "LIR operand type differs from field {index} of class {class:?}"
            ),
            _ => write!(formatter, "LIR storage layout failed: {self:?}"),
        }
    }
}
impl std::error::Error for StorageLoweringError {}

impl From<StorageLoweringError> for super::LirLoweringError {
    fn from(source: StorageLoweringError) -> Self {
        Self::StorageReplay(source)
    }
}
