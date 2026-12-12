//! Calling shape is available before any default expression is prepared.
use super::*;
use crate::FnVarargOmission;

impl Lowerer {
    pub(crate) fn source_parameter_calling(
        &self,
        owner: SourceParameterOwner,
        index: usize,
        value_type: hir::TypeId,
        calling: &FnParamCalling,
    ) -> ValueParameterCalling {
        let key = SourceDefaultKey::new(owner, index);
        let inherited = matches!(owner, SourceParameterOwner::Function(function) if self.function_parameter_has_default(function, index));
        let source = self.default_preparation.argument(key);
        let existing = matches!(source, DefaultArgumentSource::Ready(_));
        match calling {
            FnParamCalling::Required if existing || inherited => {
                ValueParameterCalling::Default(source)
            }
            FnParamCalling::Required => ValueParameterCalling::Required,
            FnParamCalling::Default { .. } => ValueParameterCalling::Default(source),
            FnParamCalling::Vararg {
                element_ty,
                omission,
            } => ValueParameterCalling::Vararg {
                element_type: *element_ty,
                array_type: value_type,
                omission: match omission {
                    FnVarargOmission::Default { .. } => VarargOmission::Default(source),
                    FnVarargOmission::EmptyArray if existing || inherited => {
                        VarargOmission::Default(source)
                    }
                    FnVarargOmission::EmptyArray => VarargOmission::EmptyArray,
                },
            },
        }
    }

    pub(super) fn function_parameter_has_default(
        &self,
        function: hir::FunctionId,
        index: usize,
    ) -> bool {
        let mut pending = vec![function];
        let mut visited = std::collections::HashSet::new();
        while let Some(function) = pending.pop() {
            if !visited.insert(function) {
                continue;
            }
            if self
                .default_preparation
                .ready(SourceDefaultKey::new(
                    SourceParameterOwner::Function(function),
                    index,
                ))
                .is_some()
            {
                return true;
            }
            if self
                .signatures
                .get(&function)
                .and_then(|signature| signature.params.get(index))
                .is_some_and(|parameter| {
                    matches!(
                        parameter.calling,
                        FnParamCalling::Default { .. }
                            | FnParamCalling::Vararg {
                                omission: FnVarargOmission::Default { .. },
                                ..
                            }
                    )
                })
            {
                return true;
            }
            for source in self
                .override_default_sources
                .get(&function)
                .into_iter()
                .flatten()
            {
                match source {
                    DefaultOverrideSource::Local { function, .. } => pending.push(*function),
                    DefaultOverrideSource::Imported { declaration, .. } => {
                        if self
                            .dependencies
                            .as_ref()
                            .and_then(|dependencies| {
                                dependencies.callable_source_interface(*declaration)
                            })
                            .and_then(|source| source.parameters().parameters().get(index))
                            .is_some_and(|parameter| parameter.calling().template().is_some())
                        {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}
