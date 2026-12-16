//! First root initializer Commit and continuing Drive, confined to diagnostics.

use super::super::ExecutionError;
use super::accounted_machine_callee::{CalleeState, CalleeValue};
use super::accounted_machine_commit_check::{self, CommitDestination, DriveAfterCommit};
use super::accounted_machine_next::{NextPayload, NextTask};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanFunction, PlanOperation, PlanRole};
use crate::hir::{ExprKind, FunctionId};
use crate::mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator};

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity("N1 first Commit chronology"))
}

/// Propose from the cloned lowering core. The pop guard reads original MIR.
pub(super) fn propose(
    admitted: &AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
) -> Result<(CommitDestination, DriveAfterCommit), ExecutionError> {
    let attempt = admitted.attempt();
    let root = attempt.root();
    let mut function = None;
    for candidate in functions {
        attempt.work(1)?;
        if candidate.id == root && function.replace(candidate).is_some() {
            return Err(mismatch(attempt));
        }
    }
    let function = function.ok_or_else(|| mismatch(attempt))?;
    let mut entry = None;
    for block in &function.blocks {
        attempt.work(1)?;
        if block.id == function.entry && entry.replace(block).is_some() {
            return Err(mismatch(attempt));
        }
    }
    let entry = entry.ok_or_else(|| mismatch(attempt))?;
    attempt.work(1)?;
    let Some(Statement::Let {
        local,
        initializer,
        span,
    }) = entry.statements.first()
    else {
        return Err(mismatch(attempt));
    };
    attempt.work(1)?;
    if !matches!(&initializer.kind, ExprKind::Call { function, arguments }
        if *function == FunctionId(0) && arguments.is_empty())
    {
        return Err(mismatch(attempt));
    }
    let destination = CommitDestination {
        function: root,
        block: entry.id,
        statement: 0,
        origin: Origin {
            span: *span,
            kind: OriginKind::Statement,
        },
        frame: 0,
        local: *local,
        continuation_block: entry.id,
        continuation_statement: 1,
    };
    attempt.work(1)?;
    let (origin, goto, role) = match (root.0, entry.statements.get(1), &entry.terminator) {
        (2, None, Terminator::Goto { target }) => {
            (entry.origin, Some(*target), PlanRole::Terminator)
        }
        (3, Some(Statement::CopyFieldAssign { span, .. }), _) => (
            Origin {
                span: *span,
                kind: OriginKind::Statement,
            },
            None,
            PlanRole::Statement,
        ),
        _ => return Err(mismatch(attempt)),
    };
    let mut operation = None;
    for (index, row) in operations.iter().enumerate() {
        attempt.work(1)?;
        if row.function == root
            && row.block == entry.id
            && row.statement == 1
            && row.role == role
            && row.origin == origin.span
            && operation.replace(index).is_some()
        {
            return Err(mismatch(attempt));
        }
    }
    let operation = u32::try_from(operation.ok_or_else(|| mismatch(attempt))?)
        .map_err(|_| mismatch(attempt))?;
    Ok((
        destination,
        DriveAfterCommit {
            origin,
            goto,
            operation,
        },
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CommitPhase {
    PopCommit,
    TakeValue,
    ReservePublication,
    PublishLocal,
    PopContinuingDrive,
    ContinuingFuel,
    QueueGotoDrive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommitRow {
    pub(super) phase: CommitPhase,
    pub(super) task: NextTask,
    pub(super) machine: CalleeState,
    pub(super) slot_value: Option<CalleeValue>,
    pub(super) block: BasicBlockId,
    pub(super) origin: Origin,
    pub(super) prospective: Option<u64>,
}

/// Recheck the actual queued destination immediately before constructing a
/// pop. A rejected attempt cannot resume after the candidate bytes change.
pub(super) fn consume(
    admitted: &AdmittedAttempt<'_, '_>,
    input: &CalleeState,
    drive: DriveAfterCommit,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<Vec<CommitRow>, ExecutionError> {
    let attempt = admitted.attempt();
    cleanup.require_attempt(attempt)?;
    accounted_machine_commit_check::validate(
        admitted,
        &input.queue,
        input.frame_count,
        input.statement_cursor,
    )?;
    let expected_drive = accounted_machine_commit_check::drive_after_commit(admitted)?;
    attempt.work(1)?;
    if drive != expected_drive {
        return Err(mismatch(attempt));
    }
    attempt.work(1)?;
    let Some(value @ CalleeValue::Record(_, _)) = input.values[0] else {
        return Err(mismatch(attempt));
    };
    if input.queue_len != 2
        || input.values_len != 1
        || input.values[1].is_some()
        || input.slot_count != 1
        || input.slot_capacity != 1
        || input.held.is_some()
        || input.left_operand.is_some()
    {
        return Err(mismatch(attempt));
    }
    let commit = input.queue[1].ok_or_else(|| mismatch(attempt))?;
    let NextPayload::Commit(destination) = commit.payload else {
        return Err(mismatch(attempt));
    };
    let continuing = input.queue[0].ok_or_else(|| mismatch(attempt))?;
    let payload = admitted.contract().schedule().machine[5]
        .checked_mul(2)
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or_else(|| mismatch(attempt))?;
    let without_payload = input
        .storage
        .checked_sub(payload)
        .ok_or_else(|| mismatch(attempt))?;
    let next_steps = input
        .steps
        .checked_add(admitted.contract().schema().fuel_unit())
        .ok_or_else(|| mismatch(attempt))?;
    let mut rows = Vec::new();
    let len = if drive.goto.is_some() { 7 } else { 6 };
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, len, cleanup)?;

    let mut emit = |phase, task, machine, slot_value, block, origin, prospective| {
        attempt.work(1)?;
        if rows.len() == len {
            return Err(mismatch(attempt));
        }
        rows.push(CommitRow {
            phase,
            task,
            machine,
            slot_value,
            block,
            origin,
            prospective,
        });
        Ok(())
    };
    let mut state = *input;
    state.queue[1] = None;
    state.queue_len = 1;
    emit(
        CommitPhase::PopCommit,
        commit,
        state,
        None,
        destination.block,
        destination.origin,
        None,
    )?;
    state.values[0] = None;
    state.values_len = 0;
    state.storage = without_payload;
    state.held = Some(value);
    emit(
        CommitPhase::TakeValue,
        commit,
        state,
        None,
        destination.block,
        destination.origin,
        None,
    )?;
    let prospective = without_payload
        .checked_add(payload)
        .ok_or_else(|| mismatch(attempt))?;
    emit(
        CommitPhase::ReservePublication,
        commit,
        state,
        None,
        destination.block,
        destination.origin,
        Some(prospective),
    )?;
    state.held = None;
    state.storage = prospective;
    emit(
        CommitPhase::PublishLocal,
        commit,
        state,
        Some(value),
        destination.block,
        destination.origin,
        None,
    )?;

    state.queue[0] = None;
    state.queue_len = 0;
    emit(
        CommitPhase::PopContinuingDrive,
        continuing,
        state,
        Some(value),
        destination.block,
        destination.origin,
        None,
    )?;
    state.steps = next_steps;
    emit(
        CommitPhase::ContinuingFuel,
        continuing,
        state,
        Some(value),
        destination.block,
        drive.origin,
        Some(next_steps),
    )?;
    if let Some(block) = drive.goto {
        state.statement_cursor = 0;
        state.queue_len = 1;
        state.queue[0] = Some(NextTask {
            operation: drive.operation,
            origin: drive.origin.span,
            nominal_ordinal: None,
            ..continuing
        });
        emit(
            CommitPhase::QueueGotoDrive,
            continuing,
            state,
            Some(value),
            block,
            drive.origin,
            None,
        )?;
    }
    Ok(rows)
}
