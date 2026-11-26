//! Carrier templates for the original compute loop's two arms and its join.

use super::{
    finish_template, scalar_leaf_rows, template_base, ActivationSource, Completion,
    CompletionDisposition, CompletionTarget, CutKind, EventCondition, EventKind, EventOperand,
    ExitTarget, GenerationRule, LifetimeExit, LifetimeExitKind, LifetimePath, LimitSuffix,
    NativePlanV1, OperationFacts, PlanRole, Publication, Responsibility, SlotAction, SlotRole,
    SlotSite, SlotValueKind, SuspensionReason, TemplateAssembly, TemplateStep, Transfer,
    NO_OPERAND, NO_OPERATION,
};
use crate::{
    ast::BinaryOp,
    execution::{contract::Contract, ExecutionError},
    hir::{ExprKind, ExprType, FieldId, FunctionId, LocalId, Place, RangeTypeId, RecordId},
    mir::{Statement, Terminator},
};
use EventCondition::{Always, OnFailure, OnSuccess};
use EventKind::{
    ActivationLeave, Cut, LimitStop, OpComplete, OpReached, OpSuspend, SlotWrite, Terminal,
};
use EventOperand as O;

type Colors = [Option<u16>; 40];

const COMPUTE: FunctionId = FunctionId(2);
const ENTRY: usize = 0;
const STATE: usize = 1;
const NEXT: usize = 8;
const RAW: u32 = 0xffff_fffd;
const IDS: [usize; 10] = [17, 18, 20, 21, 22, 23, 25, 26, 27, 28];

pub(in crate::execution::native) struct AssignmentOperations {
    pub(in crate::execution::native) facts: [(usize, OperationFacts); 10],
    pub(in crate::execution::native) suffixes: Vec<LimitSuffix>,
}

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 compute loop assignment operation facts")
}

fn c(n: impl Into<u64>) -> O {
    O::Constant(n.into())
}

fn color(colors: &Colors, op: usize) -> Result<u16, ExecutionError> {
    colors
        .get(op)
        .copied()
        .flatten()
        .filter(|row| *row < 16)
        .ok_or_else(invalid)
}

#[derive(Clone, Copy)]
pub(super) enum AssignmentOperandKind {
    Local,
    Field(u32),
    Literal(i64),
    Subtract,
}

#[derive(Clone, Copy)]
pub(super) struct AssignmentOperand {
    pub(super) reach: super::ReachRelationship,
    pub(super) nominal: u32,
    pub(super) kind: AssignmentOperandKind,
}

#[derive(Clone, Copy)]
pub(super) struct AssignmentFamily {
    pub(super) operation: usize,
    pub(super) field: u32,
    pub(super) successor: super::ReachRelationship,
    pub(super) rhs: AssignmentOperand,
    pub(super) operands: Option<[AssignmentOperand; 2]>,
}

#[derive(Clone, Copy)]
pub(super) struct AssignmentSource {
    pub(super) state: usize,
    pub(super) next: usize,
    pub(super) families: [AssignmentFamily; 3],
}

impl AssignmentSource {
    pub(super) fn operations(&self) -> [usize; 10] {
        let [a, b, c] = &self.families;
        let (Some([bl, br]), Some([cl, cr])) = (&b.operands, &c.operands) else {
            unreachable!("original assignment-family source shape");
        };
        [
            a.operation,
            a.rhs.reach.operation as usize,
            b.operation,
            b.rhs.reach.operation as usize,
            bl.reach.operation as usize,
            br.reach.operation as usize,
            c.operation,
            c.rhs.reach.operation as usize,
            cl.reach.operation as usize,
            cr.reach.operation as usize,
        ]
    }
}

fn exact_relationship(
    plan: &NativePlanV1<'_>,
    expected: super::ReachRelationship,
    work: super::super::validate::SourceWork<'_>,
) -> Result<super::ReachRelationship, ExecutionError> {
    let mut count = 0;
    for relation in &plan.relationships {
        work(1)?;
        count += usize::from(*relation == expected);
    }
    if count != 1 {
        return Err(invalid());
    }
    Ok(expected)
}

fn source_operand(
    plan: &NativePlanV1<'_>,
    parent: usize,
    ordinal: usize,
    arity: usize,
    original: &crate::hir::TypedExpr,
    work: super::super::validate::SourceWork<'_>,
) -> Result<AssignmentOperand, ExecutionError> {
    use super::super::validate;
    work(1)?;
    let candidate = plan.operations.get(parent).ok_or_else(invalid)?;
    if candidate.children.len() != arity {
        return Err(invalid());
    }
    let index = *candidate.children.get(ordinal).ok_or_else(invalid)?;
    let child = plan.operations.get(index).ok_or_else(invalid)?;
    let proposed = child.expression.as_ref().ok_or_else(invalid)?;
    if child.role != PlanRole::Expression
        || (child.function, child.block, child.statement)
            != (candidate.function, candidate.block, candidate.statement)
        || child.origin != original.span
        || !validate::expression_matches(proposed, original, work)?
    {
        return Err(invalid());
    }
    let (nominal, kind) = match (&original.kind, original.ty) {
        (ExprKind::Local(LocalId(1)), ExprType::Range(RangeTypeId(0))) => {
            (0, AssignmentOperandKind::Local)
        }
        (
            ExprKind::CopyFieldRead {
                owner: Place::Local(LocalId(0)),
                record: RecordId(0),
                field: FieldId(1),
            },
            ExprType::Range(RangeTypeId(1)),
        ) => (1, AssignmentOperandKind::Field(1)),
        (ExprKind::IntegerLiteral(value @ 1), ExprType::IntegerLiteral) => {
            (RAW, AssignmentOperandKind::Literal(*value))
        }
        (
            ExprKind::Binary {
                op: BinaryOp::Subtract,
                ..
            },
            ExprType::Range(RangeTypeId(nominal @ (0 | 1))),
        ) => (nominal as u32, AssignmentOperandKind::Subtract),
        _ => return Err(invalid()),
    };
    let parent_id = u32::try_from(parent).map_err(|_| invalid())?;
    let reach = exact_relationship(
        plan,
        super::ReachRelationship {
            operation: u32::try_from(index).map_err(|_| invalid())?,
            parent_operation: parent_id,
            operand_ordinal: u16::try_from(ordinal).map_err(|_| invalid())?,
            parent_operand_arity: u16::try_from(arity).map_err(|_| invalid())?,
            continuation_operation: parent_id,
            producer_operation: parent_id,
            selected_target: None,
        },
        work,
    )?;
    Ok(AssignmentOperand {
        reach,
        nominal,
        kind,
    })
}

fn source_family(
    plan: &NativePlanV1<'_>,
    root: &crate::mir::MirFunction,
    entry: usize,
    block: crate::mir::BasicBlockId,
    work: super::super::validate::SourceWork<'_>,
) -> Result<(AssignmentFamily, crate::mir::BasicBlockId), ExecutionError> {
    use super::super::validate;
    let source = validate::source_block(root, block, work)?;
    work(1)?;
    let [Statement::CopyFieldAssign {
        owner: LocalId(0),
        record: RecordId(0),
        field: FieldId(field @ (0 | 1)),
        value,
        span,
        ..
    }] = source.statements()
    else {
        return Err(invalid());
    };
    let Terminator::Goto { target } = source.terminator() else {
        return Err(invalid());
    };
    let candidate = |role, position| {
        validate::unique_source_operation(plan, work, |op| {
            Ok(op.function == COMPUTE
                && op.block == block
                && op.statement == position
                && op.role == role)
        })
    };
    let operation = candidate(PlanRole::Statement, 0)?;
    let goto = candidate(PlanRole::Terminator, source.statements().len())?;
    work(1)?;
    if plan.operations[operation].origin != *span {
        return Err(invalid());
    }
    let rhs = source_operand(plan, operation, 0, 1, value, work)?;
    work(1)?;
    if rhs.nominal as usize != *field {
        return Err(invalid());
    }
    let operands = match &value.kind {
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        } => Some([
            source_operand(plan, rhs.reach.operation as usize, 0, 2, left, work)?,
            source_operand(plan, rhs.reach.operation as usize, 1, 2, right, work)?,
        ]),
        ExprKind::Local(LocalId(1)) => None,
        _ => return Err(invalid()),
    };
    match (&operands, *field) {
        (None, 0)
        | (
            Some(
                [AssignmentOperand {
                    kind: AssignmentOperandKind::Local,
                    ..
                }, AssignmentOperand {
                    kind: AssignmentOperandKind::Literal(1),
                    ..
                }],
            ),
            0,
        )
        | (
            Some(
                [AssignmentOperand {
                    kind: AssignmentOperandKind::Field(1),
                    ..
                }, AssignmentOperand {
                    kind: AssignmentOperandKind::Literal(1),
                    ..
                }],
            ),
            1,
        ) => (),
        _ => return Err(invalid()),
    }
    let entry_id = u32::try_from(entry).map_err(|_| invalid())?;
    let successor = exact_relationship(
        plan,
        super::ReachRelationship {
            operation: u32::try_from(goto).map_err(|_| invalid())?,
            parent_operation: entry_id,
            operand_ordinal: NO_OPERAND,
            parent_operand_arity: 0,
            continuation_operation: entry_id,
            producer_operation: u32::try_from(operation).map_err(|_| invalid())?,
            selected_target: None,
        },
        work,
    )?;
    work(1)?;
    Ok((
        AssignmentFamily {
            operation,
            field: *field as u32,
            successor,
            rhs,
            operands,
        },
        *target,
    ))
}

fn derive_source(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    entry: usize,
    state: usize,
    next: usize,
    work: super::super::validate::SourceWork<'_>,
) -> Result<AssignmentSource, ExecutionError> {
    use super::super::validate;
    work(1)?;
    if original.entry() != COMPUTE || !std::ptr::eq(original.executable, plan.executable) {
        return Err(invalid());
    }
    let root = validate::source_function(plan, COMPUTE, work)?;
    let initial = validate::source_block(root, root.entry(), work)?;
    let [Statement::Let {
        local: LocalId(0), ..
    }] = initial.statements()
    else {
        return Err(invalid());
    };
    let Terminator::Goto { target: header } = initial.terminator() else {
        return Err(invalid());
    };
    let Terminator::Branch {
        then_target: body, ..
    } = validate::source_block(root, *header, work)?.terminator()
    else {
        return Err(invalid());
    };
    let block = validate::source_block(root, *body, work)?;
    let [Statement::Let {
        local: LocalId(1), ..
    }] = block.statements()
    else {
        return Err(invalid());
    };
    work(3)?;
    let state_op = plan.operations.get(state).ok_or_else(invalid)?;
    let next_op = plan.operations.get(next).ok_or_else(invalid)?;
    let entry_op = plan.operations.get(entry).ok_or_else(invalid)?;
    if (entry_op.function, entry_op.role, entry_op.block)
        != (COMPUTE, PlanRole::Entry, root.entry())
        || (
            state_op.function,
            state_op.role,
            state_op.block,
            state_op.statement,
        ) != (COMPUTE, PlanRole::Statement, root.entry(), 0)
        || (
            next_op.function,
            next_op.role,
            next_op.block,
            next_op.statement,
        ) != (COMPUTE, PlanRole::Statement, *body, 0)
    {
        return Err(invalid());
    }
    let Terminator::Branch {
        then_target,
        else_target,
        ..
    } = block.terminator()
    else {
        return Err(invalid());
    };
    let (a, join) = source_family(plan, root, entry, *then_target, work)?;
    let (b, other_join) = source_family(plan, root, entry, *else_target, work)?;
    let (c, backedge) = source_family(plan, root, entry, join, work)?;
    work(3)?;
    if *then_target == *else_target
        || join == *then_target
        || join == *else_target
        || other_join != join
        || backedge != *header
        || !matches!((a.field, b.field, c.field), (0, 0, 1))
        || a.operands.is_some()
        || b.operands.is_none()
        || c.operands.is_none()
    {
        return Err(invalid());
    }
    Ok(AssignmentSource {
        state,
        next,
        families: [a, b, c],
    })
}

pub(super) fn derive_source_accounted(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    source: &super::super::compute_loop_colors::LoopSource,
    assembly: &TemplateAssembly<'_, '_, '_>,
) -> Result<AssignmentSource, ExecutionError> {
    let TemplateAssembly::Accounted { attempt, cleanup } = &*assembly else {
        return Err(invalid());
    };
    attempt.require_executable(original.executable)?;
    cleanup.require_attempt(attempt)?;
    let result = derive_source(
        plan,
        original,
        source.shape.root_entry,
        source.shape.initial_let,
        source.shape.next_let,
        &|units| assembly.work(units),
    )?;
    assembly.work(3)?;
    if source.shape.field_assignments != result.families.each_ref().map(|family| family.operation) {
        return Err(invalid());
    }
    Ok(result)
}

fn cut_lanes(kind: CutKind) -> (u32, u32, O, O) {
    match kind {
        CutKind::Fuel => (1, 4, O::CurrentFuel, O::AttemptedFuel),
        CutKind::ExpressionDepth => (3, 6, O::PriorExpressionDepth, O::ExpressionDepth),
        CutKind::LogicalStorage => (4, 7, O::CurrentStorage, O::AttemptedStorage),
        CutKind::CallDepth => (2, 5, O::PriorCallDepth, O::CallDepth),
    }
}

fn cut(kind: CutKind, condition: EventCondition) -> TemplateStep {
    let (tag, _, before, after) = cut_lanes(kind);
    let mut row = template_base(Cut, condition, c(tag), before, after);
    row.cut = Some(kind);
    row
}

fn reached(
    reach: Option<super::ReachRelationship>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let ordinal = reach.map_or(NO_OPERAND, |relation| relation.operand_ordinal);
    let arity = reach.map_or(0, |relation| relation.parent_operand_arity);
    Ok(template_base(
        OpReached,
        Always,
        O::WorkId,
        assembly.triple(O::ParentWorkId, c(ordinal), c(arity))?,
        assembly.pair(O::ContinuationOperation, O::ProducerOperation)?,
    ))
}

fn suspend(
    reach: super::ReachRelationship,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        OpSuspend,
        OnSuccess,
        O::WorkId,
        assembly.pair(O::ChildWorkId, c(reach.operation))?,
        assembly.pair(c(reach.parent_operation), c(1_u64))?,
    );
    row.child = Some(reach.operation as usize);
    row.suspension_reason = Some(SuspensionReason::Child);
    Ok(row)
}

fn vacancy(color: u16) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(color) | (4 << 16)),
        c(0_u64),
        c(0_u64),
    );
    row.source_slot = Some(color);
    row.slot_action = Some(SlotAction::Vacate);
    row
}

fn available(color: u16, low: O) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(color) | (3 << 16)),
        low,
        c(0_u64),
    );
    row.destination_slot = Some(color);
    row.slot_action = Some(SlotAction::Available);
    row
}

fn reserve(
    operation: u32,
    color: u16,
    nominal: u32,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(color) | (1 << 16)),
        assembly.triple(O::NextSlotGeneration(color), c(3_u64), c(1_u64))?,
        assembly.pair(c(operation), c(nominal))?,
    );
    row.destination_slot = Some(color);
    row.slot_action = Some(SlotAction::Reserve);
    Ok(row)
}

fn resume(
    color: u16,
    parent: u32,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        assembly.pair(c(1_u64), c(color))?,
        assembly.pair(O::ParentWorkId, c(parent))?,
    );
    row.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(color),
        target: CompletionTarget::ResumeParent {
            parent_operation: parent,
        },
    });
    Ok(row)
}

fn lifetime_exit(operation: usize, path: LifetimePath, kind: LifetimeExitKind) -> LifetimeExit {
    LifetimeExit {
        path,
        operation,
        kind,
    }
}

fn retain_at(operation: usize) -> LifetimeExit {
    lifetime_exit(
        operation,
        LifetimePath::ConfiguredLimit,
        LifetimeExitKind::RetainedAtTerminal,
    )
}

fn slots(
    operand: &AssignmentOperand,
    color: u16,
    halt: usize,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<Vec<SlotSite>, ExecutionError> {
    let mut exits = assembly.rows(2)?;
    assembly.work(2)?;
    exits.push(lifetime_exit(
        operand.reach.parent_operation as usize,
        LifetimePath::Normal,
        LifetimeExitKind::Vacant,
    ));
    exits.push(retain_at(halt));
    let mut slots = assembly.rows(1)?;
    assembly.work(1)?;
    slots.push(SlotSite {
        operation: operand.reach.operation as usize,
        role: SlotRole::Expression,
        subject: operand.reach.operation,
        owner_function: COMPUTE,
        value_kind: SlotValueKind::Range,
        nominal_type: operand.nominal,
        activation: ActivationSource::Current,
        generation: GenerationRule::NextForSemanticIdentity,
        color,
        exits,
    });
    Ok(slots)
}

fn fact(
    depth: u8,
    parent: usize,
    slots: Vec<SlotSite>,
    mut template: Vec<TemplateStep>,
    assembly: &TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    assembly.work(template.len() + 2)?;
    finish_template(&mut template);
    Ok(OperationFacts {
        fuel_charge: 1,
        structural_depth: depth,
        continuation: Some(parent),
        slots,
        template,
        responsibility: Responsibility::Generated,
    })
}

fn assignment(
    roster: &AssignmentSource,
    source: &AssignmentFamily,
    colors: &Colors,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    assembly.work(1)?;
    let owner = color(colors, roster.state)?;
    let child = color(colors, source.rhs.reach.operation as usize)?;
    if owner == child {
        return Err(invalid());
    }
    // The outer vector becomes owned before the first recursive operand. A
    // denial in that operand has to destroy both this owner and its partial path.
    let mut rows = assembly.rows(7)?;
    assembly.work(7)?;
    rows.push(cut(CutKind::Fuel, Always));
    rows.push(reached(None, assembly)?);
    rows.push(suspend(source.rhs.reach, assembly)?);
    rows.push(cut(CutKind::LogicalStorage, OnSuccess));
    let mut halves = [
        O::ValueBits {
            slot: owner,
            half: 0,
        },
        O::ValueBits {
            slot: owner,
            half: 1,
        },
    ];
    halves[source.field as usize] = O::ValueBits {
        slot: child,
        half: 0,
    };
    let [low, high] = halves;
    let mut write = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(owner) | (3 << 16)),
        low,
        high,
    );
    write.source_slot = Some(child);
    write.destination_slot = Some(owner);
    write.slot_action = Some(SlotAction::InPlaceMutation);
    write.mask_before = 3;
    write.mask_after = 3;
    write.detail = source.field;
    rows.push(write);
    rows.push(vacancy(child));
    let next = source.successor;
    let mut complete = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        assembly.pair(c(3_u64), c(NO_OPERATION))?,
        assembly.pair(O::NextWorkId, c(next.operation))?,
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::NoValue,
        result_slot: None,
        target: CompletionTarget::Fresh { relationship: next },
    });
    rows.push(complete);
    fact(
        0,
        next.parent_operation as usize,
        Vec::new(),
        rows,
        assembly,
    )
}

fn binary(
    operand: &AssignmentOperand,
    operands: &[AssignmentOperand; 2],
    colors: &Colors,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    assembly.work(1)?;
    let reach = operand.reach;
    let [left, right] = operands;
    let result = color(colors, reach.operation as usize)?;
    let left_slot = color(colors, left.reach.operation as usize)?;
    let right_slot = color(colors, right.reach.operation as usize)?;
    if left_slot == right_slot {
        return Err(invalid());
    }
    let value_slots = slots(operand, result, reach.parent_operation as usize, assembly)?;
    let mut rows = assembly.rows(11)?;
    assembly.work(11)?;
    rows.push(cut(CutKind::Fuel, Always));
    rows.push(reached(Some(reach), assembly)?);
    rows.push(cut(CutKind::ExpressionDepth, Always));
    rows.push(suspend(left.reach, assembly)?);
    rows.push(suspend(right.reach, assembly)?);
    rows.push(vacancy(right_slot));
    rows.push(vacancy(left_slot));
    rows.push(cut(CutKind::LogicalStorage, OnSuccess));
    rows.push(reserve(reach.operation, result, operand.nominal, assembly)?);
    rows.push(available(result, O::ComputedLow));
    rows.push(resume(result, reach.parent_operation, assembly)?);
    fact(
        1,
        reach.parent_operation as usize,
        value_slots,
        rows,
        assembly,
    )
}

fn leaf(
    roster: &AssignmentSource,
    operand: &AssignmentOperand,
    colors: &Colors,
    depth: u8,
    halt: Option<usize>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    assembly.work(1)?;
    let operation = operand.reach.operation as usize;
    let destination = color(colors, operation)?;
    let (value, source) = match operand.kind {
        AssignmentOperandKind::Local => (None, Some(color(colors, roster.next)?)),
        AssignmentOperandKind::Literal(value) => (Some(value), None),
        AssignmentOperandKind::Field(field) => {
            let owner = color(colors, roster.state)?;
            return field_read(operand, destination, owner, field, halt, assembly);
        }
        AssignmentOperandKind::Subtract => return Err(invalid()),
    };
    let mut facts = scalar_leaf_rows(
        COMPUTE,
        operand.reach,
        SlotRole::Expression,
        destination,
        operand.nominal,
        depth,
        operand.reach.parent_operation as usize,
        LifetimePath::Normal,
        value,
        source,
        halt,
        assembly,
    )?;
    assembly.work(1)?;
    facts.slots[0].generation = GenerationRule::NextForSemanticIdentity;
    Ok(facts)
}

fn field_read(
    operand: &AssignmentOperand,
    result: u16,
    owner: u16,
    field: u32,
    halt: Option<usize>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    assembly.work(1)?;
    if owner == result {
        return Err(invalid());
    }
    let reach = operand.reach;
    let value_slots = slots(operand, result, halt.ok_or_else(invalid)?, assembly)?;
    let mut rows = assembly.rows(7)?;
    assembly.work(7)?;
    rows.push(cut(CutKind::Fuel, Always));
    rows.push(reached(Some(reach), assembly)?);
    rows.push(cut(CutKind::ExpressionDepth, Always));
    rows.push(cut(CutKind::LogicalStorage, Always));
    rows.push(reserve(reach.operation, result, operand.nominal, assembly)?);
    rows.push(available(
        result,
        O::ValueBits {
            slot: owner,
            half: u8::try_from(field).map_err(|_| invalid())?,
        },
    ));
    rows.push(resume(result, reach.parent_operation, assembly)?);
    fact(
        2,
        reach.parent_operation as usize,
        value_slots,
        rows,
        assembly,
    )
}

fn build(
    source: &AssignmentSource,
    colors: &Colors,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<[(usize, OperationFacts); 10], ExecutionError> {
    let [a, b, c] = &source.families;
    let b_children = b.operands.as_ref().ok_or_else(invalid)?;
    let c_children = c.operands.as_ref().ok_or_else(invalid)?;
    let [bl, br] = b_children;
    let [cl, cr] = c_children;
    assembly.work(10)?;
    Ok([
        (a.operation, assignment(source, a, colors, assembly)?),
        (
            a.rhs.reach.operation as usize,
            leaf(source, &a.rhs, colors, 1, Some(a.operation), assembly)?,
        ),
        (b.operation, assignment(source, b, colors, assembly)?),
        (
            b.rhs.reach.operation as usize,
            binary(&b.rhs, b_children, colors, assembly)?,
        ),
        (
            bl.reach.operation as usize,
            leaf(
                source,
                bl,
                colors,
                2,
                Some(br.reach.operation as usize),
                assembly,
            )?,
        ),
        (
            br.reach.operation as usize,
            leaf(source, br, colors, 2, None, assembly)?,
        ),
        (c.operation, assignment(source, c, colors, assembly)?),
        (
            c.rhs.reach.operation as usize,
            binary(&c.rhs, c_children, colors, assembly)?,
        ),
        (
            cl.reach.operation as usize,
            leaf(
                source,
                cl,
                colors,
                2,
                Some(cr.reach.operation as usize),
                assembly,
            )?,
        ),
        (
            cr.reach.operation as usize,
            leaf(source, cr, colors, 2, None, assembly)?,
        ),
    ])
}

fn check_geometry(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    let proposal =
        super::super::compute_plan::nominal_loop_geometry(plan).map_err(|_| invalid())?;
    // Cuts are visited in machine order, not source operation order. At a
    // Commit cut the RHS has left the ordinary value stack and is held by
    // the Commit. At a Binary cut both ordinary operands have been taken.
    let then = [(18, 2, 0), (17, 1, 0)];
    let otherwise = [(22, 4, 0), (23, 3, 1), (21, 2, 0), (20, 1, 0)];
    let join = [(27, 4, 0), (28, 3, 1), (26, 2, 0), (25, 1, 0)];
    let path = super::super::compute_plan::nominal_control_path(plan).map_err(|_| invalid())?;
    let mut actual = proposal
        .rows()
        .iter()
        .filter(|cut| IDS.contains(&cut.operation));
    let mut seen = [0; 10];
    for turn in path {
        let arm = if turn.inner_true {
            then.as_slice()
        } else {
            otherwise.as_slice()
        };
        for &(operation, tasks, values) in arm.iter().chain(&join) {
            let row = actual.next().ok_or_else(invalid)?;
            let index = IDS
                .iter()
                .position(|site| *site == operation)
                .ok_or_else(invalid)?;
            let publication = if matches!(operation, 17 | 20 | 25) {
                Publication::LookupOnly
            } else {
                Publication::Value
            };
            if row.operation != operation
                || row.occurrence != seen[index] + 1
                || row.cut_ordinal != 0
                || row.publication != publication
                || !row.succeeded
                || !row.retained
                || row.current_bytes != 1_264
                || row.prospective_bytes != row.current_bytes
                || row.live_frames_before != 1
                || row.live_tasks_before != tasks
                || row.live_values_before != values
            {
                return Err(invalid());
            }
            match (publication, row.components.as_slice()) {
                (Publication::LookupOnly, []) => (),
                (Publication::Value, [component])
                    if component.vector == super::GeometryVector::Values
                        && component.instance == 0
                        && component.unit_bytes == 48
                        && component.before.length == values
                        && component.before.length < component.before.capacity
                        && component.before == component.after
                        && !component.grows =>
                {
                    ()
                }
                _ => return Err(invalid()),
            }
            seen[index] += 1;
        }
    }
    if actual.next().is_some() || seen != [2, 2, 62, 62, 62, 62, 64, 64, 64, 64] {
        return Err(invalid());
    }
    Ok(())
}

fn suffix(
    operation: usize,
    ancestor: usize,
    index: usize,
    kind: CutKind,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<LimitSuffix, ExecutionError> {
    let (tag, primary, before, after) = cut_lanes(kind);
    let mut steps = assembly.rows(3)?;
    assembly.work(3)?;
    let mut stop = template_base(LimitStop, OnFailure, c(tag), before, after);
    stop.cut = Some(kind);
    let mut leave = template_base(
        ActivationLeave,
        OnFailure,
        O::ActivationId,
        assembly.pair(c(operation as u64), c(ancestor as u64))?,
        assembly.pair(c(NO_OPERATION), c(3_u64))?,
    );
    leave.activation = c(0_u64);
    let terminal = template_base(
        Terminal,
        OnFailure,
        c(primary),
        O::CurrentFuel,
        O::StorageHighWater,
    );
    steps.push(stop);
    steps.push(leave);
    steps.push(terminal);
    for (step, row) in steps.iter_mut().enumerate() {
        assembly.work(1)?;
        row.success_target = if step == 2 {
            ExitTarget::LimitUnwind
        } else {
            ExitTarget::Continue(step + 1)
        };
        row.failure_target = ExitTarget::LimitUnwind;
    }
    Ok(LimitSuffix {
        operation,
        cut: kind,
        cut_template_index: index,
        storage_ordinal: (kind == CutKind::LogicalStorage).then_some(0),
        primary,
        steps,
    })
}

fn suffixes(
    facts: &[(usize, OperationFacts); 10],
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<Vec<LimitSuffix>, ExecutionError> {
    const COUNT: usize = 27;
    let mut suffixes = assembly.rows(COUNT)?;
    for (operation, facts) in facts {
        assembly.work(1)?;
        let ancestor = facts.continuation.ok_or_else(invalid)?;
        for (index, row) in facts.template.iter().enumerate() {
            assembly.work(1)?;
            if let Some(kind) = row.cut {
                if suffixes.len() == COUNT {
                    return Err(invalid());
                }
                let suffix = suffix(*operation, ancestor, index, kind, assembly)?;
                assembly.work(1)?;
                suffixes.push(suffix);
            }
        }
    }
    if suffixes.len() != COUNT {
        return Err(invalid());
    }
    Ok(suffixes)
}

pub(super) fn propose_accounted(
    plan: &NativePlanV1<'_>,
    source: &AssignmentSource,
    colors: &Colors,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<AssignmentOperations, ExecutionError> {
    let TemplateAssembly::Accounted { attempt, cleanup } = &*assembly else {
        return Err(invalid());
    };
    attempt.require_executable(plan.executable)?;
    cleanup.require_attempt(attempt)?;
    let facts = build(source, colors, assembly)?;
    let suffixes = suffixes(&facts, assembly)?;
    Ok(AssignmentOperations { facts, suffixes })
}

type Work<'a> = super::super::validate::SourceWork<'a>;

fn pack_is(operand: &O, low: O, high: O, work: Work<'_>) -> Result<bool, ExecutionError> {
    work(3)?;
    Ok(matches!(operand, O::Pack32(lhs, rhs) if **lhs == low && **rhs == high))
}

fn triple_is(operand: &O, low: O, mid: O, high: O, work: Work<'_>) -> Result<bool, ExecutionError> {
    work(4)?;
    Ok(matches!(operand, O::Pack32_16_16(lhs, middle, rhs)
        if **lhs == low && **middle == mid && **rhs == high))
}

fn check_suffix(
    suffix: &LimitSuffix,
    operation: usize,
    index: usize,
    ancestor: usize,
    kind: CutKind,
    work: Work<'_>,
) -> Result<bool, ExecutionError> {
    work(1)?;
    let (lanes, primary) = match kind {
        CutKind::Fuel => ((1, O::CurrentFuel, O::AttemptedFuel), 4),
        CutKind::ExpressionDepth => ((3, O::PriorExpressionDepth, O::ExpressionDepth), 6),
        CutKind::LogicalStorage => ((4, O::CurrentStorage, O::AttemptedStorage), 7),
        CutKind::CallDepth => return Ok(false),
    };
    let [stop, leave, terminal] = suffix.steps.as_slice() else {
        return Ok(false);
    };
    for row in &suffix.steps {
        work(5)?;
        if row.condition != OnFailure
            || row.failure_target != ExitTarget::LimitUnwind
            || row.slot_action.is_some()
            || row.source_slot.is_some()
            || row.destination_slot.is_some()
            || row.transfer.is_some()
            || row.completion.is_some()
            || row.child.is_some()
            || row.suspension_reason.is_some()
            || row.growth_component.is_some()
            || (row.mask_before, row.mask_after, row.detail) != (0, 0, 0)
        {
            return Ok(false);
        }
    }
    Ok(suffix.operation == operation
        && suffix.cut == kind
        && suffix.cut_template_index == index
        && suffix.storage_ordinal == (kind == CutKind::LogicalStorage).then_some(0)
        && suffix.primary == primary
        && (stop.kind, leave.kind, terminal.kind) == (LimitStop, ActivationLeave, Terminal)
        && stop.cut == Some(kind)
        && stop.activation == O::ActivationId
        && stop.subject == c(lanes.0 as u32)
        && stop.payload0 == lanes.1
        && stop.payload1 == lanes.2
        && stop.success_target == ExitTarget::Continue(1)
        && leave.cut.is_none()
        && leave.subject == O::ActivationId
        && leave.activation == c(0_u64)
        && pack_is(
            &leave.payload0,
            c(operation as u64),
            c(ancestor as u64),
            work,
        )?
        && pack_is(&leave.payload1, c(NO_OPERATION), c(3_u64), work)?
        && leave.success_target == ExitTarget::Continue(2)
        && terminal.cut.is_none()
        && terminal.activation == O::ActivationId
        && terminal.subject == c(primary)
        && terminal.payload0 == O::CurrentFuel
        && terminal.payload1 == O::StorageHighWater
        && terminal.success_target == ExitTarget::LimitUnwind)
}

fn check_transfer(
    row: &TemplateStep,
    source: u16,
    destination: u16,
    work: Work<'_>,
) -> Result<bool, ExecutionError> {
    work(2)?;
    Ok(row.kind == EventKind::SlotTransfer
        && row.condition == EventCondition::OnCopy
        && row.source_slot == Some(source)
        && row.destination_slot == Some(destination)
        && row.transfer == Some(Transfer::Copy)
        && row.slot_action.is_none()
        && row.subject == c(u64::from(source) | (u64::from(destination) << 16))
        && pack_is(
            &row.payload0,
            O::SlotGeneration(source),
            O::SlotGeneration(destination),
            work,
        )?
        && pack_is(&row.payload1, O::ActivationId, c(1_u64), work)?)
}

fn check_vacancy(row: &TemplateStep, source: u16, work: Work<'_>) -> Result<bool, ExecutionError> {
    work(4)?;
    Ok(row.kind == SlotWrite
        && row.condition == OnSuccess
        && row.source_slot == Some(source)
        && row.destination_slot.is_none()
        && row.slot_action == Some(SlotAction::Vacate)
        && row.subject == c(u64::from(source) | (4 << 16))
        && row.payload0 == c(0_u64)
        && row.payload1 == c(0_u64))
}

fn check_suspend(
    row: &TemplateStep,
    owner: usize,
    child: usize,
    work: Work<'_>,
) -> Result<bool, ExecutionError> {
    work(2)?;
    Ok(row.kind == OpSuspend
        && row.condition == OnSuccess
        && row.subject == O::WorkId
        && row.child == Some(child)
        && row.suspension_reason == Some(SuspensionReason::Child)
        && pack_is(&row.payload0, O::ChildWorkId, c(child as u64), work)?
        && pack_is(&row.payload1, c(owner as u64), c(1_u64), work)?)
}

#[derive(Clone, Copy)]
enum ExpectedKind<'a> {
    Commit {
        rhs: usize,
        field: u32,
        successor: usize,
    },
    Operand {
        value: &'a crate::hir::TypedExpr,
        children: Option<[usize; 2]>,
        retained_at: Option<usize>,
    },
}

#[derive(Clone, Copy)]
struct Expected<'a> {
    operation: usize,
    parent: usize,
    depth: u8,
    operand: u16,
    arity: u16,
    kind: ExpectedKind<'a>,
}

#[derive(Clone, Copy)]
struct LocalSites {
    entry: usize,
    state: usize,
    next: usize,
}

fn check_commit(
    expected: Expected<'_>,
    locals: LocalSites,
    rows: &[TemplateStep],
    colors: &Colors,
    work: Work<'_>,
) -> Result<(), ExecutionError> {
    work(5)?;
    let ExpectedKind::Commit {
        rhs,
        field,
        successor,
    } = expected.kind
    else {
        return Err(invalid());
    };
    let [_, _, suspend, lookup, write, vacancy, complete] = rows else {
        return Err(invalid());
    };
    let source = color(colors, rhs)?;
    let owner = color(colors, locals.state)?;
    let [low, high] = [0, 1].map(|half| {
        if half == field {
            O::ValueBits {
                slot: source,
                half: 0,
            }
        } else {
            O::ValueBits {
                slot: owner,
                half: half as u8,
            }
        }
    });
    let expected_relation = super::ReachRelationship {
        operation: successor as u32,
        parent_operation: locals.entry as u32,
        operand_ordinal: NO_OPERAND,
        parent_operand_arity: 0,
        continuation_operation: locals.entry as u32,
        producer_operation: expected.operation as u32,
        selected_target: None,
    };
    if write.detail != field {
        return Err(ExecutionError::integrity(
            "N1 compute assignment destination field",
        ));
    }
    if owner == source
        || !check_suspend(suspend, expected.operation, rhs, work)?
        || lookup.condition != OnSuccess
        || write.kind != SlotWrite
        || write.condition != OnSuccess
        || write.source_slot != Some(source)
        || write.destination_slot != Some(owner)
        || write.slot_action != Some(SlotAction::InPlaceMutation)
        || write.subject != c(u64::from(owner) | (3 << 16))
        || write.payload0 != low
        || write.payload1 != high
        || (write.mask_before, write.mask_after) != (3, 3)
        || !check_vacancy(vacancy, source, work)?
        || complete.kind != OpComplete
        || complete.condition != OnSuccess
        || complete.subject != O::WorkId
        || !pack_is(&complete.payload0, c(3_u64), c(NO_OPERATION), work)?
        || !pack_is(&complete.payload1, O::NextWorkId, c(successor as u64), work)?
        || complete.completion
            != Some(Completion {
                disposition: CompletionDisposition::NoValue,
                result_slot: None,
                target: CompletionTarget::Fresh {
                    relationship: expected_relation,
                },
            })
    {
        return Err(invalid());
    }
    Ok(())
}

fn check_expression(
    expected: Expected<'_>,
    locals: LocalSites,
    facts: &OperationFacts,
    colors: &Colors,
    work: Work<'_>,
) -> Result<(), ExecutionError> {
    work(4)?;
    let Expected {
        operation,
        parent,
        kind,
        ..
    } = expected;
    let ExpectedKind::Operand {
        value,
        children,
        retained_at,
    } = kind
    else {
        return Err(invalid());
    };
    let nominal = match value.ty {
        ExprType::Range(RangeTypeId(id)) => id as u32,
        ExprType::IntegerLiteral => RAW,
        _ => return Err(invalid()),
    };
    let result = color(colors, operation)?;
    let [slot] = facts.slots.as_slice() else {
        return Err(invalid());
    };
    let vacant = LifetimeExit {
        operation: parent,
        path: LifetimePath::Normal,
        kind: LifetimeExitKind::Vacant,
    };
    let retained = retained_at.map(|operation| LifetimeExit {
        operation,
        path: LifetimePath::ConfiguredLimit,
        kind: LifetimeExitKind::RetainedAtTerminal,
    });
    work(1 + usize::from(retained.is_some()))?;
    let correct_exits = match retained {
        Some(exit) => slot.exits.as_slice() == [vacant, exit],
        None => slot.exits.as_slice() == [vacant],
    };
    if (slot.operation, slot.subject, slot.owner_function) != (operation, operation as u32, COMPUTE)
        || slot.role != SlotRole::Expression
        || slot.value_kind != SlotValueKind::Range
        || slot.nominal_type != nominal
        || slot.activation != ActivationSource::Current
        || slot.generation != GenerationRule::NextForSemanticIdentity
        || slot.color != result
        || !correct_exits
        || result == color(colors, locals.state)?
        || result == color(colors, locals.next)?
    {
        return Err(invalid());
    }
    let rows = facts.template.as_slice();
    let load = match &value.kind {
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            ..
        } => {
            let [_, _, _, lhs, rhs, take_right, take_left, publication, ..] = rows else {
                return Err(invalid());
            };
            let [left, right] = children.ok_or_else(invalid)?;
            work(3)?;
            let left_slot = color(colors, left)?;
            let right_slot = color(colors, right)?;
            if left_slot == right_slot
                || !check_suspend(lhs, operation, left, work)?
                || !check_suspend(rhs, operation, right, work)?
                || !check_vacancy(take_right, right_slot, work)?
                || !check_vacancy(take_left, left_slot, work)?
                || publication.condition != OnSuccess
            {
                return Err(invalid());
            }
            Some(O::ComputedLow)
        }
        ExprKind::IntegerLiteral(integer) => Some(c(*integer as u64)),
        ExprKind::Local(LocalId(1)) => None,
        ExprKind::CopyFieldRead {
            owner: Place::Local(LocalId(0)),
            record: RecordId(0),
            field: FieldId(field),
        } => Some(O::ValueBits {
            slot: color(colors, locals.state)?,
            half: *field as u8,
        }),
        _ => return Err(invalid()),
    };
    work(5)?;
    let [reserve, publish, complete] = &rows[rows.len() - 3..] else {
        return Err(invalid());
    };
    if reserve.kind != SlotWrite
        || reserve.condition != OnSuccess
        || reserve.source_slot.is_some()
        || reserve.destination_slot != Some(result)
        || reserve.slot_action != Some(SlotAction::Reserve)
        || reserve.subject != c(u64::from(result) | (1 << 16))
        || !triple_is(
            &reserve.payload0,
            O::NextSlotGeneration(result),
            c(3_u64),
            c(1_u64),
            work,
        )?
        || !pack_is(&reserve.payload1, c(operation as u64), c(nominal), work)?
        || complete.kind != OpComplete
        || complete.condition != OnSuccess
        || complete.subject != O::WorkId
        || !pack_is(&complete.payload0, c(1_u64), c(result), work)?
        || !pack_is(&complete.payload1, O::ParentWorkId, c(parent as u64), work)?
        || complete.completion
            != Some(Completion {
                disposition: CompletionDisposition::Value,
                result_slot: Some(result),
                target: CompletionTarget::ResumeParent {
                    parent_operation: parent as u32,
                },
            })
    {
        return Err(invalid());
    }
    if let Some(low) = load {
        if publish.kind != SlotWrite
            || publish.condition != OnSuccess
            || publish.source_slot.is_some()
            || publish.destination_slot != Some(result)
            || publish.slot_action != Some(SlotAction::Available)
            || publish.subject != c(u64::from(result) | (3 << 16))
            || publish.payload0 != low
            || publish.payload1 != c(0_u64)
        {
            return Err(invalid());
        }
    } else if !check_transfer(publish, color(colors, locals.next)?, result, work)? {
        return Err(invalid());
    }
    Ok(())
}

fn check_expected<'s>(
    expected: Expected<'_>,
    locals: LocalSites,
    facts: &OperationFacts,
    colors: &Colors,
    suffixes: &mut impl FnMut() -> Result<Option<&'s LimitSuffix>, ExecutionError>,
    work: Work<'_>,
) -> Result<(), ExecutionError> {
    const FUEL: (usize, CutKind) = (0, CutKind::Fuel);
    const DEPTH: (usize, CutKind) = (2, CutKind::ExpressionDepth);
    const STORAGE: (usize, CutKind) = (3, CutKind::LogicalStorage);
    const FIELD_CUTS: &[(usize, CutKind)] = &[FUEL, STORAGE];
    const LEAF_CUTS: &[(usize, CutKind)] = &[FUEL, DEPTH, STORAGE];
    const BINARY_CUTS: &[(usize, CutKind)] = &[FUEL, DEPTH, (7, CutKind::LogicalStorage)];
    work(1)?;
    let (length, cuts) = match expected.kind {
        ExpectedKind::Commit { .. } => (7, FIELD_CUTS),
        ExpectedKind::Operand {
            children: Some(_), ..
        } => (11, BINARY_CUTS),
        ExpectedKind::Operand { children: None, .. } => (7, LEAF_CUTS),
    };
    if facts.fuel_charge != 1
        || facts.structural_depth != expected.depth
        || facts.continuation != Some(expected.parent)
        || facts.responsibility != Responsibility::Generated
        || facts.template.len() != length
    {
        return Err(invalid());
    }
    work(2)?;
    let reached = &facts.template[1];
    if reached.kind != OpReached
        || reached.condition != Always
        || reached.subject != O::WorkId
        || !triple_is(
            &reached.payload0,
            O::ParentWorkId,
            c(expected.operand),
            c(expected.arity),
            work,
        )?
        || !pack_is(
            &reached.payload1,
            O::ContinuationOperation,
            O::ProducerOperation,
            work,
        )?
    {
        return Err(invalid());
    }
    let mut anchors = cuts.iter().peekable();
    for (step, row) in facts.template.iter().enumerate() {
        work(2)?;
        let anchor = anchors
            .next_if(|(index, _)| *index == step)
            .map(|(_, kind)| *kind);
        let successor = if step + 1 == length {
            ExitTarget::Return
        } else {
            ExitTarget::Continue(step + 1)
        };
        let failure = if step == 1 || (step > 1 && anchor.is_some()) {
            ExitTarget::LimitUnwind
        } else {
            successor
        };
        if row.cut != anchor
            || row.success_target != successor
            || row.failure_target != failure
            || row.activation != O::ActivationId
            || row.growth_component.is_some()
            || (row.kind != OpSuspend && (row.child.is_some() || row.suspension_reason.is_some()))
            || (row.kind != OpComplete && row.completion.is_some())
            || (row.kind != EventKind::SlotTransfer && row.transfer.is_some())
            || (row.slot_action != Some(SlotAction::InPlaceMutation)
                && (row.mask_before != 0 || row.mask_after != 0 || row.detail != 0))
            || (!matches!(row.kind, SlotWrite | EventKind::SlotTransfer)
                && (row.source_slot.is_some()
                    || row.destination_slot.is_some()
                    || row.slot_action.is_some()))
        {
            return Err(invalid());
        }
        if let Some(kind) = anchor {
            work(3)?;
            let (tag, before, after, condition) = match kind {
                CutKind::Fuel => (1, O::CurrentFuel, O::AttemptedFuel, Always),
                CutKind::ExpressionDepth => {
                    (3, O::PriorExpressionDepth, O::ExpressionDepth, Always)
                }
                CutKind::LogicalStorage => {
                    let condition = if expected.depth == 0 || length == 11 {
                        OnSuccess
                    } else {
                        Always
                    };
                    (4, O::CurrentStorage, O::AttemptedStorage, condition)
                }
                CutKind::CallDepth => return Err(invalid()),
            };
            if row.kind != Cut
                || row.condition != condition
                || row.subject != c(tag as u32)
                || row.payload0 != before
                || row.payload1 != after
                || !check_suffix(
                    suffixes()?.ok_or_else(invalid)?,
                    expected.operation,
                    step,
                    expected.parent,
                    kind,
                    work,
                )?
            {
                return Err(invalid());
            }
        }
    }
    work(1)?;
    if anchors.next().is_some() {
        return Err(invalid());
    }
    match expected.kind {
        ExpectedKind::Commit { .. } => {
            work(1)?;
            if !facts.slots.is_empty() {
                return Err(invalid());
            }
            check_commit(expected, locals, &facts.template, colors, work)
        }
        ExpectedKind::Operand { .. } => check_expression(expected, locals, facts, colors, work),
    }
}

/// Obtain expected rows in original statement/operand order from the retained
/// MIR itself. Checked lowering identifies the three statements, but the
/// proposed operation facts provide no data to this walk.
fn expected_families<'a>(
    plan: &NativePlanV1<'_>,
    original: &'a crate::execution::CheckedExecutable,
    assignments: [usize; 3],
    locals: LocalSites,
    work: Work<'_>,
) -> Result<([Expected<'a>; 2], [Expected<'a>; 4], [Expected<'a>; 4]), ExecutionError> {
    use super::super::validate;
    work(5)?;
    let root = original.function_with_work(COMPUTE, || work(1))?;
    let state = plan.operations.get(locals.state).ok_or_else(invalid)?;
    let next = plan.operations.get(locals.next).ok_or_else(invalid)?;
    for (site, expected_local) in [(state, LocalId(0)), (next, LocalId(1))] {
        work(1)?;
        let block = validate::source_block(root, site.block, work)?;
        if site.function != COMPUTE
            || site.role != PlanRole::Statement
            || !matches!(block.statements().get(site.statement), Some(Statement::Let { local, span, .. })
                if *local == expected_local && *span == site.origin)
        {
            return Err(invalid());
        }
    }
    let operation = |id: usize| {
        work(1)?;
        plan.operations.get(id).ok_or_else(invalid)
    };
    let expression = |op: usize,
                      parent,
                      depth,
                      operand,
                      arity,
                      value: &'a crate::hir::TypedExpr,
                      children: Option<[usize; 2]>,
                      retained_at| {
        let row = operation(op)?;
        let owner = operation(parent)?;
        if row.role != PlanRole::Expression
            || (row.function, row.block, row.statement, row.origin)
                != (COMPUTE, owner.block, owner.statement, value.span)
            || !validate::expression_matches(
                row.expression.as_ref().ok_or_else(invalid)?,
                value,
                work,
            )?
            || children.map_or_else(
                || !row.children.is_empty(),
                |ids| row.children.as_slice() != ids,
            )
        {
            return Err(invalid());
        }
        work(1)?;
        Ok(Expected {
            operation: op,
            parent,
            depth,
            operand,
            arity,
            kind: ExpectedKind::Operand {
                value,
                children,
                retained_at,
            },
        })
    };
    let family = |id| {
        let row = operation(id)?;
        let block = validate::source_block(root, row.block, work)?;
        work(3)?;
        let [Statement::CopyFieldAssign {
            owner: LocalId(0),
            record: RecordId(0),
            field,
            span,
            value,
            ..
        }] = block.statements()
        else {
            return Err(invalid());
        };
        let [rhs] = row.children.as_slice() else {
            return Err(invalid());
        };
        if (row.function, row.statement, row.role, row.origin)
            != (COMPUTE, 0, PlanRole::Statement, *span)
            || field.0 > 1
            || !matches!(block.terminator(), Terminator::Goto { .. })
        {
            return Err(invalid());
        }
        let successor = validate::unique_source_operation(plan, work, |candidate| {
            Ok((
                candidate.function,
                candidate.block,
                candidate.statement,
                candidate.role,
            ) == (
                COMPUTE,
                row.block,
                block.statements().len(),
                PlanRole::Terminator,
            ))
        })?;
        let commit = Expected {
            operation: id,
            parent: locals.entry,
            depth: 0,
            operand: NO_OPERAND,
            arity: 0,
            kind: ExpectedKind::Commit {
                rhs: *rhs,
                field: field.0 as u32,
                successor,
            },
        };
        Ok((commit, *rhs, value))
    };
    let binary = |operation_id, parent, value: &'a crate::hir::TypedExpr| {
        work(1)?;
        let ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        } = &value.kind
        else {
            return Err(invalid());
        };
        let [left_id, right_id] = operation(operation_id)?.children.as_slice() else {
            return Err(invalid());
        };
        work(3)?;
        Ok([
            expression(
                operation_id,
                parent,
                1,
                0,
                1,
                value,
                Some([*left_id, *right_id]),
                Some(parent),
            )?,
            expression(
                *left_id,
                operation_id,
                2,
                0,
                2,
                left.as_ref(),
                None,
                Some(*right_id),
            )?,
            expression(*right_id, operation_id, 2, 1, 2, right.as_ref(), None, None)?,
        ])
    };
    work(3)?;
    let [(first, direct, direct_source), (second, else_rhs, else_source), (third, dec_rhs, dec_source)] = [
        family(assignments[0])?,
        family(assignments[1])?,
        family(assignments[2])?,
    ];
    let [fall, fall_left, fall_right] = binary(else_rhs, second.operation, else_source)?;
    let [decrement, dec_left, dec_right] = binary(dec_rhs, third.operation, dec_source)?;
    work(10)?;
    Ok((
        [
            first,
            expression(
                direct,
                first.operation,
                1,
                0,
                1,
                direct_source,
                None,
                Some(first.operation),
            )?,
        ],
        [second, fall, fall_left, fall_right],
        [third, decrement, dec_left, dec_right],
    ))
}

fn check_facts(
    plan: &NativePlanV1<'_>,
    colors: &Colors,
    facts: &[(usize, OperationFacts); 10],
    suffixes: &[LimitSuffix],
) -> Result<(), ExecutionError> {
    let work = &|_| Ok(());
    let locals = LocalSites {
        entry: ENTRY,
        state: STATE,
        next: NEXT,
    };
    let (first, second, join) =
        expected_families(plan, plan.executable, [17, 20, 25], locals, work)?;
    let mut suffixes = suffixes.iter();
    for ((operation, fact), expected) in facts
        .iter()
        .zip(first.into_iter().chain(second).chain(join))
    {
        if *operation != expected.operation {
            return Err(invalid());
        }
        check_expected(
            expected,
            locals,
            fact,
            colors,
            &mut || Ok(suffixes.next()),
            work,
        )?;
    }
    if suffixes.next().is_some() {
        return Err(invalid());
    }
    Ok(())
}

fn source_operand_value(
    expected: Expected<'_>,
    next: i64,
    state: &[i64; 2],
    work: Work<'_>,
) -> Result<(ExprType, i64), ExecutionError> {
    work(1)?;
    let ExpectedKind::Operand {
        value,
        children: None,
        ..
    } = expected.kind
    else {
        return Err(invalid());
    };
    let bits = match (&value.kind, value.ty) {
        (ExprKind::Local(LocalId(1)), ExprType::Range(RangeTypeId(0))) => next,
        (
            ExprKind::CopyFieldRead {
                owner: Place::Local(LocalId(0)),
                record: RecordId(0),
                field: FieldId(1),
            },
            ExprType::Range(RangeTypeId(1)),
        ) => state[1],
        (ExprKind::IntegerLiteral(integer), ExprType::IntegerLiteral) => *integer,
        _ => return Err(invalid()),
    };
    Ok((value.ty, bits))
}

/// Reconcile only the two assignment transitions in each retained source
/// visit. The checked templates give the vacancy, reservation and publication
/// order. This binds their successive generations and typed payloads to the
/// source recurrence, without making candidate observations or carrier rows.
fn check_visits(
    original: &Contract<'_>,
    source: &super::super::compute_loop_colors::LoopSource,
    direct: &[Expected<'_>; 2],
    otherwise: &[Expected<'_>; 4],
    join: &[Expected<'_>; 4],
    work: Work<'_>,
) -> Result<(u32, u32), ExecutionError> {
    work(1)?;
    let mut true_visits = 0;
    let mut false_visits = 0;
    for (index, iteration) in source.iterations.iter().enumerate() {
        work(3)?;
        let generation = u32::try_from(index).map_err(|_| invalid())? + 1;
        if iteration.proposed_next_generation != generation
            || iteration.prior_next_generation
                != generation.checked_sub(1).filter(|&prior| prior != 0)
        {
            return Err(invalid());
        }
        let (arm, arm_generation) = if iteration.inner_true {
            true_visits += 1;
            (direct.as_slice(), true_visits)
        } else {
            false_visits += 1;
            (otherwise.as_slice(), false_visits)
        };
        let mut state = [iteration.before_x, iteration.before_left];
        for (family, site_generation) in [(arm, arm_generation), (join.as_slice(), generation)] {
            work(3)?;
            let [statement, rhs, operands @ ..] = family else {
                return Err(invalid());
            };
            let ExpectedKind::Commit {
                rhs: child, field, ..
            } = statement.kind
            else {
                return Err(invalid());
            };
            let ExpectedKind::Operand { value, .. } = rhs.kind else {
                return Err(invalid());
            };
            if child != rhs.operation || value.ty != ExprType::Range(RangeTypeId(field as usize)) {
                return Err(invalid());
            }
            // For each assignment expression, there is one reservation
            // with that expression's own root-activation generation. The
            // statement mutates only its already available record.
            for site in family {
                work(1)?;
                if source
                    .occurrences
                    .get(site.operation)
                    .map_or(true, |count| site_generation > *count)
                {
                    return Err(invalid());
                }
            }
            let bits = match operands {
                [] => i128::from(source_operand_value(*rhs, iteration.next, &state, work)?.1),
                [left, right] => {
                    let (nominal, left_bits) =
                        source_operand_value(*left, iteration.next, &state, work)?;
                    let (raw, right_bits) =
                        source_operand_value(*right, iteration.next, &state, work)?;
                    work(1)?;
                    if nominal != value.ty || raw != ExprType::IntegerLiteral {
                        return Err(invalid());
                    }
                    i128::from(left_bits) - i128::from(right_bits)
                }
                _ => return Err(invalid()),
            };
            work(2)?;
            let range = original
                .executable
                .program
                .ranges()
                .get(field as usize)
                .ok_or_else(invalid)?;
            if range.id != RangeTypeId(field as usize)
                || bits < i128::from(range.min)
                || bits > i128::from(range.max)
            {
                return Err(invalid());
            }
            state[field as usize] = i64::try_from(bits).map_err(|_| invalid())?;
        }
        work(2)?;
        if state != [iteration.after_x, iteration.after_left] {
            return Err(invalid());
        }
    }
    Ok((true_visits, false_visits))
}

/// Validate the installed family on the already admitted owner's account.
/// All comparisons borrow installed rows and source expressions. The reviewed
/// source recurrence and coloring are reused without allocating another plan.
pub(super) fn check_installed_accounted(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    source: &super::super::compute_loop_colors::LoopSource,
    budget: &super::super::compute_join_budget::Budget<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    let work = &|units| budget.work(units);
    work(6)?;
    let locals = LocalSites {
        entry: source.shape.root_entry,
        state: source.shape.initial_let,
        next: source.shape.next_let,
    };
    let (direct, otherwise, join) = expected_families(
        plan,
        original.executable,
        source.shape.field_assignments,
        locals,
        work,
    )?;

    let (true_visits, false_visits) =
        check_visits(original, source, &direct, &otherwise, &join, work)?;
    let mut suffixes = plan.limit_suffixes.iter();
    let mut next_suffix = || loop {
        work(1)?;
        let Some(suffix) = suffixes.next() else {
            return Ok(None);
        };
        let mut belongs = false;
        for row in direct.iter().chain(&otherwise).chain(&join) {
            work(1)?;
            if row.operation == suffix.operation {
                belongs = true;
                break;
            }
        }
        if belongs {
            return Ok(Some(suffix));
        }
    };
    for (family, visits) in [
        (direct.as_slice(), true_visits),
        (otherwise.as_slice(), false_visits),
        (join.as_slice(), true_visits + false_visits),
    ] {
        work(1)?;
        for &expected in family {
            work(2)?;
            if source.occurrences.get(expected.operation) != Some(&visits) {
                return Err(invalid());
            }
            let facts = plan
                .operations
                .get(expected.operation)
                .and_then(|operation| operation.facts.as_ref())
                .ok_or_else(invalid)?;
            check_expected(
                expected,
                locals,
                facts,
                &source.colors,
                &mut next_suffix,
                work,
            )?;
        }
    }
    if next_suffix()?.is_some() {
        return Err(invalid());
    }
    Ok(())
}

/// Check these local source-bound facts before handing them to the caller's
/// cross-operation chronology validation. No carrier rows are emitted here.
pub(in crate::execution::native) fn propose(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: &Colors,
) -> Result<AssignmentOperations, ExecutionError> {
    let path = super::super::compute_plan::nominal_control_path(plan).map_err(|_| invalid())?;
    super::super::liveness::validate_compute_nominal_recurrence(plan, retained, &path)
        .map_err(|_| invalid())?;
    check_geometry(plan)?;
    let source = derive_source(plan, retained, ENTRY, STATE, NEXT, &|_| Ok(()))?;
    let mut assembly = TemplateAssembly::Retained;
    let facts = build(&source, colors, &mut assembly)?;
    let suffixes = suffixes(&facts, &mut assembly)?;
    check_facts(plan, colors, &facts, &suffixes)?;
    Ok(AssignmentOperations { facts, suffixes })
}

#[test]
fn compute_loop_assignment_facts_reject_wrong_commit_custody_and_suffix() {
    use super::super::{admit, fixture::Fixture};

    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let retained = admit::admit(&fixture, COMPUTE).unwrap();
    let plan = super::lower(&fixture, &retained).unwrap();
    let colors = super::super::compute_loop_colors::colors(&plan, &retained).unwrap();
    let AssignmentOperations { facts, suffixes } = propose(&plan, &retained, &colors).unwrap();
    assert_eq!(
        facts.each_ref().map(|(_, fact)| fact.template.len()),
        [7, 7, 7, 11, 7, 7, 7, 11, 7, 7]
    );
    assert_eq!(suffixes.len(), 27);

    let mut wrong = facts.clone();
    wrong[6].1.template.swap(3, 4);
    assert_eq!(
        check_facts(&plan, &colors, &wrong, &suffixes).unwrap_err(),
        invalid()
    );

    let mut wrong = facts.clone();
    let owner = color(&colors, STATE).unwrap();
    wrong[8].1.template[5].payload0 = O::ValueBits {
        slot: owner,
        half: 0,
    };
    assert_eq!(
        check_facts(&plan, &colors, &wrong, &suffixes).unwrap_err(),
        invalid()
    );

    let mut wrong = facts.clone();
    wrong[9].1.slots[0].nominal_type = 1;
    assert_eq!(
        check_facts(&plan, &colors, &wrong, &suffixes).unwrap_err(),
        invalid()
    );

    let mut wrong = facts.clone();
    wrong[7].1.template[5].source_slot = Some(color(&colors, 27).unwrap());
    assert_eq!(
        check_facts(&plan, &colors, &wrong, &suffixes).unwrap_err(),
        invalid()
    );

    let mut wrong_suffix = suffixes.clone();
    let cut = wrong_suffix
        .iter_mut()
        .find(|cut| cut.operation == 25 && cut.cut == CutKind::LogicalStorage)
        .unwrap();
    cut.cut_template_index -= 1;
    assert_eq!(
        check_facts(&plan, &colors, &facts, &wrong_suffix).unwrap_err(),
        invalid()
    );
}
