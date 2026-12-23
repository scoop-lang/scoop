use super::*;
use hir::{ContextParameterLabel as Label, SemanticDeclarationBinders as Binders};
use scoop_identity::CallableTemplateOrigin as Callable;

impl View<'_> {
    pub(super) fn method(
        &mut self,
        owner: &Binders,
        m: &hir::SemanticMethodDescription,
    ) -> Result<Value, ResponseError> {
        let (kind, id) = match m.identity {
            Callable::Function(id) => ("function", id.to_string()),
            Callable::GenericFunction(id) => ("genericFunction", id.to_string()),
            _ => return Err(failed("invalid method identity")),
        };
        let mut applied = owner.clone();
        applied.callable = m
            .type_parameters
            .iter()
            .map(|p| p.applied.clone())
            .collect();
        let requirements = self
            .inspector()
            .api
            .release_requirements(m)
            .map_err(|e| failed(e.message))?;
        let mut types = self.types(&applied);
        let mut contexts = Vec::new();
        for p in &m.context_parameters {
            let name = match &p.label {
                Label::Named(name) => Some(name),
                Label::Unnamed => None,
            };
            contexts.push(json!({"name":name,"type":types.ty(p.value_type.applied)?}));
        }
        let receiver = types.ty(m.receiver.applied)?;
        let release = match requirements {
            None => json!({"kind":"unavailable"}),
            Some(ids) => json!({"kind":"noTransition","requiredTypes":types.list(ids)?}),
        };
        let mut value = json!({"kind":kind,"id":id,"name":m.name,"suspend":m.is_suspend,"receiver":receiver,
            "modality":match m.modality{hir::CallableModalityV1::Open=>"open",hir::CallableModalityV1::Abstract=>"abstract",
                hir::CallableModalityV1::InterfaceDefault=>"interfaceDefault",hir::CallableModalityV1::Final=>"final"},
            "safety":match m.attributes.safety{hir::Safety::Safe=>"safe",hir::Safety::Unsafe=>"unsafe"},
            "contextParameters":contexts,"typeParameters":types.constraints()?,"releaseCallability":release,
            "parameters":types.parameters(&m.parameters)?,"result":types.ty(m.result.applied)?});
        self.metadata(&mut value, m.annotations, &m.origin)?;
        self.parameter_metadata(&mut value, &m.parameters)?;
        Ok(value)
    }

    pub(super) fn constructor(
        &mut self,
        binders: &Binders,
        c: &hir::SemanticConstructorDescription,
    ) -> Result<Value, ResponseError> {
        let (kind, id) = match c.identity {
            Callable::Constructor(id) => ("constructor", id.to_string()),
            Callable::VariantConstructor(id) => ("variantConstructor", id.to_string()),
            _ => return Err(failed("invalid constructor identity")),
        };
        let mut types = self.types(binders);
        let mut v = json!({"kind":kind,"id":id,"style":match c.kind{
            hir::SemanticConstructorKind::Primary=>"primary",hir::SemanticConstructorKind::Secondary=>"secondary",
            hir::SemanticConstructorKind::Variant(_)=>"variant"},
            "parameters":types.parameters(&c.parameters)?,"result":types.ty(c.result.applied)?});
        self.metadata(&mut v, c.annotations, &c.origin)?;
        self.parameter_metadata(&mut v, &c.parameters)?;
        Ok(v)
    }

    fn parameter_metadata(
        &self,
        value: &mut Value,
        parameters: &[hir::SemanticParameterDescription],
    ) -> Result<(), ResponseError> {
        for (i, p) in parameters.iter().enumerate() {
            self.metadata(&mut value["parameters"][i], p.annotations, &p.origin)?;
        }
        Ok(())
    }

    pub(super) fn field(
        &mut self,
        binders: &Binders,
        f: &hir::SemanticFieldDescription,
    ) -> Result<Value, ResponseError> {
        let (kind, id) = match f.identity {
            hir::StaticFieldIdentity::Field(id) => ("field", id.to_string()),
            hir::StaticFieldIdentity::VariantField(id) => ("variantField", id.to_string()),
        };
        let mut v = json!({"kind":kind,"id":id,"name":f.name,"type":self.types(binders).ty(f.value_type.applied)?});
        self.metadata(&mut v, f.annotations, &f.origin)?;
        Ok(v)
    }
}
