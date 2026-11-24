//! First-stop partitions for the checked compute recurrence.
//!
//! A stop refers to the exact before-state of an independently checked row.
//! The checked chronology still owns that state, including the vacancy when
//! the following initializer fuel gate fails. The bounded third occurrence
//! ends with a header Drive queued. The complete recurrence ends at the
//! checked root Return.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{CalleeGate, CalleeState};
use super::accounted_machine_callee_cuts::CalleeCutMaxima;
use super::accounted_machine_first_backedge::{
    Backedge, BackedgePhase, BackedgeRow, BackedgeState, RootReturnState, COMPUTE_OCCURRENCES,
    THIRD_OCCURRENCE,
};
use super::accounted_machine_first_next::FirstNextSlot;
use super::accounted_machine_follow_cuts::FollowCutDimension;
use super::accounted_machine_next::{NextGate, NextPayload, NextTaskKind};
use super::accounted_machine_reused_next::{ReusePhase, ReuseRow, ReuseState, ReusedNext};
use super::accounted_machine_scalar_commit::{LocalPublication, ScalarCommit, ScalarCommitRow};
use super::accounted_machine_step_body::{StepBody, StepBodyRow};
use super::accounted_machine_step_entry::{
    StepEntry, StepEntryPhase, StepEntryRow, StepEntryState,
};
use super::accounted_machine_step_entry_cuts::{StepEntryCutOutcome, StepEntryCuts};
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
pub(super) enum ReuseSegment {
    Entry,
    Body,
    Commit,
    Backedge,
    Reuse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReusePoint {
    pub(super) segment: ReuseSegment,
    pub(super) row: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReuseCutOutcome {
    /// Uses the row's before-state. A failed gate commits none of the row.
    Blocked { point: ReusePoint, gate: CalleeGate },
    /// Uses the row's after-state at the closed diagnostic endpoint.
    Endpoint(ReusePoint),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReuseCut {
    pub(super) dimension: FollowCutDimension,
    pub(super) inclusive_min: u64,
    pub(super) inclusive_max: u64,
    pub(super) representative: u64,
    /// A vacancy committed before the segment. The indexed before- or
    /// after-state records any further vacancy within the segment.
    pub(super) prior_vacancy: Option<LocalPublication>,
    pub(super) outcome: ReuseCutOutcome,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EndpointState {
    Reuse(ReuseState),
    Header(BackedgeState),
    Return(BackedgeState),
}

pub(super) struct ReuseCuts {
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    executable: *const CheckedExecutable,
    endpoint_state: EndpointState,
    pub(super) rows: Vec<ReuseCut>,
    pub(super) maxima: CalleeCutMaxima,
}

pub(super) struct ReuseChronology<'a> {
    pub(super) body: &'a StepBody,
    pub(super) commit: &'a ScalarCommit,
    pub(super) backedge: &'a Backedge,
    /// The next Let is retained only when this chronology reaches it.
    pub(super) reuse: Option<&'a ReusedNext>,
}

enum MachineRow<'a> {
    Entry(&'a StepEntryRow),
    Body(&'a StepBodyRow),
    Commit(&'a ScalarCommitRow),
    Backedge(&'a BackedgeRow),
    Reuse(&'a ReuseRow),
}

impl MachineRow<'_> {
    fn gate(&self) -> Option<CalleeGate> {
        match self {
            Self::Entry(row) => row.gate,
            Self::Body(row) => row.gate,
            Self::Commit(row) => row.gate,
            Self::Backedge(row) => row.gate,
            Self::Reuse(row) => row.gate,
        }
    }

    fn states(&self) -> [&CalleeState; 2] {
        match self {
            Self::Entry(row) => [
                &row.before.next.machine.machine,
                &row.after.next.machine.machine,
            ],
            Self::Body(row) => [
                &row.before.next.machine.machine,
                &row.after.next.machine.machine,
            ],
            Self::Commit(row) => [
                &row.before.machine.next.machine.machine,
                &row.after.machine.next.machine.machine,
            ],
            Self::Backedge(row) => [
                &row.before.commit.machine.next.machine.machine,
                &row.after.commit.machine.next.machine.machine,
            ],
            Self::Reuse(row) => [
                &row.before.backedge.commit.machine.next.machine.machine,
                &row.after.backedge.commit.machine.next.machine.machine,
            ],
        }
    }
}

struct PartitionSource<'a, 'c> {
    entry: Option<&'a StepEntry>,
    chronology: &'a ReuseChronology<'c>,
    bounds: [(u64, u64); AXES.len()],
    inherited: CalleeCutMaxima,
    prior_vacancy: Option<LocalPublication>,
    endpoint: ReusePoint,
    endpoint_state: EndpointState,
}

impl PartitionSource<'_, '_> {
    fn rows(&self) -> impl Iterator<Item = (ReusePoint, MachineRow<'_>)> {
        let segment = |segment, row, source| (ReusePoint { segment, row }, source);
        self.entry
            .into_iter()
            .flat_map(|entry| entry.rows.iter().enumerate())
            .map(move |(row, source)| segment(ReuseSegment::Entry, row, MachineRow::Entry(source)))
            .chain(
                self.chronology
                    .body
                    .rows
                    .iter()
                    .enumerate()
                    .map(move |(row, source)| {
                        segment(ReuseSegment::Body, row, MachineRow::Body(source))
                    }),
            )
            .chain(
                self.chronology
                    .commit
                    .rows
                    .iter()
                    .enumerate()
                    .map(move |(row, source)| {
                        segment(ReuseSegment::Commit, row, MachineRow::Commit(source))
                    }),
            )
            .chain(
                self.chronology
                    .backedge
                    .rows
                    .iter()
                    .enumerate()
                    .map(move |(row, source)| {
                        segment(ReuseSegment::Backedge, row, MachineRow::Backedge(source))
                    }),
            )
            .chain(
                self.chronology
                    .reuse
                    .into_iter()
                    .flat_map(|reuse| reuse.rows.iter())
                    .enumerate()
                    .map(move |(row, source)| {
                        segment(ReuseSegment::Reuse, row, MachineRow::Reuse(source))
                    }),
            )
    }
}

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity("N1 reuse machine cuts"))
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
    prior: &StepEntryCuts,
    dimension: FollowCutDimension,
) -> Result<(u64, u64, StepEntryState), ExecutionError> {
    let mut matched = None;
    for row in &prior.rows {
        attempt.work(1)?;
        if row.dimension != dimension {
            continue;
        }
        if let StepEntryCutOutcome::Endpoint(state) = row.outcome {
            require(attempt, || matched.is_none())?;
            matched = Some((row.inclusive_min, row.inclusive_max, state));
        }
    }
    matched.ok_or_else(|| mismatch(attempt))
}

fn first_last<'a, T>(
    attempt: &Attempt<'_>,
    rows: &'a [T],
) -> Result<(&'a T, &'a T), ExecutionError> {
    attempt.work(1)?;
    rows.first()
        .zip(rows.last())
        .ok_or_else(|| mismatch(attempt))
}

fn require_chronology(
    admitted: &AdmittedAttempt<'_, '_>,
    chronology: &ReuseChronology<'_>,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    chronology.body.require(admitted)?;
    chronology.commit.require(admitted)?;
    chronology.backedge.require(admitted)?;
    if let Some(reuse) = chronology.reuse {
        reuse.require(admitted)?;
    }
    cleanup.require_attempt(admitted.attempt())
}

fn chronology_joins(
    attempt: &Attempt<'_>,
    chronology: &ReuseChronology<'_>,
) -> Result<(StepEntryState, ReusePoint, EndpointState), ExecutionError> {
    require(attempt, || attempt.root() == FunctionId(2))?;
    let (first_body, last_body) = first_last(attempt, &chronology.body.rows)?;
    let (first_commit, last_commit) = first_last(attempt, &chronology.commit.rows)?;
    let (first_backedge, last_backedge) = first_last(attempt, &chronology.backedge.rows)?;
    require(attempt, || last_body.after == first_commit.before.machine)?;
    require(attempt, || {
        last_commit.after == first_backedge.before.commit
    })?;
    let occurrence = chronology.body.occurrence();
    let (endpoint, state) = if let Some(reuse) = chronology.reuse {
        require(attempt, || {
            !chronology.backedge.ends_at_header()
                && (1..COMPUTE_OCCURRENCES).contains(&occurrence)
                && reuse.predecessor() == occurrence
        })?;
        let (first_reuse, last_reuse) = first_last(attempt, &reuse.rows)?;
        require(attempt, || {
            last_backedge.after == first_reuse.before.backedge
        })?;
        require(attempt, || first_reuse.before.vacancy.is_none())?;
        require(attempt, || last_reuse.phase == ReusePhase::InitializerFuel)?;
        require(attempt, || {
            last_reuse.after.vacancy.is_some()
                && last_reuse.after.vacancy == last_commit.after.publication
        })?;
        (
            ReusePoint {
                segment: ReuseSegment::Reuse,
                row: reuse.rows.len() - 1,
            },
            EndpointState::Reuse(last_reuse.after),
        )
    } else {
        let after = last_backedge.after;
        let state = if chronology.backedge.ends_at_header() {
            let next = after.commit.machine.next;
            let machine = next.machine.machine;
            require(attempt, || {
                occurrence == THIRD_OCCURRENCE
                    && last_backedge.phase == BackedgePhase::QueueTask
                    && last_backedge.gate.is_none()
                    && after.root_return == RootReturnState::Live
                    && after.commit.publication == last_commit.after.publication
                    && after.commit.publication.is_some_and(|publication| {
                        next.local == publication.local
                            && next.local_state == FirstNextSlot::Available(publication.value)
                    })
                    && machine.frame_count == 1
                    && machine.statement_cursor == 0
                    && machine.queue_len == 1
                    && matches!(machine.queue, [Some(task), None, None, None, None, None]
                        if task.kind == NextTaskKind::Drive && task.frame == 0
                            && task.origin == last_backedge.origin.span
                            && task.expression.is_none() && task.depth == 0
                            && task.payload == NextPayload::None)
            })?;
            EndpointState::Header(after)
        } else {
            require(attempt, || occurrence == COMPUTE_OCCURRENCES)?;
            require(attempt, || {
                last_backedge.phase == BackedgePhase::DeliverRootReturn
                    && after.commit.publication == last_commit.after.publication
            })?;
            EndpointState::Return(after)
        };
        (
            ReusePoint {
                segment: ReuseSegment::Backedge,
                row: chronology.backedge.rows.len() - 1,
            },
            state,
        )
    };
    Ok((first_body.before, endpoint, state))
}

fn bind_inputs<'a, 'c>(
    admitted: &AdmittedAttempt<'_, '_>,
    prior: &StepEntryCuts,
    chronology: &'a ReuseChronology<'c>,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<PartitionSource<'a, 'c>, ExecutionError> {
    let attempt = admitted.attempt();
    prior.require(admitted)?;
    require_chronology(admitted, chronology, cleanup)?;
    require(attempt, || admitted.contract().entry() == attempt.root())?;
    require(attempt, || chronology.body.occurrence() == 1)?;
    let (first, endpoint, endpoint_state) = chronology_joins(attempt, chronology)?;
    let mut bounds = [(0, 0); AXES.len()];
    for (bound, (dimension, _)) in bounds.iter_mut().zip(AXES) {
        let (lower, upper, state) = inherited_endpoint(attempt, prior, dimension)?;
        require(attempt, || lower <= upper && state == first)?;
        if dimension == FollowCutDimension::WorkingStorage {
            require(attempt, || lower == prior.maxima.required_storage)?;
        }
        *bound = (lower, upper);
    }
    Ok(PartitionSource {
        entry: None,
        chronology,
        bounds,
        inherited: prior.maxima,
        prior_vacancy: None,
        endpoint,
        endpoint_state,
    })
}

fn require_cuts(
    admitted: &AdmittedAttempt<'_, '_>,
    cuts: &ReuseCuts,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    if cuts.request_id != attempt.request_identity()
        || cuts.attempt_id != attempt.identity()
        || cuts.root != attempt.root()
        || !std::ptr::eq(cuts.executable, admitted.contract().executable)
    {
        return Err(ExecutionError::integrity("N1 foreign reuse machine cuts"));
    }
    attempt.require_executable(admitted.contract().executable)
}

fn bind_reused<'a, 'c>(
    admitted: &AdmittedAttempt<'_, '_>,
    prior: &ReuseCuts,
    prior_reuse: &ReusedNext,
    entry: &'a StepEntry,
    chronology: &'a ReuseChronology<'c>,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<PartitionSource<'a, 'c>, ExecutionError> {
    let attempt = admitted.attempt();
    require_cuts(admitted, prior)?;
    prior_reuse.require(admitted)?;
    entry.require(admitted)?;
    require_chronology(admitted, chronology, cleanup)?;
    require(attempt, || admitted.contract().entry() == attempt.root())?;
    let (_, last_reuse) = first_last(attempt, &prior_reuse.rows)?;
    let (first_entry, last_entry) = first_last(attempt, &entry.rows)?;
    let (first_body, endpoint, endpoint_state) = chronology_joins(attempt, chronology)?;
    require(attempt, || {
        last_reuse.phase == ReusePhase::InitializerFuel
            && EndpointState::Reuse(last_reuse.after) == prior.endpoint_state
    })?;
    let old = last_reuse.after.vacancy.ok_or_else(|| mismatch(attempt))?;
    require(attempt, || {
        Some(entry.occurrence()) == old.occurrence.checked_add(1)
            && chronology.body.occurrence() == entry.occurrence()
            && last_reuse.after.backedge.commit.publication == Some(old)
    })?;
    require(attempt, || {
        first_entry.phase == StepEntryPhase::ExpressionDepth
            && first_entry.before == last_reuse.after.backedge.commit.machine
            && first_entry.task == last_reuse.task
            && last_entry.phase == StepEntryPhase::QueueDrive
            && last_entry.after == first_body
    })?;
    let current_publication = match endpoint_state {
        EndpointState::Reuse(state) => state.vacancy,
        EndpointState::Header(state) | EndpointState::Return(state) => state.commit.publication,
    };
    require(attempt, || {
        current_publication.is_some_and(|next| next.occurrence == entry.occurrence() && next != old)
    })?;

    let previous_endpoint = ReusePoint {
        segment: ReuseSegment::Reuse,
        row: prior_reuse.rows.len() - 1,
    };
    let mut bounds = [(0, 0); AXES.len()];
    for (bound, (dimension, _)) in bounds.iter_mut().zip(AXES) {
        let mut interval = None;
        for row in &prior.rows {
            attempt.work(1)?;
            if row.dimension == dimension
                && row.outcome == ReuseCutOutcome::Endpoint(previous_endpoint)
            {
                require(attempt, || {
                    interval.is_none() && row.inclusive_min <= row.inclusive_max
                })?;
                interval = Some((row.inclusive_min, row.inclusive_max));
            }
        }
        *bound = interval.ok_or_else(|| mismatch(attempt))?;
        match dimension {
            FollowCutDimension::Fuel => require(attempt, || {
                bound.0
                    == last_reuse
                        .after
                        .backedge
                        .commit
                        .machine
                        .next
                        .machine
                        .machine
                        .steps
            })?,
            FollowCutDimension::WorkingStorage => {
                require(attempt, || bound.0 == prior.maxima.required_storage)?;
            }
            FollowCutDimension::CallDepth | FollowCutDimension::ExpressionDepth => {}
        }
    }
    Ok(PartitionSource {
        entry: Some(entry),
        chronology,
        bounds,
        inherited: prior.maxima,
        prior_vacancy: Some(old),
        endpoint,
        endpoint_state,
    })
}

fn sweep(
    attempt: &Attempt<'_>,
    source: &PartitionSource<'_, '_>,
    mut emit: impl FnMut(ReuseCut) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    for ((dimension, kind), (mut lower, maximum)) in AXES.into_iter().zip(source.bounds) {
        for (point, row) in source.rows() {
            attempt.work(1)?;
            let Some(gate) = row.gate() else { continue };
            if gate.kind != kind || gate.prospective <= lower {
                continue;
            }
            require(attempt, || gate.prospective <= maximum)?;
            emit(ReuseCut {
                dimension,
                inclusive_min: lower,
                inclusive_max: gate.prospective - 1,
                representative: lower,
                prior_vacancy: source.prior_vacancy,
                outcome: ReuseCutOutcome::Blocked { point, gate },
            })?;
            lower = gate.prospective;
        }
        emit(ReuseCut {
            dimension,
            inclusive_min: lower,
            inclusive_max: maximum,
            representative: lower,
            prior_vacancy: source.prior_vacancy,
            outcome: ReuseCutOutcome::Endpoint(source.endpoint),
        })?;
    }
    Ok(())
}

fn maxima(
    attempt: &Attempt<'_>,
    source: &PartitionSource<'_, '_>,
) -> Result<CalleeCutMaxima, ExecutionError> {
    let mut maxima = source.inherited;
    for (_, row) in source.rows() {
        attempt.work(1)?;
        for state in row.states() {
            attempt.work(1)?;
            maxima.queue_len = maxima.queue_len.max(state.queue_len);
            maxima.committed_storage = maxima.committed_storage.max(state.storage);
        }
        if let Some(gate) = row.gate().filter(|gate| gate.kind == NextGate::Storage) {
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
    prior: &StepEntryCuts,
    chronology: &ReuseChronology<'_>,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<ReuseCuts, ExecutionError> {
    let source = bind_inputs(admitted, prior, chronology, cleanup)?;
    build_partition(admitted, &source, cleanup)
}

pub(super) fn build_reused(
    admitted: &AdmittedAttempt<'_, '_>,
    prior: &ReuseCuts,
    prior_reuse: &ReusedNext,
    entry: &StepEntry,
    chronology: &ReuseChronology<'_>,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<ReuseCuts, ExecutionError> {
    let source = bind_reused(admitted, prior, prior_reuse, entry, chronology, cleanup)?;
    build_partition(admitted, &source, cleanup)
}

fn build_partition(
    admitted: &AdmittedAttempt<'_, '_>,
    source: &PartitionSource<'_, '_>,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<ReuseCuts, ExecutionError> {
    let attempt = admitted.attempt();
    let mut count = 0usize;
    sweep(attempt, source, |_| {
        attempt.work(1)?;
        count = count.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        Ok(())
    })?;
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, count, cleanup)?;
    sweep(attempt, source, |row| {
        require(attempt, || rows.len() < count)?;
        rows.push(row);
        Ok(())
    })?;
    require(attempt, || rows.len() == count)?;
    Ok(ReuseCuts {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        endpoint_state: source.endpoint_state,
        rows,
        maxima: maxima(attempt, source)?,
    })
}

fn trial(
    attempt: &Attempt<'_>,
    source: &PartitionSource<'_, '_>,
    kind: NextGate,
    limit: u64,
) -> Result<ReuseCutOutcome, ExecutionError> {
    // Walk the checked source tables directly. In particular, a segment
    // dropped or reordered by the producer's iterator must fail validation.
    macro_rules! first_failure {
        ($segment:ident, $rows:expr) => {
            for (row, source) in $rows.iter().enumerate() {
                attempt.work(1)?;
                if let Some(gate) = source
                    .gate
                    .filter(|gate| gate.kind == kind && limit < gate.prospective)
                {
                    return Ok(ReuseCutOutcome::Blocked {
                        point: ReusePoint {
                            segment: ReuseSegment::$segment,
                            row,
                        },
                        gate,
                    });
                }
            }
        };
    }
    if let Some(entry) = source.entry {
        first_failure!(Entry, entry.rows);
    }
    let chronology = source.chronology;
    first_failure!(Body, chronology.body.rows);
    first_failure!(Commit, chronology.commit.rows);
    first_failure!(Backedge, chronology.backedge.rows);
    if let Some(reuse) = chronology.reuse {
        first_failure!(Reuse, reuse.rows);
    }
    Ok(ReuseCutOutcome::Endpoint(source.endpoint))
}

fn checked_maxima(
    attempt: &Attempt<'_>,
    source: &PartitionSource<'_, '_>,
) -> Result<CalleeCutMaxima, ExecutionError> {
    let mut peak = source.inherited;
    // Before-states correspond to the inherited endpoint or a previous
    // after-state by the independently checked transitions and joins.
    macro_rules! inspect_after_states {
        ($rows:expr, $($path:ident).+) => {
            for row in &$rows {
                attempt.work(1)?;
                let machine = &row.after.$($path).+;
                peak.queue_len = peak.queue_len.max(machine.queue_len);
                peak.committed_storage = peak.committed_storage.max(machine.storage);
                if let Some(CalleeGate { kind: NextGate::Storage, prospective }) = row.gate {
                    peak.required_storage = peak.required_storage.max(prospective);
                }
            }
        };
    }
    if let Some(entry) = source.entry {
        inspect_after_states!(entry.rows, next.machine.machine);
    }
    let chronology = source.chronology;
    inspect_after_states!(chronology.body.rows, next.machine.machine);
    inspect_after_states!(chronology.commit.rows, machine.next.machine.machine);
    inspect_after_states!(
        chronology.backedge.rows,
        commit.machine.next.machine.machine
    );
    if let Some(reuse) = chronology.reuse {
        inspect_after_states!(reuse.rows, backedge.commit.machine.next.machine.machine);
    }
    Ok(peak)
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    prior: &StepEntryCuts,
    chronology: &ReuseChronology<'_>,
    candidate: &ReuseCuts,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    require_cuts(admitted, candidate)?;
    let source = bind_inputs(admitted, prior, chronology, cleanup)?;
    validate_partition(admitted.attempt(), &source, candidate)
}

pub(super) fn validate_reused(
    admitted: &AdmittedAttempt<'_, '_>,
    prior: &ReuseCuts,
    prior_reuse: &ReusedNext,
    entry: &StepEntry,
    chronology: &ReuseChronology<'_>,
    candidate: &ReuseCuts,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    require_cuts(admitted, candidate)?;
    let source = bind_reused(admitted, prior, prior_reuse, entry, chronology, cleanup)?;
    validate_partition(admitted.attempt(), &source, candidate)
}

fn validate_partition(
    attempt: &Attempt<'_>,
    source: &PartitionSource<'_, '_>,
    candidate: &ReuseCuts,
) -> Result<(), ExecutionError> {
    require(attempt, || {
        candidate.endpoint_state == source.endpoint_state
    })?;
    let mut rows = candidate.rows.iter();
    for ((dimension, kind), (mut next, maximum)) in AXES.into_iter().zip(source.bounds) {
        let mut previous = None;
        loop {
            attempt.work(1)?;
            let row = rows.next().ok_or_else(|| mismatch(attempt))?;
            require(attempt, || {
                row.dimension == dimension && row.prior_vacancy == source.prior_vacancy
            })?;
            require(attempt, || {
                row.inclusive_min == next && row.representative == next
            })?;
            require(attempt, || (next..=maximum).contains(&row.inclusive_max))?;
            // With the other axes fixed at their passing bounds, increasing
            // this limit can only move the first failing gate later. Trial
            // both ends to establish the complete class independently of sweep.
            let first = trial(attempt, source, kind, next)?;
            let last = trial(attempt, source, kind, row.inclusive_max)?;
            require(attempt, || first == row.outcome && last == row.outcome)?;
            require(attempt, || previous != Some(first))?;
            if row.inclusive_max == maximum {
                require(attempt, || {
                    last == ReuseCutOutcome::Endpoint(source.endpoint)
                })?;
                break;
            }
            previous = Some(first);
            next = row
                .inclusive_max
                .checked_add(1)
                .ok_or_else(|| mismatch(attempt))?;
        }
    }
    require(attempt, || rows.next().is_none())?;
    let expected = checked_maxima(attempt, source)?;
    require(attempt, || candidate.maxima == expected)?;
    let storage = candidate.rows.last().ok_or_else(|| mismatch(attempt))?;
    require(attempt, || {
        storage.dimension == FollowCutDimension::WorkingStorage
            && storage.inclusive_min == candidate.maxima.required_storage
    })
}
