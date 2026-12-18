//! Temporary borrow buffers and addressable coroutine slots share linear
//! memory, never engine objects. A sorted list of live intervals supports
//! out-of-order returns. Removing an interval joins both adjacent gaps.
use super::*;
use enc::{
    BlockType::Empty,
    Instruction::*,
    ValType::{I32, I64},
};

// Each header stores the next header, aligned end and previous header.
// The first node is a sentinel whose end follows all static data.
const HEADER: i32 = 16;
const NEXT: u64 = 0;
const END: u64 = 4;
const PREVIOUS: u64 = 8;

fn at(offset: u64) -> enc::MemArg {
    enc::MemArg {
        offset,
        align: 0,
        target: enc::MemArgTarget::Memory(0),
        ordering: None,
    }
}

/// (size: i64) -> nonzero, 16-byte-aligned i32 data address.
pub(super) fn reserve(sentinel: u32) -> enc::Function {
    const SIZE: u32 = 0;
    const PREV: u32 = 1;
    const BASE: u32 = 2;
    const AFTER: u32 = 3;
    const PAGES: u32 = 4;
    const LIMIT: u32 = 5;
    let mut f = enc::Function::new([(4, I32), (1, I64)]);
    for instruction in [
        LocalGet(SIZE),
        I64Const(u32::MAX.into()),
        I64GtU,
        If(Empty),
        Unreachable,
        End,
        // A zero-length buffer still needs a distinct address.
        LocalGet(SIZE),
        LocalGet(SIZE),
        I64Eqz,
        I64ExtendI32U,
        I64Add,
        I64Const(i64::from(HEADER) + 15),
        I64Add,
        I64Const(-16),
        I64And,
        LocalSet(SIZE),
        I32Const(sentinel as i32),
        LocalSet(PREV),
        Block(Empty),
        Loop(Empty),
        LocalGet(PREV),
        I32Load(at(END)),
        LocalTee(BASE),
        I64ExtendI32U,
        LocalGet(SIZE),
        I64Add,
        LocalTee(LIMIT),
        I64Const(u32::MAX.into()),
        I64GtU,
        If(Empty),
        Unreachable,
        End,
        LocalGet(PREV),
        I32Load(at(NEXT)),
        LocalTee(AFTER),
        I32Eqz,
        BrIf(1),
        LocalGet(AFTER),
        LocalGet(LIMIT),
        I32WrapI64,
        I32GeU,
        BrIf(1),
        LocalGet(AFTER),
        LocalSet(PREV),
        Br(0),
        End,
        End,
        LocalGet(LIMIT),
        I64Const(65535),
        I64Add,
        I64Const(16),
        I64ShrU,
        I32WrapI64,
        LocalTee(PAGES),
        MemorySize(0),
        I32GtU,
        If(Empty),
        LocalGet(PAGES),
        MemorySize(0),
        I32Sub,
        MemoryGrow(0),
        I32Const(-1),
        I32Eq,
        If(Empty),
        Unreachable,
        End,
        End,
        LocalGet(BASE),
        LocalGet(AFTER),
        I32Store(at(NEXT)),
        LocalGet(BASE),
        LocalGet(LIMIT),
        I32WrapI64,
        I32Store(at(END)),
        LocalGet(BASE),
        LocalGet(PREV),
        I32Store(at(PREVIOUS)),
        LocalGet(PREV),
        LocalGet(BASE),
        I32Store(at(NEXT)),
        LocalGet(AFTER),
        If(Empty),
        LocalGet(AFTER),
        LocalGet(BASE),
        I32Store(at(PREVIOUS)),
        End,
        LocalGet(BASE),
        I32Const(HEADER),
        I32Add,
        End,
    ] {
        f.instruction(&instruction);
    }
    f
}

pub(super) fn release() -> enc::Function {
    const BASE: u32 = 0;
    const PREV: u32 = 1;
    const AFTER: u32 = 2;
    let mut f = enc::Function::new([(2, I32)]);
    for instruction in [
        LocalGet(BASE),
        I32Const(HEADER),
        I32Sub,
        LocalTee(BASE),
        I32Load(at(PREVIOUS)),
        LocalTee(PREV),
        LocalGet(BASE),
        I32Load(at(NEXT)),
        LocalTee(AFTER),
        I32Store(at(NEXT)),
        LocalGet(AFTER),
        If(Empty),
        LocalGet(AFTER),
        LocalGet(PREV),
        I32Store(at(PREVIOUS)),
        End,
        End,
    ] {
        f.instruction(&instruction);
    }
    f
}

/// The first imported global, if present, is the immutable base of the
/// aligned allocation made by the C runtime before GC module instantiation.
#[derive(Clone, Copy, Default)]
pub(super) struct Base {
    pub memory: Option<u32>,
    pub table: Option<u32>,
}

impl Base {
    pub(super) fn imported(self) -> bool {
        self.memory.is_some()
    }

    pub(super) fn absolute(self, body: &mut enc::Function) -> &mut enc::Function {
        if let Some(base) = self.memory {
            body.instruction(&GlobalGet(base)).instruction(&I32Add);
        }
        body
    }

    pub(super) fn address(self, body: &mut enc::Function, offset: u32) -> &mut enc::Function {
        self.absolute(body.instruction(&I32Const(offset as i32)))
    }

    pub(super) fn global(self, defined: u32) -> Result<u32, Error> {
        defined
            .checked_add(u32::from(self.imported()) + u32::from(self.table.is_some()))
            .ok_or(Error::IndexOverflow)
    }
}

/// Forward to the same allocator as C. Preserve the language's i64 size and
/// non-null zero-size contract before narrowing to the unsigned C size_t.
pub(super) fn reserve_in_c(memalign: u32) -> enc::Function {
    let mut f = enc::Function::new([(1, I32)]);
    for instruction in [
        LocalGet(0),
        I64Const(u32::MAX.into()),
        I64GtU,
        If(Empty),
        Unreachable,
        End,
        I32Const(16),
        LocalGet(0),
        I32WrapI64,
        LocalGet(0),
        I64Eqz,
        I32Add,
        Call(memalign),
        LocalTee(1),
        I32Eqz,
        If(Empty),
        Unreachable,
        End,
        LocalGet(1),
        End,
    ] {
        f.instruction(&instruction);
    }
    f
}
