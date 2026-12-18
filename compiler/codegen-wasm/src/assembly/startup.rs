//! The single host entry is emitted after link selection. Parameters are
//! built by the resolved core function only after all eager units succeed.
use super::*;

pub(super) struct Startup {
    entry: Entry<BodyRef>,
    eager: Vec<BodyRef>,
}

impl Startup {
    pub fn new(objects: &[Members], entry: Entry<BodyRef>) -> Self {
        // The graph supplies dependency-first Cone order. The producer has
        // already sorted each local sequence by initialization unit identity.
        let eager = objects
            .iter()
            .flat_map(|o| o.interface.eager.iter().copied())
            .collect();
        Self { entry, eager }
    }

    pub fn roots(&self) -> Vec<BodyRef> {
        let mut roots = self.eager.clone();
        roots.extend(self.entry.arguments);
        roots.push(self.entry.main);
        roots
    }

    pub fn gateway(&self, selected: &mut Selected<'_>) -> Result<Option<Gateway>, Error> {
        let abi = |id: &BodyRef| &selected.functions[id].0.callable.abi;
        let main = abi(&self.entry.main);
        let valid_arguments = match (self.entry.arguments, main.parameters.as_slice()) {
            (None, []) => true,
            (Some(builder), [argument]) => {
                let build = abi(&builder);
                build.parameters.is_empty()
                    && &build.result == argument
                    && matches!(&argument.components[..], [MemberType::Ref(r)] if !r.nullable)
            }
            _ => false,
        };
        let unit = main.result.components.is_empty();
        if !valid_arguments || (!unit && main.result.components != [MemberType::I32]) {
            return Err(Error::InvalidSignature(
                "invalid main or argument builder signature",
            ));
        }
        for id in &self.eager {
            if !abi(id).parameters.is_empty() || !abi(id).result.components.is_empty() {
                return Err(Error::InvalidSignature("invalid eager ensure signature"));
            }
        }
        if selected.tag.is_some() {
            selected.host.insert(HostImport::Write);
        }
        let flush = selected.host.contains(&HostImport::Write);
        if flush {
            selected.host.insert(HostImport::Flush);
        }
        if !unit && !flush && self.eager.is_empty() && self.entry.arguments.is_none() {
            return Ok(None);
        }
        Ok(Some(Gateway {
            unit,
            flush,
            tag: selected.tag,
        }))
    }
}

pub(super) struct Gateway {
    unit: bool,
    flush: bool,
    tag: Option<TypeRef>,
}

impl Gateway {
    pub fn emit(
        &self,
        plan: &Startup,
        indices: &Indices,
        diagnostics: &mut host::Diagnostics,
        data: &mut enc::DataSection,
        heap: &BTreeMap<TypeRef, &HeapLayout>,
    ) -> Result<enc::Function, Error> {
        let mut body = enc::Function::new([(1, ValType::I32)]);
        if let Some(root) = self.tag {
            let reference = indices.ty(MemberType::Ref(HeapRef {
                heap: root,
                nullable: false,
            }))?;
            body.instruction(&Op::Block(enc::BlockType::Empty))
                .instruction(&Op::Block(enc::BlockType::Result(reference)))
                .instruction(&Op::TryTable(
                    enc::BlockType::Empty,
                    vec![enc::Catch::One { tag: 0, label: 0 }].into(),
                ));
        }
        for id in plan
            .eager
            .iter()
            .chain(plan.entry.arguments.iter())
            .chain([&plan.entry.main])
        {
            body.instruction(&Op::Call(indices.functions[id]));
        }
        if !self.unit {
            body.instruction(&Op::LocalSet(0));
        }
        if let Some(root) = self.tag {
            body.instruction(&Op::Br(2))
                .instruction(&Op::End)
                .instruction(&Op::Unreachable)
                .instruction(&Op::End)
                .instruction(&Op::StructGet {
                    struct_type_index: indices.heap(root)?,
                    field_index: 0,
                })
                .instruction(&Op::LocalSet(0));
            diagnostics.print(&mut body, data, indices, heap, root, 0)?;
            body.instruction(&Op::I32Const(1))
                .instruction(&Op::LocalSet(0))
                .instruction(&Op::End);
        }
        if self.flush {
            for stream in [1, 2] {
                body.instruction(&Op::I32Const(stream))
                    .instruction(&Op::Call(indices.imports[&HostImport::Flush]));
            }
        }
        body.instruction(&Op::LocalGet(0)).instruction(&Op::End);
        Ok(body)
    }
}
