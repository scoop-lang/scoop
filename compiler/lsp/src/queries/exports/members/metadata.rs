use super::*;
use hir::{CanonicalAnnotationValueV1 as Annotation, CanonicalConstValueV1 as Scalar};

pub(super) fn integer(kind: hir::IntegerKind, bits: u64) -> String {
    // Decimal strings retain the full signed/unsigned range in JS clients.
    match kind.signedness() {
        hir::IntegerSignedness::Unsigned => bits.to_string(),
        hir::IntegerSignedness::Signed => {
            let shift = 64 - kind.width().bits();
            (((bits << shift) as i64) >> shift).to_string()
        }
    }
}

impl View<'_> {
    pub(super) fn accessor(
        &self,
        accessor: &hir::SemanticAccessorDescription,
    ) -> Result<Value, ResponseError> {
        let mut value = json!({"kind":"accessor","id":accessor.identity.to_string()});
        self.metadata(&mut value, accessor.annotations, &accessor.origin)?;
        Ok(value)
    }

    pub(in crate::queries::exports) fn metadata(
        &self,
        value: &mut Value,
        target: Target,
        origin: &hir::SemanticSourceLocation,
    ) -> Result<(), ResponseError> {
        let Target::Imported(target) = target else {
            return Err(failed("expected imported declaration"));
        };
        let inspector = self.members.as_ref().expect("members query");
        let cone = origin.source.cone();
        value["declaringCone"] = json!(coordinate(self.project, cone)?);
        value["location"] = json!(convert::definition_location(
            self.snapshot,
            self.project,
            origin,
            self.settings
        )?);
        let documentation = inspector
            .docs
            .get(&cone)
            .and_then(|doc| doc.get(hir::DocumentationSymbol::Imported(target)))
            .map(|content| scoop_doc::hover_markdown(content, |_| None));
        value["documentation"] = json!(documentation);
        value["annotations"] = Value::Array(
            inspector
                .api
                .catalog()
                .annotations(target)
                .iter()
                .map(|a| self.annotation(a.annotation, &a.arguments))
                .collect::<Result<_, _>>()?,
        );
        Ok(())
    }

    fn annotation(
        &self,
        id: scoop_identity::PersistentAnnotationId,
        values: &[Annotation],
    ) -> Result<Value, ResponseError> {
        let catalog = self.members.as_ref().expect("members query").api.catalog();
        let declaration = catalog
            .annotation_declaration(id)
            .ok_or_else(|| failed("missing annotation declaration"))?;
        let scoop_identity::DeclarationName::Named(name) = declaration.source.name() else {
            return Err(failed("unnamed annotation"));
        };
        let mut arguments = Vec::new();
        for (p, value) in declaration.declaration.parameters.iter().zip(values) {
            arguments.push(json!({"name":p.name.as_str(),"value":self.annotation_value(value)?}));
        }
        Ok(
            json!({"kind":"annotation","id":id.to_string(),"declaringCone":coordinate(self.project,declaration.source.origin())?,
            "package":package_name(declaration.source.package()),"name":name.as_str(),"arguments":arguments}),
        )
    }

    fn annotation_value(&self, value: &Annotation) -> Result<Value, ResponseError> {
        Ok(match value {
            Annotation::Scalar(v) => match v {
                Scalar::String(value) => json!({"kind":"string","value":value}),
                Scalar::Boolean(value) => json!({"kind":"boolean","value":value.value()}),
                Scalar::Char(value) => json!({"kind":"char","value":char::from(*value)}),
                Scalar::Integer(value) => {
                    json!({"kind":"integer","type":value.kind().canonical_name(),"value":integer(value.kind(),value.raw_bits())})
                }
                Scalar::Float(value) => {
                    json!({"kind":"float","type":value.kind().canonical_name(),"bits":value.raw_bits().to_string()})
                }
            },
            Annotation::Array { elements, .. } => {
                json!({"kind":"array","elements":elements.iter().map(|e|self.annotation_value(&e.value)).collect::<Result<Vec<_>,_>>()?})
            }
            Annotation::IntegralEnum { variant, value, .. } => {
                json!({"kind":"enumVariant","id":variant.to_string(),"value":integer(value.kind(),value.raw_bits())})
            }
            Annotation::Annotation {
                annotation,
                arguments,
            } => self.annotation(*annotation, arguments)?,
        })
    }
}
