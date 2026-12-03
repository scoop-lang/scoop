//! Determine the physical captures from each concrete invoke before profile-dependent changes.

use super::*;
use std::collections::{BTreeMap, BTreeSet};
mod paths;
use paths::Path;
type Key = (mir::ClosureClassId, u32);

struct Projection {
    paths: Vec<Path>,
    ty: mir::Type,
}

impl Lowerer {
    pub(crate) fn project_closure_snapshots(
        &mut self,
        imported: &mut crate::imported_bodies::ImportedBodies,
    ) {
        let structs = &self.structs.defs;
        let mut plans = BTreeMap::new();
        for environment in &self.closure_environments {
            if environment.identity().role()
                == scoop_identity::ClosureEnvironmentRole::CallableReference
            {
                continue;
            }
            let class = environment.class();
            let def = &self.closure_classes[class];
            if !def
                .captures
                .iter()
                .any(|c| paths::fields(&c.ty, structs).is_some())
            {
                continue;
            }
            let invoke = &self.functions[self.closure_invokes[def.invoke].function];
            // An enclosing projection consumes exactly one occurrence of its
            // receiver. Remaining reads require that entire subtree.
            let mut uses = BTreeMap::<(u32, Path), (usize, usize)>::new();
            for (_, block) in invoke.body.blocks.iter() {
                mir::visit_block_exprs(block, &mut |e| {
                    if let Some(((cc, index), mut path, _)) = paths::source(e, structs)
                        && cc == class
                    {
                        uses.entry((index, path.clone())).or_default().0 += 1;
                        if path.pop().is_some() {
                            uses.entry((index, path)).or_default().1 += 1;
                        }
                    }
                });
            }
            for (index, field) in def.captures.iter().enumerate() {
                let Some(all) = paths::fields(&field.ty, structs) else {
                    continue;
                };
                let mut needed: BTreeSet<_> = uses
                    .iter()
                    .filter(|((n, _), (reads, parents))| *n == index as u32 && reads > parents)
                    .map(|((_, path), _)| path.clone())
                    .collect();
                if needed.contains(&Vec::new()) {
                    continue;
                }
                paths::retention(
                    &field.ty,
                    structs,
                    &self.enums.defs,
                    &mut Vec::new(),
                    &mut needed,
                );
                // Retain the whole source if all top-level fields are observed.
                if (0..all.len()).all(|i| needed.contains(&vec![i as u32])) {
                    continue;
                }
                let mut paths: Vec<Path> = Vec::new();
                for path in needed {
                    if !paths.last().is_some_and(|parent| path.starts_with(parent)) {
                        paths.push(path);
                    }
                }
                let types: Vec<_> = paths
                    .iter()
                    .map(|path| paths::field_type(&field.ty, path, structs).clone())
                    .collect();
                let ty = match types.as_slice() {
                    [] => mir::Type::Unit,
                    [ty] => ty.clone(),
                    _ => self.source_exact_types.capture_tuple(types),
                };
                plans.insert((class, index as u32), Projection { paths, ty });
            }
        }
        if plans.is_empty() {
            return;
        }
        for (&(class, index), p) in &plans {
            self.closure_classes[class].captures[index as usize].ty = p.ty.clone();
        }
        for function in self
            .functions
            .iter_mut()
            .map(|(_, f)| f)
            .chain(imported.functions.values_mut())
        {
            for (_, block) in function.body.blocks.iter_mut() {
                mir::visit_block_exprs_mut(block, &mut |expr| {
                    if let mir::ExprKind::ClosureAlloc { class, captures } = &mut expr.kind {
                        for init in captures {
                            let Some(p) = plans.get(&(*class, init.field())) else {
                                continue;
                            };
                            let source = init.value().clone();
                            let mut fields = p
                                .paths
                                .iter()
                                .map(|path| paths::project(source.clone(), path, structs));
                            *init.value_mut() = match p.paths.len() {
                                0 => mir::Expr::new(mir::Type::Unit, mir::ExprKind::UnitLiteral),
                                1 => fields.next().unwrap(),
                                _ => mir::Expr::new(
                                    p.ty.clone(),
                                    mir::ExprKind::TupleLiteral(fields.collect()),
                                ),
                            };
                        }
                        return;
                    }
                    let Some((key, path, base)) = paths::source(expr, structs) else {
                        return;
                    };
                    let Some(p) = plans.get(&key) else {
                        return;
                    };
                    // Preorder traversal also visits the physical read inserted
                    // below. It already has the projected type.
                    if base.ty == p.ty {
                        return;
                    }
                    let Some((index, prefix)) = p
                        .paths
                        .iter()
                        .enumerate()
                        .find(|(_, prefix)| path.starts_with(prefix))
                    else {
                        return;
                    };
                    let mut base = base.clone();
                    base.ty = p.ty.clone();
                    if p.paths.len() > 1 {
                        base = paths::project(base, &[index as u32], structs);
                    }
                    *expr = paths::project(base, &path[prefix.len()..], structs);
                });
            }
        }
    }
}
