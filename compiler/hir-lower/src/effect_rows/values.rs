use super::*;

fn key(k: &TypeId) -> TypeId {
    *k
}
fn parameter(v: &Var) -> wire::Parameter {
    wire::Parameter(v.index)
}
fn external(v: &wire::Parameter) -> Var {
    Var {
        owner: None,
        index: v.0,
    }
}

impl Value {
    // An erased dynamic type test says nothing about the original rows.
    // All refinements fit a positive upper bound, but a callback passed
    // back into the unknown function must fit *every* possible permission.
    pub(super) fn dynamic_view(&mut self, positive: bool) -> bool {
        match self {
            Self::Instance(arguments, rows) => {
                rows.fill(if positive { Row::all() } else { Row::empty() });
                arguments.dynamic_view(positive)
            }
            Self::Function(c) => {
                c.row = if positive { Row::all() } else { Row::empty() };
                c.params.iter_mut().all(|p| p.dynamic_view(!positive))
                    && c.result.dynamic_view(positive)
            }
            Self::Group(items) => items.iter_mut().all(|p| p.dynamic_view(positive)),
            // Reading and writing through an invariant alias cannot both
            // be safe for all refinements of a function type.
            Self::Invariant(_) => false,
            Self::Bottom | Self::Plain => true,
        }
    }

    pub(super) fn describe(&self, lower: &Lowerer) -> String {
        match self {
            Self::Plain => "_".into(),
            Self::Instance(_, rows) => format!(
                "instance({})",
                rows.iter()
                    .map(|r| r.describe(|t| lower.type_name(*t), |v| format!("E{}", v.index + 1)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Bottom => "Nothing".into(),
            Self::Function(c) => {
                let param = c
                    .params
                    .iter()
                    .map(|v| v.describe(lower))
                    .collect::<Vec<_>>()
                    .join(", ");
                let row = c
                    .row
                    .describe(|t| lower.type_name(*t), |p| format!("E{}", p.index + 1));
                format!("({param}) -> {} !{row}", c.result.describe(lower))
            }
            Self::Group(values) | Self::Invariant(values) => format!(
                "[{}]",
                values
                    .iter()
                    .map(|v| v.describe(lower))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    pub(super) fn group(values: Vec<Self>) -> Self {
        if values.iter().all(|v| matches!(v, Value::Plain)) {
            Self::Plain
        } else {
            Self::Group(values)
        }
    }

    pub(super) fn invariant(self) -> Self {
        match self {
            Self::Group(items) => Self::Invariant(items),
            other => other,
        }
    }

    pub(super) fn field(&self, position: usize) -> Self {
        match self {
            Self::Instance(base, _) => base.field(position),
            Self::Group(v) | Self::Invariant(v) => v.get(position).cloned().unwrap_or(Self::Plain),
            Self::Bottom => Self::Bottom,
            _ => Self::Plain,
        }
    }

    pub(super) fn map_rows(&self, f: &mut impl FnMut(&Row) -> Row) -> Self {
        match self {
            Self::Instance(base, rows) => {
                Self::Instance(Box::new(base.map_rows(f)), rows.iter().map(f).collect())
            }
            Self::Function(c) => Self::Function(Box::new(Contract {
                receiver_rows: c.receiver_rows,
                binding_access: c.binding_access.clone(),
                row: f(&c.row),
                params: c.params.iter().map(|p| p.map_rows(f)).collect(),
                result: c.result.map_rows(f),
                normal: c.normal.clone(),
                bounds: c.bounds.clone(),
            })),
            Self::Invariant(values) => {
                Self::Invariant(values.iter().map(|p| p.map_rows(f)).collect())
            }
            Self::Group(values) => Self::Group(values.iter().map(|p| p.map_rows(f)).collect()),
            _ => self.clone(),
        }
    }

    pub(super) fn instantiate_types(&self, lower: &mut Lowerer, args: &[TypeId]) -> Self {
        match self {
            Self::Instance(base, rows) => Self::Instance(
                Box::new(base.instantiate_types(lower, args)),
                rows.iter()
                    .map(|r| r.resolve(|region| lower.instantiate_effect(region, args)))
                    .collect(),
            ),
            Self::Function(contract) => {
                Self::Function(Box::new(contract.resolve_bound_types(lower, args)))
            }
            Self::Invariant(values) => Self::Invariant(
                values
                    .iter()
                    .map(|v| v.instantiate_types(lower, args))
                    .collect(),
            ),
            Self::Group(values) => Self::Group(
                values
                    .iter()
                    .map(|v| v.instantiate_types(lower, args))
                    .collect(),
            ),
            Self::Bottom | Self::Plain => self.clone(),
        }
    }

    pub(super) fn substitute(&self, args: &Substitution) -> Self {
        self.map_rows(&mut |row| row.substitute(args))
    }

    // A condition restricts delivered behaviour. Restricting the callbacks
    // accepted by the value instead would reverse the inclusion.
    pub(super) fn delivered(&self, condition: &Cond, mode: Mode) -> Self {
        if condition.is_never() {
            return Self::Bottom;
        }
        if mode == Mode::Stable && condition.is_always() {
            return self.clone();
        }
        self.positive(condition, mode, true)
    }

    fn positive(&self, g: &Cond, mode: Mode, covariant: bool) -> Self {
        if let Self::Instance(base, rows) = self {
            return Self::Instance(
                Box::new(base.positive(g, mode, covariant)),
                rows.iter()
                    .map(|r| {
                        if covariant {
                            r.gate(g, mode)
                        } else {
                            r.clone()
                        }
                    })
                    .collect(),
            );
        }
        if let Self::Group(fields) = self {
            return Self::group(
                fields
                    .iter()
                    .map(|v| v.positive(g, mode, covariant))
                    .collect(),
            );
        }
        if let Self::Function(c) = self {
            return Self::Function(Box::new(Contract {
                row: if covariant {
                    c.row.gate(g, mode)
                } else {
                    c.row.clone()
                },
                params: c
                    .params
                    .iter()
                    .map(|p| p.positive(g, mode, !covariant))
                    .collect(),
                result: c.result.positive(g, mode, covariant),
                ..c.as_ref().clone()
            }));
        }
        self.clone()
    }

    // During the positive closure no available argument permission is
    // evidence for inferring a call. Start those slots at the identity for
    // intersection. Resolve them only over the final set of delivery edges.
    pub(super) fn without_permissions(&self, positive: bool) -> Self {
        match self {
            Self::Function(c) => Self::Function(Box::new(Contract {
                row: if positive { c.row.clone() } else { Row::all() },
                params: c
                    .params
                    .iter()
                    .map(|p| p.without_permissions(!positive))
                    .collect(),
                result: c.result.without_permissions(positive),
                ..c.as_ref().clone()
            })),
            Self::Instance(base, rows) => Self::Instance(
                Box::new(base.without_permissions(positive)),
                if positive {
                    rows.clone()
                } else {
                    vec![Row::all(); rows.len()]
                },
            ),
            Self::Group(fields) => Self::group(
                fields
                    .iter()
                    .map(|v| v.without_permissions(positive))
                    .collect(),
            ),
            _ => self.clone(),
        }
    }

    pub(super) fn bound_by(&self, bounds: &BTreeMap<Var, Fixed>) -> bool {
        match self {
            Self::Function(c) => {
                c.bounds.is_empty()
                    && c.row.parameters().all(|p| bounds.contains_key(p))
                    && c.params.iter().all(|v| v.bound_by(bounds))
                    && c.result.bound_by(bounds)
            }
            Self::Instance(base, rows) => {
                base.bound_by(bounds)
                    && rows
                        .iter()
                        .all(|row| row.parameters().all(|p| bounds.contains_key(p)))
            }
            Self::Group(fields) | Self::Invariant(fields) => {
                fields.iter().all(|p| p.bound_by(bounds))
            }
            _ => true,
        }
    }

    // Return None if there is no representable common contract. This is
    // different from a bottom value (no delivery yet during iteration).
    pub(super) fn join(&self, other: &Self) -> Option<Self> {
        self.combine(other, true, false)
    }
    pub(super) fn meet(&self, other: &Self) -> Option<Self> {
        self.combine(other, false, false)
    }

    // Successive approximations of one delivery are not competing aliases.
    // The final equation must still agree in both directions on writable slots.
    pub(super) fn advance(&self, other: &Self) -> Option<Self> {
        self.combine(other, true, true)
    }

    fn combine(&self, other: &Self, positive: bool, advancing: bool) -> Option<Self> {
        match (self, other) {
            (Self::Instance(a, x), Self::Instance(b, y)) if x.len() == y.len() => {
                let rows = x
                    .iter()
                    .zip(y)
                    .map(|(p, q)| {
                        if positive {
                            Some(p.union(q))
                        } else {
                            p.meet(q)
                        }
                    })
                    .collect::<Option<_>>()?;
                Some(Self::Instance(
                    Box::new(a.combine(b, positive, advancing)?),
                    rows,
                ))
            }
            (Self::Instance(a, _), Self::Plain) | (Self::Plain, Self::Instance(a, _))
                if positive && **a == Self::Plain =>
            {
                Some(Self::Plain)
            }
            (Self::Bottom, rhs) => Some(rhs.clone()),
            (lhs, Self::Bottom) => Some(lhs.clone()),
            (Self::Function(a), Self::Function(b))
                if a.params.len() == b.params.len() && a.bounds == b.bounds =>
            {
                Some(Self::Function(Box::new(Contract {
                    receiver_rows: a.receiver_rows,
                    binding_access: a.binding_access.clone(),
                    row: if positive {
                        a.row.union(&b.row)
                    } else {
                        a.row.meet(&b.row)?
                    },
                    normal: Cond::always(),
                    params: a
                        .params
                        .iter()
                        .zip(&b.params)
                        .map(|(p, q)| p.combine(q, !positive, advancing))
                        .collect::<Option<_>>()?,
                    result: a.result.combine(&b.result, positive, advancing)?,
                    bounds: a.bounds.clone(),
                })))
            }
            // A fresh, zero-length array has no readable element and no
            // index that can be written. It can adopt the other branch's
            // storage contract. Never widen two existing mutable aliases.
            (Self::Group(empty), Self::Invariant(items))
            | (Self::Invariant(items), Self::Group(empty))
                if positive && items.len() == 1 && matches!(empty.as_slice(), [Self::Bottom]) =>
            {
                Some(Self::Invariant(items.clone()))
            }
            (Self::Invariant(a), Self::Invariant(b)) if advancing && a.len() == b.len() => {
                Some(Self::Invariant(
                    a.iter()
                        .zip(b)
                        .map(|(a, b)| a.advance(b))
                        .collect::<Option<_>>()?,
                ))
            }
            (Self::Invariant(_), Self::Invariant(_)) if self.fits(other) => Some(self.clone()),
            (Self::Group(a), Self::Group(b)) if a.len() == b.len() => Some(Self::Group(
                a.iter()
                    .zip(b)
                    .map(|(a, b)| a.combine(b, positive, advancing))
                    .collect::<Option<_>>()?,
            )),
            (Self::Plain, Self::Plain) => Some(Self::Plain),
            _ => None,
        }
    }

    pub(super) fn invariant_slots_match(&self, published: &Self) -> bool {
        match (self, published) {
            (Self::Instance(a, _), Self::Instance(b, _)) => a.invariant_slots_match(b),
            (Self::Invariant(_), _) => self.fits(published) && published.fits(self),
            (Self::Group(a), Self::Group(b)) => {
                a.iter().zip(b).all(|(a, b)| a.invariant_slots_match(b))
            }
            (Self::Function(a), Self::Function(b)) => {
                a.params
                    .iter()
                    .zip(&b.params)
                    .all(|(a, b)| a.invariant_slots_match(b))
                    && a.result.invariant_slots_match(&b.result)
            }
            _ => true,
        }
    }

    pub(super) fn fits(&self, expected: &Self) -> bool {
        match (self, expected) {
            (Self::Bottom, _) | (_, Self::Plain) => true,
            (Self::Instance(a, x), Self::Instance(b, y)) => {
                a.fits(b) && x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.is_subset(q))
            }
            (Self::Instance(base, _), target) => base.fits(target),
            (actual, Self::Instance(base, rows)) => {
                actual.fits(base) && rows.iter().all(|r| Row::all().is_subset(r))
            }
            (Self::Function(a), Self::Function(b)) => a.satisfies(b),
            (Self::Invariant(a), Self::Invariant(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.fits(q) && q.fits(p))
            }
            (Self::Group(a) | Self::Invariant(a), Self::Group(b) | Self::Invariant(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.fits(q))
            }
            _ => false,
        }
    }

    pub(super) fn export(&self) -> wire::Value<TypeId> {
        match self {
            Self::Instance(base, rows) => wire::Value::Instance {
                arguments: Box::new(base.export()),
                rows: rows.iter().map(|r| r.export(key, parameter)).collect(),
            },
            Self::Function(c) => wire::Value::Function {
                row: c.row.export(key, parameter),
                params: c.params.iter().map(Self::export).collect(),
                result: Box::new(c.result.export()),
            },
            Self::Invariant(values) => {
                wire::Value::Invariant(values.iter().map(Self::export).collect())
            }
            Self::Group(values) => wire::Value::Group(values.iter().map(Self::export).collect()),
            _ => wire::Value::Plain,
        }
    }

    pub(super) fn import(value: &wire::Value<TypeId>) -> Self {
        match value {
            wire::Value::Plain => Self::Plain,
            wire::Value::Instance { arguments, rows } => Self::Instance(
                Box::new(Self::import(arguments)),
                rows.iter().map(|r| Row::import(r, key, external)).collect(),
            ),
            wire::Value::Invariant(v) => Self::Invariant(v.iter().map(Self::import).collect()),
            wire::Value::Group(v) => Self::group(v.iter().map(Self::import).collect()),
            wire::Value::Function {
                row,
                params,
                result,
            } => Self::Function(Box::new(Contract {
                receiver_rows: 0,
                binding_access: Vec::new(),
                row: Row::import(row, key, external),
                params: params.iter().map(Self::import).collect(),
                result: Self::import(result),
                normal: Cond::always(),
                bounds: BTreeMap::new(),
            })),
        }
    }
}

impl Contract {
    pub(super) fn closed_binders(&self) -> bool {
        self.row
            .parameters()
            .chain(self.normal.parameters())
            .all(|v| self.bounds.contains_key(v))
            && self.params.iter().all(|p| p.bound_by(&self.bounds))
            && self.result.bound_by(&self.bounds)
    }

    // Resolve a declaration reference once against the required argument
    // contracts. The same substitution must cover both invocation and result.
    pub(super) fn satisfies(&self, required: &Self) -> bool {
        if self.params.len() != required.params.len() {
            return false;
        }
        let mut inputs = Vec::new();
        if !self.bounds.is_empty() {
            for (actual, formal) in required.params.iter().zip(&self.params) {
                super::calls::positive_inputs(actual, formal, true, &mut inputs);
            }
        }
        let (args, error) = algebra::infer(&self.bounds, &inputs);
        error.is_none()
            && self.row.substitute(&args).is_subset(&required.row)
            && self.result.substitute(&args).fits(&required.result)
            && required
                .params
                .iter()
                .zip(&self.params)
                .all(|(a, b)| a.fits(&b.substitute(&args)))
    }

    pub(super) fn stable(&self) -> Self {
        Self {
            row: self.row.stable(),
            normal: self.normal.stable(),
            result: self.result.map_rows(&mut |r| r.stable()),
            ..self.clone()
        }
    }

    pub(super) fn export(&self) -> wire::Contract<TypeId> {
        wire::Contract {
            requirements: Vec::new(),
            receiver_rows: self.receiver_rows,
            binding_access: self.binding_access.clone(),
            params: self.params.iter().map(Value::export).collect(),
            result: self.result.export(),
            row: self.row.export(key, parameter),
            normal: self.normal.export(key, parameter),
            bounds: self.bounds.values().map(|b| b.export(key)).collect(),
        }
    }

    pub(super) fn import(contract: &wire::Contract<TypeId>) -> Self {
        Self {
            receiver_rows: contract.receiver_rows,
            binding_access: contract.binding_access.clone(),
            params: contract.params.iter().map(Value::import).collect(),
            result: Value::import(&contract.result),
            row: Row::import(&contract.row, key, external),
            normal: Cond::import(&contract.normal, key, external),
            bounds: contract
                .bounds
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    (
                        Var {
                            owner: None,
                            index: i as u32,
                        },
                        Fixed::import(b, key),
                    )
                })
                .collect(),
        }
    }

    pub(super) fn instantiate_types(&self, lower: &mut Lowerer, args: &[TypeId]) -> Self {
        if args.is_empty() {
            return self.clone();
        }
        self.resolve_bound_types(lower, args)
    }

    /// Imported keys can already contain their concrete arguments. A symbolic
    /// test from the provider must still reduce to the new key or exception family.
    pub(super) fn resolve_bound_types(&self, lower: &mut Lowerer, args: &[TypeId]) -> Self {
        Self {
            receiver_rows: self.receiver_rows,
            binding_access: self.binding_access.clone(),
            params: self
                .params
                .iter()
                .map(|v| v.instantiate_types(lower, args))
                .collect(),
            result: self.result.instantiate_types(lower, args),
            row: self
                .row
                .resolve(|region| lower.instantiate_effect(region, args)),
            normal: self
                .normal
                .resolve(|region| lower.instantiate_effect(region, args)),
            bounds: self
                .bounds
                .iter()
                .map(|(v, b)| {
                    (
                        *v,
                        b.resolve(|region| lower.instantiate_effect(region, args)),
                    )
                })
                .collect(),
        }
    }
}

impl Lowerer {
    pub(super) fn instantiate_effect(
        &mut self,
        region: &wire::Region<TypeId>,
        args: &[TypeId],
    ) -> Fixed {
        use wire::Region;
        match region {
            Region::Marker(key) | Region::Binding(key) => {
                let applied = if args.is_empty() {
                    *key
                } else {
                    self.instantiate_ty(*key, args)
                };
                self.effect_label(applied)
            }
            Region::Family(path) | Region::Exact(path) => {
                // For Throw<T>, a concrete T may introduce one or more new
                // ancestors or be final. The old path cannot just be renamed.
                if let Some(leaf) = path.last() {
                    let applied = if args.is_empty() {
                        *leaf
                    } else {
                        self.instantiate_ty(*leaf, args)
                    };
                    self.exception_set(applied, matches!(region, Region::Exact(_)))
                } else {
                    Fixed::ground(region.clone())
                }
            }
            Region::Markers | Region::Bindings => Fixed::ground(region.clone()),
        }
    }

    pub(super) fn erased_value(&self, ty: TypeId) -> Value {
        match &self.types[ty] {
            hir::Type::Param(id) => self.parameter_value(*id).cloned().unwrap_or(Value::Plain),
            hir::Type::Function(id) | hir::Type::FunPtr(id) | hir::Type::GcLeafFunPtr(id) => {
                let function = &self.function_types[*id];
                let value = Value::Function(Box::new(Contract {
                    receiver_rows: 0,
                    binding_access: Vec::new(),
                    params: function
                        .parameters()
                        .map(|p| self.erased_value(*p))
                        .collect(),
                    result: self.erased_value(function.return_type),
                    row: Row::all(),
                    normal: Cond::always(),
                    bounds: BTreeMap::new(),
                }));
                if matches!(self.types[ty], hir::Type::Function(_)) {
                    value
                } else {
                    Value::Group(vec![value])
                }
            }
            hir::Type::Ptr(item) => Value::group(vec![self.erased_value(*item)]).invariant(),
            hir::Type::Tuple(items) => {
                Value::group(items.iter().map(|p| self.erased_value(*p)).collect())
            }
            _ => self.nominal_application(ty).map_or(Value::Plain, |app| {
                let value = Value::group(
                    app.arguments
                        .iter()
                        .map(|p| self.erased_value(*p))
                        .collect(),
                );
                let arguments = if matches!(self.types[ty], hir::Type::Enum(_)) {
                    value
                } else {
                    value.invariant()
                };
                self.instance_view(app.template, arguments)
            }),
        }
    }
}
