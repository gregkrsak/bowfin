//! One-axis extensions through compute's first `step` entry.
//!
//! The checked earlier failures remain in the earlier partitions. This table
//! replaces their four passing intervals with exact first-stop classes through
//! the queued `step` body Drive.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::CalleeGate;
use super::accounted_machine_callee_cuts::CalleeCutMaxima;
use super::accounted_machine_first_next::FirstNextState;
use super::accounted_machine_follow_cuts::FollowCutDimension;
use super::accounted_machine_next::NextGate;
use super::accounted_machine_post_commit_cuts::{PostCommitCutOutcome, PostCommitCuts};
use super::accounted_machine_step_entry::{StepEntry, StepEntryPhase, StepEntryState};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::hir::FunctionId;

const AXES: [(FollowCutDimension, NextGate); 4] = [
    (FollowCutDimension::Fuel, NextGate::Fuel),
    (FollowCutDimension::CallDepth, NextGate::CallDepth),
    (
        FollowCutDimension::ExpressionDepth,
        NextGate::ExpressionDepth,
    ),
    (FollowCutDimension::WorkingStorage, NextGate::Storage),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepEntryCutOutcome {
    Blocked {
        /// The exact Task and origin are in this checked step entry row.
        row: usize,
        phase: StepEntryPhase,
        gate: CalleeGate,
        before: StepEntryState,
    },
    Endpoint(StepEntryState),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StepEntryCut {
    pub(super) dimension: FollowCutDimension,
    pub(super) inclusive_min: u64,
    pub(super) inclusive_max: u64,
    pub(super) representative: u64,
    pub(super) outcome: StepEntryCutOutcome,
}

pub(super) struct StepEntryCuts {
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    executable: *const CheckedExecutable,
    pub(super) rows: Vec<StepEntryCut>,
    pub(super) maxima: CalleeCutMaxima,
}

impl StepEntryCuts {
    pub(super) fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        if self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || !std::ptr::eq(self.executable, admitted.contract().executable)
        {
            return Err(ExecutionError::integrity("N1 foreign step entry cuts"));
        }
        attempt.require_executable(admitted.contract().executable)
    }
}

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity("N1 step entry machine cuts"))
}

fn require(attempt: &Attempt<'_>, predicate: impl FnOnce() -> bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if predicate() {
        Ok(())
    } else {
        Err(mismatch(attempt))
    }
}

fn inherited_endpoint(
    attempt: &Attempt<'_>,
    prior: &PostCommitCuts,
    dimension: FollowCutDimension,
) -> Result<(u64, u64, FirstNextState), ExecutionError> {
    let mut matched = None;
    for row in &prior.rows {
        attempt.work(1)?;
        if row.dimension != dimension {
            continue;
        }
        if let PostCommitCutOutcome::EndpointFirstNext(committed) = row.outcome {
            require(attempt, || matched.is_none())?;
            matched = Some((row.inclusive_min, row.inclusive_max, committed));
        }
    }
    matched.ok_or_else(|| mismatch(attempt))
}

fn bind_inputs(
    admitted: &AdmittedAttempt<'_, '_>,
    prior: &PostCommitCuts,
    step: &StepEntry,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<StepEntryState, ExecutionError> {
    let attempt = admitted.attempt();
    if prior.request_id != attempt.request_identity()
        || prior.attempt_id != attempt.identity()
        || prior.root != attempt.root()
        || prior.executable != admitted.contract().executable
        || admitted.contract().entry() != attempt.root()
    {
        return Err(ExecutionError::integrity("N1 foreign step entry cuts"));
    }
    step.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    require(attempt, || attempt.root() == FunctionId(2))?;

    let first = step.rows.first().ok_or_else(|| mismatch(attempt))?;
    let last = step.rows.last().ok_or_else(|| mismatch(attempt))?;
    require(attempt, || first.phase == StepEntryPhase::PopTask)?;
    require(attempt, || first.before.frame.is_none())?;
    require(attempt, || !first.before.argument_completion)?;
    require(attempt, || last.phase == StepEntryPhase::QueueDrive)?;
    for (dimension, _) in AXES {
        let (lower, _, committed) = inherited_endpoint(attempt, prior, dimension)?;
        require(attempt, || first.before.next == committed)?;
        if dimension == FollowCutDimension::WorkingStorage {
            require(attempt, || lower == prior.maxima.required_storage)?;
        }
    }
    Ok(last.after)
}

fn blocked(
    index: usize,
    row: &super::accounted_machine_step_entry::StepEntryRow,
    gate: CalleeGate,
) -> StepEntryCutOutcome {
    StepEntryCutOutcome::Blocked {
        row: index,
        phase: row.phase,
        gate,
        before: row.before,
    }
}

fn sweep(
    attempt: &Attempt<'_>,
    prior: &PostCommitCuts,
    step: &StepEntry,
    endpoint: StepEntryState,
    mut emit: impl FnMut(StepEntryCut) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    for (dimension, kind) in AXES {
        let (mut lower, maximum, _) = inherited_endpoint(attempt, prior, dimension)?;
        for (index, row) in step.rows.iter().enumerate() {
            attempt.work(1)?;
            let Some(gate) = row.gate else { continue };
            if gate.kind != kind || gate.prospective <= lower {
                continue;
            }
            require(attempt, || gate.prospective <= maximum)?;
            emit(StepEntryCut {
                dimension,
                inclusive_min: lower,
                inclusive_max: gate.prospective - 1,
                representative: lower,
                outcome: blocked(index, row, gate),
            })?;
            lower = gate.prospective;
        }
        emit(StepEntryCut {
            dimension,
            inclusive_min: lower,
            inclusive_max: maximum,
            representative: lower,
            outcome: StepEntryCutOutcome::Endpoint(endpoint),
        })?;
    }
    Ok(())
}

fn maxima(
    attempt: &Attempt<'_>,
    step: &StepEntry,
    mut maxima: CalleeCutMaxima,
) -> Result<CalleeCutMaxima, ExecutionError> {
    for row in &step.rows {
        attempt.work(1)?;
        for state in [&row.before, &row.after] {
            attempt.work(1)?;
            let machine = &state.next.machine.machine;
            maxima.queue_len = maxima.queue_len.max(machine.queue_len);
            maxima.committed_storage = maxima.committed_storage.max(machine.storage);
        }
        if let Some(gate) = row.gate.filter(|gate| gate.kind == NextGate::Storage) {
            maxima.required_storage = maxima.required_storage.max(gate.prospective);
        }
    }
    require(attempt, || {
        maxima.committed_storage <= maxima.required_storage
    })?;
    Ok(maxima)
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    prior: &PostCommitCuts,
    step: &StepEntry,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<StepEntryCuts, ExecutionError> {
    let endpoint = bind_inputs(admitted, prior, step, cleanup)?;
    let attempt = admitted.attempt();
    let mut count = 0usize;
    sweep(attempt, prior, step, endpoint, |_| {
        attempt.work(1)?;
        count = count.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        Ok(())
    })?;
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, count, cleanup)?;
    sweep(attempt, prior, step, endpoint, |row| {
        require(attempt, || rows.len() < count)?;
        rows.push(row);
        Ok(())
    })?;
    require(attempt, || rows.len() == count)?;
    Ok(StepEntryCuts {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        rows,
        maxima: maxima(attempt, step, prior.maxima)?,
    })
}

fn trial(
    attempt: &Attempt<'_>,
    step: &StepEntry,
    kind: NextGate,
    limit: u64,
    endpoint: StepEntryState,
) -> Result<StepEntryCutOutcome, ExecutionError> {
    for (index, row) in step.rows.iter().enumerate() {
        attempt.work(1)?;
        if let Some(gate) = row.gate {
            if gate.kind == kind && gate.prospective > limit {
                return Ok(blocked(index, row, gate));
            }
        }
    }
    Ok(StepEntryCutOutcome::Endpoint(endpoint))
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    prior: &PostCommitCuts,
    step: &StepEntry,
    candidate: &StepEntryCuts,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    candidate.require(admitted)?;
    let attempt = admitted.attempt();
    let endpoint = bind_inputs(admitted, prior, step, cleanup)?;
    let mut rows = candidate.rows.iter();
    for (dimension, kind) in AXES {
        let (mut next, maximum, _) = inherited_endpoint(attempt, prior, dimension)?;
        let mut previous = None;
        while next <= maximum {
            let row = rows.next().ok_or_else(|| mismatch(attempt))?;
            require(attempt, || row.dimension == dimension)?;
            require(attempt, || row.inclusive_min == next)?;
            require(attempt, || row.representative == next)?;
            require(attempt, || (next..=maximum).contains(&row.inclusive_max))?;
            // With other axes fixed at valid upper limits, the first failed
            // gate only advances with increasing allowance. Matching endpoint
            // trials establish the class without the producer's sweep.
            let first = trial(attempt, step, kind, next, endpoint)?;
            let last = trial(attempt, step, kind, row.inclusive_max, endpoint)?;
            require(attempt, || row.outcome == first && row.outcome == last)?;
            require(attempt, || previous != Some(first))?;
            previous = Some(first);
            next = row
                .inclusive_max
                .checked_add(1)
                .ok_or_else(|| mismatch(attempt))?;
        }
    }
    require(attempt, || rows.next().is_none())?;
    let expected = maxima(attempt, step, prior.maxima)?;
    require(attempt, || candidate.maxima == expected)?;
    let storage = candidate.rows.last().ok_or_else(|| mismatch(attempt))?;
    require(attempt, || {
        storage.dimension == FollowCutDimension::WorkingStorage
    })?;
    require(attempt, || {
        storage.inclusive_min == candidate.maxima.required_storage
    })
}
