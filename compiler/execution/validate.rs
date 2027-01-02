//! Checked lookups precede lowering or representation comparison. This validates
//! compiler invariants only; it neither infers types nor checks ownership.
use super::*;
use crate::hir::{ExprKind, ExprType, ParameterType, Place, TypedExpr, ValueStatement};

#[cfg(test)]
thread_local! {
    pub(super) static RECORD_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn bad() -> ExecutionError {
    ExecutionError::integrity("invalid canonical execution metadata")
}
fn ty(p: &hir::Program, t: ExprType) -> Result<(), ExecutionError> {
    match t {
        ExprType::Result(id) => {
            if p.result_type(id).is_none() {
                return Err(bad());
            }
        }
        ExprType::Range(id) => {
            if p.ranges()
                .get(id.0)
                .filter(|r| r.id == id && r.min <= r.max)
                .is_none()
            {
                return Err(bad());
            }
        }
        ExprType::Record(id) => {
            if p.records().get(id.0).filter(|r| r.id == id).is_none() {
                return Err(bad());
            }
        }
        ExprType::Resource(id) => {
            if !p
                .trusted
                .as_ref()
                .is_some_and(|catalog| catalog.sensor == id)
            {
                return Err(bad());
            }
        }
        ExprType::MutableRef(hir::ReferentType::Resource(_)) => return Err(bad()),
        ExprType::SharedRef(r) | ExprType::MutableRef(r) => ty(p, r.value_type().into())?,
        ExprType::Bool | ExprType::IntegerLiteral => {}
    }
    Ok(())
}
fn place(p: &hir::Program, f: FunctionId, place: Place) -> Result<ValueType, ExecutionError> {
    match place {
        Place::Local(id) => p
            .locals()
            .get(id.0)
            .filter(|l| l.id == id && l.function == f)
            .map(|l| l.ty)
            .ok_or_else(bad),
        Place::Parameter(id) => p
            .parameters()
            .get(id.0)
            .filter(|l| l.id == id && l.function == f)
            .and_then(|l| match l.ty {
                ParameterType::Value(t) => Some(t),
                _ => None,
            })
            .ok_or_else(bad),
    }
}
fn field(
    p: &hir::Program,
    record: hir::RecordId,
    field: hir::FieldId,
) -> Result<hir::RangeTypeId, ExecutionError> {
    let r = p
        .records()
        .get(record.0)
        .filter(|r| r.id == record)
        .ok_or_else(bad)?;
    let f = p
        .fields()
        .get(field.0)
        .filter(|f| f.id == field && f.record == record && r.fields.contains(&field))
        .ok_or_else(bad)?;
    let range = f.range_type().ok_or_else(bad)?;
    ty(p, ExprType::Range(range))?;
    Ok(range)
}
pub(super) fn expression(
    p: &hir::Program,
    f: FunctionId,
    e: &TypedExpr,
    c: &Context,
    depth: usize,
    ordinary: bool,
    conditional: bool,
) -> Result<(), ExecutionError> {
    if depth > c.limits.traversal_depth {
        return Err(ResourceFailure::limit("admission expression depth", e.span).into());
    }
    if !p.resources.leaves.is_empty() || !p.result_types().is_empty() {
        c.resource_node(e.span)?;
    }
    ty(p, e.ty)?;
    match &e.kind {
        ExprKind::ResultConstruct {
            result,
            tag,
            payload,
            variant_span,
        } => {
            // Enforce non-empty bounded sub-span containment so parenthesized
            // Result constructors ((Ok(x)), (Error(x)), (Err(x))) pass execution
            // admission while forged empty or out-of-bounds variant spans fail closed.
            if !ordinary
                || e.ty != ExprType::Result(*result)
                || p.result_payload(*result, *tag).map(ExprType::from) != Some(payload.ty)
                || variant_span.start < e.span.start
                || variant_span.start >= variant_span.end
                || variant_span.end > e.span.end
            {
                return Err(bad());
            }
            expression(p, f, payload, c, depth + 1, true, false)?;
        }
        ExprKind::Parameter(id) if ordinary => {
            if ExprType::from(place(p, f, Place::Parameter(*id))?) != e.ty {
                return Err(bad());
            }
        }
        ExprKind::Local(id) => {
            if ExprType::from(place(p, f, Place::Local(*id))?) != e.ty {
                return Err(bad());
            }
        }
        ExprKind::BoolLiteral(_) => {
            if e.ty != ExprType::Bool {
                return Err(bad());
            }
        }
        ExprKind::IntegerLiteral(_) => {
            if e.ty != ExprType::IntegerLiteral {
                return Err(bad());
            }
        }
        ExprKind::FormedRangeLiteral(v) => {
            let ExprType::Range(id) = e.ty else {
                return Err(bad());
            };
            let r = &p.ranges()[id.0];
            if !ordinary || *v < r.min || *v > r.max {
                return Err(bad());
            }
        }
        ExprKind::CopyFieldRead {
            owner,
            record,
            field: id,
        } => {
            if place(p, f, *owner)? != ValueType::Record(*record)
                || e.ty != ExprType::Range(field(p, *record, *id)?)
            {
                return Err(bad());
            }
        }
        ExprKind::CopyReferenceFieldRead {
            reference,
            record,
            field: id,
        } => {
            if !matches!(place(p, f, *reference)?, ValueType::SharedRef(hir::ReferentType::Record(r)) | ValueType::MutableRef(hir::ReferentType::Record(r)) if r == *record)
                || e.ty != ExprType::Range(field(p, *record, *id)?)
            {
                return Err(bad());
            }
        }
        ExprKind::Deref { reference } => {
            let r = match place(p, f, *reference)? {
                ValueType::SharedRef(r) | ValueType::MutableRef(r) => r,
                _ => return Err(bad()),
            };
            if matches!(r, hir::ReferentType::Resource(_)) || ExprType::from(r.value_type()) != e.ty
            {
                return Err(bad());
            }
        }
        ExprKind::Borrow { kind, place: at } => {
            let t = place(p, f, *at)?;
            let r = match t {
                ValueType::Bool => hir::ReferentType::Bool,
                ValueType::Range(r) => hir::ReferentType::Range(r),
                ValueType::Record(r) => hir::ReferentType::Record(r),
                ValueType::Resource(r) if *kind == hir::BorrowKind::Shared => {
                    hir::ReferentType::Resource(r)
                }
                _ => return Err(bad()),
            };
            let expected = match kind {
                hir::BorrowKind::Shared => ExprType::SharedRef(r),
                hir::BorrowKind::Mutable => ExprType::MutableRef(r),
            };
            if e.ty != expected {
                return Err(bad());
            }
        }
        ExprKind::RecordConstruct { record, fields } => {
            let r = p
                .records()
                .get(record.0)
                .filter(|r| r.id == *record)
                .ok_or_else(bad)?;
            if e.ty != ExprType::Record(*record) || fields.len() != r.fields.len() {
                return Err(bad());
            }
            for (i, item) in fields.iter().enumerate() {
                if fields[..i].iter().any(|a| a.field == item.field)
                    || item.value.ty
                        != ExprType::from(
                            p.fields
                                .get(item.field.0)
                                .filter(|f| {
                                    f.id == item.field
                                        && f.record == *record
                                        && r.fields.contains(&item.field)
                                })
                                .ok_or_else(bad)?
                                .ty,
                        )
                {
                    return Err(bad());
                }
                expression(p, f, &item.value, c, depth + 1, ordinary, false)?;
            }
        }
        ExprKind::TrustedCall {
            operation,
            arguments,
        } => {
            let catalog = p.trusted.as_ref().ok_or_else(bad)?;
            let op = catalog
                .operation(*operation)
                .filter(|op| op.source_name.is_some() && catalog.granted(op.id))
                .ok_or_else(bad)?;
            if !ordinary
                || op.result.map(ExprType::Result) != Some(e.ty)
                || arguments.len() != usize::from(op.parameter.is_some())
                || (matches!(
                    op.class,
                    crate::trusted::OperationClass::Acquisition
                        | crate::trusted::OperationClass::Completion
                ) && !catalog.granted(catalog.resource.release))
            {
                return Err(bad());
            }
            for argument in arguments {
                if Some(argument.ty) != op.parameter.map(|p| ExprType::from(p.value_type())) {
                    return Err(bad());
                }
                expression(p, f, argument, c, depth + 1, true, false)?;
            }
        }
        ExprKind::Call {
            function,
            arguments,
        } => {
            let callee = p
                .functions()
                .get(function.0)
                .filter(|v| v.id() == *function)
                .and_then(|v| v.as_ordinary())
                .ok_or_else(bad)?;
            if callee.return_type.map(ExprType::from) != Some(e.ty)
                || arguments.len() != callee.parameters.len()
            {
                return Err(bad());
            }
            for (argument, parameter) in arguments.iter().zip(&callee.parameters) {
                if ExprType::from(place(p, *function, Place::Parameter(*parameter))?) != argument.ty
                {
                    return Err(bad());
                }
                expression(p, f, argument, c, depth + 1, ordinary, false)?;
            }
        }
        ExprKind::Unary { operand, .. } => {
            if e.ty != ExprType::Bool || operand.ty != ExprType::Bool {
                return Err(bad());
            }
            expression(p, f, operand, c, depth + 1, ordinary, false)?;
        }
        ExprKind::Binary { op, left, right } => {
            let numeric = |a, b| {
                matches!((a, b), (ExprType::Range(x), ExprType::Range(y)) if p.same_range_domain(x, y))
                    || matches!(
                        (a, b),
                        (ExprType::Range(_), ExprType::IntegerLiteral)
                            | (ExprType::IntegerLiteral, ExprType::Range(_))
                            | (ExprType::IntegerLiteral, ExprType::IntegerLiteral)
                    )
            };
            let valid = match op {
                hir::BinaryOp::And | hir::BinaryOp::Or => {
                    left.ty == ExprType::Bool
                        && right.ty == ExprType::Bool
                        && e.ty == ExprType::Bool
                }
                hir::BinaryOp::Equal => {
                    e.ty == ExprType::Bool
                        && ((left.ty == ExprType::Bool && right.ty == ExprType::Bool)
                            || numeric(left.ty, right.ty))
                }
                hir::BinaryOp::LessEqual => e.ty == ExprType::Bool && numeric(left.ty, right.ty),
                // Addition admits ancestor/subrange pairs in either order (producing
                // the ancestor range) or one named range paired with an integer literal.
                hir::BinaryOp::Add => match (left.ty, right.ty) {
                    (ExprType::Range(a), ExprType::Range(b)) => {
                        (p.is_subrange_or_equal(b, a) && e.ty == ExprType::Range(a))
                            || (p.is_subrange_or_equal(a, b) && e.ty == ExprType::Range(b))
                    }
                    (ExprType::Range(a), ExprType::IntegerLiteral)
                    | (ExprType::IntegerLiteral, ExprType::Range(a)) => e.ty == ExprType::Range(a),
                    _ => false,
                },
                // Subtraction requires a named range on the left and that same range,
                // a declared subrange of it, or an integer literal on the right.
                hir::BinaryOp::Subtract => match (left.ty, right.ty) {
                    (ExprType::Range(a), ExprType::Range(b)) => {
                        p.is_subrange_or_equal(b, a) && e.ty == ExprType::Range(a)
                    }
                    (ExprType::Range(a), ExprType::IntegerLiteral) => e.ty == ExprType::Range(a),
                    _ => false,
                },
            };
            if !valid {
                return Err(bad());
            }
            expression(p, f, left, c, depth + 1, ordinary, false)?;
            expression(p, f, right, c, depth + 1, ordinary, false)?;
        }
        ExprKind::IfValue {
            condition,
            then_value,
            else_value,
        } => {
            if !conditional
                || !ordinary
                || matches!(e.ty, ExprType::Resource(_))
                || condition.ty != ExprType::Bool
                || then_value.ty != e.ty
                || else_value.ty != e.ty
            {
                return Err(bad());
            }
            expression(p, f, condition, c, depth + 1, true, false)?;
            expression(p, f, then_value, c, depth + 1, true, true)?;
            expression(p, f, else_value, c, depth + 1, true, true)?;
        }
        ExprKind::FieldAccess(_) | ExprKind::OldField(_) if ordinary => return Err(bad()),
        ExprKind::Parameter(id) => {
            if p.parameters()
                .get(id.0)
                .filter(|a| a.id == *id && a.function == f)
                .is_none()
            {
                return Err(bad());
            }
        }
        ExprKind::FieldAccess(a) | ExprKind::OldField(a) => {
            let f = p
                .fields()
                .get(a.field.0)
                .filter(|f| f.id == a.field && f.range_type() == Some(a.ty))
                .ok_or_else(bad)?;
            field(p, f.record, a.field)?;
        }
    }
    Ok(())
}
fn statements(
    p: &hir::Program,
    f: FunctionId,
    body: &[ValueStatement],
    c: &Context,
    depth: usize,
) -> Result<(), ExecutionError> {
    if depth > c.limits.traversal_depth {
        return Err(ResourceFailure::limit("admission statement depth", START).into());
    }
    for s in body {
        if !p.resources.leaves.is_empty() || !p.result_types().is_empty() {
            c.resource_node(START)?;
        }
        match s {
            ValueStatement::Match {
                scrutinee, arms, ..
            } => {
                expression(p, f, scrutinee, c, 1, true, false)?;
                let ExprType::Result(result) = scrutinee.ty else {
                    return Err(bad());
                };
                if arms.len() != 2
                    || arms[0].tag == arms[1].tag
                    || arms[0].binding == arms[1].binding
                {
                    return Err(bad());
                }
                for arm in arms {
                    if Some(place(p, f, Place::Local(arm.binding))?)
                        != p.result_payload(result, arm.tag)
                    {
                        return Err(bad());
                    }
                    statements(p, f, &arm.body, c, depth + 1)?;
                }
            }
            ValueStatement::Let {
                local,
                initializer,
                propagation,
                span,
            } => {
                if let Some(mode) = propagation {
                    mode.validate(p, f, *local, initializer, *span)
                        .map_err(|_| bad())?;
                } else if initializer.ty != ExprType::from(place(p, f, Place::Local(*local))?) {
                    return Err(bad());
                }
                expression(p, f, initializer, c, 1, true, true)?;
            }
            ValueStatement::RecordDestructure {
                record,
                scrutinee_local,
                initializer,
                fields,
                ..
            } => {
                let Some(record_decl) = p.records.get(record.0).filter(|r| r.id == *record) else {
                    return Err(bad());
                };
                if p.resources.leaves.iter().any(|leaf| leaf.record == *record)
                    || place(p, f, Place::Local(*scrutinee_local))? != ValueType::Record(*record)
                    || p.local(*scrutinee_local).mutable
                    || initializer.ty != ExprType::Record(*record)
                    || fields.len() != record_decl.fields.len()
                {
                    return Err(bad());
                }
                for (index, entry) in fields.iter().enumerate() {
                    let field_ty = ValueType::Range(field(p, *record, entry.field)?);
                    if entry.ty != field_ty
                        || place(p, f, Place::Local(entry.local))? != field_ty
                        || entry.local == *scrutinee_local
                        || fields[..index]
                            .iter()
                            .any(|prev| prev.field == entry.field || prev.local == entry.local)
                    {
                        return Err(bad());
                    }
                }
                expression(p, f, initializer, c, 1, true, true)?;
            }
            ValueStatement::Assign { local, value, .. } => {
                let target_ty = place(p, f, Place::Local(*local))?;
                if p.is_linear_type(target_ty)
                    || matches!(value.ty, ExprType::Record(id) if p.is_linear_record(id))
                {
                    return Err(bad());
                }
                expression(p, f, value, c, 1, true, false)?;
            }
            ValueStatement::CopyFieldAssign {
                owner,
                record,
                field: id,
                value,
                ..
            } => {
                place(p, f, Place::Local(*owner))?;
                field(p, *record, *id)?;
                expression(p, f, value, c, 1, true, false)?;
            }
            ValueStatement::CopyReferenceFieldAssign {
                reference,
                record,
                field: id,
                value,
                ..
            } => {
                place(p, f, *reference)?;
                field(p, *record, *id)?;
                expression(p, f, value, c, 1, true, false)?;
            }
            ValueStatement::DerefAssign {
                reference, value, ..
            } => {
                place(p, f, *reference)?;
                expression(p, f, value, c, 1, true, false)?;
            }
            ValueStatement::Return { value, .. } => expression(p, f, value, c, 1, true, false)?,
            ValueStatement::If {
                condition,
                then_body,
                else_body,
                ..
            } => {
                expression(p, f, condition, c, 1, true, false)?;
                statements(p, f, then_body, c, depth + 1)?;
                statements(p, f, else_body, c, depth + 1)?;
            }
            ValueStatement::While {
                condition, body, ..
            } => {
                expression(p, f, condition, c, 1, true, false)?;
                statements(p, f, body, c, depth + 1)?;
            }
            ValueStatement::CallNoValue {
                function,
                arguments,
                ..
            } => {
                let callee = p
                    .functions()
                    .get(function.0)
                    .filter(|v| v.id() == *function)
                    .and_then(|v| v.as_ordinary())
                    .ok_or_else(bad)?;
                if callee.return_type.is_some() || arguments.len() != callee.parameters.len() {
                    return Err(bad());
                }
                for (a, parameter) in arguments.iter().zip(&callee.parameters) {
                    if a.ty != ExprType::from(place(p, *function, Place::Parameter(*parameter))?) {
                        return Err(bad());
                    }
                    expression(p, f, a, c, 1, true, false)?;
                }
            }
            ValueStatement::OnError {
                target,
                function,
                arguments,
                ..
            } => {
                // Validate typed-HIR execution admission for on error compensation:
                // target must belong to the current function with a linear type,
                // callee must be an ordinary no-value function consuming target
                // at its unique linear parameter slot, and companion arguments
                // cannot evaluate Result values, trusted operations, or linear values.
                let target_ty = place(p, f, *target)?;
                if !p.is_linear_type(target_ty) {
                    return Err(bad());
                }
                let callee = p
                    .functions()
                    .get(function.0)
                    .filter(|v| v.id() == *function)
                    .and_then(|v| v.as_ordinary())
                    .ok_or_else(bad)?;
                if callee.return_type.is_some() || arguments.len() != callee.parameters.len() {
                    return Err(bad());
                }
                fn has_fallible_or_linear(
                    p: &hir::Program,
                    e: &TypedExpr,
                    check_linear: bool,
                ) -> bool {
                    if matches!(e.ty, ExprType::Result(_))
                        || matches!(e.kind, ExprKind::TrustedCall { .. })
                    {
                        return true;
                    }
                    if check_linear
                        && (matches!(e.ty, ExprType::Record(id) if p.is_linear_record(id))
                            || matches!(e.ty, ExprType::Resource(id) if p.is_linear_type(ValueType::Resource(id))))
                    {
                        return true;
                    }
                    match &e.kind {
                        ExprKind::ResultConstruct { payload, .. }
                        | ExprKind::Unary {
                            operand: payload, ..
                        } => has_fallible_or_linear(p, payload, check_linear),
                        ExprKind::RecordConstruct { fields, .. } => fields
                            .iter()
                            .any(|entry| has_fallible_or_linear(p, &entry.value, check_linear)),
                        ExprKind::IfValue {
                            condition,
                            then_value,
                            else_value,
                        } => {
                            has_fallible_or_linear(p, condition, check_linear)
                                || has_fallible_or_linear(p, then_value, check_linear)
                                || has_fallible_or_linear(p, else_value, check_linear)
                        }
                        ExprKind::Call { arguments, .. }
                        | ExprKind::TrustedCall { arguments, .. } => arguments
                            .iter()
                            .any(|arg| has_fallible_or_linear(p, arg, check_linear)),
                        ExprKind::Binary { left, right, .. } => {
                            has_fallible_or_linear(p, left, check_linear)
                                || has_fallible_or_linear(p, right, check_linear)
                        }
                        _ => false,
                    }
                }
                let mut linear_count = 0usize;
                for (a, parameter) in arguments.iter().zip(&callee.parameters) {
                    let param_ty = place(p, *function, Place::Parameter(*parameter))?;
                    if a.ty != ExprType::from(param_ty) || has_fallible_or_linear(p, a, false) {
                        return Err(bad());
                    }
                    if p.is_linear_type(param_ty) {
                        linear_count += 1;
                        let direct = match a.kind {
                            ExprKind::Local(id) => Some(Place::Local(id)),
                            ExprKind::Parameter(id) => Some(Place::Parameter(id)),
                            _ => None,
                        };
                        if direct != Some(*target) {
                            return Err(bad());
                        }
                    } else if has_fallible_or_linear(p, a, true) {
                        return Err(bad());
                    }
                    expression(p, f, a, c, 1, true, false)?;
                }
                if linear_count != 1 {
                    return Err(bad());
                }
            }
            ValueStatement::ReturnNoValue { .. }
            | ValueStatement::Continue { .. }
            | ValueStatement::Break { .. } => {}
        }
    }
    Ok(())
}
pub(super) fn program_shape(p: &hir::Program, c: &Context) -> Result<(), ExecutionError> {
    if p.result_types().len() > c.limits.tokens
        || p.result_types()
            .iter()
            .any(|r| r.depth > c.limits.traversal_depth)
    {
        return Err(ResourceFailure::limit("Result canonical type bounds", START).into());
    }
    p.validate_result_tables().map_err(|_| bad())?;
    if !p.resources.leaves.is_empty()
        && (p
            .records
            .iter()
            .any(|r| r.name.len() > c.limits.identifier_bytes)
            || p.fields
                .iter()
                .any(|f| f.name.len() > c.limits.identifier_bytes)
            || p.functions
                .iter()
                .any(|f| f.name().len() > c.limits.identifier_bytes)
            || p.locals
                .iter()
                .any(|l| l.name.len() > c.limits.identifier_bytes)
            || p.parameters
                .iter()
                .any(|p| p.name.len() > c.limits.identifier_bytes))
    {
        return Err(ResourceFailure::limit("resource identifier bytes", START).into());
    }
    if p.resources.leaves.len() > c.limits.tokens || p.resources.operations.len() > c.limits.tokens
    {
        return Err(bad());
    }
    if p.functions().len() > c.limits.tokens
        || p.locals().len() > c.limits.tokens
        || p.parameters().len() > c.limits.tokens
        || p.fields().len() > c.limits.tokens
        || p.ranges().len() > c.limits.tokens
        || p.records().len() > c.limits.tokens
    {
        return Err(bad());
    }
    let range_count = p.ranges().len();
    for (i, r) in p.ranges().iter().enumerate() {
        if r.id != hir::RangeTypeId(i) || r.min > r.max {
            return Err(bad());
        }
        if let Some(parent_id) = r.parent {
            if matches!(r.origin, hir::DeclarationOrigin::Catalog(_)) {
                return Err(bad());
            }
            let Some(parent) = p.ranges().get(parent_id.0).filter(|pr| pr.id == parent_id) else {
                return Err(bad());
            };
            if r.min < parent.min || r.max > parent.max {
                return Err(bad());
            }
            let mut cursor = Some(parent_id);
            let mut steps = 0usize;
            while let Some(current) = cursor {
                if current == r.id || steps >= range_count {
                    return Err(bad());
                }
                let Some(node) = p.ranges().get(current.0).filter(|pr| pr.id == current) else {
                    return Err(bad());
                };
                cursor = node.parent;
                steps += 1;
            }
        }
    }
    for (i, l) in p.locals().iter().enumerate() {
        if l.id != hir::LocalId(i)
            || p.functions()
                .get(l.function.0)
                .filter(|f| f.id() == l.function)
                .is_none()
        {
            return Err(bad());
        }
        ty(p, l.ty.into())?;
    }
    for (i, l) in p.parameters().iter().enumerate() {
        if l.id != hir::ParameterId(i)
            || p.functions()
                .get(l.function.0)
                .filter(|f| f.id() == l.function)
                .is_none()
        {
            return Err(bad());
        }
        match l.ty {
            hir::ParameterType::Value(t) => ty(p, t.into())?,
            hir::ParameterType::Range(r) => ty(p, ExprType::Range(r))?,
            hir::ParameterType::MutableRecord(r) => ty(p, ExprType::Record(r))?,
        }
    }
    for (i, f) in p.functions().iter().enumerate() {
        if f.id() != FunctionId(i) {
            return Err(bad());
        }
        if let Some(f) = f.as_ordinary() {
            for a in &f.parameters {
                place(p, f.id, Place::Parameter(*a))?;
            }
            if let Some(t) = f.return_type {
                ty(p, t.into())?;
            }
            statements(p, f.id, &f.body, c, 1)?;
        } else if let Some(f) = f.as_verified() {
            expression(p, f.id, &f.requires, c, 1, false, false)?;
            expression(p, f.id, &f.ensures, c, 1, false, false)?;
            // Retained proof operands are visited by record validation and the
            // authority comparison even though ordinary execution skips them.
            for statement in &f.body {
                expression(p, f.id, &statement.operand, c, 1, false, false)?;
            }
        }
    }
    if !p.resources.leaves.is_empty() || !p.result_types().is_empty() {
        p.resources
            .plans_bounded(p, c.limits.traversal_depth)
            .map_err(ExecutionError::from)?;
        let n = c
            .resource_nodes
            .get()
            .checked_add(
                p.functions.len()
                    + p.fields.len()
                    + p.records.len()
                    + p.locals.len()
                    + p.parameters.len()
                    + p.ranges.len()
                    + p.resources.leaves.len()
                    + p.resources.operations.len()
                    + p.result_types().len(),
            )
            .ok_or_else(|| {
                ExecutionError::from(ResourceFailure::limit(
                    "resource admission accounting",
                    START,
                ))
            })?;
        c.reserve_frontend(n, 0)?;
    }
    #[cfg(test)]
    RECORD_WALKS.with(|n| n.set(n.get() + 1));
    p.resources.validate(p).map_err(ExecutionError::from)?;
    p.validate_record_expressions_without_resources()
        .map_err(|_| bad())?;
    Ok(())
}

fn cleanup_holder_type(
    p: &hir::Program,
    function: hir::FunctionId,
    site: &crate::effects::custody::Site,
) -> Result<hir::ValueType, ExecutionError> {
    use crate::effects::custody::{Holder, Kind};
    match site.holder {
        Holder::Place(holder) if site.kind != Kind::CompletionRelease => place(p, function, holder),
        Holder::Invocation(id) if site.kind == Kind::CompletionRelease => {
            let catalog = p.trusted.as_ref().ok_or_else(bad)?;
            let operation = catalog.operation(id).ok_or_else(bad)?;
            if operation.class != crate::trusted::OperationClass::Completion
                || operation.parameter != Some(crate::trusted::Passing::Owned(catalog.sensor))
                || !catalog.granted(id)
                || !catalog.granted(catalog.resource.release)
            {
                return Err(bad());
            }
            Ok(hir::ValueType::Resource(catalog.sensor))
        }
        _ => Err(bad()),
    }
}

pub(super) fn cleanup_site_shape(
    p: &hir::Program,
    sites: &[crate::effects::custody::Site],
    summaries: &[crate::effects::EffectSet],
) -> Result<(), ExecutionError> {
    for (index, site) in sites.iter().enumerate() {
        let f = p
            .functions()
            .get(site.function.0)
            .filter(|f| f.id() == site.function)
            .and_then(|f| f.as_ordinary())
            .ok_or_else(bad)?;
        let effects = match site.plan {
            hir::resources::CleanupType::Record(id) => summaries.get(id.0).copied(),
            hir::resources::CleanupType::Resource(id) => p
                .trusted
                .as_ref()
                .filter(|c| c.sensor == id)
                .map(|c| c.resource.effects),
        };
        if cleanup_holder_type(p, f.id, site)? != site.plan.value_type()
            || effects != Some(site.effects)
            || site.effects == crate::effects::EffectSet::EMPTY
            || !site.effects.is_subset(f.effects.set())
            || site.origin.line == 0
            || site.origin.column == 0
            || site.origin.start > site.origin.end
            || p.resources
                .operations
                .iter()
                .any(|o| o.function == site.function)
            || index > 0 && sites[index - 1].order() >= site.order()
        {
            return Err(bad());
        }
    }
    Ok(())
}

pub(super) fn mir_shape(
    p: &hir::Program,
    m: &mir::MirProgram,
    c: &Context,
) -> Result<(), ExecutionError> {
    c.resource_nodes.set(0);
    if m.functions().len() > c.limits.tokens {
        return Err(bad());
    }
    for f in m.functions() {
        let definition = p
            .functions()
            .get(f.function().0)
            .filter(|v| v.id() == f.function())
            .and_then(|v| v.as_ordinary())
            .ok_or_else(bad)?;
        let holders = p.locals.len() + p.parameters.len() + usize::from(p.trusted.is_some());
        if f.cleanup_effect_sites.len() > c.limits.tokens.saturating_mul(holders) {
            return Err(ResourceFailure::limit("cleanup effect site count", START).into());
        }
        for site in &f.cleanup_effect_sites {
            let ty = cleanup_holder_type(p, f.function(), site)?;
            if site.function != f.function() || ty != site.plan.value_type() || p.is_linear_type(ty)
            {
                return Err(bad());
            }
        }
        if f.direct_effects.len() > c.limits.tokens {
            return Err(ResourceFailure::limit("direct effect sites", START).into());
        }
        for site in &f.direct_effects {
            let contract = site.callee.effects(p).ok_or_else(bad)?;
            if site.function != f.function() || site.effects != contract {
                return Err(bad());
            }
        }
        if f.blocks().len() > c.limits.tokens.checked_mul(4).ok_or_else(bad)? {
            return Err(bad());
        }
        if let Some(flow) = &f.temporaries {
            if flow.sites.len() > c.limits.tokens.saturating_mul(4)
                || flow.regions.len() > c.limits.tokens.saturating_mul(4)
                || flow.points.len() > flow.sites.len()
            {
                return Err(ResourceFailure::limit("temporary authority nodes", START).into());
            }
            let references = flow
                .sites
                .iter()
                .try_fold(0usize, |n, s| n.checked_add(s.children.len()))
                .and_then(|n| {
                    flow.regions
                        .iter()
                        .try_fold(n, |n, r| n.checked_add(r.roots.len()))
                });
            if flow.sites.len() > c.limits.tokens.saturating_mul(4)
                || flow.regions.len() > c.limits.tokens.saturating_mul(4)
                || flow.points.len() > flow.sites.len()
                || references.map_or(true, |n| n > c.limits.tokens.saturating_mul(8))
            {
                return Err(ResourceFailure::limit("temporary authority nodes", START).into());
            }
            for (i, region) in flow.regions.iter().enumerate() {
                if region.id.0 != i
                    || region.parent.is_some_and(|p| p.0 >= i)
                    || region.roots.len() > c.limits.tokens
                    || region.origin.kind != mir::OriginKind::TemporaryRegion
                    || region.retirement.kind != mir::OriginKind::TemporaryRetirement
                    || region.publication.kind != mir::OriginKind::DestinationPublication
                    || region.parent.is_none() != region.evaluation.is_some()
                    || region.evaluation.is_some_and(|n| n >= flow.evaluations)
                {
                    return Err(bad());
                }
                let mut parent = region.parent;
                let mut depth = 1usize;
                while let Some(id) = parent {
                    depth += 1;
                    if depth > c.limits.traversal_depth {
                        return Err(
                            ResourceFailure::limit("temporary region nesting", START).into()
                        );
                    }
                    parent = flow.regions.get(id.0).ok_or_else(bad)?.parent;
                }
                for (j, root) in region.roots.iter().enumerate() {
                    if region.roots[..j].contains(root)
                        || flow
                            .sites
                            .get(root.0)
                            .map_or(true, |s| s.region != region.id)
                    {
                        return Err(bad());
                    }
                }
            }
            for (i, site) in flow.sites.iter().enumerate() {
                ty(p, site.ty)?;
                if site.id.0 != i
                    || site.region.0 >= flow.regions.len()
                    || site.children.len() > c.limits.tokens
                    || site.origin.kind != mir::OriginKind::TemporaryCreation
                    || site.transfer.kind != mir::OriginKind::TemporaryTransfer
                    || site.cleanup.kind != mir::OriginKind::TemporaryCleanup
                    || site.plan.is_some_and(|r| {
                        site.ty != ExprType::from(r.value_type())
                            || p.is_linear_type(r.value_type())
                    })
                    || site
                        .result_plan
                        .is_some_and(|r| site.ty != ExprType::Result(r))
                    || matches!(site.ty, ExprType::Result(r) if site.result_plan != Some(r) || site.plan.is_some())
                {
                    return Err(bad());
                }
                for (j, child) in site.children.iter().enumerate() {
                    if child.0 <= i
                        || site.children[..j].contains(child)
                        || flow.sites.get(child.0).map_or(true, |s| {
                            s.region != site.region
                                && flow
                                    .regions
                                    .get(s.region.0)
                                    .map_or(true, |r| r.parent != Some(site.region))
                        })
                    {
                        return Err(bad());
                    }
                }
            }
            for (i, point) in flow.points.iter().enumerate() {
                if point.region.0 >= flow.regions.len()
                    || f.blocks()
                        .nth(point.block.0)
                        .map_or(true, |(_, b)| point.statement > b.statements().len())
                    || point.site.is_some_and(|id| {
                        flow.sites
                            .get(id.0)
                            .map_or(true, |s| s.region != point.region)
                    })
                    || flow.points[..i]
                        .iter()
                        .any(|p| p.block == point.block && p.statement == point.statement)
                {
                    return Err(bad());
                }
            }
        }
        // Verify that no linear parameter, return value, or local ever enters
        // implicit MIR scope-exit cleanup metadata.
        if let Some(flow) = &f.cleanup {
            if flow.scopes.len() > c.limits.tokens
                || flow.blocks.len() > c.limits.tokens.saturating_mul(4)
                || flow.parameters.len() > c.limits.tokens
                || (flow.protected_return
                    && definition
                        .return_type
                        .is_some_and(|ret_ty| p.is_linear_type(ret_ty)))
            {
                return Err(bad());
            }
            for param in &flow.parameters {
                if p.is_linear_type(place(p, f.function(), Place::Parameter(*param))?) {
                    return Err(bad());
                }
            }
            for scope in &flow.scopes {
                if scope.owners.len() > c.limits.tokens {
                    return Err(bad());
                }
                for owner in &scope.owners {
                    if p.is_linear_type(place(p, f.function(), Place::Local(*owner))?) {
                        return Err(bad());
                    }
                }
            }
            for block in &flow.blocks {
                if block.initialize.len() > c.limits.tokens
                    || block.exit.len() > c.limits.traversal_depth
                {
                    return Err(bad());
                }
                for init in &block.initialize {
                    if p.is_linear_type(place(p, f.function(), Place::Local(init.local))?) {
                        return Err(bad());
                    }
                }
            }
        }
        for (_, b) in f.blocks() {
            if b.statements().len() > c.limits.tokens {
                return Err(bad());
            }
            for s in b.statements() {
                let value = match s {
                    mir::Statement::BindResult {
                        result, tag, local, ..
                    } => {
                        if Some(place(p, f.function(), Place::Local(*local))?)
                            != p.result_payload(*result, *tag)
                        {
                            return Err(bad());
                        }
                        continue;
                    }
                    mir::Statement::CallNoValue {
                        function,
                        arguments,
                        ..
                    } => {
                        let callee = p
                            .functions()
                            .get(function.0)
                            .filter(|v| v.id() == *function)
                            .and_then(|v| v.as_ordinary())
                            .ok_or_else(bad)?;
                        if arguments.len() != callee.parameters.len()
                            || callee.return_type.is_some()
                        {
                            return Err(bad());
                        }
                        for a in arguments {
                            expression(p, f.function(), a, c, 1, true, false)?;
                        }
                        continue;
                    }
                    mir::Statement::Let { initializer, .. } => initializer,
                    mir::Statement::ReplaceOwned {
                        local,
                        record,
                        cleanup_plan,
                        value,
                        ..
                    } => {
                        if p.is_linear_record(*record)
                            || p.is_linear_type(place(p, f.function(), Place::Local(*local))?)
                            || cleanup_plan.is_some_and(|id| p.is_linear_record(id))
                        {
                            return Err(bad());
                        }
                        value
                    }
                    mir::Statement::Assign { value, .. }
                    | mir::Statement::CopyFieldAssign { value, .. }
                    | mir::Statement::CopyReferenceFieldAssign { value, .. }
                    | mir::Statement::DerefAssign { value, .. } => value,
                };
                expression(p, f.function(), value, c, 1, true, false)?;
            }
            match b.terminator() {
                mir::Terminator::Propagate {
                    operation,
                    local,
                    owning_scope,
                    initializer,
                    span,
                    ..
                } => {
                    operation
                        .validate(p, f.function(), *local, initializer, *span)
                        .map_err(|_| bad())?;
                    if f.cleanup
                        .as_ref()
                        .is_some_and(|flow| flow.scopes.get(*owning_scope).is_none())
                    {
                        return Err(bad());
                    }
                    expression(p, f.function(), initializer, c, 1, true, false)?;
                }
                mir::Terminator::ForwardError { operation } => {
                    if definition.return_type != Some(ValueType::Result(operation.outer))
                        || p.result_payload(operation.inner, hir::ResultTag::Error)
                            != Some(operation.failure)
                        || p.result_payload(operation.outer, hir::ResultTag::Error)
                            != Some(operation.failure)
                    {
                        return Err(bad());
                    }
                }
                mir::Terminator::Match {
                    result, scrutinee, ..
                } => {
                    if scrutinee.ty != ExprType::Result(*result) {
                        return Err(bad());
                    }
                    expression(p, f.function(), scrutinee, c, 1, true, false)?;
                }
                mir::Terminator::Branch { condition, .. } => {
                    expression(p, f.function(), condition, c, 1, true, false)?;
                }
                mir::Terminator::Return { value } => {
                    if definition.return_type.map(ExprType::from) != Some(value.ty) {
                        return Err(bad());
                    }
                    expression(p, f.function(), value, c, 1, true, false)?;
                }
                mir::Terminator::ReturnNoValue if definition.return_type.is_some() => {
                    return Err(bad())
                }
                _ => {}
            }
        }
    }
    Ok(())
}
