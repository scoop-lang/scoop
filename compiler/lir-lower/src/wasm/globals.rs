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
            let mut image = StaticImage::default();
            match &g.storage {
                G::Imported { provider, storage } => {
                    let id = (*storage).into();
                    let expected = libraries
                        .get(provider)
                        .and_then(|lib| lib.globals.get(&id))
                        .ok_or(Invalid("missing imported static storage"))?;
                    if expected.fields != fields {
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
                    self.image(module, payload, &mut image.values)?;
                    if image.values.len() != fields.len() {
                        return Err(Invalid("static image field mismatch"));
                    }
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
            info.globals
                .insert(id, (StaticLayout { linkage, fields }, image));
        }
        for (_, unit) in module.initialization_units.iter() {
            let global = module.initialization_failure_roots[unit.failure_root].global;
            let id = self.globals[&global];
            if let Some((_, image)) = info.globals.get_mut(&id) {
                image.unit = Some(unit.display_name.clone());
            }
        }
        Ok(())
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
