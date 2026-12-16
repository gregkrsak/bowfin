//! Valid-limit partitions of the checked initial machine-task prefix only.
//!
//! These classes stop before executing the first Eval. They do not represent
//! all configured-stop paths, terminal suffixes, or a native failure witness.

use super::super::{CheckedExecutable, ExecutionError, ExecutionLimits};
use super::accounted_machine_prefix::{
    MachineTaskPrefix, PrefixGate, PrefixPhase, PrefixRow, QueuedTask,
};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::hir::FunctionId;
use crate::lexer::Span;

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity(
        "N1 initial machine cut partition",
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CutDimension {
    Fuel,
    WorkingStorage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PrefixCommitted {
    pub(super) queue: [Option<QueuedTask>; 3],
    pub(super) queue_capacity: u8,
    pub(super) frame_count: u8,
    pub(super) frame_capacity: u8,
    pub(super) slot_count: u8,
    pub(super) slot_capacity: u8,
    pub(super) statement_cursor: u8,
    pub(super) steps: u64,
    pub(super) storage: u64,
}

impl PrefixCommitted {
    fn from_row(row: &PrefixRow) -> Self {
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
pub(super) struct PrefixCutClass {
    pub(super) dimension: CutDimension,
    pub(super) inclusive_min: u64,
    pub(super) inclusive_max: u64,
    /// A valid, lawful representative of the closed integer interval.
    pub(super) representative: u64,
    pub(super) failed_at: Option<PrefixPhase>,
    pub(super) failed_gate: Option<PrefixGate>,
    pub(super) failed_origin: Option<Span>,
    /// A queued Eval's expression is not the current machine expression until
    /// that Task is popped, so every failed gate here has no expression.
    pub(super) failed_expression: Option<Span>,
    /// Fuel units or prospective storage bytes, according to dimension; zero
    /// for a class with no failure in this deliberately finite prefix.
    pub(super) prospective: u64,
    pub(super) committed: PrefixCommitted,
}

pub(super) struct InitialCutPartitions {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) rows: Vec<PrefixCutClass>,
}

fn checked_add(attempt: &Attempt<'_>, left: usize, right: usize) -> Result<usize, ExecutionError> {
    attempt.work(1)?;
    left.checked_add(right).ok_or_else(|| mismatch(attempt))
}

fn checked_bytes(attempt: &Attempt<'_>, value: usize) -> Result<u64, ExecutionError> {
    attempt.work(1)?;
    u64::try_from(value).map_err(|_| mismatch(attempt))
}

fn class(
    attempt: &Attempt<'_>,
    rows: &mut Vec<PrefixCutClass>,
    capacity: usize,
    dimension: CutDimension,
    lower: u64,
    upper: u64,
    failed: Option<&PrefixRow>,
    committed: &PrefixRow,
    prospective: u64,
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
    rows.push(PrefixCutClass {
        dimension,
        inclusive_min: lower,
        inclusive_max: upper,
        representative: lower,
        failed_at: failed.map(|row| row.phase),
        failed_gate: failed.and_then(|row| row.gate),
        failed_origin: failed.map(|row| row.origin),
        failed_expression: None,
        prospective,
        committed: PrefixCommitted::from_row(committed),
    });
    Ok(())
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    prefix: &MachineTaskPrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<InitialCutPartitions, ExecutionError> {
    let attempt = admitted.attempt();
    macro_rules! require {
        ($condition:expr) => {{
            attempt.work(1)?;
            if !$condition {
                return Err(mismatch(attempt));
            }
        }};
    }
    // A crossed candidate or account fails before either one's work changes.
    if prefix.request_id != attempt.request_identity()
        || prefix.attempt_id != attempt.identity()
        || prefix.root != attempt.root()
        || prefix.executable != admitted.contract().executable
        || admitted.contract().entry() != attempt.root()
    {
        return Err(ExecutionError::integrity("N1 foreign initial cut prefix"));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;

    // The preceding independent machine-prefix checker has established all
    // task identities and state transitions. Recheck its shape and bind each
    // proposed threshold to the sealed reference schedule before partitioning.
    attempt.work(1)?;
    let let_root = match attempt.root().0 {
        2 | 3 => true,
        4 | 6 => false,
        _ => return Err(mismatch(attempt)),
    };
    let let_phases = [
        PrefixPhase::EntryFuel,
        PrefixPhase::EntryDepth,
        PrefixPhase::FrameReserve,
        PrefixPhase::QueueRootDrive,
        PrefixPhase::PopRootDrive,
        PrefixPhase::FirstSiteFuel,
        PrefixPhase::QueueContinueDrive,
        PrefixPhase::SlotReserve,
        PrefixPhase::SlotUninitialized,
        PrefixPhase::QueueCommit,
        PrefixPhase::QueueEval,
    ];
    let return_phases = [
        PrefixPhase::EntryFuel,
        PrefixPhase::EntryDepth,
        PrefixPhase::FrameReserve,
        PrefixPhase::QueueRootDrive,
        PrefixPhase::PopRootDrive,
        PrefixPhase::FirstSiteFuel,
        PrefixPhase::QueueReturn,
        PrefixPhase::QueueEval,
    ];
    let phases: &[PrefixPhase] = if let_root {
        &let_phases
    } else {
        &return_phases
    };
    require!(prefix.rows.len() == phases.len());
    for (row, phase) in prefix.rows.iter().zip(phases) {
        attempt.work(1)?;
        if row.phase != *phase {
            return Err(mismatch(attempt));
        }
    }
    let schedule = admitted.contract().schedule();
    let [frame, task, _, slot, _, _, _, _] = schedule.machine;
    require!(frame != 0);
    require!(task != 0);
    require!(slot != 0);
    let first = checked_add(attempt, frame, task)?;
    let second = checked_add(attempt, first, task)?;
    let third = checked_add(attempt, second, task)?;
    let first_slot = checked_add(attempt, first, slot)?;
    let second_slot = checked_add(attempt, second, slot)?;
    let third_slot = checked_add(attempt, third, slot)?;
    let thresholds = if let_root {
        [
            checked_bytes(attempt, frame)?,
            checked_bytes(attempt, first)?,
            checked_bytes(attempt, first_slot)?,
            checked_bytes(attempt, second_slot)?,
            checked_bytes(attempt, third_slot)?,
        ]
    } else {
        [
            checked_bytes(attempt, frame)?,
            checked_bytes(attempt, first)?,
            checked_bytes(attempt, second)?,
            0,
            0,
        ]
    };
    let let_gate_indices = [2usize, 3, 7, 9, 10];
    let return_gate_indices = [2usize, 3, 7];
    let gate_indices: &[usize] = if let_root {
        &let_gate_indices
    } else {
        &return_gate_indices
    };
    let max_storage = checked_bytes(attempt, ExecutionLimits::MAX.working_storage)?;
    let max_fuel = ExecutionLimits::MAX.steps;
    require!(max_storage >= thresholds[gate_indices.len() - 1]);
    require!(max_fuel >= 2);
    require!(admitted.contract().schema().fuel_unit() == 1);
    let first_site = prefix.rows.get(5).ok_or_else(|| mismatch(attempt))?;
    let before_site = prefix.rows.get(4).ok_or_else(|| mismatch(attempt))?;
    require!(first_site.gate == Some(PrefixGate::Fuel));
    require!(first_site.steps == 2);
    require!(before_site.steps == 1);

    let capacity = 2usize
        .checked_add(gate_indices.len())
        .and_then(|n| n.checked_add(1))
        .ok_or_else(|| mismatch(attempt))?;
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, capacity, cleanup)?;
    class(
        attempt,
        &mut rows,
        capacity,
        CutDimension::Fuel,
        1,
        1,
        Some(first_site),
        before_site,
        first_site.steps,
    )?;
    let completed = prefix.rows.last().ok_or_else(|| mismatch(attempt))?;
    class(
        attempt,
        &mut rows,
        capacity,
        CutDimension::Fuel,
        2,
        max_fuel,
        None,
        completed,
        0,
    )?;

    let mut lower = 1u64;
    for (offset, &index) in gate_indices.iter().enumerate() {
        attempt.work(1)?;
        let gated = prefix.rows.get(index).ok_or_else(|| mismatch(attempt))?;
        let preceding = prefix
            .rows
            .get(index.checked_sub(1).ok_or_else(|| mismatch(attempt))?)
            .ok_or_else(|| mismatch(attempt))?;
        let threshold = thresholds[offset];
        require!(gated.gate == Some(PrefixGate::Storage));
        require!(gated.storage == threshold);
        require!(gated.prospective_storage == threshold);
        require!(preceding.storage < threshold);
        require!(lower < threshold);
        let upper = threshold.checked_sub(1).ok_or_else(|| mismatch(attempt))?;
        class(
            attempt,
            &mut rows,
            capacity,
            CutDimension::WorkingStorage,
            lower,
            upper,
            Some(gated),
            preceding,
            threshold,
        )?;
        lower = threshold;
    }
    class(
        attempt,
        &mut rows,
        capacity,
        CutDimension::WorkingStorage,
        lower,
        max_storage,
        None,
        completed,
        0,
    )?;
    require!(rows.len() == capacity);
    Ok(InitialCutPartitions {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        rows,
    })
}
