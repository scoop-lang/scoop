//! The MIR-to-LIR local map and control-flow skeleton belong to the
//! shared walk. Each projection binds physical places before it starts.
use super::*;

pub(super) type FrameLocals = HashMap<mir::LocalId, mir::CoroutineSavedValueId>;

pub(super) fn addresses(
    function: &mir::Function,
    frame: Option<&FrameLocals>,
) -> mir::LocalAddresses {
    let mut addresses = function.body.local_addresses();
    if let Some(places) = frame {
        addresses.required.extend(places.keys().copied());
        addresses.observable.extend(places.keys().copied());
    }
    addresses
}

pub(super) struct Bindings {
    pub local_map: HashMap<mir::LocalId, LocalSlot>,
    pub locals: Arena<lir::Local>,
    pub temps: Arena<lir::Temp>,
    pub blocks: Arena<lir::BasicBlock>,
    pub block_map: HashMap<mir::BlockId, lir::BlockId>,
    pub entry: lir::BlockId,
}

impl Bindings {
    pub fn new(function: &mir::Function, required: &HashSet<mir::LocalId>) -> Self {
        let mut local_map = HashMap::new();
        for (index, param) in function.params.iter().enumerate() {
            if !required.contains(&param.local) {
                local_map.insert(param.local, LocalSlot::Param(index as u32));
            }
        }
        let mut blocks = Arena::new();
        let mut block_map = HashMap::new();
        for (mir_id, block) in function.body.blocks.iter() {
            let lir_id = blocks.alloc(lir::BasicBlock {
                name: block.name.clone(),
                instructions: Default::default(),
                terminator: lir::Terminator::Unreachable,
                terminator_origin: mir::DebugOrigin::Generated,
            });
            block_map.insert(mir_id, lir_id);
        }
        let entry = block_map[&function.body.entry];

        Self {
            local_map,
            locals: Arena::new(),
            temps: Arena::new(),
            blocks,
            block_map,
            entry,
        }
    }

    pub fn begin<'a, T>(
        self,
        module: &'a mir::Module,
        function: &'a mir::Function,
        target: T,
    ) -> FunctionLowerer<'a, T> {
        FunctionLowerer {
            target,
            module,
            debug_variables: Vec::new(),
            current_origin: mir::DebugOrigin::Generated,
            mir_locals: &function.body.locals,
            local_map: self.local_map,
            locals: self.locals,
            temps: self.temps,
            blocks: self.blocks,
            current: self.entry,
            block_map: self.block_map,
            current_unwind: None,
            block_count: 0,
            returns_void: function.return_ty == mir::Type::Unit,
            call_targets: Default::default(),
            current_sealed: false,
        }
    }
}

impl<T> FunctionLowerer<'_, T> {
    pub(super) fn finish<E>(
        self,
        function: &mir::Function,
        entry: lir::BlockId,
        execution: impl FnOnce(T) -> E,
    ) -> lir::Function<E> {
        lir::Function {
            debug_origin: function.debug_origin.clone(),
            debug_name: function.name.clone(),
            debug_variables: self.debug_variables,
            debug_signature: debug_signature(self.module, function),
            gc_effect: match function.gc_effect {
                mir::GcEffect::Managed => lir::GcEffect::Managed,
                mir::GcEffect::NoGc => lir::GcEffect::NoGc,
            },
            execution: execution(self.target),
            call_targets: self.call_targets,
            locals: self.locals,
            temps: self.temps,
            blocks: self.blocks,
            entry,
        }
    }
}

fn debug_signature(module: &mir::Module, function: &mir::Function) -> lir::DebugSignature {
    if matches!(function.debug_origin, mir::DebugOrigin::Generated) {
        lir::DebugSignature::Generated
    } else {
        lir::DebugSignature::Source {
            parameters: function
                .params
                .iter()
                .map(|param| exact_type_record(module, &param.ty).id())
                .collect(),
            result: (function.return_ty != mir::Type::Unit)
                .then(|| exact_type_record(module, &function.return_ty).id()),
        }
    }
}
