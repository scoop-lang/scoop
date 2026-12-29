use super::*;

impl Walk<'_> {
    pub(super) fn arguments(&mut self, args: &[hir::Expr]) -> (Flow, Vec<Value>) {
        let mut flow = Flow::pure();
        let mut values = Vec::with_capacity(args.len());
        for arg in args {
            let next = self.expr(arg);
            values.push(next.value.clone());
            flow = flow.then(next, self.mode);
        }
        (flow, values)
    }

    fn closure(&mut self, definition: hir::LexicalFunctionDefinition, expr: &hir::Expr) -> Flow {
        let mut contract = match definition {
            hir::LexicalFunctionDefinition::Source { function, .. } => {
                self.edges.insert(Node::Function(function));
                self.functions[&Node::Function(function)].clone()
            }
            hir::LexicalFunctionDefinition::Template(template) => {
                if self.lower.imported_generic_templates[template]
                    .source
                    .body()
                    .lexical_effects()
                    .is_none()
                {
                    let value = self.recovered_view(&Value::Plain, expr.ty, expr);
                    return Flow::value(value);
                }
                self.lower
                    .template_contract(template, expr.origin.concrete().evaluation.span)
            }
        };
        // A lexical body uses the enclosing declaration's type parameters.
        // Its binding obligations must follow the closure across that boundary.
        for (index, access) in contract.binding_access.drain(..).enumerate() {
            self.merge_binding_access(index, access);
        }
        Flow::value(Value::Function(Box::new(contract)))
    }

    fn recovered_view(&mut self, source: &Value, ty: TypeId, expr: &hir::Expr) -> Value {
        let mut shape = self.lower.erased_value(ty);
        match (source, &shape) {
            // A captured binding that is still being solved has not yet
            // delivered any value to cast. Erasing it here would inject an
            // arbitrary callback row into the first recursive round.
            (Value::Bottom, _) => Value::Bottom,
            (Value::Function(_), Value::Function(_)) => source.clone(),
            (Value::Group(a) | Value::Invariant(a), Value::Group(b) | Value::Invariant(b))
                if a.len() == b.len() =>
            {
                source.clone()
            }
            _ => {
                if !shape.dynamic_view(true) {
                    self.problem(
                        DiagnosticCode::E1132,
                        expr.origin.concrete().evaluation.span,
                        "cannot recover an invariant function effect contract from an erased value"
                            .into(),
                    );
                }
                shape
            }
        }
    }

    fn view_obligation(&mut self, expr: &hir::Expr, value: &Value) {
        if !self.check {
            return;
        }
        let origin = expr.origin.definition();
        if let Some(target) = self
            .lower
            .effect_rows
            .views
            .get(&(origin.context, origin.span))
            .cloned()
        {
            self.check_value(value, &target, expr.origin.concrete().evaluation.span);
        }
    }

    pub(super) fn expr(&mut self, e: &hir::Expr) -> Flow {
        use hir::ExprKind as E;
        // Instantiated defaults retain provider offsets for declaration
        // lookups. Report obligations at their evaluation in the caller.
        let site = e.origin.concrete().evaluation.span;
        let explicit = if matches!(
            e.kind,
            E::StructInit { .. }
                | E::ClassInit { .. }
                | E::SingletonValue(_)
                | E::ArrayGenerate { .. }
                | E::ArrayLiteral(_)
                | E::AtomicNew(_)
        ) {
            let source = e.origin.definition();
            self.lower
                .effect_rows
                .type_arguments
                .get(&(source.context, source.span))
                .cloned()
        } else {
            None
        };
        let mut flow = match &e.kind {
            E::Unreachable => Flow::dead(),
            E::ContextLookup(_) | E::ContextQuery { required: true } => {
                let mut read = Flow::effect(Row::fixed(self.lower.effect_label(e.ty)));
                if self.check {
                    read.record_binding(site);
                }
                read
            }
            E::ContextQuery { required: false }
            | E::ByteArrayLiteral(_)
            | E::ByteArrayConstant { .. }
            | E::EmbeddedFileArrayLiteral(_)
            | E::StringLiteral { .. }
            | E::IntegerLiteral(_)
            | E::BoolLiteral(_)
            | E::CharLiteral(_)
            | E::FloatLiteral(_)
            | E::UnitLiteral
            | E::AnnotationKey(_)
            | E::ConstructorReceiver
            | E::SingletonValue(_)
            | E::GenericDelegateStorageRead(_)
            | E::SizeOf(_)
            | E::AlignOf(_)
            | E::ReleaseFieldLoad(_)
            | E::NoneLiteral => Flow::pure(),
            E::InitializingClassFieldAccess { field } => {
                Flow::value(self.initializing_field_value(*field))
            }
            E::InitializingStructFieldAccess { owner, field } => {
                Flow::value(self.field_value(&hir::FieldRef::StructField {
                    owner: *owner,
                    field: *field,
                }))
            }
            E::ConstructorParam(id) => Flow::value(self.constructor_param(*id)),
            E::Local(id) => {
                let local = &self.locals[*id];
                Flow::value(
                    self.values
                        .get(&ValueSource::Local(local.binding))
                        .cloned()
                        .unwrap_or_else(|| self.lower.erased_value(local.ty)),
                )
            }
            E::Capture(binding) => {
                let source = ValueSource::Local(*binding);
                self.reads.insert(source);
                Flow::value(self.captures.get(&source).cloned().unwrap_or(Value::Bottom))
            }
            E::GlobalRead(id) => Flow::value(self.global_value(*id)),
            E::Lambda(id) => self.closure(self.lower.lambdas[*id].definition, e),
            E::AnonymousFunction(id) => {
                self.closure(self.lower.anonymous_functions[*id].definition, e)
            }
            E::FunctionAddress(target) => {
                let (mut contract, _) = self.target(*target, false, site);
                if !contract.binding_access.is_empty() {
                    self.apply_generic_values(*target, &mut [], None, e, &mut contract);
                    contract.binding_access.clear();
                }
                self.specialize_member_reference(*target, &mut contract, site);
                Flow::value(Value::group(vec![Value::Function(Box::new(contract))]))
            }
            E::ForeignCallbackRegister {
                closure,
                registration,
            } => {
                let mut action = self.expr(closure);
                // The managed callback omits the ABI's native context slot.
                let context =
                    self.lower.foreign_callback_registrations[*registration].context_index;
                if let Value::Function(c) = &mut action.value {
                    c.params.insert(context as usize, Value::Plain);
                    let origin = e.origin.definition();
                    if let Some(declared) = self
                        .lower
                        .effect_rows
                        .type_arguments
                        .get(&(origin.context, origin.span))
                        .cloned()
                    {
                        self.check_value(&Value::Function(c.clone()), &declared.field(0), site);
                    }
                    // Registration carries all snapshot requirements. The
                    // trampoline records an exception as a failure status.
                    action.row = action.row.union(
                        &c.row
                            .minus(&Fixed::exceptions())
                            .gate(&action.fall, self.mode),
                    );
                    c.row = Row::empty();
                    c.normal = Cond::always();
                }
                action.value = Value::group(vec![action.value]);
                action
            }
            E::CallableReference(id) => {
                let reference = self.lower.callable_references[*id].clone();
                let mut flow = reference
                    .target
                    .receiver()
                    .map_or_else(Flow::pure, |r| self.expr(r));
                let mut host = reference.target.receiver().map(|_| flow.value.clone());
                for capture in &reference.captures {
                    flow = flow.then(self.expr(&capture.source), self.mode);
                }
                flow.value = if let Some(target) =
                    reference.target.callee(&self.lower.bound_callable_refs)
                {
                    let (mut c, _) = self.target(target, false, site);
                    if let (Some(receiver), Some(view)) =
                        (reference.target.receiver(), host.as_mut())
                    {
                        self.project_receiver(target, receiver.ty, view, site);
                    }
                    if !c.binding_access.is_empty() || host.is_some() || c.receiver_rows > 0 {
                        if let (
                            Some(receiver),
                            hir::CallableReferenceTarget::BoundExtension { .. },
                        ) = (&host, &reference.target)
                        {
                            let mut supplied = vec![Value::Plain; c.params.len()];
                            if let Some(first) = supplied.first_mut() {
                                *first = receiver.clone();
                            }
                            self.apply_generic_values(target, &mut supplied, None, e, &mut c);
                            if let Some(expected) = c.params.first() {
                                self.check_value(receiver, expected, site);
                            }
                        } else {
                            self.apply_generic_values(target, &mut [], host.as_ref(), e, &mut c);
                        }
                        c.binding_access.clear();
                    }
                    self.specialize_member_reference(target, &mut c, site);
                    if matches!(
                        reference.target,
                        hir::CallableReferenceTarget::BoundExtension { .. }
                    ) && !c.params.is_empty()
                    {
                        c.params.remove(0);
                    }
                    Value::Function(Box::new(c))
                } else if let hir::CallableReferenceTarget::BoundIntrinsic { intrinsic, .. } =
                    reference.target
                {
                    // Primitive operations have no callee node. Only invocation can trap.
                    let Value::Function(mut contract) = self.lower.erased_value(e.ty) else {
                        unreachable!("a bound primitive reference has a function type")
                    };
                    contract.row = if intrinsic.requires_arithmetic_exception() {
                        self.implicit(Trap::Arithmetic, site).row
                    } else {
                        Row::empty()
                    };
                    Value::Function(contract)
                } else {
                    self.lower.erased_value(e.ty)
                };
                flow
            }
            E::Call {
                callee,
                args,
                receiver,
                ..
            } => {
                let (flow, mut values) = self.arguments(args);
                let (mut contract, selection) = self.target(*callee, false, site);
                // An imported nominal method represented by Call has its
                // dispatch receiver before the source parameters. Extensions
                // retain the receiver in their source contract.
                let (host, inputs) = if matches!(receiver, hir::SourceCallReceiver::Receiver { .. })
                    && values.len() == contract.params.len() + 1
                {
                    let (host, inputs) = values.split_at_mut(1);
                    self.project_receiver(*callee, args[0].ty, &mut host[0], site);
                    (host.first(), inputs)
                } else {
                    (None, values.as_mut_slice())
                };
                self.apply_generic_values(*callee, inputs, host, e, &mut contract);
                let invoke = self.invoke_selected(Some(selection), &contract, inputs, site);
                flow.then(invoke, self.mode)
            }
            E::MethodCall {
                receiver,
                callee,
                args,
            }
            | E::DirectSuperMethodCall {
                receiver,
                callee,
                args,
            } => {
                let receiver_ty = receiver.ty;
                let receiver = self.expr(receiver);
                let origin = e.origin.definition();
                let mut host = self
                    .lower
                    .effect_rows
                    .companion_arguments
                    .get(&(origin.context, origin.span))
                    .unwrap_or(&receiver.value)
                    .clone();
                let (args, mut values) = self.arguments(args);
                let mut flow = receiver.then(args, self.mode);
                if let Some(target) = callee.declared_callable(&self.lower.bound_callable_refs) {
                    self.project_receiver(target, receiver_ty, &mut host, site);
                    let (mut contract, selection) = self.target(
                        target,
                        matches!(e.kind, E::DirectSuperMethodCall { .. }),
                        site,
                    );
                    if matches!(callee, hir::MethodCallee::Bound(_)) {
                        contract.normal = Cond::always();
                    }
                    self.apply_generic_values(target, &mut values, Some(&host), e, &mut contract);
                    // Only the direct fixed-size core wrapper may use the
                    // index proof. Receiver and argument effects stay above.
                    if !selection.via_slot
                        && self.proven(e)
                        && let Some(bounds) = self.lower.effect_rows.traps.get(&Trap::Bounds)
                    {
                        contract.row = contract.row.minus(bounds);
                    }
                    let invoke = self.invoke_selected(Some(selection), &contract, &values, site);
                    flow = flow.then(invoke, self.mode);
                } else {
                    flow.value = Value::Plain;
                }
                flow
            }
            E::CallableCall { callee, args, .. } | E::NativePointerCall { callee, args, .. } => {
                let receiver = self.expr(callee);
                let (args, values) = self.arguments(args);
                let callable = if matches!(e.kind, E::NativePointerCall { .. }) {
                    receiver.value.field(0)
                } else {
                    receiver.value.clone()
                };
                let action = match &callable {
                    Value::Function(contract) => {
                        let mut action = self.invoke(contract, &values, site);
                        action.fall = Cond::always();
                        action
                    }
                    Value::Bottom => Flow::dead(),
                    _ => Flow::effect(Row::all()),
                };
                receiver.then(args, self.mode).then(action, self.mode)
            }
            E::StructInit { constructor, args } => self.constructor(
                hir::ConstructorApplicationRef::Struct(*constructor),
                args,
                site,
                explicit.as_ref(),
            ),
            E::ClassInit { constructor, args } => self.constructor(
                hir::ConstructorApplicationRef::Class(*constructor),
                args,
                site,
                explicit.as_ref(),
            ),
            E::VariantConstruct { variant, args } => self.construct_variant(*variant, args, e),
            E::TupleLiteral(items) | E::StructConstruct { fields: items, .. } => {
                let (mut flow, values) = self.arguments(items);
                flow.value = Value::group(values);
                flow
            }
            E::ArrayLiteral(items) => {
                let (mut flow, values) = self.arguments(items);
                let mut element = Value::Bottom;
                for value in values {
                    element = element.join(&value).unwrap_or(Value::Plain);
                }
                flow.value = Value::group(vec![element]);
                flow
            }
            E::ArrayGenerate { count, initializer } => {
                let size = match count.kind {
                    E::IntegerLiteral(n) => Some(n.raw_bits() as i64),
                    _ => None,
                };
                let count = self.expr(count);
                let init = self.expr(initializer);
                let (row, value) = match &init.value {
                    Value::Function(c) => (c.row.clone(), c.result.clone()),
                    Value::Bottom => (Row::empty(), Value::Bottom),
                    _ => (Row::all(), Value::Plain),
                };
                let mut gen_flow = count.then(init, self.mode);
                if size.is_none_or(|n| n < 0) {
                    gen_flow = gen_flow.then(self.implicit(Trap::Argument, site), self.mode);
                }
                if size.is_none_or(|n| n > 0) {
                    gen_flow = gen_flow.then(Flow::effect(row), self.mode);
                    gen_flow.value = Value::group(vec![value]);
                } else {
                    gen_flow.value = Value::group(vec![Value::Bottom]);
                    if size.is_some_and(|n| n < 0) {
                        gen_flow.fall = Cond::never();
                    }
                }
                gen_flow
            }
            E::ArrayAssembly(assembly) => {
                let mut flow = Flow::pure();
                for hir::ArrayAssemblyPart::Element(item)
                | hir::ArrayAssemblyPart::CopyArray(item) in &assembly.parts
                {
                    flow = flow.then(self.expr(item), self.mode);
                }
                flow.value = self.lower.erased_value(e.ty);
                flow
            }
            E::Index {
                receiver, index, ..
            } => {
                let array = self.expr(receiver);
                let value = array.value.field(0);
                let mut read = array.then(self.expr(index), self.mode);
                if !self.proven(e) {
                    read = read.then(self.implicit(Trap::Bounds, site), self.mode);
                }
                read.value = value;
                read
            }
            E::ArraySet {
                receiver,
                index,
                value,
                ..
            } => {
                let array = self.expr(receiver);
                let expected = array.value.field(0);
                let before = array.then(self.expr(index), self.mode);
                let rhs = self.expr(value);
                self.check_value(&rhs.value, &expected, value.span);
                let mut write = before.then(rhs, self.mode);
                if !self.proven(e) {
                    write = write.then(self.implicit(Trap::Bounds, site), self.mode);
                }
                write
            }
            E::FieldAccess { receiver, field } => {
                let mut flow = self.expr(receiver);
                let origin = e.origin.definition();
                if let Some(view) = self
                    .lower
                    .effect_rows
                    .companion_arguments
                    .get(&(origin.context, origin.span))
                {
                    flow.value = view.clone();
                }
                if let hir::FieldRef::ClassField { owner, .. } = *field {
                    self.project_parent(receiver.ty, owner, &mut flow.value, site);
                }
                flow.value = if let hir::FieldRef::TupleIndex(i) = field {
                    flow.value.field(*i as usize)
                } else {
                    self.receiver_field_value(&flow.value, field, false, site)
                };
                flow
            }
            E::Unwrap {
                operand,
                trap_on_none,
            } => {
                let mut flow = self.expr(operand);
                let value = flow.value.field(0);
                if *trap_on_none && !self.proven(e) {
                    flow = flow.then(self.implicit(Trap::Unwrap, site), self.mode);
                }
                flow.value = value;
                flow
            }
            E::SomeWrap(item) => {
                let mut f = self.expr(item);
                f.value = Value::group(vec![f.value]);
                f
            }
            E::Cast {
                operand,
                optional,
                check_ty,
            } => {
                let mut flow = self.expr(operand);
                let mut value = self.recovered_view(&flow.value, *check_ty, e);
                self.view_obligation(e, &value);
                if *optional {
                    value = Value::group(vec![value]);
                } else if !self.proven(e) {
                    flow = flow.then(self.implicit(Trap::Cast, site), self.mode);
                }
                flow.value = value;
                flow
            }
            E::IsInstance { operand, check_ty } => {
                let mut flow = self.expr(operand);
                // A runtime type test only returns a Boolean. An explicit
                // row is a request for that view, even without a later read.
                let source = e.origin.definition();
                if self.check
                    && self
                        .lower
                        .effect_rows
                        .views
                        .contains_key(&(source.context, source.span))
                {
                    let value = self.recovered_view(&flow.value, *check_ty, e);
                    self.view_obligation(e, &value);
                }
                flow.value = Value::Plain;
                flow
            }
            E::VariantPayloadProject { operand, field } => {
                let mut f = self.expr(operand);
                let index = self.lower.variant_payload_index(*field);
                f.value = self.variant_payload(field.variant, index, &f.value);
                f
            }
            E::Upcast(source) | E::Box(source) => {
                let mut flow = self.expr(source);
                self.project_parent(source.ty, e.ty, &mut flow.value, site);
                flow
            }
            E::NativeFunctionPointerCast {
                operand: source, ..
            }
            | E::FunctionCoercion { source, .. }
            | E::Unbox(source)
            | E::ArrayClone(source) => self.expr(source),
            E::CharCode(x)
            | E::CharFromCodeUnchecked(x)
            | E::PtrFromNonZeroULong(x)
            | E::PtrToULong(x)
            | E::PtrCast(x)
            | E::ArrayLen(x)
            | E::IsSome(x)
            | E::VariantTest { operand: x, .. }
            | E::Unary { operand: x, .. }
            | E::IntegerConversion { operand: x, .. }
            | E::FloatUnary { operand: x, .. }
            | E::FloatConversion { operand: x, .. }
            | E::PrimitiveUnary { operand: x, .. }
            | E::ForeignCallbackOperation { callback: x, .. } => {
                let mut flow = self.expr(x);
                flow.value = Value::Plain;
                flow
            }
            E::IntegerOperation(operation) => {
                let flow = match operation {
                    hir::IntegerExpression::Unary { operand, .. } => self.expr(operand),
                    hir::IntegerExpression::Binary { lhs, rhs, .. } => {
                        self.expr(lhs).then(self.expr(rhs), self.mode)
                    }
                };
                if operation.is_managed() && !self.proven(e) {
                    flow.then(self.implicit(Trap::Arithmetic, site), self.mode)
                } else {
                    flow
                }
            }
            E::Binary { op, lhs, rhs } => {
                let left = self.expr(lhs);
                let right = self.expr(rhs);
                let short = match (op, &lhs.kind) {
                    (hir::BinOp::And, E::BoolLiteral(literal)) => Some(!*literal),
                    (hir::BinOp::Or, E::BoolLiteral(literal)) => Some(*literal),
                    _ => None,
                };
                let bypass = left.fall.clone();
                if short == Some(true) {
                    left
                } else {
                    let mut combined = left.then(right, self.mode);
                    // Comparisons, including identity of function objects,
                    // produce a Boolean and never return either operand.
                    combined.value = Value::Plain;
                    if short.is_none() && matches!(op, hir::BinOp::And | hir::BinOp::Or) {
                        combined.fall = bypass;
                    }
                    combined
                }
            }
            E::FloatBinary { lhs, rhs, .. } | E::PrimitiveBinary { lhs, rhs, .. } => {
                self.expr(lhs).then(self.expr(rhs), self.mode)
            }
            E::AddressOf(place) => {
                let pointee = match place {
                    hir::Place::Local(id) => {
                        let local = &self.locals[*id];
                        self.values
                            .get(&ValueSource::Local(local.binding))
                            .cloned()
                            .unwrap_or_else(|| self.lower.erased_value(local.ty))
                    }
                    hir::Place::Global(id) => self.global_value(*id),
                    hir::Place::ExternalGlobal { property, ty, .. } => {
                        self.lower.external_global_value(*property, *ty, site)
                    }
                };
                Flow::value(Value::group(vec![pointee]).invariant())
            }
            E::PtrOffset {
                pointer, offset, ..
            } => {
                let pointer = self.expr(pointer);
                let view = pointer.value.clone();
                let mut result = pointer.then(self.expr(offset), self.mode);
                result.value = view;
                result
            }
            E::PtrLoad { pointer, offset }
            | E::PtrStore {
                pointer, offset, ..
            } => {
                let mut flow = self.expr(pointer);
                let view = flow.value.field(0);
                if let Some(offset) = offset {
                    flow = flow.then(self.expr(offset), self.mode);
                }
                if let E::PtrStore { value, .. } = &e.kind {
                    let write = self.expr(value);
                    self.check_value(&write.value, &view, value.span);
                    flow = flow.then(write, self.mode);
                    flow.value = Value::Plain;
                } else {
                    flow.value = view;
                }
                flow
            }
            E::AtomicNew(item) => {
                let mut flow = self.expr(item);
                flow.value = Value::group(vec![flow.value]);
                flow
            }
            E::Atomic(op) => {
                use scoop_identity::{
                    AtomicCompareExchangeResult as ResultKind, AtomicOperation as Op,
                };
                let mut flow = self.expr(&op.object);
                let view = flow.value.field(0);
                if let Op::CompareExchange { expected, .. } = &op.operation {
                    flow = flow.then(self.expr(expected), self.mode);
                }
                if let Op::CompareExchange { value, .. }
                | Op::Store { value, .. }
                | Op::Rmw { value, .. } = &op.operation
                {
                    let write = self.expr(value);
                    self.check_value(&write.value, &view, value.span);
                    flow = flow.then(write, self.mode);
                }
                flow.value = match op.operation {
                    Op::Store { .. }
                    | Op::CompareExchange {
                        result: ResultKind::Success,
                        ..
                    } => Value::Plain,
                    _ => view,
                };
                flow
            }
            E::MaybeUninit(op) => op.operand().map_or_else(Flow::pure, |x| self.expr(x)),
        };
        if let Some(arguments) = explicit {
            if !matches!(flow.value, Value::Plain) {
                self.check_value(&flow.value, &arguments, site);
            }
            flow.value.set_arguments(arguments.invariant());
        } else if !matches!(&flow.value, Value::Group(items) if items.iter().all(|v| v == &Value::Bottom))
            && matches!(
                e.kind,
                E::ArrayLiteral(_) | E::ArrayGenerate { .. } | E::AtomicNew(_)
            )
        {
            flow.value = flow.value.invariant();
        }
        if !self.lower.effect_rows.narrowed_reads.is_empty() {
            let source = e.origin.definition();
            if self
                .lower
                .effect_rows
                .narrowed_reads
                .contains(&(source.context, source.span, e.ty))
            {
                flow.value = self.recovered_view(&flow.value, e.ty, e);
            }
        }
        if !matches!(e.kind, E::Cast { .. } | E::IsInstance { .. })
            && matches!(
                flow.value,
                Value::Function(_) | Value::Group(_) | Value::Invariant(_)
            )
        {
            self.view_obligation(e, &flow.value);
        }
        if matches!(flow.value, Value::Instance(..))
            && matches!(self.lower.types[e.ty], hir::Type::Any)
        {
            flow.value = Value::Plain;
        }
        if self.lower.is_nothing_ty(e.ty) {
            flow.fall = Cond::never();
            flow.value = Value::Bottom;
        }
        if matches!(flow.value, Value::Bottom)
            && !flow.fall.is_never()
            && !self.path.is_never()
            && self.mode == Mode::Stable
        {
            // A virtual call can deliver a value even if the inherited
            // implementation had no normal return of its own. A temporary
            // on an unreachable path, however, never delivered a callback.
            flow.value = self.lower.erased_value(e.ty);
        }
        // Discard implementation-only fields when projecting a nominal
        // value. A missing optional and an empty array deliver no function.
        if matches!(
            flow.value,
            Value::Plain | Value::Group(_) | Value::Invariant(_)
        ) {
            let erased = self.lower.erased_value(e.ty);
            if (matches!(erased, Value::Plain) && !matches!(self.lower.types[e.ty], hir::Type::Any))
                || matches!(flow.value, Value::Plain)
            {
                flow.value = erased;
            }
            // A nullary variant (including a qualified Option.None) does
            // not contain a value of any of the enum's type arguments.
            if (matches!(e.kind, E::NoneLiteral)
                || matches!(&e.kind, E::VariantConstruct { args, .. } if args.is_empty()))
                && let Value::Group(fields) = &mut flow.value
            {
                fields.fill(Value::Bottom);
            }
        }
        flow
    }
}
