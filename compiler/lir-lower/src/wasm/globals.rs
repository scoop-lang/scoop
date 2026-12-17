//! Project static images without requiring a native data symbol or a GC scan layout.
use super::*;

impl Projection {
    pub(super) fn globals(
        &mut self,
        module: &mir::Module,
        roots: &IdentityRoots<'_>,
        libraries: &HashMap<scoop_identity::ConeIdentity, &Interface>,
        info: &mut ModuleInfo,
    ) -> StorageResult<()> {
        for (global, g) in module.globals.iter() {
            use mir::{GlobalStorage as G, MirStaticInitialState as I};
            let fields: Vec<_> = self
                .parts(module, &g.ty)?
                .into_iter()
                .map(|c| info.member_type(c))
                .collect();
            let mut values = Vec::new();
            let mut linear = None;
            match &g.storage {
                G::Imported { provider, storage } => {
                    let id = (*storage).into();
                    let expected = libraries
                        .get(provider)
                        .and_then(|lib| lib.globals.get(&id))
                        .ok_or(Invalid("missing imported static storage"))?;
                    if matches!(expected.storage, StaticStorage::Linear { .. }) {
                        self.linear_globals.insert(global);
                    }
                    if expected.storage
                        != self.static_storage(
                            module,
                            &g.ty,
                            fields,
                            self.linear_globals.contains(&global),
                        )?
                    {
                        return Err(Invalid("imported static storage type mismatch"));
                    }
                    self.globals.insert(global, id);
                    continue;
                }
                G::Managed {
                    initial_state: I::ZeroedForRuntimeUnit,
                } => {}
                G::Managed {
                    initial_state: I::EncodedStaticValue { payload },
                } => {
                    self.image(module, payload, &mut values)?;
                    if values.len() != fields.len() {
                        return Err(Invalid("static image field mismatch"));
                    }
                }
                G::Local {
                    thread_local: false,
                    initializer,
                } => {
                    self.image(module, initializer, &mut values)?;
                    let layout = self.linear_storage(module, &g.ty)?;
                    if layout.fields.len() != values.len() {
                        return Err(Invalid("linear static field mismatch"));
                    }
                    let bytes = pack_static(
                        layout.geometry.size() as usize,
                        layout.fields.iter(),
                        &values,
                    )?;
                    self.linear_globals.insert(global);
                    linear = Some((layout, bytes));
                }
                G::Local { .. } | G::Extern { .. } => {
                    return Err(Invalid("global requires linear or external storage"));
                }
            }
            let key = crate::globals::static_key(module, g, fields.is_empty());
            let id = scoop_identity::PersistentStaticStorageId::from_key(&key)
                .expect("validated static owner")
                .into();
            let linkage = roots
                .for_static_storage(g.storage_owner)
                .odr_group_id()
                .map_or(Linkage::Strong, |group| Linkage::Odr(group.into()));
            self.globals.insert(global, id);
            let (storage, image) = match linear {
                Some((layout, bytes)) => (Self::byte_storage(&layout)?, StaticImage::Linear(bytes)),
                None => (
                    StaticStorage::Globals(fields),
                    StaticImage::Globals { values, unit: None },
                ),
            };
            info.globals
                .insert(id, (StaticLayout { linkage, storage }, image));
        }
        for (_, unit) in module.initialization_units.iter() {
            let global = module.initialization_failure_roots[unit.failure_root].global;
            let id = self.globals[&global];
            if let Some((_, StaticImage::Globals { unit: name, .. })) = info.globals.get_mut(&id) {
                *name = Some(unit.display_name.clone());
            }
        }
        Ok(())
    }

    fn linear_storage(&self, module: &mir::Module, ty: &mir::Type) -> StorageResult<LinearLayout> {
        LinearLayout::project(self.data, &self.ty(module, ty))?
            .ok_or(Invalid("reference in linear static"))
    }
    fn byte_storage(layout: &LinearLayout) -> StorageResult<StaticStorage> {
        Ok(StaticStorage::Linear {
            size: layout
                .geometry
                .size()
                .try_into()
                .map_err(|_| Invalid("linear static size overflow"))?,
            alignment: layout
                .geometry
                .alignment()
                .get()
                .try_into()
                .map_err(|_| Invalid("linear static alignment overflow"))?,
        })
    }
    fn static_storage(
        &self,
        module: &mir::Module,
        ty: &mir::Type,
        fields: Vec<MemberType>,
        linear: bool,
    ) -> StorageResult<StaticStorage> {
        if linear {
            Self::byte_storage(&self.linear_storage(module, ty)?)
        } else {
            Ok(StaticStorage::Globals(fields))
        }
    }

    fn image(
        &self,
        module: &mir::Module,
        image: &mir::MirConstantImage,
        output: &mut Vec<StaticValue>,
    ) -> StorageResult<()> {
        use StaticValue::{Bits, Constant};
        use mir::MirConstantImage as C;
        match image {
            C::Unit => {}
            C::Integer(n) => output.push(Bits(integer_constant(*n).raw_bits())),
            C::Char(ch) => output.push(Bits(u64::from(*ch))),
            C::Float(n) => output.push(Bits(n.raw_bits())),
            C::Boolean(b) => output.push(Bits((*b).into())),
            C::PointerNull(_) => output.push(Bits(0)),
            C::String(id) | C::Array(id) => output.push(Constant(self.constants[id])),
            C::Struct { struct_id, fields }
                if matches!(
                    self.structs.get(struct_id),
                    Some(lir::LirType::WasmRecord(_))
                ) =>
            {
                let lir::LirType::WasmRecord(record) = &self.structs[struct_id] else {
                    unreachable!()
                };
                let mut values = Vec::new();
                for field in fields {
                    self.image(module, field, &mut values)?;
                }
                let bytes = pack_static(
                    record.size as usize,
                    record.fields.iter().flatten(),
                    &values,
                )?;
                for lane in bytes.chunks(8) {
                    let mut word = [0; 8];
                    word[..lane.len()].copy_from_slice(lane);
                    output.push(Bits(u64::from_le_bytes(word)));
                }
            }
            C::Tuple(fields) | C::Struct { fields, .. } => {
                for field in fields {
                    self.image(module, field, output)?;
                }
            }
            C::Enum { variant, fields } => {
                let def = &module.enums[variant.enum_id()];
                let tag = variant.variant_index();
                if let mir::EnumRepresentation::Integral { values, .. } = &def.representation {
                    output.push(Bits(values[tag as usize]));
                } else if let Some((payload, ty)) = metadata::niche_payload(def) {
                    if payload == tag {
                        self.image(module, &fields[0], output)?;
                    } else {
                        output.extend(std::iter::repeat_n(Bits(0), self.parts(module, ty)?.len()));
                    }
                } else {
                    output.push(Bits(tag.into()));
                    for (i, case) in def.variants.iter().enumerate() {
                        if i == tag as usize {
                            for field in fields {
                                self.image(module, field, output)?;
                            }
                        } else {
                            for f in &case.fields {
                                output.extend(std::iter::repeat_n(
                                    Bits(0),
                                    self.parts(module, &f.ty)?.len(),
                                ));
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn pack_static<'a>(
    size: usize,
    fields: impl Iterator<Item = &'a LinearField>,
    values: &[StaticValue],
) -> StorageResult<Vec<u8>> {
    let mut bytes = vec![0; size];
    let mut values = values.iter();
    for field in fields {
        let Some(StaticValue::Bits(bits)) = values.next() else {
            return Err(Invalid("missing numeric static initializer"));
        };
        let offset = field.offset as usize;
        let width = usize::from(field.width);
        bytes[offset..offset + width].copy_from_slice(&bits.to_le_bytes()[..width]);
    }
    if values.next().is_some() {
        return Err(Invalid("excess static initializer"));
    }
    Ok(bytes)
}
