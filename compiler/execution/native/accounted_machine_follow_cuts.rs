//! Valid one-dimensional limit partitions through the checked following Task
//! segment. This finite model stops at a queued callee return operand, or
//! at terminal Bool delivery for the short root.

use super::super::{CheckedExecutable, ExecutionError, ExecutionLimits};
use super::accounted_machine_follow::{FollowPhase, FollowPrefix, FollowRow};
use super::accounted_machine_next::{
    NextGate, NextPayload, NextPhase, NextPrefix, NextRow, NextTask, NextTaskKind,
};
use super::accounted_machine_prefix::{
    MachineTaskPrefix, PrefixGate, PrefixPhase, PrefixRow, QueueAction,
};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::hir::FunctionId;
use crate::lexer::Span;

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity(
        "N1 following machine cut partition",
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FollowCutDimension {
    Fuel,
    CallDepth,
    ExpressionDepth,
    WorkingStorage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FollowCombinedPhase {
    Initial(PrefixPhase),
    Next(NextPhase),
    Follow(FollowPhase),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FollowCommitted {
    pub(super) queue: [Option<NextTask>; 5],
    pub(super) queue_capacity: u8,
    pub(super) frame_count: u8,
    pub(super) frame_capacity: u8,
    pub(super) slot_count: u8,
    pub(super) slot_capacity: u8,
    pub(super) statement_cursor: u8,
    pub(super) values_len: u8,
    pub(super) values_capacity: u8,
    pub(super) value: Option<bool>,
    pub(super) pending_value: Option<bool>,
    pub(super) delivered: Option<bool>,
    pub(super) steps: u64,
    pub(super) storage: u64,
}

impl FollowCommitted {
    fn empty() -> Self {
        Self {
            queue: [None; 5],
            queue_capacity: 0,
            frame_count: 0,
            frame_capacity: 0,
            slot_count: 0,
            slot_capacity: 0,
            statement_cursor: 0,
            values_len: 0,
            values_capacity: 0,
            value: None,
            pending_value: None,
            delivered: None,
            steps: 0,
            storage: 0,
        }
    }
    fn initial(attempt: &Attempt<'_>, row: &PrefixRow) -> Result<Self, ExecutionError> {
        let mut queue = [None; 5];
        for (index, item) in row.queue.iter().enumerate() {
            attempt.work(1)?;
            let Some(item) = item else { continue };
            let kind = match item.action {
                QueueAction::Drive => NextTaskKind::Drive,
                QueueAction::Commit => NextTaskKind::Commit,
                QueueAction::Eval => NextTaskKind::Eval,
                QueueAction::Return => NextTaskKind::Return,
            };
            queue[index] = Some(NextTask {
                request_id: item.request_id,
                attempt_id: item.attempt_id,
                root: item.root,
                kind,
                frame: item.frame,
                operation: item.operation,
                nominal_ordinal: Some(item.occurrence),
                origin: item.origin,
                expression: item.expression,
                depth: if kind == NextTaskKind::Eval { 1 } else { 0 },
                payload: NextPayload::None,
            });
        }
        Ok(Self {
            queue,
            queue_capacity: row.queue_capacity,
            frame_count: row.frame_count,
            frame_capacity: row.frame_capacity,
            slot_count: row.slot_count,
            slot_capacity: row.slot_capacity,
            statement_cursor: row.statement_cursor,
            values_len: 0,
            values_capacity: 0,
            value: None,
            pending_value: None,
            delivered: None,
            steps: row.steps,
            storage: row.storage,
        })
    }
    fn next(attempt: &Attempt<'_>, row: &NextRow) -> Result<Self, ExecutionError> {
        let mut queue = [None; 5];
        for (destination, source) in queue.iter_mut().zip(&row.queue) {
            attempt.work(1)?;
            *destination = *source;
        }
        Ok(Self {
            queue,
            queue_capacity: row.queue_capacity,
            frame_count: row.frame_count,
            frame_capacity: row.frame_capacity,
            slot_count: row.slot_count,
            slot_capacity: row.slot_capacity,
            statement_cursor: row.statement_cursor,
            values_len: 0,
            values_capacity: 0,
            value: None,
            pending_value: None,
            delivered: None,
            steps: row.steps,
            storage: row.storage,
        })
    }
    fn follow(attempt: &Attempt<'_>, row: &FollowRow) -> Result<Self, ExecutionError> {
        let mut queue = [None; 5];
        for (destination, source) in queue.iter_mut().zip(&row.queue) {
            attempt.work(1)?;
            *destination = *source;
        }
        Ok(Self {
            queue,
            queue_capacity: row.queue_capacity,
            frame_count: row.frame_count,
            frame_capacity: row.frame_capacity,
            slot_count: row.slot_count,
            slot_capacity: row.slot_capacity,
            statement_cursor: row.statement_cursor,
            values_len: row.values_len,
            values_capacity: row.values_capacity,
            value: row.value,
            pending_value: row.pending_value,
            delivered: row.delivered,
            steps: row.steps,
            storage: row.storage,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FollowCutClass {
    pub(super) dimension: FollowCutDimension,
    pub(super) inclusive_min: u64,
    pub(super) inclusive_max: u64,
    pub(super) representative: u64,
    pub(super) failed_at: Option<FollowCombinedPhase>,
    pub(super) failed_gate: Option<NextGate>,
    pub(super) failed_origin: Option<Span>,
    pub(super) failed_expression: Option<Span>,
    pub(super) prospective: u64,
    /// The state before the failed gate, with no post-failure work.
    pub(super) committed: FollowCommitted,
}

pub(super) struct FollowCutPartitions {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) rows: Vec<FollowCutClass>,
}

#[derive(Clone, Copy)]
struct Gate {
    phase: FollowCombinedPhase,
    gate: NextGate,
    origin: Span,
    expression: Option<Span>,
    prospective: u64,
    before: FollowCommitted,
}

fn gates(
    attempt: &Attempt<'_>,
    initial: &MachineTaskPrefix,
    next: &NextPrefix,
    follow: &FollowPrefix,
    mut visit: impl FnMut(Gate) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    let mut before = FollowCommitted::empty();
    for row in &initial.rows {
        attempt.work(1)?;
        if let Some(gate) = row.gate {
            let (gate, prospective) = match gate {
                PrefixGate::Fuel => (NextGate::Fuel, row.steps),
                PrefixGate::CallDepth => (
                    NextGate::CallDepth,
                    u64::from(row.frame_count)
                        .checked_add(1)
                        .ok_or_else(|| mismatch(attempt))?,
                ),
                PrefixGate::Storage => (NextGate::Storage, row.storage),
            };
            visit(Gate {
                phase: FollowCombinedPhase::Initial(row.phase),
                gate,
                origin: row.origin,
                expression: None,
                prospective,
                before,
            })?;
        }
        before = FollowCommitted::initial(attempt, row)?;
    }
    for row in &next.rows {
        attempt.work(1)?;
        if let Some(gate) = row.gate {
            let prospective = match gate {
                NextGate::Fuel => row.steps,
                NextGate::CallDepth => u64::from(row.frame_count)
                    .checked_add(1)
                    .ok_or_else(|| mismatch(attempt))?,
                NextGate::ExpressionDepth => match row.phase {
                    NextPhase::ExpressionDepth => 1,
                    NextPhase::LeftDepth => 2,
                    _ => return Err(mismatch(attempt)),
                },
                NextGate::Storage => row.storage,
            };
            visit(Gate {
                phase: FollowCombinedPhase::Next(row.phase),
                gate,
                origin: row.origin,
                expression: row.expression,
                prospective,
                before,
            })?;
        }
        before = FollowCommitted::next(attempt, row)?;
    }
    for row in &follow.rows {
        attempt.work(1)?;
        if let Some(gate) = row.gate {
            let prospective = match gate {
                NextGate::Fuel => row.steps,
                NextGate::ExpressionDepth => {
                    if row.phase != FollowPhase::ShortLeftDepth {
                        return Err(mismatch(attempt));
                    }
                    2
                }
                NextGate::Storage => row.prospective_storage,
                NextGate::CallDepth => return Err(mismatch(attempt)),
            };
            visit(Gate {
                phase: FollowCombinedPhase::Follow(row.phase),
                gate,
                origin: row.origin,
                expression: row.expression,
                prospective,
                before,
            })?;
        }
        before = FollowCommitted::follow(attempt, row)?;
    }
    Ok(())
}

fn push(
    attempt: &Attempt<'_>,
    rows: &mut Vec<FollowCutClass>,
    capacity: usize,
    dimension: FollowCutDimension,
    lower: u64,
    upper: u64,
    gate: Option<Gate>,
    committed: FollowCommitted,
) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if lower == 0 {
        return Err(mismatch(attempt));
    }
    attempt.work(1)?;
    if lower > upper {
        return Err(mismatch(attempt));
    }
    attempt.work(1)?;
    if rows.len() >= capacity {
        return Err(mismatch(attempt));
    }
    rows.push(FollowCutClass {
        dimension,
        inclusive_min: lower,
        inclusive_max: upper,
        representative: lower,
        failed_at: gate.map(|g| g.phase),
        failed_gate: gate.map(|g| g.gate),
        failed_origin: gate.map(|g| g.origin),
        failed_expression: gate.and_then(|g| g.expression),
        prospective: gate.map_or(0, |g| g.prospective),
        committed,
    });
    Ok(())
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    initial: &MachineTaskPrefix,
    next: &NextPrefix,
    follow: &FollowPrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<FollowCutPartitions, ExecutionError> {
    let attempt = admitted.attempt();
    if initial.request_id != attempt.request_identity()
        || initial.attempt_id != attempt.identity()
        || initial.root != attempt.root()
        || initial.executable != admitted.contract().executable
        || next.request_id != attempt.request_identity()
        || next.attempt_id != attempt.identity()
        || next.root != attempt.root()
        || next.executable != admitted.contract().executable
        || follow.request_id != attempt.request_identity()
        || follow.attempt_id != attempt.identity()
        || follow.root != attempt.root()
        || follow.executable != admitted.contract().executable
        || admitted.contract().entry() != attempt.root()
    {
        return Err(ExecutionError::integrity(
            "N1 foreign following machine cut",
        ));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    let final_row = follow.rows.last().ok_or_else(|| mismatch(attempt))?;
    attempt.work(1)?;
    let expected = if attempt.root() == FunctionId(4) {
        FollowPhase::DeliverShortRoot
    } else {
        FollowPhase::QueueOperandEval
    };
    attempt.work(1)?;
    if final_row.phase != expected {
        return Err(mismatch(attempt));
    }
    let final_state = FollowCommitted::follow(attempt, final_row)?;
    let limits = ExecutionLimits::MAX;
    let maxima = [
        limits.steps,
        u64::try_from(limits.call_depth).map_err(|_| mismatch(attempt))?,
        u64::try_from(limits.expression_depth).map_err(|_| mismatch(attempt))?,
        u64::try_from(limits.working_storage).map_err(|_| mismatch(attempt))?,
    ];
    let dimensions = [
        FollowCutDimension::Fuel,
        FollowCutDimension::CallDepth,
        FollowCutDimension::ExpressionDepth,
        FollowCutDimension::WorkingStorage,
    ];
    let mut capacity = dimensions.len();
    for dimension in dimensions {
        let mut lower = 1_u64;
        gates(attempt, initial, next, follow, |gate| {
            let applies = matches!(
                (dimension, gate.gate),
                (FollowCutDimension::Fuel, NextGate::Fuel)
                    | (FollowCutDimension::CallDepth, NextGate::CallDepth)
                    | (
                        FollowCutDimension::ExpressionDepth,
                        NextGate::ExpressionDepth
                    )
                    | (FollowCutDimension::WorkingStorage, NextGate::Storage)
            );
            attempt.work(1)?;
            if !applies {
                return Ok(());
            }
            attempt.work(1)?;
            if gate.prospective < lower {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            if gate.prospective == lower {
                return Ok(());
            }
            capacity = capacity.checked_add(1).ok_or_else(|| mismatch(attempt))?;
            lower = gate.prospective;
            Ok(())
        })?;
    }
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, capacity, cleanup)?;
    for (index, dimension) in dimensions.iter().copied().enumerate() {
        let mut lower = 1_u64;
        gates(attempt, initial, next, follow, |gate| {
            let applies = matches!(
                (dimension, gate.gate),
                (FollowCutDimension::Fuel, NextGate::Fuel)
                    | (FollowCutDimension::CallDepth, NextGate::CallDepth)
                    | (
                        FollowCutDimension::ExpressionDepth,
                        NextGate::ExpressionDepth
                    )
                    | (FollowCutDimension::WorkingStorage, NextGate::Storage)
            );
            attempt.work(1)?;
            if !applies {
                return Ok(());
            }
            attempt.work(1)?;
            if gate.prospective < lower {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            if gate.prospective == lower {
                return Ok(());
            }
            attempt.work(1)?;
            if gate.prospective > maxima[index] {
                return Err(mismatch(attempt));
            }
            let upper = gate
                .prospective
                .checked_sub(1)
                .ok_or_else(|| mismatch(attempt))?;
            push(
                attempt,
                &mut rows,
                capacity,
                dimension,
                lower,
                upper,
                Some(gate),
                gate.before,
            )?;
            lower = gate.prospective;
            Ok(())
        })?;
        push(
            attempt,
            &mut rows,
            capacity,
            dimension,
            lower,
            maxima[index],
            None,
            final_state,
        )?;
    }
    attempt.work(1)?;
    if rows.len() != capacity {
        return Err(mismatch(attempt));
    }
    Ok(FollowCutPartitions {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        rows,
    })
}
