//! Exact operation binding for the straight-line `wide_trap` closure.
//!
//! This selector does not create or validate a plan, describe execution
//! history, or authorize an entry. The complete sealed plan must already
//! contain independently checked geometry, occurrence templates and slots.
use super::plan::{NativePlanV1, PlanRole, ValidatedPlan};
use crate::{
    ast::BinaryOp,
    hir::{ExprKind, ExprType},
    mir::Terminator,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sites {
    pub(super) root_entry: usize,
    pub(super) root_return: usize,
    pub(super) binary: usize,
    pub(super) call: usize,
    pub(super) right: usize,
    pub(super) seed_entry: usize,
    pub(super) seed_return: usize,
    pub(super) seed_literal: usize,
}

/// Ordered semantic instructions for the two functions. The surrounding
/// lowering must interleave the independently validated event, storage,
/// activation, transfer and terminal transitions; concatenating these pieces
/// is not a valid native entry or a permitted execution history.
pub(super) struct SemanticPieces {
    pub(super) seed_literal: String,
    pub(super) call: String,
    pub(super) call_value: String,
    pub(super) right_literal: String,
    pub(super) subtraction: String,
    pub(super) trap_operand: String,
}

/// Resolve one unique wide first-failed-cut suffix from the sealed plan.
/// Runtime meter values, actual activation ancestry, terminal origin and
/// queue/census state must still come from the generated path itself.
pub(super) fn limit_suffix_index(
    validated: &ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
) -> Result<usize, &'static str> {
    use super::plan::EventKind;
    let _ = select(validated)?;
    let plan = validated.plan();
    let cut = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing wide failed cut")?;
    if cut.kind != EventKind::Cut {
        return Err("not a wide cut");
    }
    let kind = cut.cut.ok_or("missing wide cut kind")?;
    let mut rows = plan
        .limit_suffixes
        .iter()
        .enumerate()
        .filter(|(_, suffix)| {
            suffix.operation == operation
                && suffix.cut_template_index == template_index
                && suffix.cut == kind
        });
    let index = rows
        .next()
        .map(|(index, _)| index)
        .ok_or("missing wide limit suffix")?;
    if rows.next().is_some() {
        return Err("ambiguous wide limit suffix");
    }
    Ok(index)
}

fn only(plan: &NativePlanV1<'_>, function: usize, role: PlanRole) -> Result<usize, &'static str> {
    let mut found = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function.0 == function && op.block.0 == 0 && op.role == role);
    let index = found
        .next()
        .map(|(index, _)| index)
        .ok_or("missing wide operation")?;
    if found.next().is_some() {
        return Err("ambiguous wide operation");
    }
    Ok(index)
}

/// Binds the exact two-function approved MIR closure to its plan operations.
/// No operand value, branch, event, limit decision, or expected outcome is
/// constructed here. A validated plan is a prerequisite, not an output.
pub(super) fn select(validated: &ValidatedPlan<'_, '_>) -> Result<Sites, &'static str> {
    let plan = validated.plan();
    if plan.root.0 != 6
        || plan.functions.len() != 2
        || plan.operations.len() != 8
        || plan.functions[0].id.0 != 6
        || plan.functions[1].id.0 != 5
        || plan.association.is_none()
        || plan.maxima.is_none()
        || plan.geometry.is_empty()
    {
        return Err("not a complete wide closure");
    }
    for function in &plan.functions {
        if function.entry.0 != 0
            || function.blocks.len() != 1
            || function.blocks[0].id.0 != 0
            || !function.blocks[0].statements.is_empty()
            || !matches!(&function.blocks[0].terminator, Terminator::Return { .. })
        {
            return Err("wide block mismatch");
        }
    }
    if plan.operations.iter().any(|op| {
        op.facts
            .as_ref()
            .map_or(true, |facts| facts.template.is_empty())
    }) {
        return Err("missing wide operation facts");
    }
    let root_entry = only(plan, 6, PlanRole::Entry)?;
    let root_return = only(plan, 6, PlanRole::Terminator)?;
    let seed_entry = only(plan, 5, PlanRole::Entry)?;
    let seed_return = only(plan, 5, PlanRole::Terminator)?;
    let [binary] = plan.operations[root_return].children.as_slice() else {
        return Err("wide return operand");
    };
    let binary_op = plan.operations.get(*binary).ok_or("wide binary missing")?;
    if binary_op.function.0 != 6 || binary_op.role != PlanRole::Expression {
        return Err("wide binary owner");
    }
    let Some(binary_expr) = binary_op.expression.as_ref() else {
        return Err("wide binary expression");
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &binary_expr.kind
    else {
        return Err("wide binary kind");
    };
    if binary_expr.ty != ExprType::Range(crate::hir::RangeTypeId(2)) {
        return Err("wide binary range");
    }
    let [call, right_op] = binary_op.children.as_slice() else {
        return Err("wide binary operands");
    };
    let call_op = plan.operations.get(*call).ok_or("wide call missing")?;
    let rhs_op = plan.operations.get(*right_op).ok_or("wide right missing")?;
    if call_op.function.0 != 6
        || rhs_op.function.0 != 6
        || call_op.role != PlanRole::Expression
        || rhs_op.role != PlanRole::Expression
        || call_op.expression.as_ref() != Some(left.as_ref())
        || rhs_op.expression.as_ref() != Some(right.as_ref())
        || !call_op.children.is_empty()
        || !rhs_op.children.is_empty()
    {
        return Err("wide operand identity");
    }
    if !matches!(&left.kind, ExprKind::Call { function, arguments } if function.0 == 5 && arguments.is_empty())
        || left.ty != ExprType::Range(crate::hir::RangeTypeId(2))
        || !matches!(&right.kind, ExprKind::IntegerLiteral(1))
        || right.ty != ExprType::IntegerLiteral
    {
        return Err("wide operand kind");
    }
    let [seed_literal] = plan.operations[seed_return].children.as_slice() else {
        return Err("wide seed return operand");
    };
    let seed_op = plan
        .operations
        .get(*seed_literal)
        .ok_or("wide seed literal missing")?;
    if seed_op.function.0 != 5
        || seed_op.role != PlanRole::Expression
        || !seed_op.children.is_empty()
        || !matches!(seed_op.expression.as_ref(), Some(expr)
            if expr.ty == ExprType::Range(crate::hir::RangeTypeId(2)) && matches!(&expr.kind, ExprKind::FormedRangeLiteral(value) if *value == i64::MIN))
    {
        return Err("wide seed literal mismatch");
    }
    if let Terminator::Return { value } = &plan.functions[0].blocks[0].terminator {
        if value != binary_expr {
            return Err("wide root MIR correspondence");
        }
    }
    if let Terminator::Return { value } = &plan.functions[1].blocks[0].terminator {
        if Some(value) != seed_op.expression.as_ref() {
            return Err("wide seed MIR correspondence");
        }
    }
    Ok(Sites {
        root_entry,
        root_return,
        binary: *binary,
        call: *call,
        right: *right_op,
        seed_entry,
        seed_return,
        seed_literal: *seed_literal,
    })
}
