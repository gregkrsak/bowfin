//! Original `compute`'s bounded `step` closure, before emission or replay.

use super::{
    finish_template, pack32, scalar_leaf_template, template_base, ActivationSource, Completion,
    CompletionDisposition, CompletionTarget, CutKind, EventCondition, EventKind, EventOperand,
    ExitTarget, GenerationRule, LifetimeExit, LifetimeExitKind, LifetimePath, LimitSuffix,
    NativePlanV1, OperationFacts, PlanRole, Publication, Responsibility, SlotAction, SlotRole,
    SlotSite, SlotValueKind, SuspensionReason, TemplateStep, Transfer, NO_OPERAND, NO_OPERATION,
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

fn triple(a: O, b: O, d: O) -> O {
    O::Pack32_16_16(Box::new(a), Box::new(b), Box::new(d))
}

fn check_source(plan: &NativePlanV1<'_>, retained: &Contract<'_>) -> Result<i64, ExecutionError> {
    use super::super::validate::{
        derive_hold_static_association, edges, relationships, structural_approval,
    };
    structural_approval(plan, retained, COMPUTE)?;
    relationships(plan)?;
    edges(plan)?;
    let hold = derive_hold_static_association(plan, CALL)?;
    if (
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
    ) {
        return Err(invalid());
    }
    let caller = retained.executable.function(COMPUTE)?;
    let call_site = &plan.operations[CALL];
    let [Statement::Let {
        local: LocalId(1),
        initializer,
        ..
    }] = caller.block(call_site.block).statements()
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
        || call_site.expression.as_ref() != Some(initializer)
        || call_site.children != [ARG]
        || plan.operations[ARG].expression.as_ref() != Some(argument)
    {
        return Err(invalid());
    }
    let step = retained.executable.function(STEP)?;
    let function = retained
        .executable
        .program
        .function(STEP)
        .as_ordinary()
        .ok_or_else(invalid)?;
    let [parameter @ ParameterId(0)] = function.parameters.as_slice() else {
        return Err(invalid());
    };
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
    let entry = &plan.operations[ENTRY];
    if (
        entry.function,
        entry.block,
        entry.statement,
        entry.role,
        entry.contract_site,
    ) != (STEP, block, usize::MAX, PlanRole::Entry, None)
    {
        return Err(invalid());
    }
    let origin = retained.executable.origin(STEP, block)?.span;
    for (number, role, span, expression) in [
        (RET, Role::Terminator, origin, None),
        (BINARY, Role::Expression, value.span, Some(value)),
        (LEFT, Role::Expression, left.span, Some(left.as_ref())),
        (RIGHT, Role::Expression, right.span, Some(right.as_ref())),
    ] {
        let mut sites = retained.sites().iter().filter(|s| {
            (s.function, s.block, s.statement, s.role, s.origin) == (STEP, block, 0, role, span)
        });
        let site = sites.next().ok_or_else(invalid)?;
        let op = &plan.operations[number];
        if sites.next().is_some()
            || op.contract_site != Some(site.ordinal)
            || op.expression.as_ref() != expression
        {
            return Err(invalid());
        }
    }
    Ok(*raw)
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

fn reached(ordinal: u16, arity: u16) -> TemplateStep {
    template_base(
        OpReached,
        Always,
        O::WorkId,
        triple(O::ParentWorkId, c(ordinal), c(arity)),
        pack32(O::ContinuationOperation, O::ProducerOperation),
    )
}

fn suspend(parent: usize, child: usize) -> TemplateStep {
    let mut row = template_base(
        OpSuspend,
        OnSuccess,
        O::WorkId,
        pack32(O::ChildWorkId, id(child)),
        pack32(id(parent), c(1_u32)),
    );
    row.child = Some(child);
    row.suspension_reason = Some(SuspensionReason::Child);
    row
}

fn complete(color: u16, parent: usize) -> TemplateStep {
    let mut row = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        pack32(c(1_u32), c(color)),
        pack32(O::ParentWorkId, id(parent)),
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

fn slot_subject(color: u16, action: u32) -> O {
    c(u32::from(color) | (action << 16))
}

fn reserve(color: u16, role: u32, subject: usize, activation: O) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        slot_subject(color, 1),
        triple(O::NextSlotGeneration(color), c(role), c(1_u32)),
        pack32(id(subject), c(0_u32)),
    );
    row.activation = activation;
    row.destination_slot = Some(color);
    row.slot_action = Some(SlotAction::Reserve);
    row
}

fn copy(source: u16, destination: u16, destination_activation: O) -> TemplateStep {
    let mut row = template_base(
        SlotTransfer,
        OnCopy,
        c(u32::from(source) | (u32::from(destination) << 16)),
        pack32(O::SlotGeneration(source), O::SlotGeneration(destination)),
        pack32(destination_activation, c(1_u32)),
    );
    row.source_slot = Some(source);
    row.destination_slot = Some(destination);
    row.transfer = Some(Transfer::Copy);
    row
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

fn site(
    operation: usize,
    role: SlotRole,
    subject: u32,
    color: u16,
    mut exits: Vec<LifetimeExit>,
    retire: usize,
) -> SlotSite {
    exits.insert(
        0,
        exit(LifetimePath::Normal, retire, LifetimeExitKind::Vacant),
    );
    SlotSite {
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

fn build(
    plan: &NativePlanV1<'_>,
    [hold, argument, parameter, result, left, right]: [u16; 6],
    raw: i64,
) -> Result<[(usize, OperationFacts); 5], ExecutionError> {
    let mut entry = vec![
        cut(Fuel, Always),
        reached(NO_OPERAND, 0),
        cut(CallDepth, Always),
        cut(LogicalStorage, Always),
        template_base(
            ActivationEnter,
            OnSuccess,
            O::ActivationId,
            pack32(id(STEP.0), id(CALL)),
            triple(id(CALL), c(1_u32), c(hold)),
        ),
        reserve(parameter, 1, 0, O::ActivationId),
        copy(argument, parameter, O::ActivationId),
        vacate(argument, O::ParentActivationId, OnCopy),
        complete(hold, CALL),
    ];
    for row in &mut entry[..5] {
        row.activation = O::ParentActivationId;
    }
    let mut leave = template_base(
        ActivationLeave,
        OnSuccess,
        O::ActivationId,
        pack32(id(RET), id(CALL)),
        pack32(c(hold), c(1_u32)),
    );
    leave.activation = O::ParentActivationId;
    let returned = vec![
        cut(Fuel, Always),
        reached(NO_OPERAND, 0),
        suspend(RET, BINARY),
        cut(LogicalStorage, OnSuccess),
        reserve(hold, 6, CALL, O::ParentActivationId),
        copy(result, hold, O::ParentActivationId),
        vacate(result, O::ActivationId, OnSuccess),
        vacate(parameter, O::ActivationId, OnSuccess),
        leave,
        complete(hold, ENTRY),
    ];
    let mut available = template_base(
        SlotWrite,
        OnSuccess,
        slot_subject(result, 3),
        O::ComputedLow,
        c(0_u32),
    );
    available.destination_slot = Some(result);
    available.slot_action = Some(SlotAction::Available);
    let binary = vec![
        cut(Fuel, Always),
        reached(0, 1),
        cut(ExpressionDepth, Always),
        suspend(BINARY, LEFT),
        suspend(BINARY, RIGHT),
        vacate(right, O::ActivationId, OnSuccess),
        vacate(left, O::ActivationId, OnSuccess),
        cut(LogicalStorage, OnSuccess),
        reserve(result, 3, BINARY, O::ActivationId),
        available,
        complete(result, RET),
    ];
    let mut left = scalar_leaf_template(
        plan,
        LEFT,
        SlotRole::Expression,
        left,
        0,
        2,
        BINARY,
        BINARY,
        LifetimePath::Normal,
        None,
        Some(parameter),
    )?;
    left.slots[0].exits.push(retained_at(RIGHT));
    let right = scalar_leaf_template(
        plan,
        RIGHT,
        SlotRole::Expression,
        right,
        RAW,
        2,
        BINARY,
        BINARY,
        LifetimePath::Normal,
        Some(raw),
        None,
    )?;
    let parameter = site(
        ENTRY,
        SlotRole::Parameter,
        0,
        parameter,
        [RET, BINARY, LEFT, RIGHT].map(retained_at).into(),
        RET,
    );
    let result = site(
        BINARY,
        SlotRole::Expression,
        BINARY as u32,
        result,
        vec![retained_at(RET)],
        RET,
    );
    Ok([
        (ENTRY, fact(0, CALL, vec![parameter], entry)),
        (RET, fact(0, ENTRY, vec![], returned)),
        (BINARY, fact(1, RET, vec![result], binary)),
        (LEFT, left),
        (RIGHT, right),
    ])
}

fn check_facts(
    facts: &[(usize, OperationFacts); 5],
    colors: [u16; 6],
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
    for (((operation, f), &(expected, parent, depth, result)), signature) in
        facts.iter().zip(&ancestry).zip(signatures)
    {
        if (
            *operation,
            f.continuation,
            f.fuel_charge,
            f.structural_depth,
            f.responsibility,
        ) != (expected, Some(parent), 1, depth, Responsibility::Generated)
            || f.template
                .iter()
                .map(|r| (r.kind, r.condition, r.cut))
                .ne(signature.iter().copied())
        {
            return Err(invalid());
        }
        for (i, r) in f.template.iter().enumerate() {
            let next = if i + 1 < f.template.len() {
                ExitTarget::Continue(i + 1)
            } else {
                ExitTarget::Return
            };
            let failed = if i == 1 || (i > 1 && r.cut.is_some()) {
                ExitTarget::LimitUnwind
            } else {
                next
            };
            let expected_activation = if (*operation == ENTRY && (i < 5 || i == 7))
                || (*operation == RET && (i == 4 || i == 8))
            {
                O::ParentActivationId
            } else {
                O::ActivationId
            };
            if (
                r.success_target,
                r.failure_target,
                &r.activation,
                r.growth_component,
                r.mask_before,
                r.mask_after,
                r.detail,
            ) != (next, failed, &expected_activation, None, 0, 0, 0)
            {
                return Err(invalid());
            }
            if let Some(cut) = r.cut {
                let (tag, _, before, after) = cut_lanes(cut);
                if (&r.subject, &r.payload0, &r.payload1) != (&c(tag), &before, &after) {
                    return Err(invalid());
                }
            }
        }
        let ordinal = match *operation {
            ENTRY | RET => NO_OPERAND,
            RIGHT => 1,
            _ => 0,
        };
        let arity: u16 = match *operation {
            ENTRY | RET => 0,
            BINARY => 1,
            _ => 2,
        };
        let reach = &f.template[1];
        if (&reach.subject, &reach.payload0, &reach.payload1)
            != (
                &O::WorkId,
                &triple(O::ParentWorkId, c(ordinal), c(arity)),
                &pack32(O::ContinuationOperation, O::ProducerOperation),
            )
            || f.template.last() != Some(&complete_row(result, parent))
        {
            return Err(invalid());
        }
    }
    let [entry, ret, binary, lhs, rhs] = facts.each_ref().map(|(_, f)| f);
    let event_lanes = |r: &TemplateStep, subject, payload0, payload1| {
        r.subject == subject && r.payload0 == payload0 && r.payload1 == payload1
    };
    if !event_lanes(
        rows(entry, 4),
        O::ActivationId,
        pack32(id(STEP.0), id(CALL)),
        triple(id(CALL), c(1_u32), c(hold)),
    ) || !event_lanes(
        rows(ret, 8),
        O::ActivationId,
        pack32(id(RET), id(CALL)),
        pack32(c(hold), c(1_u32)),
    ) {
        return Err(invalid());
    }
    for (row, owner, child) in [
        (rows(ret, 2), RET, BINARY),
        (rows(binary, 3), BINARY, LEFT),
        (rows(binary, 4), BINARY, RIGHT),
    ] {
        if row.child != Some(child)
            || row.suspension_reason != Some(SuspensionReason::Child)
            || !event_lanes(
                row,
                O::WorkId,
                pack32(O::ChildWorkId, id(child)),
                pack32(id(owner), c(1_u32)),
            )
        {
            return Err(invalid());
        }
    }
    for (row, src, dst, who) in [
        (rows(entry, 6), argument, parameter, O::ActivationId),
        (rows(ret, 5), result, hold, O::ParentActivationId),
        (rows(lhs, 5), parameter, left, O::ActivationId),
    ] {
        if (
            row.source_slot,
            row.destination_slot,
            row.slot_action,
            row.transfer,
        ) != (Some(src), Some(dst), None, Some(Transfer::Copy))
            || !event_lanes(
                row,
                c(u32::from(src) | (u32::from(dst) << 16)),
                pack32(O::SlotGeneration(src), O::SlotGeneration(dst)),
                pack32(who, c(1_u32)),
            )
        {
            return Err(invalid());
        }
    }
    for (row, color) in [
        (rows(entry, 7), argument),
        (rows(ret, 6), result),
        (rows(ret, 7), parameter),
        (rows(binary, 5), right),
        (rows(binary, 6), left),
    ] {
        if (
            row.source_slot,
            row.destination_slot,
            row.slot_action,
            row.transfer,
        ) != (Some(color), None, Some(SlotAction::Vacate), None)
            || !event_lanes(row, slot_subject(color, 4), c(0_u32), c(0_u32))
        {
            return Err(invalid());
        }
    }
    for (row, color, role, subject, nominal) in [
        (rows(entry, 5), parameter, 1_u32, 0, 0),
        (rows(ret, 4), hold, 6, CALL, 0),
        (rows(binary, 8), result, 3, BINARY, 0),
        (rows(lhs, 4), left, 3, LEFT, 0),
        (rows(rhs, 4), right, 3, RIGHT, RAW),
    ] {
        if (
            row.source_slot,
            row.destination_slot,
            row.slot_action,
            row.transfer,
        ) != (None, Some(color), Some(SlotAction::Reserve), None)
            || !event_lanes(
                row,
                slot_subject(color, 1),
                triple(O::NextSlotGeneration(color), c(role), c(1_u32)),
                pack32(id(subject), c(nominal)),
            )
        {
            return Err(invalid());
        }
    }
    for (row, color, low) in [
        (rows(binary, 9), result, O::ComputedLow),
        (rows(rhs, 5), right, c((-3_i64) as u64)),
    ] {
        if (
            row.source_slot,
            row.destination_slot,
            row.slot_action,
            row.transfer,
        ) != (None, Some(color), Some(SlotAction::Available), None)
            || !event_lanes(row, slot_subject(color, 3), low, c(0_u32))
        {
            return Err(invalid());
        }
    }
    if !ret.slots.is_empty() {
        return Err(invalid());
    }
    for (f, operation, role, subject, nominal, color, retire, held_at) in [
        (
            entry,
            ENTRY,
            SlotRole::Parameter,
            0,
            0,
            parameter,
            RET,
            &[RET, BINARY, LEFT, RIGHT][..],
        ),
        (
            binary,
            BINARY,
            SlotRole::Expression,
            BINARY,
            0,
            result,
            RET,
            &[RET][..],
        ),
        (
            lhs,
            LEFT,
            SlotRole::Expression,
            LEFT,
            0,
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
        let [slot] = f.slots.as_slice() else {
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
        ) || slot.exits.iter().copied().ne(std::iter::once(exit(
            LifetimePath::Normal,
            retire,
            LifetimeExitKind::Vacant,
        ))
        .chain(held_at.iter().copied().map(retained_at)))
        {
            return Err(invalid());
        }
    }
    Ok(())
}

fn rows(facts: &OperationFacts, index: usize) -> &TemplateStep {
    &facts.template[index]
}

fn complete_row(result: u16, parent: usize) -> TemplateStep {
    complete(result, parent)
}

fn leave_failure(operation: usize, ancestor: usize, subject: O, activation: O) -> TemplateStep {
    let mut row = template_base(
        ActivationLeave,
        OnFailure,
        subject,
        pack32(id(operation), id(ancestor)),
        pack32(c(NO_OPERATION), c(3_u32)),
    );
    row.activation = activation;
    row
}

fn build_suffixes(facts: &[(usize, OperationFacts); 5]) -> Vec<LimitSuffix> {
    let mut suffixes = Vec::with_capacity(14);
    for ((operation, facts), ancestor) in
        facts
            .iter()
            .zip([None, Some(ENTRY), Some(RET), Some(BINARY), Some(BINARY)])
    {
        let activation = if ancestor.is_some() {
            O::ActivationId
        } else {
            O::ParentActivationId
        };
        for (index, row) in facts
            .template
            .iter()
            .enumerate()
            .filter(|(_, row)| row.cut.is_some())
        {
            let kind = row.cut.unwrap();
            let (tag, primary, before, after) = cut_lanes(kind);
            let mut stop = template_base(LimitStop, OnFailure, c(tag), before, after);
            stop.cut = Some(kind);
            stop.activation = activation.clone();
            let mut terminal = template_base(
                Terminal,
                OnFailure,
                c(primary),
                O::CurrentFuel,
                O::StorageHighWater,
            );
            terminal.activation = activation.clone();
            let mut steps = vec![stop];
            if let Some(ancestor) = ancestor {
                steps.push(leave_failure(
                    *operation,
                    ancestor,
                    O::ActivationId,
                    O::ParentActivationId,
                ));
            }
            steps.push(leave_failure(
                *operation,
                CALL,
                O::ParentActivationId,
                c(0_u32),
            ));
            steps.push(terminal);
            let len = steps.len();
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
    suffixes
}

fn check_suffixes(plan: &NativePlanV1<'_>, suffixes: &[LimitSuffix]) -> Result<(), ExecutionError> {
    let keys = [
        (ENTRY, 0, Fuel),
        (ENTRY, 2, CallDepth),
        (ENTRY, 3, LogicalStorage),
        (RET, 0, Fuel),
        (RET, 3, LogicalStorage),
        (BINARY, 0, Fuel),
        (BINARY, 2, ExpressionDepth),
        (BINARY, 7, LogicalStorage),
        (LEFT, 0, Fuel),
        (LEFT, 2, ExpressionDepth),
        (LEFT, 3, LogicalStorage),
        (RIGHT, 0, Fuel),
        (RIGHT, 2, ExpressionDepth),
        (RIGHT, 3, LogicalStorage),
    ];
    if suffixes
        .iter()
        .map(|s| (s.operation, s.cut_template_index, s.cut))
        .ne(keys)
    {
        return Err(invalid());
    }
    for suffix in suffixes {
        let (tag, primary, before, after) = cut_lanes(suffix.cut);
        let has_child = suffix.operation != ENTRY;
        let stop_activation = if has_child {
            O::ActivationId
        } else {
            O::ParentActivationId
        };
        if suffix.primary != primary
            || suffix.storage_ordinal != (suffix.cut == LogicalStorage).then_some(0)
            || suffix.steps.len() != if has_child { 4 } else { 3 }
        {
            return Err(invalid());
        }
        let [stop, leaves @ .., terminal] = suffix.steps.as_slice() else {
            return Err(invalid());
        };
        if (
            stop.kind,
            stop.cut,
            &stop.activation,
            &stop.subject,
            &stop.payload0,
            &stop.payload1,
        ) != (
            LimitStop,
            Some(suffix.cut),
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
            let next = if i + 1 == suffix.steps.len() {
                ExitTarget::LimitUnwind
            } else {
                ExitTarget::Continue(i + 1)
            };
            if (row.condition, row.success_target, row.failure_target)
                != (OnFailure, next, ExitTarget::LimitUnwind)
                || row.completion.is_some()
                || row.child.is_some()
                || row.slot_action.is_some()
                || row.transfer.is_some()
                || row.source_slot.is_some()
                || row.destination_slot.is_some()
            {
                return Err(invalid());
            }
        }
        let mut ancestry = Vec::with_capacity(2);
        if has_child {
            let mut incoming = plan
                .relationships
                .iter()
                .filter(|row| row.operation as usize == suffix.operation);
            let ancestor = incoming.next().ok_or_else(invalid)?.parent_operation;
            if incoming.next().is_some() {
                return Err(invalid());
            }
            ancestry.push((ancestor, O::ActivationId, O::ParentActivationId));
        }
        let mut entry = plan
            .relationships
            .iter()
            .filter(|row| row.operation as usize == ENTRY);
        let root_ancestor = entry.next().ok_or_else(invalid)?.parent_operation;
        if entry.next().is_some() {
            return Err(invalid());
        }
        ancestry.push((root_ancestor, O::ParentActivationId, c(0_u32)));
        for (row, (ancestor, subject, activation)) in leaves.iter().zip(ancestry) {
            if (
                row.kind,
                row.cut,
                &row.subject,
                &row.activation,
                &row.payload0,
                &row.payload1,
            ) != (
                ActivationLeave,
                None,
                &subject,
                &activation,
                &pack32(id(suffix.operation), c(ancestor)),
                &pack32(c(NO_OPERATION), c(3_u32)),
            ) {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

pub(in crate::execution::native) fn propose(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: &[Option<u16>; 40],
) -> Result<StepOperations, ExecutionError> {
    let raw = check_source(plan, retained)?;
    check_scope(plan, retained, raw)?;
    if *colors != super::super::compute_loop_colors::colors(plan, retained)? {
        return Err(invalid());
    }
    let [Some(hold), Some(arg), Some(param), Some(result), Some(left), Some(right)] =
        [CALL, ARG, ENTRY, BINARY, LEFT, RIGHT].map(|number| colors[number])
    else {
        return Err(invalid());
    };
    let selected = [hold, arg, param, result, left, right];
    let facts = build(plan, selected, raw)?;
    let suffixes = build_suffixes(&facts);
    check_facts(&facts, selected)?;
    check_suffixes(plan, &suffixes)?;
    Ok(StepOperations { facts, suffixes })
}

#[test]
fn compute_step_closure_rejects_formed_literal_stale_transfer_and_failed_entry_leave() {
    use super::super::{admit, compute_loop_colors, fixture::Fixture};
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
