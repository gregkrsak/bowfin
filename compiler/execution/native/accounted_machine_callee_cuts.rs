//! One-axis configured limits through the independently checked callee segment.
//!
//! The caller supplies the already source-checked following cuts and callee
//! chronology under the same attempt. The partition owns only diagnostic rows.
//! It never executes a queued task or turns a passing axis into a replay claim.

use super::super::{CheckedExecutable, ExecutionError, ExecutionLimits};
use super::accounted_machine_callee::{CalleeGate, CalleePhase, CalleePrefix, CalleeState};
use super::accounted_machine_follow_cuts::{
    FollowCommitted, FollowCutClass, FollowCutDimension, FollowCutPartitions,
};
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::hir::FunctionId;

const DIMENSIONS: [FollowCutDimension; 4] = [
    FollowCutDimension::Fuel,
    FollowCutDimension::CallDepth,
    FollowCutDimension::ExpressionDepth,
    FollowCutDimension::WorkingStorage,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CalleeCutOutcome {
    Earlier(FollowCutClass),
    Blocked {
        /// Identifies the executing Task in the same checked chronology.
        row: usize,
        phase: CalleePhase,
        gate: CalleeGate,
        // The checked snapshot includes detached scratch operands, when any.
        // Those do not count as committed stack or slot publications.
        before: CalleeState,
    },
    Endpoint {
        phase: CalleePhase,
        committed: CalleeState,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CalleeCutClass {
    pub(super) dimension: FollowCutDimension,
    pub(super) inclusive_min: u64,
    pub(super) inclusive_max: u64,
    pub(super) representative: u64,
    pub(super) outcome: CalleeCutOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CalleeCutMaxima {
    pub(super) queue_len: u8,
    pub(super) committed_storage: u64,
    pub(super) required_storage: u64,
}

pub(super) struct CalleeCutPartitions {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) rows: Vec<CalleeCutClass>,
    pub(super) maxima: CalleeCutMaxima,
}

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity("N1 callee machine cut partition"))
}

fn require(attempt: &Attempt<'_>, predicate: impl FnOnce() -> bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if predicate() {
        Ok(())
    } else {
        Err(mismatch(attempt))
    }
}

fn maximum(attempt: &Attempt<'_>, dimension: FollowCutDimension) -> Result<u64, ExecutionError> {
    let limits = ExecutionLimits::MAX;
    let value = match dimension {
        FollowCutDimension::Fuel => return Ok(limits.steps),
        FollowCutDimension::CallDepth => limits.call_depth,
        FollowCutDimension::ExpressionDepth => limits.expression_depth,
        FollowCutDimension::WorkingStorage => limits.working_storage,
    };
    u64::try_from(value).map_err(|_| mismatch(attempt))
}

fn axis(gate: NextGate) -> FollowCutDimension {
    match gate {
        NextGate::Fuel => FollowCutDimension::Fuel,
        NextGate::CallDepth => FollowCutDimension::CallDepth,
        NextGate::ExpressionDepth => FollowCutDimension::ExpressionDepth,
        NextGate::Storage => FollowCutDimension::WorkingStorage,
    }
}

fn inputs(
    admitted: &AdmittedAttempt<'_, '_>,
    inherited: &FollowCutPartitions,
    callee: &CalleePrefix,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let executable = admitted.contract().executable as *const CheckedExecutable;
    if inherited.request_id != attempt.request_identity()
        || inherited.attempt_id != attempt.identity()
        || inherited.root != attempt.root()
        || inherited.executable != executable
        || callee.request_id != attempt.request_identity()
        || callee.attempt_id != attempt.identity()
        || callee.root != attempt.root()
        || callee.executable != executable
        || admitted.contract().entry() != attempt.root()
    {
        return Err(ExecutionError::integrity("N1 foreign callee machine cut"));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    require(attempt, || matches!(attempt.root().0, 2 | 3 | 6))?;
    require(attempt, || !callee.rows.is_empty())
}

fn compare_entry(
    attempt: &Attempt<'_>,
    prior: &FollowCommitted,
    actual: &CalleeState,
) -> Result<(), ExecutionError> {
    let mut queued = 0u8;
    for (previous, current) in prior.queue.iter().zip(&actual.queue) {
        require(attempt, || match (previous, current) {
            (Some(previous), Some(current)) if previous.kind == NextTaskKind::Commit => {
                // The callee checker independently verifies the destination
                // added to the existing Commit as the tail begins.
                previous.payload == NextPayload::None
                    && matches!(current.payload, NextPayload::Commit(_))
                    && *previous
                        == NextTask {
                            payload: NextPayload::None,
                            ..*current
                        }
            }
            _ => previous == current,
        })?;
        if previous.is_some() {
            queued = queued.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        }
    }
    require(attempt, || actual.queue[5].is_none())?;
    require(attempt, || actual.queue_len == queued)?;
    require(attempt, || actual.queue_capacity == prior.queue_capacity)?;
    require(attempt, || actual.frame_count == prior.frame_count)?;
    require(attempt, || actual.frame_capacity == prior.frame_capacity)?;
    require(attempt, || actual.slot_count == prior.slot_count)?;
    require(attempt, || actual.slot_capacity == prior.slot_capacity)?;
    require(attempt, || {
        actual.statement_cursor == prior.statement_cursor
    })?;
    require(attempt, || actual.steps == prior.steps)?;
    require(attempt, || actual.storage == prior.storage)?;
    require(attempt, || prior.values_len == 0 && prior.value.is_none())?;
    require(attempt, || {
        actual.values_len == 0 && actual.values == [None; 2]
    })?;
    require(attempt, || actual.values_capacity == prior.values_capacity)?;
    require(attempt, || {
        actual.held.is_none() && actual.left_operand.is_none()
    })
}

fn class(
    dimension: FollowCutDimension,
    inclusive_min: u64,
    inclusive_max: u64,
    outcome: CalleeCutOutcome,
) -> CalleeCutClass {
    CalleeCutClass {
        dimension,
        inclusive_min,
        inclusive_max,
        representative: inclusive_min,
        outcome,
    }
}

// The producer sweeps increasing *requirements*, not individual limits. A
// requirement lower than a successful earlier one is also preempted: the
// underlying storage count may fall when a value is detached from its stack.
fn produce(
    attempt: &Attempt<'_>,
    inherited: &FollowCutPartitions,
    callee: &CalleePrefix,
    mut emit: impl FnMut(CalleeCutClass) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    let entry = &callee.rows.first().ok_or_else(|| mismatch(attempt))?.before;
    let endpoint = callee.rows.last().ok_or_else(|| mismatch(attempt))?;
    for dimension in DIMENSIONS {
        let mut start = None;
        for prior in &inherited.rows {
            attempt.work(1)?;
            if prior.dimension != dimension {
                continue;
            }
            if prior.failed_at.is_some() {
                emit(class(
                    dimension,
                    prior.inclusive_min,
                    prior.inclusive_max,
                    CalleeCutOutcome::Earlier(*prior),
                ))?;
            } else {
                require(attempt, || start.is_none())?;
                compare_entry(attempt, &prior.committed, entry)?;
                start = Some(prior.inclusive_min);
            }
        }
        let mut start = start.ok_or_else(|| mismatch(attempt))?;
        let limit_maximum = maximum(attempt, dimension)?;
        for (index, row) in callee.rows.iter().enumerate() {
            attempt.work(1)?;
            let Some(gate) = row.gate else { continue };
            if axis(gate.kind) != dimension || gate.prospective <= start {
                continue;
            }
            require(attempt, || gate.prospective <= limit_maximum)?;
            emit(class(
                dimension,
                start,
                gate.prospective - 1,
                CalleeCutOutcome::Blocked {
                    row: index,
                    phase: row.phase,
                    gate,
                    before: row.before,
                },
            ))?;
            start = gate.prospective;
        }
        emit(class(
            dimension,
            start,
            limit_maximum,
            CalleeCutOutcome::Endpoint {
                phase: endpoint.phase,
                committed: endpoint.after,
            },
        ))?;
    }
    Ok(())
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    inherited: &FollowCutPartitions,
    callee: &CalleePrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<CalleeCutPartitions, ExecutionError> {
    inputs(admitted, inherited, callee, cleanup)?;
    let attempt = admitted.attempt();
    let mut count = 0usize;
    let mut required_storage = None;
    produce(attempt, inherited, callee, |row| {
        attempt.work(1)?;
        count = count.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        if row.dimension == FollowCutDimension::WorkingStorage
            && matches!(row.outcome, CalleeCutOutcome::Endpoint { .. })
        {
            required_storage = Some(row.inclusive_min);
        }
        Ok(())
    })?;
    let required_storage = required_storage.ok_or_else(|| mismatch(attempt))?;
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, count, cleanup)?;
    produce(attempt, inherited, callee, |row| {
        require(attempt, || rows.len() < count)?;
        rows.push(row);
        Ok(())
    })?;
    require(attempt, || rows.len() == count)?;
    let (queue_len, committed_storage) = tail_peaks(attempt, inherited, callee)?;
    require(attempt, || required_storage >= committed_storage)?;
    Ok(CalleeCutPartitions {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        rows,
        maxima: CalleeCutMaxima {
            queue_len,
            committed_storage,
            required_storage,
        },
    })
}

// Previously checked Task capacity never decreases in this prefix. The tail
// must actually attain at least the inherited final capacity to prove its
// largest queue length is the cumulative maximum. Similarly, every earlier
// committed storage state is bounded by the earlier passing storage floor,
// which the tail must reach or exceed. Neither bound alone proves a maximum.
fn tail_peaks(
    attempt: &Attempt<'_>,
    inherited: &FollowCutPartitions,
    callee: &CalleePrefix,
) -> Result<(u8, u64), ExecutionError> {
    let prior = inherited.rows.last().ok_or_else(|| mismatch(attempt))?;
    require(attempt, || {
        prior.dimension == FollowCutDimension::WorkingStorage
    })?;
    require(attempt, || prior.failed_at.is_none())?;
    let mut queue = 0;
    let mut storage = 0;
    for row in &callee.rows {
        for state in [&row.before, &row.after] {
            attempt.work(1)?;
            queue = queue.max(state.queue_len);
            storage = storage.max(state.storage);
        }
    }
    require(attempt, || queue >= prior.committed.queue_capacity)?;
    require(attempt, || storage >= prior.inclusive_min)?;
    Ok((queue, storage))
}

// Independent point trial: execute no transitions and choose the first failed
// gate in source-checked chronology for this exact limit. This does not call
// the producer's threshold sweep and never uses candidate intervals as input.
fn trial(
    attempt: &Attempt<'_>,
    inherited: &FollowCutPartitions,
    callee: &CalleePrefix,
    dimension: FollowCutDimension,
    limit: u64,
) -> Result<CalleeCutOutcome, ExecutionError> {
    let mut covering = None;
    for prior in &inherited.rows {
        attempt.work(1)?;
        if prior.dimension == dimension
            && limit >= prior.inclusive_min
            && limit <= prior.inclusive_max
        {
            require(attempt, || covering.is_none())?;
            covering = Some(prior);
        }
    }
    let prior = covering.ok_or_else(|| mismatch(attempt))?;
    attempt.work(1)?;
    if prior.failed_at.is_some() {
        return Ok(CalleeCutOutcome::Earlier(*prior));
    }
    for (index, row) in callee.rows.iter().enumerate() {
        attempt.work(1)?;
        if let Some(gate) = row.gate {
            if axis(gate.kind) == dimension && limit < gate.prospective {
                return Ok(CalleeCutOutcome::Blocked {
                    row: index,
                    phase: row.phase,
                    gate,
                    before: row.before,
                });
            }
        }
    }
    let last = callee.rows.last().ok_or_else(|| mismatch(attempt))?;
    Ok(CalleeCutOutcome::Endpoint {
        phase: last.phase,
        committed: last.after,
    })
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    inherited: &FollowCutPartitions,
    callee: &CalleePrefix,
    candidate: &CalleeCutPartitions,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    if candidate.request_id != attempt.request_identity()
        || candidate.attempt_id != attempt.identity()
        || candidate.root != attempt.root()
        || candidate.executable != admitted.contract().executable
    {
        return Err(ExecutionError::integrity("N1 foreign callee machine cut"));
    }
    inputs(admitted, inherited, callee, cleanup)?;
    let entry = &callee.rows.first().ok_or_else(|| mismatch(attempt))?.before;
    for prior in &inherited.rows {
        attempt.work(1)?;
        if prior.failed_at.is_none() {
            compare_entry(attempt, &prior.committed, entry)?;
        }
    }

    let mut candidate_rows = candidate.rows.iter();
    for dimension in DIMENSIONS {
        let mut next_min = 1;
        let mut previous = None;
        let maximum = maximum(attempt, dimension)?;
        while next_min <= maximum {
            attempt.work(1)?;
            let row = candidate_rows.next().ok_or_else(|| mismatch(attempt))?;
            require(attempt, || row.dimension == dimension)?;
            require(attempt, || row.inclusive_min == next_min)?;
            require(attempt, || row.representative == next_min)?;
            require(attempt, || {
                (next_min..=maximum).contains(&row.inclusive_max)
            })?;
            let first = trial(attempt, inherited, callee, dimension, next_min)?;
            let last = trial(attempt, inherited, callee, dimension, row.inclusive_max)?;
            // For a fixed axis, the first-failure row only advances as the
            // limit grows. Equal endpoint trials therefore prove the entire
            // interval. Equal neighboring outcomes would be an artificial split.
            require(attempt, || row.outcome == first)?;
            require(attempt, || row.outcome == last)?;
            attempt.work(1)?;
            if previous == Some(first) {
                return Err(attempt.fail(ExecutionError::integrity(
                    "N1 nonmaximal callee machine cut",
                )));
            }
            previous = Some(first);
            next_min = row
                .inclusive_max
                .checked_add(1)
                .ok_or_else(|| mismatch(attempt))?;
        }
    }
    require(attempt, || candidate_rows.next().is_none())?;

    let (queue_len, committed_storage) = tail_peaks(attempt, inherited, callee)?;
    let claimed = candidate.maxima;
    require(attempt, || claimed.queue_len == queue_len)?;
    require(attempt, || claimed.committed_storage == committed_storage)?;
    require(attempt, || claimed.required_storage >= committed_storage)?;
    let storage_limit = maximum(attempt, FollowCutDimension::WorkingStorage)?;
    require(attempt, || claimed.required_storage <= storage_limit)?;
    let at = trial(
        attempt,
        inherited,
        callee,
        FollowCutDimension::WorkingStorage,
        claimed.required_storage,
    )?;
    require(attempt, || matches!(at, CalleeCutOutcome::Endpoint { .. }))?;
    if let Some(neighbor) = claimed.required_storage.checked_sub(1).filter(|&n| n > 0) {
        let below = trial(
            attempt,
            inherited,
            callee,
            FollowCutDimension::WorkingStorage,
            neighbor,
        )?;
        require(attempt, || {
            !matches!(below, CalleeCutOutcome::Endpoint { .. })
        })?;
    }
    Ok(())
}
