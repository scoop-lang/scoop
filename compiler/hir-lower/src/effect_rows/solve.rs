//! Dependency components are solved from callees to callers. Re-evaluate
//! complete equations against one previous snapshot per recursive round. A
//! new fact on either input to a gate therefore meets simultaneous additions
//! on the other input on the next round.
use super::*;
use hir::ImportedCallableSource;

impl Lowerer {
    fn declared_contract(&self, id: FunctionId, f: &hir::Function) -> Contract {
        let declaration = self.effect_rows.declarations.get(&id);
        let body = matches!(f.kind, hir::FunctionKind::User(_));
        let closed = declaration.is_some_and(|d| d.specified.is_some() && !d.open);
        let row = declaration
            .and_then(|d| d.specified.clone())
            .unwrap_or_else(|| {
                if matches!(
                    f.kind,
                    hir::FunctionKind::Abstract { .. }
                        | hir::FunctionKind::Extern(_)
                        | hir::FunctionKind::Intrinsic(_)
                ) {
                    declaration.map_or_else(Row::all, |d| Row::all().minus(&d.forbidden))
                } else {
                    Row::empty()
                }
            });
        let normal = if self.is_nothing_ty(f.return_ty) || (body && !closed) {
            Cond::never()
        } else {
            Cond::always()
        };
        let params = declaration.map_or_else(
            || {
                // Lambda and anonymous function bodies take their closure
                // object before the parameters visible in the source type.
                let hidden = usize::from(
                    matches!(
                        self.functions.origin(id),
                        crate::FunctionOrigin::Lexical { .. }
                    ) || f.method.is_some(),
                );
                f.params
                    .iter()
                    .skip(hidden)
                    .map(|p| self.erased_value(p.ty))
                    .collect()
            },
            |d| d.params.clone(),
        );
        let result = declaration
            .and_then(|d| d.result.clone())
            .unwrap_or_else(|| {
                if body {
                    Value::Bottom
                } else {
                    self.erased_value(f.return_ty)
                }
            });
        let bounds = declaration.map(|d| d.bounds.clone()).unwrap_or_default();
        let mut contract = Contract {
            receiver_rows: 0,
            binding_access: Vec::new(),
            params,
            result,
            row,
            normal,
            bounds,
        };
        self.specialize_receiver(id, &mut contract);
        contract
    }

    fn check_published(&mut self, id: FunctionId, body: &Row, contract: &Contract) {
        let f = &self.functions[id];
        let Some(d) = self.effect_rows.declarations.get(&id) else {
            return;
        };
        let span = d.span;
        let name = f.name.clone();
        let excess = body.violations(&contract.row);
        let forbidden = contract.row.intersect(&d.forbidden).max();
        if !excess.is_empty() {
            self.record_effect_problem(id, excess.clone());
            self.error(
                DiagnosticCode::E1131,
                span,
                format!(
                    "effect row of `{name}` does not cover {}",
                    self.describe_effects(&excess)
                ),
            );
        }
        if !forbidden.is_empty() {
            self.record_effect_problem(id, forbidden.clone());
            self.error(
                DiagnosticCode::E1131,
                span,
                format!(
                    "`{name}` may propagate forbidden effects {}",
                    self.describe_effects(&forbidden)
                ),
            );
        }
    }

    fn analyze_effects(
        &mut self,
        id: FunctionId,
        f: &hir::Function,
        functions: &Contracts,
        captures: &Environment,
        mode: Mode,
        check: bool,
    ) -> Analysis {
        self.current_file = self.function_files.get(&id).copied().unwrap_or(0);
        let mut contract = self.declared_contract(id, f);
        let mut row = Row::empty();
        for p in &f.context_parameters {
            row = row.union(&Row::fixed(self.effect_label(p.ty)));
        }
        let mut values = Environment::new();
        let mut dependencies = HashSet::new();
        let mut reads = HashSet::new();
        if let hir::FunctionKind::User(body) = &f.kind {
            let mut walk = Walk::new(self, functions, &body.locals, captures, mode, check);
            walk.pending_proofs = Some((id, &body.statements));
            if contract.receiver_rows > 0
                && let Some(param) = f.params.first()
            {
                let host =
                    contract.receiver_value(walk.lower.erased_value(param.ty).arguments().clone());
                walk.values
                    .insert(ValueSource::Local(body.locals[param.local].binding), host);
            }
            for (param, v) in f.params.iter().rev().zip(contract.params.iter().rev()) {
                walk.values.insert(
                    ValueSource::Local(body.locals[param.local].binding),
                    v.clone(),
                );
            }
            let d = walk.lower.effect_rows.declarations.get(&id);
            let closed = d.is_some_and(|d| d.specified.is_some() && !d.open);
            walk.result = d.and_then(|d| d.result.clone());
            let result = walk.block(&body.statements);
            if check && !result.sources.is_empty() {
                walk.lower
                    .effect_rows
                    .evidence
                    .edges
                    .insert(id, result.sources);
            }
            row = row.union(&result.row);
            let mut normal = result.fall.clone();
            let mut delivered = Value::Bottom;
            for (condition, value) in result.returns {
                normal = normal.or(&condition);
                if walk.result.is_none() && !condition.is_never() {
                    let value = value.delivered(&condition, mode);
                    delivered = delivered.join(&value).unwrap_or_else(|| {
                        walk.problem(
                            DiagnosticCode::E1132,
                            f.span,
                            "cannot infer a common effect contract for the returned functions"
                                .to_owned(),
                        );
                        walk.lower.erased_value(f.return_ty)
                    });
                }
            }
            if !closed {
                contract.row = contract.row.union(&row);
                if !walk.lower.is_nothing_ty(f.return_ty) {
                    contract.normal = normal;
                }
            }
            if walk.result.is_none() {
                contract.result = if delivered == Value::Bottom && !result.fall.is_never() {
                    walk.lower.erased_value(f.return_ty)
                } else {
                    delivered
                };
            }
            contract.binding_access = walk.binding_access;
            values = walk.values;
            dependencies = walk.edges;
            reads = walk.reads;
        }
        if check {
            // A stable reevaluation can be narrower than the conservative
            // recursive summary. Check the same contract that callers read.
            let published = &functions[&Node::Function(id)];
            self.note_recursive_upper_bound(id, f.span, &contract.row, &published.row);
            self.check_published(id, &row, published);
        }
        Analysis {
            contract,
            values,
            dependencies,
            captures: reads,
        }
    }

    fn evaluate_effect_node(
        &mut self,
        node: Node,
        results: &Contracts,
        captures: &Environment,
        mode: Mode,
        check: bool,
    ) -> Analysis {
        match node {
            Node::Function(id) => {
                let functions = self.functions.clone();
                self.analyze_effects(id, &functions[id], results, captures, mode, check)
            }
            Node::Constructor(key) => self.analyze_constructor(key, results, captures, mode, check),
            Node::Default(id) => self.analyze_default_captures(id, results, captures, mode),
        }
    }

    pub(crate) fn check_effect_rows(&mut self) {
        use hir::SourceContextConstructor as Constructor;
        let saved = self.current_file;
        self.prepare_instances();
        self.prepare_storage_contracts();
        let functions = self.functions.clone();
        self.index_capture_fields();
        let mut nodes = Vec::new();
        let mut results = Contracts::new();
        let mut captures = Environment::new();
        for (id, f) in functions.iter() {
            let contract = self.declared_contract(id, f);
            if let hir::FunctionKind::User(body) = &f.kind {
                for (param, value) in f.params.iter().rev().zip(contract.params.iter().rev()) {
                    captures.insert(
                        ValueSource::Local(body.locals[param.local].binding),
                        value.clone(),
                    );
                }
            }
            let key = Node::Function(id);
            nodes.push(key);
            results.insert(key, contract);
        }
        // A default has its own local IDs, even for captures of parameters
        // preceding it. Its lexical functions refer to these definition-site
        // bindings rather than the ones in the enclosing function body.
        let defaults = self
            .export_default_exprs
            .iter()
            .map(|(_, d)| d)
            .chain(self.local_default_exprs.iter().map(|(_, d)| &d.body));
        for default in defaults {
            use hir::LexicalDefinitionRoot as Root;
            let expression = &default.expression;
            for param in &expression.value_parameters {
                let i = param.position as usize;
                let local = &expression.body.locals[param.local];
                let value = match default.definition_root {
                    Root::Function(id) => {
                        let offset = usize::from(self.extension_receivers.contains_key(&id));
                        results
                            .get(&Node::Function(id))
                            .and_then(|c| c.params.get(i + offset))
                            .cloned()
                    }
                    Root::ClassConstructor(id) => self
                        .effect_rows
                        .constructors
                        .declarations
                        .get(&Constructor::Class(id))
                        .and_then(|d| d.params.get(i))
                        .cloned(),
                    Root::StructConstructor(id) => self
                        .effect_rows
                        .constructors
                        .declarations
                        .get(&Constructor::Struct(id))
                        .and_then(|d| d.params.get(i))
                        .cloned(),
                    Root::VariantConstructor(id) => self.enums[id.enumeration()].variants
                        [id.local_index() as usize]
                        .effect_contract
                        .as_ref()
                        .and_then(|c| c.params.get(i))
                        .map(Value::import),
                };
                captures.insert(
                    ValueSource::Local(local.binding),
                    value.unwrap_or_else(|| self.erased_value(local.ty)),
                );
            }
        }
        nodes.extend(
            self.class_constructors
                .iter()
                .map(|(id, _)| Node::Constructor(Constructor::Class(id))),
        );
        nodes.extend(
            self.struct_constructors
                .iter()
                .map(|(id, _)| Node::Constructor(Constructor::Struct(id))),
        );
        self.default_capture_nodes(&captures, &mut nodes);
        let mut graph = HashMap::new();
        let mut owners = HashMap::new();
        let mut captured = Vec::new();
        let order = nodes
            .iter()
            .copied()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect::<HashMap<_, _>>();
        self.start_callback_limits();
        for &node in &nodes {
            let analysis =
                self.evaluate_effect_node(node, &results, &captures, Mode::Recursive, false);
            if matches!(node, Node::Constructor(_) | Node::Default(_)) {
                // Seed the signatures from the first walk. Body facts
                // must be discovered from below, just as for ordinary functions.
                let mut seed = analysis.contract;
                seed.row = Row::empty();
                seed.normal = Cond::never();
                results.insert(node, seed);
            }
            for binding in analysis.values.keys() {
                if !captures.contains_key(binding) {
                    owners.entry(*binding).or_insert_with(Vec::new).push(node);
                }
            }
            for binding in analysis.captures {
                captured.push((node, binding));
            }
            graph.insert(node, analysis.dependencies.into_iter().collect::<Vec<_>>());
        }
        self.finish_callback_limits(&mut results);
        // Ordinary locals are recomputed by each walk. Only a read from
        // another lexical body needs a value on an edge of the component.
        // Joining every temporary here would compare successive refinements
        // of the same invariant store as if they were distinct aliases.
        let mut live_captures = HashSet::new();
        for (node, binding) in captured {
            live_captures.insert(binding);
            if let Some(owner) = owners.get(&binding) {
                graph.get_mut(&node).unwrap().extend(owner.iter().copied());
            }
        }
        for edges in graph.values_mut() {
            edges.sort_by_key(|n| order[n]);
            edges.dedup();
        }
        let components = crate::graph::strongly_connected_components(&nodes, &graph);
        for component in components.iter().rev() {
            let recursive = component.len() > 1 || graph[&component[0]].contains(&component[0]);
            let mode = if recursive {
                Mode::Recursive
            } else {
                Mode::Stable
            };
            // Only positive facts can grow on a recursive edge. A second
            // pass then intersects permissions over those fixed sources.
            let mut permissions = false;
            let mut distance = 0;
            loop {
                let mut updates = Vec::new();
                for &node in component {
                    let analysis =
                        self.evaluate_effect_node(node, &results, &captures, mode, false);
                    updates.push((node, analysis));
                }
                let mut changed = false;
                let mut conflict = None;
                for (node, analysis) in updates {
                    let mut next = analysis.contract;
                    let old = &results[&node];
                    if recursive {
                        next.row = old.row.union(&next.row);
                        next.normal = old.normal.or(&next.normal);
                        if !permissions {
                            next.result = next.result.without_permissions(true);
                        }
                        if let Some(join) = old.result.advance(&next.result) {
                            next.result = join;
                        } else {
                            conflict = Some(format!(
                                "incompatible return contracts {} and {}",
                                old.result.describe(self),
                                next.result.describe(self)
                            ));
                        }
                    }
                    if old != &next {
                        results.insert(node, next);
                        changed = true;
                    }
                    for (binding, mut value) in analysis.values {
                        if !live_captures.contains(&binding) {
                            continue;
                        }
                        if recursive && !permissions {
                            value = value.without_permissions(true);
                        }
                        if (recursive || self.inferred_writable(binding))
                            && let Some(old) = captures.get(&binding)
                        {
                            if let Some(join) = old.advance(&value) {
                                value = join;
                            } else {
                                conflict = Some(format!(
                                    "incompatible captured contracts {} and {}",
                                    old.describe(self),
                                    value.describe(self)
                                ));
                            }
                        }
                        if captures.get(&binding) != Some(&value) {
                            changed = true;
                            captures.insert(binding, value);
                        }
                    }
                }
                if !recursive {
                    break;
                }
                // With frozen sources every noncyclic delivery path visits
                // at most |component| vertices. A new restriction beyond
                // that must depend on a nonidentity cycle (design §5.5.2).
                if conflict.is_some() || (permissions && changed && distance >= component.len()) {
                    if let Some(id) = component.iter().find_map(|node| match node {
                        Node::Function(id) => Some(*id),
                        _ => None,
                    }) {
                        self.current_file = self.function_files.get(&id).copied().unwrap_or(0);
                        let detail = conflict.as_deref().unwrap_or(
                            "a cyclic callback parameter keeps narrowing the permitted effects",
                        );
                        self.error(
                            DiagnosticCode::E1132,
                            self.functions[id].span,
                            format!("recursive function values require an explicit nested effect contract in `{}`: {detail}", self.functions[id].name),
                        );
                    }
                    break;
                }
                if !changed {
                    if permissions {
                        break;
                    }
                    permissions = true;
                } else if permissions {
                    distance += 1;
                }
            }
            for &node in component {
                let mut published = results[&node].stable();
                if let Node::Function(id) = node
                    && published.result == Value::Bottom
                {
                    // A slot can deliver its declared result even when this
                    // implementation has no normal exit. Direct calls still
                    // use the implementation's separate normal condition.
                    published.result = self.erased_value(functions[id].return_ty);
                }
                results.insert(node, published);
            }
        }
        for value in captures.values_mut() {
            *value = value.map_rows(&mut |r| r.stable());
        }
        for node in nodes {
            if let Node::Constructor(key) = node {
                self.evaluate_effect_node(node, &results, &captures, Mode::Stable, true);
                self.effect_rows
                    .constructors
                    .exports
                    .insert(key, results[&node].export());
            }
        }
        let eager = self
            .initialization_units
            .iter()
            .filter(|(_, unit)| unit.schedule == hir::InitializationSchedule::EagerStartup)
            .map(|(_, unit)| unit.initializer)
            .collect::<HashSet<_>>();
        let literals = self
            .lambdas
            .iter()
            .map(|(_, lambda)| lambda.definition)
            .chain(
                self.anonymous_functions
                    .iter()
                    .map(|(_, function)| function.definition),
            )
            .filter_map(|definition| match definition {
                hir::LexicalFunctionDefinition::Source { function, .. } => Some(function),
                hir::LexicalFunctionDefinition::Template(_) => None,
            })
            .collect::<HashSet<_>>();
        for (id, f) in functions.iter() {
            let final_facts = self.analyze_effects(id, f, &results, &captures, Mode::Stable, true);
            let contract = &results[&Node::Function(id)];
            if !final_facts
                .contract
                .result
                .invariant_slots_match(&contract.result)
                || final_facts.values.iter().any(|(binding, value)| {
                    live_captures.contains(binding)
                        && captures
                            .get(binding)
                            .is_some_and(|published| !value.invariant_slots_match(published))
                })
            {
                self.error(DiagnosticCode::E1132, f.span, format!(
                    "invariant function storage in `{}` requires equal read and write contracts", f.name
                ));
            }
            self.check_effect_overrides(id, contract, &results);
            if eager.contains(&id) {
                let maximum = contract.row.max();
                let bad = maximum
                    .requirements(|ty| self.is_required_effect(*ty))
                    .union(&maximum.intersect(&self.effect_rows.default_failures));
                if !bad.is_empty() {
                    self.record_effect_problem(id, bad.clone());
                    self.error(
                        DiagnosticCode::E1134,
                        f.span,
                        format!(
                            "eager initializer leaves unhandled effects {}",
                            self.describe_effects(&bad)
                        ),
                    );
                }
            }
            let mut export = contract.export();
            export.requirements = self.export_requirement_effects(f);
            let closed_binders = contract.closed_binders();
            if self.effect_rows.declarations.contains_key(&id)
                && !self.local_function_by_function.contains_key(&id)
                && !literals.contains(&id)
            {
                if !closed_binders {
                    self.error(
                        DiagnosticCode::E1133,
                        f.span,
                        format!(
                            "effect contract of `{}` needs an explicit type for the polymorphic function value",
                            f.name
                        ),
                    );
                }
                let mut dependencies = Vec::new();
                export.map(|key| dependencies.push(*key));
                dependencies.sort();
                dependencies.dedup();
                if !dependencies.is_empty() {
                    self.check_signature_visibility(
                        &f.access,
                        &dependencies,
                        f.span,
                        &format!("effect contract of `{}`", f.name),
                    );
                }
            }
            // A lexical body can capture its enclosing function's row
            // variables. Its local result is valid in that scope, but the
            // indices have no meaning as standalone template binders.
            if closed_binders {
                self.effect_rows.exports.insert(id, export);
            }
        }
        self.finish_effect_notes(&results);
        self.current_file = saved;
    }

    fn check_effect_overrides(
        &mut self,
        id: FunctionId,
        implementation: &Contract,
        contracts: &Contracts,
    ) {
        use crate::defaults::DefaultOverrideSource;
        let mut inherited = self
            .override_default_sources
            .get(&id)
            .cloned()
            .unwrap_or_default();
        for &(current, base) in &self.effect_rows.overrides {
            if id == current {
                inherited.push(DefaultOverrideSource::Local {
                    function: base,
                    type_arguments: vec![],
                });
            }
        }
        let span = self.functions[id].span;
        for source in inherited {
            let mut slot = match source {
                DefaultOverrideSource::Local {
                    function,
                    type_arguments,
                } => {
                    let mut slot = contracts[&Node::Function(function)]
                        .instantiate_types(self, &type_arguments);
                    self.refine_local_slot(id, function, &type_arguments, &mut slot);
                    slot
                }
                DefaultOverrideSource::Imported { declaration, owner } => {
                    let Some(inherited) = self
                        .dependencies
                        .as_ref()
                        .and_then(|d| d.callable_declaration(declaration).ok())
                    else {
                        continue;
                    };
                    let Some(record) = inherited.interface().effect_contract().cloned() else {
                        continue;
                    };
                    let bindings = self.inherited_member_bindings(id, owner, &inherited);
                    let mut slot = self.import_effects(Some(record), &bindings, span);
                    if let Err(error) = self.refine_imported_slot(id, owner, &inherited, &mut slot)
                    {
                        self.diagnostics.push(error);
                        continue;
                    }
                    slot
                }
            };
            slot.bind_receiver(None);
            let mut implementation = implementation.clone();
            implementation.bind_receiver(None);
            if !implementation.satisfies(&slot) {
                let detail = if implementation.bounds.is_empty() && slot.bounds.is_empty() {
                    let excess = implementation.row.violations(&slot.row);
                    if !excess.is_empty() {
                        self.record_effect_problem(id, excess.clone());
                        format!(" (excess effects {})", self.describe_effects(&excess))
                    } else {
                        " (incompatible parameter or result effects)".to_owned()
                    }
                } else {
                    " (incompatible polymorphic effects)".to_owned()
                };
                self.error(
                    DiagnosticCode::E1135,
                    span,
                    format!(
                        "override of `{}` violates its inherited effect contract{detail}",
                        self.functions[id].name
                    ),
                );
                break;
            }
        }
    }
}

pub(crate) fn check_entry(
    module: &hir::Module,
    id: FunctionId,
    strict: bool,
) -> Result<Option<String>, String> {
    let name = &module.functions[id].name;
    let Some(contract) = module.effect_contracts.get(&id) else {
        return Err(format!("cannot establish the effect contract of {name}"));
    };
    let row = &contract.row;
    let row = Row::import(
        row,
        |k| *k,
        |p| Var {
            owner: None,
            index: p.0,
        },
    );
    let maximum = row.max();
    let bad = if strict {
        maximum.clone()
    } else {
        maximum.requirements(|ty| module.is_required_effect(*ty))
    };
    let describe = |ty: &TypeId| hir::type_name(module, *ty);
    if !bad.is_empty() {
        return Err(format!(
            "{name} leaves unhandled effects {}",
            bad.describe(describe)
        ));
    }
    let throwing = maximum.intersect(&Fixed::exceptions());
    Ok((!throwing.is_empty()).then(|| {
        format!(
            "cannot rule out unhandled exceptions escaping {name}: {}",
            throwing.describe(describe)
        )
    }))
}
