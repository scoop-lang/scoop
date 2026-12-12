use super::*;

pub(in crate::globals) struct ResolvedConstFloatIntrinsic {
    pub(in crate::globals) callable: hir::SemanticCallable,
    pub(in crate::globals) kind: hir::FloatIntrinsicKind,
    pub(in crate::globals) parameters: Vec<String>,
}

impl Lowerer {
    pub(in crate::globals) fn resolve_const_float_intrinsic(
        &self,
        source: hir::TypeId,
        source_name: &str,
    ) -> Option<ResolvedConstFloatIntrinsic> {
        let owner = if let Some(kind) = self.float_kind(source) {
            hir::IntrinsicTypeKind::Float(kind)
        } else if let hir::Type::Integer(kind) = self.types[source] {
            hir::IntrinsicTypeKind::Integer(kind)
        } else {
            return None;
        };
        for kind in hir::float_intrinsic_kinds()
            .into_iter()
            .filter(|kind| kind.owner() == owner)
        {
            let key = hir::IntrinsicFunctionKind::Float(kind);
            if let Some(&(function, _)) = self.intrinsic_functions.get(&key) {
                if self.source_function_name(function) != source_name {
                    continue;
                }
                return Some(ResolvedConstFloatIntrinsic {
                    callable: hir::SemanticCallable::Current(function),
                    kind,
                    parameters: self.signatures[&function]
                        .params
                        .iter()
                        .map(|param| param.name.text.clone())
                        .collect(),
                });
            }
            if let Some(callable) = self.dependencies.as_ref().and_then(|dependencies| {
                dependencies.intrinsic_callable(key, scoop_identity::GcEffect::NoGc)
            }) && callable.name().as_str() == source_name
            {
                return Some(ResolvedConstFloatIntrinsic {
                    callable: super::imported_const_intrinsic_callable(callable),
                    kind,
                    parameters: callable
                        .source()
                        .parameters()
                        .parameters()
                        .iter()
                        .map(|param| param.name().as_str().to_owned())
                        .collect(),
                });
            }
        }
        None
    }

    pub(in crate::globals) fn numeric_const_result_type(
        &mut self,
        value: &hir::ConstPropertyValue,
    ) -> Option<hir::TypeId> {
        Some(match value {
            hir::ConstPropertyValue::Float(value) => self.core_float_type(value.kind()).ok()?,
            hir::ConstPropertyValue::Integer(value) => self.integer_type(value.kind()),
            hir::ConstPropertyValue::Boolean(_) => self.boolean,
            _ => {
                unreachable!("numeric operations have numeric or Boolean results")
            }
        })
    }
}
