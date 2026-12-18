//! A private anyref table holds live registrations. A vacant slot holds the
//! next free index as an i31. Linear context blocks contain only an index.
use super::*;
use enc::{BlockType::Empty, Instruction::*, ValType::I32};

const REF: ValType = ValType::Ref(enc::RefType::ANYREF);
const ENTRY: u32 = 0;
const ONCE: u32 = 1;
const CLOSURE: u32 = 2;
const SNAPSHOT: u32 = 3;
const ERROR: u32 = 4;
const OWNERS: u32 = 5;
const ACTIVE: u32 = 6;
const CLAIMED: u32 = 7;

pub(super) struct Registry {
    pub table: u32,
    pub head: u32,
    pub reserve: u32,
    pub release: u32,
}

fn word() -> enc::MemArg {
    enc::MemArg {
        offset: 0,
        align: 2,
        target: enc::MemArgTarget::Memory(0),
        ordering: None,
    }
}

fn ops<const N: usize>(f: &mut enc::Function, instructions: [Op<'static>; N]) {
    for op in instructions {
        f.instruction(&op);
    }
}

impl Registry {
    pub fn emit(
        &self,
        types: &mut enc::TypeSection,
        next: &mut u32,
        globals: &mut enc::GlobalSection,
        declarations: &mut enc::FunctionSection,
        code: &mut enc::CodeSection,
    ) -> Result<(), Error> {
        globals.global(
            enc::GlobalType {
                val_type: I32,
                mutable: true,
                shared: false,
            },
            &enc::ConstExpr::i32_const(0),
        );
        let record = host::reserve(next)?;
        types.ty().struct_(
            [I32, I32, REF, REF, REF, I32, I32, I32].map(|ty| enc::FieldType {
                element_type: enc::StorageType::Val(ty),
                mutable: true,
            }),
        );
        for op in CallbackOp::ALL {
            use CallbackOp as C;
            let (params, results): (&[ValType], &[ValType]) = match op {
                C::Register => (&[I32, I32, REF, REF], &[I32, I32]),
                C::Enter | C::State => (&[I32, I32], &[I32]),
                C::Closure | C::Snapshot => (&[I32], &[REF]),
                C::Failure => (&[I32, I32], &[REF]),
                C::Leave => (&[I32, REF], &[]),
                C::Retain | C::Release => (&[I32, I32], &[]),
            };
            declarations.function(host::reserve(next)?);
            types
                .ty()
                .function(params.iter().copied(), results.iter().copied());
            let mut f = if op == C::Register {
                self.register(record)
            } else {
                self.access(op, record, index(params.len())?)
            };
            f.instruction(&End);
            code.function(&f);
        }
        Ok(())
    }

    fn register(&self, record: u32) -> enc::Function {
        const ADDRESS: u32 = 4;
        const SLOT: u32 = 5;
        let mut f = enc::Function::new([(2, I32)]);
        ops(
            &mut f,
            [
                I64Const(4),
                Call(self.reserve),
                LocalSet(ADDRESS),
                GlobalGet(self.head),
                LocalTee(SLOT),
                I32Eqz,
                If(Empty),
                RefNull(enc::HeapType::ANY),
                I32Const(1),
                TableGrow(self.table),
                LocalTee(SLOT),
                I32Const(-1),
                I32Eq,
                If(Empty),
                Unreachable,
                End,
                Else,
                LocalGet(SLOT),
                TableGet(self.table),
                RefCastNonNull(enc::HeapType::I31),
                I31GetU,
                GlobalSet(self.head),
                End,
                LocalGet(ADDRESS),
                LocalGet(SLOT),
                I32Store(word()),
                LocalGet(SLOT),
                LocalGet(0),
                LocalGet(1),
                LocalGet(2),
                LocalGet(3),
                RefNull(enc::HeapType::ANY),
                I32Const(1),
                I32Const(0),
                I32Const(0),
                StructNew(record),
                TableSet(self.table),
                LocalGet(0),
                LocalGet(ADDRESS),
            ],
        );
        f
    }

    fn access(&self, op: CallbackOp, record: u32, local: u32) -> enc::Function {
        use CallbackOp as C;
        let heap_type = enc::HeapType::Concrete(record);
        let mut f = enc::Function::new([(
            1,
            ValType::Ref(enc::RefType {
                heap_type,
                nullable: true,
            }),
        )]);
        let get = |field_index| StructGet {
            struct_type_index: record,
            field_index,
        };
        let set = |field_index| StructSet {
            struct_type_index: record,
            field_index,
        };
        let item = || LocalGet(local);
        let context = if matches!(op, C::Closure | C::Snapshot | C::Leave) {
            0
        } else {
            1
        };
        ops(
            &mut f,
            [
                LocalGet(context),
                I32Load(word()),
                TableGet(self.table),
                RefCastNonNull(heap_type),
                LocalSet(local),
            ],
        );
        if context == 1 {
            ops(
                &mut f,
                [
                    item(),
                    get(ENTRY),
                    LocalGet(0),
                    I32Ne,
                    If(Empty),
                    Unreachable,
                    End,
                    item(),
                    get(OWNERS),
                    I32Eqz,
                    If(Empty),
                    Unreachable,
                    End,
                ],
            );
        }
        match op {
            C::Register => unreachable!("separate registration body"),
            C::Closure => ops(&mut f, [item(), get(CLOSURE)]),
            C::Snapshot => ops(&mut f, [item(), get(SNAPSHOT)]),
            C::Failure => ops(&mut f, [item(), get(ERROR)]),
            C::State => ops(
                &mut f,
                [
                    // ForeignCallbackStates guarantees the four tag positions.
                    I32Const(3),
                    I32Const(1),
                    I32Const(2),
                    I32Const(0),
                    item(),
                    get(CLAIMED),
                    Select,
                    item(),
                    get(ACTIVE),
                    Select,
                    item(),
                    get(ERROR),
                    RefIsNull,
                    I32Eqz,
                    Select,
                ],
            ),
            C::Retain => ops(
                &mut f,
                [
                    item(),
                    get(OWNERS),
                    I32Const(-1),
                    I32Eq,
                    If(Empty),
                    Unreachable,
                    End,
                    item(),
                    item(),
                    get(OWNERS),
                    I32Const(1),
                    I32Add,
                    set(OWNERS),
                ],
            ),
            C::Enter => ops(
                &mut f,
                [
                    item(),
                    get(CLAIMED),
                    If(Empty),
                    Unreachable,
                    End,
                    item(),
                    get(ERROR),
                    RefIsNull,
                    I32Eqz,
                    If(Empty),
                    I32Const(0),
                    Return,
                    End,
                    item(),
                    item(),
                    get(ONCE),
                    set(CLAIMED),
                    item(),
                    item(),
                    get(ACTIVE),
                    I32Const(1),
                    I32Add,
                    set(ACTIVE),
                    I32Const(1),
                ],
            ),
            C::Release | C::Leave => {
                if op == C::Leave {
                    // A nested call can already have published a failure.
                    ops(
                        &mut f,
                        [
                            item(),
                            get(ERROR),
                            RefIsNull,
                            If(Empty),
                            item(),
                            LocalGet(1),
                            set(ERROR),
                            End,
                            item(),
                            item(),
                            get(ACTIVE),
                            I32Const(1),
                            I32Sub,
                            set(ACTIVE),
                        ],
                    );
                }
                ops(&mut f, [item(), item(), get(OWNERS)]);
                if op == C::Leave {
                    ops(&mut f, [item(), get(ONCE)]);
                } else {
                    f.instruction(&I32Const(1));
                }
                ops(
                    &mut f,
                    [
                        I32Sub,
                        set(OWNERS),
                        item(),
                        get(ACTIVE),
                        item(),
                        get(OWNERS),
                        I32Or,
                        I32Eqz,
                        If(Empty),
                        LocalGet(context),
                        I32Load(word()),
                        GlobalGet(self.head),
                        RefI31,
                        TableSet(self.table),
                        LocalGet(context),
                        I32Load(word()),
                        GlobalSet(self.head),
                        LocalGet(context),
                        Call(self.release),
                        End,
                    ],
                );
            }
        }
        f
    }
}
