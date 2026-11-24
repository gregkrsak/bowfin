//! Detached nominal operation templates for compute's first Let and seed Call.
//! Exact dynamic work IDs and carrier row history remain replay obligations.

use super::{
    contained_relationship, finish_template, operand_relationship, pack32, relationship_matches,
    template_base, Completion, CompletionDisposition, CompletionTarget, CutKind, EventCondition,
    EventKind, EventOperand, ExitTarget, GeometryCut, GeometryVector, NativePlanV1, PlanRole,
    Publication, ReachRelationship, SlotAction, SuspensionReason, TemplateStep, Transfer,
    NO_OPERAND, NO_OPERATION,
};
use crate::{
    execution::{contract::Contract, ExecutionError},
    hir::{ExprKind, ExprType, FunctionId, LocalId, RecordId},
    mir::{Statement, Terminator},
};

use EventCondition::{Always, OnGrowth, OnMove, OnSuccess};
use EventKind::{Cut, OpComplete, OpReached, OpSuspend, SlotTransfer, SlotWrite};
use EventOperand as Operand;

const STATE: u64 = 0x8000_0000;

struct Proposal {
    statement: usize,
    call: usize,
    callee: usize,
    next: ReachRelationship,
    local_subject: u32,
    local_color: u16,
    result_color: u16,
    storage: Vec<GeometryCut>,
    binding: [TemplateStep; 10],
    initializer: [TemplateStep; 5],
}

fn rejected() -> ExecutionError {
    ExecutionError::integrity("N1 compute initial Let and seed Call nominal templates")
}

fn cut(kind: CutKind, condition: EventCondition) -> TemplateStep {
    let (tag, before, after) = match kind {
        CutKind::Fuel => (1, Operand::CurrentFuel, Operand::AttemptedFuel),
        CutKind::ExpressionDepth => (3, Operand::PriorExpressionDepth, Operand::ExpressionDepth),
        CutKind::LogicalStorage => (4, Operand::CurrentStorage, Operand::AttemptedStorage),
        CutKind::CallDepth => (2, Operand::PriorCallDepth, Operand::CallDepth),
    };
    let mut step = template_base(Cut, condition, Operand::Constant(tag), before, after);
    step.cut = Some(kind);
    if condition == OnGrowth {
        step.growth_component = Some(0);
    }
    step
}

fn pack_parent(parent: Operand, ordinal: u16, arity: u16) -> Operand {
    Operand::Pack32_16_16(
        Box::new(parent),
        Box::new(Operand::Constant(u64::from(ordinal))),
        Box::new(Operand::Constant(u64::from(arity))),
    )
}

fn reach(incoming: ReachRelationship) -> TemplateStep {
    template_base(
        OpReached,
        Always,
        Operand::WorkId,
        pack_parent(
            Operand::ParentWorkId,
            incoming.operand_ordinal,
            incoming.parent_operand_arity,
        ),
        pack32(Operand::ContinuationOperation, Operand::ProducerOperation),
    )
}

fn suspend(owner: usize, child: usize, reason: SuspensionReason) -> TemplateStep {
    let reason_code = match reason {
        SuspensionReason::Child => 1,
        SuspensionReason::Call => 2,
        SuspensionReason::Control => 3,
    };
    let mut step = template_base(
        OpSuspend,
        OnSuccess,
        Operand::WorkId,
        pack32(Operand::ChildWorkId, Operand::Constant(child as u64)),
        pack32(
            Operand::Constant(owner as u64),
            Operand::Constant(reason_code),
        ),
    );
    step.child = Some(child);
    step.suspension_reason = Some(reason);
    step
}

fn propose(plan: &NativePlanV1<'_>) -> Result<Proposal, ExecutionError> {
    use super::super::{compute_plan, liveness};
    let shape = compute_plan::structure(plan).map_err(|_| rejected())?;
    let statement = shape.initial_let;
    let call = shape.seed_call;
    let callee = shape.seed_entry;
    let body = plan
        .executable
        .function(plan.root)?
        .block(plan.operations[statement].block);
    let [Statement::Let { local, .. }] = body.statements() else {
        return Err(rejected());
    };
    let local_subject = u32::try_from(local.0).map_err(|_| rejected())?;
    let mut following = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function == plan.root
            && op.block == plan.operations[statement].block
            && op.role == PlanRole::Terminator
    });
    let (following_id, _) = following.next().ok_or_else(rejected)?;
    if following.next().is_some() {
        return Err(rejected());
    }
    let next = contained_relationship(plan, shape.root_entry, statement, following_id, None)?;

    let sites = compute_plan::successful_value_sites(plan).map_err(|_| rejected())?;
    let [local, result, ..] = sites.as_slice() else {
        return Err(rejected());
    };
    if (local.key.operation as usize, local.role) != (statement, liveness::SiteRole::Local)
        || (result.key.operation as usize, result.role) != (call, liveness::SiteRole::CallResult)
    {
        return Err(rejected());
    }
    // At successful publication the converted CallResult must overlap the
    // new LOCAL through Move. These are the first two static keys, so later
    // sites cannot change their lowest-free colors. This proves no row history
    // or fit for the rest of the graph.
    let colors = liveness::color(&[local.key, result.key], &[(0, 1)]).map_err(|_| rejected())?;
    let local_color = colors[0];
    let result_color = colors[1];

    let mut reserve = template_base(
        SlotWrite,
        OnSuccess,
        Operand::Constant(u64::from(local_color) | (1 << 16)),
        pack_parent(Operand::NextSlotGeneration(local_color), 2, 1),
        pack32(
            Operand::Constant(u64::from(local_subject)),
            Operand::Constant(STATE),
        ),
    );
    reserve.destination_slot = Some(local_color);
    reserve.slot_action = Some(SlotAction::Reserve);

    let mut transfer = template_base(
        SlotTransfer,
        OnMove,
        Operand::Constant(u64::from(result_color) | (u64::from(local_color) << 16)),
        pack32(
            Operand::SlotGeneration(result_color),
            Operand::SlotGeneration(local_color),
        ),
        pack32(Operand::ActivationId, Operand::Constant(2)),
    );
    transfer.source_slot = Some(result_color);
    transfer.destination_slot = Some(local_color);
    transfer.transfer = Some(Transfer::Move);

    let mut binding_done = template_base(
        OpComplete,
        OnSuccess,
        Operand::WorkId,
        pack32(
            Operand::Constant(3),
            Operand::Constant(u64::from(NO_OPERATION)),
        ),
        pack32(
            Operand::NextWorkId,
            Operand::Constant(u64::from(next.operation)),
        ),
    );
    binding_done.completion = Some(Completion {
        disposition: CompletionDisposition::NoValue,
        result_slot: None,
        target: CompletionTarget::Fresh { relationship: next },
    });

    let mut call_done = template_base(
        OpComplete,
        OnSuccess,
        Operand::WorkId,
        pack32(
            Operand::Constant(1),
            Operand::Constant(u64::from(result_color)),
        ),
        pack32(Operand::ParentWorkId, Operand::Constant(statement as u64)),
    );
    call_done.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result_color),
        target: CompletionTarget::ResumeParent {
            parent_operation: statement as u32,
        },
    });

    let mut binding = [
        cut(CutKind::Fuel, Always),
        reach(contained_relationship(
            plan,
            shape.root_entry,
            shape.root_entry,
            statement,
            None,
        )?),
        cut(CutKind::LogicalStorage, Always),
        cut(CutKind::LogicalStorage, OnGrowth),
        cut(CutKind::LogicalStorage, OnGrowth),
        suspend(statement, call, SuspensionReason::Child),
        cut(CutKind::LogicalStorage, OnSuccess),
        reserve,
        transfer,
        binding_done,
    ];
    let mut initializer = [
        cut(CutKind::Fuel, Always),
        reach(operand_relationship(plan, statement, 0)?),
        cut(CutKind::ExpressionDepth, Always),
        suspend(call, callee, SuspensionReason::Call),
        call_done,
    ];
    finish_template(&mut binding);
    finish_template(&mut initializer);
    let book = compute_plan::seed_initialization_geometry(plan).map_err(|_| rejected())?;
    let storage = book
        .rows()
        .iter()
        .filter(|row| row.operation == statement)
        .cloned()
        .collect();
    if book.rows().iter().any(|row| row.operation == call) {
        return Err(rejected());
    }
    Ok(Proposal {
        statement,
        call,
        callee,
        next,
        local_subject,
        local_color,
        result_color,
        storage,
        binding,
        initializer,
    })
}

fn validate(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    candidate: &Proposal,
) -> Result<(), ExecutionError> {
    use super::super::validate as original;
    let root = FunctionId(2);
    original::structural_approval(plan, retained, root)?;
    original::relationships(plan)?;
    original::edges(plan)?;
    let function = retained.executable.function(root)?;
    let block = function.block(function.entry());
    let [Statement::Let {
        local: LocalId(0),
        span,
        initializer,
        ..
    }] = block.statements()
    else {
        return Err(rejected());
    };
    let ExprKind::Call {
        function: callee,
        arguments,
    } = &initializer.kind
    else {
        return Err(rejected());
    };
    if *callee != FunctionId(0)
        || !arguments.is_empty()
        || initializer.ty != ExprType::Record(RecordId(0))
        || !matches!(block.terminator(), Terminator::Goto { .. })
        || retained.functions() != [root, FunctionId(0), FunctionId(1)]
    {
        return Err(rejected());
    }
    let original_site = |ordinal, role, span| {
        retained
            .sites()
            .get(ordinal)
            .filter(|site: &&crate::execution::contract::Site| {
                site.function == root
                    && site.block == function.entry()
                    && site.statement == 0
                    && site.role == role
                    && site.origin == span
            })
            .ok_or_else(rejected)
    };
    let statement = original_site(0, crate::execution::contract::Role::Statement, *span)?;
    let call = original_site(
        1,
        crate::execution::contract::Role::Expression,
        initializer.span,
    )?;
    let statement_id = statement.ordinal + 1; // Leading compute Entry.
    let call_id = call.ordinal + 1;
    let callee_id = retained
        .sites()
        .iter()
        .find(|site| site.function == *callee)
        .ok_or_else(rejected)?
        .ordinal
        + 1;
    let next_id = call_id + 1; // One-statement block, no Call children.
    if (
        candidate.statement,
        candidate.call,
        candidate.callee,
        candidate.local_subject,
    ) != (statement_id, call_id, callee_id, 0)
        || (candidate.local_color, candidate.result_color) != (0, 1)
        || candidate.next.operation as usize != next_id
        || candidate.next.parent_operation != 0
        || candidate.next.producer_operation as usize != statement_id
        || !relationship_matches(plan, candidate.next)
    {
        return Err(rejected());
    }

    // The selected initial Drive frees its existing cell. Its replacement uses
    // it before lookup; the Commit and initializer enqueue each grow by 136.
    // Resumed Commit takes the two-field value under custody, then publishes
    // the same 48 record bytes into the existing frame slot (1152 -> 1200).
    let storage = [
        (
            Publication::FrameSlot,
            GeometryVector::FrameSlots,
            224,
            288,
            1,
            1,
            0,
        ),
        (Publication::Task, GeometryVector::Tasks, 288, 424, 1, 1, 0),
        (Publication::Task, GeometryVector::Tasks, 424, 560, 1, 2, 0),
        (
            Publication::FrameSlot,
            GeometryVector::PublicFields,
            1152,
            1200,
            1,
            1,
            0,
        ),
    ];
    if candidate.storage.len() != storage.len() {
        return Err(rejected());
    }
    for (index, (row, expected)) in candidate.storage.iter().zip(storage).enumerate() {
        let [component] = row.components.as_slice() else {
            return Err(rejected());
        };
        let (instance, prior_cells, cells, bytes_per_cell) = match index {
            0 => (1, 0, 1, 64),
            1 => (0, 1, 2, 136),
            2 => (0, 2, 3, 136),
            3 => (1, 0, 2, 24),
            _ => return Err(rejected()),
        };
        if (
            row.publication,
            component.vector,
            row.current_bytes,
            row.prospective_bytes,
            row.live_frames_before,
            row.live_tasks_before,
            row.live_values_before,
        ) != expected
            || row.operation != statement_id
            || row.cut_ordinal as usize != index
            || row.occurrence != 1
            || !row.succeeded
            || !row.retained
            || !component.grows
            || (
                component.instance,
                component.before.length,
                component.before.capacity,
            ) != (instance, prior_cells, prior_cells)
            || (
                component.after.length,
                component.after.capacity,
                component.unit_bytes,
            ) != (prior_cells, cells, bytes_per_cell)
        {
            return Err(rejected());
        }
    }

    let resume = |owner: usize, child: usize, reason| {
        (
            Operand::WorkId,
            pack32(Operand::ChildWorkId, Operand::Constant(child as u64)),
            pack32(Operand::Constant(owner as u64), Operand::Constant(reason)),
        )
    };
    let fuel = (
        Operand::Constant(1),
        Operand::CurrentFuel,
        Operand::AttemptedFuel,
    );
    let reserve_bytes = (
        Operand::Constant(4),
        Operand::CurrentStorage,
        Operand::AttemptedStorage,
    );
    let reached = |ordinal, arity| {
        (
            Operand::WorkId,
            pack_parent(Operand::ParentWorkId, ordinal, arity),
            pack32(Operand::ContinuationOperation, Operand::ProducerOperation),
        )
    };
    type Lanes = (Operand, Operand, Operand);
    let binding = [
        (Cut, Always, Some(CutKind::Fuel), fuel.clone()),
        (OpReached, Always, None, reached(NO_OPERAND, 0)),
        (
            Cut,
            Always,
            Some(CutKind::LogicalStorage),
            reserve_bytes.clone(),
        ),
        (
            Cut,
            OnGrowth,
            Some(CutKind::LogicalStorage),
            reserve_bytes.clone(),
        ),
        (
            Cut,
            OnGrowth,
            Some(CutKind::LogicalStorage),
            reserve_bytes.clone(),
        ),
        (OpSuspend, OnSuccess, None, resume(statement_id, call_id, 1)),
        (Cut, OnSuccess, Some(CutKind::LogicalStorage), reserve_bytes),
        (
            SlotWrite,
            OnSuccess,
            None,
            (
                Operand::Constant(1 << 16),
                pack_parent(Operand::NextSlotGeneration(0), 2, 1),
                pack32(Operand::Constant(0), Operand::Constant(STATE)),
            ),
        ),
        (
            SlotTransfer,
            OnMove,
            None,
            (
                Operand::Constant(1),
                pack32(Operand::SlotGeneration(1), Operand::SlotGeneration(0)),
                pack32(Operand::ActivationId, Operand::Constant(2)),
            ),
        ),
        (
            OpComplete,
            OnSuccess,
            None,
            (
                Operand::WorkId,
                pack32(
                    Operand::Constant(3),
                    Operand::Constant(u64::from(NO_OPERATION)),
                ),
                pack32(Operand::NextWorkId, Operand::Constant(next_id as u64)),
            ),
        ),
    ];
    let initializer = [
        (Cut, Always, Some(CutKind::Fuel), fuel),
        (OpReached, Always, None, reached(0, 1)),
        (
            Cut,
            Always,
            Some(CutKind::ExpressionDepth),
            (
                Operand::Constant(3),
                Operand::PriorExpressionDepth,
                Operand::ExpressionDepth,
            ),
        ),
        (OpSuspend, OnSuccess, None, resume(call_id, callee_id, 2)),
        (
            OpComplete,
            OnSuccess,
            None,
            (
                Operand::WorkId,
                pack32(Operand::Constant(1), Operand::Constant(1)),
                pack32(
                    Operand::ParentWorkId,
                    Operand::Constant(statement_id as u64),
                ),
            ),
        ),
    ];
    let verify_steps =
        |steps: &[TemplateStep],
         expected: &[(EventKind, EventCondition, Option<CutKind>, Lanes)]| {
            for (index, (step, (kind, condition, cut_kind, lanes))) in
                steps.iter().zip(expected).enumerate()
            {
                let next = if index + 1 == expected.len() {
                    ExitTarget::Return
                } else {
                    ExitTarget::Continue(index + 1)
                };
                let denied = match index {
                    0 => ExitTarget::Continue(1), // Failed fuel still records reach.
                    1 => ExitTarget::LimitUnwind,
                    _ if *kind == Cut => ExitTarget::LimitUnwind,
                    _ => next,
                };
                let (subject, p0, p1) = lanes;
                if (&step.kind, &step.condition, &step.cut) != (kind, condition, cut_kind)
                    || (&step.subject, &step.payload0, &step.payload1) != (subject, p0, p1)
                    || step.activation != Operand::ActivationId
                    || step.success_target != next
                    || step.failure_target != denied
                    || step.mask_before != 0
                    || step.mask_after != 0
                    || step.growth_component != (*condition == OnGrowth).then_some(0)
                    || step.detail != 0
                {
                    return Err(rejected());
                }
                let (child, suspension) = match (steps.len(), index) {
                    (10, 5) => (Some(call_id), Some(SuspensionReason::Child)),
                    (5, 3) => (Some(callee_id), Some(SuspensionReason::Call)),
                    _ => (None, None),
                };
                let (source, dest, transfer, action) = match (steps.len(), index) {
                    (10, 7) => (None, Some(0), None, Some(SlotAction::Reserve)),
                    (10, 8) => (Some(1), Some(0), Some(Transfer::Move), None),
                    _ => (None, None, None, None),
                };
                let complete = match (steps.len(), index) {
                    (10, 9) => Some(Completion {
                        disposition: CompletionDisposition::NoValue,
                        result_slot: None,
                        target: CompletionTarget::Fresh {
                            relationship: candidate.next,
                        },
                    }),
                    (5, 4) => Some(Completion {
                        disposition: CompletionDisposition::Value,
                        result_slot: Some(1),
                        target: CompletionTarget::ResumeParent {
                            parent_operation: statement_id as u32,
                        },
                    }),
                    _ => None,
                };
                if (step.child, step.suspension_reason) != (child, suspension)
                    || (
                        step.source_slot,
                        step.destination_slot,
                        step.transfer,
                        step.slot_action,
                    ) != (source, dest, transfer, action)
                    || step.completion != complete
                {
                    return Err(rejected());
                }
            }
            Ok(())
        };
    verify_steps(&candidate.binding, &binding)?;
    verify_steps(&candidate.initializer, &initializer)
}

pub(in crate::execution::native) fn check(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<(), ExecutionError> {
    validate(plan, retained, &propose(plan)?)
}

#[test]
fn compute_slice_initial_let_rejects_callee_generation_cut_and_completion_substitution() {
    use super::super::{admit, fixture::Fixture, plan};

    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let original = admit::admit(&fixture, root).unwrap();
    let plan = plan::lower(&fixture, &original).unwrap();
    check(&plan, &original).unwrap();
    let controls: [fn(&mut Proposal); 7] = [
        |rows| rows.initializer[3].child = Some(35),
        |rows| rows.binding[7].payload0 = pack_parent(Operand::SlotGeneration(0), 2, 1),
        |rows| {
            rows.binding[8].payload0 =
                pack32(Operand::SlotGeneration(0), Operand::SlotGeneration(1))
        },
        |rows| rows.storage[3].operation = 2,
        |rows| rows.storage[2].components[0].instance = 1,
        |rows| rows.binding[6].failure_target = ExitTarget::Continue(7),
        |rows| rows.initializer[4].completion = None,
    ];
    for mutate in controls {
        let mut rows = propose(&plan).unwrap();
        mutate(&mut rows);
        assert_eq!(validate(&plan, &original, &rows).unwrap_err(), rejected());
    }
    assert!(plan.operations[1].facts.is_none());
}
