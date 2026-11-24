//! Pre-emission source proof for the recurring next Let, step Call and its
//! first operand. The two Let templates have distinct occurrence predicates.

use super::{
    contained_relationship, finish_template, operand_relationship, pack32, relationship_matches,
    template_base, ActivationSource, Completion, CompletionDisposition, CompletionTarget, CutKind,
    EventCondition, EventKind, EventOperand as Operand, ExitTarget, GenerationRule, GeometryVector,
    LifetimeExit, LifetimeExitKind, LifetimePath, LimitSuffix, NativePlanV1, OperationFacts,
    PlanRole, Publication, ReachRelationship, Responsibility, SlotAction, SlotRole, SlotSite,
    SlotValueKind, SuspensionReason, TemplateStep, Transfer, NO_OPERATION,
};
use crate::{
    execution::{contract::Contract, ExecutionError},
    hir::{ExprKind, ExprType, FieldId, FunctionId, LocalId, Place, RangeTypeId, RecordId},
    mir::{Statement, Terminator},
};

use CutKind::{ExpressionDepth, Fuel, LogicalStorage};
use EventCondition::{Always, OnCopy, OnFailure, OnSuccess};
use EventKind::{
    ActivationLeave, Cut, LimitStop, OpComplete, OpReached, OpSuspend, SlotTransfer, SlotWrite,
    Terminal,
};

pub(in crate::execution::native) struct NextOperations {
    pub(in crate::execution::native) first: OperationFacts,
    pub(in crate::execution::native) reused: OperationFacts,
    pub(in crate::execution::native) common: [(usize, OperationFacts); 2],
    pub(in crate::execution::native) first_limits: Vec<LimitSuffix>,
    pub(in crate::execution::native) reused_limits: Vec<LimitSuffix>,
    pub(in crate::execution::native) common_limits: Vec<LimitSuffix>,
}

struct Source {
    binding: usize,
    call: usize,
    argument: usize,
    callee: usize,
    root_return: usize,
    binding_reach: ReachRelationship,
    call_reach: ReachRelationship,
    arg_reach: ReachRelationship,
    successor: ReachRelationship,
}

#[derive(Clone, Copy)]
struct Colors {
    state: u16,
    local: u16,
    result: u16,
    argument: u16,
}

const NEXT_SUBJECT: u32 = 1;
const WORD: u32 = 0;

fn rejected() -> ExecutionError {
    ExecutionError::integrity("N1 compute recurrent next Let, step Call and field argument")
}

fn source(plan: &NativePlanV1<'_>, retained: &Contract<'_>) -> Result<Source, ExecutionError> {
    use super::super::{compute_plan, validate};
    validate::structural_approval(plan, retained, FunctionId(2))?;
    validate::relationships(plan)?;
    validate::edges(plan)?;
    let shape = compute_plan::structure(plan).map_err(|_| rejected())?;
    let original = retained.executable.function(plan.root)?;
    let Terminator::Goto { target: header } = original.block(original.entry()).terminator() else {
        return Err(rejected());
    };
    let header_block = original.block(*header);
    let Terminator::Branch {
        then_target: body, ..
    } = header_block.terminator()
    else {
        return Err(rejected());
    };
    let body_block = original.block(*body);
    let [Statement::Let {
        local: LocalId(1),
        initializer,
        ..
    }] = body_block.statements()
    else {
        return Err(rejected());
    };
    let ExprKind::Call {
        function: FunctionId(1),
        arguments,
    } = &initializer.kind
    else {
        return Err(rejected());
    };
    let [argument] = arguments.as_slice() else {
        return Err(rejected());
    };
    if initializer.ty != ExprType::Range(RangeTypeId(0))
        || argument.ty != initializer.ty
        || !matches!(
            argument.kind,
            ExprKind::CopyFieldRead {
                owner: Place::Local(LocalId(0)),
                record: RecordId(0),
                field: FieldId(0),
            }
        )
        || !matches!(body_block.terminator(), Terminator::Branch { .. })
    {
        return Err(rejected());
    }

    let binding = shape.next_let;
    let call = shape.step_call;
    let callee = shape.step_entry;
    let [arg] = plan.operations[call].children.as_slice() else {
        return Err(rejected());
    };
    let arg = *arg;
    let header_index = shape.branches[0];
    let following_index = shape.branches[1];
    if plan.operations[binding].block != *body
        || plan.operations[binding].statement != 0
        || plan.operations[call].expression.as_ref() != Some(initializer)
        || plan.operations[arg].expression.as_ref() != Some(argument)
        || !plan.operations[arg].children.is_empty()
        || plan.operations[header_index].block != *header
        || plan.operations[following_index].block != *body
        || plan.operations[following_index].statement != 1
        || plan.operations[following_index].role != PlanRole::Terminator
    {
        return Err(rejected());
    }
    let binding_reach =
        contained_relationship(plan, shape.root_entry, header_index, binding, Some(*body))?;
    let call_reach = operand_relationship(plan, binding, 0)?;
    let arg_reach = operand_relationship(plan, call, 0)?;
    let successor = contained_relationship(plan, shape.root_entry, binding, following_index, None)?;
    let callee_reach = contained_relationship(plan, call, call, callee, None)?;
    if usize::try_from(call_reach.operation).ok() != Some(call)
        || usize::try_from(arg_reach.operation).ok() != Some(arg)
        || [call_reach, arg_reach]
            .iter()
            .any(|row| row.operand_ordinal != 0 || row.parent_operand_arity != 1)
        || ![
            binding_reach,
            call_reach,
            arg_reach,
            successor,
            callee_reach,
        ]
        .into_iter()
        .all(|row| relationship_matches(plan, row))
    {
        return Err(rejected());
    }
    Ok(Source {
        binding,
        call,
        argument: arg,
        callee,
        root_return: shape.root_return,
        binding_reach,
        call_reach,
        arg_reach,
        successor,
    })
}

fn pack3(first: Operand, second: u16, third: u16) -> Operand {
    Operand::Pack32_16_16(
        Box::new(first),
        Box::new(Operand::Constant(u64::from(second))),
        Box::new(Operand::Constant(u64::from(third))),
    )
}

fn constant(value: usize) -> Operand {
    Operand::Constant(value as u64)
}

fn cut_data(kind: CutKind) -> (u64, u32, Operand, Operand) {
    match kind {
        Fuel => (1, 4, Operand::CurrentFuel, Operand::AttemptedFuel),
        ExpressionDepth => (
            3,
            6,
            Operand::PriorExpressionDepth,
            Operand::ExpressionDepth,
        ),
        LogicalStorage => (4, 7, Operand::CurrentStorage, Operand::AttemptedStorage),
        CutKind::CallDepth => (2, 5, Operand::PriorCallDepth, Operand::CallDepth),
    }
}

fn cut(kind: CutKind, condition: EventCondition) -> TemplateStep {
    let (tag, _, before, after) = cut_data(kind);
    let mut row = template_base(Cut, condition, Operand::Constant(tag), before, after);
    row.cut = Some(kind);
    row
}

fn reached(incoming: ReachRelationship) -> TemplateStep {
    template_base(
        OpReached,
        Always,
        Operand::WorkId,
        pack3(
            Operand::ParentWorkId,
            incoming.operand_ordinal,
            incoming.parent_operand_arity,
        ),
        pack32(Operand::ContinuationOperation, Operand::ProducerOperation),
    )
}

fn suspend(owner: usize, child: usize, reason: SuspensionReason) -> TemplateStep {
    let tag = match reason {
        SuspensionReason::Child => 1,
        SuspensionReason::Call => 2,
        SuspensionReason::Control => 3,
    };
    let mut row = template_base(
        OpSuspend,
        OnSuccess,
        Operand::WorkId,
        pack32(Operand::ChildWorkId, constant(child)),
        pack32(constant(owner), constant(tag)),
    );
    row.child = Some(child);
    row.suspension_reason = Some(reason);
    row
}

fn write(
    slot: u16,
    tag: u64,
    condition: EventCondition,
    action: SlotAction,
    payload0: Operand,
    payload1: Operand,
) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        condition,
        Operand::Constant(u64::from(slot) | (tag << 16)),
        payload0,
        payload1,
    );
    row.slot_action = Some(action);
    match action {
        SlotAction::Vacate => row.source_slot = Some(slot),
        _ => row.destination_slot = Some(slot),
    }
    row
}

fn reserve(slot: u16, role: u16, subject: u32) -> TemplateStep {
    write(
        slot,
        1,
        OnSuccess,
        SlotAction::Reserve,
        pack3(Operand::NextSlotGeneration(slot), role, 1),
        pack32(
            Operand::Constant(u64::from(subject)),
            Operand::Constant(u64::from(WORD)),
        ),
    )
}

fn vacate(slot: u16, condition: EventCondition) -> TemplateStep {
    write(
        slot,
        4,
        condition,
        SlotAction::Vacate,
        Operand::Constant(0),
        Operand::Constant(0),
    )
}

fn copy_result(source: u16, destination: u16) -> TemplateStep {
    let mut row = template_base(
        SlotTransfer,
        OnCopy,
        Operand::Constant(u64::from(source) | (u64::from(destination) << 16)),
        pack32(
            Operand::SlotGeneration(source),
            Operand::SlotGeneration(destination),
        ),
        pack32(Operand::ActivationId, Operand::Constant(1)),
    );
    row.source_slot = Some(source);
    row.destination_slot = Some(destination);
    row.transfer = Some(Transfer::Copy);
    row
}

fn complete(result: Option<u16>, target: CompletionTarget) -> TemplateStep {
    let (disposition, tag, color) = match result {
        Some(color) => (CompletionDisposition::Value, 1, u64::from(color)),
        None => (CompletionDisposition::NoValue, 3, u64::from(NO_OPERATION)),
    };
    let (work, operation) = match target {
        CompletionTarget::ResumeParent { parent_operation } => {
            (Operand::ParentWorkId, parent_operation)
        }
        CompletionTarget::Fresh { relationship } => (Operand::NextWorkId, relationship.operation),
        CompletionTarget::NoSuccessor => (Operand::Constant(u64::from(NO_OPERATION)), NO_OPERATION),
    };
    let mut row = template_base(
        OpComplete,
        OnSuccess,
        Operand::WorkId,
        pack32(Operand::Constant(tag), Operand::Constant(color)),
        pack32(work, Operand::Constant(u64::from(operation))),
    );
    row.completion = Some(Completion {
        disposition,
        result_slot: result,
        target,
    });
    row
}

fn exit(path: LifetimePath, operation: usize, kind: LifetimeExitKind) -> LifetimeExit {
    LifetimeExit {
        path,
        operation,
        kind,
    }
}

fn site(
    operation: usize,
    role: SlotRole,
    subject: u32,
    color: u16,
    generation: GenerationRule,
    exits: Vec<LifetimeExit>,
) -> SlotSite {
    SlotSite {
        operation,
        role,
        subject,
        owner_function: FunctionId(2),
        value_kind: SlotValueKind::Range,
        nominal_type: WORD,
        activation: ActivationSource::Current,
        generation,
        color,
        exits,
    }
}

fn facts(
    depth: u8,
    continuation: usize,
    site: SlotSite,
    mut template: Vec<TemplateStep>,
) -> OperationFacts {
    finish_template(&mut template);
    OperationFacts {
        fuel_charge: 1,
        structural_depth: depth,
        continuation: Some(continuation),
        slots: vec![site],
        template,
        responsibility: Responsibility::Generated,
    }
}

fn binding(s: &Source, colors: Colors, reused: bool) -> OperationFacts {
    let mut rows = vec![
        cut(Fuel, Always),
        reached(s.binding_reach),
        cut(LogicalStorage, Always),
    ];
    if reused {
        rows.push(vacate(colors.local, OnSuccess));
    }
    rows.extend([
        suspend(s.binding, s.call, SuspensionReason::Child),
        cut(LogicalStorage, OnSuccess),
        reserve(colors.local, 2, NEXT_SUBJECT),
        copy_result(colors.result, colors.local),
        vacate(colors.result, OnCopy),
        complete(
            None,
            CompletionTarget::Fresh {
                relationship: s.successor,
            },
        ),
    ]);
    // The old value crosses the next header and its true-edge selected Let.
    // It retires either at the next successful lookup or at root Return.
    let mut exits = vec![
        exit(LifetimePath::Normal, s.binding, LifetimeExitKind::Vacant),
        exit(
            LifetimePath::Normal,
            s.root_return,
            LifetimeExitKind::Vacant,
        ),
    ];
    exits.extend((4..=8).chain(11..=29).map(|operation| {
        exit(
            LifetimePath::ConfiguredLimit,
            operation,
            LifetimeExitKind::RetainedAtTerminal,
        )
    }));
    let generation = if reused {
        GenerationRule::NextForSemanticIdentity
    } else {
        GenerationRule::FirstForSemanticIdentity
    };
    facts(
        0,
        s.binding_reach.parent_operation as usize,
        site(
            s.binding,
            SlotRole::Local,
            NEXT_SUBJECT,
            colors.local,
            generation,
            exits,
        ),
        rows,
    )
}

fn initializer(s: &Source, colors: Colors) -> OperationFacts {
    let rows = vec![
        cut(Fuel, Always),
        reached(s.call_reach),
        cut(ExpressionDepth, Always),
        suspend(s.call, s.argument, SuspensionReason::Child),
        suspend(s.call, s.callee, SuspensionReason::Call),
        complete(
            Some(colors.result),
            CompletionTarget::ResumeParent {
                parent_operation: s.binding as u32,
            },
        ),
    ];
    facts(
        1,
        s.binding,
        site(
            s.call,
            SlotRole::CallResult,
            s.call as u32,
            colors.result,
            GenerationRule::NextForSemanticIdentity,
            vec![
                exit(LifetimePath::Normal, s.binding, LifetimeExitKind::Vacant),
                exit(
                    LifetimePath::ConfiguredLimit,
                    s.binding,
                    LifetimeExitKind::RetainedAtTerminal,
                ),
            ],
        ),
        rows,
    )
}

fn argument(s: &Source, colors: Colors) -> OperationFacts {
    let rows = vec![
        cut(Fuel, Always),
        reached(s.arg_reach),
        cut(ExpressionDepth, Always),
        cut(LogicalStorage, Always),
        reserve(colors.argument, 5, s.argument as u32),
        // CopyFieldRead materializes a new scalar. The owner generation is a
        // record and cannot be the source of a scalar SLOT_TRANSFER.
        write(
            colors.argument,
            3,
            OnSuccess,
            SlotAction::Available,
            Operand::ValueBits {
                slot: colors.state,
                half: 0,
            },
            Operand::Constant(0),
        ),
        complete(
            Some(colors.argument),
            CompletionTarget::ResumeParent {
                parent_operation: s.call as u32,
            },
        ),
    ];
    facts(
        2,
        s.call,
        site(
            s.argument,
            SlotRole::CallArgument,
            s.argument as u32,
            colors.argument,
            GenerationRule::NextForSemanticIdentity,
            vec![
                exit(LifetimePath::Normal, s.callee, LifetimeExitKind::Vacant),
                exit(
                    LifetimePath::ConfiguredLimit,
                    s.callee,
                    LifetimeExitKind::RetainedAtTerminal,
                ),
            ],
        ),
        rows,
    )
}

fn suffixes(
    operation: usize,
    incoming: ReachRelationship,
    rows: &[TemplateStep],
) -> Vec<LimitSuffix> {
    let mut storage_ordinal = 0;
    let mut suffixes = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let Some(kind) = row.cut else {
            continue;
        };
        let (tag, primary, before, after) = cut_data(kind);
        let ordinal = if kind == LogicalStorage {
            let ordinal = storage_ordinal;
            storage_ordinal += 1;
            Some(ordinal)
        } else {
            None
        };
        let mut stop = template_base(LimitStop, OnFailure, Operand::Constant(tag), before, after);
        stop.cut = Some(kind);
        let mut leave = template_base(
            ActivationLeave,
            OnFailure,
            Operand::ActivationId,
            pack32(
                constant(operation),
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
        let mut steps = vec![stop, leave, terminal];
        finish_template(&mut steps);
        for row in &mut steps {
            row.failure_target = ExitTarget::LimitUnwind;
        }
        steps[2].success_target = ExitTarget::LimitUnwind;
        suffixes.push(LimitSuffix {
            operation,
            cut: kind,
            cut_template_index: index,
            storage_ordinal: ordinal,
            primary,
            steps,
        });
    }
    suffixes
}

fn lane32(lane: &Operand, first: Operand, second: Operand) -> bool {
    matches!(lane, Operand::Pack32(a, b) if **a == first && **b == second)
}

fn lane3(lane: &Operand, first: Operand, second: u16, third: u16) -> bool {
    matches!(lane, Operand::Pack32_16_16(a, b, c)
        if **a == first
            && **b == Operand::Constant(u64::from(second))
            && **c == Operand::Constant(u64::from(third)))
}

fn require(condition: bool) -> Result<(), ExecutionError> {
    condition.then_some(()).ok_or_else(rejected)
}

fn registration(row: &TemplateStep, color: u16, tag: u16, subject: u32) -> bool {
    row.destination_slot == Some(color)
        && row.slot_action == Some(SlotAction::Reserve)
        && row.subject == Operand::Constant(u64::from(color) | (1 << 16))
        && lane3(&row.payload0, Operand::NextSlotGeneration(color), tag, 1)
        && lane32(
            &row.payload1,
            Operand::Constant(u64::from(subject)),
            Operand::Constant(0),
        )
}

fn vacancy(row: &TemplateStep, color: u16) -> bool {
    row.source_slot == Some(color)
        && row.slot_action == Some(SlotAction::Vacate)
        && row.subject == Operand::Constant(u64::from(color) | (4 << 16))
        && row.payload0 == Operand::Constant(0)
        && row.payload1 == Operand::Constant(0)
}

fn suspension(row: &TemplateStep, owner: usize, child: usize, reason: SuspensionReason) -> bool {
    let tag = if reason == SuspensionReason::Call {
        2
    } else {
        1
    };
    row.child == Some(child)
        && row.suspension_reason == Some(reason)
        && row.subject == Operand::WorkId
        && lane32(&row.payload0, Operand::ChildWorkId, constant(child))
        && lane32(&row.payload1, constant(owner), constant(tag))
}

type Row = (EventKind, EventCondition, Option<CutKind>);

fn check_template(
    plan: &NativePlanV1<'_>,
    facts: &OperationFacts,
    source: ReachRelationship,
    depth: u8,
    expected: &[Row],
    target: CompletionTarget,
    result: Option<u16>,
) -> Result<(), ExecutionError> {
    let rows = &facts.template;
    require(
        rows.len() == expected.len()
            && facts.fuel_charge == 1
            && facts.structural_depth == depth
            && facts.continuation == Some(source.parent_operation as usize)
            && facts.responsibility == Responsibility::Generated,
    )?;
    for (index, (row, &(kind, condition, cut))) in rows.iter().zip(expected).enumerate() {
        let success = if index + 1 == rows.len() {
            ExitTarget::Return
        } else {
            ExitTarget::Continue(index + 1)
        };
        let failure = match (kind, cut) {
            (Cut, Some(Fuel)) => ExitTarget::Continue(1),
            (Cut | OpReached, _) => ExitTarget::LimitUnwind,
            _ => success,
        };
        require(
            (row.kind, row.condition, row.cut) == (kind, condition, cut)
                && row.activation == Operand::ActivationId
                && row.success_target == success
                && row.failure_target == failure
                && row.growth_component.is_none()
                && row.mask_before == 0
                && row.mask_after == 0
                && row.detail == 0
                && (row.child.is_some(), row.suspension_reason.is_some())
                    == (kind == OpSuspend, kind == OpSuspend)
                && row.completion.is_some() == (kind == OpComplete)
                && row.transfer.is_some() == (kind == SlotTransfer)
                && row.slot_action.is_some() == (kind == SlotWrite),
        )?;
        if let Some(cut) = cut {
            let (tag, _, before, after) = cut_data(cut);
            require(
                row.subject == Operand::Constant(tag)
                    && row.payload0 == before
                    && row.payload1 == after,
            )?;
        }
        match row.slot_action {
            Some(SlotAction::Reserve | SlotAction::Available) => {
                require(row.source_slot.is_none() && row.destination_slot.is_some())?
            }
            Some(SlotAction::Vacate) => {
                require(row.source_slot.is_some() && row.destination_slot.is_none())?
            }
            None if kind == SlotTransfer => {
                require(row.source_slot.is_some() && row.destination_slot.is_some())?
            }
            None => require(row.source_slot.is_none() && row.destination_slot.is_none())?,
            _ => return Err(rejected()),
        }
    }

    let reach = &rows[1];
    require(
        reach.subject == Operand::WorkId
            && lane3(
                &reach.payload0,
                Operand::ParentWorkId,
                source.operand_ordinal,
                source.parent_operand_arity,
            )
            && lane32(
                &reach.payload1,
                Operand::ContinuationOperation,
                Operand::ProducerOperation,
            ),
    )?;
    let row = rows.last().ok_or_else(rejected)?;
    let completion = row.completion.ok_or_else(rejected)?;
    let (disposition, tag, color) = match result {
        Some(color) => (CompletionDisposition::Value, 1, u64::from(color)),
        None => (CompletionDisposition::NoValue, 3, u64::from(NO_OPERATION)),
    };
    let (work, operation) = match target {
        CompletionTarget::Fresh { relationship } => (Operand::NextWorkId, relationship.operation),
        CompletionTarget::ResumeParent { parent_operation } => {
            (Operand::ParentWorkId, parent_operation)
        }
        CompletionTarget::NoSuccessor => return Err(rejected()),
    };
    require(
        completion
            == Completion {
                disposition,
                result_slot: result,
                target,
            }
            && super::completion_matches(plan, source.operation as usize, source, completion)
            && row.subject == Operand::WorkId
            && lane32(&row.payload0, constant(tag), Operand::Constant(color))
            && lane32(&row.payload1, work, Operand::Constant(u64::from(operation))),
    )
}

fn check_suffixes(
    rows: &[LimitSuffix],
    expected: &[(usize, usize, usize, CutKind, Option<u16>)],
) -> Result<(), ExecutionError> {
    require(rows.len() == expected.len())?;
    for (suffix, &(operation, parent, index, kind, ordinal)) in rows.iter().zip(expected) {
        let (tag, primary, before, after) = cut_data(kind);
        require(
            (
                suffix.operation,
                suffix.cut_template_index,
                suffix.cut,
                suffix.storage_ordinal,
                suffix.primary,
            ) == (operation, index, kind, ordinal, primary),
        )?;
        let [stop, leave, terminal] = suffix.steps.as_slice() else {
            return Err(rejected());
        };
        require(
            stop.kind == LimitStop
                && stop.cut == Some(kind)
                && stop.activation == Operand::ActivationId
                && stop.subject == Operand::Constant(tag)
                && stop.payload0 == before
                && stop.payload1 == after
                && leave.kind == ActivationLeave
                && leave.cut.is_none()
                && leave.activation == Operand::Constant(0)
                && leave.subject == Operand::ActivationId
                && lane32(&leave.payload0, constant(operation), constant(parent))
                && lane32(
                    &leave.payload1,
                    Operand::Constant(u64::from(NO_OPERATION)),
                    Operand::Constant(3),
                )
                && terminal.kind == Terminal
                && terminal.cut.is_none()
                && terminal.activation == Operand::ActivationId
                && terminal.subject == Operand::Constant(u64::from(primary))
                && terminal.payload0 == Operand::CurrentFuel
                && terminal.payload1 == Operand::StorageHighWater,
        )?;
        for (row, successor) in suffix.steps.iter().zip([
            ExitTarget::Continue(1),
            ExitTarget::Continue(2),
            ExitTarget::LimitUnwind,
        ]) {
            require(
                row.condition == OnFailure
                    && row.failure_target == ExitTarget::LimitUnwind
                    && row.success_target == successor
                    && row.child.is_none()
                    && row.suspension_reason.is_none()
                    && row.completion.is_none()
                    && row.source_slot.is_none()
                    && row.destination_slot.is_none()
                    && row.transfer.is_none()
                    && row.slot_action.is_none()
                    && row.mask_before == 0
                    && row.mask_after == 0
                    && row.growth_component.is_none()
                    && row.detail == 0,
            )?;
        }
    }
    Ok(())
}

fn validate(
    plan: &NativePlanV1<'_>,
    s: &Source,
    colors: Colors,
    proposal: &NextOperations,
) -> Result<(), ExecutionError> {
    let binding_parent = s.binding_reach.parent_operation as usize;
    let target = CompletionTarget::Fresh {
        relationship: s.successor,
    };
    for (facts, reused) in [(&proposal.first, false), (&proposal.reused, true)] {
        let mut expected = vec![
            (Cut, Always, Some(Fuel)),
            (OpReached, Always, None),
            (Cut, Always, Some(LogicalStorage)),
        ];
        if reused {
            expected.push((SlotWrite, OnSuccess, None));
        }
        expected.extend([
            (OpSuspend, OnSuccess, None),
            (Cut, OnSuccess, Some(LogicalStorage)),
            (SlotWrite, OnSuccess, None),
            (SlotTransfer, OnCopy, None),
            (SlotWrite, OnCopy, None),
            (OpComplete, OnSuccess, None),
        ]);
        check_template(plan, facts, s.binding_reach, 0, &expected, target, None)?;
        let child = if reused {
            require(vacancy(&facts.template[3], colors.local))?;
            4
        } else {
            3
        };
        let copy = &facts.template[child + 3];
        require(
            suspension(
                &facts.template[child],
                s.binding,
                s.call,
                SuspensionReason::Child,
            ) && registration(&facts.template[child + 2], colors.local, 2, NEXT_SUBJECT)
                && copy.source_slot == Some(colors.result)
                && copy.destination_slot == Some(colors.local)
                && copy.transfer == Some(Transfer::Copy)
                && copy.subject
                    == Operand::Constant(
                        u64::from(colors.result) | (u64::from(colors.local) << 16),
                    )
                && lane32(
                    &copy.payload0,
                    Operand::SlotGeneration(colors.result),
                    Operand::SlotGeneration(colors.local),
                )
                && lane32(&copy.payload1, Operand::ActivationId, Operand::Constant(1))
                && vacancy(&facts.template[child + 4], colors.result),
        )?;
        check_suffixes(
            if reused {
                &proposal.reused_limits
            } else {
                &proposal.first_limits
            },
            &[
                (s.binding, binding_parent, 0, Fuel, None),
                (s.binding, binding_parent, 2, LogicalStorage, Some(0)),
                (
                    s.binding,
                    binding_parent,
                    child + 1,
                    LogicalStorage,
                    Some(1),
                ),
            ],
        )?;
    }

    let [(call, call_facts), (argument, arg_facts)] = &proposal.common;
    require((*call, *argument) == (s.call, s.argument))?;
    check_template(
        plan,
        call_facts,
        s.call_reach,
        1,
        &[
            (Cut, Always, Some(Fuel)),
            (OpReached, Always, None),
            (Cut, Always, Some(ExpressionDepth)),
            (OpSuspend, OnSuccess, None),
            (OpSuspend, OnSuccess, None),
            (OpComplete, OnSuccess, None),
        ],
        CompletionTarget::ResumeParent {
            parent_operation: s.binding as u32,
        },
        Some(colors.result),
    )?;
    require(
        suspension(
            &call_facts.template[3],
            s.call,
            s.argument,
            SuspensionReason::Child,
        ) && suspension(
            &call_facts.template[4],
            s.call,
            s.callee,
            SuspensionReason::Call,
        ),
    )?;

    check_template(
        plan,
        arg_facts,
        s.arg_reach,
        2,
        &[
            (Cut, Always, Some(Fuel)),
            (OpReached, Always, None),
            (Cut, Always, Some(ExpressionDepth)),
            (Cut, Always, Some(LogicalStorage)),
            (SlotWrite, OnSuccess, None),
            (SlotWrite, OnSuccess, None),
            (OpComplete, OnSuccess, None),
        ],
        CompletionTarget::ResumeParent {
            parent_operation: s.call as u32,
        },
        Some(colors.argument),
    )?;
    let available = &arg_facts.template[5];
    require(
        registration(
            &arg_facts.template[4],
            colors.argument,
            5,
            s.argument as u32,
        ) && available.destination_slot == Some(colors.argument)
            && available.slot_action == Some(SlotAction::Available)
            && available.subject == Operand::Constant(u64::from(colors.argument) | (3 << 16))
            && available.payload0
                == (Operand::ValueBits {
                    slot: colors.state,
                    half: 0,
                })
            && available.payload1 == Operand::Constant(0),
    )?;
    check_suffixes(
        &proposal.common_limits,
        &[
            (s.call, s.binding, 0, Fuel, None),
            (s.call, s.binding, 2, ExpressionDepth, None),
            (s.argument, s.call, 0, Fuel, None),
            (s.argument, s.call, 2, ExpressionDepth, None),
            (s.argument, s.call, 3, LogicalStorage, Some(0)),
        ],
    )?;

    let rules = [
        (
            &proposal.first,
            s.binding,
            SlotRole::Local,
            NEXT_SUBJECT,
            colors.local,
            GenerationRule::FirstForSemanticIdentity,
        ),
        (
            &proposal.reused,
            s.binding,
            SlotRole::Local,
            NEXT_SUBJECT,
            colors.local,
            GenerationRule::NextForSemanticIdentity,
        ),
        (
            call_facts,
            s.call,
            SlotRole::CallResult,
            s.call as u32,
            colors.result,
            GenerationRule::NextForSemanticIdentity,
        ),
        (
            arg_facts,
            s.argument,
            SlotRole::CallArgument,
            s.argument as u32,
            colors.argument,
            GenerationRule::NextForSemanticIdentity,
        ),
    ];
    for (facts, operation, role, subject, color, generation) in rules {
        let [slot] = facts.slots.as_slice() else {
            return Err(rejected());
        };
        require(
            slot.operation == operation
                && slot.role == role
                && slot.subject == subject
                && slot.color == color
                && slot.generation == generation
                && slot.activation == ActivationSource::Current
                && slot.owner_function == plan.root
                && slot.value_kind == SlotValueKind::Range
                && slot.nominal_type == WORD,
        )?;
    }
    let normal = LifetimePath::Normal;
    let limit = LifetimePath::ConfiguredLimit;
    let vacant = LifetimeExitKind::Vacant;
    let retained = LifetimeExitKind::RetainedAtTerminal;
    require(proposal.first.slots[0].exits == proposal.reused.slots[0].exits)?;
    let exits = &proposal.first.slots[0].exits;
    require(
        exits.len() == 26
            && exits[0] == exit(normal, s.binding, vacant)
            && exits[1] == exit(normal, s.root_return, vacant)
            && exits[2..]
                .iter()
                .zip((4..=8).chain(11..=29))
                .all(|(row, operation)| *row == exit(limit, operation, retained)),
    )?;
    require(
        call_facts.slots[0].exits
            == [
                exit(normal, s.binding, vacant),
                exit(limit, s.binding, retained),
            ]
            && arg_facts.slots[0].exits
                == [
                    exit(normal, s.callee, vacant),
                    exit(limit, s.callee, retained),
                ],
    )
}

fn check_paths(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    s: &Source,
) -> Result<(), ExecutionError> {
    use super::super::{compute_plan, validate};
    use compute_plan::NextLocalTransition::{
        BeforeReturnRetirement, LookupFailed, LookupSucceeded, Publish, StopBeforePublication,
        Vacate,
    };

    let flow = compute_plan::next_local_flow(plan, 100_000).map_err(|_| rejected())?;
    require(
        flow.before_next_lookup_states == 12
            && flow.after_next_reset_states == 4
            && flow.saw_reentry_with_old_generation
            && flow.saw_return_with_generation,
    )?;
    let path = compute_plan::nominal_control_path(plan).map_err(|_| rejected())?;
    validate::compute_nominal_recurrence_from_original(plan, retained, plan.root, &path)?;
    let mut prefix = Vec::new();
    const ACTIVATION: u32 = 1;
    let replay = |steps: &[compute_plan::NextLocalTransition]| {
        compute_plan::check_next_local_path(ACTIVATION, steps).map_err(|_| rejected())
    };
    for iteration in &path {
        // A denied lookup never retires a predecessor. Once its successful
        // lookup and vacancy have passed, a denied publication leaves no
        // LOCAL generation while the separately tracked initializer lives.
        prefix.push(LookupFailed);
        require(replay(&prefix)?.live_generation == iteration.prior_next_generation)?;
        prefix.pop();
        prefix.push(LookupSucceeded);
        if let Some(generation) = iteration.prior_next_generation {
            prefix.push(Vacate {
                activation: ACTIVATION,
                generation,
            });
        }
        prefix.push(StopBeforePublication);
        require(replay(&prefix)?.live_generation.is_none())?;
        prefix.pop();
        prefix.push(Publish {
            activation: ACTIVATION,
            generation: iteration.proposed_next_generation,
        });
    }
    prefix.push(BeforeReturnRetirement);
    require(replay(&prefix)?.live_generation == Some(64))?;

    let geometry = compute_plan::nominal_loop_geometry(plan).map_err(|_| rejected())?;
    let mut rows = geometry
        .rows()
        .iter()
        .filter(|row| [s.binding, s.call, s.argument].contains(&row.operation));
    for occurrence in 1..=64 {
        for (op, ordinal, publication) in [
            (s.binding, 0, Publication::FrameSlot),
            (s.argument, 0, Publication::Value),
            (s.binding, 1, Publication::FrameSlot),
        ] {
            let row = rows.next().ok_or_else(rejected)?;
            let grows = occurrence == 1 && op == s.binding && ordinal == 0;
            require(
                (
                    row.operation,
                    row.occurrence,
                    row.cut_ordinal,
                    row.publication,
                ) == (op, occurrence, ordinal, publication)
                    && row.live_frames_before == 1
                    && row.succeeded
                    && row.retained
                    && row.current_bytes == if grows { 1200 } else { 1264 }
                    && row.prospective_bytes == 1264,
            )?;
            if grows {
                require(
                    row.components.len() == 1
                        && row.components[0].vector == GeometryVector::FrameSlots
                        && row.components[0].instance == 1
                        && row.components[0].grows,
                )?;
            } else {
                require(row.components.iter().all(|component| !component.grows))?;
            }
        }
    }
    require(rows.next().is_none())
}

pub(in crate::execution::native) fn propose(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    [state, local, result, argument_color]: [u16; 4],
) -> Result<NextOperations, ExecutionError> {
    let s = source(plan, retained)?;
    // The complete canonical colors are supplied by the independent graph
    // proof. Here the source owner, held-result collision and Copy endpoints
    // also have operation-local obligations.
    require(
        [state, local, result, argument_color]
            .into_iter()
            .all(|color| color < 16)
            && state == 0
            && ![local, result, argument_color].contains(&state)
            && result != argument_color
            && result != local,
    )?;
    let colors = Colors {
        state,
        local,
        result,
        argument: argument_color,
    };
    check_paths(plan, retained, &s)?;
    let first = binding(&s, colors, false);
    let reused = binding(&s, colors, true);
    let call = initializer(&s, colors);
    let arg = argument(&s, colors);
    let first_limits = suffixes(s.binding, s.binding_reach, &first.template);
    let reused_limits = suffixes(s.binding, s.binding_reach, &reused.template);
    let mut common_limits = suffixes(s.call, s.call_reach, &call.template);
    common_limits.extend(suffixes(s.argument, s.arg_reach, &arg.template));
    let proposal = NextOperations {
        first,
        reused,
        common: [(s.call, call), (s.argument, arg)],
        first_limits,
        reused_limits,
        common_limits,
    };
    validate(plan, &s, colors, &proposal)?;
    Ok(proposal)
}

#[test]
fn recurrent_next_rejects_stale_generation_wrong_custody_and_inexact_rows() {
    use super::super::{admit, fixture::Fixture};
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let retained = admit::admit(&fixture, FunctionId(2)).unwrap();
    let plan = super::lower(&fixture, &retained).unwrap();
    let s = source(&plan, &retained).unwrap();
    let colors = Colors {
        state: 0,
        local: 3,
        result: 1,
        argument: 2,
    };

    let controls: [fn(&mut NextOperations); 7] = [
        |p| p.reused.template.swap(2, 3),
        |p| p.reused.template[6].payload0 = pack3(Operand::SlotGeneration(3), 2, 1),
        |p| p.first.template[6].source_slot = Some(2),
        |p| p.common[1].1.template[5].payload0 = Operand::ValueBits { slot: 0, half: 1 },
        |p| p.first.template.push(p.first.template[8].clone()),
        |p| {
            p.common[0].1.template.pop();
        },
        |p| p.reused_limits[2].steps[1].payload0 = pack32(constant(8), constant(4)),
    ];
    for corrupt in controls {
        let mut proposal = propose(&plan, &retained, [0, 3, 1, 2]).unwrap();
        corrupt(&mut proposal);
        assert!(validate(&plan, &s, colors, &proposal).is_err());
    }
    assert!(propose(&plan, &retained, [0, 3, 2, 2]).is_err());
}
