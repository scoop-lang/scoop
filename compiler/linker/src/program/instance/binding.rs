//! Materialize the selected bindings when a member archive is built.
use super::{ConeIdentity, E2409, LinkError, error, instance};
use object::{Object, ObjectSection, ObjectSymbol};
use scoop_wire::{Digest256, Encoder, WireEncode};
use std::collections::BTreeMap;

#[derive(Clone)]
pub(crate) enum Binding {
    ModuleDefinition,
    Context(usize),
    Reflection,
    Descriptor(u64),
    Registration { weak: bool, short: Option<u64> },
}

impl WireEncode for Binding {
    fn encode(&self, e: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        let (tag, value) = match *self {
            Self::ModuleDefinition => (1, 0),
            Self::Context(index) => (2, index as u64),
            Self::Reflection => (3, 0),
            Self::Descriptor(short) => (4, short),
            // A type id is always nonzero. Zero denotes an ordinary record.
            Self::Registration { weak, short } => (if weak { 5 } else { 6 }, short.unwrap_or(0)),
        };
        e.array(2)?;
        e.unsigned(tag)?;
        e.unsigned(value)
    }
}

fn invalid() -> LinkError {
    error(E2409, "invalid module-relative identity location")
}

pub(crate) fn bind(
    input: &[u8],
    owner: ConeIdentity,
    fixups: &[(String, Binding)],
) -> Result<Vec<u8>, LinkError> {
    let file = object::File::parse(input).map_err(|e| error(E2409, e))?;
    let mut definitions = BTreeMap::new();
    for symbol in file.symbols() {
        if let Some(section) = symbol.section_index() {
            definitions.insert(
                symbol.name_bytes().map_err(|e| error(E2409, e))?,
                (section, symbol.address(), symbol.index()),
            );
        }
    }
    let mut result = input.to_vec();
    for (name, kind) in fixups {
        let &(section, address, index) = definitions
            .get(name.as_bytes())
            .ok_or_else(|| error(E2409, format!("missing module-relative symbol {name}")))?;
        if matches!(kind, Binding::ModuleDefinition) {
            // ODR selection is complete. dyld must not replace this library's
            // chosen ABI support with an unrelated sibling's weak definition.
            let object::File::MachO64(macho) = &file else {
                return Err(invalid());
            };
            let entry = macho
                .macho_symbol_table()
                .symbol(index)
                .map_err(|e| error(E2409, e))?;
            let offset = std::ptr::from_ref(&entry.n_desc)
                .addr()
                .checked_sub(input.as_ptr().addr())
                .ok_or_else(invalid)?;
            let flags = entry.n_desc.get(object::Endianness::Little)
                & !(object::macho::N_WEAK_DEF | object::macho::N_WEAK_REF);
            result
                .get_mut(offset..offset + 2)
                .ok_or_else(invalid)?
                .copy_from_slice(&flags.to_le_bytes());
            continue;
        }
        let section = file
            .section_by_index(section)
            .map_err(|e| error(E2409, e))?;
        let (base, length) = section.file_range().ok_or_else(invalid)?;
        let offset = address.checked_sub(section.address()).ok_or_else(invalid)?;
        let start = base.checked_add(offset).ok_or_else(invalid)?;
        let end = base.checked_add(length).ok_or_else(invalid)?;
        let data = result
            .get_mut(start as usize..end as usize)
            .ok_or_else(invalid)?;
        // Metadata ABI v12, on the 64-bit Darwin and ELF module targets.
        match *kind {
            Binding::ModuleDefinition => unreachable!("symbol table binding"),
            Binding::Descriptor(short) => data
                .get_mut(..8)
                .ok_or_else(invalid)?
                .copy_from_slice(&short.to_le_bytes()),
            Binding::Registration { weak, short } => {
                for i in 0..if weak { 3 } else { 1 } {
                    qualify(data, 24 + i * 32, owner)?;
                }
                if let Some(id) = short {
                    data.get_mut(120..128)
                        .ok_or_else(invalid)?
                        .copy_from_slice(&id.to_le_bytes());
                }
            }
            Binding::Context(index) => qualify(data, index * 40, owner)?,
            Binding::Reflection => {
                let length =
                    u64::from_le_bytes(data.get(16..24).ok_or_else(invalid)?.try_into().unwrap());
                let text = data
                    .get_mut(24..)
                    .and_then(|s| s.get_mut(..length as usize))
                    .ok_or_else(invalid)?;
                // Preserve the prefix, any ordinal, and the exact storage
                // size of this compiler-owned identity string.
                let digest =
                    Digest256::from_array(instance(owner, scoop_wire::sha256(text).as_array()))
                        .to_string();
                let field = text
                    .split_mut(|b| *b == b':')
                    .find(|field| field.len() == 64)
                    .ok_or_else(invalid)?;
                field.copy_from_slice(digest.as_bytes());
            }
        }
    }
    Ok(result)
}

fn qualify(data: &mut [u8], offset: usize, owner: ConeIdentity) -> Result<(), LinkError> {
    let key: &mut [u8; 32] = data
        .get_mut(offset..offset + 32)
        .ok_or_else(invalid)?
        .try_into()
        .unwrap();
    *key = instance(owner, key);
    Ok(())
}
