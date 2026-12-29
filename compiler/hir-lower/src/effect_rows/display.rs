//! Documentation and imported hovers describe the published contract. The
//! source signature stays intact, including aliases and the user's row names.
use super::*;
use hir::{
    DocumentationTarget as Target, ImportedCallableSource, SourceAnnotationCallable as Callable,
    SourceAnnotationTarget as Source, SourceContextConstructor as Constructor,
};
use scoop_identity::CallableTemplateOrigin;

impl Lowerer {
    pub(crate) fn documented_effects(&self, target: Target) -> Option<String> {
        let accessor = |implementation| match implementation {
            hir::PropertyAccessorImplementation::StorageBody(id)
            | hir::PropertyAccessorImplementation::Body(id)
            | hir::PropertyAccessorImplementation::AbstractSlot(id) => Some(Node::Function(id)),
            _ => None,
        };
        let node = match target {
            Target::Declaration(Source::Callable(callable)) => match callable {
                Callable::Function(id) => Node::Function(id),
                Callable::Getter(id) => accessor(self.property_getters[id].implementation)?,
                Callable::Setter(id) => accessor(self.property_setters[id].implementation)?,
                Callable::ClassConstructor(id) => Node::Constructor(Constructor::Class(id)),
                Callable::StructConstructor(id) => Node::Constructor(Constructor::Struct(id)),
                Callable::VariantConstructor(_) => return None,
            },
            Target::DerivedFunction(id) => Node::Function(id),
            _ => return None,
        };
        let state = &self.effect_rows;
        let (contract, source, body) = match node {
            Node::Default(_) => return None,
            Node::Function(id) => (
                state.exports.get(&id)?,
                state.declarations.get(&id),
                matches!(self.functions[id].kind, hir::FunctionKind::User(_)),
            ),
            Node::Constructor(id) => (
                state.constructors.exports.get(&id)?,
                state.constructors.declarations.get(&id),
                true,
            ),
        };
        let origin = if source.is_some_and(|d| d.specified.is_some() && !d.open) {
            "Declared"
        } else if body {
            "Inferred"
        } else {
            "Default"
        };
        Some(Contract::import(contract).display(self, origin))
    }

    pub(crate) fn imported_effect_display(
        &mut self,
        signature: &hir::SemanticCallableSignature,
    ) -> Option<String> {
        use hir::DefaultCallableDeclarationV1 as D;
        let hir::SemanticCallable::Imported(callable) = signature.function else {
            return None;
        };
        let identity = match callable {
            D::Function(id) => CallableTemplateOrigin::Function(id),
            D::GenericFunction(id) => CallableTemplateOrigin::GenericFunction(id),
            _ => return None,
        };
        let record = self
            .dependencies
            .as_ref()?
            .callable_declaration(identity)
            .ok()?;
        let contract = record.interface().effect_contract()?.clone();
        let bindings = self
            .query_signature_bindings(signature.owner_parameter_count, &signature.type_parameters);
        let contract = contract
            .try_map(|key| self.imported_signature_type_with_bindings(key, &bindings))
            .ok()?;
        Some(Contract::import(&contract).display(self, "Published"))
    }
}

impl Contract {
    fn display(&self, lower: &Lowerer, origin: &str) -> String {
        fn nested(lines: &mut Vec<String>, lower: &Lowerer, path: &str, value: &Value) {
            match value {
                Value::Function(contract) => {
                    lines.push(format!("{path} !{}", contract.display_row(lower)));
                    callbacks(contract, lower, lines, &format!("{path} "));
                }
                Value::Group(values) | Value::Invariant(values) => {
                    for (index, value) in values.iter().enumerate() {
                        nested(lines, lower, &format!("{path}[{}]", index + 1), value);
                    }
                }
                Value::Instance(base, rows) => {
                    nested(lines, lower, path, base);
                    for (index, row) in rows.iter().enumerate() {
                        lines.push(format!(
                            "{path} instance row {} !{}",
                            index + 1,
                            row.describe(|t| lower.type_name(*t), |v| format!("E{}", v.index + 1))
                        ));
                    }
                }
                Value::Bottom | Value::Plain => {}
            }
        }
        fn callbacks(c: &Contract, lower: &Lowerer, lines: &mut Vec<String>, path: &str) {
            for (index, param) in c.params.iter().enumerate() {
                nested(
                    lines,
                    lower,
                    &format!("{path}argument {}", index + 1),
                    param,
                );
            }
            nested(lines, lower, &format!("{path}result"), &c.result);
        }
        let mut lines = vec![format!("{origin} call !{}", self.display_row(lower))];
        callbacks(self, lower, &mut lines, "");
        for (var, bound) in &self.bounds {
            if *bound != Fixed::all() {
                lines.push(format!(
                    "E{} ⊆ {}",
                    var.index + 1,
                    lower.describe_effects(bound)
                ));
            }
        }
        lines.join(" · ")
    }

    fn display_row(&self, lower: &Lowerer) -> String {
        self.row
            .describe(|ty| lower.type_name(*ty), |v| format!("E{}", v.index + 1))
    }
}
