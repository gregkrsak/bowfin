//! Original-source check for the first root Let's pending Commit.

use super::super::contract::{Role, Site};
use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{CalleeState, CalleeValue};
use super::accounted_machine_commit::{CommitPhase, CommitRow};
use super::accounted_machine_next::{NextPayload, NextTask, NextTaskKind};
use super::admit::AdmittedAttempt;
use super::fixture::Attempt;
use crate::hir::{
    ExprKind, ExprType, FieldId, FunctionId, LocalId, RangeTypeId, RecordFieldInit, RecordId,
    ValueType,
};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator};

/// A first root Let's `Destination::Slot(Location { frame, place: Local(local) })`
/// and its source continuation. Field and parameter destinations cannot be
/// represented by this type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommitDestination {
    pub(super) function: FunctionId,
    pub(super) block: BasicBlockId,
    pub(super) statement: usize,
    pub(super) origin: Origin,
    pub(super) frame: u32,
    pub(super) local: LocalId,
    pub(super) continuation_block: BasicBlockId,
    pub(super) continuation_statement: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DriveAfterCommit {
    pub(super) origin: Origin,
    pub(super) goto: Option<BasicBlockId>,
    pub(super) operation: u32,
}

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 independent Commit destination")
}

fn check<T: PartialEq>(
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

fn site(
    admitted: &AdmittedAttempt<'_, '_>,
    block: BasicBlockId,
    statement: usize,
    role: Role,
    origin: Span,
) -> Result<Site, ExecutionError> {
    let attempt = admitted.attempt();
    let mut found = None;
    for &site in admitted.contract().sites() {
        attempt.work(1)?;
        if site.function != attempt.root() {
            continue;
        }
        attempt.work(1)?;
        if site.block != block {
            continue;
        }
        attempt.work(1)?;
        if site.statement != statement {
            continue;
        }
        attempt.work(1)?;
        if site.role != role {
            continue;
        }
        check(attempt, site.origin, origin)?;
        attempt.work(1)?;
        if found.replace(site).is_some() {
            return Err(mismatch());
        }
    }
    found.ok_or_else(mismatch)
}

struct Source {
    destination: CommitDestination,
    operation: u32,
    initializer: FunctionId,
    next_drive: DriveAfterCommit,
}

/// Only the admitted request and immutable original inputs select the source.
fn source(admitted: &AdmittedAttempt<'_, '_>) -> Result<Source, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let executable = contract.executable;
    attempt.require_executable(executable)?;
    let root = attempt.root();
    check(attempt, contract.entry(), root)?;
    check(attempt, matches!(root.0, 2 | 3), true)?;
    check(attempt, contract.functions().first().copied(), Some(root))?;
    attempt.work(1)?;
    let root_signature = executable
        .program
        .functions()
        .get(root.0)
        .and_then(|function| function.as_ordinary())
        .ok_or_else(mismatch)?;
    check(attempt, root_signature.id, root)?;
    check(attempt, root_signature.parameters.is_empty(), true)?;

    let original = executable.function_with_work(root, || attempt.work(1))?;
    let entry = original.entry();
    let mut body = None;
    for (block, candidate) in original.blocks() {
        attempt.work(1)?;
        if block == entry {
            attempt.work(1)?;
            if body.replace(candidate).is_some() {
                return Err(mismatch());
            }
        }
    }
    let body = body.ok_or_else(mismatch)?;
    check(attempt, original.cleanup.is_none(), true)?;
    check(attempt, original.temporaries.is_none(), true)?;
    attempt.work(1)?;
    let Some(Statement::Let {
        local,
        initializer,
        span,
    }) = body.statements().first()
    else {
        return Err(mismatch());
    };

    attempt.work(1)?;
    let definition = executable
        .program
        .locals()
        .get(local.0)
        .ok_or_else(mismatch)?;
    check(attempt, definition.id, *local)?;
    check(attempt, definition.function, root)?;
    check(attempt, ExprType::from(definition.ty), initializer.ty)?;
    check(attempt, matches!(initializer.ty, ExprType::Record(_)), true)?;
    attempt.work(1)?;
    let ExprKind::Call {
        function,
        arguments,
    } = &initializer.kind
    else {
        return Err(mismatch());
    };
    check(attempt, arguments.is_empty(), true)?;
    attempt.work(1)?;
    let callee = executable
        .program
        .functions()
        .get(function.0)
        .and_then(|function| function.as_ordinary())
        .ok_or_else(mismatch)?;
    check(attempt, callee.id, *function)?;
    check(attempt, callee.parameters.is_empty(), true)?;
    check(attempt, callee.return_type, Some(definition.ty))?;

    let statement = site(admitted, entry, 0, Role::Statement, *span)?;
    // The selected root starts the Contract closure. Its first body
    // operation follows the implicit entry operation.
    check(attempt, statement.ordinal, 0)?;
    let operation = statement.ordinal.checked_add(1).ok_or_else(mismatch)?;
    let operation = u32::try_from(operation).map_err(|_| mismatch())?;

    let mut initializer_site = None;
    for &(candidate, ordinal) in contract.expressions() {
        attempt.work(1)?;
        if std::ptr::eq(candidate, initializer) {
            attempt.work(1)?;
            if initializer_site.replace(ordinal).is_some() {
                return Err(mismatch());
            }
        }
    }
    let expression = site(admitted, entry, 0, Role::Expression, initializer.span)?;
    check(attempt, initializer_site, Some(expression.ordinal))?;
    let initializer_ordinal = statement.ordinal.checked_add(1).ok_or_else(mismatch)?;
    check(attempt, expression.ordinal, initializer_ordinal)?;

    // Drive advances the statement cursor before scheduling the Commit and
    // initializer. Resolve the exact source at that advanced cursor.
    attempt.work(1)?;
    let (role, origin, goto) = match (root.0, body.statements().get(1)) {
        (
            3,
            Some(Statement::CopyFieldAssign {
                owner,
                record,
                field,
                value,
                span,
                ..
            }),
        ) => {
            check(attempt, *owner, *local)?;
            check(attempt, definition.ty, ValueType::Record(*record))?;
            attempt.work(1)?;
            let field_definition = executable
                .program
                .fields()
                .get(field.0)
                .ok_or_else(mismatch)?;
            check(attempt, field_definition.id, *field)?;
            check(attempt, field_definition.record, *record)?;
            check(attempt, value.ty, ExprType::from(field_definition.ty))?;
            (
                Role::Statement,
                Origin {
                    span: *span,
                    kind: OriginKind::Statement,
                },
                None,
            )
        }
        (2, None) => {
            attempt.work(1)?;
            let Terminator::Goto { target } = body.terminator() else {
                return Err(mismatch());
            };
            let origin = executable.origin_with_work(root, entry, || attempt.work(1))?;
            (Role::Terminator, origin, Some(*target))
        }
        _ => return Err(mismatch()),
    };
    let next = site(admitted, entry, 1, role, origin.span)?;
    let next_operation = next.ordinal.checked_add(1).ok_or_else(mismatch)?;
    let next_operation = u32::try_from(next_operation).map_err(|_| mismatch())?;

    Ok(Source {
        destination: CommitDestination {
            function: root,
            block: entry,
            statement: 0,
            origin: Origin {
                span: *span,
                kind: OriginKind::Statement,
            },
            // Root entry installs the first runtime frame (ID 0). The
            // callee's Return retires only its own later frame.
            frame: 0,
            local: *local,
            continuation_block: entry,
            continuation_statement: 1,
        },
        operation,
        initializer: *function,
        next_drive: DriveAfterCommit {
            origin,
            goto,
            operation: next_operation,
        },
    })
}

/// Source expectation for the independent continuation checker while the Let
/// is still queued.
pub(super) fn derive(
    admitted: &AdmittedAttempt<'_, '_>,
) -> Result<CommitDestination, ExecutionError> {
    source(admitted)
        .map(|source| source.destination)
        .map_err(|error| admitted.attempt().fail(error))
}

pub(super) fn drive_after_commit(
    admitted: &AdmittedAttempt<'_, '_>,
) -> Result<DriveAfterCommit, ExecutionError> {
    source(admitted)
        .map(|source| source.next_drive)
        .map_err(|error| admitted.attempt().fail(error))
}

fn check_task(
    attempt: &Attempt<'_>,
    task: NextTask,
    source: &Source,
    kind: NextTaskKind,
) -> Result<(), ExecutionError> {
    check(attempt, task.request_id, attempt.request_identity())?;
    check(attempt, task.attempt_id, attempt.identity())?;
    check(attempt, task.root, source.destination.function)?;
    check(attempt, task.kind, kind)?;
    check(attempt, task.frame, source.destination.frame)?;
    check(attempt, task.operation, source.operation)?;
    // Queue order and original source determine the continuation. This
    // ordinal is only an annotation on the projected task.
    check(attempt, task.nominal_ordinal, Some(1))?;
    check(attempt, task.origin, source.destination.origin.span)?;
    check(attempt, task.expression, None)?;
    check(attempt, task.depth, 0)
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    queue: &[Option<NextTask>],
    frame_count: u8,
    statement_cursor: u8,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let source = source(admitted)?;
    let expected = source.destination;
    check(attempt, frame_count, 1)?;
    check(
        attempt,
        usize::from(statement_cursor),
        expected.continuation_statement,
    )?;

    attempt.work(1)?;
    let [Some(drive), Some(commit), rest @ ..] = queue else {
        return Err(mismatch());
    };
    for task in rest {
        check(attempt, task.is_none(), true)?;
    }
    check_task(attempt, *drive, &source, NextTaskKind::Drive)?;
    check(attempt, drive.payload, NextPayload::None)?;
    check_task(attempt, *commit, &source, NextTaskKind::Commit)?;
    attempt.work(1)?;
    let NextPayload::Commit(actual) = commit.payload else {
        return Err(mismatch());
    };
    check(attempt, actual.function, expected.function)?;
    check(attempt, actual.block, expected.block)?;
    check(attempt, actual.statement, expected.statement)?;
    check(attempt, actual.origin, expected.origin)?;
    check(attempt, actual.frame, expected.frame)?;
    check(attempt, actual.local, expected.local)?;
    check(
        attempt,
        actual.continuation_block,
        expected.continuation_block,
    )?;
    check(
        attempt,
        actual.continuation_statement,
        expected.continuation_statement,
    )
}

/// Check the live top Commit before mutation. The caller establishes callee
/// retirement and the surviving uninitialized root slot first. A rejection
/// poisons the same attempt, even after an observed mutation is restored.
pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    queue: &[Option<NextTask>],
    frame_count: u8,
    statement_cursor: u8,
) -> Result<(), ExecutionError> {
    validate_inner(admitted, queue, frame_count, statement_cursor)
        .map_err(|error| admitted.attempt().fail(error))
}

fn record_field(
    attempt: &Attempt<'_>,
    executable: &CheckedExecutable,
    record: RecordId,
    initializer: &RecordFieldInit,
) -> Result<(FieldId, RangeTypeId, i64), ExecutionError> {
    attempt.work(1)?;
    let ExprKind::FormedRangeLiteral(value) = &initializer.value.kind else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let ExprType::Range(ty) = initializer.value.ty else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let field = executable
        .program
        .fields()
        .get(initializer.field.0)
        .ok_or_else(mismatch)?;
    check(attempt, field.id, initializer.field)?;
    check(attempt, field.record, record)?;
    check(attempt, field.ty, ValueType::Range(ty))?;
    attempt.work(1)?;
    let range = executable.program.ranges().get(ty.0).ok_or_else(mismatch)?;
    check(attempt, range.id, ty)?;
    check(attempt, range.min <= *value, true)?;
    check(attempt, *value <= range.max, true)?;
    Ok((initializer.field, ty, *value))
}

/// Independently reconstruct the seed payload held at the first Commit.
/// This is the admitted zero-argument return of a two-field inert record.
fn record_result(
    admitted: &AdmittedAttempt<'_, '_>,
    function: FunctionId,
) -> Result<CalleeValue, ExecutionError> {
    let attempt = admitted.attempt();
    let executable = admitted.contract().executable;
    let original = executable.function_with_work(function, || attempt.work(1))?;
    check(attempt, original.blocks().len(), 1)?;
    check(attempt, original.cleanup.is_none(), true)?;
    check(attempt, original.temporaries.is_none(), true)?;
    let mut entry = None;
    for (block, body) in original.blocks() {
        attempt.work(1)?;
        if block == original.entry() {
            entry = Some(body);
        }
    }
    let body = entry.ok_or_else(mismatch)?;
    check(attempt, body.statements().is_empty(), true)?;
    attempt.work(1)?;
    let Terminator::Return { value } = body.terminator() else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let ExprKind::RecordConstruct { record, fields } = &value.kind else {
        return Err(mismatch());
    };
    check(attempt, value.ty, ExprType::Record(*record))?;
    attempt.work(1)?;
    let [first, second] = fields.as_slice() else {
        return Err(mismatch());
    };
    let first = record_field(attempt, executable, *record, first)?;
    let second = record_field(attempt, executable, *record, second)?;
    check(attempt, first.0 == second.0, false)?;
    Ok(CalleeValue::Record(*record, [first, second]))
}

fn check_machine(
    attempt: &Attempt<'_>,
    actual: &CalleeState,
    expected: &CalleeState,
) -> Result<(), ExecutionError> {
    for (actual, expected) in actual.queue.iter().zip(&expected.queue) {
        check(attempt, *actual, *expected)?;
    }
    check(attempt, actual.queue_len, expected.queue_len)?;
    check(attempt, actual.queue_capacity, expected.queue_capacity)?;
    check(attempt, actual.frame_count, expected.frame_count)?;
    check(attempt, actual.frame_capacity, expected.frame_capacity)?;
    check(attempt, actual.slot_count, expected.slot_count)?;
    check(attempt, actual.slot_capacity, expected.slot_capacity)?;
    check(attempt, actual.statement_cursor, expected.statement_cursor)?;
    for (actual, expected) in actual.values.iter().zip(&expected.values) {
        check(attempt, *actual, *expected)?;
    }
    check(attempt, actual.values_len, expected.values_len)?;
    check(attempt, actual.values_capacity, expected.values_capacity)?;
    check(attempt, actual.held, expected.held)?;
    check(attempt, actual.left_operand, expected.left_operand)?;
    check(attempt, actual.steps, expected.steps)?;
    check(attempt, actual.storage, expected.storage)
}

fn check_row(
    attempt: &Attempt<'_>,
    rows: &mut std::slice::Iter<'_, CommitRow>,
    expected: &CommitRow,
) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    let actual = rows.next().ok_or_else(mismatch)?;
    check(attempt, actual.phase, expected.phase)?;
    check(attempt, actual.task, expected.task)?;
    check_machine(attempt, &actual.machine, &expected.machine)?;
    check(attempt, actual.slot_value, expected.slot_value)?;
    check(attempt, actual.block, expected.block)?;
    check(attempt, actual.origin, expected.origin)?;
    check(attempt, actual.prospective, expected.prospective)
}

fn validate_rows_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    input: &CalleeState,
    rows: &[CommitRow],
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let source = source(admitted)?;
    let destination = source.destination;
    let value = record_result(admitted, source.initializer)?;
    let continuing = NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: destination.function,
        kind: NextTaskKind::Drive,
        frame: destination.frame,
        operation: source.operation,
        nominal_ordinal: Some(1),
        origin: destination.origin.span,
        expression: None,
        depth: 0,
        payload: NextPayload::None,
    };
    let commit = NextTask {
        kind: NextTaskKind::Commit,
        payload: NextPayload::Commit(destination),
        ..continuing
    };

    let contract = admitted.contract();
    let fuel = contract.schema().fuel_unit();
    // Entry, Let, Call, callee entry, Return, record, and two field leaves.
    let steps = fuel.checked_mul(8).ok_or_else(mismatch)?;
    let schedule = contract.schedule().machine;
    let [frame_bytes, task_bytes, value_bytes, slot_bytes, _, field_bytes, ..] = schedule;
    // The retired zero-argument seed leaves global frame capacity two.
    // Maximum queue is continuing Drive + Commit + Return + Record + two Evals.
    // The two field operands establish value capacity two. Only the root slot
    // capacity survives, and the delivered record owns two public fields.
    let empty_storage = [
        (frame_bytes, 2),
        (task_bytes, 6),
        (value_bytes, 2),
        (slot_bytes, 1),
    ]
    .into_iter()
    .try_fold(0usize, |sum, (size, count)| {
        attempt.work(1)?;
        let bytes = size.checked_mul(count).ok_or_else(mismatch)?;
        sum.checked_add(bytes).ok_or_else(mismatch)
    })?;
    let record_bytes = field_bytes.checked_mul(2).ok_or_else(mismatch)?;
    let occupied_storage = empty_storage
        .checked_add(record_bytes)
        .ok_or_else(mismatch)?;
    let empty_storage = u64::try_from(empty_storage).map_err(|_| mismatch())?;
    let occupied_storage = u64::try_from(occupied_storage).map_err(|_| mismatch())?;

    let ready = CalleeState {
        queue: [Some(continuing), Some(commit), None, None, None, None],
        queue_len: 2,
        queue_capacity: 6,
        frame_count: 1,
        frame_capacity: 2,
        slot_count: 1,
        slot_capacity: 1,
        statement_cursor: 1,
        values: [Some(value), None],
        values_len: 1,
        values_capacity: 2,
        held: None,
        left_operand: None,
        steps,
        storage: occupied_storage,
    };
    check_machine(attempt, input, &ready)?;

    let mut rows = rows.iter();
    let popped = CommitRow {
        phase: CommitPhase::PopCommit,
        task: commit,
        machine: CalleeState {
            queue: [Some(continuing), None, None, None, None, None],
            queue_len: 1,
            ..ready
        },
        slot_value: None,
        block: destination.block,
        origin: destination.origin,
        prospective: None,
    };
    check_row(attempt, &mut rows, &popped)?;
    let detached = CommitRow {
        phase: CommitPhase::TakeValue,
        machine: CalleeState {
            values: [None; 2],
            values_len: 0,
            held: Some(value),
            storage: empty_storage,
            ..popped.machine
        },
        ..popped
    };
    check_row(attempt, &mut rows, &detached)?;
    check_row(
        attempt,
        &mut rows,
        &CommitRow {
            phase: CommitPhase::ReservePublication,
            prospective: Some(occupied_storage),
            ..detached
        },
    )?;
    let published = CommitRow {
        phase: CommitPhase::PublishLocal,
        machine: CalleeState {
            held: None,
            storage: occupied_storage,
            ..detached.machine
        },
        slot_value: Some(value),
        ..detached
    };
    check_row(attempt, &mut rows, &published)?;
    let continuing_pop = CommitRow {
        phase: CommitPhase::PopContinuingDrive,
        task: continuing,
        machine: CalleeState {
            queue: [None; 6],
            queue_len: 0,
            ..published.machine
        },
        ..published
    };
    check_row(attempt, &mut rows, &continuing_pop)?;
    let next = source.next_drive;
    let steps = steps.checked_add(fuel).ok_or_else(mismatch)?;
    let next_fuel = CommitRow {
        phase: CommitPhase::ContinuingFuel,
        machine: CalleeState {
            steps,
            ..continuing_pop.machine
        },
        origin: next.origin,
        prospective: Some(steps),
        ..continuing_pop
    };
    check_row(attempt, &mut rows, &next_fuel)?;
    if let Some(block) = next.goto {
        let queued = NextTask {
            operation: next.operation,
            nominal_ordinal: None,
            origin: next.origin.span,
            ..continuing
        };
        check_row(
            attempt,
            &mut rows,
            &CommitRow {
                phase: CommitPhase::QueueGotoDrive,
                machine: CalleeState {
                    queue: [Some(queued), None, None, None, None, None],
                    queue_len: 1,
                    statement_cursor: 0,
                    ..next_fuel.machine
                },
                block,
                prospective: None,
                ..next_fuel
            },
        )?;
    }
    check(attempt, rows.next().is_none(), true)
}

/// Validate the first Commit and following Drive rows from the original seed
/// and root source, including retained state at the publication and fuel cuts.
pub(super) fn validate_rows(
    admitted: &AdmittedAttempt<'_, '_>,
    input: &CalleeState,
    rows: &[CommitRow],
) -> Result<(), ExecutionError> {
    validate_rows_inner(admitted, input, rows).map_err(|error| admitted.attempt().fail(error))
}
