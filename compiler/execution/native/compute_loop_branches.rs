//! Candidate-local EV2 operation facts for the two original compute Branches.
//! Neither the selected exit Return nor any native carrier is qualified here.

use super::super::compute_plan::ComputeBranchProposal;
use super::{
    finish_template, pack32, scalar_leaf_rows, template_base, ActivationSource, Completion,
    CompletionDisposition, CompletionTarget, CutKind, EventCondition, EventKind, EventOperand,
    ExitTarget, GenerationRule, LifetimeExit, LifetimeExitKind, LifetimePath, LimitSuffix,
    NativePlanV1, OperationFacts, Publication, ReachRelationship, Responsibility, SlotAction,
    SlotRole, SlotSite, SlotValueKind, SuspensionReason, TemplateAssembly, TemplateStep, Transfer,
    NO_OPERATION,
};
use crate::{
    ast::BinaryOp,
    execution::{contract::Contract, ExecutionError},
    hir::{ExprKind, ExprType, FieldId, FunctionId, LocalId, Place, RangeTypeId, RecordId},
    mir::Terminator,
};
use EventCondition::{Always, OnBranchFalse, OnBranchTrue, OnCopy, OnFailure, OnGrowth, OnSuccess};
use EventKind::{
    ActivationLeave, Branch, Cut, LimitStop, OpComplete, OpReached, OpSuspend, SlotTransfer,
    SlotWrite, Terminal,
};
use EventOperand as O;

const COMPUTE: FunctionId = FunctionId(2);
const RAW: u32 = 0xffff_fffd;
const BOOL: u32 = 0xffff_fffe;

pub(in crate::execution::native) struct BranchOperations {
    pub(in crate::execution::native) facts: [(usize, OperationFacts); 8],
    pub(in crate::execution::native) suffixes: Vec<LimitSuffix>,
}

#[derive(Clone, Copy)]
pub(super) struct Comparison {
    branch: ComputeBranchProposal,
    operands: [ReachRelationship; 2],
    header: bool,
}

fn error() -> ExecutionError {
    ExecutionError::integrity("N1 compute loop Branch and predicate facts")
}

fn c(value: u64) -> O {
    O::Constant(value)
}

fn id(value: usize) -> O {
    c(value as u64)
}

fn word(value: u32) -> O {
    c(value.into())
}

fn color(value: u16) -> O {
    c(value.into())
}

fn bits(slot: u16, half: u8) -> O {
    O::ValueBits { slot, half }
}

fn lanes(kind: CutKind) -> (u64, O, O, u32) {
    match kind {
        CutKind::Fuel => (1, O::CurrentFuel, O::AttemptedFuel, 4),
        CutKind::ExpressionDepth => (3, O::PriorExpressionDepth, O::ExpressionDepth, 6),
        CutKind::LogicalStorage => (4, O::CurrentStorage, O::AttemptedStorage, 7),
        CutKind::CallDepth => (2, O::PriorCallDepth, O::CallDepth, 5),
    }
}

fn cut(kind: CutKind, condition: EventCondition) -> TemplateStep {
    let (tag, before, after, _) = lanes(kind);
    let mut row = template_base(Cut, condition, c(tag), before, after);
    row.cut = Some(kind);
    row.growth_component = (condition == OnGrowth).then_some(0);
    row
}

fn reached(
    relation: ReachRelationship,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    Ok(template_base(
        OpReached,
        Always,
        O::WorkId,
        assembly.triple(
            O::ParentWorkId,
            color(relation.operand_ordinal),
            color(relation.parent_operand_arity),
        )?,
        assembly.pair(O::ContinuationOperation, O::ProducerOperation)?,
    ))
}

fn suspend(
    operand: ReachRelationship,
    reason: SuspensionReason,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let tag = match reason {
        SuspensionReason::Child => 1,
        SuspensionReason::Call => 2,
        SuspensionReason::Control => 3,
    };
    let mut row = template_base(
        OpSuspend,
        OnSuccess,
        O::WorkId,
        assembly.pair(O::ChildWorkId, word(operand.operation))?,
        assembly.pair(word(operand.parent_operation), c(tag))?,
    );
    row.child = Some(operand.operation as usize);
    row.suspension_reason = Some(reason);
    Ok(row)
}

fn vacate(slot: u16) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(slot) | (4 << 16)),
        c(0),
        c(0),
    );
    row.source_slot = Some(slot);
    row.slot_action = Some(SlotAction::Vacate);
    row
}

fn check_vacancy(row: &TemplateStep, source: u16) -> Result<(), ExecutionError> {
    if row.kind != SlotWrite
        || row.condition != OnSuccess
        || row.slot_action != Some(SlotAction::Vacate)
        || row.source_slot != Some(source)
        || row.destination_slot.is_some()
        || row.transfer.is_some()
        || row.subject != c(u64::from(source) | (4 << 16))
        || row.payload0 != c(0)
        || row.payload1 != c(0)
    {
        return Err(ExecutionError::integrity("N1 Branch vacancy encoding"));
    }
    Ok(())
}

fn available(slot: u16, value: O) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(slot) | (3 << 16)),
        value,
        c(0),
    );
    row.destination_slot = Some(slot);
    row.slot_action = Some(SlotAction::Available);
    row
}

fn resume(
    slot: u16,
    parent: usize,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        assembly.pair(c(1), color(slot))?,
        assembly.pair(O::ParentWorkId, id(parent))?,
    );
    row.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(slot),
        target: CompletionTarget::ResumeParent {
            parent_operation: parent as u32,
        },
    });
    Ok(row)
}

fn successor(
    relationship: ReachRelationship,
    outcome: EventCondition,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        OpComplete,
        outcome,
        O::WorkId,
        assembly.pair(c(2), word(NO_OPERATION))?,
        assembly.pair(O::NextWorkId, word(relationship.operation))?,
    );
    row.completion = Some(Completion {
        disposition: CompletionDisposition::Control,
        result_slot: None,
        target: CompletionTarget::Fresh { relationship },
    });
    Ok(row)
}

fn owned<T, const N: usize>(
    assembly: &mut TemplateAssembly<'_, '_, '_>,
    items: [T; N],
) -> Result<Vec<T>, ExecutionError> {
    let mut rows = assembly.rows(N)?;
    assembly.work(N)?;
    rows.extend(items);
    Ok(rows)
}

fn fact<const N: usize>(
    continuation: usize,
    depth: u8,
    slots: Vec<SlotSite>,
    template: [TemplateStep; N],
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    let mut template = owned(assembly, template)?;
    assembly.work(N + 2)?;
    finish_template(&mut template);
    Ok(OperationFacts {
        fuel_charge: 1,
        structural_depth: depth,
        continuation: Some(continuation),
        slots,
        template,
        responsibility: Responsibility::Generated,
    })
}

fn get(colors: &[Option<u16>; 40], operation: usize) -> Result<u16, ExecutionError> {
    colors
        .get(operation)
        .copied()
        .flatten()
        .filter(|&color| color < 16)
        .ok_or_else(error)
}

/// Re-walk the retained MIR after validating the proposed exact Branch CFG
/// edges. A header false edge resumes Entry-owned work at the original Return.
/// That Return and its reading/delivery facts belong to the next increment.
fn source(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<[Comparison; 2], ExecutionError> {
    use super::super::{compute_plan, validate};
    let branches = compute_plan::branch_operation_proposals(plan).map_err(|_| error())?;
    validate::compute_branch_proposals_from_original(plan, retained, COMPUTE, &branches)?;
    let work = &|_| Ok(());
    Ok([
        comparison_from_source(plan, branches[0], work)?,
        comparison_from_source(plan, branches[1], work)?,
    ])
}

pub(super) fn source_accounted(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    shape: &super::super::compute_plan::ComputeStructure,
    assembly: &super::TemplateAssembly<'_, '_, '_>,
) -> Result<[Comparison; 2], ExecutionError> {
    use super::super::validate;
    let work = &|units| assembly.work(units);
    work(2)?;
    let mut comparisons = [None, None];
    validate::compute_branches_from_source(plan, retained, work, |index, branch| {
        work(1)?;
        if shape.branches.get(index) != Some(&branch.operation) {
            return Err(error());
        }
        for edge in [branch.if_true, branch.if_false] {
            work(1)?;
            if plan.edges.get(edge.id as usize) != Some(&edge) {
                return Err(error());
            }
        }
        let comparison = comparison_from_source(plan, branch, work)?;
        for expected in [
            branch.operand,
            branch.true_successor,
            branch.false_successor,
            comparison.operands[0],
            comparison.operands[1],
        ] {
            let mut count = 0;
            for row in &plan.relationships {
                work(1)?;
                count += usize::from(*row == expected);
            }
            if count != 1 {
                return Err(error());
            }
        }
        *comparisons.get_mut(index).ok_or_else(error)? = Some(comparison);
        Ok(())
    })?;
    let [Some(header), Some(inner)] = comparisons else {
        return Err(error());
    };
    if !header.header || inner.header {
        return Err(error());
    }
    Ok([header, inner])
}

fn comparison_from_source(
    plan: &NativePlanV1<'_>,
    branch: ComputeBranchProposal,
    work: super::super::validate::SourceWork<'_>,
) -> Result<Comparison, ExecutionError> {
    use super::super::validate;
    let root = validate::source_function(plan, COMPUTE, work)?;
    work(1)?;
    let op = &plan.operations[branch.operation];
    let Terminator::Branch { condition, .. } =
        validate::source_block(root, op.block, work)?.terminator()
    else {
        return Err(error());
    };
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left,
        right,
    } = &condition.kind
    else {
        return Err(error());
    };
    let header = match (&left.kind, left.ty, &right.kind, right.ty) {
        (
            ExprKind::IntegerLiteral(1),
            ExprType::IntegerLiteral,
            ExprKind::CopyFieldRead {
                owner: Place::Local(LocalId(0)),
                record: RecordId(0),
                field: FieldId(1),
            },
            ExprType::Range(RangeTypeId(1)),
        ) => true,
        (
            ExprKind::Local(LocalId(1)),
            ExprType::Range(RangeTypeId(0)),
            ExprKind::IntegerLiteral(16),
            ExprType::IntegerLiteral,
        ) => false,
        _ => return Err(error()),
    };
    if header {
        let edge = branch.false_successor;
        let target = validate::source_block(root, branch.if_false.target, work)?;
        if edge.operation != 15
            || edge.selected_target != Some(branch.if_false.target)
            || edge.parent_operation != 0
            || edge.continuation_operation != 0
            || edge.producer_operation != branch.operation as u32
            || !target.statements().is_empty()
            || !matches!(target.terminator(), Terminator::Return { value }
                    if value.ty == ExprType::Record(RecordId(0))
                        && matches!(value.kind, ExprKind::Local(LocalId(0))))
        {
            return Err(error());
        }
    }
    let condition_id = u32::try_from(branch.condition).map_err(|_| error())?;
    let [left_operation, right_operation] = plan
        .operations
        .get(branch.condition)
        .ok_or_else(error)?
        .children
        .as_slice()
    else {
        return Err(error());
    };
    let operand = |ordinal: u16,
                   operation: usize,
                   expression: &crate::hir::TypedExpr|
     -> Result<ReachRelationship, ExecutionError> {
        work(1)?;
        let candidate = plan.operations.get(operation).ok_or_else(error)?;
        let child = candidate.expression.as_ref().ok_or_else(error)?;
        if candidate.role != super::PlanRole::Expression
            || (candidate.function, candidate.block, candidate.statement)
                != (op.function, op.block, op.statement)
            || !validate::expression_matches(child, expression, work)?
        {
            return Err(error());
        }
        Ok(ReachRelationship {
            operation: u32::try_from(operation).map_err(|_| error())?,
            parent_operation: condition_id,
            operand_ordinal: ordinal,
            parent_operand_arity: 2,
            continuation_operation: condition_id,
            producer_operation: condition_id,
            selected_target: None,
        })
    };
    Ok(Comparison {
        branch,
        operands: [
            operand(0, *left_operation, left)?,
            operand(1, *right_operation, right)?,
        ],
        header,
    })
}

fn build(
    plan: &NativePlanV1<'_>,
    comparison: Comparison,
    colors: &[Option<u16>; 40],
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<[(usize, OperationFacts); 4], ExecutionError> {
    assembly.work(6)?;
    let Comparison {
        branch,
        operands,
        header,
    } = comparison;
    let [left, right] = operands.map(|row| row.operation as usize);
    let predicate = branch.condition;
    let slot = get(colors, predicate)?;
    let left_slot = get(colors, left)?;
    let right_slot = get(colors, right)?;
    let branch_op = branch.operation;
    let entry = branch.true_successor.parent_operation as usize;
    let mut branch_reach = None;
    for row in &plan.relationships {
        assembly.work(1)?;
        if row.operation as usize == branch_op && row.parent_operation as usize == entry {
            branch_reach = Some(*row);
            break;
        }
    }
    let branch_reach = branch_reach.ok_or_else(error)?;
    assembly.work(8)?;
    let branch_rows = [
        cut(CutKind::Fuel, Always),
        reached(branch_reach, assembly)?,
        cut(CutKind::LogicalStorage, OnGrowth),
        suspend(branch.operand, SuspensionReason::Control, assembly)?,
        vacate(slot),
        template_base(
            Branch,
            OnSuccess,
            O::SelectedEdge,
            bits(slot, 0),
            O::SelectedBlock,
        ),
        successor(branch.true_successor, OnBranchTrue, assembly)?,
        successor(branch.false_successor, OnBranchFalse, assembly)?,
    ];
    let mut branch_fact = fact(entry, 0, Vec::new(), branch_rows, assembly)?;
    // Each selected completion leaves this local template. Skipping the
    // inapplicable true row reaches the false alternative in serialized order.
    assembly.work(1)?;
    branch_fact.template[6].success_target = ExitTarget::Return;

    assembly.work(13)?;
    let mut reserve = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(slot) | (1 << 16)),
        assembly.triple(O::NextSlotGeneration(slot), c(9), c(1))?,
        assembly.pair(id(predicate), word(BOOL))?,
    );
    reserve.destination_slot = Some(slot);
    reserve.slot_action = Some(SlotAction::Reserve);
    let exits = owned(
        assembly,
        [LifetimeExit {
            path: LifetimePath::Normal,
            operation: branch_op,
            kind: LifetimeExitKind::Vacant,
        }],
    )?;
    let predicate_slots = owned(
        assembly,
        [SlotSite {
            operation: predicate,
            role: SlotRole::ControlValue,
            subject: predicate as u32,
            owner_function: COMPUTE,
            value_kind: SlotValueKind::Bool,
            nominal_type: BOOL,
            activation: ActivationSource::Current,
            generation: GenerationRule::NextForSemanticIdentity,
            color: slot,
            exits,
        }],
    )?;
    let predicate_rows = [
        cut(CutKind::Fuel, Always),
        reached(branch.operand, assembly)?,
        cut(CutKind::ExpressionDepth, Always),
        cut(CutKind::LogicalStorage, OnGrowth),
        cut(CutKind::LogicalStorage, OnGrowth),
        suspend(operands[0], SuspensionReason::Child, assembly)?,
        suspend(operands[1], SuspensionReason::Child, assembly)?,
        vacate(right_slot),
        vacate(left_slot),
        cut(CutKind::LogicalStorage, OnSuccess),
        reserve,
        available(slot, O::ComputedLow),
        resume(slot, branch_op, assembly)?,
    ];
    let predicate_fact = fact(branch_op, 1, predicate_slots, predicate_rows, assembly)?;
    let leaf = |relation,
                slot,
                nominal,
                literal,
                source_slot,
                retained_at,
                assembly: &mut TemplateAssembly<'_, '_, '_>| {
        let mut facts = scalar_leaf_rows(
            COMPUTE,
            relation,
            SlotRole::Expression,
            slot,
            nominal,
            2,
            predicate,
            LifetimePath::Normal,
            literal,
            source_slot,
            retained_at,
            assembly,
        )?;
        assembly.work(1)?;
        facts.slots[0].generation = GenerationRule::NextForSemanticIdentity;
        Ok::<_, ExecutionError>(facts)
    };
    let (left_fact, right_fact) = if header {
        let left_fact = leaf(
            operands[0],
            left_slot,
            RAW,
            Some(1),
            None,
            Some(right),
            assembly,
        )?;
        let mut field = leaf(operands[1], right_slot, 1, Some(0), None, None, assembly)?;
        // The retained State is the source of the second field payload.
        // This publishes an expression copy, without moving the record.
        assembly.work(1)?;
        let state = get(colors, 1)?;
        assembly.work(1)?;
        field.template[5].payload0 = bits(state, 1);
        (left_fact, field)
    } else {
        assembly.work(1)?;
        (
            leaf(
                operands[0],
                left_slot,
                0,
                None,
                Some(get(colors, 8)?),
                Some(right),
                assembly,
            )?,
            leaf(operands[1], right_slot, RAW, Some(16), None, None, assembly)?,
        )
    };
    assembly.work(4)?;
    Ok([
        (branch_op, branch_fact),
        (predicate, predicate_fact),
        (left, left_fact),
        (right, right_fact),
    ])
}

fn make_suffix(
    operation: usize,
    ancestor: usize,
    index: usize,
    kind: CutKind,
    storage_ordinal: Option<u16>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<LimitSuffix, ExecutionError> {
    assembly.work(3)?;
    let (tag, before, after, primary) = lanes(kind);
    let mut stop = template_base(LimitStop, OnFailure, c(tag), before, after);
    stop.cut = Some(kind);
    let mut leave = template_base(
        ActivationLeave,
        OnFailure,
        O::ActivationId,
        assembly.pair(id(operation), id(ancestor))?,
        assembly.pair(word(NO_OPERATION), c(3))?,
    );
    leave.activation = c(0);
    let terminal = template_base(
        Terminal,
        OnFailure,
        word(primary),
        O::CurrentFuel,
        O::StorageHighWater,
    );
    let mut steps = owned(assembly, [stop, leave, terminal])?;
    for (index, row) in steps.iter_mut().enumerate() {
        assembly.work(1)?;
        row.success_target = if index == 2 {
            ExitTarget::LimitUnwind
        } else {
            ExitTarget::Continue(index + 1)
        };
        row.failure_target = ExitTarget::LimitUnwind;
    }
    Ok(LimitSuffix {
        operation,
        cut: kind,
        cut_template_index: index,
        storage_ordinal,
        primary,
        steps,
    })
}

fn suffixes(
    facts: &[(usize, OperationFacts); 8],
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<Vec<LimitSuffix>, ExecutionError> {
    const COUNT: usize = 26;
    let mut result = assembly.rows(COUNT)?;
    for (operation, facts) in facts {
        assembly.work(1)?;
        let ancestor = facts.continuation.ok_or_else(error)?;
        let mut ordinal = Some(0_u16);
        for (index, step) in facts.template.iter().enumerate() {
            assembly.work(1)?;
            let Some(kind) = step.cut else {
                continue;
            };
            let storage_ordinal = if kind == CutKind::LogicalStorage {
                let at = ordinal;
                ordinal = if step.condition == OnGrowth {
                    None
                } else {
                    ordinal.map(|n| n + 1)
                };
                at
            } else {
                None
            };
            if result.len() >= COUNT {
                return Err(error());
            }
            let suffix = make_suffix(*operation, ancestor, index, kind, storage_ordinal, assembly)?;
            assembly.work(1)?;
            result.push(suffix);
        }
    }
    if result.len() != COUNT {
        return Err(error());
    }
    Ok(result)
}

fn check_geometry(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    comparisons: &[Comparison; 2],
) -> Result<(), ExecutionError> {
    use super::super::{compute_plan, validate};
    let recurrence = compute_plan::nominal_control_path(plan).map_err(|_| error())?;
    validate::compute_nominal_recurrence_from_original(plan, retained, COMPUTE, &recurrence)?;
    let book = compute_plan::nominal_loop_geometry(plan).map_err(|_| error())?;
    for comparison in comparisons {
        let expected = if comparison.header { 65 } else { 64 };
        if book
            .rows()
            .iter()
            .any(|row| row.operation == comparison.branch.operation)
        {
            return Err(error());
        }
        for operation in [
            comparison.branch.condition,
            comparison.operands[0].operation as usize,
            comparison.operands[1].operation as usize,
        ] {
            let mut count = 0;
            for row in book.rows().iter().filter(|row| row.operation == operation) {
                count += 1;
                if row.publication != Publication::Value
                    || row.occurrence != count
                    || row.cut_ordinal != 0
                    || !row.succeeded
                {
                    return Err(error());
                }
            }
            if count != expected {
                return Err(error());
            }
        }
    }
    Ok(())
}

/// Join the projected value-reservation rows to the original checked cut
/// stream. Derive order, operands, limit reachability and selected successor
/// from the retained source comparison and its checked recurrence.
pub(super) fn check_geometry_accounted(
    plan: &NativePlanV1<'_>,
    comparisons: &[Comparison; 2],
    recurrence: &[super::super::compute_plan::ComputeIteration; 64],
    geometry: &[super::GeometryCut],
    cuts: &[super::super::accounted_compute_cut_ledger::ComputeCut],
    assembly: &TemplateAssembly<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    use super::super::{
        accounted_compute_cut_ledger::{CutSite, CUTS},
        accounted_machine_next::NextGate,
        geometry::unit,
    };
    use super::{GeometryVector, VectorState};
    use CutSite::{Charge, Depth, ValuePublication};
    use NextGate::{CallDepth, ExpressionDepth, Fuel, Storage};

    let work = |n| assembly.work(n);
    let geometry_error = || ExecutionError::integrity("N1 compute Branch cut geometry");
    let resolved = |comparison: Comparison| {
        work(5)?;
        let operations = comparison.operations();
        let [branch, predicate, left, right] = operations;
        let owner = plan.operations.get(branch).ok_or_else(geometry_error)?;
        let origin = plan
            .executable
            .origin_with_work(COMPUTE, owner.block, || work(1))?;
        let expression = |index: usize| {
            work(1)?;
            plan.operations
                .get(index)
                .and_then(|row| row.expression.as_ref())
                .map(|row| Some(row.span))
                .ok_or_else(geometry_error)
        };
        Ok::<_, ExecutionError>((
            operations,
            origin,
            [
                None,
                expression(predicate)?,
                expression(left)?,
                expression(right)?,
            ],
        ))
    };
    let sources = [resolved(comparisons[0])?, resolved(comparisons[1])?];
    work(4)?;
    if cuts.len() != CUTS || geometry.len() != super::super::compute_plan::LOOP_BRANCH_GEOMETRY_ROWS
    {
        return Err(geometry_error());
    }
    work(10 + 4 + 4)?;
    let schedule = [
        (0, Fuel, Charge, None),
        (1, Fuel, Charge, None),
        (1, ExpressionDepth, Depth, None),
        (2, Fuel, Charge, None),
        (2, ExpressionDepth, Depth, None),
        (2, Storage, ValuePublication, Some((3, 0))),
        (3, Fuel, Charge, None),
        (3, ExpressionDepth, Depth, None),
        (3, Storage, ValuePublication, Some((2, 1))),
        (1, Storage, ValuePublication, Some((1, 0))),
    ];
    let mut max_seen = [1; 4];
    let mut classes = [0; 4];
    let (mut visit, mut step, mut value) = (0, 0, 0);
    let mut base = 0_u32;
    let mut successor = None;
    for cut in cuts {
        work(1)?;
        let dimension = match cut.kind {
            Fuel => 0,
            ExpressionDepth => 1,
            Storage => 2,
            CallDepth => 3,
        };
        let is_first_failure = cut.prospective > max_seen[dimension];
        max_seen[dimension] = max_seen[dimension].max(cut.prospective);
        if let Some(next) = successor.take() {
            if cut.kind != Fuel || cut.operation != next {
                return Err(geometry_error());
            }
        }
        let mut belongs = false;
        for (operations, _, _) in &sources {
            for &operation in operations {
                work(1)?;
                if cut.operation as usize == operation {
                    belongs = true;
                    break;
                }
            }
            if belongs {
                break;
            }
        }
        if !belongs {
            if step != 0 {
                return Err(geometry_error());
            }
            continue;
        }
        work(1)?;
        let (operations, origin, expressions) = &sources[visit % 2];
        let (owner, kind, site, publication) = schedule[step];
        if step == 0 {
            base = cut.occurrence;
        }
        if visit > 2 * recurrence.len()
            || (
                cut.operation as usize,
                cut.kind,
                cut.site,
                cut.origin,
                cut.expression,
            ) != (operations[owner], kind, site, *origin, expressions[owner])
            || cut.occurrence != base.checked_add(owner as u32).ok_or_else(geometry_error)?
        {
            return Err(geometry_error());
        }
        if is_first_failure != (kind == Fuel) {
            return Err(geometry_error());
        }
        classes[dimension] += 1;
        if kind == Fuel
            && (cut.before, cut.prospective)
                != (u64::from(cut.occurrence), u64::from(cut.occurrence) + 1)
            || kind == ExpressionDepth
                && (cut.before, cut.prospective) != if owner == 1 { (0, 1) } else { (1, 2) }
        {
            return Err(geometry_error());
        }
        if let Some((tasks, values)) = publication {
            work(1)?;
            let row = geometry.get(value).ok_or_else(geometry_error)?;
            let [component] = row.components.as_slice() else {
                return Err(geometry_error());
            };
            let state = VectorState {
                length: values,
                capacity: 2,
            };
            if row.operation != operations[owner]
                || row.occurrence as usize != visit / 2 + 1
                || row.cut_ordinal != 0
                || row.publication != Publication::Value
                || row.limit != 1_328
                || !row.retained
                || !row.succeeded
                || (row.current_bytes, row.prospective_bytes) != (cut.before, cut.prospective)
                || cut.before != cut.prospective
                || (
                    row.live_frames_before,
                    row.live_tasks_before,
                    row.live_values_before,
                ) != (1, tasks, values)
                || (
                    component.vector,
                    component.instance,
                    component.before,
                    component.after,
                    component.unit_bytes,
                    component.grows,
                ) != (
                    GeometryVector::Values,
                    0,
                    state,
                    state,
                    unit(GeometryVector::Values),
                    false,
                )
            {
                return Err(geometry_error());
            }
            value += 1;
        }
        step += 1;
        if step == schedule.len() {
            work(1)?;
            let branch = comparisons[visit % 2].branch;
            let selected_true = if visit % 2 == 0 {
                visit / 2 < recurrence.len()
            } else {
                recurrence
                    .get(visit / 2)
                    .ok_or_else(geometry_error)?
                    .inner_true
            };
            successor = Some(if selected_true {
                branch.true_successor.operation
            } else {
                branch.false_successor.operation
            });
            visit += 1;
            step = 0;
        }
    }
    work(1)?;
    if (visit, step, value, classes, successor) != (129, 0, 387, [516, 387, 387, 0], None) {
        return Err(geometry_error());
    }
    Ok(())
}

fn skeleton_step(row: &TemplateStep) -> Result<super::super::events::SkeletonStep, ExecutionError> {
    use super::super::events::SkeletonStep as S;
    Ok(
        match (
            row.kind,
            row.cut,
            row.slot_action,
            row.transfer,
            row.condition,
        ) {
            (Cut, Some(CutKind::Fuel), None, None, Always) => S::Fuel,
            (OpReached, None, None, None, Always) => S::Reached,
            (Cut, Some(CutKind::ExpressionDepth), None, None, Always) => S::ExpressionDepth,
            (Cut, Some(CutKind::LogicalStorage), None, None, OnGrowth) => S::OptionalTaskGrowth,
            (Cut, Some(CutKind::LogicalStorage), None, None, Always | OnSuccess) => S::Storage,
            (OpSuspend, None, None, None, OnSuccess) => S::Suspend,
            (SlotWrite, None, Some(SlotAction::Vacate), None, OnSuccess) => S::Vacate,
            (SlotWrite, None, Some(SlotAction::Reserve), None, OnSuccess) => S::Reserve,
            (SlotWrite, None, Some(SlotAction::Available), None, OnSuccess) => S::Available,
            (SlotTransfer, None, None, Some(Transfer::Copy), OnCopy) => S::CopyTransfer,
            (Branch, None, None, None, OnSuccess) => S::Branch,
            (OpComplete, None, None, None, OnSuccess | OnBranchTrue | OnBranchFalse) => S::Complete,
            _ => return Err(error()),
        },
    )
}

fn pair_is(
    row: &O,
    low: O,
    high: O,
    work: super::super::validate::SourceWork<'_>,
) -> Result<bool, ExecutionError> {
    work(3)?;
    Ok(matches!(row, O::Pack32(a, b) if **a == low && **b == high))
}

fn triple_is(
    row: &O,
    first: O,
    second: O,
    third: O,
    work: super::super::validate::SourceWork<'_>,
) -> Result<bool, ExecutionError> {
    work(4)?;
    Ok(matches!(row, O::Pack32_16_16(a, b, c)
        if **a == first && **b == second && **c == third))
}

fn check_comparison(
    comparison: Comparison,
    facts: &[(usize, &OperationFacts); 4],
    colors: &[Option<u16>; 40],
    work: super::super::validate::SourceWork<'_>,
) -> Result<(), ExecutionError> {
    use super::super::events::{fixed_normal_skeleton, OperationClass};
    let Comparison {
        branch,
        operands,
        header,
    } = comparison;
    work(4)?;
    let [(branch_op, control), (predicate_op, predicate), (left_op, left), (right_op, right)] =
        facts;
    if (*branch_op, *predicate_op, *left_op as u32, *right_op as u32)
        != (
            branch.operation,
            branch.condition,
            operands[0].operation,
            operands[1].operation,
        )
        || !control.slots.is_empty()
        || control.template.len() != 8
    {
        return Err(error());
    }
    let predicate_slot = get(colors, *predicate_op)?;
    let left_slot = get(colors, *left_op)?;
    let right_slot = get(colors, *right_op)?;
    let cases = [
        (
            control,
            OperationClass::Branch,
            branch.true_successor.parent_operation as usize,
            0,
        ),
        (predicate, OperationClass::EagerBinary, *branch_op, 1),
        (
            left,
            if header {
                OperationClass::LiteralOrFieldRead
            } else {
                OperationClass::ScalarRead
            },
            *predicate_op,
            2,
        ),
        (right, OperationClass::LiteralOrFieldRead, *predicate_op, 2),
    ];
    for ((facts, class, parent, depth), (operand, arity)) in
        cases
            .into_iter()
            .zip([(u16::MAX, 0), (0, 1), (0, 2), (1, 2)])
    {
        work(1)?;
        let checked = if depth == 0 {
            &facts.template[..7]
        } else {
            &facts.template
        };
        let expected = fixed_normal_skeleton(class).ok_or_else(error)?;
        if checked.len() != expected.len()
            || facts.continuation != Some(parent)
            || facts.structural_depth != depth
            || facts.fuel_charge != 1
            || facts.responsibility != Responsibility::Generated
        {
            return Err(error());
        }
        for (row, &step) in checked.iter().zip(expected) {
            work(1)?;
            if skeleton_step(row)? != step {
                return Err(error());
            }
        }
        let reached = &checked[1];
        if reached.subject != O::WorkId
            || !triple_is(
                &reached.payload0,
                O::ParentWorkId,
                color(operand),
                color(arity),
                work,
            )?
            || !pair_is(
                &reached.payload1,
                O::ContinuationOperation,
                O::ProducerOperation,
                work,
            )?
        {
            return Err(error());
        }
        for (index, row) in facts.template.iter().enumerate() {
            work(1)?;
            let next = if index + 1 == facts.template.len() {
                ExitTarget::Return
            } else {
                ExitTarget::Continue(index + 1)
            };
            let success = if row.kind == OpComplete {
                ExitTarget::Return
            } else {
                next
            };
            let failure = if index == 1 || (index != 0 && row.kind == Cut) {
                ExitTarget::LimitUnwind
            } else {
                next
            };
            if row.activation != O::ActivationId
                || row.success_target != success
                || row.failure_target != failure
                || row.growth_component != (row.condition == OnGrowth).then_some(0)
                || (row.kind != OpSuspend
                    && (row.child.is_some() || row.suspension_reason.is_some()))
                || (row.kind != OpComplete && row.completion.is_some())
                || (!matches!(row.kind, SlotWrite | SlotTransfer)
                    && (row.source_slot.is_some()
                        || row.destination_slot.is_some()
                        || row.transfer.is_some()
                        || row.slot_action.is_some()))
                || row.mask_before != 0
                || row.mask_after != 0
                || row.detail != 0
            {
                return Err(error());
            }
            if let Some(kind) = row.cut {
                let (tag, before, after, _) = lanes(kind);
                if (&row.subject, &row.payload0, &row.payload1) != (&c(tag), &before, &after) {
                    return Err(error());
                }
            }
        }
    }

    let branch_rows = &control.template;
    work(2)?;
    check_vacancy(&branch_rows[4], predicate_slot)?;
    if branch_rows[5].subject != O::SelectedEdge
        || branch_rows[5].payload0 != bits(predicate_slot, 0)
        || branch_rows[5].payload1 != O::SelectedBlock
    {
        return Err(error());
    }
    for (row, selected, condition) in [
        (&branch_rows[6], branch.true_successor, OnBranchTrue),
        (&branch_rows[7], branch.false_successor, OnBranchFalse),
    ] {
        work(1)?;
        if row.kind != OpComplete
            || row.condition != condition
            || row.subject != O::WorkId
            || row.completion
                != Some(Completion {
                    disposition: CompletionDisposition::Control,
                    result_slot: None,
                    target: CompletionTarget::Fresh {
                        relationship: selected,
                    },
                })
            || !pair_is(&row.payload0, c(2), word(NO_OPERATION), work)?
            || !pair_is(&row.payload1, O::NextWorkId, word(selected.operation), work)?
        {
            return Err(error());
        }
    }
    for (row, child, tag, reason) in [
        (
            &branch_rows[3],
            branch.operand,
            3,
            SuspensionReason::Control,
        ),
        (
            &predicate.template[5],
            operands[0],
            1,
            SuspensionReason::Child,
        ),
        (
            &predicate.template[6],
            operands[1],
            1,
            SuspensionReason::Child,
        ),
    ] {
        work(1)?;
        if row.child != Some(child.operation as usize)
            || row.suspension_reason != Some(reason)
            || row.subject != O::WorkId
            || !pair_is(&row.payload0, O::ChildWorkId, word(child.operation), work)?
            || !pair_is(&row.payload1, word(child.parent_operation), c(tag), work)?
        {
            return Err(error());
        }
    }
    work(4)?;
    check_vacancy(&predicate.template[7], right_slot)?;
    check_vacancy(&predicate.template[8], left_slot)?;
    if left_slot == right_slot || predicate.template[11].payload0 != O::ComputedLow {
        return Err(error());
    }
    if header {
        if left.template[5].payload0 != c(1)
            || right.template[5].payload0 != bits(get(colors, 1)?, 1)
        {
            return Err(error());
        }
    } else {
        let next_slot = get(colors, 8)?;
        let copied = &left.template[5];
        if copied.source_slot != Some(next_slot)
            || copied.destination_slot != Some(left_slot)
            || copied.subject != c(u64::from(next_slot) | (u64::from(left_slot) << 16))
            || !pair_is(
                &copied.payload0,
                O::SlotGeneration(next_slot),
                O::SlotGeneration(left_slot),
                work,
            )?
            || !pair_is(&copied.payload1, O::ActivationId, c(1), work)?
            || right.template[5].payload0 != c(16)
        {
            return Err(error());
        }
    }
    for (op, fact, slot, nominal, kind, role, role_tag, parent, reserve_index, retained) in [
        (
            *predicate_op,
            predicate,
            predicate_slot,
            BOOL,
            SlotValueKind::Bool,
            SlotRole::ControlValue,
            9,
            *branch_op,
            10,
            None,
        ),
        (
            *left_op,
            left,
            left_slot,
            if header { RAW } else { 0 },
            SlotValueKind::Range,
            SlotRole::Expression,
            3,
            *predicate_op,
            4,
            Some(*right_op),
        ),
        (
            *right_op,
            right,
            right_slot,
            if header { 1 } else { RAW },
            SlotValueKind::Range,
            SlotRole::Expression,
            3,
            *predicate_op,
            4,
            None,
        ),
    ] {
        work(1)?;
        let [site] = fact.slots.as_slice() else {
            return Err(error());
        };
        let reserve = &fact.template[reserve_index];
        let publication = &fact.template[reserve_index + 1];
        let completed = &fact.template[reserve_index + 2];
        let normal = LifetimeExit {
            path: LifetimePath::Normal,
            operation: parent,
            kind: LifetimeExitKind::Vacant,
        };
        let retained = retained.map(|operation| LifetimeExit {
            path: LifetimePath::ConfiguredLimit,
            operation,
            kind: LifetimeExitKind::RetainedAtTerminal,
        });
        if site.operation != op
            || site.subject != op as u32
            || site.owner_function != COMPUTE
            || site.activation != ActivationSource::Current
            || site.generation != GenerationRule::NextForSemanticIdentity
            || site.color != slot
            || site.role != role
            || site.value_kind != kind
            || site.nominal_type != nominal
            || site.exits.len() != 1 + usize::from(retained.is_some())
            || site.exits[0] != normal
            || site.exits.get(1) != retained.as_ref()
            || reserve.destination_slot != Some(slot)
            || reserve.subject != c(u64::from(slot) | (1 << 16))
            || reserve.source_slot.is_some()
            || !triple_is(
                &reserve.payload0,
                O::NextSlotGeneration(slot),
                c(role_tag),
                c(1),
                work,
            )?
            || !pair_is(&reserve.payload1, id(op), word(nominal), work)?
            || publication.destination_slot != Some(slot)
            || (publication.kind == SlotWrite
                && (publication.subject != c(u64::from(slot) | (3 << 16))
                    || publication.source_slot.is_some()
                    || publication.payload1 != c(0)))
            || completed.condition != OnSuccess
            || completed.subject != O::WorkId
            || !pair_is(&completed.payload0, c(1), color(slot), work)?
            || !pair_is(&completed.payload1, O::ParentWorkId, id(parent), work)?
            || completed.completion
                != Some(Completion {
                    disposition: CompletionDisposition::Value,
                    result_slot: Some(slot),
                    target: CompletionTarget::ResumeParent {
                        parent_operation: parent as u32,
                    },
                })
        {
            return Err(error());
        }
    }
    Ok(())
}

fn check_suffixes<'a>(
    comparisons: &[Comparison; 2],
    mut next: impl FnMut() -> Result<Option<&'a LimitSuffix>, ExecutionError>,
    work: super::super::validate::SourceWork<'_>,
) -> Result<(), ExecutionError> {
    use CutKind::{ExpressionDepth as Depth, Fuel, LogicalStorage as Storage};
    for Comparison {
        branch, operands, ..
    } in comparisons
    {
        work(1)?;
        type FailedCut = (usize, CutKind, Option<u16>);
        let branch_cuts: &[FailedCut] = &[(0, Fuel, None), (2, Storage, Some(0))];
        let predicate_cuts: &[FailedCut] = &[
            (0, Fuel, None),
            (2, Depth, None),
            (3, Storage, Some(0)),
            (4, Storage, None),
            (9, Storage, None),
        ];
        let leaf_cuts: &[FailedCut] = &[(0, Fuel, None), (2, Depth, None), (3, Storage, Some(0))];
        for (operation, parent, cuts) in [
            (
                branch.operation,
                branch.true_successor.parent_operation as usize,
                branch_cuts,
            ),
            (branch.condition, branch.operation, predicate_cuts),
            (operands[0].operation as usize, branch.condition, leaf_cuts),
            (operands[1].operation as usize, branch.condition, leaf_cuts),
        ] {
            work(1)?;
            for &(index, kind, ordinal) in cuts {
                work(1)?;
                let found = next()?.ok_or_else(error)?;
                if found.operation != operation
                    || found.cut != kind
                    || found.cut_template_index != index
                    || found.storage_ordinal != ordinal
                {
                    return Err(error());
                }
                let (tag, before, after, primary) = lanes(kind);
                let [stop, leave, terminal] = found.steps.as_slice() else {
                    return Err(error());
                };
                if found.primary != primary
                    || stop.kind != LimitStop
                    || stop.cut != Some(kind)
                    || stop.activation != O::ActivationId
                    || stop.subject != c(tag)
                    || stop.payload0 != before
                    || stop.payload1 != after
                    || leave.kind != ActivationLeave
                    || leave.activation != c(0)
                    || leave.subject != O::ActivationId
                    || !pair_is(&leave.payload0, id(operation), id(parent), work)?
                    || !pair_is(&leave.payload1, word(NO_OPERATION), c(3), work)?
                    || terminal.kind != Terminal
                    || terminal.activation != O::ActivationId
                    || terminal.subject != word(primary)
                    || terminal.payload0 != O::CurrentFuel
                    || terminal.payload1 != O::StorageHighWater
                {
                    return Err(error());
                }
                for (offset, row) in found.steps.iter().enumerate() {
                    work(1)?;
                    let success = if offset == 2 {
                        ExitTarget::LimitUnwind
                    } else {
                        ExitTarget::Continue(offset + 1)
                    };
                    if row.condition != OnFailure
                        || row.success_target != success
                        || row.failure_target != ExitTarget::LimitUnwind
                        || (offset != 0 && row.cut.is_some())
                        || row.child.is_some()
                        || row.suspension_reason.is_some()
                        || row.completion.is_some()
                        || row.source_slot.is_some()
                        || row.destination_slot.is_some()
                        || row.slot_action.is_some()
                        || row.transfer.is_some()
                        || row.growth_component.is_some()
                        || row.mask_before != 0
                        || row.mask_after != 0
                        || row.detail != 0
                    {
                        return Err(error());
                    }
                }
            }
        }
    }
    if next()?.is_some() {
        return Err(error());
    }
    Ok(())
}

pub(in crate::execution::native) fn propose(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: &[Option<u16>; 40],
) -> Result<BranchOperations, ExecutionError> {
    let comparisons = source(plan, retained)?;
    check_geometry(plan, retained, &comparisons)?;
    let (facts, suffixes) = construct(plan, comparisons, colors, &mut TemplateAssembly::Retained)?;
    check(comparisons, &facts, &suffixes, colors)?;
    Ok(BranchOperations { facts, suffixes })
}

fn construct(
    plan: &NativePlanV1<'_>,
    comparisons: [Comparison; 2],
    colors: &[Option<u16>; 40],
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<([(usize, OperationFacts); 8], Vec<LimitSuffix>), ExecutionError> {
    let [a, b] = comparisons;
    let [a0, a1, a2, a3] = build(plan, a, colors, assembly)?;
    let [b0, b1, b2, b3] = build(plan, b, colors, assembly)?;
    assembly.work(8)?;
    let facts = [a0, a1, a2, a3, b0, b1, b2, b3];
    let suffixes = suffixes(&facts, assembly)?;
    Ok((facts, suffixes))
}

/// Construct Branch facts for the already checked original loop source and
/// geometry, then independently check the installed representation's rows.
pub(super) fn propose_accounted(
    plan: &NativePlanV1<'_>,
    comparisons: [Comparison; 2],
    colors: &[Option<u16>; 40],
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<BranchOperations, ExecutionError> {
    let TemplateAssembly::Accounted { attempt, cleanup } = &*assembly else {
        return Err(error());
    };
    attempt.require_executable(plan.executable)?;
    cleanup.require_attempt(attempt)?;
    let (facts, suffixes) = construct(plan, comparisons, colors, assembly)?;
    check_accounted(comparisons, &facts, &suffixes, colors, assembly)?;
    Ok(BranchOperations { facts, suffixes })
}

fn check(
    comparisons: [Comparison; 2],
    facts: &[(usize, OperationFacts); 8],
    suffixes: &[LimitSuffix],
    colors: &[Option<u16>; 40],
) -> Result<(), ExecutionError> {
    check_proposal(comparisons, facts, suffixes, colors, &|_| Ok(()))
}

fn check_accounted(
    comparisons: [Comparison; 2],
    facts: &[(usize, OperationFacts); 8],
    suffixes: &[LimitSuffix],
    colors: &[Option<u16>; 40],
    assembly: &TemplateAssembly<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    check_proposal(comparisons, facts, suffixes, colors, &|units| {
        assembly.work(units)
    })
}

fn check_proposal(
    comparisons: [Comparison; 2],
    facts: &[(usize, OperationFacts); 8],
    suffixes: &[LimitSuffix],
    colors: &[Option<u16>; 40],
    work: super::super::validate::SourceWork<'_>,
) -> Result<(), ExecutionError> {
    for (comparison, facts) in comparisons.into_iter().zip(facts.chunks_exact(4)) {
        work(4)?;
        let [(a, first), (b, second), (c, third), (d, fourth)] = facts else {
            return Err(error());
        };
        check_comparison(
            comparison,
            &[(*a, first), (*b, second), (*c, third), (*d, fourth)],
            colors,
            work,
        )?;
    }
    let mut suffixes = suffixes.iter();
    check_suffixes(&comparisons, || Ok(suffixes.next()), work)
}

impl Comparison {
    fn operations(self) -> [usize; 4] {
        [
            self.branch.operation,
            self.branch.condition,
            self.operands[0].operation as usize,
            self.operands[1].operation as usize,
        ]
    }
}

/// Verify the installed rows without cloning the already-owned templates.
pub(super) fn check_installed_accounted(
    plan: &NativePlanV1<'_>,
    comparisons: &[Comparison; 2],
    colors: &[Option<u16>; 40],
    assembly: &TemplateAssembly<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    let work = &|units| assembly.work(units);
    work(8)?;
    let [header, inner] = comparisons.map(Comparison::operations);
    let attached = |operation| -> Result<(usize, &OperationFacts), ExecutionError> {
        work(1)?;
        let fact = plan
            .operations
            .get(operation)
            .and_then(|row: &super::PlanOperation| row.facts.as_ref())
            .ok_or_else(error)?;
        Ok((operation, fact))
    };
    for (&comparison, [a, b, c, d]) in comparisons.iter().zip([header, inner]) {
        let facts = [attached(a)?, attached(b)?, attached(c)?, attached(d)?];
        check_comparison(comparison, &facts, colors, work)?;
    }
    let mut installed = plan.limit_suffixes.iter();
    check_suffixes(
        comparisons,
        || loop {
            work(1)?;
            let Some(suffix) = installed.next() else {
                return Ok(None);
            };
            work(header.len() + inner.len())?;
            if header.contains(&suffix.operation) || inner.contains(&suffix.operation) {
                return Ok(Some(suffix));
            }
        },
        work,
    )
}

#[cfg(test)]
fn reject_controls(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: &[Option<u16>; 40],
) -> Result<(), ExecutionError> {
    let original = propose(plan, retained, colors)?;
    let source = source(plan, retained)?;
    let rejected = |facts, suffixes| {
        check(source, facts, suffixes, colors)
            .is_err()
            .then_some(())
            .ok_or_else(error)
    };

    let mut facts = original.facts.clone();
    // Retain a valid false-condition event but try to queue the true successor.
    facts[0].1.template[7].completion = facts[0].1.template[6].completion;
    facts[0].1.template[7].payload1 = facts[0].1.template[6].payload1.clone();
    rejected(&facts, &original.suffixes)?;

    let mut facts = original.facts.clone();
    // Preserve the same retained State and source slot, but read x instead of left.
    facts[3].1.template[5].payload0 = bits(get(colors, 1)?, 0);
    rejected(&facts, &original.suffixes)?;

    let mut facts = original.facts.clone();
    // Preserve both operand rows and identities but reverse the ownership release.
    facts[1].1.template.swap(7, 8);
    finish_template(&mut facts[1].1.template);
    rejected(&facts, &original.suffixes)?;

    let mut facts = original.facts.clone();
    facts[6].1.slots[0].generation = GenerationRule::FirstForSemanticIdentity;
    rejected(&facts, &original.suffixes)?;

    let mut suffixes = original.suffixes.clone();
    suffixes[9].steps[1].payload0 = pack32(id(7), id(4));
    rejected(&original.facts, &suffixes)?;

    check(source, &original.facts, &original.suffixes, colors)
}

#[test]
fn compute_cl_m01_rejects_each_nonzero_branch_vacancy_payload() {
    use super::super::{admit, compute_loop_colors, fixture::Fixture};
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let retained = admit::admit(&fixture, root).unwrap();
    let plan = super::lower(&fixture, &retained).unwrap();
    let colors = compute_loop_colors::colors(&plan, &retained).unwrap();
    let original = propose(&plan, &retained, &colors).unwrap();
    let comparisons = source(&plan, &retained).unwrap();
    for (operation, row) in [(0, 4), (1, 7), (1, 8), (4, 4), (5, 7), (5, 8)] {
        for high in [false, true] {
            let mut facts = original.facts.clone();
            let row = &mut facts[operation].1.template[row];
            let payload = if high {
                &mut row.payload1
            } else {
                &mut row.payload0
            };
            assert_eq!(*payload, c(0));
            *payload = c(1);
            assert_eq!(
                check(comparisons, &facts, &original.suffixes, &colors),
                Err(ExecutionError::integrity("N1 Branch vacancy encoding")),
            );
        }
    }
    check(comparisons, &original.facts, &original.suffixes, &colors).unwrap();
}

#[test]
fn compute_loop_branch_facts_reject_wrong_exit_operand_custody_and_stop() {
    use super::super::{admit, compute_loop_colors, fixture::Fixture};
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let retained = admit::admit(&fixture, root).unwrap();
    let plan = super::lower(&fixture, &retained).unwrap();
    let colors = compute_loop_colors::colors(&plan, &retained).unwrap();
    let checked = propose(&plan, &retained, &colors).unwrap();
    assert_eq!(
        checked.facts.map(|(operation, _)| operation),
        [4, 5, 6, 7, 11, 12, 13, 14]
    );
    assert_eq!(checked.suffixes.len(), 26);
    reject_controls(&plan, &retained, &colors).unwrap();
}

#[test]
fn compute_loop_branch_denies_partial_recursive_operand() {
    use super::super::{
        admit, compute_loop_colors,
        fixture::{Fixture, Request},
    };
    use crate::execution::ErrorKind;
    use std::mem::size_of;

    // This component control uses an already proved source and colors. Its
    // limited attempt owns the new recursive operand allocations only.
    let request =
        Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), COMPUTE).unwrap();
    let retained = admit::admit(request.fixture(), COMPUTE).unwrap();
    let plan = super::lower(request.fixture(), &retained).unwrap();
    let comparisons = source(&plan, &retained).unwrap();
    let colors = compute_loop_colors::colors(&plan, &retained).unwrap();

    let operand_bytes = size_of::<O>();
    let storage = 3 * operand_bytes - 1;
    let work = 50_000;
    let attempt = request.begin_attempt(work, storage).unwrap();
    let run = || {
        attempt.work(0)?;
        // SAFETY: the tentative facts and every nested owner are destroyed
        // before this callback exits, including on a partially built pack.
        unsafe {
            attempt.with_temporary_scope(|cleanup| {
                let mut assembly = TemplateAssembly::Accounted {
                    attempt: &attempt,
                    cleanup,
                };
                propose_accounted(&plan, comparisons, &colors, &mut assembly).map(drop)
            })
        }
    };
    let failure = run().unwrap_err();
    assert_eq!(
        failure.kind,
        ErrorKind::ConfiguredLimit("N1 attempt storage")
    );
    let denial = attempt.construction_denial().unwrap();
    assert_eq!(
        (denial.resource, denial.requested, denial.available),
        ("storage", operand_bytes, operand_bytes - 1),
    );
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, 2 * operand_bytes, storage, 2)
    );
    let remaining = attempt.remaining();
    assert!(remaining.0 < work - 1);
    assert_eq!(run(), Err(failure.clone()));
    assert_eq!(attempt.construction_denial(), Some(denial));
    assert_eq!(attempt.remaining(), remaining);
    assert_eq!(attempt.finish_closed(), Err(failure));
    eprintln!("Branch OpReached third packed operand denied: requested {} bytes, {} available, two owners disposed",
        denial.requested, denial.available);
}
