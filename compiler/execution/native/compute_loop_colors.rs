//! The original compute fixture's checked held-plus-live slot coloring.
//!
//! Derive interference from source-owned lifetime boundaries, independently
//! of ordinary task and slot observations. The ordinary matrix checks all
//! projected edges and lowest-free rows against this derivation. This is
//! pre-emission evidence and does not validate a generated carrier's history.

use super::{compute_plan, liveness, plan::NativePlanV1, validate};
use crate::execution::{contract::Contract, ExecutionError};

pub(super) const OPERATIONS: usize = 40;
const SITES: usize = 27;
const OVERLAPS: usize = 59;
const MAXIMUM_LIVE: u32 = 5;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 original compute held/live colors")
}

struct Interference {
    live: u64,
    held: u64,
    // For each operation, lower-numbered operations which coexist with it.
    edges: [u64; OPERATIONS],
    materialized: [u32; OPERATIONS],
    holds: u32,
    peak: u32,
}

fn bit(operation: usize) -> Result<u64, ExecutionError> {
    if operation < OPERATIONS {
        Ok(1u64 << operation)
    } else {
        Err(invalid())
    }
}

impl Interference {
    fn new() -> Self {
        Self {
            live: 0,
            held: 0,
            edges: [0; OPERATIONS],
            materialized: [0; OPERATIONS],
            holds: 0,
            peak: 0,
        }
    }

    fn start(&mut self, operation: usize) -> Result<u64, ExecutionError> {
        let bit = bit(operation)?;
        if self.live & bit != 0 {
            return Err(invalid());
        }
        let mut live = self.live;
        while live != 0 {
            let other = live.trailing_zeros() as usize;
            let lesser = operation.min(other);
            let greater = operation.max(other);
            self.edges[greater] |= 1u64 << lesser;
            live &= live - 1;
        }
        self.live |= bit;
        self.peak = self.peak.max(self.live.count_ones());
        Ok(bit)
    }

    fn reserve(&mut self, operation: usize) -> Result<(), ExecutionError> {
        self.start(operation)?;
        self.materialized[operation] += 1;
        Ok(())
    }

    fn hold(&mut self, operation: usize) -> Result<(), ExecutionError> {
        let bit = self.start(operation)?;
        self.held |= bit;
        self.holds += 1;
        Ok(())
    }

    fn convert_hold(&mut self, operation: usize) -> Result<(), ExecutionError> {
        let bit = bit(operation)?;
        if self.held & bit == 0 {
            return Err(invalid());
        }
        self.held &= !bit;
        // The converted generation inherits the live interval without
        // releasing the row or admitting a second occupant.
        self.materialized[operation] += 1;
        Ok(())
    }

    fn end(&mut self, operation: usize) -> Result<(), ExecutionError> {
        let bit = bit(operation)?;
        if self.live & bit == 0 || self.held & bit != 0 {
            return Err(invalid());
        }
        self.live &= !bit;
        Ok(())
    }

    fn transfer(&mut self, source: usize, destination: usize) -> Result<(), ExecutionError> {
        // The destination reserve interferes with its still-available source.
        self.reserve(destination)?;
        self.end(source)
    }

    fn binary(&mut self, plan: &NativePlanV1<'_>, operation: usize) -> Result<(), ExecutionError> {
        let [left, right] = children(plan, operation)?;
        self.reserve(left)?;
        self.reserve(right)?;
        self.end(right)?;
        self.end(left)?;
        // The original successful Binary consumes both operands before
        // result publication. The range recurrence rules out a trap operand.
        self.reserve(operation)
    }
}

fn children<const N: usize>(
    plan: &NativePlanV1<'_>,
    operation: usize,
) -> Result<[usize; N], ExecutionError> {
    plan.operations
        .get(operation)
        .ok_or_else(invalid)?
        .children
        .as_slice()
        .try_into()
        .map_err(|_| invalid())
}

struct Proof {
    edges: [u64; OPERATIONS],
    colors: [Option<u16>; OPERATIONS],
}

fn derive(plan: &NativePlanV1<'_>, retained: &Contract<'_>) -> Result<Proof, ExecutionError> {
    if plan.operations.len() != OPERATIONS {
        return Err(invalid());
    }
    // This retained-MIR check independently walks both arm Gotos, their
    // actual join, the backedge, and the range-bounded arithmetic path.
    let recurrence = compute_plan::nominal_control_path(plan).map_err(|_| invalid())?;
    validate::compute_nominal_recurrence_from_original(plan, retained, plan.root, &recurrence)?;
    let shape = compute_plan::structure(plan).map_err(|_| invalid())?;
    let [header, inner] = compute_plan::branch_operation_proposals(plan).map_err(|_| invalid())?;
    let true_assignment = usize::try_from(inner.true_successor.operation).map_err(|_| invalid())?;
    let false_assignment =
        usize::try_from(inner.false_successor.operation).map_err(|_| invalid())?;
    let Some(decrement) = shape
        .field_assignments
        .into_iter()
        .find(|&operation| operation != true_assignment && operation != false_assignment)
    else {
        return Err(invalid());
    };
    if header.true_successor.operation as usize != shape.next_let
        || header.false_successor.operation as usize != shape.root_return
        || true_assignment == false_assignment
        || !shape.field_assignments.contains(&true_assignment)
        || !shape.field_assignments.contains(&false_assignment)
    {
        return Err(invalid());
    }
    let [argument] = children(plan, shape.step_call)?;
    let [seed_left, seed_right] = children(plan, shape.record_build)?;
    let [direct] = children(plan, true_assignment)?;
    let [subtracted] = children(plan, false_assignment)?;
    let [decremented] = children(plan, decrement)?;
    let [root_operand] = children(plan, shape.root_return)?;

    let mut graph = Interference::new();
    // The seed seam is included because its static sites take part in the
    // same greedy assignment, even while seed and loop lifetimes are disjoint.
    graph.hold(shape.seed_call)?;
    graph.reserve(seed_left)?;
    graph.reserve(seed_right)?;
    graph.reserve(shape.record_build)?;
    graph.end(seed_left)?;
    graph.end(seed_right)?;
    graph.convert_hold(shape.seed_call)?;
    graph.end(shape.record_build)?;
    graph.transfer(shape.seed_call, shape.initial_let)?;

    for (iteration, expected) in recurrence.iter().enumerate() {
        graph.binary(plan, header.condition)?;
        graph.end(header.condition)?;
        if iteration != 0 {
            // FA8 begins the vacancy after the successful reused lookup.
            // No old LOCAL interferes with the initializer or step hold.
            graph.end(shape.next_let)?;
        }
        graph.reserve(argument)?;
        graph.hold(shape.step_call)?;
        graph.transfer(argument, shape.step_entry)?;
        graph.binary(plan, shape.step_subtract)?;
        graph.convert_hold(shape.step_call)?;
        graph.end(shape.step_subtract)?;
        graph.end(shape.step_entry)?;
        graph.transfer(shape.step_call, shape.next_let)?;
        if graph.materialized[shape.next_let] != expected.proposed_next_generation {
            return Err(invalid());
        }
        graph.binary(plan, inner.condition)?;
        graph.end(inner.condition)?;
        let rhs = if expected.inner_true {
            graph.reserve(direct)?;
            direct
        } else {
            graph.binary(plan, subtracted)?;
            subtracted
        };
        // Field Commit mutates the existing State generation, then retires
        // the RHS. Neither assignment mints another State generation.
        graph.end(rhs)?;
        graph.binary(plan, decremented)?;
        graph.end(decremented)?;
    }
    graph.binary(plan, header.condition)?;
    graph.end(header.condition)?;

    // Preserve the closing lifetime overlap in the canonical source graph.
    // These relationships do not install or validate any Return template.
    graph.transfer(shape.initial_let, root_operand)?;
    graph.transfer(root_operand, shape.root_return)?;
    graph.end(shape.next_let)?;
    if graph.live != bit(shape.root_return)?
        || graph.held != 0
        || graph.holds != 65
        || graph.peak != MAXIMUM_LIVE
        || graph.materialized.iter().sum::<u32>() != 1_222
        || graph
            .edges
            .iter()
            .map(|row| row.count_ones() as usize)
            .sum::<usize>()
            != OVERLAPS
    {
        return Err(invalid());
    }

    let sites = compute_plan::successful_value_sites(plan).map_err(|_| invalid())?;
    let occurrences = compute_plan::occurrence_proposal(plan).map_err(|_| invalid())?;
    if sites.len() != SITES
        || sites.iter().any(|site| {
            let operation = site.key.operation as usize;
            site.key.within_operation != 0
                || graph.materialized[operation] != occurrences.by_operation[operation]
        })
    {
        return Err(invalid());
    }
    let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
    let mut edges = Vec::new();
    edges.try_reserve_exact(OVERLAPS).map_err(|_| invalid())?;
    for (left, a) in keys.iter().enumerate() {
        for (right, b) in keys.iter().enumerate().skip(left + 1) {
            if graph.edges[b.operation as usize] & bit(a.operation as usize)? != 0 {
                edges.push((left as u16, right as u16));
            }
        }
    }
    if edges.len() != OVERLAPS {
        return Err(invalid());
    }
    let mut colors = [None; OPERATIONS];
    let assigned = liveness::color(&keys, &edges).map_err(|_| invalid())?;
    for (site, row) in keys.into_iter().zip(assigned) {
        colors[site.operation as usize] = Some(row);
    }
    Ok(Proof {
        edges: graph.edges,
        colors,
    })
}

pub(super) fn colors(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<[Option<u16>; OPERATIONS], ExecutionError> {
    Ok(derive(plan, retained)?.colors)
}

pub(super) fn validate_observed(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    edges: &[u64; OPERATIONS],
    colors: &[Option<u16>; OPERATIONS],
) -> Result<(), ExecutionError> {
    let source = derive(plan, retained)?;
    if source.edges != *edges || source.colors != *colors {
        return Err(invalid());
    }
    Ok(())
}

#[test]
fn compute_loop_color_rejects_substituted_overlap_and_noncanonical_row() {
    use super::{admit, fixture::Fixture, plan};
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let original = admit::admit(&fixture, root).unwrap();
    let candidate = plan::lower(&fixture, &original).unwrap();
    let source = derive(&candidate, &original).unwrap();
    validate_observed(&candidate, &original, &source.edges, &source.colors).unwrap();
    eprintln!(
        "original compute held/live coloring: {SITES} sites, {OVERLAPS} overlaps, {MAXIMUM_LIVE} simultaneous entries, rows by operation {:?}",
        source.colors
    );
    assert_eq!(
        [1, 5, 6, 7, 8, 9, 10, 35, 37, 38, 39].map(|owner| source.colors[owner]),
        [0, 1, 1, 2, 3, 1, 2, 3, 2, 2, 4].map(Some)
    );

    // The held result excludes the parameter's row even if both locations
    // would otherwise be available over disjoint ordinary payload intervals.
    let mut wrong = source.edges;
    assert!(wrong[35] & (1 << 9) != 0 && wrong[35] & (1 << 8) == 0);
    wrong[35] ^= (1 << 9) | (1 << 8);
    assert_eq!(
        validate_observed(&candidate, &original, &wrong, &source.colors).unwrap_err(),
        invalid()
    );
    let mut wrong = source.colors;
    wrong[10] = Some(4); // free here, but above the required lowest row
    assert_eq!(
        validate_observed(&candidate, &original, &source.edges, &wrong).unwrap_err(),
        invalid()
    );
}
