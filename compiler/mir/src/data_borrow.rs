/// Exact backing object used by a scoped data borrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorrowDataSource {
    Array(crate::ClassId),
    String,
}

/// MIR keeps both the object and its scoped state live through every cleanup.
/// The backend decides whether that state names a pin or a linear interval.
#[derive(Debug, Clone)]
pub enum DataBorrowOperationKind<E> {
    Begin,
    End { state: Box<E> },
    DataPointer,
    Length,
}

#[derive(Debug, Clone)]
pub struct DataBorrowOperation<E> {
    pub source: BorrowDataSource,
    pub kind: DataBorrowOperationKind<E>,
    pub object: Box<E>,
}

impl<E> DataBorrowOperation<E> {
    pub fn name(&self) -> &'static str {
        match self.kind {
            DataBorrowOperationKind::Begin => "BorrowBegin",
            DataBorrowOperationKind::End { .. } => "BorrowEnd",
            DataBorrowOperationKind::DataPointer => "BorrowDataPointer",
            DataBorrowOperationKind::Length => "BorrowDataLength",
        }
    }

    pub fn operands(&self) -> impl Iterator<Item = &E> {
        std::iter::once(self.object.as_ref()).chain(match &self.kind {
            DataBorrowOperationKind::End { state } => Some(state.as_ref()),
            _ => None,
        })
    }

    pub fn operands_mut(&mut self) -> impl Iterator<Item = &mut E> {
        std::iter::once(self.object.as_mut()).chain(match &mut self.kind {
            DataBorrowOperationKind::End { state } => Some(state.as_mut()),
            _ => None,
        })
    }

    pub fn map<T>(&self, mut lower: impl FnMut(&E) -> T) -> DataBorrowOperation<T> {
        use DataBorrowOperationKind as K;
        DataBorrowOperation {
            source: self.source,
            object: Box::new(lower(&self.object)),
            kind: match &self.kind {
                K::Begin => K::Begin,
                K::End { state } => K::End {
                    state: Box::new(lower(state)),
                },
                K::DataPointer => K::DataPointer,
                K::Length => K::Length,
            },
        }
    }
}
