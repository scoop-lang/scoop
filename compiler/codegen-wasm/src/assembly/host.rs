//! Only retained host uses contribute an import or a function index.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Import {
    Write,
}

pub(super) fn reserve(next: &mut u32) -> Result<u32, Error> {
    let value = *next;
    *next = next.checked_add(1).ok_or(Error::IndexOverflow)?;
    Ok(value)
}

impl Indices {
    pub(super) fn function_index(&self, defined: u32) -> Result<u32, Error> {
        defined
            .checked_add(index(self.imports.len())?)
            .ok_or(Error::IndexOverflow)
    }
    pub(super) fn imports(
        &self,
        types: &mut enc::TypeSection,
        next: &mut u32,
    ) -> Result<enc::ImportSection, Error> {
        let mut section = enc::ImportSection::new();
        for &import in self.imports.keys() {
            let name = match import {
                Import::Write => {
                    types.ty().function([ValType::I32; 3], []);
                    "write"
                }
            };
            section.import(
                "scoop_host",
                name,
                enc::EntityType::Function(reserve(next)?),
            );
        }
        Ok(section)
    }
}

// Addressable diagnostic data follows the initial stack page.
#[derive(Default)]
pub(super) struct Diagnostics {
    names: BTreeMap<TypeRef, (u32, u32)>,
    bytes: u32,
}
impl Diagnostics {
    pub fn reserve(&mut self, length: u32) -> Result<u32, Error> {
        let offset = 65536u32
            .checked_add(self.bytes)
            .ok_or(Error::IndexOverflow)?;
        offset.checked_add(length).ok_or(Error::IndexOverflow)?;
        self.bytes += length;
        Ok(offset)
    }
    pub fn pages(&self) -> u64 {
        1 + u64::from(self.bytes).div_ceil(65536)
    }

    pub fn print<'b>(
        &mut self,
        body: &'b mut enc::Function,
        data: &mut enc::DataSection,
        indices: &Indices,
        heap: &BTreeMap<TypeRef, &HeapLayout>,
        root: TypeRef,
        local: u32,
    ) -> Result<&'b mut enc::Function, Error> {
        body.instruction(&Op::Block(enc::BlockType::Empty));
        for (&id, layout) in heap {
            let mut ty = id;
            while ty != root {
                let Some(parent) = heap[&ty].base else { break };
                ty = parent;
            }
            if ty != root {
                continue;
            }
            let (offset, length) = if let Some(&location) = self.names.get(&id) {
                location
            } else {
                let name = layout
                    .diagnostic_name
                    .as_deref()
                    .ok_or(Error::ConflictingHeapType(id))?;
                let message = format!("{name}\n  <stack trace unavailable: disabled>\n");
                let length = index(message.len())?;
                let offset = self.reserve(length)?;
                data.active(
                    0,
                    &enc::ConstExpr::i32_const(offset as i32),
                    message.bytes(),
                );
                self.names.insert(id, (offset, length));
                (offset, length)
            };
            body.instruction(&Op::LocalGet(local))
                .instruction(&Op::I32Const(indices.heap(id)? as i32))
                .instruction(&Op::I32Eq);
            body.instruction(&Op::If(enc::BlockType::Empty))
                .instruction(&Op::I32Const(2));
            body.instruction(&Op::I32Const(offset as i32))
                .instruction(&Op::I32Const(length as i32));
            body.instruction(&Op::Call(indices.imports[&Import::Write]))
                .instruction(&Op::Br(1))
                .instruction(&Op::End);
        }
        Ok(body.instruction(&Op::End))
    }
}
