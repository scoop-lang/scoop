//! Link references are typed transport ids until matched to a selected
//! definition. The traversal visits only bodies needed by the entry.
use super::*;
use dispatch::Dispatch;
use lir::link_selection::{provider_order, reachable};
use std::borrow::Cow;

/// Boxes and shared specializations can contribute different interface
/// views in each Cone. Unify views without weakening physical layout or
/// allowing conflicting implementations of a single view.
pub(super) fn layouts(
    objects: &[Members],
) -> Result<BTreeMap<TypeRef, Cow<'_, HeapLayout>>, Error> {
    let mut all: BTreeMap<TypeRef, Cow<'_, HeapLayout>> = BTreeMap::new();
    for object in objects {
        for (&id, layout) in &object.interface.heap {
            let Some(previous) = all.get_mut(&id) else {
                all.insert(id, Cow::Borrowed(layout));
                continue;
            };
            if previous.base != layout.base
                || previous.fields != layout.fields
                || previous.columns != layout.columns
            {
                return Err(Error::ConflictingHeapType(id));
            }
            // A generated specialization may have a qualified display name
            // only in its defining Cone. Names are not part of the ABI.
            if layout.diagnostic_name.is_some()
                && (previous.diagnostic_name.is_none()
                    || layout.diagnostic_name < previous.diagnostic_name)
            {
                previous
                    .to_mut()
                    .diagnostic_name
                    .clone_from(&layout.diagnostic_name);
            }
            for (&view, methods) in &layout.dispatch {
                if let Some(old) = previous.dispatch.get(&view) {
                    if old != methods {
                        return Err(Error::ConflictingHeapType(id));
                    }
                } else {
                    previous.to_mut().dispatch.insert(view, methods.clone());
                }
            }
        }
    }
    Ok(all)
}

pub(super) struct Selected<'a> {
    pub globals: BTreeMap<StaticRef, (&'a StaticLayout, &'a StaticImage)>,
    pub pointers: Option<std::collections::BTreeSet<BodyRef>>,
    pub scratch: bool,
    pub callbacks: bool,
    pub dispatch: Dispatch,
    pub tag: Option<TypeRef>,
    pub task: Option<TypeRef>,
    pub keys: std::collections::BTreeSet<TypeRef>,
    pub host: std::collections::BTreeSet<HostImport>,
    pub c: BTreeMap<CRef, (String, &'a CallAbi<TypeRef>)>,
    pub constants: BTreeMap<ConstantRef, &'a Constant>,
    pub heap: BTreeMap<TypeRef, &'a HeapLayout>,
    pub functions: BTreeMap<BodyRef, (&'a Definition, &'a FunctionMember)>,
}

pub(super) fn select<'a>(
    objects: &'a [Members],
    heap: &'a BTreeMap<TypeRef, Cow<'a, HeapLayout>>,
    roots: Vec<BodyRef>,
) -> Result<Selected<'a>, Error> {
    let mut providers = BTreeMap::new();
    let layouts = heap
        .iter()
        .map(|(&id, l)| (id, l.as_ref()))
        .collect::<BTreeMap<_, _>>();
    let mut globals = BTreeMap::new();
    let mut all_globals = BTreeMap::new();
    let mut pending = vec![];
    let mut all_constants = BTreeMap::new();
    let mut constants = BTreeMap::new();
    for object in provider_order(objects, |object| object.cone) {
        if object.target != objects[0].target {
            return Err(Error::TargetMismatch);
        }
        for (&id, layout) in &object.interface.globals {
            let image = object
                .code
                .globals
                .get(&id)
                .ok_or(Error::InvalidGlobal(id))?;
            if let Some(old) = all_globals.insert(id, (layout, image))
                && (layout.linkage == Linkage::Strong || old != (layout, image))
            {
                return Err(Error::InvalidGlobal(id));
            }
        }
        for (&id, value) in &object.code.constants {
            if let Some(previous) = all_constants.insert(id, value)
                && previous != value
            {
                return Err(Error::ConflictingConstant(id));
            }
        }
        for (&id, definition) in &object.interface.definitions {
            match providers.entry(id) {
                std::collections::btree_map::Entry::Vacant(v) => {
                    v.insert(object);
                }
                std::collections::btree_map::Entry::Occupied(previous) => {
                    let old = &previous.get().interface.definitions[&id];
                    if old.linkage == Linkage::Strong || old.linkage != definition.linkage {
                        return Err(Error::DuplicateFunction(id));
                    }
                    if old.callable != definition.callable {
                        return Err(Error::ConflictingSignature(id));
                    }
                }
            }
        }
    }
    let mut pointers = None;
    let mut scratch = false;
    let mut callbacks = false;
    let mut dispatch = Dispatch::default();
    let mut tag = None;
    let mut task = None;
    let mut keys = std::collections::BTreeSet::new();
    let mut host = std::collections::BTreeSet::new();
    let mut c = BTreeMap::new();
    let symbols: BTreeMap<CRef, _> = objects
        .iter()
        .flat_map(|m| m.native_externals.contracts())
        .map(|contract| {
            (
                contract.symbol_id().into(),
                contract.symbol_key().native_link_symbol().as_bytes(),
            )
        })
        .collect();
    let mut types = Vec::new();
    let functions = reachable(roots, |id, queue| {
        let provider = providers.get(&id).ok_or(Error::MissingFunction(id))?;
        let definition = &provider.interface.definitions[&id];
        let member = provider
            .code
            .functions
            .get(&id)
            .ok_or(Error::MissingFunction(id))?;
        let abi = &definition.callable.abi;
        references(
            &mut types,
            abi.parameters
                .iter()
                .chain([&abi.result])
                .flat_map(|v| &v.components)
                .chain(&member.locals),
        );
        for part in &member.code {
            match *part {
                Fragment::Callback(_) => {
                    callbacks = true;
                    scratch = true;
                }
                Fragment::ReserveLinear | Fragment::ReleaseLinear => scratch = true,
                Fragment::Bytes(_)
                | Fragment::StackLoad
                | Fragment::StackStore
                | Fragment::StackAddress => {}
                Fragment::ContextKey(key) => {
                    keys.insert(key);
                }
                Fragment::TaskLoad(ty) | Fragment::TaskStore(ty) => {
                    if task.replace(ty).is_some_and(|old| old != ty) {
                        return Err(Error::ConflictingHeapType(ty));
                    }
                    types.push(ty);
                }
                Fragment::C(symbol) => {
                    let name = symbols
                        .get(&symbol)
                        .ok_or(Error::InvalidSignature("unknown C symbol"))?;
                    let abi = provider
                        .code
                        .c_signatures
                        .get(&symbol)
                        .ok_or(Error::InvalidSignature("missing C signature"))?;
                    let name = std::str::from_utf8(name)
                        .map_err(|_| Error::InvalidSignature("invalid C symbol"))?;
                    if let Some((_, previous)) = c.insert(symbol, (name.to_owned(), abi))
                        && previous != abi
                    {
                        return Err(Error::InvalidBody(format!(
                            "conflicting C signatures for {name}"
                        )));
                    }
                }
                Fragment::Host(import) => {
                    host.insert(import);
                }
                Fragment::PrintTrace { owner, .. } => {
                    types.push(owner);
                    host.insert(HostImport::Write);
                }
                Fragment::StaticAddress(id)
                | Fragment::StaticGet(id)
                | Fragment::StaticSet(id)
                | Fragment::Enter(id)
                | Fragment::Finish(id, _)
                | Fragment::Cycle(id) => {
                    if let std::collections::btree_map::Entry::Vacant(entry) = globals.entry(id) {
                        let &(layout, image) =
                            all_globals.get(&id).ok_or(Error::InvalidGlobal(id))?;
                        if let StaticStorage::Globals(fields) = &layout.storage {
                            references(&mut types, fields.iter());
                        }
                        if let StaticImage::Globals { values, .. } = image {
                            pending.extend(values.iter().filter_map(|v| {
                                if let StaticValue::Constant(id) = v {
                                    Some(*id)
                                } else {
                                    None
                                }
                            }));
                        }
                        entry.insert((layout, image));
                    }
                }
                Fragment::Constant(symbol) => pending.push(symbol),
                Fragment::Throw(ty) | Fragment::Catch(ty) => {
                    if tag.replace(ty).is_some_and(|old| old != ty) {
                        return Err(Error::ConflictingHeapType(ty));
                    }
                    types.push(ty);
                }
                Fragment::StructNew(owner) | Fragment::ArrayNew(owner, _) => {
                    types.push(owner);
                    dispatch.allocate(owner, &layouts, queue)?;
                }
                Fragment::InterfaceTable(owner) => {
                    types.push(owner);
                    dispatch.interface(owner);
                }
                Fragment::Dispatch {
                    view,
                    slot,
                    ref signature,
                } => {
                    types.push(view.owner());
                    references(
                        &mut types,
                        signature
                            .parameters
                            .iter()
                            .chain([&signature.result])
                            .flat_map(|v| &v.components),
                    );
                    dispatch.request(view, slot, signature, &layouts, queue)?;
                }
                Fragment::LiteralCopy(owner, _)
                | Fragment::ArrayRead(owner, _)
                | Fragment::ArrayWrite(owner, _)
                | Fragment::ArrayCopy(owner, _)
                | Fragment::Column(owner, _)
                | Fragment::CastNullable(owner)
                | Fragment::Cast(owner)
                | Fragment::ClassIndex(owner)
                | Fragment::Matches { target: owner, .. }
                | Fragment::StructGet(owner, _)
                | Fragment::StructSet(owner, _) => types.push(owner),
                Fragment::Indirect(ref abi) => {
                    pointers.get_or_insert_with(std::collections::BTreeSet::new);
                    references(
                        &mut types,
                        abi.parameters
                            .iter()
                            .chain([&abi.result])
                            .flat_map(|v| &v.components),
                    );
                }
                Fragment::FunctionAddress(callee) | Fragment::Call(callee) => {
                    if matches!(part, Fragment::FunctionAddress(_)) {
                        pointers
                            .get_or_insert_with(std::collections::BTreeSet::new)
                            .insert(callee);
                    }
                    let expected = provider
                        .interface
                        .definitions
                        .get(&callee)
                        .map(|d| &d.callable)
                        .or_else(|| provider.interface.imports.get(&callee))
                        .ok_or(Error::MissingFunction(callee))?;
                    let destination = providers
                        .get(&callee)
                        .ok_or(Error::MissingFunction(callee))?;
                    if &destination.interface.definitions[&callee].callable != expected {
                        return Err(Error::ConflictingSignature(callee));
                    }
                    queue.push(callee);
                }
            }
        }
        while let Some(id) = pending.pop() {
            if constants.contains_key(&id) {
                continue;
            }
            let &constant = all_constants.get(&id).ok_or(Error::MissingConstant(id))?;
            constants.insert(id, constant);
            types.push(constant.owner);
            dispatch.allocate(constant.owner, &layouts, queue)?;
            if let ConstantData::Files(files) = &constant.data {
                for &(path, bytes) in files {
                    pending.extend([path, bytes]);
                }
            }
        }
        Ok((definition, member))
    })?;
    let heap = reachable(types, |id, types| {
        let fields = *layouts.get(&id).ok_or(Error::MissingHeapType(id))?;
        types.extend(fields.base);
        references(
            types,
            fields
                .fields
                .iter()
                .chain(fields.columns.iter().flatten().filter_map(|col| match col {
                    Column::Value(ty) => Some(ty),
                    _ => None,
                })),
        );
        Ok::<_, Error>(fields)
    })?;
    dispatch.resolve_receivers(&functions)?;
    Ok(Selected {
        pointers,
        scratch,
        callbacks,
        globals,
        heap,
        functions,
        dispatch,
        task,
        keys,
        tag,
        host,
        c,
        constants,
    })
}

fn references<'a>(types: &mut Vec<TypeRef>, uses: impl Iterator<Item = &'a MemberType>) {
    types.extend(uses.filter_map(|ty| match ty {
        MemberType::Ref(reference) => Some(reference.heap),
        _ => None,
    }));
}
