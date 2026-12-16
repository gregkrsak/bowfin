//! Valid one-dimensional configured-limit cuts through the checked initial and
//! next predecessor Task prefixes. Other limit dimensions remain nominal.
//!
//! A successful class means only that this finite color-free prefix continues;
//! it is not a full trace, a terminal receipt, or a replay authority.

use super::super::{CheckedExecutable, ExecutionError, ExecutionLimits};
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
    attempt.fail(ExecutionError::integrity("N1 next machine cut partition"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NextCutDimension {
    Fuel,
    CallDepth,
    ExpressionDepth,
    WorkingStorage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CombinedPhase {
    Initial(PrefixPhase),
    Next(NextPhase),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NextCommitted {
    pub(super) queue: [Option<NextTask>; 4],
    pub(super) queue_capacity: u8,
    pub(super) frame_count: u8,
    pub(super) frame_capacity: u8,
    pub(super) slot_count: u8,
    pub(super) slot_capacity: u8,
    pub(super) statement_cursor: u8,
    pub(super) steps: u64,
    pub(super) storage: u64,
}

impl NextCommitted {
    fn empty() -> Self {
        Self {
            queue: [None; 4],
            queue_capacity: 0,
            frame_count: 0,
            frame_capacity: 0,
            slot_count: 0,
            slot_capacity: 0,
            statement_cursor: 0,
            steps: 0,
            storage: 0,
        }
    }
    fn initial(attempt: &Attempt<'_>, row: &PrefixRow) -> Result<Self, ExecutionError> {
        let mut queue = [None; 4];
        for (at, item) in row.queue.iter().enumerate() {
            attempt.work(1)?;
            let Some(item) = item else { continue };
            let kind = match item.action {
                QueueAction::Drive => NextTaskKind::Drive,
                QueueAction::Commit => NextTaskKind::Commit,
                QueueAction::Eval => NextTaskKind::Eval,
                QueueAction::Return => NextTaskKind::Return,
            };
            queue[at] = Some(NextTask {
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
            steps: row.steps,
            storage: row.storage,
        })
    }
    fn next(row: &NextRow) -> Self {
        Self {
            queue: row.queue,
            queue_capacity: row.queue_capacity,
            frame_count: row.frame_count,
            frame_capacity: row.frame_capacity,
            slot_count: row.slot_count,
            slot_capacity: row.slot_capacity,
            statement_cursor: row.statement_cursor,
            steps: row.steps,
            storage: row.storage,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NextCutClass {
    pub(super) dimension: NextCutDimension,
    pub(super) inclusive_min: u64,
    pub(super) inclusive_max: u64,
    pub(super) representative: u64,
    pub(super) failed_at: Option<CombinedPhase>,
    pub(super) failed_gate: Option<NextGate>,
    pub(super) failed_origin: Option<Span>,
    pub(super) failed_expression: Option<Span>,
    /// Proposed fuel, depth, or live bytes at the first failed gate. Zero for
    /// the no-failure class within this deliberately finite prefix.
    pub(super) prospective: u64,
    /// Actual committed state before the failed gate; no post-cut Task runs.
    pub(super) committed: NextCommitted,
}

pub(super) struct NextCutPartitions {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) rows: Vec<NextCutClass>,
}

#[derive(Clone, Copy)]
struct Gate {
    phase: CombinedPhase,
    gate: NextGate,
    origin: Span,
    expression: Option<Span>,
    prospective: u64,
    before: NextCommitted,
}

fn gates(
    attempt: &Attempt<'_>,
    prefix: &MachineTaskPrefix,
    next: &NextPrefix,
    mut f: impl FnMut(Gate) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    let mut previous = NextCommitted::empty();
    for row in &prefix.rows {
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
            f(Gate {
                phase: CombinedPhase::Initial(row.phase),
                gate,
                origin: row.origin,
                expression: None,
                prospective,
                before: previous,
            })?;
        }
        previous = NextCommitted::initial(attempt, row)?;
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
            f(Gate {
                phase: CombinedPhase::Next(row.phase),
                gate,
                origin: row.origin,
                expression: row.expression,
                prospective,
                before: previous,
            })?;
        }
        previous = NextCommitted::next(row);
    }
    Ok(())
}

fn push(
    attempt: &Attempt<'_>,
    rows: &mut Vec<NextCutClass>,
    capacity: usize,
    dimension: NextCutDimension,
    lower: u64,
    upper: u64,
    gate: Option<Gate>,
    committed: NextCommitted,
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
    rows.push(NextCutClass {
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
    prefix: &MachineTaskPrefix,
    next: &NextPrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<NextCutPartitions, ExecutionError> {
    let attempt = admitted.attempt();
    // Association rejection is deliberately local and does not debit a foreign
    // request or mutate a candidate's original attempt.
    if prefix.request_id != attempt.request_identity()
        || prefix.attempt_id != attempt.identity()
        || prefix.root != attempt.root()
        || prefix.executable != admitted.contract().executable
        || next.request_id != attempt.request_identity()
        || next.attempt_id != attempt.identity()
        || next.root != attempt.root()
        || next.executable != admitted.contract().executable
        || admitted.contract().entry() != attempt.root()
    {
        return Err(ExecutionError::integrity(
            "N1 foreign next machine cut partition",
        ));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    let last = next.rows.last().ok_or_else(|| mismatch(attempt))?;
    attempt.work(1)?;
    let final_phase = if attempt.root() == FunctionId(4) {
        NextPhase::QueueLeft
    } else {
        NextPhase::QueueCalleeDrive
    };
    attempt.work(1)?;
    if last.phase != final_phase {
        return Err(mismatch(attempt));
    }
    let final_state = NextCommitted::next(last);

    let max = ExecutionLimits::MAX;
    let maxima = [
        max.steps,
        u64::try_from(max.call_depth).map_err(|_| mismatch(attempt))?,
        u64::try_from(max.expression_depth).map_err(|_| mismatch(attempt))?,
        u64::try_from(max.working_storage).map_err(|_| mismatch(attempt))?,
    ];
    let dimensions = [
        NextCutDimension::Fuel,
        NextCutDimension::CallDepth,
        NextCutDimension::ExpressionDepth,
        NextCutDimension::WorkingStorage,
    ];
    // Count boundary classes before fallible exact allocation. The count is
    // from reached checked gates, never a literal root-specific partition.
    let mut capacity = dimensions.len();
    for dimension in dimensions {
        let mut lower = 1u64;
        gates(attempt, prefix, next, |gate| {
            let matches = matches!(
                (dimension, gate.gate),
                (NextCutDimension::Fuel, NextGate::Fuel)
                    | (NextCutDimension::CallDepth, NextGate::CallDepth)
                    | (NextCutDimension::ExpressionDepth, NextGate::ExpressionDepth)
                    | (NextCutDimension::WorkingStorage, NextGate::Storage)
            );
            attempt.work(1)?;
            if !matches {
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
        let mut lower = 1u64;
        gates(attempt, prefix, next, |gate| {
            let matches = matches!(
                (dimension, gate.gate),
                (NextCutDimension::Fuel, NextGate::Fuel)
                    | (NextCutDimension::CallDepth, NextGate::CallDepth)
                    | (NextCutDimension::ExpressionDepth, NextGate::ExpressionDepth)
                    | (NextCutDimension::WorkingStorage, NextGate::Storage)
            );
            attempt.work(1)?;
            if !matches {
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
    Ok(NextCutPartitions {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        rows,
    })
}
