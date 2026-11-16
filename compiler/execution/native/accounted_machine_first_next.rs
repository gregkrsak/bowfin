//! Compute's first selected body Drive, through scheduling its initializer.

use super::super::contract::Role;
use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::CalleeGate;
use super::accounted_machine_commit_check::CommitDestination;
use super::accounted_machine_loop_entry::{LoopEntry, LoopEntryPhase, LoopEntryState};
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanFunction, PlanOperation, PlanRole};
use crate::hir::{ExprKind, ExprType, FunctionId, LocalId};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FirstNextPhase {
    PopBodyDrive,
    LetFuel,
    AdvanceCursor,
    QueueContinuingDrive,
    ReserveSlot,
    InstallUninitialized,
    QueueCommit,
    QueueInitializer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FirstNextSlot {
    Absent,
    Uninitialized,
    Available(super::accounted_machine_callee::CalleeValue),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FirstNextState {
    pub(super) machine: LoopEntryState,
    pub(super) local: LocalId,
    pub(super) local_state: FirstNextSlot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FirstNextRow {
    pub(super) phase: FirstNextPhase,
    pub(super) task: NextTask,
    pub(super) origin: Origin,
    pub(super) before: FirstNextState,
    pub(super) after: FirstNextState,
    pub(super) gate: Option<CalleeGate>,
}

pub(super) struct FirstNext {
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    executable: *const CheckedExecutable,
    pub(super) rows: Vec<FirstNextRow>,
}

impl FirstNext {
    pub(super) fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        if self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || !std::ptr::eq(self.executable, admitted.contract().executable)
        {
            return Err(ExecutionError::integrity(
                "N1 foreign first compute next Let",
            ));
        }
        Ok(())
    }
}

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 first compute next Let")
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

fn endpoint<'a>(
    attempt: &Attempt<'_>,
    entry: &'a LoopEntry,
) -> Result<&'a LoopEntryState, ExecutionError> {
    attempt.work(1)?;
    let end = entry.rows.last().ok_or_else(mismatch)?;
    equal(attempt, end.phase, LoopEntryPhase::QueueSelectedDrive)?;
    Ok(&end.after)
}

fn cloned_operation(
    attempt: &Attempt<'_>,
    operations: &[PlanOperation],
    block: BasicBlockId,
    role: PlanRole,
    span: Span,
) -> Result<u32, ExecutionError> {
    let mut found = None;
    for (index, operation) in operations.iter().enumerate() {
        attempt.work(1)?;
        if (
            operation.function,
            operation.block,
            operation.statement,
            operation.role,
            operation.origin,
        ) == (attempt.root(), block, 0, role, span)
        {
            equal(attempt, found.replace(index), None)?;
        }
    }
    u32::try_from(found.ok_or_else(mismatch)?).map_err(|_| mismatch())
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    loop_entry: &LoopEntry,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<FirstNext, ExecutionError> {
    let attempt = admitted.attempt();
    loop_entry.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    build_inner(admitted, loop_entry, functions, operations, cleanup)
        .map_err(|error| attempt.fail(error))
}

fn build_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    loop_entry: &LoopEntry,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<FirstNext, ExecutionError> {
    use FirstNextPhase::*;
    let attempt = admitted.attempt();
    let entry = *endpoint(attempt, loop_entry)?;
    let mut selected = None;
    for function in functions {
        attempt.work(1)?;
        if function.id != attempt.root() {
            continue;
        }
        for block in &function.blocks {
            attempt.work(1)?;
            if block.id == entry.block {
                equal(attempt, selected.replace(block).is_none(), true)?;
            }
        }
    }
    let block = selected.ok_or_else(mismatch)?;
    attempt.work(1)?;
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = block.statements.as_slice()
    else {
        return Err(mismatch());
    };
    equal(
        attempt,
        matches!(&block.terminator, Terminator::Branch { .. }),
        true,
    )?;
    let origin = Origin {
        span: *span,
        kind: OriginKind::Statement,
    };
    let incoming = entry.machine.queue[0].ok_or_else(mismatch)?;
    equal(attempt, incoming.kind, NextTaskKind::Drive)?;
    equal(attempt, incoming.frame, 0)?;
    equal(attempt, entry.machine.queue_len, 1)?;
    equal(attempt, entry.machine.statement_cursor, 0)?;
    equal(
        attempt,
        (entry.machine.slot_count, entry.machine.slot_capacity),
        (1, 1),
    )?;
    let operation = cloned_operation(attempt, operations, block.id, PlanRole::Statement, *span)?;
    let expression = cloned_operation(
        attempt,
        operations,
        block.id,
        PlanRole::Expression,
        initializer.span,
    )?;
    let continuing = NextTask {
        operation,
        origin: *span,
        ..incoming
    };
    let destination = CommitDestination {
        function: attempt.root(),
        block: block.id,
        statement: 0,
        origin,
        frame: 0,
        local: *local,
        continuation_block: block.id,
        continuation_statement: 1,
    };
    let commit = NextTask {
        kind: NextTaskKind::Commit,
        payload: NextPayload::Commit(destination),
        ..continuing
    };
    let eval = NextTask {
        kind: NextTaskKind::Eval,
        operation: expression,
        expression: Some(initializer.span),
        depth: 1,
        ..continuing
    };
    let schedule = admitted.contract().schedule();
    let fuel = entry
        .machine
        .steps
        .checked_add(admitted.contract().schema().fuel_unit())
        .ok_or_else(mismatch)?;
    let slot_bytes = u64::try_from(schedule.machine[3]).map_err(|_| mismatch())?;
    let storage = entry
        .machine
        .storage
        .checked_add(slot_bytes)
        .ok_or_else(mismatch)?;
    let mut header_origin = None;
    for function in functions {
        attempt.work(1)?;
        if function.id == attempt.root() {
            for candidate in &function.blocks {
                attempt.work(1)?;
                if candidate.origin.span == incoming.origin
                    && matches!(&candidate.terminator,
                    Terminator::Branch { then_target, .. } if *then_target == block.id)
                {
                    let operation = cloned_operation(
                        attempt,
                        operations,
                        candidate.id,
                        PlanRole::Terminator,
                        candidate.origin.span,
                    )?;
                    if operation == incoming.operation {
                        equal(attempt, header_origin.replace(candidate.origin), None)?;
                    }
                }
            }
        }
    }
    let mut state = FirstNextState {
        machine: entry,
        local: *local,
        local_state: FirstNextSlot::Absent,
    };
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, 8, cleanup)?;
    let mut emit = |phase, task, origin, after, gate| -> Result<(), ExecutionError> {
        attempt.work(1)?;
        if rows.len() == rows.capacity() {
            return Err(mismatch());
        }
        rows.push(FirstNextRow {
            phase,
            task,
            origin,
            before: state,
            after,
            gate,
        });
        state = after;
        Ok(())
    };
    let mut after = pop_selected_body(entry, *local);
    emit(
        PopBodyDrive,
        incoming,
        header_origin.ok_or_else(mismatch)?,
        after,
        None,
    )?;
    after.machine.machine.steps = fuel;
    emit(
        LetFuel,
        incoming,
        origin,
        after,
        Some(CalleeGate {
            kind: NextGate::Fuel,
            prospective: fuel,
        }),
    )?;
    after.machine.machine.statement_cursor = 1;
    emit(AdvanceCursor, incoming, origin, after, None)?;
    after.machine.machine.queue[0] = Some(continuing);
    after.machine.machine.queue_len = 1;
    emit(QueueContinuingDrive, incoming, origin, after, None)?;
    emit(
        ReserveSlot,
        incoming,
        origin,
        after,
        Some(CalleeGate {
            kind: NextGate::Storage,
            prospective: storage,
        }),
    )?;
    after.machine.machine.slot_count = 2;
    after.machine.machine.slot_capacity = 2;
    after.machine.machine.storage = storage;
    after.local_state = FirstNextSlot::Uninitialized;
    emit(InstallUninitialized, incoming, origin, after, None)?;
    after.machine.machine.queue[1] = Some(commit);
    after.machine.machine.queue_len = 2;
    emit(QueueCommit, incoming, origin, after, None)?;
    after.machine.machine.queue[2] = Some(eval);
    after.machine.machine.queue_len = 3;
    emit(QueueInitializer, incoming, origin, after, None)?;
    Ok(FirstNext {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        rows,
    })
}

fn pop_selected_body(mut machine: LoopEntryState, local: LocalId) -> FirstNextState {
    machine.machine.queue[0] = None;
    machine.machine.queue_len = 0;
    FirstNextState {
        machine,
        local,
        local_state: FirstNextSlot::Absent,
    }
}

struct Original {
    header_origin: Origin,
    incoming: NextTask,
    continuing: NextTask,
    commit: NextTask,
    initializer: NextTask,
    destination: CommitDestination,
}

fn original(
    admitted: &AdmittedAttempt<'_, '_>,
    state: &LoopEntryState,
) -> Result<Original, ExecutionError> {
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
    let header_block = mir.block(*header);
    equal(attempt, header_block.statements().is_empty(), true)?;
    attempt.work(1)?;
    let Terminator::Branch {
        then_target: body_id,
        else_target,
        ..
    } = header_block.terminator()
    else {
        return Err(mismatch());
    };
    equal(attempt, *body_id != *else_target, true)?;
    equal(attempt, state.block, *body_id)?;
    let header_origin = executable.origin_with_work(root, *header, || attempt.work(1))?;
    attempt.work(1)?;
    let body = mir.block(*body_id);
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = body.statements()
    else {
        return Err(mismatch());
    };
    equal(attempt, *local != *owner, true)?;
    equal(
        attempt,
        matches!(body.terminator(), Terminator::Branch { .. }),
        true,
    )?;
    attempt.work(1)?;
    let definition = executable
        .program
        .locals()
        .get(local.0)
        .ok_or_else(mismatch)?;
    equal(
        attempt,
        (
            definition.id,
            definition.function,
            ExprType::from(definition.ty),
        ),
        (*local, root, initializer.ty),
    )?;
    equal(attempt, matches!(initializer.ty, ExprType::Range(_)), true)?;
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
    equal(attempt, *function != root, true)?;
    attempt.work(1)?;
    let callee = executable
        .program
        .functions()
        .get(function.0)
        .and_then(crate::hir::Function::as_ordinary)
        .ok_or_else(mismatch)?;
    equal(
        attempt,
        (callee.id, callee.return_type, callee.parameters.len()),
        (*function, Some(definition.ty), 1),
    )?;
    equal(
        attempt,
        matches!(&argument.kind, ExprKind::CopyFieldRead { owner: crate::hir::Place::Local(local), .. } if local == owner),
        true,
    )?;
    let mut expected_sites = [None; 3];
    let target = [
        (*header, Role::Terminator, header_origin.span),
        (*body_id, Role::Statement, *span),
        (*body_id, Role::Expression, initializer.span),
    ];
    let mut expression_ordinal = None;
    for &(expression, ordinal) in contract.expressions() {
        attempt.work(1)?;
        if std::ptr::eq(expression, initializer) {
            equal(attempt, expression_ordinal.replace(ordinal), None)?;
        }
    }
    let expression_ordinal = expression_ordinal.ok_or_else(mismatch)?;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function != root || site.statement != 0 {
            continue;
        }
        for (index, identity) in target.iter().enumerate() {
            attempt.work(1)?;
            if (site.block, site.role, site.origin) != *identity
                || (index == 2 && site.ordinal != expression_ordinal)
            {
                continue;
            }
            let id = site
                .ordinal
                .checked_add(1)
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(mismatch)?;
            equal(attempt, expected_sites[index].replace(id), None)?;
        }
    }
    let [Some(header_operation), Some(let_operation), Some(initializer_operation)] = expected_sites
    else {
        return Err(mismatch());
    };
    let origin = Origin {
        span: *span,
        kind: OriginKind::Statement,
    };
    let destination = CommitDestination {
        function: root,
        block: *body_id,
        statement: 0,
        origin,
        frame: 0,
        local: *local,
        continuation_block: *body_id,
        continuation_statement: 1,
    };
    let incoming = NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        kind: NextTaskKind::Drive,
        frame: 0,
        operation: header_operation,
        nominal_ordinal: None,
        origin: header_origin.span,
        expression: None,
        depth: 0,
        payload: NextPayload::None,
    };
    let continuing = NextTask {
        operation: let_operation,
        origin: origin.span,
        ..incoming
    };
    let commit = NextTask {
        kind: NextTaskKind::Commit,
        payload: NextPayload::Commit(destination),
        ..continuing
    };
    let initializer = NextTask {
        kind: NextTaskKind::Eval,
        operation: initializer_operation,
        expression: Some(initializer.span),
        depth: 1,
        ..continuing
    };
    Ok(Original {
        header_origin,
        incoming,
        continuing,
        commit,
        initializer,
        destination,
    })
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    loop_entry: &LoopEntry,
    proposal: &FirstNext,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    loop_entry.require(admitted)?;
    proposal.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    validate_inner(admitted, loop_entry, &proposal.rows).map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    loop_entry: &LoopEntry,
    rows: &[FirstNextRow],
) -> Result<(), ExecutionError> {
    use FirstNextPhase::*;
    let attempt = admitted.attempt();
    // This endpoint already passed the independent header checker. Rebind
    // its selected Drive to the original header's true edge before consuming.
    let entry = *endpoint(attempt, loop_entry)?;
    let source = original(admitted, &entry)?;
    equal(
        attempt,
        entry.machine.queue,
        [Some(source.incoming), None, None, None, None, None],
    )?;
    equal(
        attempt,
        (entry.machine.frame_count, entry.machine.frame_capacity),
        (1, 2),
    )?;
    equal(
        attempt,
        (entry.machine.queue_len, entry.machine.queue_capacity),
        (1, 6),
    )?;
    equal(
        attempt,
        (
            entry.machine.slot_count,
            entry.machine.slot_capacity,
            entry.machine.statement_cursor,
        ),
        (1, 1, 0),
    )?;
    equal(
        attempt,
        (entry.machine.values_len, entry.machine.values_capacity),
        (0, 2),
    )?;
    equal(
        attempt,
        (
            entry.machine.values,
            entry.machine.held,
            entry.machine.left_operand,
        ),
        ([None; 2], None, None),
    )?;
    equal(
        attempt,
        (entry.predicate, entry.pending_predicate),
        (None, None),
    )?;

    let origin = source.destination.origin;
    let local = source.destination.local;
    let fuel = admitted.contract().schema().fuel_unit();
    equal(
        attempt,
        entry.machine.steps,
        fuel.checked_mul(13).ok_or_else(mismatch)?,
    )?;
    let steps = fuel.checked_mul(14).ok_or_else(mismatch)?;
    let units = admitted.contract().schedule().machine;
    let mut storage = 0_u64;
    for (index, capacity) in [(0, 2), (1, 6), (2, 2), (3, 2), (5, 2)] {
        attempt.work(1)?;
        let bytes = u64::try_from(units[index]).map_err(|_| mismatch())?;
        storage = storage
            .checked_add(bytes.checked_mul(capacity).ok_or_else(mismatch)?)
            .ok_or_else(mismatch)?;
    }

    let mut last = FirstNextState {
        machine: entry,
        local,
        local_state: FirstNextSlot::Absent,
    };
    let mut rows = rows.iter();
    let mut check = |phase, after, gate| -> Result<(), ExecutionError> {
        attempt.work(1)?;
        let actual = rows.next().ok_or_else(mismatch)?;
        equal(attempt, actual.phase, phase)?;
        equal(attempt, actual.task, source.incoming)?;
        equal(
            attempt,
            actual.origin,
            if phase == PopBodyDrive {
                source.header_origin
            } else {
                origin
            },
        )?;
        equal(attempt, actual.gate, gate)?;
        compare_state(attempt, actual.before, last)?;
        compare_state(attempt, actual.after, after)?;
        last = after;
        Ok(())
    };
    let mut state = entry;
    state.machine.queue = [None; 6];
    state.machine.queue_len = 0;
    let absent = |machine| FirstNextState {
        machine,
        local,
        local_state: FirstNextSlot::Absent,
    };
    check(PopBodyDrive, absent(state), None)?;
    state.machine.steps = steps;
    check(
        LetFuel,
        absent(state),
        Some(CalleeGate {
            kind: NextGate::Fuel,
            prospective: steps,
        }),
    )?;
    state.machine.statement_cursor = 1;
    check(AdvanceCursor, absent(state), None)?;
    state.machine.queue_len = 1;
    state.machine.queue[0] = Some(source.continuing);
    check(QueueContinuingDrive, absent(state), None)?;
    check(
        ReserveSlot,
        absent(state),
        Some(CalleeGate {
            kind: NextGate::Storage,
            prospective: storage,
        }),
    )?;
    state.machine.storage = storage;
    state.machine.slot_count = 2;
    state.machine.slot_capacity = 2;
    let uninitialized = |machine| FirstNextState {
        machine,
        local,
        local_state: FirstNextSlot::Uninitialized,
    };
    check(InstallUninitialized, uninitialized(state), None)?;
    state.machine.queue_len = 2;
    state.machine.queue[1] = Some(source.commit);
    check(QueueCommit, uninitialized(state), None)?;
    state.machine.queue_len = 3;
    state.machine.queue[2] = Some(source.initializer);
    check(QueueInitializer, uninitialized(state), None)?;
    equal(attempt, rows.next().is_none(), true)
}

fn compare_state(
    attempt: &Attempt<'_>,
    actual: FirstNextState,
    expected: FirstNextState,
) -> Result<(), ExecutionError> {
    equal(attempt, actual.local, expected.local)?;
    equal(attempt, actual.local_state, expected.local_state)?;
    equal(attempt, actual.machine.block, expected.machine.block)?;
    equal(
        attempt,
        actual.machine.slot_value,
        expected.machine.slot_value,
    )?;
    equal(
        attempt,
        actual.machine.predicate,
        expected.machine.predicate,
    )?;
    equal(
        attempt,
        actual.machine.pending_predicate,
        expected.machine.pending_predicate,
    )?;
    let actual = actual.machine.machine;
    let expected = expected.machine.machine;
    for (actual, expected) in actual.queue.into_iter().zip(expected.queue) {
        equal(attempt, actual, expected)?;
    }
    for (actual, expected) in actual.values.into_iter().zip(expected.values) {
        equal(attempt, actual, expected)?;
    }
    equal(attempt, actual.queue_len, expected.queue_len)?;
    equal(attempt, actual.queue_capacity, expected.queue_capacity)?;
    equal(attempt, actual.frame_count, expected.frame_count)?;
    equal(attempt, actual.frame_capacity, expected.frame_capacity)?;
    equal(attempt, actual.slot_count, expected.slot_count)?;
    equal(attempt, actual.slot_capacity, expected.slot_capacity)?;
    equal(attempt, actual.statement_cursor, expected.statement_cursor)?;
    equal(attempt, actual.values_len, expected.values_len)?;
    equal(attempt, actual.values_capacity, expected.values_capacity)?;
    equal(attempt, actual.held, expected.held)?;
    equal(attempt, actual.left_operand, expected.left_operand)?;
    equal(attempt, actual.steps, expected.steps)?;
    equal(attempt, actual.storage, expected.storage)
}
