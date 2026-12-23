use super::{ConeIdentity, DeclarationAnalysis, ProjectInput, ResponseError, coordinate, failed};
use scoop_hir::{self as hir, SemanticTypeStructure as Shape, SourceNominalId};
use serde_json::{Value, json};

pub(super) fn nominal_id(id: SourceNominalId) -> Value {
    match id {
        SourceNominalId::Concrete(id) => json!({"kind":"type","id":id.to_string()}),
        SourceNominalId::GenericTemplate(id) => json!({"kind":"genericType","id":id.to_string()}),
    }
}

pub(super) fn describe(
    project: &ProjectInput,
    analysis: &mut DeclarationAnalysis,
    s: &hir::SemanticCallableSignature,
) -> Result<Value, ResponseError> {
    use hir::ContextParameterLabel as Label;
    let mut types = Types {
        project,
        analysis: Analysis::Declarations(analysis),
        binders: s.declaration_binders(),
    };
    let parameters = types.parameters(&s.parameters)?;
    let mut contexts = Vec::new();
    for p in &s.context_parameters {
        let label = match &p.label {
            Label::Named(name) => Some(name),
            Label::Unnamed => None,
        };
        contexts.push(json!({"name":label,"type":types.ty(p.ty)?}));
    }
    let release = match &s.release_callability {
        hir::ReleaseCallability::Unavailable => json!({"kind":"unavailable"}),
        hir::ReleaseCallability::NoTransition { requirements } => json!({"kind":"noTransition",
            "requirements": requirements.iter().map(|id| types.index(*id)).collect::<Result<Vec<_>,_>>()?}),
    };
    let generics = types.generics();
    Ok(json!({"name":s.name, "suspend":s.is_suspend,
        "safety": match s.attributes.safety {hir::Safety::Safe=>"safe",hir::Safety::Unsafe=>"unsafe"},
        "releaseCallability":release,"receiver":s.receiver.map(|r|types.ty(r)).transpose()?,
        "contextParameters":contexts,"typeParameters":generics,"parameters":parameters,"result":types.ty(s.result)?}))
}

enum Analysis<'a> {
    Declarations(&'a mut DeclarationAnalysis),
    Imported(&'a mut scoop_hir_lower::ImportedApi),
}

pub(super) struct Types<'a> {
    project: &'a ProjectInput,
    analysis: Analysis<'a>,
    binders: hir::SemanticDeclarationBinders,
}

impl<'a> Types<'a> {
    pub(super) fn imported(
        project: &'a ProjectInput,
        api: &'a mut scoop_hir_lower::ImportedApi,
        binders: hir::SemanticDeclarationBinders,
    ) -> Self {
        Self {
            project,
            analysis: Analysis::Imported(api),
            binders,
        }
    }

    pub(super) fn parameters(
        &mut self,
        input: &[hir::SemanticParameterDescription],
    ) -> Result<Vec<Value>, ResponseError> {
        use hir::SemanticParameterCalling as Call;
        let mut parameters = Vec::new();
        for p in input {
            let mut param = json!({"name":p.name,"type":self.ty(p.value_type.applied)?});
            param["calling"] = match &p.calling {
                Call::Required => json!("required"),
                Call::Default(_) => json!("default"),
                Call::Vararg {
                    element_type,
                    omission,
                } => {
                    param["elementType"] = self.ty(element_type.applied)?;
                    param["omission"] = json!(match omission {
                        hir::SemanticVarargOmission::EmptyArray => "emptyArray",
                        hir::SemanticVarargOmission::Default(_) => "default",
                    });
                    json!("vararg")
                }
            };
            parameters.push(param);
        }
        Ok(parameters)
    }

    fn generics(&self) -> Vec<Value> {
        self.binders.parameters().enumerate().map(|(index,p)|{
            let kind= match p.kind(){
                hir::TypeParamKind::Any=>"any",
                hir::TypeParamKind::Ref=>"ref",
                hir::TypeParamKind::Value=>"value",
            };
            json!({"name":p.name,"index":index,"owner":index<self.binders.owner.len(),"kind":kind})
        }).collect()
    }

    pub(super) fn constraints(&mut self) -> Result<Vec<Value>, ResponseError> {
        let mut params = self.generics();
        for (param, p) in params.iter_mut().zip(self.binders.clone().parameters()) {
            param["upperBounds"] = json!(
                self.list(
                    p.nominal_bounds_in_source_order()
                        .into_iter()
                        .map(|b| b.ty())
                        .collect()
                )?
            );
            param["excludedInterfaces"] =
                json!(self.list(p.excluded_interfaces.iter().map(|b| b.ty).collect())?);
            param["requiresCompanion"] = json!(p.companion.is_some());
        }
        Ok(params)
    }

    fn index(&self, id: hir::TypeParamId) -> Result<usize, ResponseError> {
        self.binders
            .parameters()
            .position(|p| p.id == id)
            .ok_or_else(|| failed("unbound export type parameter"))
    }
    pub(super) fn list(&mut self, ids: Vec<hir::TypeId>) -> Result<Vec<Value>, ResponseError> {
        ids.into_iter().map(|t| self.ty(t)).collect()
    }
    fn function(&mut self, kind: &str, f: hir::FunctionType) -> Result<Value, ResponseError> {
        Ok(
            json!({"kind":kind,"suspend":f.is_suspend,"receiver":f.receiver.map(|r|self.ty(r)).transpose()?,
            "parameters":self.list(f.parameter_types)?,"result":self.ty(f.return_type)?}),
        )
    }
    pub(super) fn ty(&mut self, ty: hir::TypeId) -> Result<Value, ResponseError> {
        let d = match &mut self.analysis {
            Analysis::Declarations(analysis) => {
                analysis.describe_declaration_type(&self.binders, ty)
            }
            Analysis::Imported(analysis) => analysis.describe_declaration_type(&self.binders, ty),
        }
        .map_err(|e| failed(format!("{}: {}", e.code, e.message)))?;
        Ok(match d.structure {
            Shape::Unit => json!({"kind":"unit"}),
            Shape::Any => json!({"kind":"any"}),
            Shape::Nominal(n) => {
                let cone = n.origin.source.cone();
                let category = match n.kind {
                    hir::StaticNominalKind::Class => "class",
                    hir::StaticNominalKind::Struct => "struct",
                    hir::StaticNominalKind::Object => "object",
                    hir::StaticNominalKind::Enum => "enum",
                    hir::StaticNominalKind::Interface => "interface",
                    hir::StaticNominalKind::Intrinsic(_) => "intrinsic",
                };
                json!({"kind":"nominal","declaration":nominal_id(n.declaration),
                    "category":category,"path":n.source_path,"cone":coordinate(self.project,cone)?,
                    "core":cone==ConeIdentity::CORE,"arguments":self.list(n.arguments)?})
            }
            Shape::Tuple(items) => json!({"kind":"tuple","elements":self.list(items)?}),
            Shape::Pointer(ty) => json!({"kind":"pointer","pointee":self.ty(ty)?}),
            Shape::Function(f) => self.function("function", f)?,
            Shape::NativeFunctionPointer(f) => self.function("nativeFunctionPointer", f)?,
            Shape::GcLeafNativeFunctionPointer(f) => {
                self.function("gcLeafNativeFunctionPointer", f)?
            }
            Shape::Parameter(p) => {
                json!({"kind":"parameter","name":p.name,"index":self.index(p.id)?})
            }
            Shape::Companion { host } => {
                json!({"kind":"companion","name":host.name,"index":self.index(host.id)?})
            }
        })
    }
}
