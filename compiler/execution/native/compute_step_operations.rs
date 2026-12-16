//! Original `compute`'s bounded `step` closure, before emission or replay.

use super::super::{
    carrier::SLOT_CAPACITY,
    compute_loop_colors::LoopSource,
    validate::{self, HoldStaticAssociation, SourceWork},
};
use super::{
    finish_template, scalar_leaf_rows, template_base, ActivationSource, Completion,
    CompletionDisposition, CompletionTarget, CutKind, EventCondition, EventKind, EventOperand,
    ExitTarget, GenerationRule, LifetimeExit, LifetimeExitKind, LifetimePath, LimitSuffix,
    NativePlanV1, OperationFacts, PlanRole, Publication, ReachRelationship, Responsibility,
    SlotAction, SlotRole, SlotSite, SlotValueKind, SuspensionReason, TemplateAssembly,
    TemplateStep, Transfer, NO_OPERAND, NO_OPERATION,
};
use crate::{
    execution::{
        contract::{Contract, Role},
        ExecutionError,
    },
    hir::{
        BinaryOp, ExprKind, ExprType, FieldId, FunctionId, LocalId, ParameterId, ParameterType,
        Place, RangeTypeId, RecordId, ValueType,
    },
    mir::{Statement, Terminator},
};
use CutKind::{CallDepth, ExpressionDepth, Fuel, LogicalStorage};
use EventCondition::{Always, OnCopy, OnFailure, OnSuccess};
use EventKind::{
    ActivationEnter, ActivationLeave, Cut, LimitStop, OpComplete, OpReached, OpSuspend,
    SlotTransfer, SlotWrite, Terminal,
};
use EventOperand as O;

const COMPUTE: FunctionId = FunctionId(2);
const STEP: FunctionId = FunctionId(1);
const WORD: RangeTypeId = RangeTypeId(0);
const CALL: usize = 9;
const ARG: usize = 10;
const ENTRY: usize = 35;
const RET: usize = 36;
const BINARY: usize = 37;
const LEFT: usize = 38;
const RIGHT: usize = 39;
const RAW: u32 = 0xffff_fffd;

pub(in crate::execution::native) struct StepOperations {
    pub(in crate::execution::native) facts: [(usize, OperationFacts); 5],
    pub(in crate::execution::native) suffixes: Vec<LimitSuffix>,
}

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 compute step closure facts")
}

fn c(value: impl Into<u64>) -> O {
    O::Constant(value.into())
}

fn id(value: usize) -> O {
    O::Constant(value as u64)
}

struct StepSource {
    raw: i64,
    operands: [ReachRelationship; 2],
}

fn step_source(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    hold: HoldStaticAssociation,
    work: SourceWork<'_>,
) -> Result<StepSource, ExecutionError> {
    work(1)?;
    if plan.root != COMPUTE
        || retained.entry() != COMPUTE
        || !std::ptr::eq(plan.executable, retained.executable)
        || (
            hold.caller,
            hold.callee,
            hold.call,
            hold.entry,
            hold.return_operation,
            hold.continuation,
            hold.arguments,
        ) != (
            COMPUTE,
            STEP,
            CALL as u32,
            ENTRY as u32,
            RET as u32,
            CALL as u32,
            1,
        )
    {
        return Err(invalid());
    }
    let caller = validate::source_function(plan, hold.caller, work)?;
    work(1)?;
    let call_site = &plan.operations[CALL];
    let call_block = validate::source_block(caller, call_site.block, work)?;
    work(1)?;
    let [Statement::Let {
        local: LocalId(1),
        initializer,
        ..
    }] = call_block.statements()
    else {
        return Err(invalid());
    };
    let ExprKind::Call {
        function: STEP,
        arguments,
    } = &initializer.kind
    else {
        return Err(invalid());
    };
    let [argument] = arguments.as_slice() else {
        return Err(invalid());
    };
    if initializer.ty != ExprType::Range(WORD)
        || argument.ty != ExprType::Range(WORD)
        || !matches!(
            &argument.kind,
            ExprKind::CopyFieldRead {
                owner: Place::Local(LocalId(0)),
                record: RecordId(0),
                field: FieldId(0)
            }
        )
        || call_site.children.as_slice() != [ARG]
        || !validate::expression_matches(
            call_site.expression.as_ref().ok_or_else(invalid)?,
            initializer,
            work,
        )?
        || !validate::expression_matches(
            plan.operations[ARG]
                .expression
                .as_ref()
                .ok_or_else(invalid)?,
            argument,
            work,
        )?
    {
        return Err(invalid());
    }
    let step = validate::source_function(plan, hold.callee, work)?;
    work(1)?;
    let function = retained
        .executable
        .program
        .function(hold.callee)
        .as_ordinary()
        .ok_or_else(invalid)?;
    let [parameter @ ParameterId(0)] = function.parameters.as_slice() else {
        return Err(invalid());
    };
    work(2)?;
    let mut blocks = step.blocks();
    let (block, body) = blocks.next().ok_or_else(invalid)?;
    if blocks.next().is_some()
        || block != step.entry()
        || !body.statements().is_empty()
        || function.return_type != Some(ValueType::Range(WORD))
        || retained.executable.program.parameter(*parameter).ty
            != ParameterType::Value(ValueType::Range(WORD))
    {
        return Err(invalid());
    }
    let Terminator::Return { value } = body.terminator() else {
        return Err(invalid());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &value.kind
    else {
        return Err(invalid());
    };
    let ExprKind::IntegerLiteral(raw @ -3) = &right.kind else {
        return Err(invalid());
    };
    if value.ty != ExprType::Range(WORD)
        || left.ty != ExprType::Range(WORD)
        || right.ty != ExprType::IntegerLiteral
        || !matches!(&left.kind, ExprKind::Parameter(id) if id == parameter)
        || plan.operations[RET].children != [BINARY]
        || plan.operations[BINARY].children != [LEFT, RIGHT]
    {
        return Err(invalid());
    }
    work(1)?;
    let entry = &plan.operations[ENTRY];
    if (
        entry.function,
        entry.block,
        entry.statement,
        entry.role,
        entry.contract_site,
        entry.origin,
    ) != (
        hold.callee,
        block,
        usize::MAX,
        PlanRole::Entry,
        None,
        retained.executable.program.function(hold.callee).span(),
    ) {
        return Err(invalid());
    }
    let origin = retained
        .executable
        .origin_with_work(hold.callee, block, || work(1))?
        .span;
    for (number, role, span, expression) in [
        (RET, Role::Terminator, origin, None),
        (BINARY, Role::Expression, value.span, Some(value)),
        (LEFT, Role::Expression, left.span, Some(left.as_ref())),
        (RIGHT, Role::Expression, right.span, Some(right.as_ref())),
    ] {
        let mut ordinal = None;
        for site in retained.sites() {
            work(1)?;
            if (
                site.function,
                site.block,
                site.statement,
                site.role,
                site.origin,
            ) == (hold.callee, block, 0, role, span)
                && ordinal.replace(site.ordinal).is_some()
            {
                return Err(invalid());
            }
        }
        let contract_site = ordinal.ok_or_else(invalid)?;
        work(1)?;
        let op = &plan.operations[number];
        let intended_role = if expression.is_some() {
            PlanRole::Expression
        } else {
            PlanRole::Terminator
        };
        if (
            op.function,
            op.block,
            op.statement,
            op.role,
            op.origin,
            op.contract_site,
        ) != (
            hold.callee,
            block,
            0,
            intended_role,
            span,
            Some(contract_site),
        ) || match (op.expression.as_ref(), expression) {
            (Some(proposed), Some(source)) => {
                !validate::expression_matches(proposed, source, work)?
            }
            (None, None) => false,
            _ => true,
        } {
            return Err(invalid());
        }
    }
    // Left/right operand relationships are checked in written MIR order.
    work(2)?;
    let operands = [LEFT as u32, RIGHT as u32].map(|operation| ReachRelationship {
        operation,
        parent_operation: BINARY as u32,
        operand_ordinal: if operation == LEFT as u32 { 0 } else { 1 },
        parent_operand_arity: 2,
        continuation_operation: BINARY as u32,
        producer_operation: BINARY as u32,
        selected_target: None,
    });
    let mut found = [0; 2];
    for row in &plan.relationships {
        work(2)?;
        for (count, expected) in found.iter_mut().zip(operands) {
            *count += usize::from(*row == expected);
        }
    }
    if found != [1, 1] {
        return Err(invalid());
    }
    Ok(StepSource {
        raw: *raw,
        operands,
    })
}

fn check_scope(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    raw: i64,
) -> Result<(), ExecutionError> {
    use super::super::{compute_plan, liveness};
    use super::{GeometryVector, VectorState};
    let path = compute_plan::nominal_control_path(plan).map_err(|_| invalid())?;
    liveness::validate_compute_nominal_recurrence(plan, retained, &path).map_err(|_| invalid())?;
    let word = retained.executable.program.range(WORD);
    if path.len() != 64
        || path.iter().any(|row| {
            let value = i128::from(row.before_x) - i128::from(raw);
            value != i128::from(row.next)
                || !(i128::from(word.min)..=i128::from(word.max)).contains(&value)
        })
    {
        return Err(invalid());
    }
    let book = compute_plan::nominal_loop_geometry(plan).map_err(|_| invalid())?;
    let mut rows = book
        .rows()
        .iter()
        .filter(|row| (ENTRY..=RIGHT).contains(&row.operation));
    for occurrence in 1..=64 {
        for (operation, before, publication, tasks, values) in [
            (ENTRY, 1264, Publication::Frame, 2, 1),
            (LEFT, 1328, Publication::Value, 5, 0),
            (RIGHT, 1328, Publication::Value, 4, 1),
            (BINARY, 1328, Publication::Value, 3, 0),
            (RET, 1328, Publication::Value, 2, 0),
        ] {
            let row = rows.next().ok_or_else(invalid)?;
            let frames = if operation == ENTRY { 1 } else { 2 };
            if (
                row.operation,
                row.occurrence,
                row.cut_ordinal,
                row.publication,
                row.current_bytes,
                row.prospective_bytes,
                row.live_frames_before,
                row.live_tasks_before,
                row.live_values_before,
                row.succeeded,
                row.retained,
            ) != (
                operation,
                occurrence,
                0,
                publication,
                before,
                1328,
                frames,
                tasks,
                values,
                true,
                true,
            ) {
                return Err(invalid());
            }
            let components = row.components.iter().map(|component| {
                (
                    component.vector,
                    component.instance,
                    component.before,
                    component.after,
                    component.unit_bytes,
                    component.grows,
                )
            });
            let bounds = |length, capacity| VectorState { length, capacity };
            let frame = [
                (
                    GeometryVector::Frames,
                    0,
                    bounds(1, 2),
                    bounds(1, 2),
                    88,
                    false,
                ),
                (
                    GeometryVector::FrameSlots,
                    occurrence + 2,
                    bounds(0, 0),
                    bounds(0, 1),
                    64,
                    true,
                ),
            ];
            let scalar = [(
                GeometryVector::Values,
                0,
                bounds(values, 2),
                bounds(values, 2),
                48,
                false,
            )];
            let expected = if operation == ENTRY {
                &frame[..]
            } else {
                &scalar[..]
            };
            if components.ne(expected.iter().copied()) {
                return Err(invalid());
            }
        }
    }
    if rows.next().is_some() {
        return Err(invalid());
    }
    Ok(())
}

fn cut_lanes(kind: CutKind) -> (u32, u32, O, O) {
    match kind {
        Fuel => (1, 4, O::CurrentFuel, O::AttemptedFuel),
        CallDepth => (2, 5, O::PriorCallDepth, O::CallDepth),
        ExpressionDepth => (3, 6, O::PriorExpressionDepth, O::ExpressionDepth),
        LogicalStorage => (4, 7, O::CurrentStorage, O::AttemptedStorage),
    }
}

fn cut(kind: CutKind, condition: EventCondition) -> TemplateStep {
    let (tag, _, before, after) = cut_lanes(kind);
    let mut row = template_base(Cut, condition, c(tag), before, after);
    row.cut = Some(kind);
    row
}

fn reached(
    ordinal: u16,
    arity: u16,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    Ok(template_base(
        OpReached,
        Always,
        O::WorkId,
        assembly.triple(O::ParentWorkId, c(ordinal), c(arity))?,
        assembly.pair(O::ContinuationOperation, O::ProducerOperation)?,
    ))
}

fn suspend(
    parent: usize,
    child: usize,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        OpSuspend,
        OnSuccess,
        O::WorkId,
        assembly.pair(O::ChildWorkId, id(child))?,
        assembly.pair(id(parent), c(1_u32))?,
    );
    row.child = Some(child);
    row.suspension_reason = Some(SuspensionReason::Child);
    Ok(row)
}

fn complete(
    color: u16,
    parent: usize,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        assembly.pair(c(1_u32), c(color))?,
        assembly.pair(O::ParentWorkId, id(parent))?,
    );
    row.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(color),
        target: CompletionTarget::ResumeParent {
            parent_operation: parent as u32,
        },
    });
    Ok(row)
}

fn slot_subject(color: u16, action: u32) -> O {
    c(u32::from(color) | (action << 16))
}

fn reserve(
    color: u16,
    role: u32,
    subject: usize,
    activation: O,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        slot_subject(color, 1),
        assembly.triple(O::NextSlotGeneration(color), c(role), c(1_u32))?,
        assembly.pair(id(subject), c(0_u32))?,
    );
    row.activation = activation;
    row.destination_slot = Some(color);
    row.slot_action = Some(SlotAction::Reserve);
    Ok(row)
}

fn copy(
    source: u16,
    destination: u16,
    destination_activation: O,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        SlotTransfer,
        OnCopy,
        c(u32::from(source) | (u32::from(destination) << 16)),
        assembly.pair(O::SlotGeneration(source), O::SlotGeneration(destination))?,
        assembly.pair(destination_activation, c(1_u32))?,
    );
    row.source_slot = Some(source);
    row.destination_slot = Some(destination);
    row.transfer = Some(Transfer::Copy);
    Ok(row)
}

fn vacate(color: u16, activation: O, condition: EventCondition) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        condition,
        slot_subject(color, 4),
        c(0_u32),
        c(0_u32),
    );
    row.activation = activation;
    row.source_slot = Some(color);
    row.slot_action = Some(SlotAction::Vacate);
    row
}

fn exit(path: LifetimePath, operation: usize, kind: LifetimeExitKind) -> LifetimeExit {
    LifetimeExit {
        path,
        operation,
        kind,
    }
}

fn retained_at(operation: usize) -> LifetimeExit {
    exit(
        LifetimePath::ConfiguredLimit,
        operation,
        LifetimeExitKind::RetainedAtTerminal,
    )
}

fn slots(
    operation: usize,
    role: SlotRole,
    subject: u32,
    color: u16,
    retained: &[usize],
    retire: usize,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<Vec<SlotSite>, ExecutionError> {
    let mut exits = assembly.rows(1 + retained.len())?;
    assembly.work(1)?;
    exits.push(exit(LifetimePath::Normal, retire, LifetimeExitKind::Vacant));
    for &operation in retained {
        assembly.work(1)?;
        exits.push(retained_at(operation));
    }
    let mut slots = assembly.rows(1)?;
    assembly.work(1)?;
    slots.push(SlotSite {
        operation,
        role,
        subject,
        owner_function: STEP,
        value_kind: SlotValueKind::Range,
        nominal_type: 0,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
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
    assembly.work(template.len() + 1)?;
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

fn build(
    source: StepSource,
    [hold, argument, parameter, result, left, right]: [u16; 6],
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<[(usize, OperationFacts); 5], ExecutionError> {
    let mut entry = assembly.rows(9)?;
    assembly.work(9)?;
    entry.extend([
        cut(Fuel, Always),
        reached(NO_OPERAND, 0, assembly)?,
        cut(CallDepth, Always),
        cut(LogicalStorage, Always),
        template_base(
            ActivationEnter,
            OnSuccess,
            O::ActivationId,
            assembly.pair(id(STEP.0), id(CALL))?,
            assembly.triple(id(CALL), c(1_u32), c(hold))?,
        ),
        reserve(parameter, 1, 0, O::ActivationId, assembly)?,
        copy(argument, parameter, O::ActivationId, assembly)?,
        vacate(argument, O::ParentActivationId, OnCopy),
        complete(hold, CALL, assembly)?,
    ]);
    assembly.work(5)?;
    for row in &mut entry[..5] {
        row.activation = O::ParentActivationId;
    }
    let mut returned = assembly.rows(10)?;
    assembly.work(10)?;
    let mut leave = template_base(
        ActivationLeave,
        OnSuccess,
        O::ActivationId,
        assembly.pair(id(RET), id(CALL))?,
        assembly.pair(c(hold), c(1_u32))?,
    );
    leave.activation = O::ParentActivationId;
    returned.extend([
        cut(Fuel, Always),
        reached(NO_OPERAND, 0, assembly)?,
        suspend(RET, BINARY, assembly)?,
        cut(LogicalStorage, OnSuccess),
        reserve(hold, 6, CALL, O::ParentActivationId, assembly)?,
        copy(result, hold, O::ParentActivationId, assembly)?,
        vacate(result, O::ActivationId, OnSuccess),
        vacate(parameter, O::ActivationId, OnSuccess),
        leave,
        complete(hold, ENTRY, assembly)?,
    ]);
    let mut binary = assembly.rows(11)?;
    assembly.work(11)?;
    let mut available = template_base(
        SlotWrite,
        OnSuccess,
        slot_subject(result, 3),
        O::ComputedLow,
        c(0_u32),
    );
    available.destination_slot = Some(result);
    available.slot_action = Some(SlotAction::Available);
    binary.extend([
        cut(Fuel, Always),
        reached(0, 1, assembly)?,
        cut(ExpressionDepth, Always),
        suspend(BINARY, LEFT, assembly)?,
        suspend(BINARY, RIGHT, assembly)?,
        vacate(right, O::ActivationId, OnSuccess),
        vacate(left, O::ActivationId, OnSuccess),
        cut(LogicalStorage, OnSuccess),
        reserve(result, 3, BINARY, O::ActivationId, assembly)?,
        available,
        complete(result, RET, assembly)?,
    ]);
    let [left_incoming, right_incoming] = source.operands;
    let left = scalar_leaf_rows(
        STEP,
        left_incoming,
        SlotRole::Expression,
        left,
        0,
        2,
        BINARY,
        LifetimePath::Normal,
        None,
        Some(parameter),
        Some(RIGHT),
        assembly,
    )?;
    let right = scalar_leaf_rows(
        STEP,
        right_incoming,
        SlotRole::Expression,
        right,
        RAW,
        2,
        BINARY,
        LifetimePath::Normal,
        Some(source.raw),
        None,
        None,
        assembly,
    )?;
    let parameter = slots(
        ENTRY,
        SlotRole::Parameter,
        0,
        parameter,
        &[RET, BINARY, LEFT, RIGHT],
        RET,
        assembly,
    )?;
    let result = slots(
        BINARY,
        SlotRole::Expression,
        BINARY as u32,
        result,
        &[RET],
        RET,
        assembly,
    )?;
    Ok([
        (ENTRY, fact(0, CALL, parameter, entry, assembly)?),
        (RET, fact(0, ENTRY, Vec::new(), returned, assembly)?),
        (BINARY, fact(1, RET, result, binary, assembly)?),
        (LEFT, left),
        (RIGHT, right),
    ])
}

fn pair_is(row: &O, low: O, high: O, work: SourceWork<'_>) -> Result<bool, ExecutionError> {
    work(3)?;
    Ok(matches!(row, O::Pack32(a, b) if **a == low && **b == high))
}

fn triple_is(
    row: &O,
    low: O,
    middle: O,
    high: O,
    work: SourceWork<'_>,
) -> Result<bool, ExecutionError> {
    work(4)?;
    Ok(matches!(row, O::Pack32_16_16(a, b, c) if **a == low && **b == middle && **c == high))
}

fn check_facts(
    facts: &[(usize, OperationFacts); 5],
    colors: [u16; 6],
) -> Result<(), ExecutionError> {
    check_fact_rows(
        facts.each_ref().map(|(id, fact)| (*id, fact)),
        colors,
        -3,
        &|_| Ok(()),
    )
}

fn check_fact_rows(
    facts: [(usize, &OperationFacts); 5],
    colors: [u16; 6],
    raw: i64,
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    let [hold, argument, parameter, result, left, right] = colors;
    let cut = |kind, condition| (Cut, condition, Some(kind));
    let event = |kind, condition| (kind, condition, None);
    let fuel = cut(Fuel, Always);
    let storage = cut(LogicalStorage, OnSuccess);
    let reached = event(OpReached, Always);
    let suspend = event(OpSuspend, OnSuccess);
    let write = event(SlotWrite, OnSuccess);
    let complete = event(OpComplete, OnSuccess);
    let copy = event(SlotTransfer, OnCopy);
    let leaf = [
        fuel,
        reached,
        cut(ExpressionDepth, Always),
        cut(LogicalStorage, Always),
        write,
        copy,
        complete,
    ];
    let signatures: [&[_]; 5] = [
        &[
            fuel,
            reached,
            cut(CallDepth, Always),
            cut(LogicalStorage, Always),
            event(ActivationEnter, OnSuccess),
            write,
            copy,
            event(SlotWrite, OnCopy),
            complete,
        ],
        &[
            fuel,
            reached,
            suspend,
            storage,
            write,
            copy,
            write,
            write,
            event(ActivationLeave, OnSuccess),
            complete,
        ],
        &[
            fuel,
            reached,
            cut(ExpressionDepth, Always),
            suspend,
            suspend,
            write,
            write,
            storage,
            write,
            write,
            complete,
        ],
        &leaf,
        &[leaf[0], leaf[1], leaf[2], leaf[3], write, write, complete],
    ];
    let ancestry = [
        (ENTRY, CALL, 0, hold),
        (RET, ENTRY, 0, hold),
        (BINARY, RET, 1, result),
        (LEFT, BINARY, 2, left),
        (RIGHT, BINARY, 2, right),
    ];
    for (((operation, facts), (expected, parent, depth, result)), signature) in
        facts.into_iter().zip(ancestry).zip(signatures)
    {
        work(1)?;
        if (
            operation,
            facts.continuation,
            facts.fuel_charge,
            facts.structural_depth,
            facts.responsibility,
            facts.template.len(),
        ) != (
            expected,
            Some(parent),
            1,
            depth,
            Responsibility::Generated,
            signature.len(),
        ) {
            return Err(invalid());
        }
        for (index, (row, expected)) in facts.template.iter().zip(signature).enumerate() {
            work(1)?;
            let next = if index + 1 < signature.len() {
                ExitTarget::Continue(index + 1)
            } else {
                ExitTarget::Return
            };
            let failed = if index == 1 || (index > 1 && row.cut.is_some()) {
                ExitTarget::LimitUnwind
            } else {
                next
            };
            let activation = if (operation == ENTRY && (index < 5 || index == 7))
                || (operation == RET && (index == 4 || index == 8))
            {
                O::ParentActivationId
            } else {
                O::ActivationId
            };
            if (row.kind, row.condition, row.cut) != *expected
                || (
                    row.success_target,
                    row.failure_target,
                    &row.activation,
                    row.growth_component,
                    row.mask_before,
                    row.mask_after,
                    row.detail,
                ) != (next, failed, &activation, None, 0, 0, 0)
                || (row.kind != OpSuspend
                    && (row.child.is_some() || row.suspension_reason.is_some()))
                || (row.kind != OpComplete && row.completion.is_some())
                || (!matches!(row.kind, SlotWrite | SlotTransfer)
                    && (row.source_slot.is_some()
                        || row.destination_slot.is_some()
                        || row.slot_action.is_some()
                        || row.transfer.is_some()))
            {
                return Err(invalid());
            }
            if let Some(cut) = row.cut {
                work(3)?;
                let (tag, _, before, after) = cut_lanes(cut);
                if (&row.subject, &row.payload0, &row.payload1) != (&c(tag), &before, &after) {
                    return Err(invalid());
                }
            }
        }
        let (ordinal, arity) = match operation {
            ENTRY | RET => (NO_OPERAND, 0_u16),
            BINARY => (0, 1),
            LEFT => (0, 2),
            RIGHT => (1, 2),
            _ => return Err(invalid()),
        };
        work(2)?;
        let reach = &facts.template[1];
        let completion = facts.template.last().ok_or_else(invalid)?;
        if reach.subject != O::WorkId
            || !triple_is(&reach.payload0, O::ParentWorkId, c(ordinal), c(arity), work)?
            || !pair_is(
                &reach.payload1,
                O::ContinuationOperation,
                O::ProducerOperation,
                work,
            )?
            || completion.subject != O::WorkId
            || !pair_is(&completion.payload0, c(1_u32), c(result), work)?
            || !pair_is(&completion.payload1, O::ParentWorkId, id(parent), work)?
            || completion.completion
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
    }

    work(2)?;
    let [(_, entry), (_, ret), (_, binary), (_, lhs), (_, rhs)] = facts;
    let (enter, leave) = (&entry.template[4], &ret.template[8]);
    if enter.subject != O::ActivationId
        || !pair_is(&enter.payload0, id(STEP.0), id(CALL), work)?
        || !triple_is(&enter.payload1, id(CALL), c(1_u32), c(hold), work)?
        || leave.subject != O::ActivationId
        || !pair_is(&leave.payload0, id(RET), id(CALL), work)?
        || !pair_is(&leave.payload1, c(hold), c(1_u32), work)?
    {
        return Err(invalid());
    }
    for (row, owner, child) in [
        (&ret.template[2], RET, BINARY),
        (&binary.template[3], BINARY, LEFT),
        (&binary.template[4], BINARY, RIGHT),
    ] {
        work(1)?;
        if row.child != Some(child)
            || row.suspension_reason != Some(SuspensionReason::Child)
            || row.subject != O::WorkId
            || !pair_is(&row.payload0, O::ChildWorkId, id(child), work)?
            || !pair_is(&row.payload1, id(owner), c(1_u32), work)?
        {
            return Err(invalid());
        }
    }

    // The Return publishes into its caller's held result index. The callee
    // still owns the transfer event and the copied scalar at this boundary.
    if !pair_is(
        &ret.template[5].payload1,
        O::ParentActivationId,
        c(1_u32),
        work,
    )? {
        return Err(ExecutionError::integrity(
            "N1 compute step Return destination activation",
        ));
    }
    for (row, src, dst, who) in [
        (&entry.template[6], argument, parameter, O::ActivationId),
        (&ret.template[5], result, hold, O::ParentActivationId),
        (&lhs.template[5], parameter, left, O::ActivationId),
    ] {
        work(1)?;
        if (
            row.source_slot,
            row.destination_slot,
            row.slot_action,
            row.transfer,
        ) != (Some(src), Some(dst), None, Some(Transfer::Copy))
            || row.subject != c(u32::from(src) | (u32::from(dst) << 16))
            || !pair_is(
                &row.payload0,
                O::SlotGeneration(src),
                O::SlotGeneration(dst),
                work,
            )?
            || !pair_is(&row.payload1, who, c(1_u32), work)?
        {
            return Err(invalid());
        }
    }
    for (row, color) in [
        (&entry.template[7], argument),
        (&ret.template[6], result),
        (&ret.template[7], parameter),
        (&binary.template[5], right),
        (&binary.template[6], left),
    ] {
        work(3)?;
        if (
            row.source_slot,
            row.destination_slot,
            row.slot_action,
            row.transfer,
        ) != (Some(color), None, Some(SlotAction::Vacate), None)
            || (&row.subject, &row.payload0, &row.payload1)
                != (&slot_subject(color, 4), &c(0_u32), &c(0_u32))
        {
            return Err(invalid());
        }
    }
    for (row, color, role, subject, nominal) in [
        (&entry.template[5], parameter, 1_u32, 0, WORD.0 as u32),
        (&ret.template[4], hold, 6, CALL, WORD.0 as u32),
        (&binary.template[8], result, 3, BINARY, WORD.0 as u32),
        (&lhs.template[4], left, 3, LEFT, WORD.0 as u32),
        (&rhs.template[4], right, 3, RIGHT, RAW),
    ] {
        work(1)?;
        if (
            row.source_slot,
            row.destination_slot,
            row.slot_action,
            row.transfer,
        ) != (None, Some(color), Some(SlotAction::Reserve), None)
            || row.subject != slot_subject(color, 1)
            || !triple_is(
                &row.payload0,
                O::NextSlotGeneration(color),
                c(role),
                c(1_u32),
                work,
            )?
            || !pair_is(&row.payload1, id(subject), c(nominal), work)?
        {
            return Err(invalid());
        }
    }
    for (row, color, low) in [
        (&binary.template[9], result, O::ComputedLow),
        (&rhs.template[5], right, c(raw as u64)),
    ] {
        work(3)?;
        if (
            row.source_slot,
            row.destination_slot,
            row.slot_action,
            row.transfer,
        ) != (None, Some(color), Some(SlotAction::Available), None)
            || (&row.subject, &row.payload0, &row.payload1)
                != (&slot_subject(color, 3), &low, &c(0_u32))
        {
            return Err(invalid());
        }
    }
    work(1)?;
    if !ret.slots.is_empty() {
        return Err(invalid());
    }
    for (facts, operation, role, subject, nominal, color, retire, held_at) in [
        (
            entry,
            ENTRY,
            SlotRole::Parameter,
            0,
            WORD.0 as u32,
            parameter,
            RET,
            &[RET, BINARY, LEFT, RIGHT][..],
        ),
        (
            binary,
            BINARY,
            SlotRole::Expression,
            BINARY,
            WORD.0 as u32,
            result,
            RET,
            &[RET][..],
        ),
        (
            lhs,
            LEFT,
            SlotRole::Expression,
            LEFT,
            WORD.0 as u32,
            left,
            BINARY,
            &[RIGHT][..],
        ),
        (
            rhs,
            RIGHT,
            SlotRole::Expression,
            RIGHT,
            RAW,
            right,
            BINARY,
            &[][..],
        ),
    ] {
        work(1)?;
        let [slot] = facts.slots.as_slice() else {
            return Err(invalid());
        };
        if (
            slot.operation,
            slot.role,
            slot.subject,
            slot.owner_function,
            slot.value_kind,
            slot.nominal_type,
            slot.activation,
            slot.generation,
            slot.color,
            slot.exits.len(),
        ) != (
            operation,
            role,
            subject as u32,
            STEP,
            SlotValueKind::Range,
            nominal,
            ActivationSource::Current,
            GenerationRule::FirstForSemanticIdentity,
            color,
            held_at.len() + 1,
        ) {
            return Err(invalid());
        }
        for (actual, expected) in slot.exits.iter().zip(
            std::iter::once(exit(LifetimePath::Normal, retire, LifetimeExitKind::Vacant))
                .chain(held_at.iter().copied().map(retained_at)),
        ) {
            work(1)?;
            if *actual != expected {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

fn leave_failure(
    operation: usize,
    ancestor: usize,
    subject: O,
    activation: O,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        ActivationLeave,
        OnFailure,
        subject,
        assembly.pair(id(operation), id(ancestor))?,
        assembly.pair(c(NO_OPERATION), c(3_u32))?,
    );
    row.activation = activation;
    Ok(row)
}

fn build_suffixes(
    facts: &[(usize, OperationFacts); 5],
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<Vec<LimitSuffix>, ExecutionError> {
    const SUFFIXES: usize = 14;
    let mut suffixes = assembly.rows(SUFFIXES)?;
    for ((operation, facts), ancestor) in
        facts
            .iter()
            .zip([None, Some(ENTRY), Some(RET), Some(BINARY), Some(BINARY)])
    {
        assembly.work(1)?;
        let activation = || {
            if ancestor.is_some() {
                O::ActivationId
            } else {
                O::ParentActivationId
            }
        };
        for (index, row) in facts.template.iter().enumerate() {
            assembly.work(1)?;
            let Some(kind) = row.cut else { continue };
            if suffixes.len() == SUFFIXES {
                return Err(invalid());
            }
            let mut steps = assembly.rows(3 + usize::from(ancestor.is_some()))?;
            assembly.work(steps.capacity() + 1)?;
            let (tag, primary, before, after) = cut_lanes(kind);
            let mut stop = template_base(LimitStop, OnFailure, c(tag), before, after);
            stop.cut = Some(kind);
            stop.activation = activation();
            let mut terminal = template_base(
                Terminal,
                OnFailure,
                c(primary),
                O::CurrentFuel,
                O::StorageHighWater,
            );
            terminal.activation = activation();
            steps.push(stop);
            if let Some(ancestor) = ancestor {
                steps.push(leave_failure(
                    *operation,
                    ancestor,
                    O::ActivationId,
                    O::ParentActivationId,
                    assembly,
                )?);
            }
            steps.push(leave_failure(
                *operation,
                CALL,
                O::ParentActivationId,
                c(0_u32),
                assembly,
            )?);
            steps.push(terminal);
            let len = steps.len();
            assembly.work(len)?;
            for (i, row) in steps.iter_mut().enumerate() {
                row.success_target = if i + 1 < len {
                    ExitTarget::Continue(i + 1)
                } else {
                    ExitTarget::LimitUnwind
                };
                row.failure_target = ExitTarget::LimitUnwind;
            }
            suffixes.push(LimitSuffix {
                operation: *operation,
                cut: kind,
                cut_template_index: index,
                storage_ordinal: (kind == LogicalStorage).then_some(0),
                primary,
                steps,
            });
        }
    }
    if suffixes.len() != SUFFIXES {
        return Err(invalid());
    }
    Ok(suffixes)
}

fn check_suffixes(plan: &NativePlanV1<'_>, suffixes: &[LimitSuffix]) -> Result<(), ExecutionError> {
    for (operation, parent) in [
        (ENTRY, CALL),
        (RET, ENTRY),
        (BINARY, RET),
        (LEFT, BINARY),
        (RIGHT, BINARY),
    ] {
        let mut incoming = plan
            .relationships
            .iter()
            .filter(|row| row.operation as usize == operation);
        if incoming.next().map(|row| row.parent_operation as usize) != Some(parent)
            || incoming.next().is_some()
        {
            return Err(invalid());
        }
    }
    let mut rows = suffixes.iter();
    check_suffix_rows(&mut || Ok(rows.next()), &|_| Ok(()))
}

fn check_suffix_rows<'a>(
    next: &mut impl FnMut() -> Result<Option<&'a LimitSuffix>, ExecutionError>,
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    let keys = [
        (ENTRY, 0, Fuel, None),
        (ENTRY, 2, CallDepth, None),
        (ENTRY, 3, LogicalStorage, None),
        (RET, 0, Fuel, Some(ENTRY)),
        (RET, 3, LogicalStorage, Some(ENTRY)),
        (BINARY, 0, Fuel, Some(RET)),
        (BINARY, 2, ExpressionDepth, Some(RET)),
        (BINARY, 7, LogicalStorage, Some(RET)),
        (LEFT, 0, Fuel, Some(BINARY)),
        (LEFT, 2, ExpressionDepth, Some(BINARY)),
        (LEFT, 3, LogicalStorage, Some(BINARY)),
        (RIGHT, 0, Fuel, Some(BINARY)),
        (RIGHT, 2, ExpressionDepth, Some(BINARY)),
        (RIGHT, 3, LogicalStorage, Some(BINARY)),
    ];
    for (operation, index, kind, child_ancestor) in keys {
        work(1)?;
        let suffix = next()?.ok_or_else(invalid)?;
        let (tag, primary, before, after) = cut_lanes(kind);
        let stop_activation = if child_ancestor.is_some() {
            O::ActivationId
        } else {
            O::ParentActivationId
        };
        if (
            suffix.operation,
            suffix.cut_template_index,
            suffix.cut,
            suffix.primary,
            suffix.storage_ordinal,
            suffix.steps.len(),
        ) != (
            operation,
            index,
            kind,
            primary,
            (kind == LogicalStorage).then_some(0),
            3 + usize::from(child_ancestor.is_some()),
        ) {
            return Err(invalid());
        }
        let [stop, leaves @ .., terminal] = suffix.steps.as_slice() else {
            return Err(invalid());
        };
        work(6)?;
        if (
            stop.kind,
            stop.cut,
            &stop.activation,
            &stop.subject,
            &stop.payload0,
            &stop.payload1,
        ) != (
            LimitStop,
            Some(kind),
            &stop_activation,
            &c(tag),
            &before,
            &after,
        ) || (
            terminal.kind,
            terminal.cut,
            &terminal.activation,
            &terminal.subject,
            &terminal.payload0,
            &terminal.payload1,
        ) != (
            Terminal,
            None,
            &stop_activation,
            &c(primary),
            &O::CurrentFuel,
            &O::StorageHighWater,
        ) {
            return Err(invalid());
        }
        for (i, row) in suffix.steps.iter().enumerate() {
            work(1)?;
            let target = if i + 1 == suffix.steps.len() {
                ExitTarget::LimitUnwind
            } else {
                ExitTarget::Continue(i + 1)
            };
            if (row.condition, row.success_target, row.failure_target)
                != (OnFailure, target, ExitTarget::LimitUnwind)
                || row.completion.is_some()
                || row.child.is_some()
                || row.suspension_reason.is_some()
                || row.slot_action.is_some()
                || row.transfer.is_some()
                || row.source_slot.is_some()
                || row.destination_slot.is_some()
                || row.growth_component.is_some()
                || row.mask_before != 0
                || row.mask_after != 0
                || row.detail != 0
            {
                return Err(invalid());
            }
        }
        let expected = child_ancestor
            .map(|parent| (parent, O::ActivationId, O::ParentActivationId))
            .into_iter()
            .chain(std::iter::once((CALL, O::ParentActivationId, c(0_u32))));
        for (row, (ancestor, subject, activation)) in leaves.iter().zip(expected) {
            work(1)?;
            if (row.kind, row.cut, &row.subject, &row.activation)
                != (ActivationLeave, None, &subject, &activation)
                || !pair_is(&row.payload0, id(operation), id(ancestor), work)?
                || !pair_is(&row.payload1, c(NO_OPERATION), c(3_u32), work)?
            {
                return Err(invalid());
            }
        }
    }
    work(1)?;
    if next()?.is_some() {
        return Err(invalid());
    }
    Ok(())
}

/// Check the 64 source-owned visits against the already validated ordered
/// occurrence ledger. The ledger numbers the root activation zero and uses
/// a new activation for every call. Each checked parameter and expression
/// site therefore has generation one under its own activation, independently
/// of the rolling generation of the caller's next LOCAL.
fn check_activations(
    plan: &NativePlanV1<'_>,
    source: &super::super::compute_loop_colors::LoopSource,
    ordered: &super::super::accounted_occurrences::OrderedNominal,
    identity: (u64, u64),
    raw: i64,
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    let ids = [ENTRY, RET, BINARY, LEFT, RIGHT];
    let word = plan.executable.program.range(WORD);
    let (mut visits, mut offset, mut entry_ordinal) = (0_u32, 0_usize, 0_u32);
    for row in &ordered.rows {
        work(1)?;
        if row.function != STEP && !(ENTRY..=RIGHT).contains(&(row.operation as usize)) {
            continue;
        }
        work(1)?;
        let operation = ids[offset];
        let site = &plan.operations[operation];
        let iteration = u8::try_from(visits).map_err(|_| invalid())?;
        if (
            row.operation as usize,
            row.function,
            row.block,
            row.statement,
            row.role,
            row.contract_site,
            row.origin,
            row.root,
            row.executable,
            row.request_id,
            row.attempt_id,
        ) != (
            operation,
            STEP,
            site.block,
            site.statement,
            site.role,
            site.contract_site,
            site.origin,
            COMPUTE,
            plan.executable as *const _,
            identity.0,
            identity.1,
        ) || row.activation != visits + 2
            || row.loop_iteration != Some(iteration)
            || !row.completed
            || row.selected_successor.is_some()
        {
            return Err(invalid());
        }
        if operation == ENTRY {
            work(2)?;
            entry_ordinal = row.ordinal;
            let caller = row
                .lexical_parent
                .and_then(|parent| ordered.rows.get(parent as usize))
                .ok_or_else(invalid)?;
            if caller.ordinal != row.lexical_parent.ok_or_else(invalid)?
                || caller.ordinal >= entry_ordinal
                || caller.operation != source.step.call
                || caller.function != COMPUTE
                || caller.activation != 0
                || caller.loop_iteration != Some(iteration)
                || !caller.completed
            {
                return Err(invalid());
            }
            let turn = source.iterations.get(visits as usize).ok_or_else(invalid)?;
            let input = i128::from(turn.before_x);
            let result = input - i128::from(raw);
            let in_word = i128::from(word.min)..=i128::from(word.max);
            if !in_word.contains(&input)
                || !in_word.contains(&result)
                || result != i128::from(turn.next)
                || turn.proposed_next_generation != visits + 1
                || turn.prior_next_generation != Some(visits).filter(|&generation| generation != 0)
            {
                return Err(invalid());
            }
        } else {
            work(1)?;
            // Entry contains Return; Return owns the Binary; Binary owns
            // both child reaches in the expression's written order.
            let parent_offset = [0, 0, 1, 2, 2][offset];
            if row.ordinal != entry_ordinal + offset as u32
                || row.predecessor != row.ordinal.checked_sub(1)
                || row.lexical_parent != Some(entry_ordinal + parent_offset)
            {
                return Err(invalid());
            }
        }
        offset += 1;
        if offset == ids.len() {
            visits += 1;
            offset = 0;
        }
    }
    work(1)?;
    if offset != 0 || visits as usize != source.iterations.len() || visits != 64 {
        return Err(invalid());
    }
    for operation in ids {
        work(1)?;
        if source.occurrences[operation] != visits {
            return Err(invalid());
        }
    }
    Ok(())
}

/// Independently verify the installed step family on the original account.
/// Borrow the original source, ordered occurrences and construction results.
/// No caller facts, extra generations or carrier observations are created.
pub(super) fn check_accounted(
    plan: &NativePlanV1<'_>,
    admitted: &super::super::admit::AdmittedAttempt<'_, '_>,
    source: &super::super::compute_loop_colors::LoopSource,
    ordered: &super::super::accounted_occurrences::OrderedNominal,
    budget: &super::super::compute_join_budget::Budget<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    budget.require_attempt(attempt)?;
    let work = &|units| budget.work(units);
    work(1)?;
    let identity = (attempt.request_identity(), attempt.identity());
    let retained = admitted.contract();
    if (ordered.request_id, ordered.attempt_id) != identity
        || ordered.root != attempt.root()
        || !std::ptr::eq(ordered.executable, retained.executable)
    {
        return Err(invalid());
    }
    let checked = step_source(plan, retained, source.step, work)?;
    check_activations(plan, source, ordered, identity, checked.raw, work)?;

    let [hold, arg, param, result, left, right] = selected_colors(&source.colors, work)?;
    for color in [arg, param, result, left, right] {
        work(1)?;
        if color == hold {
            return Err(invalid());
        }
    }
    let installed = |operation: usize| -> Result<_, ExecutionError> {
        work(1)?;
        Ok((
            operation,
            plan.operations
                .get(operation)
                .and_then(|row| row.facts.as_ref())
                .ok_or_else(invalid)?,
        ))
    };
    check_fact_rows(
        [
            installed(ENTRY)?,
            installed(RET)?,
            installed(BINARY)?,
            installed(LEFT)?,
            installed(RIGHT)?,
        ],
        [hold, arg, param, result, left, right],
        checked.raw,
        work,
    )?;
    let mut rows = plan.limit_suffixes.iter();
    check_suffix_rows(
        &mut || loop {
            work(1)?;
            let Some(suffix) = rows.next() else {
                return Ok(None);
            };
            if (ENTRY..=RIGHT).contains(&suffix.operation) {
                return Ok(Some(suffix));
            }
        },
        work,
    )?;
    Ok(())
}

pub(in crate::execution::native) fn propose(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: &[Option<u16>; 40],
) -> Result<StepOperations, ExecutionError> {
    validate::structural_approval(plan, retained, COMPUTE)?;
    validate::relationships(plan)?;
    validate::edges(plan)?;
    let hold = validate::derive_hold_static_association(plan, CALL)?;
    let source = step_source(plan, retained, hold, &|_| Ok(()))?;
    check_scope(plan, retained, source.raw)?;
    if *colors != super::super::compute_loop_colors::colors(plan, retained)? {
        return Err(invalid());
    }
    let selected = selected_colors(colors, &|_| Ok(()))?;
    let assembly = &mut TemplateAssembly::Retained;
    let facts = build(source, selected, assembly)?;
    let suffixes = build_suffixes(&facts, assembly)?;
    check_facts(&facts, selected)?;
    check_suffixes(plan, &suffixes)?;
    Ok(StepOperations { facts, suffixes })
}

/// Construct the five step-owned facts from the original approved Contract.
/// The caller supplies the retained source and cleanup for this same attempt.
pub(super) fn propose_accounted(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    source: &LoopSource,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<StepOperations, ExecutionError> {
    let TemplateAssembly::Accounted { attempt, cleanup } = &*assembly else {
        return Err(invalid());
    };
    attempt.require_executable(retained.executable)?;
    cleanup.require_attempt(attempt)?;
    let work = |units| assembly.work(units);
    work(1)?;
    if source.shape.step_call != source.step.call as usize {
        return Err(invalid());
    }
    let step = step_source(plan, retained, source.step, &work)?;
    let selected = selected_colors(&source.colors, &work)?;
    let facts = build(step, selected, assembly)?;
    let suffixes = build_suffixes(&facts, assembly)?;
    Ok(StepOperations { facts, suffixes })
}

fn selected_colors(
    colors: &[Option<u16>; 40],
    work: SourceWork<'_>,
) -> Result<[u16; 6], ExecutionError> {
    work(6)?;
    let [Some(hold), Some(arg), Some(param), Some(result), Some(left), Some(right)] =
        [CALL, ARG, ENTRY, BINARY, LEFT, RIGHT]
            .map(|number| colors[number].filter(|&color| usize::from(color) < SLOT_CAPACITY))
    else {
        return Err(invalid());
    };
    Ok([hold, arg, param, result, left, right])
}

#[test]
fn compute_step_closure_rejects_formed_literal_stale_transfer_and_failed_entry_leave() {
    use super::super::{admit, compute_loop_colors, fixture::Fixture};
    use super::pack32;
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let retained = admit::admit(&fixture, COMPUTE).unwrap();
    let plan = super::lower(&fixture, &retained).unwrap();
    let all_colors = compute_loop_colors::colors(&plan, &retained).unwrap();
    let colors = [CALL, ARG, ENTRY, BINARY, LEFT, RIGHT].map(|op| all_colors[op].unwrap());
    let StepOperations { facts, suffixes } = propose(&plan, &retained, &all_colors).unwrap();
    assert_eq!(
        facts.each_ref().map(|(_, f)| f.template.len()),
        [9, 10, 11, 7, 7]
    );
    assert_eq!(suffixes.len(), 14);

    let mut formed = facts.clone();
    formed[4].1.slots[0].nominal_type = 0;
    formed[4].1.template[4].payload1 = pack32(id(RIGHT), c(0_u32));
    assert!(check_facts(&formed, colors).is_err());

    let mut stale = facts.clone();
    stale[1].1.template[5].payload0 = pack32(O::SlotGeneration(colors[3]), c(1_u32));
    assert!(check_facts(&stale, colors).is_err());

    let mut reversed = facts.clone();
    reversed[2].1.template.swap(5, 6);
    assert!(check_facts(&reversed, colors).is_err());

    let mut appended = facts.clone();
    appended[1].1.template.push(facts[1].1.template[9].clone());
    assert!(check_facts(&appended, colors).is_err());

    let mut failed_entry = suffixes.clone();
    failed_entry[2]
        .steps
        .insert(1, suffixes[3].steps[1].clone());
    assert!(check_suffixes(&plan, &failed_entry).is_err());
}
