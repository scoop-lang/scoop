use super::*;
use scoop_hir::effect_rows as hir;
use std::convert::Infallible;

impl<L: Clone + Ord, P: Clone + Ord> Row<L, P> {
    pub fn parameters(&self) -> impl Iterator<Item = &P> {
        self.pass
            .keys()
            .chain(self.emit.keys().filter(|p| !self.pass.contains_key(p)))
    }

    pub fn resolve(&self, mut apply: impl FnMut(&hir::Region<L>) -> Fixed<L>) -> Self {
        let mut result = Self::fixed(self.constant.resolve(&mut apply));
        for (p, mask) in &self.pass {
            add_range(&mut result.pass, p.clone(), mask.resolve(&mut apply));
        }
        for (p, trigger, output) in self.emissions() {
            result.add_emit(p, trigger.resolve(&mut apply), output.resolve(&mut apply));
        }
        result
    }

    pub fn describe(&self, label: impl Fn(&L) -> String, param: impl Fn(&P) -> String) -> String {
        let mut parts = Vec::new();
        if !self.constant.is_empty() || self.is_empty() {
            parts.push(self.constant.describe(&label));
        }
        for (p, range) in &self.pass {
            let removed = Fixed::all().minus(range);
            parts.push(if removed.is_empty() {
                param(p)
            } else {
                format!("({} - {})", param(p), removed.describe(&label))
            });
        }
        for (p, trigger, output) in self.emissions() {
            parts.push(format!(
                "emit({}, {}, {})",
                param(p),
                trigger.describe(&label),
                output.describe(&label)
            ));
        }
        parts.join(" + ")
    }

    pub fn export<M, Q>(
        &self,
        mut label: impl FnMut(&L) -> M,
        mut param: impl FnMut(&P) -> Q,
    ) -> hir::Row<M, Q> {
        let Ok(row) = self.try_export(|l| Ok::<_, Infallible>(label(l)), |p| Ok(param(p)));
        row
    }

    pub fn try_export<M, Q, E>(
        &self,
        mut label: impl FnMut(&L) -> Result<M, E>,
        mut param: impl FnMut(&P) -> Result<Q, E>,
    ) -> Result<hir::Row<M, Q>, E> {
        let stable = self.stable();
        Ok(hir::Row {
            constant: stable.constant.try_export(&mut label)?,
            pass: stable
                .pass
                .iter()
                .map(|(p, range)| Ok((param(p)?, range.try_export(&mut label)?)))
                .collect::<Result<_, E>>()?,
            emit: stable
                .emissions()
                .map(|(p, trigger, output)| {
                    Ok((
                        param(p)?,
                        trigger.try_export(&mut label)?,
                        output.try_export(&mut label)?,
                    ))
                })
                .collect::<Result<_, E>>()?,
        })
    }

    pub fn import<M, Q>(
        source: &hir::Row<M, Q>,
        mut label: impl FnMut(&M) -> L,
        mut param: impl FnMut(&Q) -> P,
    ) -> Self {
        let Ok(row) = Self::try_import(source, |l| Ok::<_, Infallible>(label(l)), |p| Ok(param(p)));
        row
    }

    pub fn try_import<M, Q, E>(
        source: &hir::Row<M, Q>,
        label: impl FnMut(&M) -> Result<L, E>,
        param: impl FnMut(&Q) -> Result<P, E>,
    ) -> Result<Self, E> {
        let wire = source.try_map_keys(label, param)?;
        let mut result = Self::fixed(Fixed::from_hir(wire.constant));
        for (p, range) in wire.pass {
            add_range(&mut result.pass, p, Fixed::from_hir(range));
        }
        for (p, trigger, output) in wire.emit {
            result.add_emit(&p, Fixed::from_hir(trigger), Fixed::from_hir(output));
        }
        Ok(result.stable())
    }
}

impl<L: Clone + Ord, P: Clone + Ord> Condition<L, P> {
    pub fn parameters(&self) -> impl Iterator<Item = &P> {
        self.hits.keys()
    }

    pub fn resolve(&self, mut apply: impl FnMut(&hir::Region<L>) -> Fixed<L>) -> Self {
        let mut result = Self {
            unconditional: self.unconditional,
            ..Self::default()
        };
        for (p, trigger) in &self.hits {
            add_range(&mut result.hits, p.clone(), trigger.resolve(&mut apply));
        }
        result
    }

    pub fn export<M, Q>(
        &self,
        mut label: impl FnMut(&L) -> M,
        mut param: impl FnMut(&P) -> Q,
    ) -> hir::Condition<M, Q> {
        let Ok(condition) = self.try_export(|l| Ok::<_, Infallible>(label(l)), |p| Ok(param(p)));
        condition
    }

    pub fn try_export<M, Q, E>(
        &self,
        mut label: impl FnMut(&L) -> Result<M, E>,
        mut param: impl FnMut(&P) -> Result<Q, E>,
    ) -> Result<hir::Condition<M, Q>, E> {
        Ok(hir::Condition {
            unconditional: self.unconditional,
            hits: self
                .stable()
                .hits
                .iter()
                .map(|(p, trigger)| Ok((param(p)?, trigger.try_export(&mut label)?)))
                .collect::<Result<_, E>>()?,
        })
    }

    pub fn import<M, Q>(
        source: &hir::Condition<M, Q>,
        mut label: impl FnMut(&M) -> L,
        mut param: impl FnMut(&Q) -> P,
    ) -> Self {
        let Ok(condition) =
            Self::try_import(source, |l| Ok::<_, Infallible>(label(l)), |p| Ok(param(p)));
        condition
    }

    pub fn try_import<M, Q, E>(
        source: &hir::Condition<M, Q>,
        label: impl FnMut(&M) -> Result<L, E>,
        param: impl FnMut(&Q) -> Result<P, E>,
    ) -> Result<Self, E> {
        let wire = source.try_map_keys(label, param)?;
        let mut result = Self {
            unconditional: wire.unconditional,
            ..Self::default()
        };
        for (p, trigger) in wire.hits {
            add_range(&mut result.hits, p, Fixed::from_hir(trigger));
        }
        Ok(result.stable())
    }
}
