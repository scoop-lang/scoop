use super::{dump_type_param, dump_type_ref, dump_where_clause};
use crate::{EffectItem, EffectRow, EffectSet, EffectSpec, FunctionSignature};

pub(super) fn dump_effect_set(set: &EffectSet) -> String {
    let mut items = set
        .items
        .iter()
        .map(|item| match item {
            EffectItem::Atom(atom) => dump_type_ref(atom),
            EffectItem::Spread(name) => format!("..{name}"),
        })
        .collect::<Vec<_>>();
    if set.open.is_some() {
        items.push("..".into());
    }
    format!("{{{}}}", items.join(", "))
}

fn dump_row(row: &EffectRow) -> String {
    match row {
        EffectRow::Set(set) => dump_effect_set(set),
        EffectRow::Ref(name) => name.to_string(),
        EffectRow::Union { left, right, .. } => {
            format!("({} + {})", dump_row(left), dump_row(right))
        }
        EffectRow::Difference { left, right, .. } => {
            format!("({} - {})", dump_row(left), dump_effect_set(right))
        }
    }
}

pub(super) fn dump_effects(effects: &EffectSpec) -> String {
    let mut text = String::new();
    if let Some(row) = &effects.row {
        text.push_str(&format!(" !{}", dump_row(row)));
    }
    if let Some(set) = &effects.forbids {
        text.push_str(&format!(" forbids {}", dump_effect_set(set)));
    }
    text
}

pub(super) fn dump_function_params(signature: &FunctionSignature) -> String {
    let mut params = signature
        .type_params
        .iter()
        .map(|ty| (ty.span.start, dump_type_param(ty)))
        .chain(
            signature
                .effect_params
                .iter()
                .map(|name| (name.span.start, format!("effect {}", name.text))),
        )
        .collect::<Vec<_>>();
    if params.is_empty() {
        return String::new();
    }
    params.sort_by_key(|(start, _)| *start);
    format!(
        "<{}>",
        params
            .into_iter()
            .map(|(_, name)| name)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

pub(super) fn dump_function_suffix(signature: &FunctionSignature) -> String {
    let mut text = dump_effects(&signature.effects);
    text.push_str(&dump_where_clause(signature.where_clause.as_ref()));
    for (index, constraint) in signature.effect_constraints.iter().enumerate() {
        text.push_str(if signature.where_clause.is_none() && index == 0 {
            " where "
        } else {
            ", "
        });
        text.push_str(&format!(
            "{} !in {}",
            dump_type_ref(&constraint.effect),
            constraint.parameter.text
        ));
    }
    text
}
