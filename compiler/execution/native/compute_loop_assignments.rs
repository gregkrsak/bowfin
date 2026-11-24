//! Carrier templates for the original compute loop's two arms and its join.

use super::{
    contained_relationship, finish_template, operand_relationship, pack32, relationship_matches,
    scalar_leaf_template, template_base, ActivationSource, Completion, CompletionDisposition,
    CompletionTarget, CutKind, EventCondition, EventKind, EventOperand, ExitTarget, GenerationRule,
    LifetimeExit, LifetimeExitKind, LifetimePath, LimitSuffix, NativePlanV1, OperationFacts,
    PlanRole, Publication, Responsibility, SlotAction, SlotRole, SlotSite, SlotValueKind,
    SuspensionReason, TemplateStep, Transfer, NO_OPERAND, NO_OPERATION,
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

fn triple(a: O, b: O, d: O) -> O {
    O::Pack32_16_16(Box::new(a), Box::new(b), Box::new(d))
}

fn check_source(plan: &NativePlanV1<'_>, retained: &Contract<'_>) -> Result<(), ExecutionError> {
    let path = super::super::compute_plan::nominal_control_path(plan).map_err(|_| invalid())?;
    super::super::liveness::validate_compute_nominal_recurrence(plan, retained, &path)
        .map_err(|_| invalid())?;
    let root = retained.executable.function(COMPUTE)?;
    for (assignment, rhs, goto, field, nominal) in
        [(17, 18, 19, 0, 0), (20, 21, 24, 0, 0), (25, 26, 29, 1, 1)]
    {
        let op = &plan.operations[assignment];
        let block = root.block(op.block);
        let [Statement::CopyFieldAssign {
            owner: LocalId(0),
            record: RecordId(0),
            field: FieldId(field_id),
            value,
            ..
        }] = block.statements()
        else {
            return Err(invalid());
        };
        let goto_op = &plan.operations[goto];
        if *field_id != field
            || op.function != COMPUTE
            || op.statement != 0
            || op.role != PlanRole::Statement
            || op.children.as_slice() != [rhs]
            || goto_op.block != op.block
            || goto_op.statement != 1
            || goto_op.role != PlanRole::Terminator
            || !matches!(block.terminator(), Terminator::Goto { .. })
            || plan.operations[rhs].expression.as_ref() != Some(value)
            || value.ty != ExprType::Range(RangeTypeId(nominal))
        {
            return Err(invalid());
        }
        if rhs == 18 {
            if !matches!(&value.kind, ExprKind::Local(LocalId(1))) {
                return Err(invalid());
            }
        } else {
            let ExprKind::Binary {
                op: BinaryOp::Subtract,
                left,
                right,
            } = &value.kind
            else {
                return Err(invalid());
            };
            let expected_left = if rhs == 21 {
                ExprKind::Local(LocalId(1))
            } else {
                ExprKind::CopyFieldRead {
                    owner: Place::Local(LocalId(0)),
                    record: RecordId(0),
                    field: FieldId(1),
                }
            };
            if left.ty != value.ty
                || left.kind != expected_left
                || right.ty != ExprType::IntegerLiteral
                || !matches!(&right.kind, ExprKind::IntegerLiteral(1))
                || plan.operations[rhs].children.as_slice() != [rhs + 1, rhs + 2]
                || plan.operations[rhs + 1].expression.as_ref() != Some(left)
                || plan.operations[rhs + 2].expression.as_ref() != Some(right)
            {
                return Err(invalid());
            }
        }
    }
    Ok(())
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

fn reached(ordinal: u16, arity: u16) -> TemplateStep {
    template_base(
        OpReached,
        Always,
        O::WorkId,
        triple(O::ParentWorkId, c(ordinal), c(arity)),
        pack32(O::ContinuationOperation, O::ProducerOperation),
    )
}

fn suspend(owner: usize, operation: usize) -> TemplateStep {
    let mut row = template_base(
        OpSuspend,
        OnSuccess,
        O::WorkId,
        pack32(O::ChildWorkId, c(operation as u64)),
        pack32(c(owner as u64), c(1_u64)),
    );
    row.child = Some(operation);
    row.suspension_reason = Some(SuspensionReason::Child);
    row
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

fn reserve(operation: usize, color: u16, nominal: u32) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(color) | (1 << 16)),
        triple(O::NextSlotGeneration(color), c(3_u64), c(1_u64)),
        pack32(c(operation as u64), c(nominal)),
    );
    row.destination_slot = Some(color);
    row.slot_action = Some(SlotAction::Reserve);
    row
}

fn resume(color: u16, parent: usize) -> TemplateStep {
    let mut row = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        pack32(c(1_u64), c(color)),
        pack32(O::ParentWorkId, c(parent as u64)),
    );
    row.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(color),
        target: CompletionTarget::ResumeParent {
            parent_operation: parent as u32,
        },
    });
    row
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

fn slot(
    operation: usize,
    color: u16,
    nominal_type: u32,
    consumer: usize,
    halt: Option<usize>,
) -> SlotSite {
    let mut exits = vec![lifetime_exit(
        consumer,
        LifetimePath::Normal,
        LifetimeExitKind::Vacant,
    )];
    exits.extend(halt.map(retain_at));
    SlotSite {
        operation,
        role: SlotRole::Expression,
        subject: operation as u32,
        owner_function: COMPUTE,
        value_kind: SlotValueKind::Range,
        nominal_type,
        activation: ActivationSource::Current,
        generation: GenerationRule::NextForSemanticIdentity,
        color,
        exits,
    }
}

fn fact(
    depth: u8,
    parent: usize,
    slots: Vec<SlotSite>,
    mut template: Vec<TemplateStep>,
) -> OperationFacts {
    finish_template(&mut template);
    OperationFacts {
        fuel_charge: 1,
        structural_depth: depth,
        continuation: Some(parent),
        slots,
        template,
        responsibility: Responsibility::Generated,
    }
}

fn assignment(
    plan: &NativePlanV1<'_>,
    colors: &Colors,
    op: usize,
    rhs: usize,
    goto: usize,
    field: u32,
) -> Result<OperationFacts, ExecutionError> {
    let owner = color(colors, STATE)?;
    let child = color(colors, rhs)?;
    let next = contained_relationship(plan, ENTRY, op, goto, None)?;
    if owner == child || !relationship_matches(plan, next) {
        return Err(invalid());
    }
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
    halves[field as usize] = O::ValueBits {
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
    write.detail = field;
    let mut complete = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        pack32(c(3_u64), c(NO_OPERATION)),
        pack32(O::NextWorkId, c(next.operation)),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::NoValue,
        result_slot: None,
        target: CompletionTarget::Fresh { relationship: next },
    });
    Ok(fact(
        0,
        ENTRY,
        vec![],
        vec![
            cut(CutKind::Fuel, Always),
            reached(NO_OPERAND, 0),
            suspend(op, rhs),
            cut(CutKind::LogicalStorage, OnSuccess),
            write,
            vacancy(child),
            complete,
        ],
    ))
}

fn binary(
    colors: &Colors,
    operation: usize,
    parent: usize,
    nominal: u32,
) -> Result<OperationFacts, ExecutionError> {
    let result = color(colors, operation)?;
    let left = color(colors, operation + 1)?;
    let right = color(colors, operation + 2)?;
    if left == right {
        return Err(invalid());
    }
    Ok(fact(
        1,
        parent,
        vec![slot(operation, result, nominal, parent, Some(parent))],
        vec![
            cut(CutKind::Fuel, Always),
            reached(0, 1),
            cut(CutKind::ExpressionDepth, Always),
            suspend(operation, operation + 1),
            suspend(operation, operation + 2),
            vacancy(right),
            vacancy(left),
            cut(CutKind::LogicalStorage, OnSuccess),
            reserve(operation, result, nominal),
            available(result, O::ComputedLow),
            resume(result, parent),
        ],
    ))
}

fn leaf(
    plan: &NativePlanV1<'_>,
    colors: &Colors,
    operation: usize,
    parent: usize,
    depth: u8,
    nominal: u32,
    literal: Option<i64>,
    source: Option<usize>,
    halt: Option<usize>,
) -> Result<OperationFacts, ExecutionError> {
    let destination = color(colors, operation)?;
    let source = source.map(|source| color(colors, source)).transpose()?;
    let mut facts = scalar_leaf_template(
        plan,
        operation,
        SlotRole::Expression,
        destination,
        nominal,
        depth,
        parent,
        parent,
        LifetimePath::Normal,
        literal,
        source,
    )?;
    facts.slots = vec![slot(operation, destination, nominal, parent, halt)];
    Ok(facts)
}

fn field_read(colors: &Colors) -> Result<OperationFacts, ExecutionError> {
    let owner = color(colors, STATE)?;
    let result = color(colors, 27)?;
    if owner == result {
        return Err(invalid());
    }
    Ok(fact(
        2,
        26,
        vec![slot(27, result, 1, 26, Some(28))],
        vec![
            cut(CutKind::Fuel, Always),
            reached(0, 2),
            cut(CutKind::ExpressionDepth, Always),
            cut(CutKind::LogicalStorage, Always),
            reserve(27, result, 1),
            available(
                result,
                O::ValueBits {
                    slot: owner,
                    half: 1,
                },
            ),
            resume(result, 26),
        ],
    ))
}

fn build(
    plan: &NativePlanV1<'_>,
    colors: &Colors,
) -> Result<[(usize, OperationFacts); 10], ExecutionError> {
    Ok([
        (17, assignment(plan, colors, 17, 18, 19, 0)?),
        (
            18,
            leaf(plan, colors, 18, 17, 1, 0, None, Some(NEXT), Some(17))?,
        ),
        (20, assignment(plan, colors, 20, 21, 24, 0)?),
        (21, binary(colors, 21, 20, 0)?),
        (
            22,
            leaf(plan, colors, 22, 21, 2, 0, None, Some(NEXT), Some(23))?,
        ),
        (23, leaf(plan, colors, 23, 21, 2, RAW, Some(1), None, None)?),
        (25, assignment(plan, colors, 25, 26, 29, 1)?),
        (26, binary(colors, 26, 25, 1)?),
        (27, field_read(colors)?),
        (28, leaf(plan, colors, 28, 26, 2, RAW, Some(1), None, None)?),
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

fn suffix(operation: usize, ancestor: usize, index: usize, kind: CutKind) -> LimitSuffix {
    let (tag, primary, before, after) = cut_lanes(kind);
    let mut stop = template_base(LimitStop, OnFailure, c(tag), before, after);
    stop.cut = Some(kind);
    let mut leave = template_base(
        ActivationLeave,
        OnFailure,
        O::ActivationId,
        pack32(c(operation as u64), c(ancestor as u64)),
        pack32(c(NO_OPERATION), c(3_u64)),
    );
    leave.activation = c(0_u64);
    let terminal = template_base(
        Terminal,
        OnFailure,
        c(primary),
        O::CurrentFuel,
        O::StorageHighWater,
    );
    let mut steps = vec![stop, leave, terminal];
    steps[0].success_target = ExitTarget::Continue(1);
    steps[1].success_target = ExitTarget::Continue(2);
    steps[2].success_target = ExitTarget::LimitUnwind;
    for row in &mut steps {
        row.failure_target = ExitTarget::LimitUnwind;
    }
    LimitSuffix {
        operation,
        cut: kind,
        cut_template_index: index,
        storage_ordinal: (kind == CutKind::LogicalStorage).then_some(0),
        primary,
        steps,
    }
}

fn suffixes(facts: &[(usize, OperationFacts); 10]) -> Result<Vec<LimitSuffix>, ExecutionError> {
    let mut suffixes = Vec::with_capacity(27);
    for (operation, facts) in facts {
        let ancestor = facts.continuation.ok_or_else(invalid)?;
        for (index, row) in facts.template.iter().enumerate() {
            if let Some(kind) = row.cut {
                suffixes.push(suffix(*operation, ancestor, index, kind));
            }
        }
    }
    Ok(suffixes)
}

fn pack_is(operand: &O, low: O, high: O) -> bool {
    matches!(operand, O::Pack32(lhs, rhs) if **lhs == low && **rhs == high)
}

fn triple_is(operand: &O, low: O, mid: O, high: O) -> bool {
    matches!(operand, O::Pack32_16_16(lhs, middle, rhs)
        if **lhs == low && **middle == mid && **rhs == high)
}

fn check_suffix(
    suffix: &LimitSuffix,
    operation: usize,
    index: usize,
    ancestor: usize,
    kind: CutKind,
) -> bool {
    let (lanes, primary) = match kind {
        CutKind::Fuel => ((1, O::CurrentFuel, O::AttemptedFuel), 4),
        CutKind::ExpressionDepth => ((3, O::PriorExpressionDepth, O::ExpressionDepth), 6),
        CutKind::LogicalStorage => ((4, O::CurrentStorage, O::AttemptedStorage), 7),
        CutKind::CallDepth => return false,
    };
    let [stop, leave, terminal] = suffix.steps.as_slice() else {
        return false;
    };
    suffix.operation == operation
        && suffix.cut == kind
        && suffix.cut_template_index == index
        && suffix.storage_ordinal == (kind == CutKind::LogicalStorage).then_some(0)
        && suffix.primary == primary
        && suffix.steps.iter().all(|row| {
            row.condition == OnFailure
                && row.failure_target == ExitTarget::LimitUnwind
                && row.slot_action.is_none()
                && row.completion.is_none()
                && row.child.is_none()
        })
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
        && pack_is(&leave.payload0, c(operation as u64), c(ancestor as u64))
        && pack_is(&leave.payload1, c(NO_OPERATION), c(3_u64))
        && leave.success_target == ExitTarget::Continue(2)
        && terminal.cut.is_none()
        && terminal.activation == O::ActivationId
        && terminal.subject == c(primary)
        && terminal.payload0 == O::CurrentFuel
        && terminal.payload1 == O::StorageHighWater
        && terminal.success_target == ExitTarget::LimitUnwind
}

fn check_transfer(row: &TemplateStep, source: u16, destination: u16) -> bool {
    row.kind == EventKind::SlotTransfer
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
        )
        && pack_is(&row.payload1, O::ActivationId, c(1_u64))
}

fn check_vacancy(row: &TemplateStep, source: u16) -> bool {
    row.kind == SlotWrite
        && row.condition == OnSuccess
        && row.source_slot == Some(source)
        && row.destination_slot.is_none()
        && row.slot_action == Some(SlotAction::Vacate)
        && row.subject == c(u64::from(source) | (4 << 16))
        && row.payload0 == c(0_u64)
        && row.payload1 == c(0_u64)
}

fn check_suspend(row: &TemplateStep, owner: usize, child: usize) -> bool {
    row.kind == OpSuspend
        && row.condition == OnSuccess
        && row.subject == O::WorkId
        && row.child == Some(child)
        && row.suspension_reason == Some(SuspensionReason::Child)
        && pack_is(&row.payload0, O::ChildWorkId, c(child as u64))
        && pack_is(&row.payload1, c(owner as u64), c(1_u64))
}

fn check_commit(
    plan: &NativePlanV1<'_>,
    op: usize,
    rows: &[TemplateStep],
    colors: &Colors,
) -> Result<(), ExecutionError> {
    let [_, _, suspend, lookup, write, vacancy, next] = rows else {
        return Err(invalid());
    };
    let [rhs] = plan.operations[op].children.as_slice() else {
        return Err(invalid());
    };
    let original = plan.executable.function(COMPUTE)?;
    let block = original.block(plan.operations[op].block);
    let [Statement::CopyFieldAssign {
        field: FieldId(field),
        ..
    }] = block.statements()
    else {
        return Err(invalid());
    };
    let goto = op + if op == 17 { 2 } else { 4 };
    let source = color(colors, *rhs)?;
    let owner = color(colors, STATE)?;
    let expected_halves = [0, 1].map(|half| {
        if half == *field {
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
        operation: goto as u32,
        parent_operation: 0,
        operand_ordinal: NO_OPERAND,
        parent_operand_arity: 0,
        continuation_operation: 0,
        producer_operation: op as u32,
        selected_target: None,
    };
    if !check_suspend(suspend, op, *rhs)
        || lookup.condition != OnSuccess
        || write.kind != SlotWrite
        || write.condition != OnSuccess
        || write.source_slot != Some(source)
        || write.destination_slot != Some(owner)
        || write.slot_action != Some(SlotAction::InPlaceMutation)
        || write.subject != c(u64::from(owner) | (3 << 16))
        || [write.payload0.clone(), write.payload1.clone()] != expected_halves
        || (write.mask_before, write.mask_after, write.detail) != (3, 3, *field as u32)
        || !check_vacancy(vacancy, source)
        || next.kind != OpComplete
        || next.condition != OnSuccess
        || next.subject != O::WorkId
        || !pack_is(&next.payload0, c(3_u64), c(NO_OPERATION))
        || !pack_is(&next.payload1, O::NextWorkId, c(goto as u64))
        || next.completion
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
    plan: &NativePlanV1<'_>,
    operation: usize,
    parent: usize,
    halt: Option<usize>,
    facts: &OperationFacts,
    colors: &Colors,
) -> Result<(), ExecutionError> {
    let expression = plan.operations[operation]
        .expression
        .as_ref()
        .ok_or_else(invalid)?;
    let nominal = match expression.ty {
        ExprType::Range(RangeTypeId(id)) => id as u32,
        ExprType::IntegerLiteral => RAW,
        _ => return Err(invalid()),
    };
    let result = color(colors, operation)?;
    let [slot] = facts.slots.as_slice() else {
        return Err(invalid());
    };
    let mut exits = vec![LifetimeExit {
        operation: parent,
        path: LifetimePath::Normal,
        kind: LifetimeExitKind::Vacant,
    }];
    exits.extend(halt.map(|operation| LifetimeExit {
        operation,
        path: LifetimePath::ConfiguredLimit,
        kind: LifetimeExitKind::RetainedAtTerminal,
    }));
    if (slot.operation, slot.subject, slot.owner_function) != (operation, operation as u32, COMPUTE)
        || slot.role != SlotRole::Expression
        || slot.value_kind != SlotValueKind::Range
        || slot.nominal_type != nominal
        || slot.activation != ActivationSource::Current
        || slot.generation != GenerationRule::NextForSemanticIdentity
        || slot.color != result
        || slot.exits != exits
        || result == color(colors, STATE)?
        || result == color(colors, NEXT)?
    {
        return Err(invalid());
    }
    let rows = facts.template.as_slice();
    let load = match &expression.kind {
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            ..
        } => {
            let [_, _, _, lhs, rhs, take_right, take_left, publication, ..] = rows else {
                return Err(invalid());
            };
            let [left, right] = plan.operations[operation].children.as_slice() else {
                return Err(invalid());
            };
            if !check_suspend(lhs, operation, *left)
                || !check_suspend(rhs, operation, *right)
                || !check_vacancy(take_right, color(colors, *right)?)
                || !check_vacancy(take_left, color(colors, *left)?)
                || publication.condition != OnSuccess
                || rows.len() != 11
            {
                return Err(invalid());
            }
            Some(O::ComputedLow)
        }
        ExprKind::IntegerLiteral(value) => Some(c(*value as u64)),
        ExprKind::Local(LocalId(1)) => None,
        ExprKind::CopyFieldRead {
            field: FieldId(field),
            ..
        } => Some(O::ValueBits {
            slot: color(colors, STATE)?,
            half: *field as u8,
        }),
        _ => return Err(invalid()),
    };
    if rows.len() != 11 && (rows.len() != 7 || rows[3].condition != Always) {
        return Err(invalid());
    }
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
        )
        || !pack_is(&reserve.payload1, c(operation as u64), c(nominal))
        || complete.kind != OpComplete
        || complete.condition != OnSuccess
        || complete.subject != O::WorkId
        || !pack_is(&complete.payload0, c(1_u64), c(result))
        || !pack_is(&complete.payload1, O::ParentWorkId, c(parent as u64))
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
    } else if !check_transfer(publish, color(colors, NEXT)?, result) {
        return Err(invalid());
    }
    Ok(())
}

fn check_facts(
    plan: &NativePlanV1<'_>,
    colors: &Colors,
    facts: &[(usize, OperationFacts); 10],
    suffixes: &[LimitSuffix],
) -> Result<(), ExecutionError> {
    const FUEL: (usize, CutKind) = (0, CutKind::Fuel);
    const DEPTH: (usize, CutKind) = (2, CutKind::ExpressionDepth);
    const STORAGE: (usize, CutKind) = (3, CutKind::LogicalStorage);
    const FIELD_CUTS: &[(usize, CutKind)] = &[FUEL, STORAGE];
    const LEAF_CUTS: &[(usize, CutKind)] = &[FUEL, DEPTH, STORAGE];
    const BINARY_CUTS: &[(usize, CutKind)] = &[FUEL, DEPTH, (7, CutKind::LogicalStorage)];
    let specs = [
        (17, 0, 0, 7, FIELD_CUTS, None),
        (18, 17, 1, 7, LEAF_CUTS, Some(17)),
        (20, 0, 0, 7, FIELD_CUTS, None),
        (21, 20, 1, 11, BINARY_CUTS, Some(20)),
        (22, 21, 2, 7, LEAF_CUTS, Some(23)),
        (23, 21, 2, 7, LEAF_CUTS, None),
        (25, 0, 0, 7, FIELD_CUTS, None),
        (26, 25, 1, 11, BINARY_CUTS, Some(25)),
        (27, 26, 2, 7, LEAF_CUTS, Some(28)),
        (28, 26, 2, 7, LEAF_CUTS, None),
    ];
    let mut suffixes = suffixes.iter();
    for ((index, facts), (operation, parent, depth, length, cuts, halt)) in facts.iter().zip(specs)
    {
        if *index != operation
            || facts.fuel_charge != 1
            || facts.structural_depth != depth
            || facts.continuation != Some(parent)
            || facts.responsibility != Responsibility::Generated
            || facts.template.len() != length
        {
            return Err(invalid());
        }
        let operand = if depth == 0 {
            None
        } else {
            let ordinal = plan.operations[parent]
                .children
                .iter()
                .position(|child| *child == operation)
                .ok_or_else(invalid)?;
            let relationship = operand_relationship(plan, parent, ordinal)?;
            if !relationship_matches(plan, relationship)
                || relationship.operation as usize != operation
            {
                return Err(invalid());
            }
            Some(relationship)
        };
        let (ordinal, arity) = operand.map_or((NO_OPERAND, 0), |relationship| {
            (
                relationship.operand_ordinal,
                relationship.parent_operand_arity,
            )
        });
        let reached = &facts.template[1];
        if reached.kind != OpReached
            || reached.condition != Always
            || reached.subject != O::WorkId
            || !triple_is(&reached.payload0, O::ParentWorkId, c(ordinal), c(arity))
            || !pack_is(
                &reached.payload1,
                O::ContinuationOperation,
                O::ProducerOperation,
            )
        {
            return Err(invalid());
        }
        let mut anchors = cuts.iter().peekable();
        for (step, row) in facts.template.iter().enumerate() {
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
                || (row.kind != OpSuspend
                    && (row.child.is_some() || row.suspension_reason.is_some()))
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
                let (tag, before, after, condition) = match kind {
                    CutKind::Fuel => (1, O::CurrentFuel, O::AttemptedFuel, Always),
                    CutKind::ExpressionDepth => {
                        (3, O::PriorExpressionDepth, O::ExpressionDepth, Always)
                    }
                    CutKind::LogicalStorage => {
                        let condition = if depth == 0 || length == 11 {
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
                        suffixes.next().ok_or_else(invalid)?,
                        operation,
                        step,
                        parent,
                        kind,
                    )
                {
                    return Err(invalid());
                }
            }
        }
        if anchors.next().is_some() {
            return Err(invalid());
        }
        if depth == 0 {
            if !facts.slots.is_empty() {
                return Err(invalid());
            }
            check_commit(plan, operation, &facts.template, colors)?;
        } else {
            check_expression(plan, operation, parent, halt, facts, colors)?;
        }
    }
    if suffixes.next().is_some() {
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
    check_source(plan, retained)?;
    check_geometry(plan)?;
    let facts = build(plan, colors)?;
    let suffixes = suffixes(&facts)?;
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
