//! GNU ld deduplicates DT_NEEDED by spelling *before* expanding $ORIGIN.
//! Resolve path and alias edges per parent in the linker's private view.
//! This snapshot is a linker input only and must never be deployed.
use super::*;
use object::elf;
use object::endian::{U32, U64};
use object::pod::{Pod, bytes_of};
use object::read::elf::{Dyn, ElfFile64, SectionHeader};

fn malformed(cause: impl std::fmt::Display) -> LinkError {
    error(
        Code::E2305,
        format!("ELF link-time dependency names: {cause}"),
    )
}

pub(super) fn link_view(
    bytes: &[u8],
    aliases: &BTreeMap<&str, Cow<'_, str>>,
) -> Result<Vec<u8>, LinkError> {
    let file: ElfFile64<'_> = ElfFile64::parse(bytes).map_err(malformed)?;
    let endian = file.endian();
    let sections = file.elf_section_table();
    let (entries, index) = sections
        .dynamic(endian, bytes)
        .map_err(malformed)?
        .ok_or_else(|| malformed("missing dynamic section"))?;
    if index != file.elf_dynamic_symbol_table().string_section() {
        return Err(malformed("dynamic names use a different string table"));
    }
    let header = sections.section(index).map_err(malformed)?;
    let strings = sections.strings(endian, bytes, index).map_err(malformed)?;

    // String offsets can overlap (suffix sharing). Never overwrite any
    // original string, including SONAME, symbol names and version names.
    let mut view = bytes.to_vec();
    view.extend_from_slice(header.data(endian, bytes).map_err(malformed)?);
    let mut names = BTreeMap::new();
    for (from, to) in aliases {
        let offset = u32::try_from(view.len() - bytes.len()).map_err(malformed)?;
        names.insert(from.as_bytes(), offset);
        view.extend_from_slice(to.as_bytes());
        view.push(0);
    }
    let size = u32::try_from(view.len() - bytes.len()).map_err(malformed)?;
    let mut put = Patches {
        original: bytes,
        view: &mut view,
    };
    put.set(&header.sh_offset, U64::new(endian, bytes.len() as u64))?;
    put.set(&header.sh_size, U64::new(endian, u64::from(size)))?;
    let mut replaced = 0;
    for entry in entries {
        let tag = entry.d_tag(endian);
        if tag == u64::from(elf::DT_NULL) {
            break;
        }
        if tag == u64::from(elf::DT_STRSZ) {
            put.set(&entry.d_val, U64::new(endian, u64::from(size)))?;
        } else if tag == u64::from(elf::DT_NEEDED) {
            let index = u32::try_from(entry.d_val(endian)).map_err(malformed)?;
            let old = strings
                .get(index)
                .map_err(|_| malformed("invalid DT_NEEDED"))?;
            if let Some(&new) = names.get(old) {
                put.set(&entry.d_val, U64::new(endian, u64::from(new)))?;
                replaced += 1;
            }
        }
    }
    if replaced != names.len() {
        return Err(malformed(
            "dynamic section does not match the resolved dependencies",
        ));
    }
    if let Some((mut requirements, link)) =
        sections.gnu_verneed(endian, bytes).map_err(malformed)?
    {
        if link != index {
            return Err(malformed(
                "version requirements use a different string table",
            ));
        }
        while let Some((need, _)) = requirements.next().map_err(malformed)? {
            if let Some(&new) = names.get(need.file(endian, strings).map_err(malformed)?) {
                put.set(&need.vn_file, U32::new(endian, new))?;
            }
        }
    }
    Ok(view)
}

// Every field comes from a typed record borrowed directly from the ELF.
// Replace exactly that field in the copy, without target-layout arithmetic.
struct Patches<'a> {
    original: &'a [u8],
    view: &'a mut [u8],
}

impl Patches<'_> {
    fn set<T: Pod>(&mut self, field: &T, new: T) -> Result<(), LinkError> {
        let pos = std::ptr::from_ref(field)
            .addr()
            .checked_sub(self.original.as_ptr().addr())
            .ok_or_else(|| malformed("field before image"))?;
        let data = bytes_of(&new);
        let end = pos
            .checked_add(data.len())
            .filter(|end| *end <= self.original.len())
            .ok_or_else(|| malformed("field outside image"))?;
        self.view[pos..end].copy_from_slice(data);
        Ok(())
    }
}
