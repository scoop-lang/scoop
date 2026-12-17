use super::*;
use crate::metadata::niche_payload;
use lir::{LirType as T, Value};

impl<'a> FunctionLowerer<'a, Wasm<'a>> {
    pub(super) fn zero(&mut self, ty: T) -> Value {
        let out = self.new_temp(ty);
        self.emit(Operation::Zero { out });
        Value::Temp(out)
    }

    pub(super) fn project(&mut self, ty: T, value: Value, start: u32) -> Value {
        let value = self.snapshot(value);
        let out = self.new_temp(ty);
        self.emit(Operation::Project { out, value, start });
        Value::Temp(out)
    }

    fn snapshot(&mut self, value: Value) -> Value {
        if let Value::Local(id) = value
            && let lir::LocalStorage::Wasm {
                ty,
                place: Place::Linear { .. } | Place::AddressToken { .. },
            } = self.locals[id].storage()
        {
            let out = self.new_temp(ty.clone());
            self.push(lir::Instruction::CopyValue { out, value });
            Value::Temp(out)
        } else {
            value
        }
    }

    pub(super) fn project_field(
        &mut self,
        ty: T,
        value: Value,
        aggregate: &T,
        field: usize,
    ) -> StorageResult<Value> {
        if let T::WasmRecord(record) = aggregate {
            let fields = record
                .fields
                .get(field)
                .ok_or(Invalid("record field index"))?
                .clone();
            let value = self.snapshot(value);
            let out = self.new_temp(ty);
            self.emit(Operation::ExtractBytes { out, value, fields });
            return Ok(Value::Temp(out));
        }
        let start = field_start(aggregate, field)?;
        Ok(self.project(ty, value, start))
    }

    pub(super) fn wrap_variant(
        &mut self,
        ty: &mir::Type,
        variant: mir::MirVariantRef,
        fields: &[mir::Expr],
    ) -> StorageResult<Value> {
        let definition = &self.module.enums[variant.enum_id()];
        let tag = variant.variant_index();
        if let mir::EnumRepresentation::Integral { kind, values } = &definition.representation {
            let bits = values[tag as usize];
            let n = mir::MirIntegerConstant::from_raw_bits(*kind, bits)
                .ok_or(Invalid("invalid integral discriminant"))?;
            return Ok(Value::IntegerConst(integer_constant(n)));
        }
        if let Some((payload, _)) = niche_payload(definition) {
            let ty = self.value_type(ty);
            return if tag == payload {
                let value = self.lower_expr(&fields[0])?;
                Ok(self.project(ty, value, 0))
            } else {
                Ok(self.zero(ty))
            };
        }
        let mut elements = vec![Value::MachineScalar(lir::MachineScalarValue::EnumTag(tag))];
        for (i, variant) in definition.variants.iter().enumerate() {
            if i == tag as usize {
                for field in fields {
                    elements.push(self.lower_expr(field)?);
                }
            } else {
                for field in &variant.fields {
                    let ty = crate::wasm::nullable(self.value_type(&field.ty));
                    elements.push(self.zero(ty));
                }
            }
        }
        Ok(self.make_aggregate(ty, elements))
    }

    pub(super) fn enum_tag(&mut self, operand: &mir::Expr) -> StorageResult<Value> {
        let mir::Type::Enum(id, _) = operand.ty else {
            return Err(Invalid("missing enum type"));
        };
        let definition = &self.module.enums[id];
        let value = self.lower_expr(operand)?;
        let out = self.new_temp(T::MachineScalar(lir::MachineScalarKind::EnumTag));
        self.emit(
            if let mir::EnumRepresentation::Integral { kind, values } = &definition.representation {
                Operation::IntegralTag {
                    out,
                    value,
                    kind: integer_kind(*kind),
                    variants: values.clone(),
                }
            } else if let Some((payload, _)) = niche_payload(definition) {
                Operation::NicheTag {
                    out,
                    value,
                    payload,
                }
            } else {
                Operation::Project {
                    out,
                    value,
                    start: 0,
                }
            },
        );
        Ok(Value::Temp(out))
    }

    pub(super) fn enum_field(
        &mut self,
        ty: T,
        operand: &mir::Expr,
        variant: u32,
        index: u32,
    ) -> StorageResult<Value> {
        let mir::Type::Enum(id, _) = operand.ty else {
            return Err(Invalid("missing enum type"));
        };
        let value = self.lower_expr(operand)?;
        let definition = &self.module.enums[id];
        if niche_payload(definition).is_some() {
            return Ok(self.project(ty, value, 0));
        }
        let start = 1 + definition.variants[..variant as usize]
            .iter()
            .map(|v| v.fields.len())
            .sum::<usize>();
        let parts = self.value_type(&operand.ty);
        self.project_field(ty, value, &parts, start + index as usize)
    }
}

pub(super) fn field_start(aggregate: &T, field: usize) -> StorageResult<u32> {
    let T::Aggregate(fields) = aggregate else {
        return Err(Invalid("field projection on a non-product"));
    };
    let prefix = fields
        .get(..field)
        .ok_or(Invalid("invalid product field"))?;
    let mut start = 0u32;
    for part in prefix {
        let n = components(part).map_err(Invalid)?.len();
        start = start
            .checked_add(u32::try_from(n).map_err(|_| Invalid("Wasm field count overflow"))?)
            .ok_or(Invalid("Wasm field offset overflow"))?;
    }
    Ok(start)
}
