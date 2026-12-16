//! Original-MIR checks of a compute step call through its queued Drive.

use super::super::contract::{Contract, Role};
use super::super::ExecutionError;
use super::accounted_machine_callee::{CalleeGate, CalleeValue};
use super::accounted_machine_commit_check::CommitDestination;
use super::accounted_machine_first_next::{
    FirstNext, FirstNextPhase, FirstNextSlot, FirstNextState,
};
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::accounted_machine_reused_next::{ReusePhase, ReusedNext};
use super::accounted_machine_step_entry::{
    ReusedEntryPop, StepEntry, StepEntryPhase, StepEntryRow, StepEntryState, StepFrame,
};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::hir::{ExprKind, ExprType, FunctionId, ParameterType, Place, TypedExpr, ValueType};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original first step entry")
}

fn equal<T: PartialEq>(
    attempt: &Attempt<'_>,
    actual: T,
    expected: T,
) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if actual == expected {
        Ok(())
    } else {
        Err(mismatch())
    }
}

fn root_site(
    attempt: &Attempt<'_>,
    contract: &Contract<'_>,
    block: BasicBlockId,
    span: Span,
    expression: Option<&TypedExpr>,
) -> Result<u32, ExecutionError> {
    let mut expression_ordinal = None;
    if let Some(expression) = expression {
        for &(candidate, ordinal) in contract.expressions() {
            attempt.work(1)?;
            if std::ptr::eq(candidate, expression) {
                equal(attempt, expression_ordinal.replace(ordinal), None)?;
            }
        }
        attempt.work(1)?;
        if expression_ordinal.is_none() {
            return Err(mismatch());
        }
    }
    let role = if expression_ordinal.is_some() {
        Role::Expression
    } else {
        Role::Statement
    };
    let mut found = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if (
            site.function,
            site.block,
            site.statement,
            site.role,
            site.origin,
        ) != (attempt.root(), block, 0, role, span)
            || expression_ordinal.is_some_and(|ordinal| site.ordinal != ordinal)
        {
            continue;
        }
        equal(attempt, found.replace(site.ordinal), None)?;
    }
    found
        .ok_or_else(mismatch)?
        .checked_add(1)
        .and_then(|id| u32::try_from(id).ok())
        .ok_or_else(mismatch)
}

fn callee_entry(
    attempt: &Attempt<'_>,
    contract: &Contract<'_>,
    function: FunctionId,
) -> Result<u32, ExecutionError> {
    let mut position = None;
    for (index, &id) in contract.functions().iter().enumerate() {
        attempt.work(1)?;
        if id == function {
            equal(attempt, position.replace(index), None)?;
        }
    }
    let mut first = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function == function {
            first = Some(first.map_or(site.ordinal, |old: usize| old.min(site.ordinal)));
        }
    }
    first
        .ok_or_else(mismatch)?
        .checked_add(position.ok_or_else(mismatch)?)
        .and_then(|id| u32::try_from(id).ok())
        .ok_or_else(mismatch)
}

struct Source {
    origin: Origin,
    body: BasicBlockId,
    continuing: NextTask,
    commit: NextTask,
    call: NextTask,
    argument: NextTask,
    invoke: NextTask,
    drive: NextTask,
    frame: StepFrame,
    argument_value: CalleeValue,
    fuel: u64,
    storage: u64,
    prospective: u64,
}

fn source(
    admitted: &AdmittedAttempt<'_, '_>,
    start: FirstNextState,
    callee_frame: u32,
) -> Result<Source, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let executable = contract.executable;
    let root = attempt.root();
    equal(attempt, root, FunctionId(2))?;
    equal(attempt, contract.functions().first().copied(), Some(root))?;
    let mir = executable.function_with_work(root, || attempt.work(1))?;
    equal(
        attempt,
        (mir.cleanup.is_none(), mir.temporaries.is_none()),
        (true, true),
    )?;
    attempt.work(1)?;
    let entry = mir.block(mir.entry());
    let [Statement::Let { local: owner, .. }] = entry.statements() else {
        return Err(mismatch());
    };
    let Terminator::Goto { target: header } = entry.terminator() else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let header = mir.block(*header);
    let Terminator::Branch {
        then_target: body, ..
    } = header.terminator()
    else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = mir.block(*body).statements()
    else {
        return Err(mismatch());
    };
    equal(
        attempt,
        (*body, *local, start.local_state),
        (
            start.machine.block,
            start.local,
            FirstNextSlot::Uninitialized,
        ),
    )?;
    equal(attempt, *local != *owner, true)?;
    attempt.work(1)?;
    let ExprKind::Call {
        function,
        arguments,
    } = &initializer.kind
    else {
        return Err(mismatch());
    };
    let [argument] = arguments.as_slice() else {
        return Err(mismatch());
    };
    let (
        ExprKind::CopyFieldRead {
            owner: source,
            record,
            field,
        },
        ExprType::Range(ty),
    ) = (&argument.kind, argument.ty)
    else {
        return Err(mismatch());
    };
    equal(attempt, *source, Place::Local(*owner))?;
    attempt.work(1)?;
    let declaration = executable
        .program
        .fields()
        .get(field.0)
        .ok_or_else(mismatch)?;
    equal(
        attempt,
        (declaration.id, declaration.record, declaration.ty),
        (*field, *record, ValueType::Range(ty)),
    )?;
    let CalleeValue::Record(slot_record, fields) = start.machine.slot_value else {
        return Err(mismatch());
    };
    equal(attempt, slot_record, *record)?;
    // The preceding prefix independently checked the record and selected
    // loop edge. Bind the read to the original field and nominal range.
    let mut value = None;
    for (id, nominal, number) in fields {
        attempt.work(1)?;
        if id == *field {
            equal(attempt, nominal, ty)?;
            equal(attempt, value.replace(number), None)?;
        }
    }
    let value = value.ok_or_else(mismatch)?;
    attempt.work(1)?;
    let range = executable.program.ranges().get(ty.0).ok_or_else(mismatch)?;
    equal(attempt, range.id, ty)?;
    equal(attempt, (range.min..=range.max).contains(&value), true)?;
    attempt.work(1)?;
    let callee = executable
        .program
        .functions()
        .get(function.0)
        .and_then(crate::hir::Function::as_ordinary)
        .ok_or_else(mismatch)?;
    equal(attempt, callee.id, *function)?;
    let [parameter] = callee.parameters.as_slice() else {
        return Err(mismatch());
    };
    equal(attempt, callee.return_type, Some(ValueType::Range(ty)))?;
    equal(attempt, initializer.ty, ExprType::Range(ty))?;
    attempt.work(1)?;
    let definition = executable
        .program
        .parameters()
        .get(parameter.0)
        .ok_or_else(mismatch)?;
    equal(
        attempt,
        (definition.id, definition.function, definition.ty),
        (
            *parameter,
            *function,
            ParameterType::Value(ValueType::Range(ty)),
        ),
    )?;
    for operation in &executable.program.resources.operations {
        attempt.work(1)?;
        if operation.function == *function {
            return Err(mismatch());
        }
    }
    let callee_mir = executable.function_with_work(*function, || attempt.work(1))?;
    equal(
        attempt,
        (
            callee_mir.cleanup.is_none(),
            callee_mir.temporaries.is_none(),
        ),
        (true, true),
    )?;
    equal(attempt, callee_mir.blocks().len(), 1)?;
    attempt.work(1)?;
    let callee_body = callee_mir.block(callee_mir.entry());
    equal(attempt, callee_body.statements().is_empty(), true)?;
    equal(
        attempt,
        matches!(callee_body.terminator(), Terminator::Return { value }
        if value.ty == ExprType::Range(ty)),
        true,
    )?;
    let origin = Origin {
        span: *span,
        kind: OriginKind::Statement,
    };
    let task = |kind, frame, operation, expression, depth, payload| NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        kind,
        frame,
        operation,
        nominal_ordinal: None,
        origin: *span,
        expression,
        depth,
        payload,
    };
    let let_op = root_site(attempt, contract, *body, *span, None)?;
    let call_op = root_site(
        attempt,
        contract,
        *body,
        initializer.span,
        Some(initializer),
    )?;
    let arg_op = root_site(attempt, contract, *body, argument.span, Some(argument))?;
    let entry_op = callee_entry(attempt, contract, *function)?;
    let destination = CommitDestination {
        function: root,
        block: *body,
        statement: 0,
        origin,
        frame: 0,
        local: *local,
        continuation_block: *body,
        continuation_statement: 1,
    };
    let continuing = task(NextTaskKind::Drive, 0, let_op, None, 0, NextPayload::None);
    let commit = task(
        NextTaskKind::Commit,
        0,
        let_op,
        None,
        0,
        NextPayload::Commit(destination),
    );
    let call = task(
        NextTaskKind::Eval,
        0,
        call_op,
        Some(initializer.span),
        1,
        NextPayload::None,
    );
    let argument = task(
        NextTaskKind::Eval,
        0,
        arg_op,
        Some(argument.span),
        2,
        NextPayload::None,
    );
    let invoke = task(
        NextTaskKind::Invoke,
        0,
        call_op,
        Some(initializer.span),
        0,
        NextPayload::Invoke {
            function: *function,
            arguments: 1,
        },
    );
    let frame = StepFrame {
        frame: callee_frame,
        function: *function,
        block: callee_mir.entry(),
        parameter: *parameter,
        parameter_capacity: 1,
        parameter_value: None,
    };
    let drive = task(
        NextTaskKind::Drive,
        frame.frame,
        entry_op,
        None,
        0,
        NextPayload::None,
    );
    let units = contract.schedule().machine;
    let mut storage = 0_u64;
    for (index, capacity) in [(0, 2_u64), (1, 6), (2, 2), (3, 2), (5, 2)] {
        attempt.work(1)?;
        let unit = u64::try_from(units[index]).map_err(|_| mismatch())?;
        storage = storage
            .checked_add(unit.checked_mul(capacity).ok_or_else(mismatch)?)
            .ok_or_else(mismatch)?;
    }
    let parameter_bytes = u64::try_from(units[3]).map_err(|_| mismatch())?;
    let prospective = storage.checked_add(parameter_bytes).ok_or_else(mismatch)?;
    Ok(Source {
        origin,
        body: *body,
        continuing,
        commit,
        call,
        argument,
        invoke,
        drive,
        frame,
        argument_value: CalleeValue::Range(ty, value),
        fuel: contract.schema().fuel_unit(),
        storage,
        prospective,
    })
}

/// Expected predecessor states for the two continuation pops after the
/// inherited initializer fuel gate, reconstructed from original MIR.
pub(super) struct ReusedGuard {
    before_argument: StepEntryState,
    before_invoke: StepEntryState,
}

impl ReusedGuard {
    pub(super) fn check(
        &self,
        attempt: &Attempt<'_>,
        pop: ReusedEntryPop,
        proposed: &StepEntryState,
    ) -> Result<(), ExecutionError> {
        let expected = match pop {
            ReusedEntryPop::Argument => &self.before_argument,
            ReusedEntryPop::Invoke => &self.before_invoke,
        };
        equal(attempt, proposed, expected)
    }
}

pub(super) fn reused_guard(
    admitted: &AdmittedAttempt<'_, '_>,
    next: FirstNextState,
    frame: u32,
    fueled_call: NextTask,
) -> Result<ReusedGuard, ExecutionError> {
    let attempt = admitted.attempt();
    let source = source(admitted, next, frame)?;
    equal(attempt, source.call, fueled_call)?;
    equal(
        attempt,
        next.machine.machine.queue,
        [
            Some(source.continuing),
            Some(source.commit),
            None,
            None,
            None,
            None,
        ],
    )?;
    let mut before_argument = StepEntryState {
        next,
        frame: None,
        argument_completion: false,
    };
    let queue = &mut before_argument.next.machine.machine;
    queue.queue[2] = Some(source.invoke);
    queue.queue[3] = Some(source.argument);
    queue.queue_len = 4;
    let mut before_invoke = before_argument;
    let stack = &mut before_invoke.next.machine.machine;
    stack.queue[3] = None;
    stack.queue_len = 3;
    stack.values = [Some(source.argument_value), None];
    stack.values_len = 1;
    advance_fuel(&mut before_invoke, source.fuel)?;
    Ok(ReusedGuard {
        before_argument,
        before_invoke,
    })
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    first: &FirstNext,
    proposal: &StepEntry,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    first.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    proposal.require(admitted)?;
    attempt.require_executable(admitted.contract().executable)?;
    (|| {
        attempt.work(1)?;
        let endpoint = first.rows.last().ok_or_else(mismatch)?;
        equal(attempt, endpoint.phase, FirstNextPhase::QueueInitializer)?;
        equal(attempt, proposal.occurrence(), 1)?;
        // Root 0 remains live. The earlier seed call used and retired frame 1.
        validate_inner(admitted, endpoint.after, 2, None, &proposal.rows)
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) fn validate_reused(
    admitted: &AdmittedAttempt<'_, '_>,
    reused: &ReusedNext,
    previous: &StepEntry,
    proposal: &StepEntry,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    reused.require(admitted)?;
    previous.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    proposal.require(admitted)?;
    attempt.require_executable(admitted.contract().executable)?;
    (|| {
        attempt.work(1)?;
        let initializer = reused.rows.last().ok_or_else(mismatch)?;
        equal(attempt, initializer.phase, ReusePhase::InitializerFuel)?;
        let old = initializer.before.vacancy.ok_or_else(mismatch)?;
        equal(attempt, old.occurrence, reused.predecessor())?;
        equal(attempt, old.occurrence, previous.occurrence())?;
        equal(attempt, initializer.after.vacancy, Some(old))?;
        equal(
            attempt,
            initializer.after.backedge.commit.publication,
            Some(old),
        )?;
        equal(
            attempt,
            proposal.occurrence().checked_sub(1),
            Some(old.occurrence),
        )?;
        let caller = initializer.after.backedge.commit.machine;
        equal(attempt, caller.frame, None)?;
        let former = initializer.before.backedge.commit.machine;
        let unit = admitted.contract().schema().fuel_unit();
        let steps = former
            .next
            .machine
            .machine
            .steps
            .checked_add(unit)
            .ok_or_else(mismatch)?;
        equal(attempt, caller.next.machine.machine.steps, steps)?;
        equal(
            attempt,
            initializer.gate,
            Some(CalleeGate {
                kind: NextGate::Fuel,
                prospective: steps,
            }),
        )?;

        // The checked previous call entered exactly once and returned before
        // reuse. The predecessor Machine increases its ID after every actual
        // frame push, and no other call lies between these two activations.
        attempt.work(1)?;
        let prior_entry = previous.rows.last().ok_or_else(mismatch)?;
        equal(attempt, prior_entry.phase, StepEntryPhase::QueueDrive)?;
        let prior_frame = prior_entry.after.frame.ok_or_else(mismatch)?;
        // Root and seed have already consumed IDs 0 and 1. Every checked
        // occurrence before this point issued exactly one step frame.
        let prior_id = u32::from(old.occurrence)
            .checked_add(1)
            .ok_or_else(mismatch)?;
        equal(attempt, prior_frame.frame, prior_id)?;
        let frame = prior_frame.frame.checked_add(1).ok_or_else(mismatch)?;
        validate_inner(
            admitted,
            caller.next,
            frame,
            Some(initializer.task),
            &proposal.rows,
        )
    })()
    .map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    next: FirstNextState,
    callee_frame: u32,
    fueled_call: Option<NextTask>,
    rows: &[StepEntryRow],
) -> Result<(), ExecutionError> {
    use StepEntryPhase::*;
    let attempt = admitted.attempt();
    let source = source(admitted, next, callee_frame)?;
    let machine = next.machine.machine;
    let base = [
        Some(source.continuing),
        Some(source.commit),
        None,
        None,
        None,
        None,
    ];
    let with_task = |task| {
        let mut queue = base;
        queue[2] = Some(task);
        queue
    };
    let mut call_queue = with_task(source.invoke);
    call_queue[3] = Some(source.argument);
    let (input_queue, input_len) = if let Some(call) = fueled_call {
        equal(attempt, call, source.call)?;
        (base, 2)
    } else {
        let initial = source.fuel.checked_mul(14).ok_or_else(mismatch)?;
        equal(attempt, machine.steps, initial)?;
        (with_task(source.call), 3)
    };
    equal(
        attempt,
        (
            next.machine.block,
            machine.queue,
            machine.queue_len,
            machine.queue_capacity,
        ),
        (source.body, input_queue, input_len, 6),
    )?;
    equal(
        attempt,
        (
            machine.frame_count,
            machine.frame_capacity,
            machine.slot_count,
            machine.slot_capacity,
            machine.statement_cursor,
        ),
        (1, 2, 2, 2, 1),
    )?;
    equal(
        attempt,
        (
            machine.values,
            machine.values_len,
            machine.values_capacity,
            machine.held,
            machine.left_operand,
        ),
        ([None; 2], 0, 2, None, None),
    )?;
    equal(
        attempt,
        (next.machine.predicate, next.machine.pending_predicate),
        (None, None),
    )?;
    equal(attempt, machine.storage, source.storage)?;

    let mut state = StepEntryState {
        next,
        frame: None,
        argument_completion: false,
    };
    let mut previous = state;
    let mut rows = rows.iter();
    let mut check = |phase, task, after, gate| -> Result<(), ExecutionError> {
        attempt.work(1)?;
        let actual = rows.next().ok_or_else(mismatch)?;
        equal(attempt, actual.phase, phase)?;
        equal(attempt, actual.task, task)?;
        equal(attempt, actual.origin, source.origin)?;
        equal(attempt, actual.gate, gate)?;
        equal(attempt, actual.before, previous)?;
        equal(attempt, actual.after, after)?;
        previous = after;
        Ok(())
    };
    let gate = |kind, prospective| Some(CalleeGate { kind, prospective });
    if fueled_call.is_none() {
        state.next.machine.machine.queue = base;
        state.next.machine.machine.queue_len = 2;
        check(PopTask, source.call, state, None)?;
        let fuel = advance_fuel(&mut state, source.fuel)?;
        check(Fuel, source.call, state, gate(NextGate::Fuel, fuel))?;
    }
    check(
        ExpressionDepth,
        source.call,
        state,
        gate(NextGate::ExpressionDepth, 1),
    )?;
    state.next.machine.machine.queue = with_task(source.invoke);
    state.next.machine.machine.queue_len = 3;
    check(QueueInvoke, source.call, state, None)?;
    state.next.machine.machine.queue = call_queue;
    state.next.machine.machine.queue_len = 4;
    check(QueueArgument, source.call, state, None)?;
    state.next.machine.machine.queue = with_task(source.invoke);
    state.next.machine.machine.queue_len = 3;
    check(PopTask, source.argument, state, None)?;
    let fuel = advance_fuel(&mut state, source.fuel)?;
    check(Fuel, source.argument, state, gate(NextGate::Fuel, fuel))?;
    check(
        ExpressionDepth,
        source.argument,
        state,
        gate(NextGate::ExpressionDepth, 2),
    )?;
    state.next.machine.machine.held = Some(source.argument_value);
    check(ReadArgument, source.argument, state, None)?;
    state.next.machine.machine.held = None;
    state.next.machine.machine.values[0] = Some(source.argument_value);
    state.next.machine.machine.values_len = 1;
    check(
        PublishArgument,
        source.argument,
        state,
        gate(NextGate::Storage, source.storage),
    )?;
    state.next.machine.machine.queue = base;
    state.next.machine.machine.queue_len = 2;
    check(PopTask, source.invoke, state, None)?;
    let fuel = advance_fuel(&mut state, source.fuel)?;
    check(Fuel, source.invoke, state, gate(NextGate::Fuel, fuel))?;
    check(
        CallDepth,
        source.invoke,
        state,
        gate(NextGate::CallDepth, 2),
    )?;
    check(
        ReserveParameter,
        source.invoke,
        state,
        gate(NextGate::Storage, source.prospective),
    )?;
    state.frame = Some(source.frame);
    state.next.machine.machine.frame_count = 2;
    state.next.machine.machine.storage = source.prospective;
    check(PushFrame, source.invoke, state, None)?;
    state.next.machine.machine.values[0] = None;
    state.argument_completion = true;
    state.frame = Some(StepFrame {
        parameter_value: Some(source.argument_value),
        ..source.frame
    });
    check(TransferParameter, source.invoke, state, None)?;
    state.argument_completion = false;
    state.next.machine.machine.values_len = 0;
    check(TruncateArguments, source.invoke, state, None)?;
    state.next.machine.machine.queue = with_task(source.drive);
    state.next.machine.machine.queue_len = 3;
    check(QueueDrive, source.invoke, state, None)?;
    equal(attempt, rows.next().is_none(), true)
}

fn advance_fuel(state: &mut StepEntryState, units: u64) -> Result<u64, ExecutionError> {
    let steps = &mut state.next.machine.machine.steps;
    *steps = steps.checked_add(units).ok_or_else(mismatch)?;
    Ok(*steps)
}
