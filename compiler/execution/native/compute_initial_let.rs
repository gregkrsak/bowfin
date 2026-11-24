//! Source-bound normal and first-failure templates for compute's first Let and
//! seed Call. These fragments do not certify invocation or carrier custody.

use super::{
    contained_relationship, finish_template, operand_relationship, pack32, relationship_matches,
    template_base, ActivationSource, Completion, CompletionDisposition, CompletionTarget, CutKind,
    EventCondition, EventKind, EventOperand, ExitTarget, GenerationRule, GeometryCut,
    GeometryVector, LifetimeExit, LifetimeExitKind, LifetimePath, LimitSuffix, NativePlanV1,
    OperationFacts, PlanRole, Publication, ReachRelationship, Responsibility, SlotAction, SlotRole,
    SlotSite, SlotValueKind, SuspensionReason, TemplateStep, Transfer, NO_OPERAND, NO_OPERATION,
};
use crate::{
    execution::{contract::Contract, ExecutionError},
    hir::{ExprKind, ExprType, FunctionId, LocalId, RecordId},
    mir::{Statement, Terminator},
};

use EventCondition::{Always, OnFailure, OnGrowth, OnMove, OnSuccess};
use EventKind::{
    ActivationLeave, Cut, LimitStop, OpComplete, OpReached, OpSuspend, SlotTransfer, SlotWrite,
    Terminal,
};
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
    failures: Vec<LimitSuffix>,
    call_result: SlotSite,
}

fn rejected() -> ExecutionError {
    ExecutionError::integrity("N1 compute initial Let and seed Call templates")
}

fn failed() -> ExecutionError {
    ExecutionError::integrity("N1 compute initial Let and seed Call failure suffixes")
}

fn slot_lifetime() -> ExecutionError {
    ExecutionError::integrity("N1 compute seed CallResult lifetime")
}

fn local_lifetime() -> ExecutionError {
    ExecutionError::integrity("N1 compute initial state LOCAL lifetime")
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

fn first_failures(
    binding: (usize, ReachRelationship, &[TemplateStep]),
    initializer: (usize, ReachRelationship, &[TemplateStep]),
) -> Result<Vec<LimitSuffix>, ExecutionError> {
    let mut suffixes = Vec::new();
    suffixes.try_reserve_exact(7).map_err(|_| failed())?;
    for (operation, incoming, template) in [binding, initializer] {
        let mut ordinal = Some(0u16);
        for (index, step) in template.iter().enumerate() {
            let Some(kind) = step.cut else {
                continue;
            };
            let primary = match kind {
                CutKind::Fuel => 4,
                CutKind::ExpressionDepth => 6,
                CutKind::LogicalStorage => 7,
                CutKind::CallDepth => return Err(failed()),
            };
            let mut stop = template_base(
                LimitStop,
                OnFailure,
                step.subject.clone(),
                step.payload0.clone(),
                step.payload1.clone(),
            );
            stop.cut = Some(kind);
            let mut leave = template_base(
                ActivationLeave,
                OnFailure,
                Operand::ActivationId,
                pack32(
                    Operand::Constant(operation as u64),
                    Operand::Constant(u64::from(incoming.parent_operation)),
                ),
                pack32(
                    Operand::Constant(u64::from(NO_OPERATION)),
                    Operand::Constant(3),
                ),
            );
            leave.activation = Operand::Constant(0);
            let terminal = template_base(
                Terminal,
                OnFailure,
                Operand::Constant(u64::from(primary)),
                Operand::CurrentFuel,
                Operand::StorageHighWater,
            );
            let storage_ordinal = if kind == CutKind::LogicalStorage {
                let selected = ordinal;
                ordinal = if step.condition == OnGrowth {
                    None
                } else {
                    ordinal.and_then(|before| before.checked_add(1))
                };
                selected
            } else {
                None
            };
            let mut steps = vec![stop, leave, terminal];
            for (i, row) in steps.iter_mut().enumerate() {
                row.success_target = if i == 2 {
                    ExitTarget::LimitUnwind
                } else {
                    ExitTarget::Continue(i + 1)
                };
                row.failure_target = ExitTarget::LimitUnwind;
            }
            suffixes.push(LimitSuffix {
                operation,
                cut: kind,
                cut_template_index: index,
                storage_ordinal,
                primary,
                steps,
            });
        }
    }
    Ok(suffixes)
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
    let binding_parent =
        contained_relationship(plan, shape.root_entry, shape.root_entry, statement, None)?;
    let call_parent = operand_relationship(plan, statement, 0)?;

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
        reach(binding_parent),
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
        reach(call_parent),
        cut(CutKind::ExpressionDepth, Always),
        suspend(call, callee, SuspensionReason::Call),
        call_done,
    ];
    finish_template(&mut binding);
    finish_template(&mut initializer);
    let failures = first_failures(
        (statement, binding_parent, &binding),
        (call, call_parent, &initializer),
    )?;
    let call_result = SlotSite {
        operation: call,
        role: SlotRole::CallResult,
        subject: u32::try_from(call).map_err(|_| rejected())?,
        owner_function: plan.root,
        value_kind: SlotValueKind::State,
        nominal_type: STATE as u32,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: result_color,
        exits: vec![
            LifetimeExit {
                path: LifetimePath::Normal,
                operation: statement,
                kind: LifetimeExitKind::Transferred,
            },
            // FA10's conditional denied binding cut retains the available
            // initializer source. It creates no LOCAL generation or vacancy.
            LifetimeExit {
                path: LifetimePath::ConfiguredLimit,
                operation: statement,
                kind: LifetimeExitKind::RetainedAtTerminal,
            },
        ],
    };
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
        failures,
        call_result,
    })
}

fn validate_failures(
    suffixes: &[LimitSuffix],
    entry: usize,
    statement: usize,
    call: usize,
) -> Result<(), ExecutionError> {
    use CutKind::{ExpressionDepth, Fuel, LogicalStorage};
    // Let is contained by root Entry. The initializer Call is contained by
    // Let and has not entered its callee at either of its own failed cuts.
    // At resumed Let publication the seed activation has already returned,
    // so that conditional failure also has just one live root activation.
    let expected = [
        (statement, entry, 0, Fuel, None),
        (statement, entry, 2, LogicalStorage, Some(0)),
        (statement, entry, 3, LogicalStorage, Some(1)),
        (statement, entry, 4, LogicalStorage, None),
        (statement, entry, 6, LogicalStorage, None),
        (call, statement, 0, Fuel, None),
        (call, statement, 2, ExpressionDepth, None),
    ];
    if suffixes.len() != expected.len() {
        return Err(failed());
    }
    let pack_equals = |lane: &Operand, low: u64, high: u64| {
        matches!(lane, Operand::Pack32(a, b)
            if **a == Operand::Constant(low) && **b == Operand::Constant(high))
    };
    for (suffix, (operation, parent, index, cut, storage_ordinal)) in suffixes.iter().zip(expected)
    {
        let (cut_tag, primary, current, prospective) = match cut {
            Fuel => (1, 4, Operand::CurrentFuel, Operand::AttemptedFuel),
            ExpressionDepth => (
                3,
                6,
                Operand::PriorExpressionDepth,
                Operand::ExpressionDepth,
            ),
            LogicalStorage => (4, 7, Operand::CurrentStorage, Operand::AttemptedStorage),
            CutKind::CallDepth => return Err(failed()),
        };
        if (
            suffix.operation,
            suffix.cut_template_index,
            suffix.cut,
            suffix.storage_ordinal,
            suffix.primary,
        ) != (operation, index, cut, storage_ordinal, primary)
        {
            return Err(failed());
        }
        let [stop, leave, terminal] = suffix.steps.as_slice() else {
            return Err(failed());
        };
        if stop.kind != LimitStop
            || stop.cut != Some(cut)
            || stop.subject != Operand::Constant(cut_tag)
            || stop.activation != Operand::ActivationId
            || stop.payload0 != current
            || stop.payload1 != prospective
            || leave.kind != ActivationLeave
            || leave.cut.is_some()
            || leave.subject != Operand::ActivationId
            || leave.activation != Operand::Constant(0)
            || !pack_equals(&leave.payload0, operation as u64, parent as u64)
            || !pack_equals(&leave.payload1, u64::from(NO_OPERATION), 3)
            || terminal.kind != Terminal
            || terminal.cut.is_some()
            || terminal.subject != Operand::Constant(u64::from(primary))
            || terminal.activation != Operand::ActivationId
            || terminal.payload0 != Operand::CurrentFuel
            || terminal.payload1 != Operand::StorageHighWater
        {
            return Err(failed());
        }
        for (row, successor) in suffix.steps.iter().zip([
            ExitTarget::Continue(1),
            ExitTarget::Continue(2),
            ExitTarget::LimitUnwind,
        ]) {
            if row.condition != OnFailure
                || row.success_target != successor
                || row.failure_target != ExitTarget::LimitUnwind
                || row.child.is_some()
                || row.suspension_reason.is_some()
                || row.completion.is_some()
                || row.source_slot.is_some()
                || row.destination_slot.is_some()
                || row.transfer.is_some()
                || row.slot_action.is_some()
                || row.mask_before != 0
                || row.mask_after != 0
                || row.growth_component.is_some()
                || row.detail != 0
            {
                return Err(failed());
            }
        }
    }
    Ok(())
}

fn validate_call_result(
    site: &SlotSite,
    root: FunctionId,
    statement: usize,
    call: usize,
) -> Result<(), ExecutionError> {
    // The result site belongs to the caller's expression even though the
    // nonroot Return is the unique writer that materializes its generation.
    if site.operation != call
        || usize::try_from(site.subject).ok() != Some(call)
        || site.role != SlotRole::CallResult
        || site.owner_function != root
        || site.value_kind != SlotValueKind::State
        || site.nominal_type != STATE as u32
        || site.activation != ActivationSource::Current
        || site.generation != GenerationRule::FirstForSemanticIdentity
        || site.color != 1
        || site.exits.as_slice()
            != [
                LifetimeExit {
                    path: LifetimePath::Normal,
                    operation: statement,
                    kind: LifetimeExitKind::Transferred,
                },
                LifetimeExit {
                    path: LifetimePath::ConfiguredLimit,
                    operation: statement,
                    kind: LifetimeExitKind::RetainedAtTerminal,
                },
            ]
    {
        return Err(slot_lifetime());
    }
    Ok(())
}

fn validate(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    candidate: &Proposal,
) -> Result<(), ExecutionError> {
    validate_rows(
        plan,
        retained,
        candidate,
        &candidate.binding,
        &candidate.initializer,
    )
}

fn template_length() -> ExecutionError {
    ExecutionError::integrity("N1 compute initial Let and seed Call template length")
}

fn validate_rows(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    candidate: &Proposal,
    binding_rows: &[TemplateStep],
    initializer_rows: &[TemplateStep],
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
    let entry_id = retained
        .functions()
        .iter()
        .position(|function| *function == root)
        .ok_or_else(rejected)?;
    if (
        candidate.statement,
        candidate.call,
        candidate.callee,
        candidate.local_subject,
    ) != (statement_id, call_id, callee_id, 0)
        || (candidate.local_color, candidate.result_color) != (0, 1)
        || candidate.next.operation as usize != next_id
        || candidate.next.parent_operation as usize != entry_id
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
            if steps.len() != expected.len() {
                return Err(template_length());
            }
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
    verify_steps(binding_rows, &binding)?;
    verify_steps(initializer_rows, &initializer)?;
    validate_failures(&candidate.failures, entry_id, statement_id, call_id)?;
    validate_call_result(&candidate.call_result, root, statement_id, call_id)
}

pub(in crate::execution::native) fn check(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<(), ExecutionError> {
    validate(plan, retained, &propose(plan)?)
}

fn validate_local_exits(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    initial_call: usize,
    exits: &[LifetimeExit],
) -> Result<(), ExecutionError> {
    use crate::execution::contract::Role;
    let root = retained.entry();
    let function = retained.executable.function(root)?;
    let mut returned = function.blocks().filter_map(|(block, body)| {
        let Terminator::Return { value } = body.terminator() else {
            return None;
        };
        Some((block, body.statements().len(), value))
    });
    let (block, statement, value) = returned.next().ok_or_else(local_lifetime)?;
    if returned.next().is_some()
        || value.ty != ExprType::Record(RecordId(0))
        || !matches!(value.kind, ExprKind::Local(LocalId(0)))
    {
        return Err(local_lifetime());
    }
    let mut operands = retained.sites().iter().filter(|site| {
        site.function == root
            && site.block == block
            && site.statement == statement
            && site.role == Role::Expression
            && site.origin == value.span
    });
    let moved = operands.next().ok_or_else(local_lifetime)?.ordinal + 1;
    if operands.next().is_some()
        || exits.first()
            != Some(&LifetimeExit {
                path: LifetimePath::Normal,
                operation: moved,
                kind: LifetimeExitKind::Transferred,
            })
    {
        return Err(local_lifetime());
    }

    // For the original fixture, all reached charges after Commit and up to
    // and including the actual Return operand can be the first failed fuel
    // cut while state is available. Later fixed storage failures are owned
    // by operations already in this set. Limits below the seed's successful
    // call/expression depths stop before the LOCAL exists. This validates
    // the stored owner set against original static identity; the caller must
    // separately derive the reachable failure and Move custody proof.
    let mut configured = exits[1..].iter();
    for (operation, op) in plan.operations.iter().enumerate() {
        if (op.function == root && operation > initial_call) || op.function == FunctionId(1) {
            if configured.next()
                != Some(&LifetimeExit {
                    path: LifetimePath::ConfiguredLimit,
                    operation,
                    kind: LifetimeExitKind::RetainedAtTerminal,
                })
            {
                return Err(local_lifetime());
            }
        }
    }
    if configured.next().is_some() || exits.len() != 33 {
        return Err(local_lifetime());
    }
    Ok(())
}

/// Install operation-local facts once the caller has proved the required seed
/// operations, the held-row transition and the reachable LOCAL exits.
///
/// This validates the proposed local metadata against retained source. It
/// grants no authority to the remaining scope of the full compute plan.
pub(in crate::execution::native) fn install(
    plan: &mut NativePlanV1<'_>,
    retained: &Contract<'_>,
    local_exits: Vec<LifetimeExit>,
) -> Result<(), ExecutionError> {
    let proposal = propose(plan)?;
    validate(plan, retained, &proposal)?;
    validate_local_exits(plan, retained, proposal.call, &local_exits)?;
    let entry = plan
        .operations
        .iter()
        .position(|operation| operation.role == PlanRole::Entry && operation.function == plan.root)
        .ok_or_else(rejected)?;
    if plan.operations[proposal.statement].facts.is_some()
        || plan.operations[proposal.call].facts.is_some()
        || plan.limit_suffixes.iter().any(|suffix| {
            suffix.operation == proposal.statement || suffix.operation == proposal.call
        })
    {
        return Err(rejected());
    }
    let local = SlotSite {
        operation: proposal.statement,
        role: SlotRole::Local,
        subject: proposal.local_subject,
        owner_function: plan.root,
        value_kind: SlotValueKind::State,
        nominal_type: STATE as u32,
        activation: ActivationSource::Current,
        // A row with a different terminal semantic identity can be reused:
        // the builder's row history is independent of this LOCAL's first
        // semantic generation.
        generation: GenerationRule::FirstForSemanticIdentity,
        color: proposal.local_color,
        exits: local_exits,
    };
    let binding = OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(entry),
        slots: vec![local],
        template: Vec::from(proposal.binding),
        responsibility: Responsibility::Generated,
    };
    let call = OperationFacts {
        fuel_charge: 1,
        structural_depth: 1,
        continuation: Some(proposal.statement),
        slots: vec![proposal.call_result],
        template: Vec::from(proposal.initializer),
        responsibility: Responsibility::Generated,
    };
    plan.limit_suffixes
        .try_reserve_exact(proposal.failures.len())
        .map_err(|_| failed())?;
    plan.operations[proposal.statement].facts = Some(binding);
    plan.operations[proposal.call].facts = Some(call);
    plan.limit_suffixes.extend(proposal.failures);
    plan.limit_suffixes
        .sort_unstable_by_key(|suffix| (suffix.operation, suffix.cut_template_index));
    Ok(())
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

#[test]
fn compute_loop_ls_m01_requires_exact_let_and_call_template_lengths() {
    use super::super::{admit, fixture::Fixture, plan};

    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let retained = admit::admit(&fixture, root).unwrap();
    let plan = plan::lower(&fixture, &retained).unwrap();
    let original = propose(&plan).unwrap();
    validate(&plan, &retained, &original).unwrap();
    let [binding, initializer] = [&original.binding[..], &original.initializer[..]];
    let check = |left, right| validate_rows(&plan, &retained, &original, left, right);
    assert_eq!(check(&binding[..9], initializer), Err(template_length()));
    assert_eq!(check(binding, &initializer[..4]), Err(template_length()));

    let mut appended_binding = binding.to_vec();
    appended_binding.push(binding.last().unwrap().clone());
    assert_eq!(
        check(&appended_binding, initializer),
        Err(template_length())
    );
    let mut appended_initializer = initializer.to_vec();
    appended_initializer.push(initializer.last().unwrap().clone());
    assert_eq!(
        check(binding, &appended_initializer),
        Err(template_length())
    );
}

#[test]
fn compute_seed_custody_let_and_call_failure_suffixes_reject_bad_terminal_and_lifetime() {
    use super::super::{admit, fixture::Fixture, plan};

    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let original = admit::admit(&fixture, root).unwrap();
    let plan = plan::lower(&fixture, &original).unwrap();
    let complete = propose(&plan).unwrap();
    validate(&plan, &original, &complete).unwrap();
    assert_eq!(complete.failures.len(), 7);

    let controls: [fn(&mut Proposal); 7] = [
        // Same terminal rows, wrong owner.
        |proposal| proposal.failures[4].operation = 2,
        // A prior growth cut must not be confused with the resumed cut.
        |proposal| proposal.failures[4].cut_template_index = 4,
        // This is a root-only unwind: seed already left before Let resumes.
        |proposal| proposal.failures[4].steps[1].subject = Operand::ParentActivationId,
        |proposal| {
            proposal.failures[4].steps[1].payload0 =
                pack32(Operand::Constant(1), Operand::Constant(2));
        },
        |proposal| {
            proposal.failures[4].steps[2].kind = OpComplete;
        },
        |proposal| {
            let rows = &mut proposal.failures[6].steps;
            rows.swap(1, 2);
        },
        |proposal| {
            proposal.failures.pop();
        },
    ];
    for mutate in controls {
        let mut proposal = propose(&plan).unwrap();
        mutate(&mut proposal);
        assert_eq!(validate(&plan, &original, &proposal).unwrap_err(), failed());
    }

    let mut proposal = propose(&plan).unwrap();
    proposal.call_result.exits[1].kind = LifetimeExitKind::Vacant;
    assert_eq!(
        validate(&plan, &original, &proposal).unwrap_err(),
        slot_lifetime()
    );
    let mut proposal = propose(&plan).unwrap();
    proposal.call_result.generation = GenerationRule::NextForSemanticIdentity;
    assert_eq!(
        validate(&plan, &original, &proposal).unwrap_err(),
        slot_lifetime()
    );
}

#[test]
fn compute_seed_custody_initializer_installation_rejects_inexact_local_ends_atomically() {
    use super::super::{admit, fixture::Fixture, plan};

    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let original = admit::admit(&fixture, root).unwrap();
    let mut plan = plan::lower(&fixture, &original).unwrap();
    let exits = || {
        let moved = LifetimeExit {
            path: LifetimePath::Normal,
            operation: 16,
            kind: LifetimeExitKind::Transferred,
        };
        std::iter::once(moved)
            .chain((3..30).chain(35..40).map(|operation| LifetimeExit {
                path: LifetimePath::ConfiguredLimit,
                operation,
                kind: LifetimeExitKind::RetainedAtTerminal,
            }))
            .collect::<Vec<_>>()
    };
    validate_local_exits(&plan, &original, 2, &exits()).unwrap();
    let controls: [fn(&mut Vec<LifetimeExit>); 4] = [
        |proposal| proposal[0].operation = 15, // Move is the operand, not Return.
        |proposal| proposal[1].operation = 30, // Never live during seed Entry.
        |proposal| proposal[1].kind = LifetimeExitKind::Vacant,
        |proposal| {
            proposal.pop();
        },
    ];
    for mutate in controls {
        let mut proposed = exits();
        mutate(&mut proposed);
        assert_eq!(
            install(&mut plan, &original, proposed).unwrap_err(),
            local_lifetime()
        );
        assert!(plan.operations[1].facts.is_none());
        assert!(plan.operations[2].facts.is_none());
        assert!(plan.limit_suffixes.is_empty());
    }
}
