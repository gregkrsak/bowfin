//! The original compute fixture's checked held-plus-live slot coloring.
//!
//! Derive interference from source-owned lifetime boundaries, independently
//! of ordinary task and slot observations. The ordinary matrix checks all
//! projected edges and lowest-free rows against this derivation. This is
//! pre-emission evidence and does not validate a generated carrier's history.

use super::{
    carrier::SLOT_CAPACITY,
    compute_join_budget::Budget,
    compute_plan, liveness,
    plan::{NativePlanV1, Transfer},
    validate::{self, HoldStaticAssociation, SourceWork},
};
use crate::{
    execution::{contract::Contract, ExecutionError},
    hir::{ExprKind, FunctionId},
    mir::{BasicBlockId, Terminator},
};

pub(super) const OPERATIONS: usize = 40;
const ITERATIONS: usize = 64;
const SITES: usize = compute_plan::VALUE_SITES;
const OVERLAPS: usize = 59;
const MAXIMUM_LIVE: u32 = 5;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 original compute held/live colors")
}

/// Original-source recurrence and its canonical live-plus-held row coloring.
/// This is bounded source metadata with no borrow of the mutable proposal.
#[derive(Clone, Copy)]
pub(super) struct LoopSource {
    pub(super) root_entry: u32,
    pub(super) header: BasicBlockId,
    pub(super) body: BasicBlockId,
    pub(super) shape: compute_plan::ComputeStructure,
    pub(super) iterations: [compute_plan::ComputeIteration; ITERATIONS],
    pub(super) occurrences: [u32; OPERATIONS],
    pub(super) colors: [Option<u16>; OPERATIONS],
    pub(super) sites: [liveness::Site; SITES],
    pub(super) seed: HoldStaticAssociation,
    pub(super) step: HoldStaticAssociation,
}

pub(super) fn prepare_accounted(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    budget: &Budget<'_, '_, '_>,
) -> Result<LoopSource, ExecutionError> {
    let (source, _) = prepare_accounted_with_peak(plan, original, budget)?;
    Ok(source)
}

/// Rebuild the source recurrence and the simultaneous live-plus-held peak
/// under the original approved Contract, retaining the same source layout.
pub(super) fn prepare_accounted_with_peak(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    budget: &Budget<'_, '_, '_>,
) -> Result<(LoopSource, u32), ExecutionError> {
    validate::structural_approval_accounted(plan, original, budget)?;
    validate::edges_accounted(plan, original, budget)?;
    validate::relationships_accounted(plan, budget)?;
    prepare_from_source_with_peak(plan, original, &|units| budget.work(units))
}

pub(super) fn prepare_from_source(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    work: SourceWork<'_>,
) -> Result<LoopSource, ExecutionError> {
    let (source, _) = prepare_from_source_with_peak(plan, original, work)?;
    Ok(source)
}

fn prepare_from_source_with_peak(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    work: SourceWork<'_>,
) -> Result<(LoopSource, u32), ExecutionError> {
    let shape = compute_plan::structure_from_source(plan, work)?;
    let root = validate::source_function(plan, original.entry(), work)?;
    let Terminator::Goto { target: header } =
        validate::source_block(root, root.entry(), work)?.terminator()
    else {
        return Err(invalid());
    };
    let Terminator::Branch {
        then_target: body, ..
    } = validate::source_block(root, *header, work)?.terminator()
    else {
        return Err(invalid());
    };
    work(ITERATIONS)?;
    let mut iterations = [compute_plan::ComputeIteration::default(); ITERATIONS];
    let mut count = 0;
    compute_plan::nominal_control_from_source(plan, &shape, work, |row| {
        work(1)?;
        *iterations.get_mut(count).ok_or_else(invalid)? = row;
        count += 1;
        Ok(())
    })?;
    if count != iterations.len() {
        return Err(invalid());
    }
    // Re-evaluate the numeric loop and each generation from the retained
    // original MIR before its results can drive the liveness graph.
    validate::validate_compute_recurrence_from_source(original, &iterations, work)?;
    let occurrences = compute_plan::occurrences_from_source(plan, &shape, work)?.by_operation;
    let sites = compute_plan::value_sites_from_source(plan, &shape, work)?;
    let proof = derive_from_source(plan, &shape, &iterations, &sites, &occurrences, work)?;
    let seed = validate::hold_static_association_from_source(plan, shape.seed_call, work)?;
    let step = validate::hold_static_association_from_source(plan, shape.step_call, work)?;
    Ok((
        LoopSource {
            root_entry: u32::try_from(shape.root_entry).map_err(|_| invalid())?,
            header: *header,
            body: *body,
            shape,
            iterations,
            occurrences,
            colors: proof.colors,
            sites,
            seed,
            step,
        },
        proof.peak,
    ))
}

impl LoopSource {
    /// Bind the installed subset's slot rows to the independently derived
    /// graph. Exact operation-local slot roles and exits are checked by the
    /// corresponding family validators.
    pub(super) fn check_installed_colors(
        &self,
        plan: &NativePlanV1<'_>,
        budget: &Budget<'_, '_, '_>,
    ) -> Result<(), ExecutionError> {
        for (operation, proposed) in plan.operations.iter().enumerate() {
            budget.work(1)?;
            let Some(facts) = &proposed.facts else {
                continue;
            };
            let color = self.colors.get(operation).ok_or_else(invalid)?;
            match (color, facts.slots.as_slice()) {
                (None, []) => (),
                (Some(expected), [slot])
                    if slot.operation == operation && slot.color == *expected =>
                {
                    ()
                }
                _ => return Err(invalid()),
            }
        }
        Ok(())
    }
}

struct Interference<'a> {
    work: SourceWork<'a>,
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

impl<'a> Interference<'a> {
    fn new(work: SourceWork<'a>) -> Self {
        Self {
            work,
            live: 0,
            held: 0,
            edges: [0; OPERATIONS],
            materialized: [0; OPERATIONS],
            holds: 0,
            peak: 0,
        }
    }

    fn start(&mut self, operation: usize) -> Result<u64, ExecutionError> {
        (self.work)(1)?;
        let bit = bit(operation)?;
        if self.live & bit != 0 {
            return Err(invalid());
        }
        let mut live = self.live;
        while live != 0 {
            (self.work)(1)?;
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
        (self.work)(1)?;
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
        (self.work)(1)?;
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
        (self.work)(1)?;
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
    peak: u32,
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
    let sites = compute_plan::successful_value_sites(plan).map_err(|_| invalid())?;
    let occurrences = compute_plan::occurrence_proposal(plan).map_err(|_| invalid())?;
    derive_from_source(
        plan,
        &shape,
        &recurrence,
        &sites,
        &occurrences.by_operation,
        &|_| Ok(()),
    )
}

fn derive_from_source(
    plan: &NativePlanV1<'_>,
    shape: &compute_plan::ComputeStructure,
    recurrence: &[compute_plan::ComputeIteration],
    sites: &[liveness::Site],
    occurrences: &[u32],
    work: SourceWork<'_>,
) -> Result<Proof, ExecutionError> {
    use super::plan::PlanRole;
    work(1)?;
    if plan.operations.len() != OPERATIONS || occurrences.len() != OPERATIONS {
        return Err(invalid());
    }
    let original = validate::source_function(plan, plan.root, work)?;
    let branch = |operation: usize| -> Result<_, ExecutionError> {
        work(1)?;
        let op = plan.operations.get(operation).ok_or_else(invalid)?;
        let source = validate::source_block(original, op.block, work)?;
        let Terminator::Branch {
            then_target,
            else_target,
            ..
        } = source.terminator()
        else {
            return Err(invalid());
        };
        let [condition] = children(plan, operation)?;
        let successor = |target| {
            let block = validate::source_block(original, target, work)?;
            let role = if block.statements().is_empty() {
                PlanRole::Terminator
            } else {
                PlanRole::Statement
            };
            validate::unique_source_operation(plan, work, |candidate| {
                Ok(candidate.function == plan.root
                    && candidate.block == target
                    && candidate.statement == 0
                    && candidate.role == role)
            })
        };
        Ok((
            condition,
            successor(*then_target)?,
            successor(*else_target)?,
        ))
    };
    let (header_condition, loop_body, loop_exit) = branch(shape.branches[0])?;
    let (inner_condition, true_assignment, false_assignment) = branch(shape.branches[1])?;
    work(shape.field_assignments.len())?;
    let Some(decrement) = shape
        .field_assignments
        .into_iter()
        .find(|&operation| operation != true_assignment && operation != false_assignment)
    else {
        return Err(invalid());
    };
    if loop_body != shape.next_let
        || loop_exit != shape.root_return
        || true_assignment == false_assignment
        || !shape.field_assignments.contains(&true_assignment)
        || !shape.field_assignments.contains(&false_assignment)
    {
        return Err(invalid());
    }
    work(6)?;
    let [argument] = children(plan, shape.step_call)?;
    let [seed_left, seed_right] = children(plan, shape.record_build)?;
    let [direct] = children(plan, true_assignment)?;
    let [subtracted] = children(plan, false_assignment)?;
    let [decremented] = children(plan, decrement)?;
    let [root_operand] = children(plan, shape.root_return)?;

    work(2 * OPERATIONS)?;
    let mut graph = Interference::new(work);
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
        work(1)?;
        graph.binary(plan, header_condition)?;
        graph.end(header_condition)?;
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
        graph.binary(plan, inner_condition)?;
        graph.end(inner_condition)?;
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
    graph.binary(plan, header_condition)?;
    graph.end(header_condition)?;

    // Preserve the closing lifetime overlap in the canonical source graph.
    // These relationships do not install or validate any Return template.
    graph.transfer(shape.initial_let, root_operand)?;
    graph.transfer(root_operand, shape.root_return)?;
    graph.end(shape.next_let)?;
    work(2 * OPERATIONS)?;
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

    if sites.len() != SITES {
        return Err(invalid());
    }
    work(OPERATIONS)?;
    let mut colors = [None; OPERATIONS];
    let mut projected_edges = 0;
    // Sites are checked in source-operation order. Each row holds exactly
    // the lower-numbered neighbors of this site in the same interference
    // graph, so their assigned colors determine the lowest available row.
    for site in sites {
        work(1)?;
        let operation = site.key.operation as usize;
        if site.key.within_operation != 0
            || graph.materialized.get(operation) != occurrences.get(operation)
            || colors.get(operation) != Some(&None)
        {
            return Err(invalid());
        }
        let mut used = 0_u32;
        let mut lower = graph.edges[operation];
        while lower != 0 {
            work(1)?;
            let neighbor = lower.trailing_zeros() as usize;
            let color = colors[neighbor].ok_or_else(invalid)?;
            used |= 1_u32 << color;
            projected_edges += 1;
            lower &= lower - 1;
        }
        let row = used.trailing_ones();
        if row as usize >= SLOT_CAPACITY {
            return Err(invalid());
        }
        colors[operation] = Some(row as u16);
    }
    if projected_edges != OVERLAPS {
        return Err(invalid());
    }
    Ok(Proof {
        edges: graph.edges,
        colors,
        peak: graph.peak,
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

// Pre-emission replay of source-owned lifetime effects at the canonical
// indices. This projection models identity, state, and row eligibility. The
// actual payload and event chronology are separate validation inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Generation {
    operation: usize,
    activation: u32,
    number: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LifetimePhase {
    Hold,
    Begin,
    Convert,
    End,
}

pub(super) struct LifetimeEffect {
    pub(super) phase: LifetimePhase,
    pub(super) operation: usize,
    pub(super) activation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Unused,
    Reserved,
    Partial(u16),
    Available,
    Vacant,
    Transferred,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    generation: Option<Generation>,
    state: State,
    events: u8,
    outbound: u8,
}

impl Row {
    const EMPTY: Self = Self {
        generation: None,
        state: State::Unused,
        events: 0,
        outbound: 0,
    };

    fn eligible_for_hold(self) -> bool {
        self == Self::EMPTY
            || (self
                .generation
                .is_some_and(|generation| generation.number != 0)
                && matches!(self.events, 3..=5)
                && match self.state {
                    State::Vacant => self.outbound <= 2,
                    State::Transferred => matches!(self.outbound, 1..=2),
                    _ => false,
                })
    }

    fn event(&mut self) -> Result<(), ExecutionError> {
        if self.events == 5 {
            return Err(invalid());
        }
        self.events += 1;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Hold {
    callee: u32,
    binding: HoldStaticAssociation,
    row: Row,
}

struct History<'a> {
    colors: &'a [Option<u16>; OPERATIONS],
    project: &'a mut dyn FnMut(LifetimeEffect) -> Result<(), ExecutionError>,
    rows: [Row; SLOT_CAPACITY],
    available: [Option<Generation>; OPERATIONS],
    generations: [u32; OPERATIONS],
    root_counts: [u32; OPERATIONS],
    prior_callee: [u32; OPERATIONS],
    owners: [FunctionId; OPERATIONS],
    root: FunctionId,
    active: Option<(u32, FunctionId)>,
    hold: Option<Hold>,
    entered: u32,
    converted: u32,
    mutations: usize,
}

impl<'a> History<'a> {
    fn new(
        plan: &NativePlanV1<'_>,
        colors: &'a [Option<u16>; OPERATIONS],
        project: &'a mut dyn FnMut(LifetimeEffect) -> Result<(), ExecutionError>,
    ) -> Self {
        Self {
            colors,
            project,
            owners: std::array::from_fn(|site| plan.operations[site].function),
            root: plan.root,
            rows: [Row::EMPTY; SLOT_CAPACITY],
            available: [None; OPERATIONS],
            generations: [0; OPERATIONS],
            root_counts: [0; OPERATIONS],
            prior_callee: [0; OPERATIONS],
            active: None,
            hold: None,
            entered: 1,
            converted: 0,
            mutations: 0,
        }
    }

    fn index(&self, site: usize) -> Result<usize, ExecutionError> {
        self.colors[site]
            .map(usize::from)
            .filter(|&index| index < SLOT_CAPACITY)
            .ok_or_else(invalid)
    }

    fn live(&self, site: usize, state: State) -> Result<usize, ExecutionError> {
        let index = self.index(site)?;
        let expected = self.available[site].ok_or_else(invalid)?;
        if self.rows[index].generation != Some(expected) || self.rows[index].state != state {
            return Err(invalid());
        }
        Ok(index)
    }

    fn materialize(&mut self, site: usize) -> Result<Generation, ExecutionError> {
        let index = self.index(site)?;
        if !self.rows[index].eligible_for_hold()
            || self.available[site].is_some()
            || self
                .hold
                .is_some_and(|h| self.colors[h.binding.call as usize] == self.colors[site])
        {
            return Err(invalid());
        }
        let (activation, number) = if self.owners[site] == self.root {
            self.root_counts[site] += 1;
            (1, self.root_counts[site])
        } else {
            let (activation, _) = self
                .active
                .filter(|(_, function)| *function == self.owners[site])
                .ok_or_else(invalid)?;
            if self.prior_callee[site] >= activation {
                return Err(invalid());
            }
            self.prior_callee[site] = activation;
            (activation, 1)
        };
        if self.rows[index].generation.is_some_and(|prior| {
            (prior.operation, prior.activation) == (site, activation) && prior.number + 1 != number
        }) {
            return Err(invalid());
        }
        self.generations[site] += 1;
        let generation = Generation {
            operation: site,
            activation,
            number,
        };
        self.available[site] = Some(generation);
        self.rows[index] = Row {
            generation: Some(generation),
            state: State::Reserved,
            events: 1,
            outbound: 0,
        };
        Ok(generation)
    }

    fn emit(&mut self, phase: LifetimePhase, generation: Generation) -> Result<(), ExecutionError> {
        (self.project)(LifetimeEffect {
            phase,
            operation: generation.operation,
            activation: generation.activation,
        })
    }

    fn reserve(&mut self, site: usize) -> Result<(), ExecutionError> {
        let generation = self.materialize(site)?;
        self.emit(LifetimePhase::Begin, generation)
    }

    fn end(&mut self, site: usize) -> Result<(), ExecutionError> {
        let generation = self.available[site].take().ok_or_else(invalid)?;
        self.emit(LifetimePhase::End, generation)
    }

    fn write(&mut self, site: usize, previous: State, next: State) -> Result<(), ExecutionError> {
        if !matches!(
            (previous, next),
            (State::Reserved, State::Available | State::Partial(2))
                | (State::Partial(2), State::Partial(3))
                | (State::Partial(3), State::Available)
                | (State::Available, State::Vacant)
        ) {
            return Err(invalid());
        }
        let index = self.live(site, previous)?;
        self.rows[index].event()?;
        self.rows[index].state = next;
        if next == State::Vacant {
            self.end(site)?;
        }
        Ok(())
    }

    fn value(&mut self, site: usize) -> Result<(), ExecutionError> {
        self.reserve(site)?;
        self.write(site, State::Reserved, State::Available)
    }

    fn vacate(&mut self, site: usize) -> Result<(), ExecutionError> {
        self.write(site, State::Available, State::Vacant)
    }

    fn transfer(
        &mut self,
        mode: Transfer,
        source: usize,
        target: usize,
    ) -> Result<(), ExecutionError> {
        let source_row = self.live(source, State::Available)?;
        let target_row = self.live(target, State::Reserved)?;
        if source_row == target_row || self.rows[source_row].outbound == 2 {
            return Err(invalid());
        }
        self.rows[source_row].event()?;
        self.rows[source_row].outbound += 1;
        self.rows[target_row].event()?;
        self.rows[target_row].state = State::Available;
        if mode == Transfer::Move {
            self.rows[source_row].state = State::Transferred;
            self.end(source)?;
        }
        Ok(())
    }

    fn bind(&mut self, mode: Transfer, source: usize, target: usize) -> Result<(), ExecutionError> {
        self.reserve(target)?;
        self.transfer(mode, source, target)
    }

    fn enter(&mut self, binding: HoldStaticAssociation) -> Result<(), ExecutionError> {
        let index = self.index(binding.call as usize)?;
        let row = self.rows[index];
        if binding.caller != self.root
            || self.active.is_some()
            || self.hold.is_some()
            || !row.eligible_for_hold()
        {
            return Err(invalid());
        }
        self.entered += 1;
        self.active = Some((self.entered, binding.callee));
        self.hold = Some(Hold {
            row,
            callee: self.entered,
            binding,
        });
        (self.project)(LifetimeEffect {
            phase: LifetimePhase::Hold,
            operation: binding.call as usize,
            activation: 1,
        })
    }

    fn checked_hold(
        &self,
        binding: HoldStaticAssociation,
        callee: u32,
    ) -> Result<Hold, ExecutionError> {
        let hold = self.hold.ok_or_else(invalid)?;
        if hold.binding != binding
            || hold.callee != callee
            || self.active != Some((callee, binding.callee))
            || self.rows[self.index(binding.call as usize)?] != hold.row
        {
            return Err(invalid());
        }
        Ok(hold)
    }

    fn convert(
        &mut self,
        binding: HoldStaticAssociation,
        callee: u32,
    ) -> Result<(), ExecutionError> {
        self.checked_hold(binding, callee)?;
        self.hold = None;
        let generation = self.materialize(binding.call as usize)?;
        self.converted += 1;
        self.emit(LifetimePhase::Convert, generation)
    }

    #[cfg(test)]
    fn abandon(
        &mut self,
        binding: HoldStaticAssociation,
        callee: u32,
    ) -> Result<(), ExecutionError> {
        self.checked_hold(binding, callee)?;
        // Configured-limit termination abandons purely noncarrier state.
        // There is no row vacancy or call-result materialization.
        self.hold = None;
        Ok(())
    }

    fn leave(&mut self, callee: u32, function: FunctionId) -> Result<(), ExecutionError> {
        if self.active != Some((callee, function))
            || self.hold.is_some()
            || self
                .available
                .iter()
                .flatten()
                .any(|generation| generation.activation == callee)
        {
            return Err(invalid());
        }
        self.active = None;
        Ok(())
    }

    fn binary(
        &mut self,
        plan: &NativePlanV1<'_>,
        operation: usize,
        left_source: Option<usize>,
    ) -> Result<(), ExecutionError> {
        let [left, right] = children(plan, operation)?;
        if let Some(source) = left_source {
            self.bind(Transfer::Copy, source, left)?;
        } else {
            self.value(left)?;
        }
        self.value(right)?;
        self.vacate(right)?;
        self.vacate(left)?;
        self.value(operation)
    }

    fn mutate(&mut self, owner: usize, rhs: usize) -> Result<(), ExecutionError> {
        // EV2 treats in-place writes separately from the owner's lifetime.
        self.live(owner, State::Available)?;
        self.vacate(rhs)?;
        self.mutations += 1;
        Ok(())
    }
}

/// Bind the original source chronology to a bounded canonical-row forecast.
/// Each physical sample here is a model of an index, not a carrier readback.
pub(super) fn check_source_row_history(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<(), ExecutionError> {
    project_source_lifetimes(plan, retained, |_| Ok(()))
}

pub(super) fn project_source_lifetimes(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    mut project: impl FnMut(LifetimeEffect) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    let proof = derive(plan, retained)?;
    let shape = compute_plan::structure(plan).map_err(|_| invalid())?;
    let iterations = compute_plan::nominal_control_path(plan).map_err(|_| invalid())?;
    let [header, inner] = compute_plan::branch_operation_proposals(plan).map_err(|_| invalid())?;
    let then_assign = inner.true_successor.operation as usize;
    let else_assign = inner.false_successor.operation as usize;
    let decrement = shape
        .field_assignments
        .into_iter()
        .find(|&op| op != then_assign && op != else_assign)
        .ok_or_else(invalid)?;
    let [then_rhs] = children(plan, then_assign)?;
    let [else_rhs] = children(plan, else_assign)?;
    let [remaining] = children(plan, decrement)?;
    let [argument] = children(plan, shape.step_call)?;
    let [exit_operand] = children(plan, shape.root_return)?;
    let seed = validate::derive_hold_static_association(plan, shape.seed_call)?;
    let step = validate::derive_hold_static_association(plan, shape.step_call)?;
    if children(plan, seed.return_operation as usize)? != [shape.record_build]
        || children(plan, step.return_operation as usize)? != [shape.step_subtract]
    {
        return Err(invalid());
    }
    let build = plan.operations[shape.record_build]
        .expression
        .as_ref()
        .ok_or_else(invalid)?;
    let ExprKind::RecordConstruct { fields, .. } = &build.kind else {
        return Err(invalid());
    };
    let [first_field, second_field] = fields.as_slice() else {
        return Err(invalid());
    };
    let [first, second] = children(plan, shape.record_build)?;
    let first_mask = 1u16
        .checked_shl(u32::try_from(first_field.field.0).map_err(|_| invalid())?)
        .ok_or_else(invalid)?;
    let second_mask = 1u16
        .checked_shl(u32::try_from(second_field.field.0).map_err(|_| invalid())?)
        .ok_or_else(invalid)?;
    if first_mask != 2 || second_mask != 1 {
        return Err(invalid());
    }

    let mut history = History::new(plan, &proof.colors, &mut project);
    history.enter(seed)?;
    history.value(first)?;
    history.value(second)?;
    history.reserve(shape.record_build)?;
    history.write(
        shape.record_build,
        State::Reserved,
        State::Partial(first_mask),
    )?;
    history.vacate(first)?;
    history.write(
        shape.record_build,
        State::Partial(first_mask),
        State::Partial(first_mask | second_mask),
    )?;
    history.vacate(second)?;
    history.write(
        shape.record_build,
        State::Partial(first_mask | second_mask),
        State::Available,
    )?;
    history.convert(seed, 2)?;
    history.transfer(Transfer::Move, shape.record_build, shape.seed_call)?;
    history.leave(2, seed.callee)?;
    history.bind(Transfer::Move, shape.seed_call, shape.initial_let)?;

    for (index, iteration) in iterations.iter().enumerate() {
        history.live(shape.initial_let, State::Available)?;
        history.binary(plan, header.condition, None)?;
        history.vacate(header.condition)?;
        if index != 0 {
            history.vacate(shape.next_let)?;
        }
        history.value(argument)?;
        history.enter(step)?;
        let callee = u32::try_from(index).map_err(|_| invalid())? + 3;
        history.bind(Transfer::Copy, argument, shape.step_entry)?;
        history.vacate(argument)?;
        history.binary(plan, shape.step_subtract, Some(shape.step_entry))?;
        history.convert(step, callee)?;
        history.transfer(Transfer::Copy, shape.step_subtract, shape.step_call)?;
        history.vacate(shape.step_subtract)?;
        history.vacate(shape.step_entry)?;
        history.leave(callee, step.callee)?;
        history.bind(Transfer::Copy, shape.step_call, shape.next_let)?;
        history.vacate(shape.step_call)?;
        if history.available[shape.next_let]
            != Some(Generation {
                operation: shape.next_let,
                activation: 1,
                number: iteration.proposed_next_generation,
            })
        {
            return Err(invalid());
        }
        history.binary(plan, inner.condition, Some(shape.next_let))?;
        history.vacate(inner.condition)?;
        let rhs = if iteration.inner_true {
            history.bind(Transfer::Copy, shape.next_let, then_rhs)?;
            then_rhs
        } else {
            history.binary(plan, else_rhs, Some(shape.next_let))?;
            else_rhs
        };
        history.mutate(shape.initial_let, rhs)?;
        history.binary(plan, remaining, None)?;
        history.mutate(shape.initial_let, remaining)?;
    }
    history.live(shape.initial_let, State::Available)?;
    history.binary(plan, header.condition, None)?;
    history.vacate(header.condition)?;
    history.bind(Transfer::Move, shape.initial_let, exit_operand)?;
    history.bind(Transfer::Move, exit_operand, shape.root_return)?;
    history.vacate(shape.next_let)?;

    let occurrences = compute_plan::occurrence_proposal(plan).map_err(|_| invalid())?;
    if history.available.iter().flatten().count() != 1
        || history.live(shape.root_return, State::Available).is_err()
        || history.active.is_some()
        || history.hold.is_some()
        || (history.entered, history.converted, history.mutations) != (66, 65, 128)
        || history.generations.iter().sum::<u32>() != 1_222
        || history
            .generations
            .iter()
            .enumerate()
            .any(|(site, &count)| {
                count != proof.colors[site].map_or(0, |_| occurrences.by_operation[site])
            })
    {
        return Err(invalid());
    }
    Ok(())
}

#[test]
fn compute_source_row_history_rejects_hold_and_generation_changes() {
    use super::{admit, fixture::Fixture, plan};
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let original = admit::admit(&fixture, root).unwrap();
    let candidate = plan::lower(&fixture, &original).unwrap();
    check_source_row_history(&candidate, &original).unwrap();

    let colors = colors(&candidate, &original).unwrap();
    let shape = compute_plan::structure(&candidate).unwrap();
    let seed = validate::derive_hold_static_association(&candidate, shape.seed_call).unwrap();
    let step = validate::derive_hold_static_association(&candidate, shape.step_call).unwrap();
    let mut shared_color = colors;
    shared_color[shape.record_build] = colors[shape.seed_call];
    let mut ignore = |_| Ok(());
    let mut malformed = History::new(&candidate, &shared_color, &mut ignore);
    malformed.enter(seed).unwrap();
    assert_eq!(malformed.reserve(shape.record_build), Err(invalid()));

    let mut history = History::new(&candidate, &colors, &mut ignore);
    let row = history.index(shape.seed_call).unwrap();
    assert_eq!(history.rows[row], Row::EMPTY);
    history.enter(seed).unwrap();
    assert_eq!(history.reserve(shape.seed_call), Err(invalid()));
    assert_eq!(history.convert(seed, 3), Err(invalid()));
    assert_eq!(history.abandon(step, 2), Err(invalid()));
    history.rows[row].events = 1;
    assert_eq!(history.convert(seed, 2), Err(invalid()));
    history.rows[row] = Row::EMPTY;
    history.abandon(seed, 2).unwrap();
    assert_eq!(history.rows[row], Row::EMPTY);
    assert_eq!(history.generations[shape.seed_call], 0);

    let mut history = History::new(&candidate, &colors, &mut ignore);
    history.enter(seed).unwrap();
    history.value(shape.record_build).unwrap();
    history.convert(seed, 2).unwrap();
    history
        .transfer(Transfer::Move, shape.record_build, shape.seed_call)
        .unwrap();
    assert_eq!(history.vacate(shape.record_build), Err(invalid()));
    assert_eq!(history.reserve(shape.record_build), Err(invalid()));
    history.leave(2, seed.callee).unwrap();
    history
        .bind(Transfer::Move, shape.seed_call, shape.initial_let)
        .unwrap();
    assert_eq!(history.rows[row].state, State::Transferred);
    assert_eq!(history.index(shape.step_call), Ok(row));
    let transferred = history.rows[row];
    history.enter(step).unwrap();
    history.abandon(step, 3).unwrap();
    assert_eq!(history.rows[row], transferred);
    assert_eq!(history.generations[shape.step_call], 0);
    eprintln!("compute canonical-row forecast: 1,222 generations, 65 hold conversions in 66 activations, 128 separate in-place mutations; eligibility, stale hold and post-Move controls reject");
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
