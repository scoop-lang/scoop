//! Link references are typed transport ids until matched to a selected
//! definition. The traversal visits only bodies needed by the entry.
use super::*;

pub(super) struct Selected<'a> {
    pub heap: BTreeMap<TypeRef, &'a HeapLayout>,
    pub functions: BTreeMap<BodyRef, (&'a Definition, &'a FunctionMember)>,
}

pub(super) fn select(objects: &[Members], entry: BodyRef) -> Result<Selected<'_>, Error> {
    let mut providers = BTreeMap::new();
    let mut layouts = BTreeMap::new();
    let mut ordered = objects.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|object| object.cone);
    for object in ordered {
        if object.target != objects[0].target {
            return Err(Error::TargetMismatch);
        }
        for (&id, fields) in &object.interface.heap {
            if let Some(previous) = layouts.insert(id, fields)
                && previous != fields
            {
                return Err(Error::ConflictingHeapType(id));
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
    let mut functions = BTreeMap::new();
    let mut types = Vec::new();
    let mut queue = vec![entry];
    while let Some(id) = queue.pop() {
        if functions.contains_key(&id) {
            continue;
        }
        let provider = providers.get(&id).ok_or(Error::MissingFunction(id))?;
        let definition = &provider.interface.definitions[&id];
        let member = provider.code.0.get(&id).ok_or(Error::MissingFunction(id))?;
        functions.insert(id, (definition, member));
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
                Fragment::Bytes(_) => {}
                Fragment::Cast(owner)
                | Fragment::ClassIndex(owner)
                | Fragment::InterfaceTable(owner)
                | Fragment::Matches { target: owner, .. }
                | Fragment::StructNew(owner)
                | Fragment::StructGet(owner, _)
                | Fragment::StructSet(owner, _) => types.push(owner),
                Fragment::Call(callee) => {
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
    }
    let mut heap = BTreeMap::new();
    while let Some(id) = types.pop() {
        if heap.contains_key(&id) {
            continue;
        }
        let fields = *layouts.get(&id).ok_or(Error::MissingHeapType(id))?;
        heap.insert(id, fields);
        types.extend(fields.base);
        references(&mut types, fields.fields.iter());
    }
    Ok(Selected { heap, functions })
}

fn references<'a>(types: &mut Vec<TypeRef>, uses: impl Iterator<Item = &'a MemberType>) {
    types.extend(uses.filter_map(|ty| match ty {
        MemberType::Ref(reference) => Some(reference.heap),
        _ => None,
    }));
}
