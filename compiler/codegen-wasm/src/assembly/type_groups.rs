//! Emit a recursive group exactly for each mutually dependent set of types.
//! Temporary type numbers are local to the linker. Within each group their
//! order already puts a superclass before any of its subclasses.
use super::*;
use petgraph::{
    algo::kosaraju_scc,
    graph::{DiGraph, NodeIndex},
};

pub(super) fn emit(
    mut definitions: Vec<enc::SubType>,
    section: &mut enc::TypeSection,
    indices: &mut Indices,
    dispatch: &mut dispatch::Dispatch,
) {
    let mut graph = DiGraph::<(), (), usize>::with_capacity(definitions.len(), 0);
    for _ in &definitions {
        graph.add_node(());
    }
    for (i, ty) in definitions.iter_mut().enumerate() {
        map_indices(ty, |target| {
            graph.add_edge(NodeIndex::new(i), NodeIndex::new(target as usize), ());
            target
        });
    }

    // Edges point from users to their dependencies. Kosaraju returns the
    // components in reverse topological order, as required by the encoder.
    let mut groups = kosaraju_scc(&graph);
    let mut order = vec![0u32; definitions.len()];
    let mut next = 0;
    for group in &mut groups {
        group.sort_unstable();
        for id in group {
            order[id.index()] = next;
            next += 1;
        }
    }
    let resolve = |id: u32| order[id as usize];
    for id in indices.heap.values_mut() {
        *id = resolve(*id);
    }
    for columns in indices.columns.values_mut() {
        for (column, _) in columns {
            *column = resolve(*column);
        }
    }
    dispatch.resolve_types(resolve);
    let mut sorted: Vec<_> = definitions.into_iter().enumerate().collect();
    sorted.sort_unstable_by_key(|(i, _)| order[*i]);
    let mut sorted = sorted.into_iter().map(|(_, mut ty)| {
        map_indices(&mut ty, resolve);
        ty
    });
    for group in groups {
        if group.len() == 1 {
            section
                .ty()
                .subtype(&sorted.next().expect("one type per graph vertex"));
        } else {
            section.ty().rec(sorted.by_ref().take(group.len()));
        }
    }
}

fn map_indices(ty: &mut enc::SubType, mut map: impl FnMut(u32) -> u32) {
    for base in &mut ty.supertype_idxs {
        *base = map(*base);
    }
    let composite = &mut ty.composite_type;
    for id in composite
        .descriptor
        .iter_mut()
        .chain(&mut composite.describes)
    {
        *id = map(*id);
    }
    let mut value = |mut ty: ValType| {
        if let ValType::Ref(reference) = &mut ty
            && let enc::HeapType::Concrete(id) | enc::HeapType::Exact(id) = &mut reference.heap_type
        {
            *id = map(*id);
        }
        ty
    };
    let mut field = |field: &mut enc::FieldType| {
        if let enc::StorageType::Val(v) = &mut field.element_type {
            *v = value(*v);
        }
    };
    match &mut composite.inner {
        enc::CompositeInnerType::Struct(s) => s.fields.iter_mut().for_each(field),
        enc::CompositeInnerType::Array(a) => field(&mut a.0),
        enc::CompositeInnerType::Func(f) => {
            let params: Vec<_> = f.params().iter().copied().map(&mut value).collect();
            *f = enc::FuncType::new(params, f.results().iter().copied().map(value));
        }
        enc::CompositeInnerType::Cont(c) => c.0 = map(c.0),
    }
}
