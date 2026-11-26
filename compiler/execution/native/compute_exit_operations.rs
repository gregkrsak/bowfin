//! Source-bound pre-emission facts for the original `compute` exit.

use super::super::{
    accounted_occurrences::OrderedNominal,
    admit::AdmittedAttempt,
    compute_join_budget::Budget,
    compute_loop_colors::LoopSource,
    validate::{self, SourceWork},
};
use super::{
    finish_template, template_base, ActivationSource, Completion, CompletionDisposition,
    CompletionTarget, ComputeRootReturnPrefix, CutKind, EventCondition, EventKind,
    EventOperand as O, ExitTarget, GenerationRule, LifetimeExit, LifetimeExitKind, LifetimePath,
    LimitSuffix, NativePlanV1, OperationFacts, PlanRole, Publication, ReachRelationship,
    Responsibility, SlotAction, SlotRole, SlotSite, SlotValueKind, SuspensionReason,
    TemplateAssembly, TemplateStep, Transfer, NO_OPERAND, NO_OPERATION,
};
use crate::execution::{
    contract::{Contract, Role},
    ExecutionError,
};
use crate::{
    hir::{ExprKind, ExprType, FieldId, FunctionId, LocalId, RangeTypeId, RecordId},
    mir::{BasicBlockId, OriginKind, Terminator},
};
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

fn reserve(
    color: u16,
    role: u32,
    operation: usize,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        constant(u32::from(color) | (1 << 16)),
        assembly.triple(
            O::NextSlotGeneration(color),
            constant(role),
            constant(1_u32),
        )?,
        assembly.pair(id(operation), constant(STATE_TYPE))?,
    );
    row.destination_slot = Some(color);
    row.slot_action = Some(SlotAction::Reserve);
    Ok(row)
}

fn moved(
    source: u16,
    destination: u16,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        SlotTransfer,
        OnMove,
        constant(u32::from(source) | (u32::from(destination) << 16)),
        assembly.pair(O::SlotGeneration(source), O::SlotGeneration(destination))?,
        assembly.pair(O::ActivationId, constant(2_u32))?,
    );
    row.source_slot = Some(source);
    row.destination_slot = Some(destination);
    row.transfer = Some(Transfer::Move);
    Ok(row)
}

fn resume(
    result: u16,
    parent: usize,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        assembly.pair(constant(1_u32), constant(result))?,
        assembly.pair(O::ParentWorkId, id(parent))?,
    );
    row.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result),
        target: CompletionTarget::ResumeParent {
            parent_operation: parent as u32,
        },
    });
    Ok(row)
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
    exits: &[LifetimeExit],
    mut template: Vec<TemplateStep>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<(usize, OperationFacts), ExecutionError> {
    let mut slot_exits = assembly.rows(exits.len())?;
    assembly.work(exits.len())?;
    slot_exits.extend(exits.iter().copied());
    let mut slots = assembly.rows(1)?;
    assembly.work(1)?;
    slots.push(SlotSite {
        operation,
        role,
        subject: operation as u32,
        owner_function: ROOT,
        value_kind: SlotValueKind::State,
        nominal_type: STATE_TYPE,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color,
        exits: slot_exits,
    });
    assembly.work(template.len())?;
    finish_template(&mut template);
    Ok((
        operation,
        OperationFacts {
            fuel_charge: 1,
            structural_depth,
            continuation: Some(parent),
            slots,
            template,
            responsibility: Responsibility::Generated,
        },
    ))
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
        assembly.triple(O::ParentWorkId, constant(ordinal), constant(arity))?,
        assembly.pair(O::ContinuationOperation, O::ProducerOperation)?,
    ))
}

fn build_facts(
    colors: Colors,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<[(usize, OperationFacts); 2], ExecutionError> {
    let Colors {
        state,
        next,
        delivery,
        pending,
    } = colors;
    let mut returned = assembly.rows(11)?;
    assembly.work(11)?;
    returned.push(cut(Fuel, Always));
    returned.push(reached(NO_OPERAND, 0, assembly)?);
    let mut suspend = template_base(
        EventKind::OpSuspend,
        OnSuccess,
        O::WorkId,
        assembly.pair(O::ChildWorkId, id(MOVE))?,
        assembly.pair(id(RETURN), constant(1_u32))?,
    );
    suspend.child = Some(MOVE);
    suspend.suspension_reason = Some(SuspensionReason::Child);
    returned.push(suspend);
    returned.push(cut(LogicalStorage, OnSuccess));
    returned.push(reserve(delivery, 7, RETURN, assembly)?);
    returned.push(moved(pending, delivery, assembly)?);
    let mut retire_next = template_base(
        SlotWrite,
        OnSuccess,
        constant(u32::from(next) | (4 << 16)),
        constant(0_u32),
        constant(0_u32),
    );
    retire_next.source_slot = Some(next);
    retire_next.slot_action = Some(SlotAction::Vacate);
    returned.push(retire_next);
    let mut leave = template_base(
        ActivationLeave,
        OnSuccess,
        O::ActivationId,
        assembly.pair(id(RETURN), constant(NO_OPERATION))?,
        assembly.pair(constant(delivery), constant(1_u32))?,
    );
    leave.activation = constant(0_u32);
    returned.push(leave);
    returned.push(template_base(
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
    ));
    returned.push(resume(delivery, ENTRY, assembly)?);
    returned.push(template_base(
        Terminal,
        OnSuccess,
        constant(2_u32),
        O::CurrentFuel,
        O::StorageHighWater,
    ));

    let mut operand = assembly.rows(8)?;
    assembly.work(8)?;
    operand.push(cut(Fuel, Always));
    operand.push(reached(0, 1, assembly)?);
    operand.push(cut(ExpressionDepth, Always));
    operand.push(cut(LogicalStorage, Always));
    operand.push(cut(LogicalStorage, OnSuccess));
    operand.push(reserve(pending, 3, MOVE, assembly)?);
    operand.push(moved(state, pending, assembly)?);
    operand.push(resume(pending, RETURN, assembly)?);

    Ok([
        fact(
            RETURN,
            ENTRY,
            0,
            SlotRole::ReturnDelivery,
            delivery,
            &[lifetime(
                LifetimePath::Normal,
                RETURN,
                LifetimeExitKind::RetainedAtTerminal,
            )],
            returned,
            assembly,
        )?,
        fact(
            MOVE,
            RETURN,
            1,
            SlotRole::Expression,
            pending,
            &[
                lifetime(LifetimePath::Normal, RETURN, LifetimeExitKind::Transferred),
                lifetime(
                    LifetimePath::ConfiguredLimit,
                    RETURN,
                    LifetimeExitKind::RetainedAtTerminal,
                ),
            ],
            operand,
            assembly,
        )?,
    ])
}

fn suffix(
    operation: usize,
    parent: usize,
    index: usize,
    kind: CutKind,
    ordinal: Option<u16>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<LimitSuffix, ExecutionError> {
    let mut steps = assembly.rows(3)?;
    assembly.work(3)?;
    let (tag, primary, before, after) = meter(kind);
    let mut stop = template_base(LimitStop, OnFailure, constant(tag), before, after);
    stop.cut = Some(kind);
    stop.success_target = ExitTarget::Continue(1);
    steps.push(stop);
    let mut leave = template_base(
        ActivationLeave,
        OnFailure,
        O::ActivationId,
        assembly.pair(id(operation), id(parent))?,
        assembly.pair(constant(NO_OPERATION), constant(3_u32))?,
    );
    leave.activation = constant(0_u32);
    leave.success_target = ExitTarget::Continue(2);
    steps.push(leave);
    let mut terminal = template_base(
        Terminal,
        OnFailure,
        constant(primary),
        O::CurrentFuel,
        O::StorageHighWater,
    );
    terminal.success_target = ExitTarget::LimitUnwind;
    steps.push(terminal);
    assembly.work(steps.len())?;
    for row in &mut steps {
        row.failure_target = ExitTarget::LimitUnwind;
    }
    Ok(LimitSuffix {
        operation,
        cut: kind,
        cut_template_index: index,
        storage_ordinal: ordinal,
        primary,
        steps,
    })
}

const SUFFIXES: usize = 6;

fn build_suffixes(
    facts: &[(usize, OperationFacts); 2],
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<Vec<LimitSuffix>, ExecutionError> {
    let mut suffixes = assembly.rows(SUFFIXES)?;
    for (operation, fact) in facts {
        assembly.work(1)?;
        let parent = fact.continuation.ok_or_else(invalid)?;
        let mut ordinal = 0;
        for (index, row) in fact.template.iter().enumerate() {
            assembly.work(1)?;
            if let Some(kind) = row.cut {
                if suffixes.len() == SUFFIXES {
                    return Err(invalid());
                }
                let storage = (kind == LogicalStorage).then_some(ordinal);
                ordinal += u16::from(storage.is_some());
                suffixes.push(suffix(*operation, parent, index, kind, storage, assembly)?);
            }
        }
    }
    if suffixes.len() != SUFFIXES {
        return Err(invalid());
    }
    Ok(suffixes)
}

fn check_site(
    site: &[SlotSite],
    (operation, role, color): (usize, SlotRole, u16),
    exits: &[LifetimeExit],
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    work(1 + exits.len())?;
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

// Independent expectations borrow no allocation and never own recursive
// operands. The frozen Exit vocabulary packs only leaf values.
enum ExpectedOperand {
    Atom(O),
    Pair(O, O),
    Triple(O, O, O),
}

impl ExpectedOperand {
    fn matches(&self, actual: &O, work: SourceWork<'_>) -> Result<bool, ExecutionError> {
        use ExpectedOperand::*;
        work(1)?;
        Ok(match (self, actual) {
            (Atom(expected), actual) => expected == actual,
            (Pair(low, high), O::Pack32(a, b)) => {
                work(2)?;
                low == a.as_ref() && high == b.as_ref()
            }
            (Triple(low, middle, high), O::Pack32_16_16(a, b, c)) => {
                work(3)?;
                low == a.as_ref() && middle == b.as_ref() && high == c.as_ref()
            }
            _ => false,
        })
    }
}

fn check_rows(
    actual: &[TemplateStep],
    expected: &[(
        EventKind,
        EventCondition,
        Option<CutKind>,
        O,
        O,
        ExpectedOperand,
        ExpectedOperand,
        Action,
    )],
    expected_child: Option<usize>,
    expected_complete: (usize, u16, usize),
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    work(1)?;
    if actual.len() != expected.len() {
        return Err(invalid());
    }
    for (index, (row, (kind, condition, cut, activation, subject, a, b, action))) in
        actual.iter().zip(expected).enumerate()
    {
        work(1)?;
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
        ) != (*kind, *condition, *cut, activation, subject)
            || !a.matches(&row.payload0, work)?
            || !b.matches(&row.payload1, work)?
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
    check_fact_rows(
        facts.each_ref().map(|(op, fact)| (*op, fact)),
        colors,
        &|_| Ok(()),
    )
}

fn check_fact_rows(
    facts: [(usize, &OperationFacts); 2],
    colors: Colors,
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    use ExpectedOperand::{Atom, Pair, Triple};

    work(1)?;
    let [(return_id, returned), (move_id, operand)] = facts;
    let Colors {
        state,
        next,
        delivery,
        pending,
    } = colors;
    if (return_id, move_id) != (RETURN, MOVE) {
        return Err(invalid());
    }
    for (fact, depth, parent) in [(returned, 0, ENTRY), (operand, 1, RETURN)] {
        work(1)?;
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
        work,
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
        work,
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
            Atom(before),
            Atom(after),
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
            Triple(O::ParentWorkId, constant(ordinal), constant(arity)),
            Pair(O::ContinuationOperation, O::ProducerOperation),
            Action::None,
        )
    };
    let reserve = |color, role, operation| {
        event(
            SlotWrite,
            OnSuccess,
            constant(u64::from(color) | (1 << 16)),
            Triple(
                O::NextSlotGeneration(color),
                constant(role),
                constant(1_u32),
            ),
            Pair(id(operation), constant(STATE_TYPE)),
            Action::Reserve(color),
        )
    };
    let move_value = |source, target| {
        event(
            SlotTransfer,
            OnMove,
            constant(u64::from(source) | (u64::from(target) << 16)),
            Pair(O::SlotGeneration(source), O::SlotGeneration(target)),
            Pair(O::ActivationId, constant(2_u32)),
            Action::Move(source, target),
        )
    };
    let complete = |color, parent| {
        event(
            OpComplete,
            OnSuccess,
            O::WorkId,
            Pair(constant(1_u32), constant(color)),
            Pair(O::ParentWorkId, id(parent)),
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
                Pair(O::ChildWorkId, id(MOVE)),
                Pair(id(RETURN), constant(1_u32)),
                Action::None,
            ),
            storage(OnSuccess),
            reserve(delivery, 7_u32, RETURN),
            move_value(pending, delivery),
            event(
                SlotWrite,
                OnSuccess,
                constant(u64::from(next) | (4 << 16)),
                Atom(constant(0_u32)),
                Atom(constant(0_u32)),
                Action::Vacate(next),
            ),
            (
                ActivationLeave,
                OnSuccess,
                None,
                constant(0_u32),
                O::ActivationId,
                Pair(id(RETURN), constant(NO_OPERATION)),
                Pair(constant(delivery), constant(1_u32)),
                Action::None,
            ),
            event(
                ReturnDeliver,
                OnSuccess,
                constant(delivery),
                Atom(O::ValueBits {
                    slot: delivery,
                    half: 0,
                }),
                Atom(O::ValueBits {
                    slot: delivery,
                    half: 1,
                }),
                Action::None,
            ),
            complete(delivery, ENTRY),
            event(
                Terminal,
                OnSuccess,
                constant(2_u32),
                Atom(O::CurrentFuel),
                Atom(O::StorageHighWater),
                Action::None,
            ),
        ],
        Some(MOVE),
        (9, delivery, ENTRY),
        work,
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
        work,
    )
}

fn check_suffixes(plan: &NativePlanV1<'_>, suffixes: &[LimitSuffix]) -> Result<(), ExecutionError> {
    for (operation, expected_parent) in [(RETURN, ENTRY), (MOVE, RETURN)] {
        let mut incoming = plan
            .relationships
            .iter()
            .filter(|row| row.operation as usize == operation);
        if incoming.next().map(|row| row.parent_operation as usize) != Some(expected_parent)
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
    use ExpectedOperand::{Atom, Pair};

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
    for (operation, index, kind, storage, primary) in expected {
        work(1)?;
        let suffix = next()?.ok_or_else(invalid)?;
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
        let parent = if operation == RETURN { ENTRY } else { RETURN };
        let (tag, _, before, after) = meter(kind);
        let expected_steps = [
            (
                LimitStop,
                Some(kind),
                O::ActivationId,
                constant(tag),
                Atom(before),
                Atom(after),
                ExitTarget::Continue(1),
            ),
            (
                ActivationLeave,
                None,
                constant(0_u32),
                O::ActivationId,
                Pair(id(operation), id(parent)),
                Pair(constant(NO_OPERATION), constant(3_u32)),
                ExitTarget::Continue(2),
            ),
            (
                Terminal,
                None,
                O::ActivationId,
                constant(primary),
                Atom(O::CurrentFuel),
                Atom(O::StorageHighWater),
                ExitTarget::LimitUnwind,
            ),
        ];
        for (row, (event, cut, activation, subject, low, high, success)) in
            [stop, leave, terminal].into_iter().zip(expected_steps)
        {
            work(1)?;
            if (row.kind, row.cut, &row.activation, &row.subject)
                != (event, cut, &activation, &subject)
                || !low.matches(&row.payload0, work)?
                || !high.matches(&row.payload1, work)?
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
    work(1)?;
    if next()?.is_some() {
        return Err(invalid());
    }
    Ok(())
}

struct ExitSource {
    target: BasicBlockId,
    colors: Colors,
}

// Establish the two original exit operations and their retained source
// context. This borrows the charged recurrence and color solution, without
// constructing a proposal or assuming any of the caller facts are installed.
fn exit_source(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    source: &LoopSource,
    work: SourceWork<'_>,
) -> Result<ExitSource, ExecutionError> {
    use super::super::liveness::SiteRole;
    use crate::ast::BinaryOp;
    use crate::hir::{Place, ValueType};

    work(1)?;
    if plan.root != ROOT
        || retained.entry() != ROOT
        || !std::ptr::eq(plan.executable, retained.executable)
        || (
            source.shape.root_entry,
            source.shape.initial_let,
            source.shape.next_let,
            source.shape.branches[0],
            source.shape.root_return,
        ) != (ENTRY, STATE, NEXT, HEADER, RETURN)
    {
        return Err(invalid());
    }
    let root = validate::source_function(plan, ROOT, work)?;
    let header = validate::source_block(root, source.header, work)?;
    let Terminator::Branch {
        condition,
        then_target,
        else_target,
    } = header.terminator()
    else {
        return Err(invalid());
    };
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left,
        right,
    } = &condition.kind
    else {
        return Err(invalid());
    };
    let ExprKind::IntegerLiteral(threshold) = &left.kind else {
        return Err(invalid());
    };
    let exit = validate::source_block(root, *else_target, work)?;
    let Terminator::Return { value } = exit.terminator() else {
        return Err(invalid());
    };
    let origin = retained
        .executable
        .origin_with_work(ROOT, *else_target, || work(1))?;
    let header_origin = retained
        .executable
        .origin_with_work(ROOT, source.header, || work(1))?;
    work(1)?;
    if header_origin.kind != OriginKind::While
        || then_target != &source.body
        || !exit.statements().is_empty()
        || value.kind != ExprKind::Local(LocalId(0))
        || value.ty != ExprType::Record(RecordId(0))
        || left.ty != ExprType::IntegerLiteral
        || right.ty != ExprType::Range(RangeTypeId(1))
        || !matches!(
            &right.kind,
            ExprKind::CopyFieldRead {
                owner: Place::Local(LocalId(0)),
                record: RecordId(0),
                field: FieldId(1),
            }
        )
    {
        return Err(invalid());
    }
    for (id, role, plan_role, span, expected_expression) in [
        (
            RETURN,
            Role::Terminator,
            PlanRole::Terminator,
            origin.span,
            None,
        ),
        (
            MOVE,
            Role::Expression,
            PlanRole::Expression,
            value.span,
            Some(value),
        ),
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
            ) == (ROOT, *else_target, 0, role, span)
                && ordinal.replace(site.ordinal).is_some()
            {
                return Err(invalid());
            }
        }
        let original_ordinal = ordinal.ok_or_else(invalid)?;
        work(1)?;
        let op = plan.operations.get(id).ok_or_else(invalid)?;
        if (
            op.function,
            op.block,
            op.statement,
            op.role,
            op.origin,
            op.origin_kind,
            op.contract_site,
        ) != (
            ROOT,
            *else_target,
            0,
            plan_role,
            span,
            origin.kind,
            Some(original_ordinal),
        ) || match (op.expression.as_ref(), expected_expression) {
            (None, None) => op.children.as_slice() != [MOVE],
            (Some(candidate), Some(original)) => {
                !op.children.is_empty() || !validate::expression_matches(candidate, original, work)?
            }
            _ => true,
        } {
            return Err(invalid());
        }
    }
    let expected = [
        ReachRelationship {
            operation: RETURN as u32,
            parent_operation: ENTRY as u32,
            operand_ordinal: NO_OPERAND,
            parent_operand_arity: 0,
            continuation_operation: ENTRY as u32,
            producer_operation: HEADER as u32,
            selected_target: Some(*else_target),
        },
        ReachRelationship {
            operation: MOVE as u32,
            parent_operation: RETURN as u32,
            operand_ordinal: 0,
            parent_operand_arity: 1,
            continuation_operation: RETURN as u32,
            producer_operation: RETURN as u32,
            selected_target: None,
        },
    ];
    let mut found = [false; 2];
    for relation in &plan.relationships {
        work(1)?;
        let index = match relation.operation as usize {
            RETURN => 0,
            MOVE => 1,
            _ => continue,
        };
        if found[index] || *relation != expected[index] {
            return Err(invalid());
        }
        found[index] = true;
    }
    if found != [true; 2] {
        return Err(invalid());
    }
    work(1)?;
    let last = source.iterations.last().ok_or_else(invalid)?;
    let count = u32::try_from(source.iterations.len()).map_err(|_| invalid())?;
    let program = &retained.executable.program;
    let state = program.local(LocalId(0));
    let next = program.local(LocalId(1));
    let record = program.record(RecordId(0));
    if (state.function, state.ty, next.function, next.ty)
        != (
            ROOT,
            ValueType::Record(RecordId(0)),
            ROOT,
            ValueType::Range(RangeTypeId(0)),
        )
        || record.fields.as_slice() != [FieldId(0), FieldId(1)]
        || last.after_left >= *threshold
        || count != 64
        || last.proposed_next_generation != count
        || last.prior_next_generation != count.checked_sub(1)
        || [STATE, RETURN, MOVE].map(|id| source.occurrences[id]) != [1; 3]
        || source.occurrences[NEXT] != count
        || source.occurrences[HEADER] != count + 1
    {
        return Err(invalid());
    }
    for (index, bits) in [(0, last.after_x), (1, last.after_left), (0, last.next)] {
        work(1)?;
        let range_id = RangeTypeId(index);
        let range = program.range(range_id);
        if program.field(record.fields[index]).range_type() != Some(range_id)
            || !(range.min..=range.max).contains(&bits)
        {
            return Err(invalid());
        }
    }
    for (op, role, subject) in [
        (STATE, SiteRole::Local, 0),
        (NEXT, SiteRole::Local, 1),
        (RETURN, SiteRole::ReturnDelivery, RETURN as u32),
        (MOVE, SiteRole::Expression, MOVE as u32),
    ] {
        let mut found = false;
        for site in &source.sites {
            work(1)?;
            if site.key.operation as usize == op {
                if found
                    || site.key.within_operation != 0
                    || site.role != role
                    || site.subject != subject
                {
                    return Err(invalid());
                }
                found = true;
            }
        }
        if !found {
            return Err(invalid());
        }
    }
    work(4)?;
    let [Some(state), Some(next), Some(delivery), Some(pending)] =
        [STATE, NEXT, RETURN, MOVE].map(|op| source.colors[op])
    else {
        return Err(invalid());
    };
    if [state, next, delivery, pending]
        .iter()
        .any(|color| usize::from(*color) >= super::super::carrier::SLOT_CAPACITY)
        || state == pending
        || pending == delivery
        || next == delivery
        || next == pending
    {
        return Err(invalid());
    }
    Ok(ExitSource {
        target: *else_target,
        colors: Colors {
            state,
            next,
            delivery,
            pending,
        },
    })
}

pub(super) fn propose_accounted(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    source: &LoopSource,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<ExitOperations, ExecutionError> {
    let TemplateAssembly::Accounted { attempt, cleanup } = &*assembly else {
        return Err(invalid());
    };
    attempt.require_executable(retained.executable)?;
    cleanup.require_attempt(attempt)?;
    assembly.work(1)?;
    if attempt.root() != ROOT || !std::ptr::eq(plan.fixture, attempt.fixture()) {
        return Err(invalid());
    }
    let original = exit_source(plan, retained, source, &|units| assembly.work(units))?;
    let facts = build_facts(original.colors, assembly)?;
    let suffixes = build_suffixes(&facts, assembly)?;
    Ok(ExitOperations { facts, suffixes })
}

// The checked reach ledger supplies the actual original last visit and its
// activation. It has no physical slot or installed caller facts.
fn check_occurrences(
    plan: &NativePlanV1<'_>,
    admitted: &AdmittedAttempt<'_, '_>,
    source: &LoopSource,
    ordered: &OrderedNominal,
    target: BasicBlockId,
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let identity = (
        attempt.request_identity(),
        attempt.identity(),
        ROOT,
        plan.executable as *const _,
    );
    work(1)?;
    if (
        ordered.request_id,
        ordered.attempt_id,
        ordered.root,
        ordered.executable,
    ) != identity
    {
        return Err(invalid());
    }
    let [entry, prefix @ .., returned, operand] = ordered.rows.as_slice() else {
        return Err(invalid());
    };
    work(1)?;
    if (
        entry.ordinal,
        entry.operation as usize,
        entry.function,
        entry.activation,
    ) != (0, ENTRY, ROOT, 0)
        || entry.lexical_parent.is_some()
        || entry.predecessor.is_some()
        || !entry.completed
    {
        return Err(invalid());
    }
    let mut header_visits = 0;
    let mut binding_visits = 0;
    let mut false_header = None;
    let mut last_binding = None;
    for row in prefix {
        work(1)?;
        match row.operation as usize {
            HEADER => {
                let expected = if header_visits < source.iterations.len() {
                    source.body
                } else {
                    target
                };
                if row.function != ROOT
                    || row.block != source.header
                    || row.activation != 0
                    || !row.completed
                    || row.loop_iteration.map(usize::from) != Some(header_visits)
                    || row.selected_successor != Some(expected)
                    || false_header.is_some()
                {
                    return Err(invalid());
                }
                if expected == target {
                    false_header = Some(row.ordinal);
                }
                header_visits += 1;
            }
            NEXT => {
                if row.function != ROOT
                    || row.block != source.body
                    || row.activation != 0
                    || row.loop_iteration.map(usize::from) != Some(binding_visits)
                    || !row.completed
                    || false_header.is_some()
                {
                    return Err(invalid());
                }
                binding_visits += 1;
                last_binding = Some(row.ordinal);
            }
            RETURN | MOVE => return Err(invalid()),
            _ => {}
        }
    }
    work(1)?;
    let header_ordinal = false_header.ok_or_else(invalid)?;
    if header_visits != source.iterations.len() + 1
        || binding_visits != source.iterations.len()
        || last_binding.ok_or_else(invalid)? >= header_ordinal
        || header_ordinal.checked_add(4) != Some(returned.ordinal)
    {
        return Err(invalid());
    }
    for (row, id, parent) in [(returned, RETURN, 0), (operand, MOVE, returned.ordinal)] {
        work(1)?;
        let op = plan.operations.get(id).ok_or_else(invalid)?;
        if (row.request_id, row.attempt_id, row.root, row.executable) != identity
            || (
                row.operation as usize,
                row.function,
                row.block,
                row.statement,
                row.role,
                row.contract_site,
                row.origin,
            ) != (id, ROOT, target, 0, op.role, op.contract_site, op.origin)
            || row.activation != 0
            || row.lexical_parent != Some(parent)
            || row.loop_iteration.map(usize::from) != Some(source.iterations.len())
            || row.predecessor != row.ordinal.checked_sub(1)
            || row.selected_successor.is_some()
            || !row.completed
        {
            return Err(invalid());
        }
    }
    work(1)?;
    if returned.ordinal.checked_add(1) != Some(operand.ordinal) {
        return Err(invalid());
    }
    Ok(())
}

/// Recompare only the installed terminal family with the original contract,
/// retained reach ledger, and typed custody sequence.
pub(super) fn check_accounted(
    plan: &NativePlanV1<'_>,
    admitted: &AdmittedAttempt<'_, '_>,
    source: &LoopSource,
    ordered: &OrderedNominal,
    budget: &Budget<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    budget.require_attempt(admitted.attempt())?;
    let work = &|units| budget.work(units);
    let original = exit_source(plan, admitted.contract(), source, work)?;
    check_occurrences(plan, admitted, source, ordered, original.target, work)?;

    let installed = |id: usize| -> Result<_, ExecutionError> {
        work(1)?;
        Ok((
            id,
            plan.operations
                .get(id)
                .and_then(|op| op.facts.as_ref())
                .ok_or_else(invalid)?,
        ))
    };
    let returned = installed(RETURN)?;
    work(1)?;
    if returned.1.template.get(8).map(|row| &row.payload1)
        != Some(&O::ValueBits {
            slot: original.colors.delivery,
            half: 1,
        })
    {
        return Err(ExecutionError::integrity(
            "N1 compute exit delivery right half",
        ));
    }
    check_fact_rows([returned, installed(MOVE)?], original.colors, work)?;
    // Return resumes Entry's already installed terminal completion.
    let entry = installed(ENTRY)?;
    work(1)?;
    let terminal = entry.1.template.last().ok_or_else(invalid)?;
    if (
        terminal.kind,
        terminal.condition,
        &terminal.activation,
        terminal.completion,
    ) != (
        OpComplete,
        OnSuccess,
        &O::ActivationId,
        Some(Completion {
            disposition: CompletionDisposition::Terminal,
            result_slot: None,
            target: CompletionTarget::NoSuccessor,
        }),
    ) || terminal.success_target != ExitTarget::Return
    {
        return Err(invalid());
    }
    let mut suffixes = plan.limit_suffixes.iter();
    check_suffix_rows(
        &mut || loop {
            work(1)?;
            let Some(suffix) = suffixes.next() else {
                return Ok(None);
            };
            if matches!(suffix.operation, RETURN | MOVE) {
                return Ok(Some(suffix));
            }
        },
        work,
    )
}

pub(in crate::execution::native) fn propose(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: &[Option<u16>; 40],
) -> Result<ExitOperations, ExecutionError> {
    let (_, colors) = source(plan, retained, colors)?;
    let mut assembly = TemplateAssembly::Retained;
    let facts = build_facts(colors, &mut assembly)?;
    let suffixes = build_suffixes(&facts, &mut assembly)?;
    check_facts(&facts, colors)?;
    check_suffixes(plan, &suffixes)?;
    Ok(ExitOperations { facts, suffixes })
}

#[test]
fn compute_exit_facts_reject_post_move_vacancy_wrong_delivery_and_wrong_failed_cut() {
    use super::super::{admit, compute_loop_colors, fixture::Fixture};
    use super::pack32;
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
