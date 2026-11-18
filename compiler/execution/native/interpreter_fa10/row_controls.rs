//! Isolated row controls for the checked two-site binding fragment.
//!
//! The graph's fragment assignment supplies the tested row numbers. The
//! history fixtures are local models and cannot qualify a physical row.

use super::super::{
    interference_graph::{Assignment, Key, Relation},
    Original, ProjectionBudget,
};
use crate::execution::ExecutionError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Unused,
    Reserved,
    Partial,
    Available,
    Transferred,
    Vacant,
    Cleaned,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Snapshot {
    state: State,
    prior_generation: Option<u32>,
    serial: u64,
}

impl Snapshot {
    const UNUSED: Self = Self {
        state: State::Unused,
        prior_generation: None,
        serial: 0,
    };
}

#[derive(Clone, Copy)]
struct Claim {
    row: u8,
    state: Snapshot,
    held: bool,
}

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 FA10 isolated row history")
}

// This small model independently derives its endpoint from an untouched row
// or one complete prior generation. It is not a general carrier replay.
fn history(records: &[(State, u32)]) -> Option<Snapshot> {
    match records {
        [] => Some(Snapshot::UNUSED),
        [(State::Reserved, birth), (State::Available, published), (end, ended)]
            if *birth != 0
                && birth == published
                && published == ended
                && matches!(end, State::Vacant | State::Transferred) =>
        {
            Some(Snapshot {
                state: *end,
                prior_generation: Some(*birth),
                serial: 3,
            })
        }
        _ => None,
    }
}

fn verify(expected_row: u8, records: &[(State, u32)], claim: Claim) -> Result<(), ExecutionError> {
    if claim.row == expected_row && !claim.held && history(records) == Some(claim.state) {
        Ok(())
    } else {
        Err(invalid())
    }
}

fn reject(expected_row: u8, records: &[(State, u32)], claim: Claim) -> Result<(), ExecutionError> {
    if verify(expected_row, records, claim) == Err(invalid()) {
        Ok(())
    } else {
        Err(invalid())
    }
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    relation: &Relation,
    [source, destination]: [Key; 2],
    budget: &mut ProjectionBudget,
) -> Result<(), ExecutionError> {
    budget.charge((
        0,
        std::mem::size_of::<Relation>()
            + std::mem::size_of::<Assignment>()
            + std::mem::size_of::<[Option<usize>; 16]>()
            + std::mem::size_of::<[usize; 64]>()
            + std::mem::size_of::<[Key; 2]>()
            + std::mem::size_of::<[(State, u32); 4]>()
            + 2 * std::mem::size_of::<Snapshot>()
            + 3 * std::mem::size_of::<Claim>(),
    ))?;
    let mut sites = [source, destination];
    sites.sort_unstable();
    // The existing graph validator independently checks the proposed
    // lowest-free colors and injects collision, gap, and bound faults.
    let assignment = relation.assignment(original, &sites, true)?;
    let row = assignment.rows[usize::from(sites[1] == destination)];
    let source_row = assignment.rows[usize::from(sites[1] == source)];
    if assignment.used != 2 || source_row == row {
        return Err(invalid());
    }

    original.work(84)?;
    let untouched = Claim {
        row,
        state: Snapshot::UNUSED,
        held: false,
    };
    verify(row, &[], untouched)?;
    reject(
        row,
        &[],
        Claim {
            row: source_row,
            ..untouched
        },
    )?;
    reject(
        row,
        &[],
        Claim {
            held: true,
            ..untouched
        },
    )?;

    for state in [State::Vacant, State::Transferred] {
        // Model a distinct prior occupant with an independently established
        // reserve, publication and terminal event on this row.
        let records = [(State::Reserved, 1), (State::Available, 1), (state, 1)];
        let terminal = Snapshot {
            state,
            prior_generation: Some(1),
            serial: 3,
        };
        let qualified = Claim {
            state: terminal,
            ..untouched
        };
        verify(row, &records, qualified)?;
        reject(row, &records, untouched)?; // clearing used bytes cannot restore UNUSED
        reject(row, &records[2..], qualified)?; // orphan terminal tag
        reject(row, &records[..2], qualified)?; // available source is still live
        reject(
            row,
            &[(State::Reserved, 1), (State::Available, 2), (state, 2)],
            qualified,
        )?; // another generation's terminal event cannot replace this one
        reject(
            row,
            &records,
            Claim {
                state: Snapshot {
                    prior_generation: Some(2),
                    ..terminal
                },
                ..qualified
            },
        )?;
        // Even an identical state and generation need the exact history.
        reject(
            row,
            &records,
            Claim {
                state: Snapshot {
                    serial: 4,
                    ..terminal
                },
                ..qualified
            },
        )?;
    }
    for state in [
        State::Reserved,
        State::Partial,
        State::Available,
        State::Cleaned,
    ] {
        let blocked = Snapshot {
            state,
            prior_generation: Some(1),
            serial: 2,
        };
        reject(
            row,
            &[(State::Reserved, 1), (state, 1)],
            Claim {
                state: blocked,
                ..untouched
            },
        )?;
    }
    Ok(())
}
