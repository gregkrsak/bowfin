//! Source-bound pre-emission facts for the original `compute` exit.

use super::{
    finish_template, pack32, template_base, ActivationSource, Completion, CompletionDisposition,
    CompletionTarget, ComputeRootReturnPrefix, CutKind, EventCondition, EventKind,
    EventOperand as O, ExitTarget, GenerationRule, LifetimeExit, LifetimeExitKind, LifetimePath,
    LimitSuffix, NativePlanV1, OperationFacts, Publication, Responsibility, SlotAction, SlotRole,
    SlotSite, SlotValueKind, TemplateStep, Transfer, NO_OPERATION,
};
use crate::execution::{contract::Contract, ExecutionError};
use crate::hir::FunctionId;
use CutKind::{ExpressionDepth, Fuel, LogicalStorage};
use EventCondition::{Always, OnFailure, OnMove, OnSuccess};
use EventKind::{
    ActivationLeave, Cut, LimitStop, OpComplete, OpReached, ReturnDeliver, SlotTransfer, SlotWrite,
    Terminal,
};

const ROOT: FunctionId = FunctionId(2);
const ENTRY: usize = 0;
const STATE: usize = 1;
const HEADER: usize = 4;
const NEXT: usize = 8;
const RETURN: usize = 15;
const MOVE: usize = 16;
const STATE_TYPE: u32 = 0x8000_0000;

pub(in crate::execution::native) struct ExitOperations {
    pub(in crate::execution::native) facts: [(usize, OperationFacts); 2],
    pub(in crate::execution::native) suffixes: Vec<LimitSuffix>,
}

#[derive(Clone, Copy)]
struct Colors {
    state: u16,
    next: u16,
    delivery: u16,
    pending: u16,
}

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 original compute exit Return and Move facts")
}

fn constant(value: impl Into<u64>) -> O {
    O::Constant(value.into())
}

fn id(operation: usize) -> O {
    O::Constant(operation as u64)
}

fn triple(first: O, second: O, third: O) -> O {
    O::Pack32_16_16(Box::new(first), Box::new(second), Box::new(third))
}

fn source(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: &[Option<u16>; 40],
) -> Result<(ComputeRootReturnPrefix, Colors), ExecutionError> {
    use super::super::{compute_loop_colors, compute_plan, compute_return_evidence};
    use crate::mir::Terminator;

    // The inherited prefix validator checks the exact original while false
    // edge and semantic operand against the checked MIR and retained Contract.
    let prefix = super::propose_compute_root_return_prefix(plan, retained)?;
    let shape = compute_plan::structure(plan).map_err(|_| invalid())?;
    if (
        shape.root_entry,
        shape.initial_let,
        shape.next_let,
        prefix.producer(),
        prefix.operation(),
        prefix.operand(),
    ) != (ENTRY, STATE, NEXT, HEADER, RETURN, MOVE)
    {
        return Err(invalid());
    }
    let original = retained.executable.function(ROOT)?;
    let exit = plan.operations[RETURN].block;
    let header = plan.operations[HEADER].block;
    let Terminator::Branch { else_target, .. } = original.block(header).terminator() else {
        return Err(invalid());
    };
    let exit_reach = super::contained_relationship(plan, ENTRY, HEADER, RETURN, Some(exit))?;
    let operand_reach = super::operand_relationship(plan, RETURN, 0)?;
    if *else_target != exit
        || !super::relationship_matches(plan, exit_reach)
        || operand_reach.operation as usize != MOVE
        || (
            operand_reach.operand_ordinal,
            operand_reach.parent_operand_arity,
        ) != (0, 1)
    {
        return Err(invalid());
    }
    // The predecessor model independently checks the 64 iterations, the
    // final extent of `next`, the record's typed payload and storage endpoint.
    compute_return_evidence::check(plan, retained)?;
    let geometry = compute_plan::nominal_complete_geometry(plan).map_err(|_| invalid())?;
    let mut exit_storage = geometry
        .rows()
        .iter()
        .filter(|cut| matches!(cut.operation, RETURN | MOVE));
    for (operation, ordinal, publication) in [
        (MOVE, 0, Publication::LookupOnly),
        (MOVE, 1, Publication::Value),
        (RETURN, 0, Publication::Value),
    ] {
        let row = exit_storage.next().ok_or_else(invalid)?;
        if (
            row.operation,
            row.occurrence,
            row.cut_ordinal,
            row.publication,
            row.succeeded,
        ) != (operation, 1, ordinal, publication, true)
        {
            return Err(invalid());
        }
    }
    // No task growth occurs at this Return. A fixed tighter limit can only
    // truncate the already checked path, so no lawful prefix can grow here.
    if exit_storage.next().is_some() || *colors != compute_loop_colors::colors(plan, retained)? {
        return Err(invalid());
    }
    let [Some(state), Some(next), Some(delivery), Some(pending)] =
        [colors[STATE], colors[NEXT], colors[RETURN], colors[MOVE]]
    else {
        return Err(invalid());
    };
    if state == pending || pending == delivery || next == delivery || next == pending {
        return Err(invalid());
    }
    Ok((
        prefix,
        Colors {
            state,
            next,
            delivery,
            pending,
        },
    ))
}

fn meter(kind: CutKind) -> (u32, u32, O, O) {
    match kind {
        Fuel => (1, 4, O::CurrentFuel, O::AttemptedFuel),
        CutKind::CallDepth => (2, 5, O::PriorCallDepth, O::CallDepth),
        ExpressionDepth => (3, 6, O::PriorExpressionDepth, O::ExpressionDepth),
        LogicalStorage => (4, 7, O::CurrentStorage, O::AttemptedStorage),
    }
}

fn cut(kind: CutKind, condition: EventCondition) -> TemplateStep {
    let (tag, _, before, after) = meter(kind);
    let mut row = template_base(Cut, condition, constant(tag), before, after);
    row.cut = Some(kind);
    row
}

fn reserve(color: u16, role: u32, operation: usize) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        constant(u32::from(color) | (1 << 16)),
        triple(
            O::NextSlotGeneration(color),
            constant(role),
            constant(1_u32),
        ),
        pack32(id(operation), constant(STATE_TYPE)),
    );
    row.destination_slot = Some(color);
    row.slot_action = Some(SlotAction::Reserve);
    row
}

fn moved(source: u16, destination: u16) -> TemplateStep {
    let mut row = template_base(
        SlotTransfer,
        OnMove,
        constant(u32::from(source) | (u32::from(destination) << 16)),
        pack32(O::SlotGeneration(source), O::SlotGeneration(destination)),
        pack32(O::ActivationId, constant(2_u32)),
    );
    row.source_slot = Some(source);
    row.destination_slot = Some(destination);
    row.transfer = Some(Transfer::Move);
    row
}

fn resume(result: u16, parent: usize) -> TemplateStep {
    let mut row = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        pack32(constant(1_u32), constant(result)),
        pack32(O::ParentWorkId, id(parent)),
    );
    row.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result),
        target: CompletionTarget::ResumeParent {
            parent_operation: parent as u32,
        },
    });
    row
}

fn lifetime(path: LifetimePath, operation: usize, kind: LifetimeExitKind) -> LifetimeExit {
    LifetimeExit {
        path,
        operation,
        kind,
    }
}

fn fact(
    operation: usize,
    parent: usize,
    structural_depth: u8,
    role: SlotRole,
    color: u16,
    exits: Vec<LifetimeExit>,
    mut template: Vec<TemplateStep>,
) -> (usize, OperationFacts) {
    finish_template(&mut template);
    (
        operation,
        OperationFacts {
            fuel_charge: 1,
            structural_depth,
            continuation: Some(parent),
            slots: vec![SlotSite {
                operation,
                role,
                subject: operation as u32,
                owner_function: ROOT,
                value_kind: SlotValueKind::State,
                nominal_type: STATE_TYPE,
                activation: ActivationSource::Current,
                generation: GenerationRule::FirstForSemanticIdentity,
                color,
                exits,
            }],
            template,
            responsibility: Responsibility::Generated,
        },
    )
}

fn build_facts(prefix: ComputeRootReturnPrefix, colors: Colors) -> [(usize, OperationFacts); 2] {
    let Colors {
        state,
        next,
        delivery,
        pending,
    } = colors;
    let mut retire_next = template_base(
        SlotWrite,
        OnSuccess,
        constant(u32::from(next) | (4 << 16)),
        constant(0_u32),
        constant(0_u32),
    );
    retire_next.source_slot = Some(next);
    retire_next.slot_action = Some(SlotAction::Vacate);
    let mut leave = template_base(
        ActivationLeave,
        OnSuccess,
        O::ActivationId,
        pack32(id(RETURN), constant(NO_OPERATION)),
        pack32(constant(delivery), constant(1_u32)),
    );
    leave.activation = constant(0_u32);
    let [fuel, reached, _, suspend] = prefix.steps().clone();
    let returned = vec![
        fuel,
        reached,
        suspend,
        cut(LogicalStorage, OnSuccess),
        reserve(delivery, 7, RETURN),
        moved(pending, delivery),
        retire_next,
        leave,
        template_base(
            ReturnDeliver,
            OnSuccess,
            constant(delivery),
            O::ValueBits {
                slot: delivery,
                half: 0,
            },
            O::ValueBits {
                slot: delivery,
                half: 1,
            },
        ),
        resume(delivery, ENTRY),
        template_base(
            Terminal,
            OnSuccess,
            constant(2_u32),
            O::CurrentFuel,
            O::StorageHighWater,
        ),
    ];
    let operand = vec![
        cut(Fuel, Always),
        template_base(
            OpReached,
            Always,
            O::WorkId,
            triple(O::ParentWorkId, constant(0_u32), constant(1_u32)),
            pack32(O::ContinuationOperation, O::ProducerOperation),
        ),
        cut(ExpressionDepth, Always),
        cut(LogicalStorage, Always),
        cut(LogicalStorage, OnSuccess),
        reserve(pending, 3, MOVE),
        moved(state, pending),
        resume(pending, RETURN),
    ];
    [
        fact(
            RETURN,
            ENTRY,
            0,
            SlotRole::ReturnDelivery,
            delivery,
            vec![lifetime(
                LifetimePath::Normal,
                RETURN,
                LifetimeExitKind::RetainedAtTerminal,
            )],
            returned,
        ),
        fact(
            MOVE,
            RETURN,
            1,
            SlotRole::Expression,
            pending,
            vec![
                lifetime(LifetimePath::Normal, RETURN, LifetimeExitKind::Transferred),
                lifetime(
                    LifetimePath::ConfiguredLimit,
                    RETURN,
                    LifetimeExitKind::RetainedAtTerminal,
                ),
            ],
            operand,
        ),
    ]
}

fn suffix(
    operation: usize,
    parent: usize,
    index: usize,
    kind: CutKind,
    ordinal: Option<u16>,
) -> LimitSuffix {
    let (tag, primary, before, after) = meter(kind);
    let mut stop = template_base(LimitStop, OnFailure, constant(tag), before, after);
    stop.cut = Some(kind);
    let mut leave = template_base(
        ActivationLeave,
        OnFailure,
        O::ActivationId,
        pack32(id(operation), id(parent)),
        pack32(constant(NO_OPERATION), constant(3_u32)),
    );
    leave.activation = constant(0_u32);
    let terminal = template_base(
        Terminal,
        OnFailure,
        constant(primary),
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
        storage_ordinal: ordinal,
        primary,
        steps,
    }
}

fn build_suffixes(
    facts: &[(usize, OperationFacts); 2],
) -> Result<Vec<LimitSuffix>, ExecutionError> {
    let mut suffixes = Vec::with_capacity(6);
    for (operation, fact) in facts {
        let parent = fact.continuation.ok_or_else(invalid)?;
        let mut ordinal = 0;
        for (index, row) in fact.template.iter().enumerate() {
            if let Some(kind) = row.cut {
                let storage = (kind == LogicalStorage).then_some(ordinal);
                ordinal += u16::from(storage.is_some());
                suffixes.push(suffix(*operation, parent, index, kind, storage));
            }
        }
    }
    Ok(suffixes)
}

fn check_site(
    site: &[SlotSite],
    (operation, role, color): (usize, SlotRole, u16),
    exits: &[LifetimeExit],
) -> Result<(), ExecutionError> {
    let [site] = site else {
        return Err(invalid());
    };
    if (
        site.operation,
        site.role,
        site.subject,
        site.owner_function,
        site.value_kind,
        site.nominal_type,
        site.activation,
        site.generation,
        site.color,
    ) != (
        operation,
        role,
        operation as u32,
        ROOT,
        SlotValueKind::State,
        STATE_TYPE,
        ActivationSource::Current,
        GenerationRule::FirstForSemanticIdentity,
        color,
    ) || site.exits != exits
    {
        return Err(invalid());
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Action {
    None,
    Reserve(u16),
    Move(u16, u16),
    Vacate(u16),
}

fn check_rows(
    actual: &[TemplateStep],
    expected: &[(
        EventKind,
        EventCondition,
        Option<CutKind>,
        O,
        O,
        O,
        O,
        Action,
    )],
    expected_child: Option<usize>,
    expected_complete: (usize, u16, usize),
) -> Result<(), ExecutionError> {
    if actual.len() != expected.len() {
        return Err(invalid());
    }
    for (index, (row, (kind, condition, cut, activation, subject, a, b, action))) in
        actual.iter().zip(expected).enumerate()
    {
        let next = if index + 1 == actual.len() {
            ExitTarget::Return
        } else {
            ExitTarget::Continue(index + 1)
        };
        let failure = match index {
            0 => ExitTarget::Continue(1), // FA3 reaches the selected work even on failed fuel.
            1 => ExitTarget::LimitUnwind,
            _ if cut.is_some() => ExitTarget::LimitUnwind,
            _ => next,
        };
        let (source, target, write, transfer) = match *action {
            Action::None => (None, None, None, None),
            Action::Reserve(color) => (None, Some(color), Some(SlotAction::Reserve), None),
            Action::Move(source, target) => {
                (Some(source), Some(target), None, Some(Transfer::Move))
            }
            Action::Vacate(color) => (Some(color), None, Some(SlotAction::Vacate), None),
        };
        let child = if index == 2 { expected_child } else { None };
        let (complete_index, color, parent) = expected_complete;
        let completion = (index == complete_index).then_some(Completion {
            disposition: CompletionDisposition::Value,
            result_slot: Some(color),
            target: CompletionTarget::ResumeParent {
                parent_operation: parent as u32,
            },
        });
        if (
            row.kind,
            row.condition,
            row.cut,
            &row.activation,
            &row.subject,
            &row.payload0,
            &row.payload1,
        ) != (*kind, *condition, *cut, activation, subject, a, b)
            || (
                row.source_slot,
                row.destination_slot,
                row.slot_action,
                row.transfer,
            ) != (source, target, write, transfer)
            || (row.mask_before, row.mask_after, row.detail) != (0, 0, 0)
            || (
                row.child,
                row.suspension_reason,
                row.completion,
                row.growth_component,
            ) != (
                child,
                child.map(|_| super::SuspensionReason::Child),
                completion,
                None,
            )
            || (row.success_target, row.failure_target) != (next, failure)
        {
            return Err(invalid());
        }
    }
    Ok(())
}

fn check_facts(facts: &[(usize, OperationFacts); 2], colors: Colors) -> Result<(), ExecutionError> {
    let [(return_id, returned), (move_id, operand)] = facts;
    let Colors {
        state,
        next,
        delivery,
        pending,
    } = colors;
    if (*return_id, *move_id) != (RETURN, MOVE) {
        return Err(invalid());
    }
    for (fact, depth, parent) in [(returned, 0, ENTRY), (operand, 1, RETURN)] {
        if (
            fact.fuel_charge,
            fact.structural_depth,
            fact.continuation,
            fact.responsibility,
        ) != (1, depth, Some(parent), Responsibility::Generated)
        {
            return Err(invalid());
        }
    }
    check_site(
        &returned.slots,
        (RETURN, SlotRole::ReturnDelivery, delivery),
        &[lifetime(
            LifetimePath::Normal,
            RETURN,
            LifetimeExitKind::RetainedAtTerminal,
        )],
    )?;
    check_site(
        &operand.slots,
        (MOVE, SlotRole::Expression, pending),
        &[
            lifetime(LifetimePath::Normal, RETURN, LifetimeExitKind::Transferred),
            lifetime(
                LifetimePath::ConfiguredLimit,
                RETURN,
                LifetimeExitKind::RetainedAtTerminal,
            ),
        ],
    )?;

    let event = |kind, condition, subject, low, high, action| {
        (
            kind,
            condition,
            None,
            O::ActivationId,
            subject,
            low,
            high,
            action,
        )
    };
    let meter_row = |cut, condition, tag, before, after| {
        (
            Cut,
            condition,
            Some(cut),
            O::ActivationId,
            constant(tag),
            before,
            after,
            Action::None,
        )
    };
    let fuel = || meter_row(Fuel, Always, 1_u32, O::CurrentFuel, O::AttemptedFuel);
    let storage = |condition| {
        meter_row(
            LogicalStorage,
            condition,
            4_u32,
            O::CurrentStorage,
            O::AttemptedStorage,
        )
    };
    let reached = |ordinal: u16, arity: u16| {
        event(
            OpReached,
            Always,
            O::WorkId,
            triple(O::ParentWorkId, constant(ordinal), constant(arity)),
            pack32(O::ContinuationOperation, O::ProducerOperation),
            Action::None,
        )
    };
    let reserve = |color, role, operation| {
        event(
            SlotWrite,
            OnSuccess,
            constant(u64::from(color) | (1 << 16)),
            triple(
                O::NextSlotGeneration(color),
                constant(role),
                constant(1_u32),
            ),
            pack32(id(operation), constant(STATE_TYPE)),
            Action::Reserve(color),
        )
    };
    let move_value = |source, target| {
        event(
            SlotTransfer,
            OnMove,
            constant(u64::from(source) | (u64::from(target) << 16)),
            pack32(O::SlotGeneration(source), O::SlotGeneration(target)),
            pack32(O::ActivationId, constant(2_u32)),
            Action::Move(source, target),
        )
    };
    let complete = |color, parent| {
        event(
            OpComplete,
            OnSuccess,
            O::WorkId,
            pack32(constant(1_u32), constant(color)),
            pack32(O::ParentWorkId, id(parent)),
            Action::None,
        )
    };

    // Check packed operands and event ownership against the frozen Return
    // and record-local read sequences, independently of the input templates.
    check_rows(
        &returned.template,
        &[
            fuel(),
            reached(u16::MAX, 0),
            event(
                EventKind::OpSuspend,
                OnSuccess,
                O::WorkId,
                pack32(O::ChildWorkId, id(MOVE)),
                pack32(id(RETURN), constant(1_u32)),
                Action::None,
            ),
            storage(OnSuccess),
            reserve(delivery, 7_u32, RETURN),
            move_value(pending, delivery),
            event(
                SlotWrite,
                OnSuccess,
                constant(u64::from(next) | (4 << 16)),
                constant(0_u32),
                constant(0_u32),
                Action::Vacate(next),
            ),
            (
                ActivationLeave,
                OnSuccess,
                None,
                constant(0_u32),
                O::ActivationId,
                pack32(id(RETURN), constant(NO_OPERATION)),
                pack32(constant(delivery), constant(1_u32)),
                Action::None,
            ),
            event(
                ReturnDeliver,
                OnSuccess,
                constant(delivery),
                O::ValueBits {
                    slot: delivery,
                    half: 0,
                },
                O::ValueBits {
                    slot: delivery,
                    half: 1,
                },
                Action::None,
            ),
            complete(delivery, ENTRY),
            event(
                Terminal,
                OnSuccess,
                constant(2_u32),
                O::CurrentFuel,
                O::StorageHighWater,
                Action::None,
            ),
        ],
        Some(MOVE),
        (9, delivery, ENTRY),
    )?;
    check_rows(
        &operand.template,
        &[
            fuel(),
            reached(0, 1),
            meter_row(
                ExpressionDepth,
                Always,
                3_u32,
                O::PriorExpressionDepth,
                O::ExpressionDepth,
            ),
            storage(Always),
            storage(OnSuccess),
            reserve(pending, 3_u32, MOVE),
            move_value(state, pending),
            complete(pending, RETURN),
        ],
        None,
        (7, pending, RETURN),
    )
}

fn check_suffixes(plan: &NativePlanV1<'_>, suffixes: &[LimitSuffix]) -> Result<(), ExecutionError> {
    // The two Move storage ordinals distinguish lookup from publication;
    // the resumed Return publication has its own independent ordinal zero.
    let expected = [
        (RETURN, 0, Fuel, None, 4_u32),
        (RETURN, 3, LogicalStorage, Some(0), 7),
        (MOVE, 0, Fuel, None, 4),
        (MOVE, 2, ExpressionDepth, None, 6),
        (MOVE, 3, LogicalStorage, Some(0), 7),
        (MOVE, 4, LogicalStorage, Some(1), 7),
    ];
    if suffixes.len() != expected.len() {
        return Err(invalid());
    }
    for (suffix, (operation, index, kind, storage, primary)) in suffixes.iter().zip(expected) {
        if (
            suffix.operation,
            suffix.cut_template_index,
            suffix.cut,
            suffix.storage_ordinal,
            suffix.primary,
        ) != (operation, index, kind, storage, primary)
        {
            return Err(invalid());
        }
        let [stop, leave, terminal] = suffix.steps.as_slice() else {
            return Err(invalid());
        };
        let mut incoming = plan
            .relationships
            .iter()
            .filter(|row| row.operation as usize == operation);
        let parent = incoming.next().ok_or_else(invalid)?.parent_operation;
        if incoming.next().is_some() {
            return Err(invalid());
        }
        let (tag, _, before, after) = meter(kind);
        let expected_steps = [
            (
                LimitStop,
                Some(kind),
                O::ActivationId,
                constant(tag),
                before,
                after,
                ExitTarget::Continue(1),
            ),
            (
                ActivationLeave,
                None,
                constant(0_u32),
                O::ActivationId,
                pack32(id(operation), constant(parent)),
                pack32(constant(NO_OPERATION), constant(3_u32)),
                ExitTarget::Continue(2),
            ),
            (
                Terminal,
                None,
                O::ActivationId,
                constant(primary),
                O::CurrentFuel,
                O::StorageHighWater,
                ExitTarget::LimitUnwind,
            ),
        ];
        for (row, (event, cut, activation, subject, low, high, success)) in
            [stop, leave, terminal].into_iter().zip(expected_steps)
        {
            if (
                row.kind,
                row.cut,
                &row.activation,
                &row.subject,
                &row.payload0,
                &row.payload1,
            ) != (event, cut, &activation, &subject, &low, &high)
                || (row.condition, row.success_target, row.failure_target)
                    != (OnFailure, success, ExitTarget::LimitUnwind)
                || row.child.is_some()
                || row.suspension_reason.is_some()
                || row.completion.is_some()
                || row.source_slot.is_some()
                || row.destination_slot.is_some()
                || row.slot_action.is_some()
                || row.transfer.is_some()
                || row.growth_component.is_some()
                || (row.mask_before, row.mask_after, row.detail) != (0, 0, 0)
            {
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
) -> Result<ExitOperations, ExecutionError> {
    let (prefix, colors) = source(plan, retained, colors)?;
    let facts = build_facts(prefix, colors);
    let suffixes = build_suffixes(&facts)?;
    check_facts(&facts, colors)?;
    check_suffixes(plan, &suffixes)?;
    Ok(ExitOperations { facts, suffixes })
}

#[test]
fn compute_exit_facts_reject_post_move_vacancy_wrong_delivery_and_wrong_failed_cut() {
    use super::super::{admit, compute_loop_colors, fixture::Fixture};
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let retained = admit::admit(&fixture, ROOT).unwrap();
    let plan = super::lower(&fixture, &retained).unwrap();
    let rows = compute_loop_colors::colors(&plan, &retained).unwrap();
    let (_, colors) = source(&plan, &retained, &rows).unwrap();
    let ExitOperations { facts, suffixes } = propose(&plan, &retained, &rows).unwrap();
    assert_eq!(
        facts.map(|(op, facts)| (op, facts.template.len())),
        [(RETURN, 11), (MOVE, 8)]
    );

    let ExitOperations { facts, .. } = propose(&plan, &retained, &rows).unwrap();
    let mut changed = facts.clone();
    let post_move = changed[0].1.template[6].clone();
    changed[1].1.template.insert(7, post_move);
    finish_template(&mut changed[1].1.template);
    assert_eq!(check_facts(&changed, colors), Err(invalid()));

    changed = facts.clone();
    let retirement = &mut changed[0].1.template[6];
    retirement.source_slot = Some(colors.pending);
    retirement.subject = constant(u32::from(colors.pending) | (4 << 16));
    assert_eq!(check_facts(&changed, colors), Err(invalid()));

    changed = facts.clone();
    changed[0].1.template[8].payload1 = O::ValueBits {
        slot: colors.delivery,
        half: 0,
    };
    assert_eq!(check_facts(&changed, colors), Err(invalid()));

    changed = facts;
    changed[1].1.template[6].payload0 = pack32(
        O::SlotGeneration(colors.next),
        O::SlotGeneration(colors.pending),
    );
    assert_eq!(check_facts(&changed, colors), Err(invalid()));

    let mut changed = suffixes.clone();
    changed[5].storage_ordinal = Some(0);
    assert_eq!(check_suffixes(&plan, &changed), Err(invalid()));
    changed = suffixes;
    changed[2].steps[1].payload0 = pack32(id(MOVE), id(ENTRY));
    assert_eq!(check_suffixes(&plan, &changed), Err(invalid()));
}
