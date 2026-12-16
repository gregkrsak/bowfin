//! Independent original-MIR check of the first closed machine-task prefix.
//!
//! This checker does not execute the machine, consult candidate fact/occurrence
//! rows, or call the task producer. It streams one proposed row at a time and
//! derives the first source operation and queue chronology from retained MIR
//! and the predecessor interpreter's start, enter, drive, and task rules.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_prefix::{
    MachineTaskPrefix, PrefixGate, PrefixPhase, PrefixRow, QueueAction, QueuedTask,
};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::hir::{FunctionId, TypedExpr};
use crate::lexer::Span;
use crate::mir::{Statement, Terminator};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original machine-task prefix")
}

fn checked_u64(value: usize) -> Result<u64, ExecutionError> {
    u64::try_from(value).map_err(|_| mismatch())
}

fn checked_sum(left: usize, right: usize) -> Result<usize, ExecutionError> {
    left.checked_add(right).ok_or_else(mismatch)
}

fn check<T: PartialEq>(
    attempt: &Attempt<'_>,
    actual: T,
    expected: T,
) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if actual != expected {
        return Err(mismatch());
    }
    Ok(())
}

/// Compare every queue field separately. The bounded three-entry array does
/// not hide a dynamic traversal or let a matching row total mask a task swap.
fn check_queue(
    attempt: &Attempt<'_>,
    actual: &[Option<QueuedTask>; 3],
    expected: &[Option<QueuedTask>; 3],
) -> Result<(), ExecutionError> {
    for (actual, expected) in actual.iter().zip(expected) {
        attempt.work(1)?;
        match (actual, expected) {
            (None, None) => (),
            (Some(actual), Some(expected)) => {
                check(attempt, actual.request_id, expected.request_id)?;
                check(attempt, actual.attempt_id, expected.attempt_id)?;
                check(attempt, actual.root, expected.root)?;
                check(attempt, actual.action, expected.action)?;
                check(attempt, actual.frame, expected.frame)?;
                check(attempt, actual.operation, expected.operation)?;
                check(attempt, actual.occurrence, expected.occurrence)?;
                check(attempt, actual.origin, expected.origin)?;
                check(attempt, actual.expression, expected.expression)?;
            }
            _ => return Err(mismatch()),
        }
    }
    Ok(())
}

struct Expected<'a, 'r> {
    attempt: &'a Attempt<'r>,
    rows: &'a [PrefixRow],
    cursor: usize,
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    queue: [Option<QueuedTask>; 3],
    queue_capacity: u8,
    frame_count: u8,
    frame_capacity: u8,
    statement_cursor: u8,
    slot_count: u8,
    slot_capacity: u8,
    steps: u64,
    storage: u64,
}

impl Expected<'_, '_> {
    fn task(
        &self,
        action: QueueAction,
        operation: u32,
        occurrence: u32,
        origin: Span,
        expression: Option<Span>,
    ) -> QueuedTask {
        QueuedTask {
            request_id: self.request_id,
            attempt_id: self.attempt_id,
            root: self.root,
            action,
            frame: 0,
            operation,
            occurrence,
            origin,
            expression,
        }
    }

    /// The input row is never used to compute the next expected state. Each
    /// call supplies the state demanded by the original source transition.
    fn row(
        &mut self,
        phase: PrefixPhase,
        operation: u32,
        occurrence: u32,
        origin: Span,
        expression: Option<Span>,
        gate: Option<PrefixGate>,
        prospective_storage: u64,
    ) -> Result<(), ExecutionError> {
        let actual = self.rows.get(self.cursor).ok_or_else(mismatch)?;
        check(self.attempt, actual.phase, phase)?;
        check(self.attempt, actual.operation, operation)?;
        check(self.attempt, actual.occurrence, occurrence)?;
        check(self.attempt, actual.origin, origin)?;
        check(self.attempt, actual.expression, expression)?;
        check_queue(self.attempt, &actual.queue, &self.queue)?;
        check(self.attempt, actual.queue_capacity, self.queue_capacity)?;
        check(self.attempt, actual.frame_count, self.frame_count)?;
        check(self.attempt, actual.frame_capacity, self.frame_capacity)?;
        check(self.attempt, actual.statement_cursor, self.statement_cursor)?;
        check(self.attempt, actual.slot_count, self.slot_count)?;
        check(self.attempt, actual.slot_capacity, self.slot_capacity)?;
        check(self.attempt, actual.steps, self.steps)?;
        check(self.attempt, actual.storage, self.storage)?;
        check(
            self.attempt,
            actual.prospective_storage,
            prospective_storage,
        )?;
        check(self.attempt, actual.gate, gate)?;
        self.cursor = self.cursor.checked_add(1).ok_or_else(mismatch)?;
        Ok(())
    }

    fn finish(&self) -> Result<(), ExecutionError> {
        check(self.attempt, self.cursor, self.rows.len())
    }
}

struct FirstSite<'a> {
    entry_operation: u32,
    origin: Span,
    expression: &'a TypedExpr,
    is_let: bool,
    operation: u32,
    expression_operation: u32,
}

/// Resolve a source site and the top-level expression from the retained MIR
/// and Contract's independently extracted pointer-to-site inventory. No
/// candidate operation, fact, or nominal predecessor selects this source.
fn first_site<'a>(
    admitted: &'a AdmittedAttempt<'_, '_>,
) -> Result<(Span, FirstSite<'a>), ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let executable = contract.executable;
    let root = attempt.root();
    let mut function_position = None;
    for (position, &function) in contract.functions().iter().enumerate() {
        attempt.work(1)?;
        if function == root {
            attempt.work(1)?;
            if function_position.replace(position).is_some() {
                return Err(mismatch());
            }
        }
    }
    let position = function_position.ok_or_else(mismatch)?;
    let mut original_index = None;
    for (index, original) in executable.mir.functions().iter().enumerate() {
        attempt.work(1)?;
        if original.function() == root {
            attempt.work(1)?;
            if original_index.replace(index).is_some() {
                return Err(mismatch());
            }
        }
    }
    let index = original_index.ok_or_else(mismatch)?;
    let original = &executable.mir.functions()[index];
    attempt.work(1)?;
    let source = executable
        .program
        .functions()
        .get(root.0)
        .ok_or_else(mismatch)?;
    check(attempt, source.id(), root)?;
    attempt.work(1)?;
    let ordinary = source.as_ordinary().ok_or_else(mismatch)?;
    attempt.work(1)?;
    if !ordinary.parameters.is_empty() {
        return Err(mismatch());
    }
    // Machine::new installs no conformance controller. The frozen root has
    // no trusted operation: Machine::start scans this table before entry fuel.
    for operation in &executable.program.resources.operations {
        attempt.work(1)?;
        if operation.function == root {
            return Err(mismatch());
        }
    }
    let function_origin = source.span();
    let mut entry = None;
    for (block_index, (id, block)) in original.blocks().enumerate() {
        attempt.work(1)?;
        if id == original.entry() {
            attempt.work(1)?;
            if entry.replace((block_index, block)).is_some() {
                return Err(mismatch());
            }
        }
    }
    let (block_index, block) = entry.ok_or_else(mismatch)?;
    attempt.work(1)?;
    let block_origin = executable
        .origins
        .get(index)
        .and_then(|origins| origins.get(block_index))
        .ok_or_else(mismatch)?;
    attempt.work(1)?;
    if original.cleanup.is_some() {
        return Err(mismatch());
    }
    attempt.work(1)?;
    if let Some(flow) = &original.temporaries {
        for point in &flow.points {
            attempt.work(1)?;
            if point.block != original.entry() {
                continue;
            }
            attempt.work(1)?;
            if point.statement == 0 {
                // The initial resource-free prefix has no temporary activation.
                return Err(mismatch());
            }
        }
    }
    attempt.work(1)?;
    let (statement, origin, expression, is_let, role) = match block.statements().first() {
        Some(Statement::Let {
            initializer, span, ..
        }) => (
            0,
            *span,
            initializer,
            true,
            super::super::contract::Role::Statement,
        ),
        Some(_) => return Err(mismatch()),
        None => {
            attempt.work(1)?;
            match block.terminator() {
                Terminator::Return { value } => (
                    0,
                    block_origin.span,
                    value,
                    false,
                    super::super::contract::Role::Terminator,
                ),
                _ => return Err(mismatch()),
            }
        }
    };
    let mut first_ordinal = None;
    let mut selected = None;
    let mut expression_site = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function != root {
            continue;
        }
        first_ordinal.get_or_insert(site.ordinal);
        attempt.work(1)?;
        if site.block != original.entry() {
            continue;
        }
        attempt.work(1)?;
        if site.statement != statement {
            continue;
        }
        attempt.work(1)?;
        if site.role == role {
            attempt.work(1)?;
            if site.origin == origin {
                attempt.work(1)?;
                if selected.replace(site.ordinal).is_some() {
                    return Err(mismatch());
                }
            }
        }
        attempt.work(1)?;
        if site.role == super::super::contract::Role::Expression {
            attempt.work(1)?;
            if site.origin != expression.span {
                continue;
            }
            let mut matches_source = false;
            for &(candidate, ordinal) in contract.expressions() {
                attempt.work(1)?;
                if ordinal != site.ordinal {
                    continue;
                }
                attempt.work(1)?;
                if std::ptr::eq(candidate, expression) {
                    matches_source = true;
                }
            }
            if matches_source {
                attempt.work(1)?;
                if expression_site.replace(site.ordinal).is_some() {
                    return Err(mismatch());
                }
            }
        }
    }
    let entry_ordinal = first_ordinal.ok_or_else(mismatch)?;
    let first = selected.ok_or_else(mismatch)?;
    let expr = expression_site.ok_or_else(mismatch)?;
    let entry_op = checked_sum(entry_ordinal, position)?;
    let site_op = checked_sum(checked_sum(first, position)?, 1)?;
    let expr_op = checked_sum(checked_sum(expr, position)?, 1)?;
    for operation in [entry_op, site_op, expr_op] {
        attempt.work(1)?;
        if operation >= 64 {
            return Err(mismatch());
        }
    }
    // The source's first executed MIR site is the first nominal site of its
    // selected root. Any intervening site requires a broader transition model.
    check(attempt, first, entry_ordinal)?;
    Ok((
        function_origin,
        FirstSite {
            entry_operation: u32::try_from(entry_op).map_err(|_| mismatch())?,
            origin,
            expression,
            is_let,
            operation: u32::try_from(site_op).map_err(|_| mismatch())?,
            expression_operation: u32::try_from(expr_op).map_err(|_| mismatch())?,
        },
    ))
}

/// Verify the first successful source-derived Task schedule, ending with the
/// top-level Eval queued but not consumed. A future checker must extend from
/// this exact state; these rows do not claim all-path or post-Eval semantics.
pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &MachineTaskPrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    // Foreign objects fail without spending or poisoning either account.
    if proposal.request_id != attempt.request_identity()
        || proposal.attempt_id != attempt.identity()
        || proposal.root != attempt.root()
        || proposal.executable != contract.executable as *const CheckedExecutable
        || contract.entry() != attempt.root()
    {
        return Err(ExecutionError::integrity("N1 foreign machine-task prefix"));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(contract.executable)?;
    validate_inner(admitted, proposal).map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &MachineTaskPrefix,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let (entry_origin, site) = first_site(admitted)?;
    attempt.work(1)?;
    let schedule = admitted.contract().schedule();
    let [frame, task, _, slot, _, _, _, _] = schedule.machine;
    for quantity in [frame, task, slot] {
        attempt.work(1)?;
        if quantity == 0 {
            return Err(mismatch());
        }
        attempt.work(1)?;
        if quantity > 16_384 {
            return Err(mismatch());
        }
    }
    let frame_storage = checked_u64(frame)?;
    let first_task_storage = checked_u64(checked_sum(frame, task)?)?;
    let slot_storage = checked_u64(checked_sum(checked_sum(frame, task)?, slot)?)?;
    let two_task_storage = checked_u64(checked_sum(
        checked_sum(frame, task.checked_mul(2).ok_or_else(mismatch)?)?,
        slot,
    )?)?;
    let three_task_storage = checked_u64(checked_sum(
        checked_sum(frame, task.checked_mul(3).ok_or_else(mismatch)?)?,
        slot,
    )?)?;
    let return_eval_storage = checked_u64(checked_sum(
        frame,
        task.checked_mul(2).ok_or_else(mismatch)?,
    )?)?;
    attempt.work(1)?;
    let fuel_unit = admitted.contract().schema().fuel_unit();
    if fuel_unit == 0 {
        return Err(mismatch());
    }
    let entry_op = site.entry_operation;
    let mut expected = Expected {
        attempt,
        rows: &proposal.rows,
        cursor: 0,
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        queue: [None; 3],
        queue_capacity: 0,
        frame_count: 0,
        frame_capacity: 0,
        statement_cursor: 0,
        slot_count: 0,
        slot_capacity: 0,
        steps: fuel_unit,
        storage: 0,
    };
    expected.row(
        PrefixPhase::EntryFuel,
        entry_op,
        0,
        entry_origin,
        None,
        Some(PrefixGate::Fuel),
        0,
    )?;
    expected.row(
        PrefixPhase::EntryDepth,
        entry_op,
        0,
        entry_origin,
        None,
        Some(PrefixGate::CallDepth),
        0,
    )?;
    expected.frame_count = 1;
    expected.frame_capacity = 1;
    expected.storage = frame_storage;
    expected.row(
        PrefixPhase::FrameReserve,
        entry_op,
        0,
        entry_origin,
        None,
        Some(PrefixGate::Storage),
        frame_storage,
    )?;
    expected.queue[0] = Some(expected.task(QueueAction::Drive, entry_op, 0, entry_origin, None));
    expected.queue_capacity = 1;
    expected.storage = first_task_storage;
    expected.row(
        PrefixPhase::QueueRootDrive,
        entry_op,
        0,
        entry_origin,
        None,
        Some(PrefixGate::Storage),
        first_task_storage,
    )?;
    expected.queue[0] = None;
    expected.row(
        PrefixPhase::PopRootDrive,
        entry_op,
        0,
        entry_origin,
        None,
        None,
        first_task_storage,
    )?;
    expected.steps = fuel_unit.checked_add(fuel_unit).ok_or_else(mismatch)?;
    expected.row(
        PrefixPhase::FirstSiteFuel,
        site.operation,
        1,
        site.origin,
        None,
        Some(PrefixGate::Fuel),
        first_task_storage,
    )?;
    // The step of Drive commits its statement cursor before the continuation
    // push, and for Let it pushes that continuing Drive before slot lookup.
    if site.is_let {
        expected.statement_cursor = 1;
        expected.queue[0] =
            Some(expected.task(QueueAction::Drive, site.operation, 1, site.origin, None));
        expected.row(
            PrefixPhase::QueueContinueDrive,
            site.operation,
            1,
            site.origin,
            None,
            None,
            first_task_storage,
        )?;
        expected.slot_capacity = 1;
        expected.storage = slot_storage;
        expected.row(
            PrefixPhase::SlotReserve,
            site.operation,
            1,
            site.origin,
            None,
            Some(PrefixGate::Storage),
            slot_storage,
        )?;
        expected.slot_count = 1;
        expected.row(
            PrefixPhase::SlotUninitialized,
            site.operation,
            1,
            site.origin,
            None,
            None,
            slot_storage,
        )?;
        expected.queue[1] =
            Some(expected.task(QueueAction::Commit, site.operation, 1, site.origin, None));
        expected.queue_capacity = 2;
        expected.storage = two_task_storage;
        expected.row(
            PrefixPhase::QueueCommit,
            site.operation,
            1,
            site.origin,
            None,
            Some(PrefixGate::Storage),
            two_task_storage,
        )?;
        expected.queue[2] = Some(expected.task(
            QueueAction::Eval,
            site.expression_operation,
            2,
            site.origin,
            Some(site.expression.span),
        ));
        expected.queue_capacity = 3;
        expected.storage = three_task_storage;
        expected.row(
            PrefixPhase::QueueEval,
            site.expression_operation,
            2,
            site.origin,
            Some(site.expression.span),
            Some(PrefixGate::Storage),
            three_task_storage,
        )?;
    } else {
        expected.queue[0] =
            Some(expected.task(QueueAction::Return, site.operation, 1, site.origin, None));
        expected.row(
            PrefixPhase::QueueReturn,
            site.operation,
            1,
            site.origin,
            None,
            None,
            first_task_storage,
        )?;
        expected.queue[1] = Some(expected.task(
            QueueAction::Eval,
            site.expression_operation,
            2,
            site.origin,
            Some(site.expression.span),
        ));
        expected.queue_capacity = 2;
        expected.storage = return_eval_storage;
        expected.row(
            PrefixPhase::QueueEval,
            site.expression_operation,
            2,
            site.origin,
            Some(site.expression.span),
            Some(PrefixGate::Storage),
            return_eval_storage,
        )?;
    }
    expected.finish()
}
