//! Checked abstract interference and canonical lowest-free carrier rows.
//!
//! The caller accepts the source transition census before passing it here.
//! Neither an interval nor a row assignment authenticates physical history.

use super::{Original, ProjectionBudget};
use crate::execution::ExecutionError;

const SITES: usize = 64;
const ROWS: usize = super::super::carrier::SLOT_CAPACITY;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 interpreter interference relation")
}

fn invalid_assignment() -> ExecutionError {
    ExecutionError::integrity("N1 canonical carrier row assignment")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Key {
    pub(super) operation: u32,
    pub(super) subsite: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Generation {
    pub(super) site: Key,
    pub(super) frame: u64,
    pub(super) selected: usize,
    pub(super) incarnation: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Begin(Generation),
    End(Generation),
    Convert(Generation, Generation),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Scope {
    request: u64,
    attempt: u64,
    root: usize,
}

impl Scope {
    fn of(original: &Original<'_, '_, '_>) -> Self {
        let attempt = original.admitted.attempt();
        Self {
            request: attempt.request_identity(),
            attempt: attempt.identity(),
            root: attempt.root().0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Relation {
    scope: Scope,
    key_count: usize,
    keys: [Key; SITES],
    /// For site i, set bit j for an exact edge with j < i.
    edges: [u64; SITES],
    peak: usize,
    lifetimes: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Assignment {
    pub(super) rows: [u8; SITES],
    pub(super) used: usize,
}

#[derive(Clone, Copy)]
struct Interval {
    generation: Generation,
    site: usize,
    start: usize,
    end: Option<usize>,
}

impl Relation {
    fn empty(scope: Scope) -> Self {
        Self {
            scope,
            key_count: 0,
            keys: [Key::default(); SITES],
            edges: [0; SITES],
            peak: 0,
            lifetimes: 0,
        }
    }

    fn check_scope(&self, original: &Original<'_, '_, '_>) -> Result<(), ExecutionError> {
        if self.scope == Scope::of(original) {
            Ok(())
        } else {
            Err(invalid())
        }
    }

    fn lookup(&self, original: &Original<'_, '_, '_>, key: Key) -> Result<usize, ExecutionError> {
        self.position(original, key)?.map_err(|_| invalid())
    }

    fn position(
        &self,
        original: &Original<'_, '_, '_>,
        key: Key,
    ) -> Result<Result<usize, usize>, ExecutionError> {
        let mut start = 0;
        let mut end = self.key_count;
        while start < end {
            original.work(1)?;
            let center = start + (end - start) / 2;
            match self.keys[center].cmp(&key) {
                std::cmp::Ordering::Less => start = center + 1,
                std::cmp::Ordering::Greater => end = center,
                std::cmp::Ordering::Equal => return Ok(Ok(center)),
            }
        }
        Ok(Err(start))
    }

    fn insert_site(
        &mut self,
        original: &Original<'_, '_, '_>,
        key: Key,
    ) -> Result<(), ExecutionError> {
        let Err(position) = self.position(original, key)? else {
            return Ok(());
        };
        if self.key_count == SITES {
            return Err(invalid());
        }
        original.work(self.key_count - position + 1)?;
        self.keys
            .copy_within(position..self.key_count, position + 1);
        self.keys[position] = key;
        self.key_count += 1;
        Ok(())
    }

    fn add_edge(&mut self, left: usize, right: usize) -> Result<(), ExecutionError> {
        if left == right {
            // One static site cannot color two simultaneous generations.
            return Err(invalid());
        }
        self.edges[left.max(right)] |= 1u64 << left.min(right);
        Ok(())
    }
}

fn next_generation(prior: Generation, next: Generation) -> bool {
    // In the admitted nonrecursive corpus, an occurrence at a static site
    // is selected after the previous occurrence. A hold conversion can
    // retain its selected action and advance to the materialized phase.
    prior.selected < next.selected
        || (prior.selected == next.selected
            && prior.frame == next.frame
            && prior.incarnation < next.incarnation)
}

fn compatible_conversion(old: Generation, new: Generation) -> bool {
    old.site == new.site
        && old.frame == new.frame
        && old.incarnation == 0
        && new.incarnation == 1
        && next_generation(old, new)
}

struct Sweep {
    latest: [Option<Generation>; SITES],
    live: u64,
}

impl Sweep {
    fn begin(
        &mut self,
        original: &Original<'_, '_, '_>,
        relation: &mut Relation,
        generation: Generation,
    ) -> Result<(), ExecutionError> {
        let site = relation.lookup(original, generation.site)?;
        let bit = 1u64 << site;
        if self.live & bit != 0
            || self.latest[site].is_some_and(|old| !next_generation(old, generation))
        {
            return Err(invalid());
        }
        let mut others = self.live;
        original.work(1 + others.count_ones() as usize)?;
        while others != 0 {
            relation.add_edge(site, others.trailing_zeros() as usize)?;
            others &= others - 1;
        }
        self.latest[site] = Some(generation);
        self.live |= bit;
        relation.peak = relation.peak.max(self.live.count_ones() as usize);
        relation.lifetimes += 1;
        Ok(())
    }

    fn end(
        &mut self,
        original: &Original<'_, '_, '_>,
        relation: &Relation,
        generation: Generation,
    ) -> Result<(), ExecutionError> {
        let site = relation.lookup(original, generation.site)?;
        let bit = 1u64 << site;
        if self.live & bit == 0 || self.latest[site] != Some(generation) {
            return Err(invalid());
        }
        self.live &= !bit;
        Ok(())
    }
}

fn proposal(
    original: &Original<'_, '_, '_>,
    changes: &[Change],
    stopped: &[Generation],
) -> Result<Relation, ExecutionError> {
    let mut relation = Relation::empty(Scope::of(original));
    for change in changes {
        original.work(1)?;
        if let Change::Begin(generation) | Change::Convert(_, generation) = *change {
            relation.insert_site(original, generation.site)?;
        }
    }
    let mut state = Sweep {
        latest: [None; SITES],
        live: 0,
    };
    for change in changes {
        original.work(1)?;
        match *change {
            Change::Begin(generation) => state.begin(original, &mut relation, generation)?,
            Change::End(generation) => state.end(original, &relation, generation)?,
            Change::Convert(old, new) => {
                if !compatible_conversion(old, new) {
                    return Err(invalid());
                }
                state.end(original, &relation, old)?;
                state.begin(original, &mut relation, new)?;
            }
        }
    }
    for &generation in stopped {
        original.work(1)?;
        state.end(original, &relation, generation)?;
    }
    if state.live != 0 {
        return Err(invalid());
    }
    Ok(relation)
}

struct Intervals<'a> {
    intervals: Vec<Interval>,
    latest: [Option<usize>; SITES],
    relation: &'a Relation,
}

impl Intervals<'_> {
    fn begin(
        &mut self,
        original: &Original<'_, '_, '_>,
        generation: Generation,
        at: usize,
    ) -> Result<(), ExecutionError> {
        let site = self.relation.lookup(original, generation.site)?;
        if let Some(prior) = self.latest[site] {
            let prior = self.intervals[prior];
            if prior.end.is_none() || !next_generation(prior.generation, generation) {
                return Err(invalid());
            }
        }
        if self.intervals.len() == self.intervals.capacity() {
            return Err(invalid());
        }
        self.latest[site] = Some(self.intervals.len());
        self.intervals.push(Interval {
            generation,
            site,
            start: at,
            end: None,
        });
        Ok(())
    }

    fn end(
        &mut self,
        original: &Original<'_, '_, '_>,
        generation: Generation,
        at: usize,
    ) -> Result<(), ExecutionError> {
        let site = self.relation.lookup(original, generation.site)?;
        let index = self.latest[site].ok_or_else(invalid)?;
        let interval = &mut self.intervals[index];
        if interval.generation != generation || interval.start >= at || interval.end.is_some() {
            return Err(invalid());
        }
        interval.end = Some(at);
        Ok(())
    }
}

// Derive time intervals by joining exact generation endpoints. Separately
// intersect half-open intervals rather than reproducing the producer sweep's
// live bits and accepting the same proposed edges or stopping membership.
fn intervals(
    original: &Original<'_, '_, '_>,
    budget: &mut ProjectionBudget,
    relation: &Relation,
    changes: &[Change],
    stopped: &[Generation],
) -> Result<Relation, ExecutionError> {
    let mut count = 0usize;
    for change in changes {
        original.work(1)?;
        count += usize::from(!matches!(change, Change::End(_)));
    }
    let mut state = Intervals {
        intervals: budget.buffer(count)?,
        latest: [None; SITES],
        relation,
    };
    for (position, change) in changes.iter().enumerate() {
        original.work(1)?;
        match *change {
            Change::Begin(generation) => state.begin(original, generation, position)?,
            Change::End(generation) => state.end(original, generation, position)?,
            Change::Convert(old, new) => {
                if !compatible_conversion(old, new) {
                    return Err(invalid());
                }
                state.end(original, old, position)?;
                state.begin(original, new, position)?;
            }
        }
    }
    let mut observed = [None; SITES];
    for &generation in stopped {
        original.work(1)?;
        let site = relation.lookup(original, generation.site)?;
        if observed[site].replace(generation).is_some() {
            return Err(invalid());
        }
    }

    let mut rebuilt = Relation::empty(Scope::of(original));
    rebuilt.key_count = relation.key_count;
    rebuilt.keys = relation.keys;
    rebuilt.lifetimes = state.intervals.len();
    let mut seen = 0u64;
    let mut occupied = [0usize; SITES];
    let mut length = 0;
    for (index, interval) in state.intervals.iter().enumerate() {
        original.work(1 + length)?;
        seen |= 1u64 << interval.site;
        if interval.end.is_none() && observed[interval.site].take() != Some(interval.generation) {
            return Err(invalid());
        }
        let mut kept = 0;
        for prior in 0..length {
            let other_index = occupied[prior];
            let other = state.intervals[other_index];
            if other.end.map_or(true, |end| interval.start < end) {
                rebuilt.add_edge(interval.site, other.site)?;
                occupied[kept] = other_index;
                kept += 1;
            }
        }
        *occupied.get_mut(kept).ok_or_else(invalid)? = index;
        length = kept + 1;
        rebuilt.peak = rebuilt.peak.max(length);
    }
    original.work(relation.key_count)?;
    if seen.count_ones() as usize != relation.key_count
        || observed[..relation.key_count].iter().any(Option::is_some)
    {
        return Err(invalid());
    }
    Ok(rebuilt)
}

fn require_exact(proposed: &Relation, expected: &Relation) -> Result<(), ExecutionError> {
    if proposed == expected {
        Ok(())
    } else {
        Err(invalid())
    }
}

fn relation_controls(
    original: &Original<'_, '_, '_>,
    proposed: &Relation,
    expected: &Relation,
) -> Result<(), ExecutionError> {
    original.work(6 * SITES)?;
    let mut altered = proposed.clone();
    altered.peak ^= 1;
    reject(require_exact(&altered, expected), invalid())?;
    altered.clone_from(proposed);
    altered.lifetimes += 1;
    reject(require_exact(&altered, expected), invalid())?;
    altered.clone_from(proposed);
    altered.scope.attempt ^= 1;
    reject(altered.check_scope(original), invalid())?;
    if let Some(index) = proposed.edges.iter().position(|&row| row != 0) {
        altered.clone_from(proposed);
        altered.edges[index] &= altered.edges[index] - 1;
        reject(require_exact(&altered, expected), invalid())?;
    }
    if proposed.key_count > 1 {
        altered.clone_from(proposed);
        altered.edges[0] |= 1 << 1;
        reject(require_exact(&altered, expected), invalid())?;
    }
    Ok(())
}

fn lifecycle_controls(
    original: &Original<'_, '_, '_>,
    changes: &[Change],
) -> Result<(), ExecutionError> {
    let Some(Change::Begin(generation)) = changes.first().copied() else {
        return Ok(());
    };
    proposal(original, &[Change::Begin(generation)], &[generation])?;
    reject(
        proposal(original, &[Change::Begin(generation)], &[]).map(|_| ()),
        invalid(),
    )?;
    reject(
        proposal(
            original,
            &[
                Change::Begin(generation),
                Change::End(generation),
                Change::Begin(generation),
            ],
            &[generation],
        )
        .map(|_| ()),
        invalid(),
    )?;
    let crossed = Generation {
        frame: generation.frame ^ 1,
        ..generation
    };
    reject(
        proposal(
            original,
            &[Change::Begin(generation), Change::End(crossed)],
            &[],
        )
        .map(|_| ()),
        invalid(),
    )?;
    for &change in changes {
        original.work(1)?;
        let Change::Convert(hold, result) = change else {
            continue;
        };
        proposal(
            original,
            &[Change::Begin(hold), Change::Convert(hold, result)],
            &[result],
        )?;
        let crossed_result = Generation {
            frame: result.frame ^ 1,
            ..result
        };
        for invalid_suffix in [
            [Change::Begin(result), Change::End(hold)],
            [Change::Convert(hold, result), Change::End(hold)],
            // End the same generation so only the conversion can reject its frame.
            [
                Change::Convert(hold, crossed_result),
                Change::End(crossed_result),
            ],
        ] {
            reject(
                proposal(
                    original,
                    &[Change::Begin(hold), invalid_suffix[0], invalid_suffix[1]],
                    &[],
                )
                .map(|_| ()),
                invalid(),
            )?;
        }
        break;
    }
    Ok(())
}

fn reject(
    result: Result<(), ExecutionError>,
    expected: ExecutionError,
) -> Result<(), ExecutionError> {
    match result {
        Err(error) if error == expected => Ok(()),
        Err(error) => Err(error),
        Ok(()) => Err(expected),
    }
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    budget: &mut ProjectionBudget,
    changes: &[Change],
    stopped: &[Generation],
    controls: bool,
) -> Result<Relation, ExecutionError> {
    check_invocation(original, budget, changes, stopped, (controls, false))
}

pub(super) fn check_invocation(
    original: &Original<'_, '_, '_>,
    budget: &mut ProjectionBudget,
    changes: &[Change],
    stopped: &[Generation],
    (controls, omit_edge): (bool, bool),
) -> Result<Relation, ExecutionError> {
    budget.charge((
        0,
        3 * std::mem::size_of::<Relation>()
            + std::mem::size_of::<Sweep>()
            + std::mem::size_of::<Intervals<'_>>()
            + std::mem::size_of::<[Option<Generation>; SITES]>()
            + std::mem::size_of::<[usize; SITES]>(),
    ))?;
    original.work(4 * SITES)?;
    let proposed = proposal(original, changes, stopped)?;
    let expected = intervals(original, budget, &proposed, changes, stopped)?;
    original.work(2 * SITES)?;
    if omit_edge {
        let mut altered = proposed.clone();
        let edge = altered
            .edges
            .iter_mut()
            .find(|edge| **edge != 0)
            .ok_or_else(invalid)?;
        *edge &= *edge - 1;
        return match require_exact(&altered, &expected) {
            Err(error) if error == invalid() => {
                Err(ExecutionError::integrity(super::invocation::EDGE_ERROR))
            }
            Err(error) => Err(error),
            Ok(()) => Err(invalid()),
        };
    }
    require_exact(&proposed, &expected)?;
    if controls {
        relation_controls(original, &proposed, &expected)?;
        lifecycle_controls(original, changes)?;
    }
    Ok(proposed)
}

impl Relation {
    fn copy_edges_from(
        &mut self,
        original: &Original<'_, '_, '_>,
        other: &Self,
    ) -> Result<(), ExecutionError> {
        let mut mapped = [0; SITES];
        for (index, &key) in other.keys[..other.key_count].iter().enumerate() {
            original.work(1)?;
            mapped[index] = self.lookup(original, key)?;
        }
        for (right, &row) in other.edges[..other.key_count].iter().enumerate() {
            original.work(1 + row.count_ones() as usize)?;
            let mut preceding = row;
            while preceding != 0 {
                let left = preceding.trailing_zeros() as usize;
                self.add_edge(mapped[left], mapped[right])?;
                preceding &= preceding - 1;
            }
        }
        Ok(())
    }

    pub(super) fn merge(
        &mut self,
        original: &Original<'_, '_, '_>,
        other: &Self,
    ) -> Result<(), ExecutionError> {
        self.check_scope(original)?;
        other.check_scope(original)?;
        let mut merged = Self::empty(self.scope);
        for &key in self.keys[..self.key_count]
            .iter()
            .chain(other.keys[..other.key_count].iter())
        {
            original.work(1)?;
            merged.insert_site(original, key)?;
        }
        merged.copy_edges_from(original, self)?;
        merged.copy_edges_from(original, other)?;
        merged.peak = self.peak.max(other.peak);
        merged.lifetimes = self
            .lifetimes
            .checked_add(other.lifetimes)
            .ok_or_else(invalid)?;
        *self = merged;
        Ok(())
    }

    pub(super) fn contains(
        &self,
        original: &Original<'_, '_, '_>,
        prefix: &Self,
    ) -> Result<(), ExecutionError> {
        self.check_scope(original)?;
        prefix.check_scope(original)?;
        if prefix.peak > self.peak || prefix.lifetimes > self.lifetimes {
            return Err(invalid());
        }
        let mut mapped = [0; SITES];
        for (index, &key) in prefix.keys[..prefix.key_count].iter().enumerate() {
            mapped[index] = self.lookup(original, key)?;
        }
        for (right, &row) in prefix.edges[..prefix.key_count].iter().enumerate() {
            original.work(1 + row.count_ones() as usize)?;
            let mut preceding = row;
            while preceding != 0 {
                let left = preceding.trailing_zeros() as usize;
                if self.edges[mapped[right]] & (1u64 << mapped[left]) == 0 {
                    return Err(invalid());
                }
                preceding &= preceding - 1;
            }
        }
        Ok(())
    }

    pub(super) fn summary(&self) -> (usize, usize, usize, usize) {
        (
            self.key_count,
            self.edges[..self.key_count]
                .iter()
                .map(|row| row.count_ones() as usize)
                .sum(),
            self.lifetimes,
            self.peak,
        )
    }

    /// Project a fully checked compute relation and assignment by operation
    /// identity for comparison with the independent source-lifetime model.
    pub(super) fn check_compute_source_assignment(
        &self,
        original: &Original<'_, '_, '_>,
        sites: &[Key],
        assignment: &Assignment,
    ) -> Result<(), ExecutionError> {
        use super::super::compute_loop_colors::{validate_observed, OPERATIONS};
        self.check_scope(original)?;
        let mut colors = [None; OPERATIONS];
        let mut edges = [0u64; OPERATIONS];
        original.work(
            sites
                .len()
                .checked_add(self.key_count)
                .ok_or_else(invalid)?,
        )?;
        for (&key, &color) in sites.iter().zip(&assignment.rows) {
            let operation = key.operation as usize;
            if key.subsite != 0
                || colors
                    .get_mut(operation)
                    .ok_or_else(invalid)?
                    .replace(u16::from(color))
                    .is_some()
            {
                return Err(invalid());
            }
        }
        for (index, &key) in self.keys[..self.key_count].iter().enumerate() {
            let operation = key.operation as usize;
            let output = edges.get_mut(operation).ok_or_else(invalid)?;
            if key.subsite != 0 {
                return Err(invalid());
            }
            let mut prior = self.edges[index];
            original.work(prior.count_ones() as usize)?;
            while prior != 0 {
                let previous = self.keys[prior.trailing_zeros() as usize];
                if previous.subsite != 0 || previous.operation >= key.operation {
                    return Err(invalid());
                }
                *output |= 1u64 << previous.operation;
                prior &= prior - 1;
            }
        }
        let retained = original.admitted.contract();
        let plan = super::super::plan::lower(original.admitted.attempt().fixture(), retained)?;
        validate_observed(&plan, retained, &edges, &colors)
    }

    pub(super) fn assignment(
        &self,
        original: &Original<'_, '_, '_>,
        sites: &[Key],
        controls: bool,
    ) -> Result<Assignment, ExecutionError> {
        self.check_scope(original)?;
        original.work(sites.len())?;
        if sites.len() > SITES || sites.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(invalid_assignment());
        }
        let mut relation = Self::empty(self.scope);
        relation.keys[..sites.len()].copy_from_slice(sites);
        relation.key_count = sites.len();
        relation.copy_edges_from(original, self)?;
        if self.peak > ROWS {
            return Err(invalid_assignment());
        }

        let mut proposed = Assignment {
            rows: [0; SITES],
            used: 0,
        };
        for (index, &row) in relation.edges[..relation.key_count].iter().enumerate() {
            original.work(1 + row.count_ones() as usize)?;
            let mut unavailable = 0u32;
            let mut preceding = row;
            while preceding != 0 {
                let prior = preceding.trailing_zeros() as usize;
                unavailable |= 1u32 << proposed.rows[prior];
                preceding &= preceding - 1;
            }
            let selected = unavailable.trailing_ones() as usize;
            if selected >= ROWS {
                return Err(invalid_assignment());
            }
            proposed.rows[index] = u8::try_from(selected).map_err(|_| invalid_assignment())?;
            proposed.used = proposed.used.max(selected + 1);
        }
        relation.validate_assignment(original, &proposed)?;
        if controls && !sites.is_empty() {
            relation.assignment_controls(original, &mut proposed)?;
        }
        Ok(proposed)
    }

    fn validate_assignment(
        &self,
        original: &Original<'_, '_, '_>,
        assignment: &Assignment,
    ) -> Result<(), ExecutionError> {
        let mut used = 0;
        for index in 0..self.key_count {
            original.work(1 + index)?;
            let selected = usize::from(assignment.rows[index]);
            if selected >= ROWS {
                return Err(invalid_assignment());
            }
            let mut blockers = [None; ROWS];
            for (prior, &row) in assignment.rows[..index].iter().enumerate() {
                if self.edges[index] & (1u64 << prior) != 0 {
                    let row = usize::from(row);
                    *blockers.get_mut(row).ok_or_else(invalid_assignment)? = Some(prior);
                }
            }
            original.work(selected + 1)?;
            if blockers[selected].is_some() || blockers[..selected].iter().any(Option::is_none) {
                return Err(invalid_assignment());
            }
            used = used.max(selected + 1);
        }
        if used != assignment.used {
            return Err(invalid_assignment());
        }
        Ok(())
    }

    fn assignment_controls(
        &self,
        original: &Original<'_, '_, '_>,
        proposed: &mut Assignment,
    ) -> Result<(), ExecutionError> {
        if ROWS > 1 {
            // First site has no predecessor, so row 1 introduces a gap.
            proposed.rows[0] = 1;
            reject(
                self.validate_assignment(original, proposed),
                invalid_assignment(),
            )?;
            proposed.rows[0] = 0;
        }
        proposed.used += 1;
        reject(
            self.validate_assignment(original, proposed),
            invalid_assignment(),
        )?;
        proposed.used -= 1;
        original.work(self.key_count)?;
        if let Some(right) = self.edges[..self.key_count]
            .iter()
            .position(|&row| row != 0)
        {
            let left = self.edges[right].trailing_zeros() as usize;
            let row = proposed.rows[right];
            proposed.rows[right] = proposed.rows[left];
            reject(
                self.validate_assignment(original, proposed),
                invalid_assignment(),
            )?;
            proposed.rows[right] = row;
        }
        Ok(())
    }
}
