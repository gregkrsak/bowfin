//! Held-plus-live evidence for the checked compute and trap captures.

use super::{
    interference_graph::{self, Change, Generation, Relation},
    interference_sites, invocation_locals, invocation_values,
    operand_custody::CallResult,
    ObservedTerminal, Original, PhysicalEvidence, ProjectionBudget, ROOT, TRAP,
};
use crate::execution::ExecutionError;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 invocation lifetime chronology")
}

pub(super) const EDGE_ERROR: &str = "N1 invocation missing interference edge";

pub(super) struct TimedChange {
    pub(super) at: usize,
    pub(super) phase: u8,
    pub(super) change: Change,
}

pub(super) fn push(
    changes: &mut Vec<TimedChange>,
    at: usize,
    phase: u8,
    change: Change,
) -> Result<(), ExecutionError> {
    if changes.len() == changes.capacity() {
        return Err(invalid());
    }
    changes.push(TimedChange { at, phase, change });
    Ok(())
}

pub(super) fn retain(
    retained: &mut Vec<Generation>,
    generation: Generation,
) -> Result<(), ExecutionError> {
    if retained.len() == retained.capacity() {
        return Err(invalid());
    }
    retained.push(generation);
    Ok(())
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    results: &[CallResult],
    budget: &mut ProjectionBudget,
    (controls, omit_edge): (bool, bool),
) -> Result<Relation, ExecutionError> {
    // A physical action contributes at most one semantic birth or death per
    // captured action, except at the conversion and multi-operand boundaries.
    // Allow the separate holds and projected actions without unmetered growth.
    let rows = evidence
        .physical
        .len()
        .checked_mul(2)
        .and_then(|count| count.checked_add(evidence.projection.tasks.len()))
        .and_then(|count| count.checked_add(2))
        .ok_or_else(invalid)?;
    let mut timed = budget.buffer(rows)?;
    let mut retained = budget.buffer(64)?;
    invocation_locals::project(
        original,
        evidence,
        terminal,
        results,
        budget,
        (&mut timed, &mut retained),
    )?;
    invocation_values::project(
        original,
        evidence,
        terminal,
        results,
        budget,
        (&mut timed, &mut retained),
    )?;
    // Charge actual comparisons below, including an overflow-safe count.
    let mut comparisons = 0usize;
    timed.sort_unstable_by(|left, right| {
        comparisons = comparisons.saturating_add(1);
        (left.at, left.phase).cmp(&(right.at, right.phase))
    });
    original.work(comparisons.checked_add(timed.len()).ok_or_else(invalid)?)?;
    if timed
        .windows(2)
        .any(|pair| (pair[0].at, pair[0].phase) == (pair[1].at, pair[1].phase))
        || timed
            .last()
            .is_some_and(|last| last.at > terminal.final_cut.record_index)
    {
        return Err(invalid());
    }

    if let Some(denied) = terminal.failed_cut {
        original.work(timed.len())?;
        for row in &timed {
            if row.at >= denied.record_index
                && !(row.at == terminal.final_cut.record_index
                    && row.phase == 30
                    && matches!(row.change, Change::End(hold) if hold.incarnation == 0))
            {
                return Err(invalid());
            }
        }
    }

    let mut changes = budget.buffer(timed.len())?;
    changes.extend(timed.into_iter().map(|row| row.change));
    let relation = interference_graph::check_invocation(
        original,
        budget,
        &changes,
        &retained,
        (controls, omit_edge),
    )?;

    if terminal.failed_cut.is_none() {
        // EV2 section 5 counts materialized generations. The seed and each
        // entered step add one separate noncarrier hold interval.
        let expected = match original.admitted.contract().entry() {
            ROOT => (27, 59, 1_222 + 65, 5),
            TRAP => (12, 26, 11 + 2, 6),
            _ => return Err(invalid()),
        };
        if relation.summary() != expected {
            return Err(invalid());
        }
    }
    Ok(relation)
}

pub(super) fn check_abstract_assignment(
    original: &Original<'_, '_, '_>,
    paths: &Relation,
    controls: bool,
) -> Result<(), ExecutionError> {
    let mut budget = ProjectionBudget {
        work: 0,
        storage: std::mem::size_of::<interference_graph::Assignment>()
            + 2 * std::mem::size_of::<Relation>()
            + 64 * std::mem::size_of::<interference_graph::Key>()
            + std::mem::size_of::<[Option<usize>; 16]>(),
    };
    let sites = interference_sites::sites(original, &mut budget)?;
    // This checks static assignment on the actual path union. Physical
    // qualification also needs the carrier's own indexed row history.
    let assignment = paths.assignment(original, &sites, controls)?;
    if original.admitted.contract().entry() == ROOT {
        paths.check_compute_source_assignment(original, &sites, &assignment)?;
    }
    Ok(())
}
