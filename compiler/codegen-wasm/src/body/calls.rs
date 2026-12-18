//! Bind logical operands to the selected ABI, including empty argument ranges.
use super::*;

impl Writer<'_> {
    pub(super) fn call_arguments<H>(
        &mut self,
        arguments: &[Value],
        plans: &[ValuePlan<H>],
    ) -> Result<(), Error> {
        if arguments.len() != plans.len() {
            return Err(Error::InvalidSignature("logical call arity"));
        }
        for (&argument, plan) in arguments.iter().zip(plans) {
            self.value(argument)?;
            self.convert(plan.conversion);
        }
        Ok(())
    }

    pub(super) fn direct_call(&mut self, key: BodyRef, arguments: &[Value]) -> Result<(), Error> {
        let callable = self
            .interface
            .definitions
            .get(&key)
            .map(|d| &d.callable)
            .or_else(|| self.interface.imports.get(&key))
            .ok_or(Error::MissingFunction(key))?;
        self.call_arguments(arguments, &callable.abi.parameters)?;
        self.code.push(Fragment::Call(key));
        Ok(())
    }

    pub(super) fn dispatch(
        &mut self,
        view: DispatchView,
        slot: u32,
        receiver: Value,
        arguments: &[Value],
        signature: &CallAbi,
    ) -> Result<(), Error> {
        let range = self
            .slots(receiver)
            .ok_or_else(|| Error::InvalidBody("missing receiver".into()))?;
        let table = matches!(view, DispatchView::Interface(_));
        if range.len() != 1 + usize::from(table) {
            return Err(Error::InvalidSignature("dynamic receiver width"));
        }
        let (_, parameters) = signature
            .parameters
            .split_first()
            .ok_or(Error::InvalidSignature("missing receiver parameter"))?;
        self.get(range.start..range.start + 1);
        self.call_arguments(arguments, parameters)?;
        if table {
            self.get(range.start + 1..range.end);
        } else {
            let MemberType::Ref(r) = self.types[range.start as usize] else {
                return Err(Error::InvalidSignature("expected reference receiver"));
            };
            self.get(range);
            self.code.push(Fragment::ClassIndex(r.heap));
        }
        let view = view.map(|id| self.info.heap[id].exact.into());
        self.code.push(Fragment::Dispatch {
            view,
            slot,
            signature: Box::new(self.info.member_abi(signature)),
        });
        Ok(())
    }
}
