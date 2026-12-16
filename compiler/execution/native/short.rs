//! Sealed-plan selector for the exact `short` closure.
//!
//! This binds source identities for later direct generation. It neither
//! constructs a plan seal nor chooses runtime branches, cuts, events, or
//! semantic values. The equality is And's direct right operand; its zero
//! literal remains an operand of that equality and is never attached to And.
use super::plan::{NativePlanV1, PlanRole, ValidatedPlan};
use crate::{
    ast::BinaryOp,
    hir::{ExprKind, ExprType, FunctionId, RangeTypeId},
    mir::Terminator,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sites {
    pub(super) root_entry: usize,
    pub(super) root_return: usize,
    pub(super) and: usize,
    pub(super) left_false: usize,
    pub(super) equality: usize,
    pub(super) step_call: usize,
    pub(super) step_argument: usize,
    pub(super) zero_literal: usize,
    pub(super) step_entry: usize,
    pub(super) step_return: usize,
    pub(super) step_subtract: usize,
    pub(super) step_parameter: usize,
    pub(super) step_minus_three: usize,
}

/// Direct source pieces for the approved short-circuit and its deliberately
/// reached RHS control. These are not an entry point or a runtime trace: the
/// generated caller must interleave the independently validated cuts, actual
/// slot transitions, control edges, events, and terminal handling.
pub(super) struct SemanticPieces {
    pub(super) left_false: String,
    pub(super) and_branch: String,
    pub(super) argument: String,
    pub(super) call: String,
    pub(super) call_result: String,
    pub(super) zero_literal: String,
    pub(super) equality: String,
    pub(super) step_parameter: String,
    pub(super) step_minus_three: String,
    pub(super) step_subtract: String,
    pub(super) step_trap: String,
}

/// Source-derived candidate limits for the separately bound, actually
/// executed RHS fault control. This is not a validated view, an observed
/// outcome, or permission to enter a native product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RhsControlLimitsProposal {
    pub(super) fuel: u64,
    pub(super) call_depth: u32,
    pub(super) expression_depth: u32,
    pub(super) storage: u64,
    pub(super) slots: u32,
    pub(super) events: u32,
}

pub(super) fn rhs_control_limits_proposal<'p, 'a>(
    validated: &ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<RhsControlLimitsProposal, &'static str> {
    product
        .require_entry(validated, super::plan::ProductEntry::ShortRhsControl)
        .map_err(|_| "wrong RHS control association")?;
    let sites = select(validated)?;
    let plan = validated.plan();
    // Written order is original-MIR control flow through the actual trap;
    // equality's second operand is structurally admitted but not reached.
    let reached = [
        sites.root_entry,
        sites.root_return,
        sites.and,
        sites.left_false,
        sites.equality,
        sites.step_call,
        sites.step_argument,
        sites.step_entry,
        sites.step_return,
        sites.step_subtract,
        sites.step_parameter,
        sites.step_minus_three,
    ];
    for (index, operation) in reached.iter().enumerate() {
        if reached[..index].contains(operation) {
            return Err("duplicate RHS operation");
        }
    }
    let mut fuel = 0u64;
    let mut expression_depth = 0u32;
    for operation in reached {
        let facts = plan
            .operations
            .get(operation)
            .and_then(|op| op.facts.as_ref())
            .ok_or("missing RHS facts")?;
        fuel = fuel
            .checked_add(u64::from(facts.fuel_charge))
            .ok_or("RHS fuel overflow")?;
        expression_depth = expression_depth.max(u32::from(facts.structural_depth));
    }
    let relation = super::plan::contained_relationship(
        plan,
        sites.step_call,
        sites.step_call,
        sites.step_entry,
        None,
    )
    .map_err(|_| "missing RHS callee relation")?;
    if !super::plan::relationship_matches(plan, relation) {
        return Err("wrong RHS callee relation");
    }
    let call_depth = u32::try_from(plan.functions.len()).map_err(|_| "RHS call depth overflow")?;
    let geometry = super::geometry::short_forced_rhs(plan).map_err(|_| "missing RHS geometry")?;
    super::validate::short_forced_rhs_geometry(plan, &geometry)
        .map_err(|_| "invalid RHS geometry")?;
    let storage = geometry.maximum_attempted();
    // Reconcile the independently source-derived occurrence ordering and
    // arithmetic prediction before constructing the control invocation. This
    // remains a proposal, not a record of execution or a product authority.
    let prediction = super::geometry::short_rhs_control_prediction(plan)
        .map_err(|_| "invalid RHS control prediction")?;
    if prediction.reached != reached
        || prediction.fuel != fuel
        || prediction.call_depth != call_depth
        || prediction.expression_depth != expression_depth
        || prediction.storage != storage
        || prediction.slot_capacity != 16
        || prediction.event_capacity != 16_384
        || prediction.trap != 1002
    {
        return Err("RHS control prediction disagrees");
    }
    if fuel != 12
        || call_depth != 2
        || expression_depth != 4
        || storage != 1288
        || geometry.current() != 1288
    {
        return Err("RHS source-bound limits mismatch");
    }
    Ok(RhsControlLimitsProposal {
        fuel,
        call_depth,
        expression_depth,
        storage,
        slots: 16,
        events: 16_384,
    })
}

/// Resolve the exact failed-cut suffix of a sealed short plan. This is a
/// source-generation lookup only: the emitted branch must supply the actual
/// attempted cut values, live activation IDs and retained queue state. A
/// proposed plan or a duplicate suffix cannot authorize a failure path.
pub(super) fn limit_suffix_index(
    validated: &ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
) -> Result<usize, &'static str> {
    use super::plan::EventKind;
    let plan = validated.plan();
    let _ = select(validated)?;
    let cut = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing failed short cut")?;
    if cut.kind != EventKind::Cut {
        return Err("not a short cut");
    }
    let kind = cut.cut.ok_or("missing short cut kind")?;
    let mut matches = plan
        .limit_suffixes
        .iter()
        .enumerate()
        .filter(|(_, suffix)| {
            suffix.operation == operation
                && suffix.cut_template_index == template_index
                && suffix.cut == kind
        });
    let index = matches
        .next()
        .map(|(index, _)| index)
        .ok_or("missing short limit suffix")?;
    if matches.next().is_some() {
        return Err("ambiguous short limit suffix");
    }
    Ok(index)
}

fn only(
    plan: &NativePlanV1<'_>,
    function: FunctionId,
    role: PlanRole,
) -> Result<usize, &'static str> {
    let mut rows = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == function && op.block.0 == 0 && op.role == role);
    let first = rows
        .next()
        .map(|(index, _)| index)
        .ok_or("missing short operation")?;
    if rows.next().is_some() {
        return Err("ambiguous short operation");
    }
    Ok(first)
}

fn operand(plan: &NativePlanV1<'_>, parent: usize, ordinal: usize) -> Result<usize, &'static str> {
    let relationship = super::plan::operand_relationship(plan, parent, ordinal)
        .map_err(|_| "invalid short operand")?;
    if !super::plan::relationship_matches(plan, relationship) {
        return Err("unvalidated short operand relationship");
    }
    usize::try_from(relationship.operation).map_err(|_| "short operation overflow")
}

/// Evaluate only bounded compile-time constant packing from an already sealed
/// template. No dynamic carrier/work value is read or fabricated here.
pub(super) fn packed_constant(value: &super::plan::EventOperand) -> Result<u64, &'static str> {
    use super::plan::EventOperand;
    fn inner(value: &EventOperand, depth: usize) -> Result<u64, &'static str> {
        if depth > 4 {
            return Err("packed constant depth");
        }
        match value {
            EventOperand::Constant(value) => Ok(*value),
            EventOperand::Pack32(low, high) => {
                let (low, high) = (inner(low, depth + 1)?, inner(high, depth + 1)?);
                if low > u64::from(u32::MAX) || high > u64::from(u32::MAX) {
                    return Err("packed constant overflow");
                }
                Ok(low | (high << 32))
            }
            EventOperand::Pack16(low, high) => {
                let (low, high) = (inner(low, depth + 1)?, inner(high, depth + 1)?);
                if low > u64::from(u16::MAX) || high > u64::from(u16::MAX) {
                    return Err("packed constant overflow");
                }
                Ok(low | (high << 16))
            }
            EventOperand::Pack32_16_16(low, middle, high) => {
                let (low, middle, high) = (
                    inner(low, depth + 1)?,
                    inner(middle, depth + 1)?,
                    inner(high, depth + 1)?,
                );
                if low > u64::from(u32::MAX)
                    || middle > u64::from(u16::MAX)
                    || high > u64::from(u16::MAX)
                {
                    return Err("packed constant overflow");
                }
                Ok(low | (middle << 32) | (high << 48))
            }
            _ => Err("dynamic event value is not a constant"),
        }
    }
    inner(value, 0)
}

/// Recover the fixed ACT_ENTER payloads from an exact plan relation and verify
/// the template's constants. The dynamic parent/child activation IDs remain
/// actual generated runtime values and are separately checked by replay.
pub(super) fn activation_enter_constants(
    validated: &ValidatedPlan<'_, '_>,
    operation: usize,
    incoming: super::plan::ReachRelationship,
    template_index: usize,
) -> Result<(u64, u64), &'static str> {
    use super::plan::{EventKind, EventOperand, SlotRole};
    let plan = validated.plan();
    let op = plan
        .operations
        .get(operation)
        .ok_or("missing activation operation")?;
    let step = op
        .facts
        .as_ref()
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing activation template")?;
    if op.role != PlanRole::Entry
        || incoming.operation as usize != operation
        || !super::plan::relationship_matches(plan, incoming)
        || step.kind != EventKind::ActivationEnter
        || !matches!(&step.subject, EventOperand::ActivationId)
    {
        return Err("activation relationship mismatch");
    }
    let function = u32::try_from(op.function.0).map_err(|_| "function identity overflow")?;
    let (site, continuation, argc, result) = if incoming.parent_operation == u32::MAX {
        if incoming.producer_operation != u32::MAX
            || incoming.continuation_operation != u32::MAX
            || op.function != plan.root
        {
            return Err("invalid root activation");
        }
        (u32::MAX, u32::MAX, 0u16, u16::MAX)
    } else {
        if incoming.parent_operation != incoming.producer_operation
            || incoming.parent_operation != incoming.continuation_operation
            || incoming.operand_ordinal != u16::MAX
            || incoming.parent_operand_arity != 0
        {
            return Err("invalid callee activation");
        }
        let call = plan
            .operations
            .get(incoming.parent_operation as usize)
            .ok_or("missing calling operation")?;
        let Some(ExprKind::Call {
            function: callee,
            arguments,
        }) = call.expression.as_ref().map(|expr| &expr.kind)
        else {
            return Err("callee producer is not a call");
        };
        if *callee != op.function || arguments.len() > 1 {
            return Err("callee identity mismatch");
        }
        let facts = call.facts.as_ref().ok_or("missing call facts")?;
        let mut slots = facts.slots.iter().filter(|slot| {
            slot.operation == incoming.parent_operation as usize
                && slot.owner_function == call.function
                && slot.subject == incoming.parent_operation
                && slot.role == SlotRole::CallResult
                && slot.color < 16
        });
        let color = slots.next().ok_or("missing call-result site")?.color;
        if slots.next().is_some() {
            return Err("ambiguous call-result site");
        }
        (
            incoming.parent_operation,
            incoming.continuation_operation,
            u16::try_from(arguments.len()).map_err(|_| "argument count overflow")?,
            color,
        )
    };
    let first = u64::from(function) | (u64::from(site) << 32);
    let second = u64::from(continuation) | (u64::from(argc) << 32) | (u64::from(result) << 48);
    if packed_constant(&step.payload0)? != first || packed_constant(&step.payload1)? != second {
        return Err("activation payload mismatch");
    }
    Ok((first, second))
}

/// Select only the approved 13-operation closure after complete plan sealing.
/// All paths, including the deliberately reached RHS control, must be
/// described by validated facts before either backend may compose a root.
pub(super) fn select(validated: &ValidatedPlan<'_, '_>) -> Result<Sites, &'static str> {
    let plan = validated.plan();
    let root = FunctionId(4);
    let step = FunctionId(1);
    if plan.root != root
        || plan.functions.len() != 2
        || plan.operations.len() != 13
        || plan.functions[0].id != root
        || plan.functions[1].id != step
        || plan.association.is_none()
        || plan.maxima.is_none()
        || plan.geometry.is_empty()
    {
        return Err("not a complete short closure");
    }
    for function in &plan.functions {
        if function.entry.0 != 0
            || function.blocks.len() != 1
            || function.blocks[0].id.0 != 0
            || !function.blocks[0].statements.is_empty()
            || !matches!(&function.blocks[0].terminator, Terminator::Return { .. })
        {
            return Err("short function block mismatch");
        }
    }
    if plan.operations.iter().any(|op| {
        op.facts
            .as_ref()
            .map_or(true, |facts| facts.template.is_empty())
    }) {
        return Err("missing short operation facts");
    }
    let root_entry = only(plan, root, PlanRole::Entry)?;
    let root_return = only(plan, root, PlanRole::Terminator)?;
    let and = operand(plan, root_return, 0)?;
    let left_false = operand(plan, and, 0)?;
    let equality = operand(plan, and, 1)?;
    let step_call = operand(plan, equality, 0)?;
    let zero_literal = operand(plan, equality, 1)?;
    let step_argument = operand(plan, step_call, 0)?;
    let step_entry = only(plan, step, PlanRole::Entry)?;
    let step_return = only(plan, step, PlanRole::Terminator)?;
    let step_subtract = operand(plan, step_return, 0)?;
    let step_parameter = operand(plan, step_subtract, 0)?;
    let step_minus_three = operand(plan, step_subtract, 1)?;
    let call_entry =
        super::plan::contained_relationship(plan, step_call, step_call, step_entry, None)
            .map_err(|_| "invalid short callee relationship")?;
    if !super::plan::relationship_matches(plan, call_entry) {
        return Err("short callee association");
    }

    let expression = |index: usize| {
        plan.operations
            .get(index)
            .and_then(|op| op.expression.as_ref())
    };
    if !matches!(expression(and), Some(expr) if expr.ty == ExprType::Bool &&
            matches!(&expr.kind, ExprKind::Binary { op: BinaryOp::And, .. }))
        || !matches!(expression(left_false), Some(expr) if expr.ty == ExprType::Bool &&
            matches!(&expr.kind, ExprKind::BoolLiteral(false)))
        || !matches!(expression(equality), Some(expr) if expr.ty == ExprType::Bool &&
            matches!(&expr.kind, ExprKind::Binary { op: BinaryOp::Equal, .. }))
        || !matches!(expression(step_call), Some(expr) if expr.ty == ExprType::Range(RangeTypeId(0)) &&
            matches!(&expr.kind, ExprKind::Call { function, arguments } if *function == step && arguments.len() == 1))
        || !matches!(expression(step_argument), Some(expr) if expr.ty == ExprType::Range(RangeTypeId(0)) &&
            matches!(&expr.kind, ExprKind::FormedRangeLiteral(999)))
        || !matches!(expression(zero_literal), Some(expr) if expr.ty == ExprType::IntegerLiteral &&
            matches!(&expr.kind, ExprKind::IntegerLiteral(0)))
        || !matches!(expression(step_subtract), Some(expr) if expr.ty == ExprType::Range(RangeTypeId(0)) &&
            matches!(&expr.kind, ExprKind::Binary { op: BinaryOp::Subtract, .. }))
        || !matches!(expression(step_parameter), Some(expr) if expr.ty == ExprType::Range(RangeTypeId(0)) &&
            matches!(&expr.kind, ExprKind::Parameter(id) if id.0 == 0))
        || !matches!(expression(step_minus_three), Some(expr) if expr.ty == ExprType::IntegerLiteral &&
            matches!(&expr.kind, ExprKind::IntegerLiteral(-3)))
    {
        return Err("short approved expression mismatch");
    }
    if let Terminator::Return { value } = &plan.functions[0].blocks[0].terminator {
        if Some(value) != expression(and) {
            return Err("short root MIR mismatch");
        }
    }
    if let Terminator::Return { value } = &plan.functions[1].blocks[0].terminator {
        if Some(value) != expression(step_subtract) {
            return Err("short callee MIR mismatch");
        }
    }
    Ok(Sites {
        root_entry,
        root_return,
        and,
        left_false,
        equality,
        step_call,
        step_argument,
        zero_literal,
        step_entry,
        step_return,
        step_subtract,
        step_parameter,
        step_minus_three,
    })
}
