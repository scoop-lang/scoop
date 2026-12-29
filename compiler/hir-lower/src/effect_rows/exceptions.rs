use super::*;

#[derive(Clone, Copy, Hash, Debug, PartialEq, Eq)]
pub(super) enum Trap {
    Unwrap,
    Cast,
    Bounds,
    Arithmetic,
    Argument,
    State,
}

impl Lowerer {
    pub(crate) fn initialize_effect_traps(&mut self, defined: Option<&hir::CompilerExceptionCore>) {
        self.initialize_entry_failures(defined);
        use Trap::*;
        for trap in [Unwrap, Cast, Bounds, Arithmetic, Argument, State] {
            let ty = match &self.core {
                crate::CoreLoweringAuthority::Defined => {
                    let Some(core) = defined else { continue };
                    let class = match trap {
                        Unwrap => core.unwrap_exception,
                        Cast => core.class_cast_exception,
                        Bounds => core.index_out_of_bounds_exception,
                        Arithmetic => core.arithmetic_exception,
                        Argument => core.illegal_argument_exception,
                        State => core.illegal_state_exception,
                    }
                    .class();
                    self.class_applications[self.classes[class].self_application].canonical_type
                }
                crate::CoreLoweringAuthority::Imported(protocols) => {
                    let core = protocols.exceptions();
                    let nominal = match trap {
                        Unwrap => core.unwrap_exception(),
                        Cast => core.class_cast_exception(),
                        Bounds => core.index_out_of_bounds_exception(),
                        Arithmetic => core.arithmetic_exception(),
                        Argument => core.illegal_argument_exception(),
                        State => core.illegal_state_exception(),
                    }
                    .persistent();
                    match self.imported_signature_type(&scoop_identity::SignatureTypeKey::Nominal(
                        nominal,
                    )) {
                        Ok(ty) => ty,
                        Err(error) => {
                            self.error(
                                DiagnosticCode::E1403,
                                Span::new(0, 0),
                                format!("cannot resolve implicit exception: {error:?}"),
                            );
                            continue;
                        }
                    }
                }
            };
            let mask = self.exception_set(ty, true);
            self.effect_rows.traps.insert(trap, mask);
        }
    }
}

impl Walk<'_> {
    pub(super) fn implicit(&self, kind: Trap, site: Span) -> Flow {
        let mut flow = Flow::effect(Row::fixed(
            self.lower
                .effect_rows
                .traps
                .get(&kind)
                .cloned()
                .unwrap_or_else(Fixed::exceptions),
        ));
        if self.check {
            flow.record_trap(site);
        }
        flow
    }
    pub(super) fn initialization(&mut self, id: hir::InitializationUnitId, site: Span) -> Flow {
        let unit = &self.lower.initialization_units[id];
        let function = unit.initializer;
        self.edges.insert(Node::Function(function));
        let row = self.functions[&Node::Function(function)].row.clone();
        let mut result = Flow::effect(row);
        if unit.schedule == hir::InitializationSchedule::LazyAccess {
            result = result.then(self.implicit(Trap::State, site), self.mode);
        }
        result
    }
}
