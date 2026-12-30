//! Effect checking ends here. The public HIR keeps the source contracts for
//! separate compilation, but no row variables enter the executable IR.
use crate::Lowerer;
use scoop_ast as ast;
use scoop_hir::{self as hir, FunctionId, TypeId, effect_rows as wire};
use scoop_source::{DiagnosticCode, Span};
use std::collections::{BTreeMap, HashMap, HashSet};

mod algebra;
mod binding_access;
mod calls;
mod constructors;
mod declarations;
mod default_captures;
mod display;
mod evidence;
mod expressions;
mod facts;
mod flow;
mod generic_values;
mod instances;
mod properties;
mod requirements;
mod solve;
mod supertypes;
mod type_aliases;
mod values;
mod variants;
pub(crate) use solve::check_entry;
mod exceptions;
mod failures;
use algebra::Mode;
use exceptions::Trap;
use flow::{Flow, Walk};

type Fixed = algebra::Fixed<TypeId>;
type Row = algebra::Row<TypeId, Var>;
type Cond = algebra::Condition<TypeId, Var>;
type Substitution = BTreeMap<Var, Row>;
type Contracts = HashMap<Node, Contract>;
// Immutable storage and captured bindings both transfer a single value
// between bodies. A read depends on the body that produced that value.
type Environment = HashMap<ValueSource, Value>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ValueSource {
    Local(hir::BindingId),
    Property(hir::PropertyId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Node {
    Function(FunctionId),
    Constructor(hir::SourceContextConstructor),
    Default(default_captures::Default),
}

struct Analysis {
    contract: Contract,
    values: Environment,
    dependencies: HashSet<Node>,
    captures: HashSet<ValueSource>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Var {
    // Imported binders only live during the instantiation of a call.
    owner: Option<FunctionId>,
    index: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Bottom,
    Plain,
    Function(Box<Contract>),
    Instance(Box<Value>, Vec<Row>),
    Group(Vec<Value>),
    Invariant(Vec<Value>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Contract {
    receiver_rows: u32,
    binding_access: Vec<wire::BindingAccess>,
    params: Vec<Value>,
    result: Value,
    row: Row,
    normal: Cond,
    bounds: BTreeMap<Var, Fixed>,
}

#[derive(Clone)]
struct Declaration {
    params: Vec<Value>,
    result: Option<Value>,
    bounds: BTreeMap<Var, Fixed>,
    names: HashMap<String, Var>,
    specified: Option<Row>,
    open: bool,
    forbidden: Fixed,
    span: Span,
}

#[derive(Clone, Default)]
pub(crate) struct State {
    evidence: evidence::Evidence,
    proofs: HashMap<FunctionId, std::rc::Rc<facts::Proofs>>,
    pub(crate) entry_notes: HashMap<FunctionId, Vec<ast::DiagnosticNote>>,
    pub(crate) default_failures: Fixed,
    pub(crate) exports: HashMap<FunctionId, wire::Contract<TypeId>>,
    pub(crate) supertype_effects: HashMap<(hir::SourceNominalId, TypeId), wire::Value<TypeId>>,
    pub(crate) native_storage_contracts: HashMap<hir::GlobalId, wire::Contract<TypeId>>,
    declarations: HashMap<FunctionId, Declaration>,
    literal_inputs: HashMap<FunctionId, Vec<usize>>,
    literal_temporaries: HashMap<hir::BindingId, FunctionId>,
    aliases: declarations::Aliases,
    type_aliases: HashMap<(usize, Span), type_aliases::Application>,
    pub(crate) code_pointers: HashSet<(usize, Span)>,
    pub(crate) constructors: constructors::Constructors,
    storage: properties::Storage,
    instances: instances::Instances,
    upper_values: generic_values::UpperValues,
    requirements: requirements::Requirements,
    locals: HashMap<hir::BindingId, Value>,
    views: HashMap<(hir::SourceContextId, Span), Value>,
    narrowed_reads: HashSet<(hir::SourceContextId, Span, TypeId)>,
    companion_arguments: HashMap<(hir::SourceContextId, Span), Value>,
    type_arguments: HashMap<(hir::SourceContextId, Span), Value>,
    traps: HashMap<Trap, Fixed>,
    imported: HashMap<hir::ImportedDependencyCallableUseId, Contract>,
    templates: HashMap<hir::ImportedGenericCallableTemplateId, Contract>,
    overrides: Vec<(FunctionId, FunctionId)>,
}

impl Lowerer {
    fn effect_label(&self, key: TypeId) -> Fixed {
        match (self.is_payload_effect(key), self.type_contains_param(key)) {
            (true, true) => Fixed::symbolic_binding(key),
            (true, false) => Fixed::binding(key),
            (false, true) => Fixed::symbolic_marker(key),
            (false, false) => Fixed::marker(key),
        }
    }

    fn exception_set(&mut self, ty: TypeId, exact: bool) -> Fixed {
        let mut path = Vec::new();
        let mut current = ty;
        let mut exact = exact;
        while let hir::Type::Class(id) = self.types[current] {
            let app = self.class_applications[id].clone();
            let decl = self.class_definition(app.template);
            if current == ty && decl.modifier == hir::ClassModifier::Final {
                exact = true;
            }
            let Some(base) = decl.base_class else { break };
            path.push(current);
            current = self.instantiate_ty(base, &app.arguments);
        }
        if matches!(self.types[ty], hir::Type::Param(_)) {
            path.push(ty);
        }
        path.reverse();
        match (self.type_contains_param(ty), exact) {
            (true, true) => Fixed::symbolic_exact(path),
            (true, false) => Fixed::symbolic_family(path),
            (false, true) => Fixed::exact(path),
            (false, false) => Fixed::family(path),
        }
    }

    fn describe_effects(&self, effects: &Fixed) -> String {
        effects.describe(|ty| self.type_name(*ty))
    }
}
