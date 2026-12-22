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
    use hir::{ContextParameterLabel as Label, SemanticParameterCalling as Call};
    let mut types = Types {
        project,
        analysis,
        binders: s.declaration_binders(),
    };
    let mut parameters = Vec::new();
    for p in &s.parameters {
        let mut param = json!({"name":p.name,"type":types.ty(p.value_type.declaration)?});
        param["calling"] = match &p.calling {
            Call::Required => json!("required"),
            Call::Default(_) => json!("default"),
            Call::Vararg {
                element_type,
                omission,
            } => {
                param["elementType"] = types.ty(element_type.declaration)?;
                param["omission"] = json!(match omission {
                    hir::SemanticVarargOmission::EmptyArray => "emptyArray",
                    hir::SemanticVarargOmission::Default(_) => "default",
                });
                json!("vararg")
            }
        };
        parameters.push(param);
    }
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
    let generics=types.binders.parameters().enumerate().map(|(index,p)|json!({
        "name":p.name,"index":index,"owner":index<s.owner_parameter_count,
        "kind":match p.kind(){hir::TypeParamKind::Any=>"any",hir::TypeParamKind::Ref=>"ref",hir::TypeParamKind::Value=>"value"},
    })).collect::<Vec<_>>();
    Ok(json!({"name":s.name, "suspend":s.is_suspend,
        "safety": match s.attributes.safety {hir::Safety::Safe=>"safe",hir::Safety::Unsafe=>"unsafe"},
        "releaseCallability":release,"receiver":s.receiver.map(|r|types.ty(r)).transpose()?,
        "contextParameters":contexts,"typeParameters":generics,"parameters":parameters,"result":types.ty(s.result)?}))
}

struct Types<'a> {
    project: &'a ProjectInput,
    analysis: &'a mut DeclarationAnalysis,
    binders: hir::SemanticDeclarationBinders,
}

impl Types<'_> {
    fn index(&self, id: hir::TypeParamId) -> Result<usize, ResponseError> {
        self.binders
            .parameters()
            .position(|p| p.id == id)
            .ok_or_else(|| failed("unbound export type parameter"))
    }
    fn list(&mut self, ids: Vec<hir::TypeId>) -> Result<Vec<Value>, ResponseError> {
        ids.into_iter().map(|t| self.ty(t)).collect()
    }
    fn function(&mut self, kind: &str, f: hir::FunctionType) -> Result<Value, ResponseError> {
        Ok(
            json!({"kind":kind,"suspend":f.is_suspend,"receiver":f.receiver.map(|r|self.ty(r)).transpose()?,
            "parameters":self.list(f.parameter_types)?,"result":self.ty(f.return_type)?}),
        )
    }
    fn ty(&mut self, ty: hir::TypeId) -> Result<Value, ResponseError> {
        let d = self
            .analysis
            .describe_declaration_type(&self.binders, ty)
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
