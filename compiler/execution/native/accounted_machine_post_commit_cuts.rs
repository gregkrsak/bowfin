//! One-axis extensions of passing callee intervals through the checked Commit
//! and, for compute, the first loop header and its first body Let.
//! Earlier failed intervals stay in
//! `CalleeCutPartitions`, with their original stop snapshots intact.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{CalleeGate, CalleePhase, CalleeState};
use super::accounted_machine_callee_cuts::{
    CalleeCutMaxima, CalleeCutOutcome, CalleeCutPartitions,
};
use super::accounted_machine_commit::{CommitPhase, CommitRow};
use super::accounted_machine_first_next::{
    FirstNextPhase, FirstNextRow, FirstNextSlot, FirstNextState,
};
use super::accounted_machine_follow_cuts::FollowCutDimension;
use super::accounted_machine_loop_entry::{LoopEntryPhase, LoopEntryRow, LoopEntryState};
use super::accounted_machine_next::NextGate;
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
pub(super) enum PostCommitCutOutcome {
    BlockedCommit {
        /// The exact Task and origin are in this checked Commit row.
        row: usize,
        gate: CalleeGate,
        before: CommitRow,
    },
    BlockedLoop {
        /// The exact Task and origin are in this checked loop row.
        row: usize,
        gate: CalleeGate,
        before: LoopEntryState,
    },
    BlockedFirstNext {
        /// The exact Task and origin are in this checked first-next row.
        row: usize,
        gate: CalleeGate,
        before: FirstNextState,
    },
    EndpointCommit(CommitRow),
    EndpointFirstNext(FirstNextState),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PostCommitCut {
    pub(super) dimension: FollowCutDimension,
    pub(super) inclusive_min: u64,
    pub(super) inclusive_max: u64,
    pub(super) representative: u64,
    pub(super) outcome: PostCommitCutOutcome,
}

pub(super) struct PostCommitCuts {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) rows: Vec<PostCommitCut>,
    pub(super) maxima: CalleeCutMaxima,
}

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity("N1 post-Commit machine cuts"))
}

fn require(attempt: &Attempt<'_>, predicate: impl FnOnce() -> bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if predicate() {
        Ok(())
    } else {
        Err(mismatch(attempt))
    }
}

fn endpoint(
    attempt: &Attempt<'_>,
    callee: &CalleeCutPartitions,
    dimension: FollowCutDimension,
) -> Result<(u64, u64, CalleeState), ExecutionError> {
    let mut matched = None;
    for class in &callee.rows {
        attempt.work(1)?;
        if class.dimension != dimension {
            continue;
        }
        if let CalleeCutOutcome::Endpoint { phase, committed } = class.outcome {
            require(attempt, || phase == CalleePhase::RetireFrame)?;
            require(attempt, || matched.is_none())?;
            matched = Some((class.inclusive_min, class.inclusive_max, committed));
        }
    }
    matched.ok_or_else(|| mismatch(attempt))
}

fn commit_gate(
    attempt: &Attempt<'_>,
    row: &CommitRow,
) -> Result<Option<CalleeGate>, ExecutionError> {
    attempt.work(1)?;
    let kind = match row.phase {
        CommitPhase::ReservePublication => NextGate::Storage,
        CommitPhase::ContinuingFuel => NextGate::Fuel,
        _ => {
            require(attempt, || row.prospective.is_none())?;
            return Ok(None);
        }
    };
    let prospective = row.prospective.ok_or_else(|| mismatch(attempt))?;
    Ok(Some(CalleeGate { kind, prospective }))
}

fn require_scope(
    admitted: &AdmittedAttempt<'_, '_>,
    callee: &CalleeCutPartitions,
    commits: &[CommitRow],
    loops: &[LoopEntryRow],
    first_next: &[FirstNextRow],
    cleanup: &CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let executable = admitted.contract().executable as *const CheckedExecutable;
    if callee.request_id != attempt.request_identity()
        || callee.attempt_id != attempt.identity()
        || callee.root != attempt.root()
        || callee.executable != executable
        || admitted.contract().entry() != attempt.root()
    {
        return Err(ExecutionError::integrity(
            "N1 foreign post-Commit machine cuts",
        ));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    require(attempt, || matches!(attempt.root().0, 2 | 3))?;
    require(attempt, || loops.is_empty() == (attempt.root().0 == 3))?;
    require(attempt, || first_next.is_empty() == (attempt.root().0 == 3))?;
    let (storage_floor, _, callee_state) =
        endpoint(attempt, callee, FollowCutDimension::WorkingStorage)?;
    require(attempt, || storage_floor == callee.maxima.required_storage)?;
    let first = commits.first().ok_or_else(|| mismatch(attempt))?;
    let last = commits.last().ok_or_else(|| mismatch(attempt))?;
    require(attempt, || first.phase == CommitPhase::PopCommit)?;
    let mut after_pop = callee_state;
    let next_len = after_pop
        .queue_len
        .checked_sub(1)
        .ok_or_else(|| mismatch(attempt))?;
    let popped = after_pop
        .queue
        .get_mut(usize::from(next_len))
        .ok_or_else(|| mismatch(attempt))?;
    require(attempt, || *popped == Some(first.task))?;
    *popped = None;
    after_pop.queue_len = next_len;
    require(attempt, || first.machine == after_pop)?;
    require(attempt, || first.slot_value.is_none())?;

    if let Some(first) = loops.first() {
        require(attempt, || attempt.root().0 == 2)?;
        require(attempt, || last.phase == CommitPhase::QueueGotoDrive)?;
        require(attempt, || first.before.machine == last.machine)?;
        require(attempt, || first.before.block == last.block)?;
        require(attempt, || Some(first.before.slot_value) == last.slot_value)?;
        require(attempt, || first.before.predicate.is_none())?;
        require(attempt, || first.before.pending_predicate.is_none())?;
        let last_loop = loops.last().ok_or_else(|| mismatch(attempt))?;
        require(attempt, || {
            last_loop.phase == LoopEntryPhase::QueueSelectedDrive
        })?;
        let first_let = first_next.first().ok_or_else(|| mismatch(attempt))?;
        require(attempt, || first_let.phase == FirstNextPhase::PopBodyDrive)?;
        require(attempt, || first_let.before.machine == last_loop.after)?;
        require(attempt, || {
            first_let.before.local_state == FirstNextSlot::Absent
        })?;
        let last_let = first_next.last().ok_or_else(|| mismatch(attempt))?;
        require(attempt, || {
            last_let.phase == FirstNextPhase::QueueInitializer
        })?;
    }
    Ok(())
}

fn commit_stop(
    attempt: &Attempt<'_>,
    commits: &[CommitRow],
    row: usize,
    gate: CalleeGate,
) -> Result<PostCommitCutOutcome, ExecutionError> {
    let before = row
        .checked_sub(1)
        .and_then(|n| commits.get(n))
        .ok_or_else(|| mismatch(attempt))?;
    Ok(PostCommitCutOutcome::BlockedCommit {
        row,
        gate,
        before: *before,
    })
}

fn loop_stop(index: usize, blocked: &LoopEntryRow, gate: CalleeGate) -> PostCommitCutOutcome {
    PostCommitCutOutcome::BlockedLoop {
        row: index,
        gate,
        before: blocked.before,
    }
}

fn first_next_stop(index: usize, blocked: &FirstNextRow, gate: CalleeGate) -> PostCommitCutOutcome {
    PostCommitCutOutcome::BlockedFirstNext {
        row: index,
        gate,
        before: blocked.before,
    }
}

fn observe_state(maxima: &mut CalleeCutMaxima, state: &CalleeState) {
    maxima.queue_len = maxima.queue_len.max(state.queue_len);
    maxima.committed_storage = maxima.committed_storage.max(state.storage);
}

fn observe_gate(maxima: &mut CalleeCutMaxima, gate: Option<CalleeGate>) {
    if let Some(gate) = gate.filter(|gate| gate.kind == NextGate::Storage) {
        maxima.required_storage = maxima.required_storage.max(gate.prospective);
    }
}

fn successor_maxima(
    attempt: &Attempt<'_>,
    mut maxima: CalleeCutMaxima,
    commits: &[CommitRow],
    loops: &[LoopEntryRow],
    first_next: &[FirstNextRow],
) -> Result<CalleeCutMaxima, ExecutionError> {
    // The inherited maxima are exact through the callee endpoint. Successor
    // rows have already passed their source checkers. Inspect every newly
    // reached state and every absolute storage request before taking maxima.
    for row in commits {
        attempt.work(1)?;
        observe_state(&mut maxima, &row.machine);
        observe_gate(&mut maxima, commit_gate(attempt, row)?);
    }
    for row in loops {
        attempt.work(1)?;
        observe_state(&mut maxima, &row.before.machine);
        observe_state(&mut maxima, &row.after.machine);
        observe_gate(&mut maxima, row.gate);
    }
    for row in first_next {
        attempt.work(1)?;
        observe_state(&mut maxima, &row.before.machine.machine);
        observe_state(&mut maxima, &row.after.machine.machine);
        observe_gate(&mut maxima, row.gate);
    }
    require(attempt, || {
        maxima.committed_storage <= maxima.required_storage
    })?;
    Ok(maxima)
}

fn final_state(
    attempt: &Attempt<'_>,
    commits: &[CommitRow],
    first_next: &[FirstNextRow],
) -> Result<PostCommitCutOutcome, ExecutionError> {
    attempt.work(1)?;
    if let Some(last) = first_next.last() {
        Ok(PostCommitCutOutcome::EndpointFirstNext(last.after))
    } else {
        let last = commits.last().ok_or_else(|| mismatch(attempt))?;
        Ok(PostCommitCutOutcome::EndpointCommit(*last))
    }
}

fn emit_partitions(
    attempt: &Attempt<'_>,
    callee: &CalleeCutPartitions,
    commits: &[CommitRow],
    loops: &[LoopEntryRow],
    first_next: &[FirstNextRow],
    mut emit: impl FnMut(PostCommitCut) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    let success = final_state(attempt, commits, first_next)?;
    for (dimension, gate_kind) in AXES {
        let (mut lower, maximum, _) = endpoint(attempt, callee, dimension)?;
        let mut add_stop =
            |gate: CalleeGate, outcome: PostCommitCutOutcome| -> Result<(), ExecutionError> {
                require(attempt, || gate.prospective <= maximum)?;
                if gate.kind == gate_kind && gate.prospective > lower {
                    emit(PostCommitCut {
                        dimension,
                        inclusive_min: lower,
                        inclusive_max: gate.prospective - 1,
                        representative: lower,
                        outcome,
                    })?;
                    lower = gate.prospective;
                }
                Ok(())
            };
        for (index, row) in commits.iter().enumerate() {
            if let Some(gate) = commit_gate(attempt, row)? {
                if gate.kind == gate_kind {
                    add_stop(gate, commit_stop(attempt, commits, index, gate)?)?;
                }
            }
        }
        for (index, row) in loops.iter().enumerate() {
            attempt.work(1)?;
            if let Some(gate) = row.gate {
                if gate.kind == gate_kind {
                    add_stop(gate, loop_stop(index, row, gate))?;
                }
            }
        }
        for (index, row) in first_next.iter().enumerate() {
            attempt.work(1)?;
            if let Some(gate) = row.gate {
                if gate.kind == gate_kind {
                    add_stop(gate, first_next_stop(index, row, gate))?;
                }
            }
        }
        emit(PostCommitCut {
            dimension,
            inclusive_min: lower,
            inclusive_max: maximum,
            representative: lower,
            outcome: success,
        })?;
    }
    Ok(())
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    callee: &CalleeCutPartitions,
    commits: &[CommitRow],
    loops: &[LoopEntryRow],
    first_next: &[FirstNextRow],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<PostCommitCuts, ExecutionError> {
    require_scope(admitted, callee, commits, loops, first_next, cleanup)?;
    let attempt = admitted.attempt();
    let mut count = 0usize;
    emit_partitions(attempt, callee, commits, loops, first_next, |_| {
        attempt.work(1)?;
        count = count.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        Ok(())
    })?;
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, count, cleanup)?;
    emit_partitions(attempt, callee, commits, loops, first_next, |row| {
        require(attempt, || rows.len() < count)?;
        rows.push(row);
        Ok(())
    })?;
    require(attempt, || rows.len() == count)?;
    Ok(PostCommitCuts {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        rows,
        maxima: successor_maxima(attempt, callee.maxima, commits, loops, first_next)?,
    })
}

fn first_failure(
    attempt: &Attempt<'_>,
    commits: &[CommitRow],
    loops: &[LoopEntryRow],
    first_next: &[FirstNextRow],
    kind: NextGate,
    limit: u64,
) -> Result<PostCommitCutOutcome, ExecutionError> {
    for (index, row) in commits.iter().enumerate() {
        if let Some(gate) = commit_gate(attempt, row)? {
            if gate.kind == kind && gate.prospective > limit {
                return commit_stop(attempt, commits, index, gate);
            }
        }
    }
    for (index, row) in loops.iter().enumerate() {
        attempt.work(1)?;
        if let Some(gate) = row.gate {
            if gate.kind == kind && gate.prospective > limit {
                return Ok(loop_stop(index, row, gate));
            }
        }
    }
    for (index, row) in first_next.iter().enumerate() {
        attempt.work(1)?;
        if let Some(gate) = row.gate {
            if gate.kind == kind && gate.prospective > limit {
                return Ok(first_next_stop(index, row, gate));
            }
        }
    }
    final_state(attempt, commits, first_next)
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    callee: &CalleeCutPartitions,
    commits: &[CommitRow],
    loops: &[LoopEntryRow],
    first_next: &[FirstNextRow],
    candidate: &PostCommitCuts,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    if candidate.request_id != attempt.request_identity()
        || candidate.attempt_id != attempt.identity()
        || candidate.root != attempt.root()
        || candidate.executable != admitted.contract().executable
    {
        return Err(ExecutionError::integrity(
            "N1 foreign post-Commit machine cuts",
        ));
    }
    require_scope(admitted, callee, commits, loops, first_next, cleanup)?;
    let mut rows = candidate.rows.iter();
    for (dimension, kind) in AXES {
        let (mut next, maximum, _) = endpoint(attempt, callee, dimension)?;
        let mut previous = None;
        while next <= maximum {
            let row = rows.next().ok_or_else(|| mismatch(attempt))?;
            require(attempt, || row.dimension == dimension)?;
            require(attempt, || row.inclusive_min == next)?;
            require(attempt, || row.representative == next)?;
            require(attempt, || (next..=maximum).contains(&row.inclusive_max))?;
            // First failure advances monotonically as the one varying limit
            // increases. Endpoints therefore prove every limit in the class.
            let first = first_failure(attempt, commits, loops, first_next, kind, next)?;
            let last = first_failure(attempt, commits, loops, first_next, kind, row.inclusive_max)?;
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
    let expected = successor_maxima(attempt, callee.maxima, commits, loops, first_next)?;
    require(attempt, || candidate.maxima == expected)?;
    let storage = candidate.rows.last().ok_or_else(|| mismatch(attempt))?;
    require(attempt, || {
        storage.dimension == FollowCutDimension::WorkingStorage
    })?;
    require(attempt, || {
        storage.inclusive_min == candidate.maxima.required_storage
    })
}
