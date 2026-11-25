//! Checked original seed-callee facts for operations 30–34.
//! The associated carrier/custody validation owns installation authority.

use super::super::validate::{self, SourceWork};
use super::{
    finish_template, template_base, ActivationSource, Completion, CompletionDisposition,
    CompletionTarget, CutKind, EventCondition, EventKind, EventOperand, ExitTarget, GenerationRule,
    GeometryCut, LifetimeExit, LifetimeExitKind, LifetimePath, LimitSuffix, NativePlanV1,
    OperationFacts, PlanRole, Publication, Responsibility, SlotAction, SlotRole, SlotSite,
    SlotValueKind, SuspensionReason, TemplateAssembly, TemplateStep, Transfer, NO_OPERAND,
    NO_OPERATION,
};
use crate::{
    execution::{
        contract::{Contract, Role},
        ExecutionError,
    },
    hir::{ExprKind, ExprType, FieldId, FunctionId, LocalId, RangeTypeId, RecordId},
    mir::{Statement, Terminator},
};
use EventCondition::{Always, OnFailure, OnGrowth, OnMove, OnSuccess};
use EventKind::{
    ActivationEnter, ActivationLeave, Cut, LimitStop, OpComplete, OpReached, OpSuspend,
    SlotTransfer, SlotWrite, Terminal,
};
use EventOperand as O;

const SEED: FunctionId = FunctionId(0);
const COMPUTE: FunctionId = FunctionId(2);
const STATE: u32 = 0x8000_0000;
const CALL: usize = 2;
const ENTRY: usize = 30;
const RET: usize = 31;
const RECORD: usize = 32;
const LEFT: usize = 33;
const X: usize = 34;

pub(in crate::execution::native) struct SeedOperations {
    pub(in crate::execution::native) facts: [(usize, OperationFacts); 5],
    pub(in crate::execution::native) suffixes: Vec<LimitSuffix>,
}

fn error() -> ExecutionError {
    ExecutionError::integrity("N1 compute seed operation facts")
}

fn hold_error() -> ExecutionError {
    ExecutionError::integrity("N1 compute seed local held-color graph")
}

fn suffix_error() -> ExecutionError {
    ExecutionError::integrity("N1 compute seed operation limit suffix")
}

fn c(value: u64) -> O {
    O::Constant(value)
}

fn cut_lanes(kind: CutKind) -> (u64, u32, O, O) {
    match kind {
        CutKind::Fuel => (1, 4, O::CurrentFuel, O::AttemptedFuel),
        CutKind::CallDepth => (2, 5, O::PriorCallDepth, O::CallDepth),
        CutKind::ExpressionDepth => (3, 6, O::PriorExpressionDepth, O::ExpressionDepth),
        CutKind::LogicalStorage => (4, 7, O::CurrentStorage, O::AttemptedStorage),
    }
}

fn cut(kind: CutKind, condition: EventCondition) -> TemplateStep {
    let (tag, _, before, after) = cut_lanes(kind);
    let mut step = template_base(Cut, condition, c(tag), before, after);
    step.cut = Some(kind);
    step.growth_component = (condition == OnGrowth).then_some(0);
    step
}

fn reach(
    assembly: &mut TemplateAssembly<'_, '_, '_>,
    ordinal: u16,
    arity: u16,
) -> Result<TemplateStep, ExecutionError> {
    Ok(template_base(
        OpReached,
        Always,
        O::WorkId,
        assembly.triple(O::ParentWorkId, c(ordinal.into()), c(arity.into()))?,
        assembly.pair(O::ContinuationOperation, O::ProducerOperation)?,
    ))
}

fn child(
    assembly: &mut TemplateAssembly<'_, '_, '_>,
    owner: usize,
    operation: usize,
) -> Result<TemplateStep, ExecutionError> {
    let mut step = template_base(
        OpSuspend,
        OnSuccess,
        O::WorkId,
        assembly.pair(O::ChildWorkId, c(operation as u64))?,
        assembly.pair(c(owner as u64), c(1))?,
    );
    step.child = Some(operation);
    step.suspension_reason = Some(SuspensionReason::Child);
    Ok(step)
}

fn resume(
    assembly: &mut TemplateAssembly<'_, '_, '_>,
    color: u16,
    parent: usize,
) -> Result<TemplateStep, ExecutionError> {
    let mut step = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        assembly.pair(c(1), c(color.into()))?,
        assembly.pair(O::ParentWorkId, c(parent as u64))?,
    );
    step.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(color),
        target: CompletionTarget::ResumeParent {
            parent_operation: parent as u32,
        },
    });
    Ok(step)
}

fn reserve(
    assembly: &mut TemplateAssembly<'_, '_, '_>,
    color: u16,
    role: u64,
    subject: usize,
    nominal: u32,
) -> Result<TemplateStep, ExecutionError> {
    let mut step = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(color) | (1 << 16)),
        assembly.triple(O::NextSlotGeneration(color), c(role), c(1))?,
        assembly.pair(c(subject as u64), c(u64::from(nominal)))?,
    );
    step.destination_slot = Some(color);
    step.slot_action = Some(SlotAction::Reserve);
    Ok(step)
}

fn lifetime_exit(path: LifetimePath, operation: usize, kind: LifetimeExitKind) -> LifetimeExit {
    LifetimeExit {
        path,
        operation,
        kind,
    }
}

fn retain_at(operation: usize) -> LifetimeExit {
    lifetime_exit(
        LifetimePath::ConfiguredLimit,
        operation,
        LifetimeExitKind::RetainedAtTerminal,
    )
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

/// Induce the early graph on canonical source keys. The seed subtree is
/// invoked once, before the first root Goto. No later lower-key site exists
/// while seed's constructor generations are live. A first-failed cut
/// preserves a prefix of this same overlap: the terminal suffix adds no
/// slot generation. Key order here is LOCAL, CallResult, Builder, left, x.
fn propose_colors() -> Result<[u16; 5], ExecutionError> {
    use super::super::liveness::{color, ValueSite};
    let keys = [1, CALL, RECORD, LEFT, X].map(|operation| ValueSite {
        operation: operation as u32,
        within_operation: 0,
    });
    let edges = [(0, 1), (1, 2), (1, 3), (1, 4), (2, 3), (2, 4), (3, 4)];
    color(&keys, &edges)
        .map_err(|_| hold_error())?
        .try_into()
        .map_err(|_| hold_error())
}

fn build(
    assembly: &mut TemplateAssembly<'_, '_, '_>,
    colors: [u16; 5],
) -> Result<[(usize, OperationFacts); 5], ExecutionError> {
    let [_, hold, builder, left, x] = colors;
    let mut entry = assembly.rows(6)?;
    assembly.work(6)?;
    entry.extend([
        cut(CutKind::Fuel, Always),
        reach(assembly, NO_OPERAND, 0)?,
        cut(CutKind::CallDepth, Always),
        cut(CutKind::LogicalStorage, Always),
        template_base(
            ActivationEnter,
            OnSuccess,
            O::ActivationId,
            assembly.pair(c(SEED.0 as u64), c(CALL as u64))?,
            assembly.triple(c(CALL as u64), c(0), c(hold.into()))?,
        ),
        resume(assembly, hold, CALL)?,
    ]);
    // The successful Entry completion resumes its caller only after Return.
    // The Entry-to-body relationship is separately checked from original MIR.
    assembly.work(5)?;
    for step in &mut entry[..5] {
        step.activation = O::ParentActivationId;
    }

    let mut returned = assembly.rows(9)?;
    assembly.work(9)?;
    let mut held_result = reserve(assembly, hold, 6, CALL, STATE)?;
    held_result.activation = O::ParentActivationId;
    let mut transfer = template_base(
        SlotTransfer,
        OnMove,
        c(u64::from(builder) | (u64::from(hold) << 16)),
        assembly.pair(O::SlotGeneration(builder), O::SlotGeneration(hold))?,
        assembly.pair(O::ParentActivationId, c(2))?,
    );
    transfer.source_slot = Some(builder);
    transfer.destination_slot = Some(hold);
    transfer.transfer = Some(Transfer::Move);
    let mut leave = template_base(
        ActivationLeave,
        OnSuccess,
        O::ActivationId,
        assembly.pair(c(RET as u64), c(CALL as u64))?,
        assembly.pair(c(hold.into()), c(1))?,
    );
    leave.activation = O::ParentActivationId;
    returned.extend([
        cut(CutKind::Fuel, Always),
        reach(assembly, NO_OPERAND, 0)?,
        cut(CutKind::LogicalStorage, OnGrowth),
        child(assembly, RET, RECORD)?,
        cut(CutKind::LogicalStorage, OnSuccess),
        held_result,
        transfer,
        leave,
        resume(assembly, hold, ENTRY)?,
    ]);

    let mut record = assembly.rows(16)?;
    assembly.work(16)?;
    record.extend([
        cut(CutKind::Fuel, Always),
        reach(assembly, 0, 1)?,
        cut(CutKind::ExpressionDepth, Always),
        cut(CutKind::LogicalStorage, OnGrowth),
        cut(CutKind::LogicalStorage, OnGrowth),
        child(assembly, RECORD, LEFT)?,
        child(assembly, RECORD, X)?,
        cut(CutKind::LogicalStorage, OnSuccess),
        reserve(assembly, builder, 4, RECORD, STATE)?,
    ]);
    let bit = |slot, half| O::ValueBits { slot, half };
    for (source, field, before, after, lo, hi) in [
        (left, 1, 0, 2, c(0), bit(left, 0)),
        (x, 0, 2, 3, bit(x, 0), bit(builder, 1)),
    ] {
        let mut partial = template_base(
            SlotWrite,
            OnSuccess,
            c(u64::from(builder) | (2 << 16)),
            lo,
            hi,
        );
        partial.source_slot = Some(source);
        partial.destination_slot = Some(builder);
        partial.slot_action = Some(SlotAction::Partial);
        partial.mask_before = before;
        partial.mask_after = after;
        partial.detail = field;
        record.push(partial);
        let mut vacate = template_base(
            SlotWrite,
            OnSuccess,
            c(u64::from(source) | (4 << 16)),
            c(0),
            c(0),
        );
        vacate.source_slot = Some(source);
        vacate.slot_action = Some(SlotAction::Vacate);
        record.push(vacate);
    }
    record.push(cut(CutKind::LogicalStorage, OnSuccess));
    let mut available = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(builder) | (3 << 16)),
        bit(builder, 0),
        bit(builder, 1),
    );
    available.destination_slot = Some(builder);
    available.slot_action = Some(SlotAction::Available);
    available.mask_before = 3;
    available.mask_after = 3;
    record.push(available);
    record.push(resume(assembly, builder, RET)?);
    let mut slots = assembly.rows(1)?;
    let mut exits = assembly.rows(3)?;
    assembly.work(4)?;
    exits.extend([
        lifetime_exit(LifetimePath::Normal, RET, LifetimeExitKind::Transferred),
        retain_at(RECORD),
        retain_at(RET),
    ]);
    slots.push(SlotSite {
        operation: RECORD,
        role: SlotRole::RecordBuild,
        subject: RECORD as u32,
        owner_function: SEED,
        value_kind: SlotValueKind::State,
        nominal_type: STATE,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: builder,
        exits,
    });
    let left_facts = literal_facts(assembly, LEFT, left)?;
    let right_facts = literal_facts(assembly, X, x)?;
    // The existing recipe patches the success/failure edges in place.
    assembly.work(entry.len() + returned.len() + record.len() + 3)?;
    Ok([
        (ENTRY, fact(0, CALL, Vec::new(), entry)),
        (RET, fact(0, ENTRY, Vec::new(), returned)),
        (RECORD, fact(1, RET, slots, record)),
        (LEFT, left_facts),
        (X, right_facts),
    ])
}

fn literal_facts(
    assembly: &mut TemplateAssembly<'_, '_, '_>,
    operation: usize,
    color: u16,
) -> Result<OperationFacts, ExecutionError> {
    let (ordinal, nominal, value) = match operation {
        LEFT => (0, 1, 64),
        X => (1, 0, 10),
        _ => return Err(error()),
    };
    let exit_count = if operation == LEFT { 3 } else { 2 };
    let mut exits = assembly.rows(exit_count)?;
    let mut slots = assembly.rows(1)?;
    let mut template = assembly.rows(7)?;
    assembly.work(exit_count + 1 + 7)?;
    exits.push(lifetime_exit(
        LifetimePath::Normal,
        RECORD,
        LifetimeExitKind::Vacant,
    ));
    if operation == LEFT {
        exits.push(retain_at(X));
    }
    exits.push(retain_at(RECORD));
    slots.push(SlotSite {
        operation,
        role: SlotRole::Expression,
        subject: operation as u32,
        owner_function: SEED,
        value_kind: SlotValueKind::Range,
        nominal_type: nominal,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color,
        exits,
    });
    let reserved = reserve(assembly, color, 3, operation, nominal)?;
    let mut available = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(color) | (3 << 16)),
        c(value),
        c(0),
    );
    available.destination_slot = Some(color);
    available.slot_action = Some(SlotAction::Available);
    template.extend([
        cut(CutKind::Fuel, Always),
        reach(assembly, ordinal, 2)?,
        cut(CutKind::ExpressionDepth, Always),
        cut(CutKind::LogicalStorage, Always),
        reserved,
        available,
        resume(assembly, color, RECORD)?,
    ]);
    assembly.work(template.len() + 1)?;
    Ok(fact(2, RECORD, slots, template))
}

fn suffix(
    assembly: &mut TemplateAssembly<'_, '_, '_>,
    operation: usize,
    index: usize,
    kind: CutKind,
    ordinal: Option<u16>,
    callee_ancestor: Option<usize>,
) -> Result<LimitSuffix, ExecutionError> {
    let count = 3 + usize::from(callee_ancestor.is_some());
    let mut steps = assembly.rows(count)?;
    assembly.work(count)?;
    let (tag, primary, before, after) = cut_lanes(kind);
    let mut stop = template_base(LimitStop, OnFailure, c(tag), before, after);
    stop.cut = Some(kind);
    let mut terminal = template_base(
        Terminal,
        OnFailure,
        c(primary.into()),
        O::CurrentFuel,
        O::StorageHighWater,
    );
    let mut leave = |ancestor, subject, activation| -> Result<_, ExecutionError> {
        let mut row = template_base(
            ActivationLeave,
            OnFailure,
            subject,
            assembly.pair(c(operation as u64), c(ancestor as u64))?,
            assembly.pair(c(u64::from(NO_OPERATION)), c(3))?,
        );
        row.activation = activation;
        Ok(row)
    };
    if callee_ancestor.is_none() {
        stop.activation = O::ParentActivationId;
        terminal.activation = O::ParentActivationId;
    }
    steps.push(stop);
    if let Some(ancestor) = callee_ancestor {
        steps.push(leave(ancestor, O::ActivationId, O::ParentActivationId)?);
    }
    steps.push(leave(CALL, O::ParentActivationId, c(0))?);
    steps.push(terminal);
    assembly.work(count)?;
    for (i, row) in steps.iter_mut().enumerate() {
        row.success_target = if i + 1 == count {
            ExitTarget::LimitUnwind
        } else {
            ExitTarget::Continue(i + 1)
        };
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

fn build_suffixes(
    assembly: &mut TemplateAssembly<'_, '_, '_>,
    facts: &[(usize, OperationFacts); 5],
) -> Result<Vec<LimitSuffix>, ExecutionError> {
    let mut suffixes = assembly.rows(18)?;
    for (&ancestor, (operation, facts)) in
        [None, Some(ENTRY), Some(RET), Some(RECORD), Some(RECORD)]
            .iter()
            .zip(facts)
    {
        assembly.work(1)?;
        let mut storage_ordinal = Some(0);
        for (index, row) in facts.template.iter().enumerate() {
            assembly.work(1)?;
            if let Some(kind) = row.cut {
                let ordinal = if kind == CutKind::LogicalStorage {
                    let current = storage_ordinal;
                    storage_ordinal = if row.condition == OnGrowth {
                        None
                    } else {
                        current.map(|n| n + 1)
                    };
                    current
                } else {
                    None
                };
                if suffixes.len() == 18 {
                    return Err(suffix_error());
                }
                assembly.work(1)?;
                suffixes.push(suffix(
                    assembly, *operation, index, kind, ordinal, ancestor,
                )?);
            }
        }
    }
    Ok(suffixes)
}

/// Re-walk the independently retained source. Each operation identity must
/// match the original role, expression, enclosing block and Contract ordinal.
fn check_source(plan: &NativePlanV1<'_>, retained: &Contract<'_>) -> Result<(), ExecutionError> {
    let validate = super::super::validate::structural_approval;
    validate(plan, retained, COMPUTE)?;
    super::super::validate::relationships(plan)?;
    super::super::validate::edges(plan)?;
    check_seed_source(plan, retained, &|_| Ok(()))?;
    let (sites, edges) = super::super::compute_plan::compute_call_hold_interference(plan)
        .map_err(|_| hold_error())?;
    if ![RECORD, LEFT, X].into_iter().all(|overlap| {
        edges.iter().any(|&(older, newer)| {
            sites[usize::from(older)].key.operation == CALL as u32
                && sites[usize::from(newer)].key.operation == overlap as u32
        })
    }) {
        return Err(hold_error());
    }
    let occurrences = super::super::compute_plan::occurrence_proposal(plan).map_err(|_| error())?;
    if occurrences.by_operation[ENTRY..=X] != [1; 5] {
        return Err(error());
    }
    Ok(())
}

fn check_seed_source(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    work(4)?;
    if plan.root != COMPUTE
        || retained.entry() != COMPUTE
        || !std::ptr::eq(plan.executable, retained.executable)
        || retained.functions() != [COMPUTE, SEED, FunctionId(1)]
    {
        return Err(error());
    }
    let compute = validate::source_function(plan, COMPUTE, work)?;
    let compute_entry = validate::source_block(compute, compute.entry(), work)?;
    work(1)?;
    let [Statement::Let {
        local: LocalId(0),
        initializer,
        ..
    }] = compute_entry.statements()
    else {
        return Err(error());
    };
    if initializer.ty != ExprType::Record(RecordId(0))
        || !matches!(&initializer.kind, ExprKind::Call { function: SEED, arguments } if arguments.is_empty())
    {
        return Err(error());
    }
    let seed = validate::source_function(plan, SEED, work)?;
    work(2)?;
    let mut blocks = seed.blocks();
    let (block, body) = blocks.next().ok_or_else(error)?;
    if blocks.next().is_some()
        || block != seed.entry()
        || !body.statements().is_empty()
        || !retained
            .executable
            .program
            .function(SEED)
            .as_ordinary()
            .is_some_and(|f| f.parameters.is_empty())
    {
        return Err(error());
    }
    work(4)?;
    let Terminator::Return { value } = body.terminator() else {
        return Err(error());
    };
    let ExprKind::RecordConstruct {
        record: RecordId(0),
        fields,
    } = &value.kind
    else {
        return Err(error());
    };
    let [left, x] = fields.as_slice() else {
        return Err(error());
    };
    if value.ty != ExprType::Record(RecordId(0)) {
        return Err(error());
    }
    for (field, id, ty, value) in [(left, 1, 1, 64), (x, 0, 0, 10)] {
        work(1)?;
        if field.field != FieldId(id)
            || field.value.ty != ExprType::Range(RangeTypeId(ty))
            || !matches!(field.value.kind, ExprKind::FormedRangeLiteral(v) if v == value)
        {
            return Err(error());
        }
    }

    let lookup = |operation: usize, function, block, role, span| -> Result<(), ExecutionError> {
        let mut matched = None;
        for site in retained.sites() {
            work(1)?;
            if (
                site.function,
                site.block,
                site.statement,
                site.role,
                site.origin,
            ) == (function, block, 0, role, span)
                && matched.replace(site.ordinal).is_some()
            {
                return Err(error());
            }
        }
        work(1)?;
        let site = matched.ok_or_else(error)?;
        let candidate = plan.operations.get(operation).ok_or_else(error)?;
        if candidate.contract_site != Some(site) {
            return Err(error());
        }
        Ok(())
    };
    lookup(
        CALL,
        COMPUTE,
        compute.entry(),
        Role::Expression,
        initializer.span,
    )?;
    lookup(
        RET,
        SEED,
        block,
        Role::Terminator,
        retained
            .executable
            .origin_with_work(SEED, block, || work(1))?
            .span,
    )?;
    lookup(RECORD, SEED, block, Role::Expression, value.span)?;
    lookup(LEFT, SEED, block, Role::Expression, left.value.span)?;
    lookup(X, SEED, block, Role::Expression, x.value.span)?;
    work(4)?;
    let entry = plan.operations.get(ENTRY).ok_or_else(error)?;
    if (
        entry.function,
        entry.block,
        entry.statement,
        entry.role,
        entry.contract_site,
    ) != (SEED, block, usize::MAX, PlanRole::Entry, None)
        || plan.operations[RET].children != [RECORD]
        || plan.operations[RECORD].children != [LEFT, X]
    {
        return Err(error());
    }
    Ok(())
}

/// Independently reconstruct the successful seed storage sequence from
/// original statement/constructor arity and Contract schedule. The original
/// first-use storage history has one frame, three task cells and one caller
/// local before invoking seed; no seed parameter slots are created.
fn check_geometry(plan: &NativePlanV1<'_>, retained: &Contract<'_>) -> Result<(), ExecutionError> {
    let book =
        super::super::compute_plan::seed_initialization_geometry(plan).map_err(|_| error())?;
    check_geometry_rows(retained, book.rows(), &|_| Ok(()))
}

fn check_geometry_rows(
    retained: &Contract<'_>,
    geometry: &[GeometryCut],
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    work(1)?;
    let schedule = retained.schedule();
    let [frame, task, value, slot, _, public, ..] = schedule.machine;
    let convert = |size| u64::try_from(size).map_err(|_| error());
    let (frame, task, value, slot, public) = (
        convert(frame)?,
        convert(task)?,
        convert(value)?,
        convert(slot)?,
        convert(public)?,
    );
    if (frame, task, value, slot, public) != (88, 136, 48, 64, 24) {
        return Err(error());
    }
    let before = frame + 3 * task + slot;
    let after_frame = before + frame;
    let after_return_queue = after_frame + task;
    let first_child_queue = after_return_queue + task;
    let children_enqueued = first_child_queue + task;
    let left_value = children_enqueued + value;
    let both_values = left_value + value;
    let record_value = both_values + 2 * public;
    work(9)?;
    let expected = [
        (ENTRY, Publication::Frame, 0, before, after_frame, true),
        (
            RET,
            Publication::Task,
            0,
            after_frame,
            after_return_queue,
            true,
        ),
        (
            RECORD,
            Publication::Task,
            0,
            after_return_queue,
            first_child_queue,
            true,
        ),
        (
            RECORD,
            Publication::Task,
            1,
            first_child_queue,
            children_enqueued,
            true,
        ),
        (
            LEFT,
            Publication::Value,
            0,
            children_enqueued,
            left_value,
            true,
        ),
        (X, Publication::Value, 0, left_value, both_values, true),
        (
            RECORD,
            Publication::PublicField,
            2,
            both_values,
            record_value,
            false,
        ),
        (
            RECORD,
            Publication::Value,
            3,
            both_values,
            record_value,
            true,
        ),
        (RET, Publication::Value, 1, both_values, record_value, true),
    ];
    let actual = geometry.get(5..14).ok_or_else(error)?;
    work(actual.len() * 2)?;
    if actual
        .iter()
        .map(|cut| {
            (
                cut.operation,
                cut.publication,
                cut.cut_ordinal,
                cut.current_bytes,
                cut.prospective_bytes,
                cut.retained,
            )
        })
        .ne(expected)
        || actual
            .iter()
            .any(|cut| cut.occurrence != 1 || !cut.succeeded)
    {
        return Err(error());
    }
    Ok(())
}

fn no_slot_fields(row: &TemplateStep) -> bool {
    row.source_slot.is_none()
        && row.destination_slot.is_none()
        && row.transfer.is_none()
        && row.slot_action.is_none()
        && (row.mask_before, row.mask_after, row.detail) == (0, 0, 0)
}

fn initializer_record_exit(
    exit: Option<&LifetimeExit>,
    path: LifetimePath,
    operation: usize,
    kind: LifetimeExitKind,
) -> bool {
    exit.is_some_and(|e| (e.path, e.operation, e.kind) == (path, operation, kind))
}

enum ExpectedLane {
    Leaf(O),
    Pair(O, O),
    Triple(O, O, O),
}

impl ExpectedLane {
    fn matches(&self, operand: &O, work: SourceWork<'_>) -> Result<bool, ExecutionError> {
        use ExpectedLane::{Leaf, Pair, Triple};
        work(1)?;
        match (self, operand) {
            (Leaf(expected), actual) => Ok(expected == actual),
            (Pair(e0, e1), O::Pack32(a0, a1)) => {
                work(2)?;
                Ok(e0 == a0.as_ref() && e1 == a1.as_ref())
            }
            (Triple(e0, e1, e2), O::Pack32_16_16(a0, a1, a2)) => {
                work(3)?;
                Ok(e0 == a0.as_ref() && e1 == a1.as_ref() && e2 == a2.as_ref())
            }
            _ => Ok(false),
        }
    }
}

/// Validate the detached local templates without reusing their builder. Row
/// selection follows original Return, RecordConstruct and formed-literal
/// roles. The graph colors at this boundary come from the previously checked
/// original-source key order and the independent occupancy pairs.
fn check_facts(
    facts: &[(usize, OperationFacts); 5],
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    use CutKind::{CallDepth, ExpressionDepth, Fuel, LogicalStorage};
    use ExpectedLane::{Leaf, Pair, Triple};
    use LifetimeExitKind::{RetainedAtTerminal, Transferred, Vacant};
    use LifetimePath::{ConfiguredLimit, Normal};

    work(facts.len())?;
    if facts.each_ref().map(|entry| entry.0) != [ENTRY, RET, RECORD, LEFT, X] {
        return Err(error());
    }
    let (held, builder, left, x) = (1_u16, 0_u16, 2_u16, 3_u16);
    let no_operand = u16::MAX;
    let owned = |slot, action: u64| u64::from(slot) | (action << 16);
    let bit = |slot, half| O::ValueBits { slot, half };
    // Fixed independent descriptors and their eight expected lifetime exits.
    work(3 + 8)?;
    let slots = [
        (
            2,
            RECORD,
            SlotRole::RecordBuild,
            SlotValueKind::State,
            STATE,
            builder,
            [
                (Normal, RET, Transferred),
                (ConfiguredLimit, RECORD, RetainedAtTerminal),
                (ConfiguredLimit, RET, RetainedAtTerminal),
            ]
            .as_slice(),
        ),
        (
            3,
            LEFT,
            SlotRole::Expression,
            SlotValueKind::Range,
            1,
            left,
            [
                (Normal, RECORD, Vacant),
                (ConfiguredLimit, X, RetainedAtTerminal),
                (ConfiguredLimit, RECORD, RetainedAtTerminal),
            ]
            .as_slice(),
        ),
        (
            4,
            X,
            SlotRole::Expression,
            SlotValueKind::Range,
            0,
            x,
            [
                (Normal, RECORD, Vacant),
                (ConfiguredLimit, RECORD, RetainedAtTerminal),
            ]
            .as_slice(),
        ),
    ];
    if !facts[0].1.slots.is_empty() || !facts[1].1.slots.is_empty() {
        return Err(error());
    }
    for (index, operation, role, value_kind, nominal_type, color, exits) in slots {
        work(1 + exits.len())?;
        let [slot] = facts[index].1.slots.as_slice() else {
            return Err(error());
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
            operation as u32,
            SEED,
            value_kind,
            nominal_type,
            ActivationSource::Current,
            GenerationRule::FirstForSemanticIdentity,
            color,
        ) || slot.exits.len() != exits.len()
            || exits.iter().enumerate().any(|(i, &(path, op, kind))| {
                !initializer_record_exit(slot.exits.get(i), path, op, kind)
            })
        {
            return Err(error());
        }
    }

    // The fixed signature arrays contain 2, 4, 7, 14 and 5 records.
    work(2 + 4 + 7 + 14 + 5)?;
    let sig = |kind, condition| (kind, condition, None);
    let cut_at = |kind, condition| (Cut, condition, Some(kind));
    let common = [cut_at(Fuel, Always), sig(OpReached, Always)];
    let entry_suffix = [
        cut_at(CallDepth, Always),
        cut_at(LogicalStorage, Always),
        sig(ActivationEnter, OnSuccess),
        sig(OpComplete, OnSuccess),
    ];
    let ret_suffix = [
        cut_at(LogicalStorage, OnGrowth),
        sig(OpSuspend, OnSuccess),
        cut_at(LogicalStorage, OnSuccess),
        sig(SlotWrite, OnSuccess),
        sig(SlotTransfer, OnMove),
        sig(ActivationLeave, OnSuccess),
        sig(OpComplete, OnSuccess),
    ];
    let record_suffix = [
        cut_at(ExpressionDepth, Always),
        cut_at(LogicalStorage, OnGrowth),
        cut_at(LogicalStorage, OnGrowth),
        sig(OpSuspend, OnSuccess),
        sig(OpSuspend, OnSuccess),
        cut_at(LogicalStorage, OnSuccess),
        sig(SlotWrite, OnSuccess),
        sig(SlotWrite, OnSuccess),
        sig(SlotWrite, OnSuccess),
        sig(SlotWrite, OnSuccess),
        sig(SlotWrite, OnSuccess),
        cut_at(LogicalStorage, OnSuccess),
        sig(SlotWrite, OnSuccess),
        sig(OpComplete, OnSuccess),
    ];
    let literal_suffix = [
        cut_at(ExpressionDepth, Always),
        cut_at(LogicalStorage, Always),
        sig(SlotWrite, OnSuccess),
        sig(SlotWrite, OnSuccess),
        sig(OpComplete, OnSuccess),
    ];

    for (((operation, facts), (depth, parent, ordinal, arity, color)), signature) in facts
        .iter()
        .zip([
            (0, CALL, no_operand, 0_u16, held),
            (0, ENTRY, no_operand, 0, held),
            (1, RET, 0, 1, builder),
            (2, RECORD, 0, 2, left),
            (2, RECORD, 1, 2, x),
        ])
        .zip([
            entry_suffix.as_slice(),
            &ret_suffix,
            &record_suffix,
            &literal_suffix,
            &literal_suffix,
        ])
    {
        work(1)?;
        let operation = *operation;
        if facts.template.len() != common.len() + signature.len() {
            return Err(error());
        }
        work(facts.template.len())?;
        if (
            facts.fuel_charge,
            facts.structural_depth,
            facts.continuation,
            facts.responsibility,
        ) != (1, depth, Some(parent), Responsibility::Generated)
            || facts
                .template
                .iter()
                .map(|r| (r.kind, r.condition, r.cut))
                .ne(common.into_iter().chain(signature.iter().copied()))
        {
            return Err(error());
        }
        for (i, row) in facts.template.iter().enumerate() {
            work(1)?;
            let final_row = i + 1 == facts.template.len();
            let continue_to = if final_row {
                ExitTarget::Return
            } else {
                ExitTarget::Continue(i + 1)
            };
            let failure = match i {
                0 => ExitTarget::Continue(1),
                1 => ExitTarget::LimitUnwind,
                _ if row.kind == Cut => ExitTarget::LimitUnwind,
                _ => continue_to,
            };
            let expected_activation =
                if (operation == ENTRY && i < 5) || (operation == RET && (i == 5 || i == 7)) {
                    O::ParentActivationId
                } else {
                    O::ActivationId
                };
            if (
                row.success_target,
                row.failure_target,
                &row.activation,
                row.growth_component,
            ) != (
                continue_to,
                failure,
                &expected_activation,
                (row.condition == OnGrowth).then_some(0),
            ) || (row.kind != OpComplete && row.completion.is_some())
                || (row.kind != OpSuspend
                    && (row.child.is_some() || row.suspension_reason.is_some()))
                || (!matches!(row.kind, SlotWrite | SlotTransfer) && !no_slot_fields(row))
            {
                return Err(error());
            }
            let actual = [&row.subject, &row.payload0, &row.payload1];
            let expected = match row.kind {
                Cut => {
                    let (tag, _, before, after) = cut_lanes(row.cut.ok_or_else(error)?);
                    [Leaf(c(tag)), Leaf(before), Leaf(after)]
                }
                OpReached => [
                    Leaf(O::WorkId),
                    Triple(O::ParentWorkId, c(u64::from(ordinal)), c(u64::from(arity))),
                    Pair(O::ContinuationOperation, O::ProducerOperation),
                ],
                OpSuspend => {
                    let child = match (operation, i) {
                        (RET, 3) => RECORD,
                        (RECORD, 5) => LEFT,
                        (RECORD, 6) => X,
                        _ => return Err(error()),
                    };
                    if (row.child, row.suspension_reason)
                        != (Some(child), Some(SuspensionReason::Child))
                    {
                        return Err(error());
                    }
                    [
                        Leaf(O::WorkId),
                        Pair(O::ChildWorkId, c(child as u64)),
                        Pair(c(operation as u64), c(1)),
                    ]
                }
                OpComplete => {
                    if row.completion
                        != Some(Completion {
                            disposition: CompletionDisposition::Value,
                            result_slot: Some(color),
                            target: CompletionTarget::ResumeParent {
                                parent_operation: parent as u32,
                            },
                        })
                    {
                        return Err(error());
                    }
                    [
                        Leaf(O::WorkId),
                        Pair(c(1), c(color.into())),
                        Pair(O::ParentWorkId, c(parent as u64)),
                    ]
                }
                ActivationEnter => [
                    Leaf(O::ActivationId),
                    Pair(c(0), c(CALL as u64)),
                    Triple(c(CALL as u64), c(0), c(held.into())),
                ],
                ActivationLeave => [
                    Leaf(O::ActivationId),
                    Pair(c(RET as u64), c(CALL as u64)),
                    Pair(c(held.into()), c(1)),
                ],
                SlotWrite | SlotTransfer => {
                    let (source, destination, transfer, action, mask0, mask1, detail, lanes) =
                        match (operation, i) {
                            (RET, 5) => (
                                None,
                                Some(held),
                                None,
                                Some(SlotAction::Reserve),
                                0,
                                0,
                                0,
                                [
                                    Leaf(c(owned(held, 1))),
                                    Triple(O::NextSlotGeneration(held), c(6), c(1)),
                                    Pair(c(CALL as u64), c(u64::from(STATE))),
                                ],
                            ),
                            (RET, 6) => (
                                Some(builder),
                                Some(held),
                                Some(Transfer::Move),
                                None,
                                0,
                                0,
                                0,
                                [
                                    Leaf(c(u64::from(builder) | (u64::from(held) << 16))),
                                    Pair(O::SlotGeneration(builder), O::SlotGeneration(held)),
                                    Pair(O::ParentActivationId, c(2)),
                                ],
                            ),
                            (RECORD, 8) => (
                                None,
                                Some(builder),
                                None,
                                Some(SlotAction::Reserve),
                                0,
                                0,
                                0,
                                [
                                    Leaf(c(owned(builder, 1))),
                                    Triple(O::NextSlotGeneration(builder), c(4), c(1)),
                                    Pair(c(RECORD as u64), c(u64::from(STATE))),
                                ],
                            ),
                            (RECORD, 9) => (
                                Some(left),
                                Some(builder),
                                None,
                                Some(SlotAction::Partial),
                                0,
                                2,
                                1,
                                [Leaf(c(owned(builder, 2))), Leaf(c(0)), Leaf(bit(left, 0))],
                            ),
                            (RECORD, 10) => (
                                Some(left),
                                None,
                                None,
                                Some(SlotAction::Vacate),
                                0,
                                0,
                                0,
                                [Leaf(c(owned(left, 4))), Leaf(c(0)), Leaf(c(0))],
                            ),
                            (RECORD, 11) => (
                                Some(x),
                                Some(builder),
                                None,
                                Some(SlotAction::Partial),
                                2,
                                3,
                                0,
                                [
                                    Leaf(c(owned(builder, 2))),
                                    Leaf(bit(x, 0)),
                                    Leaf(bit(builder, 1)),
                                ],
                            ),
                            (RECORD, 12) => (
                                Some(x),
                                None,
                                None,
                                Some(SlotAction::Vacate),
                                0,
                                0,
                                0,
                                [Leaf(c(owned(x, 4))), Leaf(c(0)), Leaf(c(0))],
                            ),
                            (RECORD, 14) => (
                                None,
                                Some(builder),
                                None,
                                Some(SlotAction::Available),
                                3,
                                3,
                                0,
                                [
                                    Leaf(c(owned(builder, 3))),
                                    Leaf(bit(builder, 0)),
                                    Leaf(bit(builder, 1)),
                                ],
                            ),
                            (leaf @ (LEFT | X), 4) => (
                                None,
                                Some(color),
                                None,
                                Some(SlotAction::Reserve),
                                0,
                                0,
                                0,
                                [
                                    Leaf(c(owned(color, 1))),
                                    Triple(O::NextSlotGeneration(color), c(3), c(1)),
                                    Pair(c(leaf as u64), c(u64::from(leaf == LEFT))),
                                ],
                            ),
                            (leaf @ (LEFT | X), 5) => (
                                None,
                                Some(color),
                                None,
                                Some(SlotAction::Available),
                                0,
                                0,
                                0,
                                [
                                    Leaf(c(owned(color, 3))),
                                    Leaf(c(if leaf == LEFT { 64 } else { 10 })),
                                    Leaf(c(0)),
                                ],
                            ),
                            _ => return Err(error()),
                        };
                    if (
                        row.source_slot,
                        row.destination_slot,
                        row.transfer,
                        row.slot_action,
                        row.mask_before,
                        row.mask_after,
                        row.detail,
                    ) != (source, destination, transfer, action, mask0, mask1, detail)
                    {
                        return Err(error());
                    }
                    lanes
                }
                _ => return Err(error()),
            };
            for (operand, lane) in actual.into_iter().zip(expected) {
                if !lane.matches(operand, work)? {
                    return Err(error());
                }
            }
        }
    }
    Ok(())
}

fn check_suffixes(
    plan: &NativePlanV1<'_>,
    proposed: &[LimitSuffix],
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    use CutKind::{CallDepth, ExpressionDepth, Fuel, LogicalStorage};
    // This index and ordinal census is a second enumeration from the original
    // operation shape: Return has one prior optional growth, RecordConstruct
    // has two, and its leaves and seed Entry each own a single storage cut.
    work(18)?;
    let expected = [
        (ENTRY, 0, Fuel, None),
        (ENTRY, 2, CallDepth, None),
        (ENTRY, 3, LogicalStorage, Some(0)),
        (RET, 0, Fuel, None),
        (RET, 2, LogicalStorage, Some(0)),
        (RET, 4, LogicalStorage, None),
        (RECORD, 0, Fuel, None),
        (RECORD, 2, ExpressionDepth, None),
        (RECORD, 3, LogicalStorage, Some(0)),
        (RECORD, 4, LogicalStorage, None),
        (RECORD, 7, LogicalStorage, None),
        (RECORD, 13, LogicalStorage, None),
        (LEFT, 0, Fuel, None),
        (LEFT, 2, ExpressionDepth, None),
        (LEFT, 3, LogicalStorage, Some(0)),
        (X, 0, Fuel, None),
        (X, 2, ExpressionDepth, None),
        (X, 3, LogicalStorage, Some(0)),
    ];
    work(1)?;
    if proposed.len() != expected.len() {
        return Err(suffix_error());
    }
    work(proposed.len())?;
    if proposed
        .iter()
        .map(|s| (s.operation, s.cut_template_index, s.cut, s.storage_ordinal))
        .ne(expected)
    {
        return Err(suffix_error());
    }
    // Resolve nearest live ancestors independently from the original FA3
    // relationships already rederived and verified in check_source. A failed
    // seed Entry has not opened its own activation or acquired a hold.
    for suffix in proposed {
        work(1)?;
        let operation = suffix.operation;
        let mut owner = operation;
        let mut parents = [None; 2];
        for _ in 0..6 {
            let mut parent = None;
            for relationship in &plan.relationships {
                work(1)?;
                if relationship.operation as usize == owner {
                    let next = relationship.parent_operation;
                    if parent
                        .replace(next)
                        .is_some_and(|previous| previous != next)
                    {
                        return Err(suffix_error());
                    }
                }
            }
            work(1)?;
            let parent = parent.ok_or_else(suffix_error)?;
            if parent == NO_OPERATION {
                break;
            }
            owner = parent as usize;
            let op = plan.operations.get(owner).ok_or_else(suffix_error)?;
            let index = match op.function {
                SEED => 0,
                COMPUTE => 1,
                _ => return Err(suffix_error()),
            };
            parents[index].get_or_insert(owner);
        }
        if owner != 0 {
            return Err(suffix_error());
        }
        let callee = operation != ENTRY;
        let [seed_ancestor, root_ancestor] = parents;
        let root_ancestor = root_ancestor.ok_or_else(suffix_error)?;
        if root_ancestor != CALL || callee != seed_ancestor.is_some() {
            return Err(suffix_error());
        }
        let [stop, leaves @ .., terminal] = suffix.steps.as_slice() else {
            return Err(suffix_error());
        };
        if leaves.len() != 1 + usize::from(callee) {
            return Err(suffix_error());
        }
        work(suffix.steps.len())?;
        if suffix.steps.iter().enumerate().any(|(i, row)| {
            row.condition != OnFailure
                || !no_slot_fields(row)
                || row.completion.is_some()
                || row.child.is_some()
                || row.suspension_reason.is_some()
                || row.growth_component.is_some()
                || row.failure_target != ExitTarget::LimitUnwind
                || row.success_target
                    != if i + 1 == suffix.steps.len() {
                        ExitTarget::LimitUnwind
                    } else {
                        ExitTarget::Continue(i + 1)
                    }
        }) {
            return Err(suffix_error());
        }
        let (tag, primary, before, after) = cut_lanes(suffix.cut);
        let stop_activation = if callee {
            O::ActivationId
        } else {
            O::ParentActivationId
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
        ) || suffix.primary != primary
            || (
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
                &c(u64::from(primary)),
                &O::CurrentFuel,
                &O::StorageHighWater,
            )
        {
            return Err(suffix_error());
        }
        let expected_interleaving = seed_ancestor
            .into_iter()
            .map(|ancestor| (ancestor, O::ActivationId, O::ParentActivationId))
            .chain(std::iter::once((
                root_ancestor,
                O::ParentActivationId,
                c(0),
            )));
        for (row, (ancestor, subject, activation)) in leaves.iter().zip(expected_interleaving) {
            work(1)?;
            if (row.kind, row.cut, &row.activation, &row.subject)
                != (ActivationLeave, None, &activation, &subject)
                || !ExpectedLane::Pair(c(operation as u64), c(ancestor as u64))
                    .matches(&row.payload0, work)?
                || !ExpectedLane::Pair(c(u64::from(NO_OPERATION)), c(3))
                    .matches(&row.payload1, work)?
            {
                return Err(suffix_error());
            }
        }
    }
    Ok(())
}

/// Produce local facts only after independent retained-source, geometry,
/// sequence and suffix checks. The caller must still reconcile observed and
/// replayed work/slot chronology for the seam before installing them.
pub(in crate::execution::native) fn propose(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<SeedOperations, ExecutionError> {
    check_source(plan, retained)?;
    check_geometry(plan, retained)?;
    build_checked(plan, &mut TemplateAssembly::Retained, propose_colors()?)
}

/// Construct the five seed-callee facts inside the existing admitted plan
/// owner's scope. The caller holds the independently validated structure,
/// CFG, relationships, source-derived early colors and seed geometry.
pub(super) fn propose_accounted(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
    colors: [u16; 5],
    geometry: &[GeometryCut],
) -> Result<SeedOperations, ExecutionError> {
    let TemplateAssembly::Accounted { attempt, cleanup } = &*assembly else {
        return Err(error());
    };
    attempt.require_executable(plan.executable)?;
    cleanup.require_attempt(attempt)?;
    {
        let work = |units| assembly.work(units);
        check_seed_source(plan, retained, &work)?;
        let shape = super::super::compute_plan::structure_from_source(plan, &work)?;
        let occurrences = super::super::compute_plan::occurrences_from_source(plan, &shape, &work)?;
        let hold = validate::hold_static_association_from_source(plan, CALL, &work)?;
        work(5)?;
        if occurrences.by_operation[ENTRY..=X] != [1; 5]
            || (hold.call, hold.entry, hold.return_operation, hold.arguments)
                != (CALL as u32, ENTRY as u32, RET as u32, 0)
        {
            return Err(hold_error());
        }
        check_geometry_rows(retained, geometry, &work)?;
    }
    build_checked(plan, assembly, colors)
}

fn build_checked(
    plan: &NativePlanV1<'_>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
    colors: [u16; 5],
) -> Result<SeedOperations, ExecutionError> {
    assembly.work(5)?;
    if colors != [0, 1, 0, 2, 3] {
        return Err(hold_error());
    }
    let facts = build(assembly, colors)?;
    let suffixes = build_suffixes(assembly, &facts)?;
    let work = |units| assembly.work(units);
    check_facts(&facts, &work)?;
    check_suffixes(plan, &suffixes, &work)?;
    Ok(SeedOperations { facts, suffixes })
}

#[test]
fn seed_custody_source_facts_rejects_wrong_constructor_return_and_limit_order() {
    use super::super::{admit, fixture::Fixture};
    use super::pack32;
    let no_work = &|_| Ok(());

    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let retained = admit::admit(&fixture, COMPUTE).unwrap();
    let plan = super::lower(&fixture, &retained).unwrap();
    let SeedOperations { facts, suffixes } = propose(&plan, &retained).unwrap();
    assert_eq!(
        facts.each_ref().map(|(_, f)| f.template.len()),
        [6, 9, 16, 7, 7]
    );
    assert_eq!(suffixes.len(), 18);
    let mut wrong = facts.clone();
    wrong[1].1.template[3].payload0 = pack32(O::ParentWorkId, c(RECORD as u64));
    assert_eq!(check_facts(&wrong, no_work).unwrap_err(), error());
    let mut wrong = facts.clone();
    wrong[1].1.template[5].payload0 = O::Pack32_16_16(
        Box::new(O::SlotGeneration(1)),
        Box::new(c(6)),
        Box::new(c(1)),
    );
    assert_eq!(check_facts(&wrong, no_work).unwrap_err(), error());
    let mut wrong = facts.clone();
    wrong[2].1.template.swap(9, 10);
    assert_eq!(check_facts(&wrong, no_work).unwrap_err(), error());
    let mut wrong = facts.clone();
    wrong[2].1.template.swap(13, 14);
    assert_eq!(check_facts(&wrong, no_work).unwrap_err(), error());
    let mut wrong = facts.clone();
    wrong[3].1.slots[0].exits.retain(|exit| exit.operation != X);
    assert_eq!(check_facts(&wrong, no_work).unwrap_err(), error());

    let mut wrong = suffixes.clone();
    wrong[0]
        .steps
        .insert(1, facts[0].1.template.last().unwrap().clone());
    assert_eq!(
        check_suffixes(&plan, &wrong, no_work).unwrap_err(),
        suffix_error()
    );
    let mut wrong = suffixes.clone();
    let record_publish = wrong
        .iter_mut()
        .find(|s| s.operation == RECORD && s.cut_template_index == 13)
        .unwrap();
    record_publish.steps.swap(1, 2);
    assert_eq!(
        check_suffixes(&plan, &wrong, no_work).unwrap_err(),
        suffix_error()
    );
    let mut wrong = suffixes.clone();
    wrong[5].steps.pop();
    assert_eq!(
        check_suffixes(&plan, &wrong, no_work).unwrap_err(),
        suffix_error()
    );

    eprintln!("compute seed sources 30–34: 45 exact local template rows and 18 checked first-failed suffix shapes");
}
