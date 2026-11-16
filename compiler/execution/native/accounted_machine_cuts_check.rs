//! Independently checked valid-limit partitions for the first machine prefix.
//!
//! The expected failed-gate state comes from original MIR and the predecessor
//! interpreter's start/enter/Drive/task ordering. Neither a proposed prefix
//! row nor the cut producer supplies an expected queue, gate, or threshold.
//! This scope ends before the first queued Eval is consumed.

use super::super::{CheckedExecutable, ExecutionError, ExecutionLimits};
use super::accounted_machine_cuts::{
    CutDimension, InitialCutPartitions, PrefixCommitted, PrefixCutClass,
};
use super::accounted_machine_prefix::{PrefixGate, PrefixPhase, QueueAction, QueuedTask};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::lexer::Span;
use crate::mir::{Statement, Terminator};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original initial-cut partition")
}

fn paid<T: PartialEq>(attempt: &Attempt<'_>, actual: T, expected: T) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if actual != expected {
        return Err(mismatch());
    }
    Ok(())
}

fn add(left: usize, right: usize) -> Result<usize, ExecutionError> {
    left.checked_add(right).ok_or_else(mismatch)
}

fn as_u64(value: usize) -> Result<u64, ExecutionError> {
    u64::try_from(value).map_err(|_| mismatch())
}

struct Source {
    entry: Span,
    site: Span,
    expression: Span,
    site_operation: u32,
    expression_operation: u32,
    is_let: bool,
    frame_storage: u64,
    initial_storage: u64,
    slot_storage: u64,
    two_task_storage: u64,
    final_storage: u64,
    fuel_unit: u64,
}

/// This traversal is separate from the successful-row checker. It reads MIR
/// block zero through the selected entry, identifies the exact first source
/// site and top-level expression by retained pointer, and computes static IDs
/// from Contract site ordinals and preceding function entries.
fn source(admitted: &AdmittedAttempt<'_, '_>) -> Result<Source, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let executable = contract.executable;
    let root = attempt.root();
    let mut position = None;
    for (index, function) in contract.functions().iter().enumerate() {
        attempt.work(1)?;
        if *function == root {
            attempt.work(1)?;
            if position.replace(index).is_some() {
                return Err(mismatch());
            }
        }
    }
    let position = position.ok_or_else(mismatch)?;
    let mut source_function = None;
    for candidate in executable.mir.functions() {
        attempt.work(1)?;
        if candidate.function() == root {
            attempt.work(1)?;
            if source_function.replace(candidate).is_some() {
                return Err(mismatch());
            }
        }
    }
    let mir = source_function.ok_or_else(mismatch)?;
    attempt.work(1)?;
    let hir = executable
        .program
        .functions()
        .get(root.0)
        .ok_or_else(mismatch)?;
    paid(attempt, hir.id(), root)?;
    attempt.work(1)?;
    let ordinary = hir.as_ordinary().ok_or_else(mismatch)?;
    attempt.work(1)?;
    if !ordinary.parameters.is_empty() {
        return Err(mismatch());
    }
    // The default Machine has no replay controller; selected trusted
    // operations would be rejected by Machine::start before its entry fuel.
    for operation in &executable.program.resources.operations {
        attempt.work(1)?;
        if operation.function == root {
            return Err(mismatch());
        }
    }
    let entry = hir.span();
    let mut first_block = None;
    for (index, (id, block)) in mir.blocks().enumerate() {
        attempt.work(1)?;
        if id == mir.entry() {
            attempt.work(1)?;
            if first_block.replace((index, block)).is_some() {
                return Err(mismatch());
            }
        }
    }
    let (block_index, block) = first_block.ok_or_else(mismatch)?;
    attempt.work(1)?;
    if mir.cleanup.is_some() {
        return Err(mismatch());
    }
    attempt.work(1)?;
    if let Some(flow) = &mir.temporaries {
        for point in &flow.points {
            attempt.work(1)?;
            if point.block == mir.entry() {
                attempt.work(1)?;
                if point.statement == 0 {
                    return Err(mismatch());
                }
            }
        }
    }
    let mut origin_index = None;
    for (index, candidate) in executable.mir.functions().iter().enumerate() {
        attempt.work(1)?;
        if candidate.function() == root {
            attempt.work(1)?;
            if origin_index.replace(index).is_some() {
                return Err(mismatch());
            }
        }
    }
    let index = origin_index.ok_or_else(mismatch)?;
    attempt.work(1)?;
    let block_origin = executable
        .origins
        .get(index)
        .and_then(|origins| origins.get(block_index))
        .ok_or_else(mismatch)?;
    // For the frozen four roots, original entry is block zero. If that changes,
    // an independent source block/ordinal proof must replace this narrow slice.
    attempt.work(1)?;
    if mir.entry().0 != 0 {
        return Err(mismatch());
    }
    attempt.work(1)?;
    let (is_let, site_span, expr, role) = if let Some(statement) = block.statements().first() {
        let Statement::Let {
            initializer, span, ..
        } = statement
        else {
            return Err(mismatch());
        };
        (
            true,
            *span,
            initializer,
            super::super::contract::Role::Statement,
        )
    } else {
        attempt.work(1)?;
        let Terminator::Return { value } = block.terminator() else {
            return Err(mismatch());
        };
        (
            false,
            block_origin.span,
            value,
            super::super::contract::Role::Terminator,
        )
    };
    let mut first_root_ordinal = None;
    let mut first_site = None;
    let mut first_expr = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function != root {
            continue;
        }
        attempt.work(1)?;
        first_root_ordinal =
            Some(first_root_ordinal.map_or(site.ordinal, |old: usize| old.min(site.ordinal)));
        attempt.work(1)?;
        if site.block != mir.entry() {
            continue;
        }
        attempt.work(1)?;
        if site.statement != 0 {
            continue;
        }
        attempt.work(1)?;
        if site.role == role {
            attempt.work(1)?;
            if site.origin == site_span {
                attempt.work(1)?;
                if first_site.replace(site.ordinal).is_some() {
                    return Err(mismatch());
                }
            }
        }
        attempt.work(1)?;
        if site.role == super::super::contract::Role::Expression {
            attempt.work(1)?;
            if site.origin != expr.span {
                continue;
            }
            let mut exact = false;
            for (value, ordinal) in contract.expressions() {
                attempt.work(1)?;
                if *ordinal == site.ordinal {
                    attempt.work(1)?;
                    exact |= std::ptr::eq(*value, expr);
                }
            }
            if exact {
                attempt.work(1)?;
                if first_expr.replace(site.ordinal).is_some() {
                    return Err(mismatch());
                }
            }
        }
    }
    let earliest = first_root_ordinal.ok_or_else(mismatch)?;
    let first = first_site.ok_or_else(mismatch)?;
    paid(attempt, first, earliest)?;
    let expr_ordinal = first_expr.ok_or_else(mismatch)?;
    let site_operation = u32::try_from(add(add(first, position)?, 1)?).map_err(|_| mismatch())?;
    let expression_operation =
        u32::try_from(add(add(expr_ordinal, position)?, 1)?).map_err(|_| mismatch())?;
    attempt.work(1)?;
    for operation in [site_operation, expression_operation] {
        attempt.work(1)?;
        if operation >= 64 {
            return Err(mismatch());
        }
    }
    attempt.work(1)?;
    let schedule = contract.schedule();
    let frame = schedule.machine[0];
    let task = schedule.machine[1];
    let slot = schedule.machine[3];
    for quantity in [frame, task, slot] {
        attempt.work(1)?;
        if quantity == 0 {
            return Err(mismatch());
        }
    }
    let frame_storage = as_u64(frame)?;
    let initial_storage = as_u64(add(frame, task)?)?;
    let slot_storage = as_u64(add(add(frame, task)?, slot)?)?;
    let two_task_storage = as_u64(add(
        add(frame, task.checked_mul(2).ok_or_else(mismatch)?)?,
        slot,
    )?)?;
    let final_storage = if is_let {
        as_u64(add(
            add(frame, task.checked_mul(3).ok_or_else(mismatch)?)?,
            slot,
        )?)?
    } else {
        as_u64(add(frame, task.checked_mul(2).ok_or_else(mismatch)?)?)?
    };
    attempt.work(1)?;
    let fuel_unit = contract.schema().fuel_unit();
    if fuel_unit != 1 {
        return Err(mismatch());
    }
    attempt.work(1)?;
    if final_storage > ExecutionLimits::MAX.working_storage as u64 {
        return Err(mismatch());
    }
    Ok(Source {
        entry,
        site: site_span,
        expression: expr.span,
        site_operation,
        expression_operation,
        is_let,
        frame_storage,
        initial_storage,
        slot_storage,
        two_task_storage,
        final_storage,
        fuel_unit,
    })
}

fn task(
    attempt: &Attempt<'_>,
    action: QueueAction,
    operation: u32,
    occurrence: u32,
    origin: Span,
    expression: Option<Span>,
) -> QueuedTask {
    QueuedTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        action,
        frame: 0,
        operation,
        occurrence,
        origin,
        expression,
    }
}

fn committed(
    queue: [Option<QueuedTask>; 3],
    queue_capacity: u8,
    frame_count: u8,
    slot_count: u8,
    slot_capacity: u8,
    statement_cursor: u8,
    steps: u64,
    storage: u64,
) -> PrefixCommitted {
    PrefixCommitted {
        queue,
        queue_capacity,
        frame_count,
        frame_capacity: frame_count,
        slot_count,
        slot_capacity,
        statement_cursor,
        steps,
        storage,
    }
}

fn compare_queue(
    attempt: &Attempt<'_>,
    actual: &[Option<QueuedTask>; 3],
    expected: &[Option<QueuedTask>; 3],
) -> Result<(), ExecutionError> {
    for (actual, expected) in actual.iter().zip(expected) {
        attempt.work(1)?;
        match (actual, expected) {
            (None, None) => (),
            (Some(a), Some(b)) => {
                paid(attempt, a.request_id, b.request_id)?;
                paid(attempt, a.attempt_id, b.attempt_id)?;
                paid(attempt, a.root, b.root)?;
                paid(attempt, a.action, b.action)?;
                paid(attempt, a.frame, b.frame)?;
                paid(attempt, a.operation, b.operation)?;
                paid(attempt, a.occurrence, b.occurrence)?;
                paid(attempt, a.origin, b.origin)?;
                paid(attempt, a.expression, b.expression)?;
            }
            _ => return Err(mismatch()),
        }
    }
    Ok(())
}

fn compare_state(
    attempt: &Attempt<'_>,
    actual: &PrefixCommitted,
    expected: &PrefixCommitted,
) -> Result<(), ExecutionError> {
    compare_queue(attempt, &actual.queue, &expected.queue)?;
    paid(attempt, actual.queue_capacity, expected.queue_capacity)?;
    paid(attempt, actual.frame_count, expected.frame_count)?;
    paid(attempt, actual.frame_capacity, expected.frame_capacity)?;
    paid(attempt, actual.slot_count, expected.slot_count)?;
    paid(attempt, actual.slot_capacity, expected.slot_capacity)?;
    paid(attempt, actual.statement_cursor, expected.statement_cursor)?;
    paid(attempt, actual.steps, expected.steps)?;
    paid(attempt, actual.storage, expected.storage)
}

struct Cursor<'a, 'r> {
    attempt: &'a Attempt<'r>,
    rows: &'a [PrefixCutClass],
    next: usize,
}
impl Cursor<'_, '_> {
    fn class(
        &mut self,
        dimension: CutDimension,
        inclusive_min: u64,
        inclusive_max: u64,
        failed_at: Option<PrefixPhase>,
        failed_gate: Option<PrefixGate>,
        failed_origin: Option<Span>,
        prospective: u64,
        state: PrefixCommitted,
    ) -> Result<(), ExecutionError> {
        self.attempt.work(1)?;
        if inclusive_min > inclusive_max {
            return Err(mismatch());
        }
        self.attempt.work(1)?;
        let maximum = match dimension {
            CutDimension::Fuel => ExecutionLimits::MAX.steps,
            CutDimension::WorkingStorage => ExecutionLimits::MAX.working_storage as u64,
        };
        if inclusive_max > maximum {
            return Err(mismatch());
        }
        let actual = self.rows.get(self.next).ok_or_else(mismatch)?;
        paid(self.attempt, actual.dimension, dimension)?;
        paid(self.attempt, actual.inclusive_min, inclusive_min)?;
        paid(self.attempt, actual.inclusive_max, inclusive_max)?;
        paid(self.attempt, actual.representative, inclusive_min)?;
        paid(self.attempt, actual.failed_at, failed_at)?;
        paid(self.attempt, actual.failed_gate, failed_gate)?;
        paid(self.attempt, actual.failed_origin, failed_origin)?;
        paid(self.attempt, actual.failed_expression, None)?;
        paid(self.attempt, actual.prospective, prospective)?;
        compare_state(self.attempt, &actual.committed, &state)?;
        self.next = self.next.checked_add(1).ok_or_else(mismatch)?;
        Ok(())
    }
    fn finish(&self) -> Result<(), ExecutionError> {
        paid(self.attempt, self.next, self.rows.len())
    }
}

/// All represented limits are valid pre-admission overrides: zero is excluded
/// by ExecutionLimits::validate, and depth one suffices until Eval is consumed.
/// There is no fabricated zero-fuel or zero-depth machine failure.
pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &InitialCutPartitions,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    if proposal.request_id != attempt.request_identity()
        || proposal.attempt_id != attempt.identity()
        || proposal.root != attempt.root()
        || proposal.executable != admitted.contract().executable as *const CheckedExecutable
        || admitted.contract().entry() != attempt.root()
    {
        return Err(ExecutionError::integrity(
            "N1 foreign initial-cut partition",
        ));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    validate_inner(admitted, proposal).map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &InitialCutPartitions,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let source = source(admitted)?;
    let s = task(
        attempt,
        QueueAction::Drive,
        source.site_operation,
        1,
        source.site,
        None,
    );
    let finish = task(
        attempt,
        if source.is_let {
            QueueAction::Commit
        } else {
            QueueAction::Return
        },
        source.site_operation,
        1,
        source.site,
        None,
    );
    let eval = task(
        attempt,
        QueueAction::Eval,
        source.expression_operation,
        2,
        source.site,
        Some(source.expression),
    );
    let empty = [None; 3];
    let before_drive = committed(
        empty,
        1,
        1,
        0,
        0,
        0,
        source.fuel_unit,
        source.initial_storage,
    );
    let mut cursor = Cursor {
        attempt,
        rows: &proposal.rows,
        next: 0,
    };
    cursor.class(
        CutDimension::Fuel,
        1,
        source.fuel_unit,
        Some(PrefixPhase::FirstSiteFuel),
        Some(PrefixGate::Fuel),
        Some(source.site),
        source
            .fuel_unit
            .checked_add(source.fuel_unit)
            .ok_or_else(mismatch)?,
        before_drive,
    )?;
    let final_state = if source.is_let {
        committed(
            [Some(s), Some(finish), Some(eval)],
            3,
            1,
            1,
            1,
            1,
            source.fuel_unit + source.fuel_unit,
            source.final_storage,
        )
    } else {
        committed(
            [Some(finish), Some(eval), None],
            2,
            1,
            0,
            0,
            0,
            source.fuel_unit + source.fuel_unit,
            source.final_storage,
        )
    };
    cursor.class(
        CutDimension::Fuel,
        source.fuel_unit + source.fuel_unit,
        ExecutionLimits::MAX.steps,
        None,
        None,
        None,
        0,
        final_state,
    )?;
    let no_frame = committed(empty, 0, 0, 0, 0, 0, source.fuel_unit, 0);
    cursor.class(
        CutDimension::WorkingStorage,
        1,
        source.frame_storage - 1,
        Some(PrefixPhase::FrameReserve),
        Some(PrefixGate::Storage),
        Some(source.entry),
        source.frame_storage,
        no_frame,
    )?;
    let frame_only = committed(empty, 0, 1, 0, 0, 0, source.fuel_unit, source.frame_storage);
    cursor.class(
        CutDimension::WorkingStorage,
        source.frame_storage,
        source.initial_storage - 1,
        Some(PrefixPhase::QueueRootDrive),
        Some(PrefixGate::Storage),
        Some(source.entry),
        source.initial_storage,
        frame_only,
    )?;
    if source.is_let {
        let continuation = committed(
            [Some(s), None, None],
            1,
            1,
            0,
            0,
            1,
            source.fuel_unit + source.fuel_unit,
            source.initial_storage,
        );
        cursor.class(
            CutDimension::WorkingStorage,
            source.initial_storage,
            source.slot_storage - 1,
            Some(PrefixPhase::SlotReserve),
            Some(PrefixGate::Storage),
            Some(source.site),
            source.slot_storage,
            continuation,
        )?;
        let slot = committed(
            [Some(s), None, None],
            1,
            1,
            1,
            1,
            1,
            source.fuel_unit + source.fuel_unit,
            source.slot_storage,
        );
        cursor.class(
            CutDimension::WorkingStorage,
            source.slot_storage,
            source.two_task_storage - 1,
            Some(PrefixPhase::QueueCommit),
            Some(PrefixGate::Storage),
            Some(source.site),
            source.two_task_storage,
            slot,
        )?;
        let commit = committed(
            [Some(s), Some(finish), None],
            2,
            1,
            1,
            1,
            1,
            source.fuel_unit + source.fuel_unit,
            source.two_task_storage,
        );
        cursor.class(
            CutDimension::WorkingStorage,
            source.two_task_storage,
            source.final_storage - 1,
            Some(PrefixPhase::QueueEval),
            Some(PrefixGate::Storage),
            Some(source.site),
            source.final_storage,
            commit,
        )?;
    } else {
        let ret = committed(
            [Some(finish), None, None],
            1,
            1,
            0,
            0,
            0,
            source.fuel_unit + source.fuel_unit,
            source.initial_storage,
        );
        cursor.class(
            CutDimension::WorkingStorage,
            source.initial_storage,
            source.final_storage - 1,
            Some(PrefixPhase::QueueEval),
            Some(PrefixGate::Storage),
            Some(source.site),
            source.final_storage,
            ret,
        )?;
    }
    cursor.class(
        CutDimension::WorkingStorage,
        source.final_storage,
        ExecutionLimits::MAX.working_storage as u64,
        None,
        None,
        None,
        0,
        final_state,
    )?;
    cursor.finish()
}
