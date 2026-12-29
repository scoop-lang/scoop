use super::*;

impl Lowerer {
    pub(crate) fn validate_coroutine_core(
        &mut self,
        files: &[ast::Span],
    ) -> Option<hir::CoroutineCore> {
        let continuation = self.require_core_interface("Continuation", files);
        let suspend_task = self.require_core_interface("CoroutineBody", files);
        let suspend_registration = self.require_core_interface("CoroutineSuspension", files);
        let work = self.require_core_interface("CoroutineWork", files)?;
        let execution = self.require_core_interface("CoroutineExecutionDriver", files)?;
        let work_ty =
            self.interface_applications[self.interfaces[work].self_application].canonical_type;
        let work_run = self.require_coroutine_drive_method(work, "run", &[])?;
        if self.interface_methods[&work].len() != 1 {
            self.error(
                scoop_source::DiagnosticCode::E1403,
                self.interfaces[work].span,
                "interface `CoroutineWork` in scoop.core must declare exactly `fun run()`"
                    .to_string(),
            );
            return None;
        }
        let execution_start =
            self.require_coroutine_drive_method(execution, "start", &[work_ty, self.boolean])?;
        let execution_resume =
            self.require_coroutine_drive_method(execution, "resume", &[work_ty, self.boolean])?;

        let continuation_methods =
            continuation.and_then(|id| self.validate_continuation_contract(id));
        if let Some(id) = suspend_task {
            self.validate_suspend_task_contract(id);
        }
        if let (Some(id), Some(continuation)) = (suspend_registration, continuation) {
            self.validate_suspend_registration_contract(id, continuation);
        }
        let start_coroutine =
            self.require_intrinsic(hir::IntrinsicFunctionKind::CoroutineStart, files);
        let suspend_coroutine =
            self.require_intrinsic(hir::IntrinsicFunctionKind::CoroutineSuspend, files);

        if let (Some(id), Some(continuation), Some(suspend_task)) =
            (start_coroutine, continuation, suspend_task)
        {
            self.validate_coroutine_start(id, continuation, suspend_task, execution);
        }
        if let (Some(id), Some(suspend_registration)) = (suspend_coroutine, suspend_registration) {
            self.validate_coroutine_suspend(id, suspend_registration);
        }

        let suspend_task_run = suspend_task
            .and_then(|id| self.interface_methods.get(&id))
            .and_then(|methods| matches!(methods.as_slice(), [_]).then_some(methods[0]));
        let suspend_registration_register = suspend_registration
            .and_then(|id| self.interface_methods.get(&id))
            .and_then(|methods| matches!(methods.as_slice(), [_]).then_some(methods[0]));
        let (
            Some(continuation),
            Some((continuation_resume, continuation_resume_with_exception)),
            Some(suspend_task),
            Some(suspend_task_run),
            Some(suspend_registration),
            Some(suspend_registration_register),
            Some(start_coroutine),
            Some(suspend_coroutine),
        ) = (
            continuation,
            continuation_methods,
            suspend_task,
            suspend_task_run,
            suspend_registration,
            suspend_registration_register,
            start_coroutine,
            suspend_coroutine,
        )
        else {
            return None;
        };
        Some(hir::CoroutineCore {
            work,
            work_run,
            execution,
            execution_start,
            execution_resume,
            continuation,
            continuation_resume,
            continuation_resume_with_exception,
            suspend_task,
            suspend_task_run,
            suspend_registration,
            suspend_registration_register,
            start_coroutine,
            suspend_coroutine,
        })
    }

    fn require_coroutine_drive_method(
        &mut self,
        interface: InterfaceId,
        name: &str,
        params: &[TypeId],
    ) -> Option<FunctionId> {
        self.current_file = self.interface_files[&interface];
        let method = self.interface_methods[&interface]
            .iter()
            .copied()
            .find(|function| self.source_function_name(*function) == name);
        let valid = self.interfaces[interface].type_params.is_empty()
            && method.is_some_and(|id| {
                let method = &self.functions[id];
                let signature = &self.signatures[&id];
                !method.is_suspend
                    && signature.type_params.is_empty()
                    && method.return_ty == self.unit
                    && method
                        .params
                        .iter()
                        .skip(1)
                        .map(|param| param.ty)
                        .eq(params.iter().copied())
            });
        if !valid {
            self.error(scoop_source::DiagnosticCode::E1403, self.interfaces[interface].span, format!(
                "core coroutine interface `{}` must declare ordinary method `{name}` with its required parameter types and Unit result",
                self.interfaces[interface].name
            ));
            return None;
        }
        method
    }

    pub(crate) fn require_core_interface(
        &mut self,
        name: &str,
        files: &[ast::Span],
    ) -> Option<InterfaceId> {
        let candidate = self
            .core_nominal_target(name)
            .and_then(|target| match target {
                crate::NominalTarget::Interface(id) => Some(id),
                _ => None,
            });
        if candidate.is_none() {
            let core_diagnostic_file = self.core_diagnostic_file();
            self.current_file = core_diagnostic_file;
            self.error(
                scoop_source::DiagnosticCode::E1404,
                files[core_diagnostic_file],
                format!("scoop.core must define interface `{name}`"),
            );
        }
        candidate
    }

    fn validate_continuation_contract(
        &mut self,
        id: InterfaceId,
    ) -> Option<(FunctionId, FunctionId)> {
        self.current_file = self.interface_files[&id];
        let interface = &self.interfaces[id];
        let throwable = self.throwable.map(|(_, ty)| ty);
        let valid_type_param = matches!(interface.type_params.as_slice(), [_]);
        let declarations = &self.interface_methods[&id];
        let methods = if declarations.len() == 2 {
            let find = |name| {
                declarations
                    .iter()
                    .copied()
                    .find(|id| self.source_function_name(*id) == name)
            };
            find("resume").zip(find("resumeWithException"))
        } else {
            None
        };
        let valid_methods = methods.is_some_and(|(resume, resume_exception)| {
            let resume = &self.functions[resume];
            let resume_exception = &self.functions[resume_exception];
            !resume.is_suspend
                && resume.params.len() == 2
                && self.is_type_param(resume.params[1].ty, 0)
                && resume.return_ty == self.unit
                && !resume_exception.is_suspend
                && resume_exception.params.len() == 2
                && throwable.is_some_and(|ty| resume_exception.params[1].ty == ty)
                && resume_exception.return_ty == self.unit
        });
        if !valid_type_param || !valid_methods {
            self.error(scoop_source::DiagnosticCode::E1403,
                interface.span,
                "interface `Continuation<T>` in scoop.core must declare exactly `fun resume(value: T)` and `fun resumeWithException(exception: Throwable)`"
                    .to_string(),
            );
            return None;
        }
        methods
    }

    pub(crate) fn validate_suspend_task_contract(&mut self, id: InterfaceId) {
        self.current_file = self.interface_files[&id];
        let interface = &self.interfaces[id];
        let valid_type_param = matches!(interface.type_params.as_slice(), [_]);
        let valid_method = match self.interface_methods[&id].as_slice() {
            [run] => {
                let source_name = self.source_function_name(*run);
                let run = &self.functions[*run];
                source_name == "run"
                    && run.is_suspend
                    && run.params.len() == 1
                    && self.is_type_param(run.return_ty, 0)
            }
            _ => false,
        };
        if !valid_type_param || !valid_method {
            self.error(scoop_source::DiagnosticCode::E1403,
                interface.span,
                "interface `CoroutineBody<T>` in scoop.core must declare exactly `suspend fun run(): T`"
                    .to_string(),
            );
        }
    }

    pub(crate) fn validate_suspend_registration_contract(
        &mut self,
        id: InterfaceId,
        continuation: InterfaceId,
    ) {
        self.current_file = self.interface_files[&id];
        let interface = &self.interfaces[id];
        let valid_type_param = matches!(interface.type_params.as_slice(), [_]);
        let valid_method = match self.interface_methods[&id].as_slice() {
            [register] => {
                let source_name = self.source_function_name(*register);
                let register = &self.functions[*register];
                source_name == "register"
                    && !register.is_suspend
                    && register.params.len() == 2
                    && self.is_interface_param(register.params[1].ty, continuation, 0)
                    && register.return_ty == self.unit
            }
            _ => false,
        };
        if !valid_type_param || !valid_method {
            self.error(scoop_source::DiagnosticCode::E1403,
                interface.span,
                "interface `CoroutineSuspension<T>` in scoop.core must declare exactly `fun register(continuation: Continuation<T>)`"
                    .to_string(),
            );
        }
    }

    pub(crate) fn validate_coroutine_start(
        &mut self,
        id: FunctionId,
        continuation: InterfaceId,
        suspend_task: InterfaceId,
        execution: InterfaceId,
    ) {
        self.current_file = self.function_files[&id];
        let function = &self.functions[id];
        let sig = &self.signatures[&id];
        let execution_ty =
            self.interface_applications[self.interfaces[execution].self_application].canonical_type;
        let valid = function.name == "startCoroutineExecution"
            && !sig.is_suspend
            && sig.type_params.len() == 1
            && sig.params.len() == 4
            && sig.params[0].ty == execution_ty
            && sig.params[1].ty == self.boolean
            && self.is_interface_param(sig.params[2].ty, suspend_task, 0)
            && self.is_interface_param(sig.params[3].ty, continuation, 0)
            && sig.return_ty == self.unit;
        if !valid {
            self.error(scoop_source::DiagnosticCode::E1403,
                function.span,
                "intrinsic `coroutine_start` must have signature `fun <T> startCoroutineExecution(execution: CoroutineExecutionDriver, dispatched: Boolean, task: CoroutineBody<T>, completion: Continuation<T>): Unit`"
                    .to_string(),
            );
        }
    }

    pub(crate) fn validate_coroutine_suspend(
        &mut self,
        id: FunctionId,
        suspend_registration: InterfaceId,
    ) {
        self.current_file = self.function_files[&id];
        let function = &self.functions[id];
        let sig = &self.signatures[&id];
        let valid = function.name == "suspendCoroutine"
            && sig.is_suspend
            && sig.type_params.len() == 1
            && sig.params.len() == 1
            && self.is_interface_param(sig.params[0].ty, suspend_registration, 0)
            && self.is_type_param(sig.return_ty, 0);
        if !valid {
            self.error(scoop_source::DiagnosticCode::E1403,
                function.span,
                "intrinsic `coroutine_suspend` must have signature `suspend fun <T> suspendCoroutine(registration: CoroutineSuspension<T>): T`"
                    .to_string(),
            );
        }
    }
}
