use super::*;

impl Projection {
    pub(super) fn constants(
        &mut self,
        input: &mir::ConeMirInput,
        info: &mut ModuleInfo,
    ) -> StorageResult<()> {
        use mir::ImmortalConstValue as C;
        let module = input.module();
        let key = |id: mir::ImmortalConstId| {
            scoop_identity::PersistentImmortalObjectId::from_key(&module.immortals[id].identity)
                .map(Into::into)
                .map_err(|_| Invalid("invalid Wasm constant identity"))
        };
        for &id in input.materialization().immortals() {
            let constant = &module.immortals[id];
            let symbol = key(id)?;
            self.constants.insert(id, symbol);
            if constant.source != mir::ImmortalConstSource::CurrentCone {
                continue;
            }
            let (ty, data) = match &constant.value {
                C::String(text) => (
                    mir::Type::String,
                    ConstantData::Bytes(text.as_bytes().to_vec()),
                ),
                C::ByteArray { array_type, bytes } => (
                    mir::Type::Class(*array_type),
                    ConstantData::Bytes(bytes.clone()),
                ),
                C::EmbeddedFileArray { array_type, files } => {
                    let items = files
                        .iter()
                        .map(|file| Ok((key(file.path)?, key(file.bytes)?)))
                        .collect::<StorageResult<_>>()?;
                    (mir::Type::Class(*array_type), ConstantData::Files(items))
                }
            };
            let owner = info.heap[self.heap_id(module, &ty)].exact.into();
            info.constants.insert(symbol, Constant { owner, data });
        }
        Ok(())
    }
}
