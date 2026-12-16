//! Bounded logical geometry bookkeeping used by a future original-MIR proof.
//!
//! This is not an expansion of MIR and cannot establish event, cut, liveness,
//! scheduling, or semantic correspondence. In particular callers do not gain
//! emission authority from these arithmetic operations.
use super::{
    compute_join_budget::Budget,
    fixture::Attempt,
    plan::{GeometryCut, GeometryVector, Publication, ReserveComponent, VectorState},
};
use crate::execution::ExecutionError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VectorKey {
    pub(super) vector: GeometryVector,
    pub(super) instance: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReserveRequest {
    pub(super) key: VectorKey,
    pub(super) additional: u32,
}

pub(super) fn unit(vector: GeometryVector) -> u64 {
    match vector {
        GeometryVector::Frames => 88,
        GeometryVector::Tasks => 136,
        GeometryVector::Values => 48,
        GeometryVector::FrameSlots => 64,
        GeometryVector::RecordFields => 56,
        GeometryVector::PublicFields => 24,
    }
}

/// Tracks logical vector capacities, not compiler allocations or native bytes.
/// Each per-frame or per-record vector has a separate positive instance ID;
/// globally owned vectors use instance zero. Capacity arithmetic uses the
/// reference `try_reserve_exact` rule, which still requires the independent
/// Rust-1.80 runtime geometry gate before any native execution.
pub(super) struct GeometryBook {
    vectors: Vec<(VectorKey, VectorState)>,
    current: u64,
    maximum: u64,
    rows: Vec<GeometryCut>,
}

/// Run the compute source walk as a predecessor proposal, as an accounted
/// construction, or against exact retained rows. Verification uses only the
/// cursor and does not allocate a second history.
pub(super) enum GeometryRun<'a> {
    Proposal(GeometryBook, GeometryOrdinals),
    Metered {
        destination: GeometryDestination<'a>,
        budget: &'a dyn GeometryDebit,
        cursor: &'a mut GeometryCursor,
    },
}

pub(super) enum GeometryDestination<'a> {
    Expected(&'a [GeometryCut]),
    OrderBySource {
        rows: &'a [GeometryCut],
        by_identity: &'a [u16],
        order: &'a mut [usize],
    },
    ExpectedOrder {
        rows: &'a [GeometryCut],
        order: &'a [usize],
    },
    Constructed {
        rows: &'a mut Vec<GeometryCut>,
        allocate_components:
            &'a mut dyn FnMut(usize) -> Result<Vec<ReserveComponent>, ExecutionError>,
    },
    Projected {
        prior: ProjectionPrior<'a>,
        operations: &'a [usize],
        rows: &'a mut Vec<GeometryCut>,
        allocate_components:
            &'a mut dyn FnMut(usize) -> Result<Vec<ReserveComponent>, ExecutionError>,
    },
}

// Dense scratch indexing for the original compute closure: at most 65
// occurrences (including the final header), with at most four storage cuts
// per occurrence (the initial Let and seed constructor). The source cursor
// still checks every indexed row; this index cannot supply source authority.
const COMPUTE_GEOMETRY_OCCURRENCES: usize = 65;
const COMPUTE_GEOMETRY_ORDINALS: usize = 4;
pub(super) const COMPUTE_GEOMETRY_INDEX_LEN: usize = super::compute_loop_colors::OPERATIONS
    * COMPUTE_GEOMETRY_OCCURRENCES
    * COMPUTE_GEOMETRY_ORDINALS;

pub(super) fn compute_geometry_key(
    operation: usize,
    occurrence: u32,
    ordinal: u16,
) -> Option<usize> {
    let visit = (occurrence as usize).checked_sub(1)?;
    let cut = usize::from(ordinal);
    if operation >= super::compute_loop_colors::OPERATIONS
        || visit >= COMPUTE_GEOMETRY_OCCURRENCES
        || cut >= COMPUTE_GEOMETRY_ORDINALS
    {
        return None;
    }
    Some((operation * COMPUTE_GEOMETRY_OCCURRENCES + visit) * COMPUTE_GEOMETRY_ORDINALS + cut)
}

pub(super) enum ProjectionPrior<'a> {
    Seed(&'a [GeometryCut]),
    SeedAndBranch {
        seed: &'a [GeometryCut],
        branch: &'a [GeometryCut],
        branch_operations: &'a [usize; 6],
        consumed_branch: &'a mut usize,
    },
    SeedBranchAndAssignment {
        seed: &'a [GeometryCut],
        branch: ProjectionGroup<'a>,
        assignment: ProjectionGroup<'a>,
    },
    SeedAndGroups {
        seed: &'a [GeometryCut],
        groups: [Option<ProjectionGroup<'a>>; 4],
    },
}

pub(super) struct ProjectionGroup<'a> {
    pub(super) rows: &'a [GeometryCut],
    pub(super) operations: &'a [usize],
    pub(super) consumed: &'a mut usize,
}

pub(super) trait GeometryDebit {
    fn debit(&self, units: usize) -> Result<(), ()>;
}

impl GeometryDebit for Attempt<'_> {
    fn debit(&self, units: usize) -> Result<(), ()> {
        self.work(units).map_err(|_| ())
    }
}

impl GeometryDebit for Budget<'_, '_, '_> {
    fn debit(&self, units: usize) -> Result<(), ()> {
        self.work(units).map_err(|_| ())
    }
}

#[derive(Clone, Copy)]
pub(super) struct GeometryCursor {
    vectors: [Option<(VectorKey, VectorState)>; 6],
    current: u64,
    maximum: u64,
    rows: usize,
    ordinals: GeometryOrdinals,
}

impl GeometryCursor {
    pub(super) fn prepare(
        work: impl FnOnce(usize) -> Result<(), ExecutionError>,
    ) -> Result<Self, ExecutionError> {
        work(7 + 2 * GeometryOrdinals::EMPTY.next.len())?;
        Ok(Self {
            vectors: [None; 6],
            current: 0,
            maximum: 0,
            rows: 0,
            ordinals: GeometryOrdinals::EMPTY,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct GeometryOrdinals {
    occurrence: [u32; 64],
    next: [u16; 64],
}

impl GeometryOrdinals {
    const EMPTY: Self = Self {
        occurrence: [0; 64],
        next: [0; 64],
    };
}

impl<'a> GeometryRun<'a> {
    pub(super) fn proposal() -> Self {
        Self::Proposal(GeometryBook::new(), GeometryOrdinals::EMPTY)
    }

    pub(super) fn checked(
        expected: &'a [GeometryCut],
        budget: &'a Budget<'_, '_, '_>,
        cursor: &'a mut GeometryCursor,
    ) -> Self {
        Self::Metered {
            destination: GeometryDestination::Expected(expected),
            budget,
            cursor,
        }
    }

    pub(super) fn ordering_by_source(
        rows: &'a [GeometryCut],
        by_identity: &'a [u16],
        order: &'a mut [usize],
        budget: &'a Budget<'_, '_, '_>,
        cursor: &'a mut GeometryCursor,
    ) -> Self {
        Self::Metered {
            destination: GeometryDestination::OrderBySource {
                rows,
                by_identity,
                order,
            },
            budget,
            cursor,
        }
    }

    pub(super) fn checking_source_order(
        rows: &'a [GeometryCut],
        order: &'a [usize],
        budget: &'a Budget<'_, '_, '_>,
        cursor: &'a mut GeometryCursor,
    ) -> Self {
        Self::Metered {
            destination: GeometryDestination::ExpectedOrder { rows, order },
            budget,
            cursor,
        }
    }

    pub(super) fn constructing(
        rows: &'a mut Vec<GeometryCut>,
        allocate_components: &'a mut dyn FnMut(
            usize,
        )
            -> Result<Vec<ReserveComponent>, ExecutionError>,
        budget: &'a Attempt<'_>,
        cursor: &'a mut GeometryCursor,
    ) -> Self {
        Self::Metered {
            destination: GeometryDestination::Constructed {
                rows,
                allocate_components,
            },
            budget,
            cursor,
        }
    }

    pub(super) fn projecting(
        prior: ProjectionPrior<'a>,
        operations: &'a [usize],
        rows: &'a mut Vec<GeometryCut>,
        allocate_components: &'a mut dyn FnMut(
            usize,
        )
            -> Result<Vec<ReserveComponent>, ExecutionError>,
        budget: &'a Attempt<'_>,
        cursor: &'a mut GeometryCursor,
    ) -> Self {
        Self::Metered {
            destination: GeometryDestination::Projected {
                prior,
                operations,
                rows,
                allocate_components,
            },
            budget,
            cursor,
        }
    }

    pub(super) fn into_proposal(self) -> Result<GeometryBook, ()> {
        match self {
            Self::Proposal(book, _) => Ok(book),
            _ => Err(()),
        }
    }

    pub(super) fn work(&self, units: usize) -> Result<(), ()> {
        match self {
            Self::Proposal(..) => Ok(()),
            Self::Metered { budget, .. } => budget.debit(units),
        }
    }

    fn ordinals(&mut self) -> &mut GeometryOrdinals {
        match self {
            Self::Proposal(_, ordinals) => ordinals,
            Self::Metered { cursor, .. } => &mut cursor.ordinals,
        }
    }

    pub(super) fn begin(&mut self, operation: usize) -> Result<(), ()> {
        self.work(1)?;
        let ordinals = self.ordinals();
        let occurrence = ordinals.occurrence.get_mut(operation).ok_or(())?;
        *occurrence = occurrence.checked_add(1).ok_or(())?;
        *ordinals.next.get_mut(operation).ok_or(())? = 0;
        Ok(())
    }

    pub(super) fn next_cut(
        &mut self,
        operation: usize,
        first_occurrence: bool,
    ) -> Result<(u32, u16), ()> {
        self.work(1)?;
        let ordinals = self.ordinals();
        let occurrence = ordinals.occurrence.get_mut(operation).ok_or(())?;
        if first_occurrence && *occurrence == 0 {
            *occurrence = 1;
        }
        if *occurrence == 0 || first_occurrence && *occurrence != 1 {
            return Err(());
        }
        let next = ordinals.next.get_mut(operation).ok_or(())?;
        let cut = *next;
        *next = next.checked_add(1).ok_or(())?;
        Ok((*occurrence, cut))
    }

    /// Count every visited geometry cut even when only selected owners are retained.
    pub(super) fn row_count(&self) -> usize {
        match self {
            Self::Proposal(book, _) => book.rows().len(),
            Self::Metered { cursor, .. } => cursor.rows,
        }
    }

    pub(super) fn current(&self) -> u64 {
        match self {
            Self::Proposal(book, _) => book.current(),
            Self::Metered { cursor, .. } => cursor.current,
        }
    }

    pub(super) fn maximum_attempted(&self) -> u64 {
        match self {
            Self::Proposal(book, _) => book.maximum_attempted(),
            Self::Metered { cursor, .. } => cursor.maximum,
        }
    }

    pub(super) fn state(&self, key: VectorKey) -> Result<VectorState, ()> {
        match self {
            Self::Proposal(book, _) => Ok(book.state(key)),
            Self::Metered { budget, cursor, .. } => Ok(find_vector(&cursor.vectors, key, *budget)?
                .and_then(|index| cursor.vectors[index])
                .map(|(_, state)| state)
                .unwrap_or(VectorState {
                    length: 0,
                    capacity: 0,
                })),
        }
    }

    pub(super) fn change_length(&mut self, key: VectorKey, length: u32) -> Result<(), ()> {
        match self {
            Self::Proposal(book, _) => book.change_length(key, length),
            Self::Metered { budget, cursor, .. } => {
                let index = find_vector(&cursor.vectors, key, *budget)?.ok_or(())?;
                budget.debit(1)?;
                let (_, state) = cursor.vectors[index].as_mut().ok_or(())?;
                if length > state.capacity {
                    return Err(());
                }
                state.length = length;
                Ok(())
            }
        }
    }

    pub(super) fn drop_vector(&mut self, key: VectorKey) -> Result<(), ()> {
        match self {
            Self::Proposal(book, _) => book.drop_vector(key),
            Self::Metered { budget, cursor, .. } => {
                let index = find_vector(&cursor.vectors, key, *budget)?.ok_or(())?;
                budget.debit(1)?;
                let (_, state) = cursor.vectors[index].take().ok_or(())?;
                cursor.current = cursor
                    .current
                    .checked_sub(
                        u64::from(state.capacity)
                            .checked_mul(unit(key.vector))
                            .ok_or(())?,
                    )
                    .ok_or(())?;
                Ok(())
            }
        }
    }

    pub(super) fn reserve(
        &mut self,
        operation: usize,
        occurrence: u32,
        ordinal: u16,
        requests: &[ReserveRequest],
        publication: Publication,
        limit: u64,
    ) -> Result<bool, ()> {
        self.reserve_inner(
            operation,
            occurrence,
            ordinal,
            requests,
            publication,
            limit,
            true,
        )
    }

    pub(super) fn reserve_staged(
        &mut self,
        operation: usize,
        occurrence: u32,
        ordinal: u16,
        requests: &[ReserveRequest],
        publication: Publication,
        limit: u64,
    ) -> Result<bool, ()> {
        self.reserve_inner(
            operation,
            occurrence,
            ordinal,
            requests,
            publication,
            limit,
            false,
        )
    }

    fn reserve_inner(
        &mut self,
        operation: usize,
        occurrence: u32,
        ordinal: u16,
        requests: &[ReserveRequest],
        publication: Publication,
        limit: u64,
        retain: bool,
    ) -> Result<bool, ()> {
        let (destination, budget, cursor) = match self {
            Self::Metered {
                destination,
                budget,
                cursor,
            } => (destination, *budget, cursor),
            Self::Proposal(book, _) => {
                return book.reserve_inner(
                    operation,
                    occurrence,
                    ordinal,
                    requests,
                    publication,
                    limit,
                    retain,
                )
            }
        };
        budget.debit(1)?;
        if occurrence == 0 || requests.len() > 2 {
            return Err(());
        }
        let mut ordered_index = None;
        let (expected, selected) = match &mut *destination {
            GeometryDestination::Expected(rows) => (Some(rows.get(cursor.rows).ok_or(())?), false),
            GeometryDestination::OrderBySource {
                rows, by_identity, ..
            } => {
                budget.debit(3)?;
                let key = compute_geometry_key(operation, occurrence, ordinal).ok_or(())?;
                let index = usize::from(*by_identity.get(key).ok_or(())?)
                    .checked_sub(1)
                    .ok_or(())?;
                ordered_index = Some(index);
                (Some(rows.get(index).ok_or(())?), false)
            }
            GeometryDestination::ExpectedOrder { rows, order } => {
                budget.debit(2)?;
                let index = *order.get(cursor.rows).ok_or(())?;
                (Some(rows.get(index).ok_or(())?), false)
            }
            GeometryDestination::Constructed { rows, .. } => {
                if rows.len() != cursor.rows || rows.len() == rows.capacity() {
                    return Err(());
                }
                (None, true)
            }
            GeometryDestination::Projected {
                prior,
                operations,
                rows,
                ..
            } => {
                if let Some(row) = prior.row(cursor.rows, operation, budget)? {
                    (Some(row), false)
                } else {
                    let selected = metered_contains(operations, operation, budget)?;
                    if selected && rows.len() == rows.capacity() {
                        return Err(());
                    }
                    (None, selected)
                }
            }
        };
        if let Some(row) = expected {
            if row.components.len() != requests.len()
                || (
                    row.operation,
                    row.occurrence,
                    row.cut_ordinal,
                    row.publication,
                    row.limit,
                    row.current_bytes,
                ) != (
                    operation,
                    occurrence,
                    ordinal,
                    publication,
                    limit,
                    cursor.current,
                )
            {
                return Err(());
            }
        }
        let mut prospective = cursor.current;
        budget.debit(2)?;
        let mut components = [None, None];
        for (index, request) in requests.iter().enumerate() {
            budget.debit(1)?;
            if index != 0 && requests[0].key == request.key {
                return Err(());
            }
            let before = find_vector(&cursor.vectors, request.key, budget)?
                .and_then(|index| cursor.vectors[index])
                .map(|(_, state)| state)
                .unwrap_or(VectorState {
                    length: 0,
                    capacity: 0,
                });
            let (component, added) = reserve_component(*request, before)?;
            if expected.is_some_and(|row| row.components[index] != component) {
                return Err(());
            }
            prospective = prospective.checked_add(added).ok_or(())?;
            components[index] = Some(component);
        }
        budget.debit(3)?;
        let mut live = [0; 3];
        for (index, vector) in [
            GeometryVector::Frames,
            GeometryVector::Tasks,
            GeometryVector::Values,
        ]
        .into_iter()
        .enumerate()
        {
            budget.debit(1)?;
            live[index] = find_vector(
                &cursor.vectors,
                VectorKey {
                    vector,
                    instance: 0,
                },
                budget,
            )?
            .and_then(|index| cursor.vectors[index])
            .map_or(0, |(_, state)| state.length);
        }
        budget.debit(1)?;
        let succeeded = prospective <= limit;
        let retained = succeeded && retain;
        if let Some(row) = expected {
            if (row.prospective_bytes, row.succeeded, row.retained)
                != (prospective, succeeded, retained)
                || [
                    row.live_frames_before,
                    row.live_tasks_before,
                    row.live_values_before,
                ] != live
            {
                return Err(());
            }
        }
        let current_bytes = cursor.current;
        if retained {
            for (request, component) in requests.iter().zip(&components) {
                budget.debit(1)?;
                let existing = find_vector(&cursor.vectors, request.key, budget)?;
                let index = if let Some(index) = existing {
                    index
                } else {
                    let mut next = None;
                    for (index, entry) in cursor.vectors.iter().enumerate() {
                        budget.debit(1)?;
                        if entry.is_none() {
                            next = Some(index);
                            break;
                        }
                    }
                    next.ok_or(())?
                };
                cursor.vectors[index] = Some((request.key, component.as_ref().ok_or(())?.after));
            }
            cursor.current = prospective;
        }
        if selected {
            let (rows, allocate_components) = match destination {
                GeometryDestination::Constructed {
                    rows,
                    allocate_components,
                }
                | GeometryDestination::Projected {
                    rows,
                    allocate_components,
                    ..
                } => (rows, allocate_components),
                _ => return Err(()),
            };
            let mut owned = allocate_components(requests.len()).map_err(|_| ())?;
            for component in components.into_iter().take(requests.len()) {
                budget.debit(1)?;
                owned.push(component.ok_or(())?);
            }
            budget.debit(1)?;
            rows.push(GeometryCut {
                operation,
                occurrence,
                cut_ordinal: ordinal,
                components: owned,
                current_bytes,
                prospective_bytes: prospective,
                live_frames_before: live[0],
                live_tasks_before: live[1],
                live_values_before: live[2],
                limit,
                succeeded,
                retained,
                publication,
            });
        } else if let GeometryDestination::OrderBySource { order, .. } = destination {
            budget.debit(1)?;
            *order.get_mut(cursor.rows).ok_or(())? = ordered_index.ok_or(())?;
        }
        cursor.maximum = cursor.maximum.max(prospective);
        cursor.rows += 1;
        Ok(succeeded)
    }
}

impl<'a> ProjectionPrior<'a> {
    fn row(
        &mut self,
        index: usize,
        owner: usize,
        budget: &dyn GeometryDebit,
    ) -> Result<Option<&'a GeometryCut>, ()> {
        match self {
            Self::Seed(seed) => Ok(seed.get(index)),
            Self::SeedAndBranch {
                seed,
                branch,
                branch_operations,
                consumed_branch,
            } => {
                budget.debit(1)?;
                if let Some(row) = seed.get(index) {
                    return Ok(Some(row));
                }
                if metered_contains(branch_operations.as_slice(), owner, budget)? {
                    budget.debit(1)?;
                    let row = branch.get(**consumed_branch).ok_or(())?;
                    **consumed_branch += 1;
                    return Ok(Some(row));
                }
                Ok(None)
            }
            Self::SeedBranchAndAssignment {
                seed,
                branch,
                assignment,
            } => {
                budget.debit(1)?;
                if let Some(row) = seed.get(index) {
                    return Ok(Some(row));
                }
                if let Some(row) = branch.row(owner, budget)? {
                    return Ok(Some(row));
                }
                assignment.row(owner, budget)
            }
            Self::SeedAndGroups { seed, groups } => {
                budget.debit(1)?;
                if let Some(row) = seed.get(index) {
                    return Ok(Some(row));
                }
                for group in groups.iter_mut() {
                    budget.debit(1)?;
                    let Some(group) = group else { break };
                    if let Some(row) = group.row(owner, budget)? {
                        return Ok(Some(row));
                    }
                }
                Ok(None)
            }
        }
    }
}

impl<'a> ProjectionGroup<'a> {
    fn row(
        &mut self,
        owner: usize,
        budget: &dyn GeometryDebit,
    ) -> Result<Option<&'a GeometryCut>, ()> {
        if !metered_contains(self.operations, owner, budget)? {
            return Ok(None);
        }
        budget.debit(1)?;
        let row = self.rows.get(*self.consumed).ok_or(())?;
        *self.consumed += 1;
        Ok(Some(row))
    }
}

fn metered_contains(
    operations: &[usize],
    owner: usize,
    budget: &dyn GeometryDebit,
) -> Result<bool, ()> {
    for operation in operations {
        budget.debit(1)?;
        if *operation == owner {
            return Ok(true);
        }
    }
    Ok(false)
}

fn find_vector(
    vectors: &[Option<(VectorKey, VectorState)>],
    key: VectorKey,
    budget: &dyn GeometryDebit,
) -> Result<Option<usize>, ()> {
    for (index, entry) in vectors.iter().enumerate() {
        budget.debit(1)?;
        if entry.is_some_and(|(existing, _)| existing == key) {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

fn reserve_component(
    request: ReserveRequest,
    before: VectorState,
) -> Result<(ReserveComponent, u64), ()> {
    let needed = before.length.checked_add(request.additional).ok_or(())?;
    let capacity = before.capacity.max(needed);
    let growth = u64::from(capacity.checked_sub(before.capacity).ok_or(())?);
    let unit_bytes = unit(request.key.vector);
    let after = VectorState {
        length: before.length,
        capacity,
    };
    Ok((
        ReserveComponent {
            vector: request.key.vector,
            instance: request.key.instance,
            before,
            after,
            unit_bytes,
            grows: growth != 0,
        },
        growth.checked_mul(unit_bytes).ok_or(())?,
    ))
}

/// The shared `trap` seed-entry prefix, derived from its original MIR and
/// predecessor queue/capacity rules. This is not an event trace or an
/// authorizing geometry: the record body, both later calls, retained local,
/// terminal and every failed-cut path remain to be independently checked.
pub(super) fn trap_seed_prefix(plan: &super::plan::NativePlanV1<'_>) -> Result<GeometryBook, ()> {
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    let frames = VectorKey {
        vector: GeometryVector::Frames,
        instance: 0,
    };
    let tasks = VectorKey {
        vector: GeometryVector::Tasks,
        instance: 0,
    };
    let root_slots = VectorKey {
        vector: GeometryVector::FrameSlots,
        instance: 1,
    };
    let mut book = GeometryBook::new();
    let mut ordinals = [0_u16; 64];
    fn cut(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        op: usize,
        key: VectorKey,
        kind: Publication,
    ) -> Result<(), ()> {
        let ordinal = ordinals.get_mut(op).ok_or(())?;
        let current = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        if !book.reserve(
            op,
            1,
            current,
            &[ReserveRequest { key, additional: 1 }],
            kind,
            1_264,
        )? {
            return Err(());
        }
        Ok(())
    }
    fn push(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        op: usize,
        tasks: VectorKey,
    ) -> Result<(), ()> {
        let state = book.state(tasks);
        if state.length == state.capacity {
            cut(book, ordinals, op, tasks, Publication::Task)?;
        }
        book.change_length(tasks, state.length.checked_add(1).ok_or(())?)
    }
    fn pop(book: &mut GeometryBook, tasks: VectorKey) -> Result<(), ()> {
        book.change_length(tasks, book.state(tasks).length.checked_sub(1).ok_or(())?)
    }
    cut(
        &mut book,
        &mut ordinals,
        shape.root_entry,
        frames,
        Publication::Frame,
    )?;
    book.change_length(frames, 1)?;
    push(&mut book, &mut ordinals, shape.root_entry, tasks)?;
    pop(&mut book, tasks)?;
    push(&mut book, &mut ordinals, shape.initial_let, tasks)?;
    cut(
        &mut book,
        &mut ordinals,
        shape.initial_let,
        root_slots,
        Publication::FrameSlot,
    )?;
    book.change_length(root_slots, 1)?;
    push(&mut book, &mut ordinals, shape.initial_let, tasks)?;
    push(&mut book, &mut ordinals, shape.initial_let, tasks)?;
    pop(&mut book, tasks)?;
    push(&mut book, &mut ordinals, shape.seed_call, tasks)?;
    pop(&mut book, tasks)?;
    cut(
        &mut book,
        &mut ordinals,
        shape.seed_entry,
        frames,
        Publication::Frame,
    )?;
    book.change_length(frames, 2)?;
    push(&mut book, &mut ordinals, shape.seed_entry, tasks)?;
    pop(&mut book, tasks)?;
    push(&mut book, &mut ordinals, shape.seed_return, tasks)?;
    push(&mut book, &mut ordinals, shape.seed_return, tasks)?;
    pop(&mut book, tasks)?;
    push(&mut book, &mut ordinals, shape.seed_record, tasks)?;
    push(&mut book, &mut ordinals, shape.seed_record, tasks)?;
    push(&mut book, &mut ordinals, shape.seed_record, tasks)?;
    if book.rows().len() != 9 || book.current() != 1_056 || book.maximum_attempted() != 1_056 {
        return Err(());
    }
    Ok(book)
}

/// Extend the source-derived first successful `compute` step prefix through
/// evaluation of its following `next <= 16` condition and selection of one
/// successor. This records only logical vector cuts; it does not select the
/// Bool, infer an actual branch, validate slot generations, or authorize a
/// plan. Later iterations, every earlier failure, and independent replay remain
/// separate obligations.
pub(super) fn compute_first_inner_condition_geometry(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<GeometryBook, ()> {
    use super::plan::PlanRole;
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, LocalId},
        mir::Terminator,
    };
    let shape = super::compute_plan::structure(plan)?;
    super::validate::relationships(plan).map_err(|_| ())?;
    super::validate::edges(plan).map_err(|_| ())?;
    let next = plan.operations.get(shape.next_let).ok_or(())?;
    let function = plan.executable.function(plan.root).map_err(|_| ())?;
    let block = function.block(next.block);
    if next.role != PlanRole::Statement
        || next.statement.checked_add(1) != Some(block.statements().len())
    {
        return Err(());
    }
    let Terminator::Branch { condition, .. } = block.terminator() else {
        return Err(());
    };
    if !matches!(&condition.kind, ExprKind::Binary { op: BinaryOp::LessEqual, left, right }
        if matches!(&left.kind, ExprKind::Local(LocalId(1)))
            && matches!(&right.kind, ExprKind::IntegerLiteral(16)))
    {
        return Err(());
    }
    let mut branches = shape.branches.iter().copied().filter(|&index| {
        plan.operations.get(index).is_some_and(|operation| {
            operation.function == plan.root && operation.block == next.block
        })
    });
    let branch = branches.next().ok_or(())?;
    if branches.next().is_some() {
        return Err(());
    }
    let branch_op = plan.operations.get(branch).ok_or(())?;
    let [binary] = branch_op.children.as_slice() else {
        return Err(());
    };
    let binary_op = plan.operations.get(*binary).ok_or(())?;
    if binary_op.expression.as_ref() != Some(condition) {
        return Err(());
    }
    let [left, right] = binary_op.children.as_slice() else {
        return Err(());
    };

    let mut book = super::compute_plan::first_step_return_geometry(plan)?;
    let tasks = VectorKey {
        vector: GeometryVector::Tasks,
        instance: 0,
    };
    let values = VectorKey {
        vector: GeometryVector::Values,
        instance: 0,
    };
    let frames = VectorKey {
        vector: GeometryVector::Frames,
        instance: 0,
    };
    if book.rows().len() != 26
        || book.state(tasks).length != 1
        || book.state(values).length != 0
        || book.state(frames).length != 1
    {
        return Err(());
    }
    let mut ordinals = [0u16; 64];
    for row in book.rows() {
        if row.occurrence != 1 {
            return Err(());
        }
        let ordinal = ordinals.get_mut(row.operation).ok_or(())?;
        if *ordinal != row.cut_ordinal {
            return Err(());
        }
        *ordinal = ordinal.checked_add(1).ok_or(())?;
    }
    fn cut(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        operation: usize,
        key: VectorKey,
        publication: Publication,
    ) -> Result<(), ()> {
        let ordinal = ordinals.get_mut(operation).ok_or(())?;
        let index = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        if !book.reserve(
            operation,
            1,
            index,
            &[ReserveRequest { key, additional: 1 }],
            publication,
            1_328,
        )? {
            return Err(());
        }
        Ok(())
    }
    fn push(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        operation: usize,
        tasks: VectorKey,
    ) -> Result<(), ()> {
        let old = book.state(tasks);
        if old.length == old.capacity {
            cut(book, ordinals, operation, tasks, Publication::Task)?;
        }
        book.change_length(tasks, old.length.checked_add(1).ok_or(())?)
    }
    fn pop(book: &mut GeometryBook, key: VectorKey) -> Result<(), ()> {
        book.change_length(key, book.state(key).length.checked_sub(1).ok_or(())?)
    }
    fn publish(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        operation: usize,
        values: VectorKey,
    ) -> Result<(), ()> {
        let old = book.state(values).length;
        cut(book, ordinals, operation, values, Publication::Value)?;
        book.change_length(values, old.checked_add(1).ok_or(())?)
    }
    // The queued root Drive reaches the Branch; its Select and condition are
    // pushed in that order. Binary evaluation pushes its action then its two
    // children in reverse so the left child executes first.
    pop(&mut book, tasks)?;
    push(&mut book, &mut ordinals, branch, tasks)?;
    push(&mut book, &mut ordinals, branch, tasks)?;
    pop(&mut book, tasks)?;
    push(&mut book, &mut ordinals, *binary, tasks)?;
    push(&mut book, &mut ordinals, *binary, tasks)?;
    push(&mut book, &mut ordinals, *binary, tasks)?;
    pop(&mut book, tasks)?;
    publish(&mut book, &mut ordinals, *left, values)?;
    pop(&mut book, tasks)?;
    publish(&mut book, &mut ordinals, *right, values)?;
    pop(&mut book, tasks)?;
    pop(&mut book, values)?;
    pop(&mut book, values)?;
    publish(&mut book, &mut ordinals, *binary, values)?;
    pop(&mut book, tasks)?;
    pop(&mut book, values)?;
    push(&mut book, &mut ordinals, branch, tasks)?;
    if book.rows().len() != 29
        || book.current() != 1_264
        || book.maximum_attempted() != 1_328
        || book.state(tasks).length != 1
        || book.state(values).length != 0
    {
        return Err(());
    }
    Ok(book)
}

/// Propose the full nominal `trap` storage sequence and the immediately
/// adjacent failed-limit prefix. The model follows the predecessor's scalar
/// queue/capacity operations; it is not an interpreter and does not authorize
/// a plan. A separate validator must derive every row, including ownership of
/// the temporarily uncounted record payload, before these rows can be used.
pub(super) fn trap_neighbors(
    plan: &super::plan::NativePlanV1<'_>,
    limit: u64,
) -> Result<(GeometryBook, bool), ()> {
    if limit != 1_263 && limit != 1_264 {
        return Err(());
    }
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    let record = plan.operations.get(shape.seed_record).ok_or(())?;
    let [first_field, second_field] = record.children.as_slice() else {
        return Err(());
    };
    let binary = plan.operations.get(shape.step_binary).ok_or(())?;
    let [left, right] = binary.children.as_slice() else {
        return Err(());
    };
    let frames = VectorKey {
        vector: GeometryVector::Frames,
        instance: 0,
    };
    let tasks = VectorKey {
        vector: GeometryVector::Tasks,
        instance: 0,
    };
    let values = VectorKey {
        vector: GeometryVector::Values,
        instance: 0,
    };
    let root_slots = VectorKey {
        vector: GeometryVector::FrameSlots,
        instance: 1,
    };
    let step_slots = VectorKey {
        vector: GeometryVector::FrameSlots,
        instance: 3,
    };
    let public_fields = VectorKey {
        vector: GeometryVector::PublicFields,
        instance: 1,
    };
    let mut book = GeometryBook::new();
    let mut ordinals = [0_u16; 64];
    macro_rules! cut {
        ($op:expr, $req:expr, $pub:expr) => {{
            let op = $op;
            let ordinal = ordinals.get_mut(op).ok_or(())?;
            let current = *ordinal;
            *ordinal = ordinal.checked_add(1).ok_or(())?;
            if !book.reserve(op, 1, current, $req, $pub, limit)? {
                return Ok((book, false));
            }
        }};
    }
    macro_rules! push {
        ($op:expr) => {{
            let state = book.state(tasks);
            if state.length == state.capacity {
                cut!(
                    $op,
                    &[ReserveRequest {
                        key: tasks,
                        additional: 1
                    }],
                    Publication::Task
                );
            }
            book.change_length(tasks, state.length.checked_add(1).ok_or(())?)?;
        }};
    }
    macro_rules! pop {
        ($key:expr) => {{
            let key = $key;
            book.change_length(key, book.state(key).length.checked_sub(1).ok_or(())?)?;
        }};
    }
    macro_rules! scalar {
        ($op:expr) => {{
            let state = book.state(values);
            cut!(
                $op,
                &[ReserveRequest {
                    key: values,
                    additional: 1
                }],
                Publication::Value
            );
            book.change_length(values, state.length.checked_add(1).ok_or(())?)?;
        }};
    }
    cut!(
        shape.root_entry,
        &[ReserveRequest {
            key: frames,
            additional: 1
        }],
        Publication::Frame
    );
    book.change_length(frames, 1)?;
    push!(shape.root_entry);
    pop!(tasks);
    push!(shape.initial_let);
    cut!(
        shape.initial_let,
        &[ReserveRequest {
            key: root_slots,
            additional: 1
        }],
        Publication::FrameSlot
    );
    book.change_length(root_slots, 1)?;
    push!(shape.initial_let);
    push!(shape.initial_let);
    pop!(tasks);
    push!(shape.seed_call);
    pop!(tasks);
    cut!(
        shape.seed_entry,
        &[ReserveRequest {
            key: frames,
            additional: 1
        }],
        Publication::Frame
    );
    book.change_length(frames, 2)?;
    push!(shape.seed_entry);
    pop!(tasks);
    push!(shape.seed_return);
    push!(shape.seed_return);
    pop!(tasks);
    push!(shape.seed_record);
    push!(shape.seed_record);
    push!(shape.seed_record);
    pop!(tasks);
    scalar!(*first_field);
    pop!(tasks);
    scalar!(*second_field);
    pop!(tasks);
    // finish_record reserves the not-yet-published public-field buffer, then
    // drains the two scalar values. Its payload becomes counted only when the
    // completed record is published into the value vector.
    let record_ordinal = ordinals.get_mut(shape.seed_record).ok_or(())?;
    let record_current = *record_ordinal;
    *record_ordinal = record_ordinal.checked_add(1).ok_or(())?;
    if !book.reserve_staged(
        shape.seed_record,
        1,
        record_current,
        &[ReserveRequest {
            key: public_fields,
            additional: 2,
        }],
        Publication::PublicField,
        limit,
    )? {
        return Ok((book, false));
    }
    pop!(values);
    pop!(values);
    cut!(
        shape.seed_record,
        &[
            ReserveRequest {
                key: public_fields,
                additional: 2
            },
            ReserveRequest {
                key: values,
                additional: 1
            }
        ],
        Publication::Value
    );
    book.change_length(public_fields, 2)?;
    book.change_length(values, 1)?;
    // A popped record payload is temporarily outside Machine::storage(); the
    // following publication or slot write charges it again without copying.
    pop!(tasks);
    pop!(values);
    book.drop_vector(public_fields)?;
    cut!(
        shape.seed_return,
        &[
            ReserveRequest {
                key: public_fields,
                additional: 2
            },
            ReserveRequest {
                key: values,
                additional: 1
            }
        ],
        Publication::Value
    );
    book.change_length(public_fields, 2)?;
    book.change_length(values, 1)?;
    book.change_length(frames, 1)?;
    pop!(tasks);
    pop!(values);
    book.drop_vector(public_fields)?;
    cut!(
        shape.initial_let,
        &[ReserveRequest {
            key: public_fields,
            additional: 2
        }],
        Publication::FrameSlot
    );
    book.change_length(public_fields, 2)?;
    pop!(tasks);
    push!(shape.assignment);
    push!(shape.assignment);
    push!(shape.assignment);
    pop!(tasks);
    scalar!(shape.assigned_value);
    pop!(tasks);
    pop!(values);
    cut!(shape.assignment, &[], Publication::LookupOnly);
    pop!(tasks);
    push!(shape.root_return);
    push!(shape.root_return);
    pop!(tasks);
    push!(shape.step_call);
    push!(shape.step_call);
    pop!(tasks);
    scalar!(shape.call_argument);
    pop!(tasks);
    // Frame capacity is already two after seed returned, but the step frame's
    // one parameter slot is new and remains live through the range trap.
    cut!(
        shape.step_entry,
        &[
            ReserveRequest {
                key: frames,
                additional: 1
            },
            ReserveRequest {
                key: step_slots,
                additional: 1
            }
        ],
        Publication::Frame
    );
    book.change_length(frames, 2)?;
    book.change_length(step_slots, 1)?;
    pop!(values);
    push!(shape.step_entry);
    pop!(tasks);
    push!(shape.step_return);
    push!(shape.step_return);
    pop!(tasks);
    push!(shape.step_binary);
    push!(shape.step_binary);
    push!(shape.step_binary);
    pop!(tasks);
    scalar!(*left);
    pop!(tasks);
    scalar!(*right);
    pop!(tasks);
    pop!(values);
    pop!(values);
    if limit != 1_264
        || book.rows().len() != 21
        || book.current() != 1_264
        || book.maximum_attempted() != 1_264
    {
        return Err(());
    }
    Ok((book, true))
}
impl GeometryBook {
    pub(super) fn new() -> Self {
        Self {
            vectors: Vec::new(),
            current: 0,
            maximum: 0,
            rows: Vec::new(),
        }
    }
    /// Produce a prospective cut before publishing any reservation. A failed
    /// cut leaves every vector and the current storage untouched, while still
    /// recording the exact rejected candidate and high-water attempt.
    pub(super) fn reserve(
        &mut self,
        operation: usize,
        occurrence: u32,
        cut_ordinal: u16,
        requests: &[ReserveRequest],
        publication: Publication,
        limit: u64,
    ) -> Result<bool, ()> {
        self.reserve_inner(
            operation,
            occurrence,
            cut_ordinal,
            requests,
            publication,
            limit,
            true,
        )
    }
    /// The temporary public-field vector is not counted by Machine::storage()
    /// until its owning record is published. This records its first allocation
    /// cut without adopting the temporary vector as retained logical storage.
    pub(super) fn reserve_staged(
        &mut self,
        operation: usize,
        occurrence: u32,
        cut_ordinal: u16,
        requests: &[ReserveRequest],
        publication: Publication,
        limit: u64,
    ) -> Result<bool, ()> {
        self.reserve_inner(
            operation,
            occurrence,
            cut_ordinal,
            requests,
            publication,
            limit,
            false,
        )
    }
    fn reserve_inner(
        &mut self,
        operation: usize,
        occurrence: u32,
        cut_ordinal: u16,
        requests: &[ReserveRequest],
        publication: Publication,
        limit: u64,
        retain: bool,
    ) -> Result<bool, ()> {
        if occurrence == 0 || requests.len() > 2 || self.rows.len() >= 16_384 {
            return Err(());
        }
        let mut components = Vec::new();
        components
            .try_reserve_exact(requests.len())
            .map_err(|_| ())?;
        let mut prospective = self.current;
        for req in requests {
            let key = (req.key.vector, req.key.instance);
            if components
                .iter()
                .any(|c: &ReserveComponent| c.vector == key.0 && c.instance == key.1)
            {
                return Err(());
            }
            let before = self
                .vectors
                .iter()
                .find(|(existing, _)| (existing.vector, existing.instance) == key)
                .map(|(_, state)| *state)
                .unwrap_or(VectorState {
                    length: 0,
                    capacity: 0,
                });
            let (component, added) = reserve_component(*req, before)?;
            prospective = prospective.checked_add(added).ok_or(())?;
            components.push(component);
        }
        let live_frames_before = self
            .state(VectorKey {
                vector: GeometryVector::Frames,
                instance: 0,
            })
            .length;
        let live_tasks_before = self
            .state(VectorKey {
                vector: GeometryVector::Tasks,
                instance: 0,
            })
            .length;
        let live_values_before = self
            .state(VectorKey {
                vector: GeometryVector::Values,
                instance: 0,
            })
            .length;
        let succeeded = prospective <= limit;
        // Acquire all physical bookkeeping capacity before publishing either a
        // cut or retained-vector mutation. Logical storage is unchanged by it.
        self.rows.try_reserve_exact(1).map_err(|_| ())?;
        if succeeded && retain {
            let new_vectors = components
                .iter()
                .filter(|component| {
                    !self.vectors.iter().any(|(key, _)| {
                        key.vector == component.vector && key.instance == component.instance
                    })
                })
                .count();
            if self.vectors.len().checked_add(new_vectors).ok_or(())? > 16_384 {
                return Err(());
            }
            self.vectors
                .try_reserve_exact(new_vectors)
                .map_err(|_| ())?;
        }
        self.maximum = self.maximum.max(prospective);
        if succeeded && retain {
            for component in &components {
                if let Some((_, state)) = self.vectors.iter_mut().find(|(key, _)| {
                    key.vector == component.vector && key.instance == component.instance
                }) {
                    *state = component.after;
                } else {
                    self.vectors.push((
                        VectorKey {
                            vector: component.vector,
                            instance: component.instance,
                        },
                        component.after,
                    ));
                }
            }
        }
        self.rows.push(GeometryCut {
            operation,
            occurrence,
            cut_ordinal,
            components,
            current_bytes: self.current,
            prospective_bytes: prospective,
            live_frames_before,
            live_tasks_before,
            live_values_before,
            limit,
            succeeded,
            retained: succeeded && retain,
            publication,
        });
        if succeeded && retain {
            self.current = prospective;
        }
        Ok(succeeded)
    }
    /// Called only after the corresponding publication has succeeded.
    pub(super) fn change_length(&mut self, key: VectorKey, length: u32) -> Result<(), ()> {
        let state = &mut self
            .vectors
            .iter_mut()
            .find(|(existing, _)| *existing == key)
            .ok_or(())?
            .1;
        if length > state.capacity {
            return Err(());
        }
        state.length = length;
        Ok(())
    }
    /// Drop a vector only at the MIR-derived lifetime boundary.
    pub(super) fn drop_vector(&mut self, key: VectorKey) -> Result<(), ()> {
        let index = self
            .vectors
            .iter()
            .position(|(existing, _)| *existing == key)
            .ok_or(())?;
        let state = self.vectors.remove(index).1;
        self.current = self
            .current
            .checked_sub(
                u64::from(state.capacity)
                    .checked_mul(unit(key.vector))
                    .ok_or(())?,
            )
            .ok_or(())?;
        Ok(())
    }
    pub(super) fn rows(&self) -> &[GeometryCut] {
        &self.rows
    }
    pub(super) fn state(&self, key: VectorKey) -> VectorState {
        self.vectors
            .iter()
            .find(|(existing, _)| *existing == key)
            .map(|(_, state)| *state)
            .unwrap_or(VectorState {
                length: 0,
                capacity: 0,
            })
    }
    pub(super) fn current(&self) -> u64 {
        self.current
    }
    pub(super) fn maximum_attempted(&self) -> u64 {
        self.maximum
    }
}

/// Partial independent expansion of the approved `wide_trap` MIR. It proves
/// only the logical vector cuts on the two storage neighbors; it does not
/// establish event ordering, slot lifecycles, native code, or any other root.
/// No validated plan or native-entry authority can be constructed from it.
pub(super) fn wide_neighbors(
    plan: &super::plan::NativePlanV1<'_>,
    limit: u64,
) -> Result<(GeometryBook, bool), ()> {
    if limit != 951 && limit != 952 {
        return Err(());
    }
    wide_prefix(plan, limit)
}

/// Source-bound storage prefix for a positive limit. Each failed reservation
/// is retained as the last row and terminates this proposal immediately; no
/// event or native execution is inferred. Zero is a separate coordinator
/// rejection and is not a live logical-storage run.
pub(super) fn wide_storage_prefix(
    plan: &super::plan::NativePlanV1<'_>,
    limit: u64,
) -> Result<(GeometryBook, bool), ()> {
    if limit == 0 || limit > super::super::ExecutionLimits::MAX.working_storage as u64 {
        return Err(());
    }
    let (book, right_published) = wide_prefix(plan, limit)?;
    validate_wide_storage_prefix(plan, limit, &book, right_published)?;
    Ok((book, right_published))
}

/// One independently reconstructed wide storage-cut candidate. This fixed
/// representation has no heap-owned component and is not an actual event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WideStorageCut {
    pub(super) operation: usize,
    pub(super) ordinal: u16,
    pub(super) vector: GeometryVector,
    pub(super) publication: Publication,
    pub(super) current: u64,
    pub(super) attempted: u64,
    pub(super) before: VectorState,
    pub(super) after_capacity: u32,
    pub(super) live_frames: u32,
    pub(super) live_tasks: u32,
    pub(super) live_values: u32,
    pub(super) succeeded: bool,
}

/// Fixed storage, charged to the same invocation's observation budget before
/// construction. A caller must bind every row to actual carrier chronology
/// and stop earlier on fuel/depth failure; no row is a validated observation.
pub(super) struct WideStoragePrediction<'p, 'a, 'c, 'b> {
    plan: &'p super::plan::NativePlanV1<'a>,
    claim: &'c super::events::ReplayClaim<'b>,
    attempt: super::super::machine::conformance::n1::ReplayCorrelation,
    rows: [WideStorageCut; 10],
    len: usize,
}
impl WideStoragePrediction<'_, '_, '_, '_> {
    pub(super) fn rows_for<'s>(
        &'s self,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        claim: &super::events::ReplayClaim<'_>,
    ) -> Result<&'s [WideStorageCut], super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        // This is an internal replay check: the receiver's trusted claim is
        // authoritative, not the potentially foreign prediction's claim.
        // External invocation association must already have been checked.
        if let Some(error) = claim.failure() {
            return Err(error);
        }
        if !claim.is_bound()
            || claim.attempt_identity() != Some(self.attempt)
            || !std::ptr::eq(self.plan, validated.plan())
            || !std::ptr::eq(self.claim, claim)
        {
            claim.fail(Incomplete::InvalidState);
            return Err(claim.failure().unwrap_or(Incomplete::InvalidState));
        }
        Ok(&self.rows[..self.len])
    }
}

/// Reconstruct the closed wide storage sequence independently of GeometryBook.
/// The original approved MIR and a genuine sealed plan are prerequisites;
/// this component does not construct either and does not seal a native view.
pub(super) fn wide_storage_prediction<'p, 'a, 'c, 'b>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    claim: &'c super::events::ReplayClaim<'b>,
    limit: u64,
) -> Result<WideStoragePrediction<'p, 'a, 'c, 'b>, super::super::machine::conformance::Incomplete> {
    use super::super::machine::conformance::Incomplete;
    use super::plan::PlanRole;
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, FunctionId},
        mir::Terminator,
    };
    fn fail<T>(claim: &super::events::ReplayClaim<'_>) -> Result<T, Incomplete> {
        claim.fail(Incomplete::InvalidState);
        Err(Incomplete::InvalidState)
    }
    if let Some(error) = claim.failure() {
        return Err(error);
    }
    let attempt = match claim.attempt_identity() {
        Some(attempt) if claim.is_bound() => attempt,
        _ => return fail(claim),
    };
    if limit == 0 || limit > super::super::ExecutionLimits::MAX.working_storage as u64 {
        return fail(claim);
    }
    let plan = validated.plan();
    if plan.root != FunctionId(6) || plan.operations.len() != 8 {
        return fail(claim);
    }
    // Seven bounded scans over at most eight operations, plus fixed source,
    // shape, ten-row construction and prefix checks. Charge before the walk.
    let work = plan
        .operations
        .len()
        .checked_mul(7)
        .and_then(|n| n.checked_add(128))
        .ok_or_else(|| {
            claim.fail(Incomplete::Work);
            Incomplete::Work
        })?;
    claim.charge_work(work)?;
    claim.charge_storage(std::mem::size_of::<WideStoragePrediction<'p, 'a, 'c, 'b>>())?;
    if plan.association.as_ref().map(|a| a.schedule) != Some(super::carrier::SCHEDULE) {
        return fail(claim);
    }
    let root = match plan.executable.function(FunctionId(6)) {
        Ok(f) => f,
        Err(_) => return fail(claim),
    };
    let seed = match plan.executable.function(FunctionId(5)) {
        Ok(f) => f,
        Err(_) => return fail(claim),
    };
    if root.blocks().len() != 1 || seed.blocks().len() != 1 {
        return fail(claim);
    }
    let (_, root_block) = match root.blocks().next() {
        Some(b) => b,
        None => return fail(claim),
    };
    let (_, seed_block) = match seed.blocks().next() {
        Some(b) => b,
        None => return fail(claim),
    };
    if !root_block.statements().is_empty() || !seed_block.statements().is_empty() {
        return fail(claim);
    }
    let Terminator::Return { value: binary } = root_block.terminator() else {
        return fail(claim);
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &binary.kind
    else {
        return fail(claim);
    };
    if !matches!(&left.kind, ExprKind::Call { function, arguments } if *function == FunctionId(5) && arguments.is_empty())
        || !matches!(&right.kind, ExprKind::IntegerLiteral(1))
    {
        return fail(claim);
    }
    let Terminator::Return { value: seed_value } = seed_block.terminator() else {
        return fail(claim);
    };
    if !matches!(&seed_value.kind, ExprKind::FormedRangeLiteral(value) if *value == i64::MIN) {
        return fail(claim);
    }
    let find = |function: FunctionId,
                role: PlanRole,
                span: crate::lexer::Span|
     -> Result<usize, Incomplete> {
        let mut matched = None;
        for (index, op) in plan.operations.iter().enumerate() {
            if op.function == function && op.role == role && op.origin == span {
                if matched.replace(index).is_some() {
                    return fail(claim);
                }
            }
        }
        matched.ok_or_else(|| {
            claim.fail(Incomplete::InvalidState);
            Incomplete::InvalidState
        })
    };
    let root_entry = find(
        FunctionId(6),
        PlanRole::Entry,
        plan.executable.program.function(FunctionId(6)).span(),
    )?;
    let seed_entry = find(
        FunctionId(5),
        PlanRole::Entry,
        plan.executable.program.function(FunctionId(5)).span(),
    )?;
    let root_span = match plan.executable.origin(FunctionId(6), root.entry()) {
        Ok(o) => o.span,
        Err(_) => return fail(claim),
    };
    let seed_span = match plan.executable.origin(FunctionId(5), seed.entry()) {
        Ok(o) => o.span,
        Err(_) => return fail(claim),
    };
    let root_return = find(FunctionId(6), PlanRole::Terminator, root_span)?;
    let seed_return = find(FunctionId(5), PlanRole::Terminator, seed_span)?;
    let binary_op = find(FunctionId(6), PlanRole::Expression, binary.span)?;
    let seed_expr = find(FunctionId(5), PlanRole::Expression, seed_value.span)?;
    let rhs = find(FunctionId(6), PlanRole::Expression, right.span)?;
    let row = |operation,
               ordinal,
               vector,
               publication,
               current,
               attempted,
               length,
               before_capacity,
               after_capacity,
               live_frames,
               live_tasks,
               live_values| WideStorageCut {
        operation,
        ordinal,
        vector,
        publication,
        current,
        attempted,
        before: VectorState {
            length,
            capacity: before_capacity,
        },
        after_capacity,
        live_frames,
        live_tasks,
        live_values,
        succeeded: attempted <= limit,
    };
    use GeometryVector::{Frames as F, Tasks as T, Values as V};
    let rows = [
        row(
            root_entry,
            0,
            F,
            Publication::Frame,
            0,
            88,
            0,
            0,
            1,
            0,
            0,
            0,
        ),
        row(
            root_entry,
            1,
            T,
            Publication::Task,
            88,
            224,
            0,
            0,
            1,
            1,
            0,
            0,
        ),
        row(
            root_return,
            0,
            T,
            Publication::Task,
            224,
            360,
            1,
            1,
            2,
            1,
            1,
            0,
        ),
        row(
            binary_op,
            0,
            T,
            Publication::Task,
            360,
            496,
            2,
            2,
            3,
            1,
            2,
            0,
        ),
        row(
            binary_op,
            1,
            T,
            Publication::Task,
            496,
            632,
            3,
            3,
            4,
            1,
            3,
            0,
        ),
        row(
            seed_entry,
            0,
            F,
            Publication::Frame,
            632,
            720,
            1,
            1,
            2,
            1,
            3,
            0,
        ),
        row(
            seed_return,
            0,
            T,
            Publication::Task,
            720,
            856,
            4,
            4,
            5,
            2,
            4,
            0,
        ),
        row(
            seed_expr,
            0,
            V,
            Publication::Value,
            856,
            904,
            0,
            0,
            1,
            2,
            4,
            0,
        ),
        row(
            seed_return,
            1,
            V,
            Publication::Value,
            904,
            904,
            0,
            1,
            1,
            2,
            3,
            0,
        ),
        row(rhs, 0, V, Publication::Value, 904, 952, 1, 1, 2, 1, 2, 1),
    ];
    let len = rows
        .iter()
        .position(|r| !r.succeeded)
        .map_or(rows.len(), |i| i + 1);
    Ok(WideStoragePrediction {
        plan,
        claim,
        attempt,
        rows,
        len,
    })
}

/// Compare an arbitrary positive-limit prefix with the independently checked
/// original-MIR 952 geometry. This establishes the first storage failure and
/// retained vector shapes only; fuel/depth precedence and actual events are
/// still separate replay obligations.
pub(super) fn validate_wide_storage_prefix(
    plan: &super::plan::NativePlanV1<'_>,
    limit: u64,
    book: &GeometryBook,
    right_published: bool,
) -> Result<(), ()> {
    if limit == 0 || limit > super::super::ExecutionLimits::MAX.working_storage as u64 {
        return Err(());
    }
    let (reference, published) = wide_neighbors(plan, 952)?;
    super::validate::wide_neighbors(plan, 952, &reference, published).map_err(|_| ())?;
    if !published || reference.rows().len() != 10 {
        return Err(());
    }
    let failed = reference
        .rows()
        .iter()
        .position(|row| row.prospective_bytes > limit);
    let expected_len = failed.map_or(reference.rows().len(), |index| index + 1);
    if book.rows().len() != expected_len || right_published != failed.is_none() {
        return Err(());
    }
    let mut current = 0_u64;
    let mut maximum = 0_u64;
    let mut capacities = [0_u32; 3];
    for (index, (actual, source)) in book.rows().iter().zip(reference.rows()).enumerate() {
        let success = Some(index) != failed;
        if actual.operation != source.operation
            || actual.occurrence != source.occurrence
            || actual.cut_ordinal != source.cut_ordinal
            || actual.components != source.components
            || actual.current_bytes != source.current_bytes
            || actual.prospective_bytes != source.prospective_bytes
            || actual.live_frames_before != source.live_frames_before
            || actual.live_tasks_before != source.live_tasks_before
            || actual.live_values_before != source.live_values_before
            || actual.limit != limit
            || actual.publication != source.publication
            || actual.succeeded != success
            || actual.retained != success
        {
            return Err(());
        }
        maximum = maximum.max(actual.prospective_bytes);
        if success {
            current = actual.prospective_bytes;
            let component = actual.components.first().ok_or(())?;
            let vector = match component.vector {
                GeometryVector::Frames => 0,
                GeometryVector::Tasks => 1,
                GeometryVector::Values => 2,
                _ => return Err(()),
            };
            capacities[vector] = component.after.capacity;
        }
    }
    if book.current() != current || book.maximum_attempted() != maximum {
        return Err(());
    }
    // A failed reservation has made no later changes. Once the RHS succeeds,
    // the Binary continuation pops its task and both operands; no vector
    // allocation is discarded by those pops.
    let lengths = if failed.is_some() {
        let last = book.rows().last().ok_or(())?;
        [
            last.live_frames_before,
            last.live_tasks_before,
            last.live_values_before,
        ]
    } else {
        [1, 1, 0]
    };
    let keys = [
        GeometryVector::Frames,
        GeometryVector::Tasks,
        GeometryVector::Values,
    ];
    let mut expected_vectors = 0_usize;
    for index in 0..keys.len() {
        if capacities[index] != 0 {
            expected_vectors += 1;
        }
        if book.state(VectorKey {
            vector: keys[index],
            instance: 0,
        }) != (VectorState {
            length: lengths[index],
            capacity: capacities[index],
        }) {
            return Err(());
        }
    }
    if book.vectors.len() != expected_vectors
        || book
            .vectors
            .iter()
            .any(|(key, _)| key.instance != 0 || !keys.contains(&key.vector))
    {
        return Err(());
    }
    Ok(())
}

/// FA4's discriminating storage cut immediately after the nested call-depth
/// gate. This is geometry evidence only: it does not prove the preceding depth
/// event or authorize an observed native run.
pub(super) fn wide_depth_storage_prefix(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<GeometryBook, ()> {
    let (book, right_published) = wide_prefix(plan, 719)?;
    let last = book.rows().last().ok_or(())?;
    let frames = VectorKey {
        vector: GeometryVector::Frames,
        instance: 0,
    };
    if right_published
        || last.limit != 719
        || last.succeeded
        || last.publication != Publication::Frame
        || last.current_bytes != 632
        || last.prospective_bytes != 720
        || book.current() != 632
        || book.state(frames).length != 1
        || book.maximum_attempted() != 720
    {
        return Err(());
    }
    validate_wide_storage_prefix(plan, 719, &book, right_published)?;
    validate_wide_depth_storage_prefix(plan, &book)?;
    Ok(book)
}

/// Independently check the six source-bound geometry cuts of FA4's 719
/// discriminator. This checks necessary storage facts only: actual successful
/// call-depth observation, event ordering and local replay remain separate.
pub(super) fn validate_wide_depth_storage_prefix(
    plan: &super::plan::NativePlanV1<'_>,
    book: &GeometryBook,
) -> Result<(), ()> {
    use super::plan::PlanRole;
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, FunctionId},
        mir::Terminator,
    };
    super::validate::structural(plan).map_err(|_| ())?;
    if plan.root != FunctionId(6) || book.rows().len() != 6 {
        return Err(());
    }
    let root = plan.executable.function(FunctionId(6)).map_err(|_| ())?;
    let seed = plan.executable.function(FunctionId(5)).map_err(|_| ())?;
    let (_, block) = root.blocks().next().ok_or(())?;
    let Terminator::Return { value } = block.terminator() else {
        return Err(());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        ..
    } = &value.kind
    else {
        return Err(());
    };
    if !matches!(&left.kind, ExprKind::Call { function, arguments } if *function == FunctionId(5) && arguments.is_empty())
    {
        return Err(());
    }
    let find = |f: FunctionId, role: PlanRole, span: crate::lexer::Span| -> Result<usize, ()> {
        let mut rows = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function == f && op.role == role && op.origin == span);
        let result = rows.next().ok_or(())?.0;
        if rows.next().is_some() {
            return Err(());
        }
        Ok(result)
    };
    let root_entry = find(
        FunctionId(6),
        PlanRole::Entry,
        plan.executable.program.function(FunctionId(6)).span(),
    )?;
    let seed_entry = find(
        FunctionId(5),
        PlanRole::Entry,
        plan.executable.program.function(FunctionId(5)).span(),
    )?;
    let root_return = find(
        FunctionId(6),
        PlanRole::Terminator,
        plan.executable
            .origin(FunctionId(6), root.entry())
            .map_err(|_| ())?
            .span,
    )?;
    let binary = find(FunctionId(6), PlanRole::Expression, value.span)?;
    if seed.blocks().len() != 1 {
        return Err(());
    }
    let expected = [
        (
            root_entry,
            0,
            Publication::Frame,
            GeometryVector::Frames,
            0,
            88,
            0,
            0,
            0,
            1,
        ),
        (
            root_entry,
            1,
            Publication::Task,
            GeometryVector::Tasks,
            88,
            224,
            1,
            0,
            0,
            1,
        ),
        (
            root_return,
            0,
            Publication::Task,
            GeometryVector::Tasks,
            224,
            360,
            1,
            1,
            1,
            2,
        ),
        (
            binary,
            0,
            Publication::Task,
            GeometryVector::Tasks,
            360,
            496,
            1,
            2,
            2,
            3,
        ),
        (
            binary,
            1,
            Publication::Task,
            GeometryVector::Tasks,
            496,
            632,
            1,
            3,
            3,
            4,
        ),
        (
            seed_entry,
            0,
            Publication::Frame,
            GeometryVector::Frames,
            632,
            720,
            1,
            3,
            1,
            2,
        ),
    ];
    for (
        index,
        (
            row,
            &(
                operation,
                ordinal,
                publication,
                vector,
                current,
                prospective,
                frames,
                tasks,
                old_capacity,
                new_capacity,
            ),
        ),
    ) in book.rows().iter().zip(expected.iter()).enumerate()
    {
        if row.operation != operation
            || row.occurrence != 1
            || row.cut_ordinal != ordinal
            || row.publication != publication
            || row.current_bytes != current
            || row.prospective_bytes != prospective
            || row.live_frames_before != frames
            || row.live_tasks_before != tasks
            || row.live_values_before != 0
            || row.limit != 719
            || row.succeeded != (index < 5)
            || row.retained != (index < 5)
            || row.components.len() != 1
        {
            return Err(());
        }
        let component = &row.components[0];
        let length = if vector == GeometryVector::Frames {
            frames
        } else {
            tasks
        };
        if component.vector != vector
            || component.instance != 0
            || component.unit_bytes != unit(vector)
            || component.before.length != length
            || component.before.capacity != old_capacity
            || component.after.length != length
            || component.after.capacity != new_capacity
            || !component.grows
        {
            return Err(());
        }
    }
    if book.current() != 632 || book.maximum_attempted() != 720 {
        return Err(());
    }
    Ok(())
}

/// A source-derived, nominal wide cut occurrence. It is not a carrier event,
/// an authority to enter generated code, or evidence that this cut ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WideGate {
    pub(super) operation: usize,
    pub(super) kind: super::plan::CutKind,
    pub(super) current: u64,
    pub(super) attempted: u64,
}

/// Propose the closed nominal wide cut chronology. A later local replay
/// must rederive this order independently and compare actual events; an
/// applied configured limit truncates at its first failed cut.
pub(super) fn wide_gate_proposal(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<Vec<WideGate>, ()> {
    use super::plan::CutKind as K;
    let reach = super::plan::wide_reach_proposal(plan).map_err(|_| ())?;
    let ops = reach.map(|row| row.operation as usize);
    let [entry, ret, binary, call, seed_entry, seed_ret, seed_value, rhs] = ops;
    let (book, right_published) = wide_neighbors(plan, 952)?;
    super::validate::wide_neighbors(plan, 952, &book, right_published).map_err(|_| ())?;
    if !right_published || book.rows().len() != 10 {
        return Err(());
    }
    let mut gates = Vec::new();
    gates.try_reserve_exact(24).map_err(|_| ())?;
    fn push(
        gates: &mut Vec<WideGate>,
        operation: usize,
        kind: K,
        current: u64,
        attempted: u64,
    ) -> Result<(), ()> {
        if gates.len() >= 24 || attempted < current {
            return Err(());
        }
        gates.push(WideGate {
            operation,
            kind,
            current,
            attempted,
        });
        Ok(())
    }
    fn storage(
        gates: &mut Vec<WideGate>,
        book: &GeometryBook,
        index: usize,
        operation: usize,
    ) -> Result<(), ()> {
        let row = book.rows().get(index).ok_or(())?;
        if row.operation != operation || !row.succeeded {
            return Err(());
        }
        push(
            gates,
            operation,
            K::LogicalStorage,
            row.current_bytes,
            row.prospective_bytes,
        )
    }
    push(&mut gates, entry, K::Fuel, 0, 1)?;
    push(&mut gates, entry, K::CallDepth, 0, 1)?;
    storage(&mut gates, &book, 0, entry)?;
    storage(&mut gates, &book, 1, entry)?;
    push(&mut gates, ret, K::Fuel, 1, 2)?;
    storage(&mut gates, &book, 2, ret)?;
    push(&mut gates, binary, K::Fuel, 2, 3)?;
    push(&mut gates, binary, K::ExpressionDepth, 0, 1)?;
    storage(&mut gates, &book, 3, binary)?;
    storage(&mut gates, &book, 4, binary)?;
    push(&mut gates, call, K::Fuel, 3, 4)?;
    push(&mut gates, call, K::ExpressionDepth, 1, 2)?;
    push(&mut gates, seed_entry, K::Fuel, 4, 5)?;
    push(&mut gates, seed_entry, K::CallDepth, 1, 2)?;
    storage(&mut gates, &book, 5, seed_entry)?;
    push(&mut gates, seed_ret, K::Fuel, 5, 6)?;
    storage(&mut gates, &book, 6, seed_ret)?;
    push(&mut gates, seed_value, K::Fuel, 6, 7)?;
    push(&mut gates, seed_value, K::ExpressionDepth, 0, 1)?;
    storage(&mut gates, &book, 7, seed_value)?;
    storage(&mut gates, &book, 8, seed_ret)?;
    push(&mut gates, rhs, K::Fuel, 7, 8)?;
    push(&mut gates, rhs, K::ExpressionDepth, 1, 2)?;
    storage(&mut gates, &book, 9, rhs)?;
    if gates.len() != 24 {
        return Err(());
    }
    Ok(gates)
}

/// Compare a proposed wide cut chronology with a separately reconstructed
/// fixed sequence from the retained approved MIR, source-checked storage
/// rows and static operation templates. No observed cut, first-failure
/// prefix, all-limit coverage, budget fit or plan seal follows from success.
/// The bounded source walks and temporary storage remain uncharged to the
/// complete shared validation budget.
pub(super) fn check_wide_gate_order(
    plan: &super::plan::NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    expected_root: crate::hir::FunctionId,
    proposed: &[WideGate],
) -> Result<(), ()> {
    use super::plan::{CutKind as K, PlanRole};
    if expected_root.0 != 6 {
        return Err(());
    }
    super::validate::structural_approval(plan, retained, expected_root).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    super::validate::edges(plan).map_err(|_| ())?;
    super::validate::fuel_charge_bindings(plan).map_err(|_| ())?;
    super::validate::depth_update_sites(plan).map_err(|_| ())?;
    super::validate::wide_template_shapes(plan).map_err(|_| ())?;
    super::validate::wide_template_encoding(plan).map_err(|_| ())?;
    let (book, published) = wide_neighbors(plan, 952)?;
    super::validate::wide_neighbors(plan, 952, &book, published).map_err(|_| ())?;
    if !published {
        return Err(());
    }
    let bindings = wide_cut_bindings(plan, &book)?;
    super::validate::wide_bindings(plan, 952, &book, published, &bindings).map_err(|_| ())?;
    let unique = |function: usize, role: PlanRole| -> Result<usize, ()> {
        let mut operations =
            plan.operations.iter().enumerate().filter(|(_, operation)| {
                operation.function.0 == function && operation.role == role
            });
        let first = operations.next().ok_or(())?.0;
        if operations.next().is_some() {
            return Err(());
        }
        Ok(first)
    };
    let root_entry = unique(6, PlanRole::Entry)?;
    let root_return = unique(6, PlanRole::Terminator)?;
    let seed_entry = unique(5, PlanRole::Entry)?;
    let seed_return = unique(5, PlanRole::Terminator)?;
    let [binary] = plan
        .operations
        .get(root_return)
        .ok_or(())?
        .children
        .as_slice()
    else {
        return Err(());
    };
    let [call, rhs] = plan.operations.get(*binary).ok_or(())?.children.as_slice() else {
        return Err(());
    };
    let [seed_value] = plan
        .operations
        .get(seed_return)
        .ok_or(())?
        .children
        .as_slice()
    else {
        return Err(());
    };
    let cut = |operation, kind, current, attempted| WideGate {
        operation,
        kind,
        current,
        attempted,
    };
    let storage = |index: usize| -> Result<WideGate, ()> {
        let row = book.rows().get(index).ok_or(())?;
        if !row.succeeded {
            return Err(());
        }
        Ok(cut(
            row.operation,
            K::LogicalStorage,
            row.current_bytes,
            row.prospective_bytes,
        ))
    };
    let expected = [
        cut(root_entry, K::Fuel, 0, 1),
        cut(root_entry, K::CallDepth, 0, 1),
        storage(0)?,
        storage(1)?,
        cut(root_return, K::Fuel, 1, 2),
        storage(2)?,
        cut(*binary, K::Fuel, 2, 3),
        cut(*binary, K::ExpressionDepth, 0, 1),
        storage(3)?,
        storage(4)?,
        cut(*call, K::Fuel, 3, 4),
        cut(*call, K::ExpressionDepth, 1, 2),
        cut(seed_entry, K::Fuel, 4, 5),
        cut(seed_entry, K::CallDepth, 1, 2),
        storage(5)?,
        cut(seed_return, K::Fuel, 5, 6),
        storage(6)?,
        cut(*seed_value, K::Fuel, 6, 7),
        cut(*seed_value, K::ExpressionDepth, 0, 1),
        storage(7)?,
        storage(8)?,
        cut(*rhs, K::Fuel, 7, 8),
        cut(*rhs, K::ExpressionDepth, 1, 2),
        storage(9)?,
    ];
    if proposed != expected.as_slice() {
        return Err(());
    }
    Ok(())
}

/// Static prefix proposal at the first failed configured cut, including
/// successful-depth folds as required by FA4. This never validates or
/// manufactures a carrier; a separate local replay must check actual events.
pub(super) struct WideGatePrefix {
    pub(super) gates: Vec<WideGate>,
    pub(super) failed: Option<super::plan::CutKind>,
    pub(super) fuel: u64,
    pub(super) call_depth: u64,
    pub(super) expression_depth: u64,
}
pub(super) fn wide_gate_prefix(
    plan: &super::plan::NativePlanV1<'_>,
    limits: super::super::ExecutionLimits,
) -> Result<WideGatePrefix, ()> {
    use super::plan::CutKind as K;
    limits.validate().map_err(|_| ())?;
    let all = wide_gate_proposal(plan)?;
    let mut prefix = Vec::new();
    prefix.try_reserve_exact(all.len()).map_err(|_| ())?;
    let mut fuel = 0_u64;
    let mut call_depth = 0_u64;
    let mut expression_depth = 0_u64;
    let mut failed = None;
    for gate in all {
        let limit = match gate.kind {
            K::Fuel => limits.steps,
            K::CallDepth => u64::try_from(limits.call_depth).map_err(|_| ())?,
            K::ExpressionDepth => u64::try_from(limits.expression_depth).map_err(|_| ())?,
            K::LogicalStorage => u64::try_from(limits.working_storage).map_err(|_| ())?,
        };
        prefix.push(gate);
        if gate.attempted > limit {
            failed = Some(gate.kind);
            break;
        }
        match gate.kind {
            K::Fuel => fuel = gate.attempted,
            K::CallDepth => call_depth = call_depth.max(gate.attempted),
            K::ExpressionDepth => expression_depth = expression_depth.max(gate.attempted),
            K::LogicalStorage => (),
        }
    }
    Ok(WideGatePrefix {
        gates: prefix,
        failed,
        fuel,
        call_depth,
        expression_depth,
    })
}

/// Check one selected limit tuple's first failed cut against the separately
/// source-checked wide chronology. Successful fuel and depth maxima are
/// folded only before that first failure; the failed gate remains in the
/// prefix. This is neither a universal all-limits proof nor an actual carrier
/// replay, and its repeated bounded validation work is not yet charged.
pub(super) fn check_wide_gate_prefix(
    plan: &super::plan::NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    expected_root: crate::hir::FunctionId,
    limits: super::super::ExecutionLimits,
    proposed: &WideGatePrefix,
) -> Result<(), ()> {
    use super::plan::CutKind as K;
    limits.validate().map_err(|_| ())?;
    let gates = wide_gate_proposal(plan)?;
    check_wide_gate_order(plan, retained, expected_root, &gates)?;
    let mut end = gates.len();
    let mut failed = None;
    let mut fuel = 0_u64;
    let mut call_depth = 0_u64;
    let mut expression_depth = 0_u64;
    for (index, gate) in gates.iter().enumerate() {
        let allowed = match gate.kind {
            K::Fuel => gate.attempted <= limits.steps,
            K::CallDepth => gate.attempted <= u64::try_from(limits.call_depth).map_err(|_| ())?,
            K::ExpressionDepth => {
                gate.attempted <= u64::try_from(limits.expression_depth).map_err(|_| ())?
            }
            K::LogicalStorage => {
                gate.attempted <= u64::try_from(limits.working_storage).map_err(|_| ())?
            }
        };
        if !allowed {
            end = index.checked_add(1).ok_or(())?;
            failed = Some(gate.kind);
            break;
        }
        match gate.kind {
            K::Fuel => fuel = gate.attempted,
            K::CallDepth => call_depth = call_depth.max(gate.attempted),
            K::ExpressionDepth => expression_depth = expression_depth.max(gate.attempted),
            K::LogicalStorage => (),
        }
    }
    if proposed.gates.as_slice() != &gates[..end]
        || proposed.failed != failed
        || proposed.fuel != fuel
        || proposed.call_depth != call_depth
        || proposed.expression_depth != expression_depth
    {
        return Err(());
    }
    Ok(())
}

/// Count only the source-derived nominal wide execution's template records.
/// This is a prediction, not observed evidence or an exact all-limits static
/// maximum: first-failed suffixes and exhaustion must still be considered.
pub(super) fn wide_nominal_event_count_proposal(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<u32, ()> {
    use super::plan::EventCondition;
    super::validate::wide_template_shapes(plan).map_err(|_| ())?;
    let reach = super::plan::wide_reach_proposal(plan).map_err(|_| ())?;
    let [entry, ret, binary, call, seed_entry, seed_ret, seed_value, rhs] =
        reach.map(|row| row.operation as usize);
    let template = |operation: usize| -> Result<&[super::plan::TemplateStep], ()> {
        Ok(&plan
            .operations
            .get(operation)
            .ok_or(())?
            .facts
            .as_ref()
            .ok_or(())?
            .template)
    };
    let (book, published) = wide_neighbors(plan, 952)?;
    super::validate::wide_neighbors(plan, 952, &book, published).map_err(|_| ())?;
    if !published
        || book.rows().len() != 10
        || ![1_usize, 2, 3, 4, 6]
            .iter()
            .all(|&index| book.rows()[index].components[0].grows)
    {
        return Err(());
    }
    let binary_template = template(binary)?;
    if binary_template.len() < 7 {
        return Err(());
    }
    // The Binary traps after its two children. Its seven parent-owned prefix
    // records precede the OnTrap suffix; the success arm never executes.
    let binary_records = binary_template[..7]
        .len()
        .checked_add(
            binary_template[7..]
                .iter()
                .filter(|step| step.condition == EventCondition::OnTrap)
                .count(),
        )
        .ok_or(())?;
    if binary_records != 14 || template(ret)?.len() < 4 {
        return Err(());
    }
    // Both root Entry and root Return remain abandoned ancestors on trap;
    // their OP_COMPLETE/delivery suffixes are not counted. The seed Entry
    // completes only after its Return child has completed.
    let mut count = 4_usize.checked_add(binary_records).ok_or(())?;
    count = count
        .checked_add(template(entry)?.len().checked_sub(1).ok_or(())?)
        .ok_or(())?;
    for operation in [call, seed_entry, seed_ret, seed_value, rhs] {
        count = count.checked_add(template(operation)?.len()).ok_or(())?;
    }
    if count != 59 {
        return Err(());
    }
    u32::try_from(count).map_err(|_| ())
}

/// An operation-local template position in the proposed nominal wide
/// chronology. It is not an event or proof of an actual invocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WideTemplateOccurrence {
    pub(super) operation: usize,
    pub(super) template_index: usize,
}

/// Resolve the nominal source-bound interleaving without emitting records.
/// Both native local validation and FA3 custody still need independent replay
/// of the actual carrier and every failed-limit prefix before a view can seal.
pub(super) fn wide_nominal_template_order(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<Vec<WideTemplateOccurrence>, ()> {
    use super::plan::{EventCondition, EventKind};
    super::validate::wide_template_shapes(plan).map_err(|_| ())?;
    let reach = super::plan::wide_reach_proposal(plan).map_err(|_| ())?;
    let [entry, ret, binary, call, seed_entry, seed_ret, seed_value, rhs] =
        reach.map(|row| row.operation as usize);
    let mut rows = Vec::new();
    rows.try_reserve_exact(59).map_err(|_| ())?;
    let mut append = |operation: usize, start: usize, end: usize| -> Result<(), ()> {
        let steps = &plan
            .operations
            .get(operation)
            .ok_or(())?
            .facts
            .as_ref()
            .ok_or(())?
            .template;
        if start > end || end > steps.len() || rows.len().checked_add(end - start).ok_or(())? > 59 {
            return Err(());
        }
        for template_index in start..end {
            rows.push(WideTemplateOccurrence {
                operation,
                template_index,
            });
        }
        Ok(())
    };
    append(entry, 0, 6)?;
    append(ret, 0, 4)?;
    append(binary, 0, 6)?;
    append(call, 0, 4)?;
    append(seed_entry, 0, 5)?;
    append(seed_ret, 0, 4)?;
    append(seed_value, 0, 7)?;
    append(seed_ret, 4, 10)?;
    append(seed_entry, 5, 6)?;
    append(call, 4, 5)?;
    append(binary, 6, 7)?;
    append(rhs, 0, 7)?;
    let binary_template = &plan.operations[binary].facts.as_ref().ok_or(())?.template;
    for (index, step) in binary_template.iter().enumerate().skip(7) {
        if step.condition == EventCondition::OnTrap {
            append(binary, index, index + 1)?;
        }
    }
    if rows.len() != 59 || wide_nominal_event_count_proposal(plan)? != 59 {
        return Err(());
    }
    let gates = wide_gate_proposal(plan)?;
    let mut cuts = rows.iter().filter_map(|row| {
        let step = plan
            .operations
            .get(row.operation)?
            .facts
            .as_ref()?
            .template
            .get(row.template_index)?;
        (step.kind == EventKind::Cut).then_some((row.operation, step.cut))
    });
    for gate in gates {
        if cuts.next() != Some((gate.operation, Some(gate.kind))) {
            return Err(());
        }
    }
    if cuts.next().is_some() {
        return Err(());
    }
    Ok(rows)
}

/// Non-authorizing event-bound proposal for the fixed wide source. For each
/// nominally reachable cut, conservatively count the entire prefix through
/// that cut plus its independently checked terminal suffix. An unsuccessful
/// fuel cut still emits the selected work's following OP_REACHED. Actual
/// occurrence/custody and all conditions must be separately replayed. This
/// bounds lawful generated records only: it is not a framing or pre-replay
/// rejection threshold for the independently authorized +1 duplicate control.
pub(super) fn wide_event_bound_proposal(plan: &super::plan::NativePlanV1<'_>) -> Result<u32, ()> {
    use super::plan::{CutKind, EventKind};
    super::validate::wide_all_limit_suffixes(plan).map_err(|_| ())?;
    let order = wide_nominal_template_order(plan)?;
    let mut maximum = order.len();
    let mut cuts = 0_usize;
    for (position, occurrence) in order.iter().enumerate() {
        let op = plan.operations.get(occurrence.operation).ok_or(())?;
        let facts = op.facts.as_ref().ok_or(())?;
        let step = facts.template.get(occurrence.template_index).ok_or(())?;
        if step.kind != EventKind::Cut {
            continue;
        }
        cuts = cuts.checked_add(1).ok_or(())?;
        let kind = step.cut.ok_or(())?;
        let mut suffixes = plan.limit_suffixes.iter().filter(|suffix| {
            suffix.operation == occurrence.operation
                && suffix.cut == kind
                && suffix.cut_template_index == occurrence.template_index
        });
        let suffix = suffixes.next().ok_or(())?;
        if suffixes.next().is_some() || suffix.steps.is_empty() {
            return Err(());
        }
        let mut prefix = position.checked_add(1).ok_or(())?;
        if kind == CutKind::Fuel {
            let reached = order.get(prefix).ok_or(())?;
            let reached_step = plan
                .operations
                .get(reached.operation)
                .ok_or(())?
                .facts
                .as_ref()
                .ok_or(())?
                .template
                .get(reached.template_index)
                .ok_or(())?;
            if reached.operation != occurrence.operation
                || reached_step.kind != EventKind::OpReached
            {
                return Err(());
            }
            prefix = prefix.checked_add(1).ok_or(())?;
        }
        maximum = maximum.max(prefix.checked_add(suffix.steps.len()).ok_or(())?);
    }
    if cuts != 24 || maximum > 59 {
        return Err(());
    }
    // The fully charged, depth/storage-admitted source path emits all 59
    // proposed records; this proposal does not claim that it has executed.
    u32::try_from(maximum).map_err(|_| ())
}

/// Candidate maxima for lawful executions of the fixed wide source. The
/// independent duplicated-event fault and the EV2 common control envelope
/// are separate and must not be silently treated as included in this value.
/// This is not a plan seal: the validator must independently prove the exact
/// required maxima scope, all limit/control paths, slot lifetimes,
/// responsibilities and canonical serialization before accepting it.
pub(super) fn wide_maxima_proposal(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<super::plan::StaticMaxima, ()> {
    use super::liveness::SiteRole;
    use super::plan::StaticMaxima;
    super::validate::edges(plan).map_err(|_| ())?;
    if !plan.edges.is_empty() {
        return Err(());
    }
    let (book, published) = wide_neighbors(plan, 952)?;
    super::validate::wide_neighbors(plan, 952, &book, published).map_err(|_| ())?;
    if !published {
        return Err(());
    }
    super::liveness::wide_nominal_slot_intervals(plan)?;
    let mut capacities = [0_u32; 3];
    for row in book.rows() {
        for component in &row.components {
            let i = match component.vector {
                GeometryVector::Frames => 0,
                GeometryVector::Tasks => 1,
                GeometryVector::Values => 2,
                _ => return Err(()),
            };
            capacities[i] = capacities[i].max(component.after.capacity);
        }
    }
    let proof = super::liveness::validate_wide_liveness(plan)?;
    let slots = proof
        .colors()
        .iter()
        .copied()
        .max()
        .ok_or(())?
        .checked_add(1)
        .ok_or(())?;
    // The Call result, right operand and trap operand coexist. They witness
    // simultaneous use of all three colors, rather than merely an unused
    // conservative coloring index.
    let find = |predicate: &dyn Fn(&super::liveness::Site) -> bool| -> Result<u16, ()> {
        let mut sites = proof
            .sites()
            .iter()
            .zip(proof.colors())
            .filter(|(site, _)| predicate(site));
        let color = *sites.next().ok_or(())?.1;
        if sites.next().is_some() {
            return Err(());
        }
        Ok(color)
    };
    let call = find(&|site| site.role == SiteRole::CallResult)?;
    let trap = find(&|site| site.role == SiteRole::TrapOperand)?;
    let right = find(&|site| {
        site.role == SiteRole::Expression
            && plan
                .operations
                .get(site.key.operation as usize)
                .and_then(|op| op.expression.as_ref())
                .is_some_and(|expr| matches!(&expr.kind, crate::hir::ExprKind::IntegerLiteral(1)))
    })?;
    if call == trap || call == right || trap == right || slots != 3 {
        return Err(());
    }
    let prefix = wide_gate_prefix(plan, super::super::ExecutionLimits::default())?;
    if prefix.failed.is_some()
        || prefix.fuel != 8
        || prefix.call_depth != 2
        || prefix.expression_depth != 2
    {
        return Err(());
    }
    let events = wide_event_bound_proposal(plan)?;
    if capacities != [2, 5, 2] || events != 59 {
        return Err(());
    }
    Ok(StaticMaxima {
        frames: capacities[0],
        tasks: capacities[1],
        values: capacities[2],
        slots: u32::from(slots),
        events,
        call_depth: u32::try_from(prefix.call_depth).map_err(|_| ())?,
        expression_depth: u32::try_from(prefix.expression_depth).map_err(|_| ())?,
        loop_iterations: 0,
    })
}

/// Fold only capacities committed in a wide neighbor whose complete ten-row
/// proposal has first been compared with the independent original-MIR row
/// guard. A failed reserve's attempted capacity is not a retained capacity.
/// This bounded scan does not prove any event, slot, or all-limits maximum.
fn checked_wide_retained_capacities(
    plan: &super::plan::NativePlanV1<'_>,
    limit: u64,
    book: &GeometryBook,
    published: bool,
) -> Result<[u32; 3], ()> {
    super::validate::wide_neighbors(plan, limit, book, published).map_err(|_| ())?;
    fold_wide_retained_capacities(book)
}

// The caller must first authenticate the entire prefix. The scan is bounded
// by the ten original wide storage cuts and never adopts a failed reservation.
fn fold_wide_retained_capacities(book: &GeometryBook) -> Result<[u32; 3], ()> {
    let mut maxima = [0_u32; 3];
    if book.rows().is_empty() || book.rows().len() > 10 {
        return Err(());
    }
    for cut in book.rows() {
        if cut.retained != cut.succeeded || cut.components.len() != 1 {
            return Err(());
        }
        if !cut.retained {
            continue;
        }
        let part = &cut.components[0];
        let index = match part.vector {
            GeometryVector::Frames => 0,
            GeometryVector::Tasks => 1,
            GeometryVector::Values => 2,
            _ => return Err(()),
        };
        maxima[index] = maxima[index].max(part.after.capacity);
    }
    Ok(maxima)
}

/// Check a selected positive storage-limit prefix against the independently
/// source-checked complete 952 ledger before folding retained capacities.
/// This is a storage-only necessary check, not fuel/depth precedence evidence.
fn checked_wide_limit_capacities(
    plan: &super::plan::NativePlanV1<'_>,
    limit: u64,
    book: &GeometryBook,
    published: bool,
) -> Result<[u32; 3], ()> {
    validate_wide_storage_prefix(plan, limit, book, published)?;
    fold_wide_retained_capacities(book)
}

/// Necessary nominal wide-capacity cross-check, rooted in the caller's
/// retained original approval. Both neighbor books are checked row-for-row
/// against the separately reconstructed source ledger before this scan.
/// Only the three retained vector capacities are compared: the independent
/// all-limit, held-slot, event, depth, and actual replay proofs remain open.
/// Allocation and validation/scan work have not been charged to the complete
/// shared validation budget; success does not construct or imply a plan seal.
pub(super) fn check_wide_nominal_capacity_maxima(
    plan: &super::plan::NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    expected_root: crate::hir::FunctionId,
) -> Result<(), ()> {
    if expected_root.0 != 6 {
        return Err(());
    }
    super::validate::structural_approval(plan, retained, expected_root).map_err(|_| ())?;
    let (lower_book, lower_published) = wide_neighbors(plan, 951)?;
    let (upper_book, upper_published) = wide_neighbors(plan, 952)?;
    let lower = checked_wide_retained_capacities(plan, 951, &lower_book, lower_published)?;
    let upper = checked_wide_retained_capacities(plan, 952, &upper_book, upper_published)?;
    if lower_published
        || !upper_published
        || lower[0] != upper[0]
        || lower[1] != upper[1]
        || lower[2] >= upper[2]
    {
        return Err(());
    }
    let proposed = plan.maxima.ok_or(())?;
    if (proposed.frames, proposed.tasks, proposed.values) != (upper[0], upper[1], upper[2]) {
        return Err(());
    }
    Ok(())
}

/// Compare every field and component of the candidate's ordered 952 table
/// with a regenerated book only after the independent original-MIR row guard
/// has validated that book. This checks the nominal stored table, not all
/// configured limits, actual carrier observations, or source-to-product
/// custody. Validation work and allocation remain outside a complete shared
/// budget, so success cannot construct or imply a plan seal.
pub(super) fn check_wide_nominal_candidate_geometry(
    plan: &super::plan::NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    expected_root: crate::hir::FunctionId,
) -> Result<(), ()> {
    if expected_root.0 != 6 {
        return Err(());
    }
    super::validate::structural_approval(plan, retained, expected_root).map_err(|_| ())?;
    let (book, published) = wide_neighbors(plan, 952)?;
    super::validate::wide_neighbors(plan, 952, &book, published).map_err(|_| ())?;
    if !published || plan.geometry.as_slice() != book.rows() {
        return Err(());
    }
    Ok(())
}

/// Check one caller-selected positive storage limit against the retained
/// original approval and source-validated wide storage prefix. Every retained
/// capacity must fit the independently checked nominal capacity candidate;
/// a failed cut contributes only its attempted high-water, not a capacity.
/// This does not establish combined fuel/depth precedence, all-path coverage,
/// the candidate geometry table, a slot/event maximum, or a plan seal. The
/// repeated source walks, allocations and bounded folds are not yet charged to
/// the complete shared validation budget.
pub(super) fn check_wide_storage_limit_capacities(
    plan: &super::plan::NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    expected_root: crate::hir::FunctionId,
    limit: u64,
) -> Result<(), ()> {
    check_wide_nominal_capacity_maxima(plan, retained, expected_root)?;
    let (book, published) = wide_storage_prefix(plan, limit)?;
    let actual = checked_wide_limit_capacities(plan, limit, &book, published)?;
    let proposed = plan.maxima.ok_or(())?;
    let bound = [proposed.frames, proposed.tasks, proposed.values];
    if actual
        .iter()
        .zip(bound)
        .any(|(value, maximum)| *value > maximum)
    {
        return Err(());
    }
    Ok(())
}

fn wide_prefix(
    plan: &super::plan::NativePlanV1<'_>,
    limit: u64,
) -> Result<(GeometryBook, bool), ()> {
    use super::plan::PlanRole;
    use crate::{ast::BinaryOp, hir::ExprKind, mir::Terminator};
    super::validate::structural(plan).map_err(|_| ())?;
    if plan.root.0 != 6 || limit == 0 {
        return Err(());
    }
    let original = plan.fixture.executable();
    let root = original
        .function(crate::hir::FunctionId(6))
        .map_err(|_| ())?;
    let seed = original
        .function(crate::hir::FunctionId(5))
        .map_err(|_| ())?;
    let (_, root_block) = root.blocks().next().ok_or(())?;
    let (_, seed_block) = seed.blocks().next().ok_or(())?;
    let Terminator::Return { value: binary } = root_block.terminator() else {
        return Err(());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &binary.kind
    else {
        return Err(());
    };
    let ExprKind::Call {
        function,
        arguments,
    } = &left.kind
    else {
        return Err(());
    };
    if function.0 != 5
        || !arguments.is_empty()
        || !matches!(&right.kind, ExprKind::IntegerLiteral(1))
    {
        return Err(());
    }
    let Terminator::Return { value: seed_value } = seed_block.terminator() else {
        return Err(());
    };
    if !matches!(&seed_value.kind, ExprKind::FormedRangeLiteral(v) if *v == i64::MIN) {
        return Err(());
    }

    let find = |function: usize, role: PlanRole, span: crate::lexer::Span| -> Result<usize, ()> {
        let mut matches =
            plan.operations.iter().enumerate().filter(|(_, op)| {
                op.function.0 == function && op.role == role && op.origin == span
            });
        let first = matches.next().ok_or(())?.0;
        if matches.next().is_some() {
            return Err(());
        }
        Ok(first)
    };
    let entry_root = find(
        6,
        PlanRole::Entry,
        original.program.function(crate::hir::FunctionId(6)).span(),
    )?;
    let entry_seed = find(
        5,
        PlanRole::Entry,
        original.program.function(crate::hir::FunctionId(5)).span(),
    )?;
    let root_return = find(
        6,
        PlanRole::Terminator,
        original
            .origin(crate::hir::FunctionId(6), root.entry())
            .map_err(|_| ())?
            .span,
    )?;
    let seed_return = find(
        5,
        PlanRole::Terminator,
        original
            .origin(crate::hir::FunctionId(5), seed.entry())
            .map_err(|_| ())?
            .span,
    )?;
    let binary_op = find(6, PlanRole::Expression, binary.span)?;
    let call_op = find(6, PlanRole::Expression, left.span)?;
    let right_op = find(6, PlanRole::Expression, right.span)?;
    let seed_expr = find(5, PlanRole::Expression, seed_value.span)?;

    let frames = VectorKey {
        vector: GeometryVector::Frames,
        instance: 0,
    };
    let tasks = VectorKey {
        vector: GeometryVector::Tasks,
        instance: 0,
    };
    let values = VectorKey {
        vector: GeometryVector::Values,
        instance: 0,
    };
    let mut book = GeometryBook::new();
    let mut ordinals = [0_u16; 64];
    fn cut(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        op: usize,
        key: VectorKey,
        publication: Publication,
        limit: u64,
    ) -> Result<bool, ()> {
        let ordinal = ordinals.get_mut(op).ok_or(())?;
        let current = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        book.reserve(
            op,
            1,
            current,
            &[ReserveRequest { key, additional: 1 }],
            publication,
            limit,
        )
    }
    fn push(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        op: usize,
        key: VectorKey,
        limit: u64,
    ) -> Result<bool, ()> {
        let state = book.state(key);
        if state.length == state.capacity
            && !cut(book, ordinals, op, key, Publication::Task, limit)?
        {
            return Ok(false);
        }
        book.change_length(key, state.length.checked_add(1).ok_or(())?)?;
        Ok(true)
    }
    fn pop(book: &mut GeometryBook, key: VectorKey) -> Result<(), ()> {
        let length = book.state(key).length.checked_sub(1).ok_or(())?;
        book.change_length(key, length)
    }
    fn value(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        op: usize,
        key: VectorKey,
        limit: u64,
    ) -> Result<bool, ()> {
        let state = book.state(key);
        if !cut(book, ordinals, op, key, Publication::Value, limit)? {
            return Ok(false);
        }
        book.change_length(key, state.length.checked_add(1).ok_or(())?)?;
        Ok(true)
    }
    // Explicitly mirror only the original operations' documented queue shapes.
    if !cut(
        &mut book,
        &mut ordinals,
        entry_root,
        frames,
        Publication::Frame,
        limit,
    )? {
        return Ok((book, false));
    }
    book.change_length(frames, 1)?;
    if !push(&mut book, &mut ordinals, entry_root, tasks, limit)? {
        return Ok((book, false));
    }
    pop(&mut book, tasks)?;
    if !push(&mut book, &mut ordinals, root_return, tasks, limit)?
        || !push(&mut book, &mut ordinals, root_return, tasks, limit)?
    {
        return Ok((book, false));
    }
    pop(&mut book, tasks)?;
    for _ in 0..3 {
        if !push(&mut book, &mut ordinals, binary_op, tasks, limit)? {
            return Ok((book, false));
        }
    }
    pop(&mut book, tasks)?;
    if !push(&mut book, &mut ordinals, call_op, tasks, limit)? {
        return Ok((book, false));
    }
    pop(&mut book, tasks)?;
    if !cut(
        &mut book,
        &mut ordinals,
        entry_seed,
        frames,
        Publication::Frame,
        limit,
    )? {
        return Ok((book, false));
    }
    book.change_length(frames, 2)?;
    if !push(&mut book, &mut ordinals, entry_seed, tasks, limit)? {
        return Ok((book, false));
    }
    pop(&mut book, tasks)?;
    if !push(&mut book, &mut ordinals, seed_return, tasks, limit)?
        || !push(&mut book, &mut ordinals, seed_return, tasks, limit)?
    {
        return Ok((book, false));
    }
    pop(&mut book, tasks)?;
    if !value(&mut book, &mut ordinals, seed_expr, values, limit)? {
        return Ok((book, false));
    }
    pop(&mut book, tasks)?;
    pop(&mut book, values)?;
    if !value(&mut book, &mut ordinals, seed_return, values, limit)? {
        return Ok((book, false));
    }
    pop(&mut book, frames)?;
    pop(&mut book, tasks)?;
    let published_right = value(&mut book, &mut ordinals, right_op, values, limit)?;
    if published_right {
        pop(&mut book, tasks)?;
        pop(&mut book, values)?;
        pop(&mut book, values)?;
        // Signed widening yields MIN-1, outside the exact admitted Wide range;
        // the trapping Binary performs no successful result-publication cut.
        if i128::from(i64::MIN) - 1 >= i128::from(i64::MIN) {
            return Err(());
        }
    }
    Ok((book, published_right))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ShortOutcome {
    ReturnedFalse,
    FuelLimit { operation: usize },
    ExpressionDepthLimit { operation: usize },
    StorageLimit { operation: usize },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShortLimits {
    pub(super) fuel: u64,
    pub(super) call_depth: u32,
    pub(super) expression_depth: u32,
    pub(super) storage: u64,
}

/// Source-derived FA4 maxima for this proposed `short` path. They are folded
/// only at successful depth gates, not inferred from retained work or a peer.
/// This partial expectation is not a validated view or evidence of execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShortDepthMaxima {
    pub(super) call: u32,
    pub(super) expression: u32,
}

/// Independently follow the original `short` root through applicable cuts.
/// This remains partial evidence: its caller must derive the event and slot
/// state, terminal origin and all ancestry independently before sealing.
pub(super) fn short_trace(
    plan: &super::plan::NativePlanV1<'_>,
    limits: ShortLimits,
) -> Result<(GeometryBook, ShortOutcome, u64), ()> {
    let (book, outcome, fuel, _) = short_trace_with_depth(plan, limits)?;
    Ok((book, outcome, fuel))
}

/// As above, additionally retaining the FA4 successful-depth folds. Configured
/// failure at a depth gate leaves that maximum unchanged; a subsequent storage
/// failure retains the update already made at the successful gate.
pub(super) fn short_trace_with_depth(
    plan: &super::plan::NativePlanV1<'_>,
    limits: ShortLimits,
) -> Result<(GeometryBook, ShortOutcome, u64, ShortDepthMaxima), ()> {
    use super::plan::PlanRole;
    use crate::{ast::BinaryOp, hir::ExprKind, mir::Terminator};
    super::validate::structural(plan).map_err(|_| ())?;
    let max = super::super::ExecutionLimits::MAX;
    if plan.root.0 != 4
        || limits.fuel == 0
        || limits.call_depth == 0
        || limits.expression_depth == 0
        || limits.storage == 0
        || limits.fuel > max.steps
        || limits.call_depth as usize > max.call_depth
        || limits.expression_depth as usize > max.expression_depth
        || limits.storage > max.working_storage as u64
    {
        return Err(());
    }
    let limit = limits.storage;
    let original = plan.fixture.executable();
    let root = original
        .function(crate::hir::FunctionId(4))
        .map_err(|_| ())?;
    let (_, block) = root.blocks().next().ok_or(())?;
    let Terminator::Return { value: binary } = block.terminator() else {
        return Err(());
    };
    let ExprKind::Binary {
        op: BinaryOp::And,
        left,
        ..
    } = &binary.kind
    else {
        return Err(());
    };
    if !matches!(&left.kind, ExprKind::BoolLiteral(false)) {
        return Err(());
    }
    let find = |role: PlanRole, span: crate::lexer::Span| -> Result<usize, ()> {
        let mut matches = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function.0 == 4 && op.role == role && op.origin == span);
        let first = matches.next().ok_or(())?.0;
        if matches.next().is_some() {
            return Err(());
        }
        Ok(first)
    };
    let entry = find(
        PlanRole::Entry,
        original.program.function(crate::hir::FunctionId(4)).span(),
    )?;
    let ret = find(
        PlanRole::Terminator,
        original
            .origin(crate::hir::FunctionId(4), root.entry())
            .map_err(|_| ())?
            .span,
    )?;
    let and = find(PlanRole::Expression, binary.span)?;
    let lhs = find(PlanRole::Expression, left.span)?;
    let frames = VectorKey {
        vector: GeometryVector::Frames,
        instance: 0,
    };
    let tasks = VectorKey {
        vector: GeometryVector::Tasks,
        instance: 0,
    };
    let values = VectorKey {
        vector: GeometryVector::Values,
        instance: 0,
    };
    let mut book = GeometryBook::new();
    let mut ordinals = [0_u16; 64];
    fn storage_stop(
        book: GeometryBook,
        fuel: u64,
        depth: ShortDepthMaxima,
    ) -> Result<(GeometryBook, ShortOutcome, u64, ShortDepthMaxima), ()> {
        let cut = book.rows().last().ok_or(())?;
        if cut.succeeded {
            return Err(());
        }
        let operation = cut.operation;
        Ok((book, ShortOutcome::StorageLimit { operation }, fuel, depth))
    }
    fn cut(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        op: usize,
        key: VectorKey,
        publication: Publication,
        limit: u64,
    ) -> Result<bool, ()> {
        let ordinal = ordinals.get_mut(op).ok_or(())?;
        let current = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        book.reserve(
            op,
            1,
            current,
            &[ReserveRequest { key, additional: 1 }],
            publication,
            limit,
        )
    }
    fn push(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        op: usize,
        key: VectorKey,
        limit: u64,
    ) -> Result<bool, ()> {
        let state = book.state(key);
        if state.length == state.capacity
            && !cut(book, ordinals, op, key, Publication::Task, limit)?
        {
            return Ok(false);
        }
        book.change_length(key, state.length.checked_add(1).ok_or(())?)?;
        Ok(true)
    }
    fn pop(book: &mut GeometryBook, key: VectorKey) -> Result<(), ()> {
        let length = book.state(key).length.checked_sub(1).ok_or(())?;
        book.change_length(key, length)
    }
    fn value(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        op: usize,
        key: VectorKey,
        limit: u64,
    ) -> Result<bool, ()> {
        let state = book.state(key);
        if !cut(book, ordinals, op, key, Publication::Value, limit)? {
            return Ok(false);
        }
        book.change_length(key, state.length.checked_add(1).ok_or(())?)?;
        Ok(true)
    }
    let mut fuel = 1;
    // A valid input admits the root's 0 -> 1 CALL_DEPTH gate before any
    // frame/task storage cut. Later storage failure cannot undo this success.
    let mut depth = ShortDepthMaxima {
        call: 1,
        expression: 0,
    };
    if !cut(
        &mut book,
        &mut ordinals,
        entry,
        frames,
        Publication::Frame,
        limit,
    )? {
        return storage_stop(book, fuel, depth);
    }
    book.change_length(frames, 1)?;
    if !push(&mut book, &mut ordinals, entry, tasks, limit)? {
        return storage_stop(book, fuel, depth);
    }
    pop(&mut book, tasks)?;
    if fuel == limits.fuel {
        return Ok((
            book,
            ShortOutcome::FuelLimit { operation: ret },
            fuel,
            depth,
        ));
    }
    fuel += 1;
    if !push(&mut book, &mut ordinals, ret, tasks, limit)?
        || !push(&mut book, &mut ordinals, ret, tasks, limit)?
    {
        return storage_stop(book, fuel, depth);
    }
    pop(&mut book, tasks)?;
    if fuel == limits.fuel {
        return Ok((
            book,
            ShortOutcome::FuelLimit { operation: and },
            fuel,
            depth,
        ));
    }
    fuel += 1;
    // The root expression's 0 -> 1 EXPRESSION_DEPTH gate succeeds for
    // every valid limit, before it queues its child work.
    depth.expression = depth.expression.max(1);
    if !push(&mut book, &mut ordinals, and, tasks, limit)?
        || !push(&mut book, &mut ordinals, and, tasks, limit)?
    {
        return storage_stop(book, fuel, depth);
    }
    pop(&mut book, tasks)?;
    if fuel == limits.fuel {
        return Ok((
            book,
            ShortOutcome::FuelLimit { operation: lhs },
            fuel,
            depth,
        ));
    }
    fuel += 1;
    if limits.expression_depth < 2 {
        return Ok((
            book,
            ShortOutcome::ExpressionDepthLimit { operation: lhs },
            fuel,
            depth,
        ));
    }
    depth.expression = depth.expression.max(2);
    if !value(&mut book, &mut ordinals, lhs, values, limit)? {
        return storage_stop(book, fuel, depth);
    }
    pop(&mut book, tasks)?;
    pop(&mut book, values)?;
    if !value(&mut book, &mut ordinals, and, values, limit)? {
        return storage_stop(book, fuel, depth);
    }
    pop(&mut book, tasks)?;
    pop(&mut book, values)?;
    if !value(&mut book, &mut ordinals, ret, values, limit)? {
        return storage_stop(book, fuel, depth);
    }
    pop(&mut book, frames)?;
    Ok((book, ShortOutcome::ReturnedFalse, fuel, depth))
}
pub(super) fn short_neighbors(
    plan: &super::plan::NativePlanV1<'_>,
    limit: u64,
) -> Result<(GeometryBook, bool), ()> {
    let (book, outcome, _) = short_trace(
        plan,
        ShortLimits {
            fuel: 4,
            call_depth: 2,
            expression_depth: 2,
            storage: limit,
        },
    )?;
    Ok((book, outcome == ShortOutcome::ReturnedFalse))
}

/// Non-authorizing bounded geometry observations for the required `short`
/// semantic neighbors. Each case retains its own ordered physical cut rows;
/// a failed cut ends that row's list. These are proposed predictions derived
/// from original MIR, not interpreter execution or an independent proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ShortCase {
    Nominal,
    Fuel3,
    ExpressionDepth1,
    Storage543,
    CallDepth1,
}
pub(super) struct ShortScenario {
    pub(super) case: ShortCase,
    pub(super) limits: ShortLimits,
    pub(super) outcome: ShortOutcome,
    pub(super) fuel_used: u64,
    pub(super) retained_storage: u64,
    pub(super) attempted_high_water: u64,
    pub(super) cuts: Vec<GeometryCut>,
}
pub(super) fn short_scenarios(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<Vec<ShortScenario>, ()> {
    let nominal = ShortLimits {
        fuel: 4,
        call_depth: 2,
        expression_depth: 2,
        storage: 544,
    };
    let inputs = [
        (ShortCase::Nominal, nominal),
        (ShortCase::Fuel3, ShortLimits { fuel: 3, ..nominal }),
        (
            ShortCase::ExpressionDepth1,
            ShortLimits {
                expression_depth: 1,
                ..nominal
            },
        ),
        (
            ShortCase::Storage543,
            ShortLimits {
                storage: 543,
                ..nominal
            },
        ),
        (
            ShortCase::CallDepth1,
            ShortLimits {
                call_depth: 1,
                ..nominal
            },
        ),
    ];
    let mut result = Vec::new();
    result.try_reserve_exact(inputs.len()).map_err(|_| ())?;
    for (case, limits) in inputs {
        let (book, outcome, fuel_used) = short_trace(plan, limits)?;
        match (case, outcome) {
            (ShortCase::Nominal | ShortCase::CallDepth1, ShortOutcome::ReturnedFalse)
                if fuel_used == 4 =>
            {
                ()
            }
            (ShortCase::Fuel3, ShortOutcome::FuelLimit { .. }) if fuel_used == 3 => (),
            (ShortCase::ExpressionDepth1, ShortOutcome::ExpressionDepthLimit { .. })
                if fuel_used == 4 =>
            {
                ()
            }
            (ShortCase::Storage543, ShortOutcome::StorageLimit { .. }) if fuel_used == 4 => (),
            _ => return Err(()),
        }
        if book.rows.iter().any(|row| !row.succeeded) != (case == ShortCase::Storage543)
            || book
                .rows
                .iter()
                .position(|row| !row.succeeded)
                .is_some_and(|i| i + 1 != book.rows.len())
        {
            return Err(());
        }
        if matches!(case, ShortCase::Nominal | ShortCase::CallDepth1)
            && (book.rows.len() != 7 || book.maximum != 544)
        {
            return Err(());
        }
        if case == ShortCase::Storage543 && (book.current != 496 || book.maximum != 544) {
            return Err(());
        }
        result.push(ShortScenario {
            case,
            limits,
            outcome,
            fuel_used,
            retained_storage: book.current,
            attempted_high_water: book.maximum,
            cuts: book.rows,
        });
    }
    Ok(result)
}

/// Proposed geometry for the specifically authorized faulty short-circuit
/// control. It deliberately schedules the otherwise skipped RHS; the local
/// work guard must reject that behavior even if all retained cuts are honest.
/// This is a bounded independent prediction, not an interpreter run or a
/// valid alternative execution of `short`.
pub(super) fn short_forced_rhs(plan: &super::plan::NativePlanV1<'_>) -> Result<GeometryBook, ()> {
    use super::plan::PlanRole;
    use crate::{ast::BinaryOp, hir::ExprKind, mir::Terminator};
    super::validate::structural(plan).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    if plan.root.0 != 4 {
        return Err(());
    }
    let entry = super::plan::root_relationship(plan)
        .map_err(|_| ())?
        .operation as usize;
    let find = |function: usize, role: PlanRole| -> Result<usize, ()> {
        let mut matches = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function.0 == function && op.role == role);
        let first = matches.next().map(|(index, _)| index).ok_or(())?;
        if matches.next().is_some() {
            return Err(());
        }
        Ok(first)
    };
    let ret = find(4, PlanRole::Terminator)?;
    let and = *plan.operations[ret].children.first().ok_or(())?;
    let and_op = plan.operations.get(and).ok_or(())?;
    if !matches!(
        and_op.expression.as_ref().map(|e| &e.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::And,
            ..
        })
    ) || and_op.children.len() != 2
    {
        return Err(());
    }
    let lhs = and_op.children[0];
    let equality = and_op.children[1];
    if !matches!(
        plan.operations[lhs].expression.as_ref().map(|e| &e.kind),
        Some(ExprKind::BoolLiteral(false))
    ) {
        return Err(());
    }
    let eq_op = plan.operations.get(equality).ok_or(())?;
    if !matches!(
        eq_op.expression.as_ref().map(|e| &e.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::Equal,
            ..
        })
    ) || eq_op.children.len() != 2
    {
        return Err(());
    }
    let call = eq_op.children[0];
    let call_op = plan.operations.get(call).ok_or(())?;
    if !matches!(call_op.expression.as_ref().map(|e| &e.kind),
        Some(ExprKind::Call { function, arguments }) if function.0 == 1 && arguments.len() == 1)
        || call_op.children.len() != 1
    {
        return Err(());
    }
    let argument = call_op.children[0];
    if !matches!(
        plan.operations[argument]
            .expression
            .as_ref()
            .map(|e| &e.kind),
        Some(ExprKind::FormedRangeLiteral(999))
    ) {
        return Err(());
    }
    let step_entry = find(1, PlanRole::Entry)?;
    let step_return = find(1, PlanRole::Terminator)?;
    let step = plan
        .executable
        .function(crate::hir::FunctionId(1))
        .map_err(|_| ())?;
    let (_, block) = step.blocks().next().ok_or(())?;
    let Terminator::Return { value } = block.terminator() else {
        return Err(());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &value.kind
    else {
        return Err(());
    };
    if !matches!(&left.kind, ExprKind::Parameter(id) if id.0 == 0)
        || !matches!(&right.kind, ExprKind::IntegerLiteral(-3))
    {
        return Err(());
    }
    let binary = *plan.operations[step_return].children.first().ok_or(())?;
    let binary_op = plan.operations.get(binary).ok_or(())?;
    if binary_op.expression.as_ref() != Some(value) || binary_op.children.len() != 2 {
        return Err(());
    }
    let parameter = binary_op.children[0];
    let raw = binary_op.children[1];
    if plan.operations[parameter].expression.as_ref() != Some(left.as_ref())
        || plan.operations[raw].expression.as_ref() != Some(right.as_ref())
    {
        return Err(());
    }
    let range = plan.executable.program.ranges.get(0).ok_or(())?;
    let value = i128::from(999_i64)
        .checked_sub(i128::from(-3_i64))
        .ok_or(())?;
    if value != 1002 || (value >= i128::from(range.min) && value <= i128::from(range.max)) {
        return Err(());
    }

    let frames = VectorKey {
        vector: GeometryVector::Frames,
        instance: 0,
    };
    let tasks = VectorKey {
        vector: GeometryVector::Tasks,
        instance: 0,
    };
    let values = VectorKey {
        vector: GeometryVector::Values,
        instance: 0,
    };
    let parameter_slots = VectorKey {
        vector: GeometryVector::FrameSlots,
        instance: 2,
    };
    // Explicit control setting: this separate fault row needs enough depth,
    // fuel, and storage to honestly reach the operation that traps.
    let storage_limit = 1288_u64;
    let mut book = GeometryBook::new();
    let mut ordinals = [0_u16; 64];
    fn cut(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        op: usize,
        requests: &[ReserveRequest],
        publication: Publication,
        limit: u64,
    ) -> Result<(), ()> {
        let ordinal = ordinals.get_mut(op).ok_or(())?;
        let current = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        if !book.reserve(op, 1, current, requests, publication, limit)? {
            return Err(());
        }
        Ok(())
    }
    fn push(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        op: usize,
        tasks: VectorKey,
        limit: u64,
    ) -> Result<(), ()> {
        let state = book.state(tasks);
        if state.length == state.capacity {
            cut(
                book,
                ordinals,
                op,
                &[ReserveRequest {
                    key: tasks,
                    additional: 1,
                }],
                Publication::Task,
                limit,
            )?;
        }
        book.change_length(tasks, state.length.checked_add(1).ok_or(())?)
    }
    fn pop(book: &mut GeometryBook, key: VectorKey) -> Result<(), ()> {
        book.change_length(key, book.state(key).length.checked_sub(1).ok_or(())?)
    }
    fn push_value(
        book: &mut GeometryBook,
        ordinals: &mut [u16; 64],
        op: usize,
        values: VectorKey,
        limit: u64,
    ) -> Result<(), ()> {
        let state = book.state(values);
        cut(
            book,
            ordinals,
            op,
            &[ReserveRequest {
                key: values,
                additional: 1,
            }],
            Publication::Value,
            limit,
        )?;
        book.change_length(values, state.length.checked_add(1).ok_or(())?)
    }
    cut(
        &mut book,
        &mut ordinals,
        entry,
        &[ReserveRequest {
            key: frames,
            additional: 1,
        }],
        Publication::Frame,
        storage_limit,
    )?;
    book.change_length(frames, 1)?;
    push(&mut book, &mut ordinals, entry, tasks, storage_limit)?;
    pop(&mut book, tasks)?;
    push(&mut book, &mut ordinals, ret, tasks, storage_limit)?;
    push(&mut book, &mut ordinals, ret, tasks, storage_limit)?;
    pop(&mut book, tasks)?;
    push(&mut book, &mut ordinals, and, tasks, storage_limit)?;
    push(&mut book, &mut ordinals, and, tasks, storage_limit)?;
    pop(&mut book, tasks)?;
    push_value(&mut book, &mut ordinals, lhs, values, storage_limit)?;
    pop(&mut book, tasks)?;
    pop(&mut book, values)?;
    // Fault injection: start the direct RHS equality even though And saw false.
    push(&mut book, &mut ordinals, and, tasks, storage_limit)?;
    pop(&mut book, tasks)?;
    for _ in 0..3 {
        push(&mut book, &mut ordinals, equality, tasks, storage_limit)?;
    }
    pop(&mut book, tasks)?;
    for _ in 0..2 {
        push(&mut book, &mut ordinals, call, tasks, storage_limit)?;
    }
    pop(&mut book, tasks)?;
    push_value(&mut book, &mut ordinals, argument, values, storage_limit)?;
    pop(&mut book, tasks)?;
    cut(
        &mut book,
        &mut ordinals,
        step_entry,
        &[
            ReserveRequest {
                key: frames,
                additional: 1,
            },
            ReserveRequest {
                key: parameter_slots,
                additional: 1,
            },
        ],
        Publication::Frame,
        storage_limit,
    )?;
    book.change_length(frames, 2)?;
    book.change_length(parameter_slots, 1)?;
    pop(&mut book, values)?;
    push(&mut book, &mut ordinals, step_entry, tasks, storage_limit)?;
    pop(&mut book, tasks)?;
    for _ in 0..2 {
        push(&mut book, &mut ordinals, step_return, tasks, storage_limit)?;
    }
    pop(&mut book, tasks)?;
    for _ in 0..3 {
        push(&mut book, &mut ordinals, binary, tasks, storage_limit)?;
    }
    pop(&mut book, tasks)?;
    push_value(&mut book, &mut ordinals, parameter, values, storage_limit)?;
    pop(&mut book, tasks)?;
    push_value(&mut book, &mut ordinals, raw, values, storage_limit)?;
    pop(&mut book, tasks)?;
    pop(&mut book, values)?;
    pop(&mut book, values)?;
    if book.current() != storage_limit
        || book.maximum_attempted() != storage_limit
        || book.rows().len() != 13
    {
        return Err(());
    }
    Ok(book)
}

/// Source-only inputs and intended trap for the separately named unlawful
/// short-RHS control. This is not a valid alternative outcome for short and
/// does not replace any fixed one-dimensional FC6 matrix row.
pub(super) struct ShortRhsControlPrediction {
    pub(super) reached: [usize; 12],
    pub(super) fuel: u64,
    pub(super) call_depth: u32,
    pub(super) expression_depth: u32,
    pub(super) storage: u64,
    pub(super) slot_capacity: u32,
    pub(super) event_capacity: u32,
    pub(super) trap: i128,
}

pub(super) fn short_rhs_control_prediction(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<ShortRhsControlPrediction, ()> {
    use super::plan::PlanRole;
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, FunctionId},
        mir::Terminator,
    };
    let book = short_forced_rhs(plan)?;
    super::validate::short_forced_rhs_geometry(plan, &book).map_err(|_| ())?;
    let root = super::plan::root_relationship(plan)
        .map_err(|_| ())?
        .operation as usize;
    let find = |function: FunctionId, role: PlanRole| -> Result<usize, ()> {
        let mut rows = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function == function && op.role == role);
        let index = rows.next().ok_or(())?.0;
        if rows.next().is_some() {
            return Err(());
        }
        Ok(index)
    };
    let ret = find(FunctionId(4), PlanRole::Terminator)?;
    let and = *plan
        .operations
        .get(ret)
        .and_then(|op| op.children.first())
        .ok_or(())?;
    let and_op = plan.operations.get(and).ok_or(())?;
    let [lhs, equality] = and_op.children.as_slice() else {
        return Err(());
    };
    let eq_op = plan.operations.get(*equality).ok_or(())?;
    let [call, zero] = eq_op.children.as_slice() else {
        return Err(());
    };
    if !matches!(
        plan.operations
            .get(*zero)
            .and_then(|op| op.expression.as_ref())
            .map(|e| &e.kind),
        Some(ExprKind::IntegerLiteral(0))
    ) {
        return Err(());
    }
    let call_op = plan.operations.get(*call).ok_or(())?;
    let [argument] = call_op.children.as_slice() else {
        return Err(());
    };
    let step_entry = find(FunctionId(1), PlanRole::Entry)?;
    let step_ret = find(FunctionId(1), PlanRole::Terminator)?;
    for (parent, producer, child) in [
        (root, root, ret),
        (*call, *call, step_entry),
        (step_entry, step_entry, step_ret),
    ] {
        let relation = super::plan::contained_relationship(plan, parent, producer, child, None)
            .map_err(|_| ())?;
        if !super::plan::relationship_matches(plan, relation) {
            return Err(());
        }
    }
    let binary = *plan
        .operations
        .get(step_ret)
        .and_then(|op| op.children.first())
        .ok_or(())?;
    let [parameter, raw] = plan.operations.get(binary).ok_or(())?.children.as_slice() else {
        return Err(());
    };
    let function = plan.executable.function(FunctionId(1)).map_err(|_| ())?;
    let (_, block) = function.blocks().next().ok_or(())?;
    let Terminator::Return { value } = block.terminator() else {
        return Err(());
    };
    if !matches!(
        &value.kind,
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            ..
        }
    ) {
        return Err(());
    }
    let ExprKind::FormedRangeLiteral(argument_value) = &plan.operations[*argument]
        .expression
        .as_ref()
        .ok_or(())?
        .kind
    else {
        return Err(());
    };
    let ExprKind::IntegerLiteral(raw_value) =
        &plan.operations[*raw].expression.as_ref().ok_or(())?.kind
    else {
        return Err(());
    };
    let trap = i128::from(*argument_value)
        .checked_sub(i128::from(*raw_value))
        .ok_or(())?;
    let range = plan.executable.program.ranges.first().ok_or(())?;
    if trap != 1002 || (i128::from(range.min)..=i128::from(range.max)).contains(&trap) {
        return Err(());
    }
    let mut depth = 1_u32;
    for (parent, ordinal, child) in [
        (and, 1, *equality),
        (*equality, 0, *call),
        (*call, 0, *argument),
    ] {
        let relation = super::plan::operand_relationship(plan, parent, ordinal).map_err(|_| ())?;
        if relation.operation as usize != child
            || !super::plan::relationship_matches(plan, relation)
        {
            return Err(());
        }
        depth = depth.checked_add(1).ok_or(())?;
    }
    let reached = [
        root, ret, and, *lhs, *equality, *call, *argument, step_entry, step_ret, binary,
        *parameter, *raw,
    ];
    for (index, operation) in reached.iter().enumerate() {
        if reached[..index].contains(operation) {
            return Err(());
        }
    }
    let fuel = u64::try_from(reached.len()).map_err(|_| ())?;
    if fuel != 12 || depth != 4 || book.current() != 1288 || book.maximum_attempted() != 1288 {
        return Err(());
    }
    Ok(ShortRhsControlPrediction {
        reached,
        fuel,
        call_depth: 2,
        expression_depth: depth,
        storage: book.current(),
        slot_capacity: u32::try_from(super::carrier::SLOT_CAPACITY).map_err(|_| ())?,
        event_capacity: u32::try_from(super::carrier::EVENT_CAPACITY).map_err(|_| ())?,
        trap,
    })
}

/// Connect each proposed short-scenario storage cut to the corresponding
/// operation-local template step, without using the predicted bytes as native
/// runtime state. This is not an independent geometry or event validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShortCutBinding {
    pub(super) operation: usize,
    pub(super) occurrence: u32,
    pub(super) cut_ordinal: u16,
    pub(super) template_index: usize,
}
pub(super) fn short_cut_bindings(
    plan: &super::plan::NativePlanV1<'_>,
    scenario: &ShortScenario,
) -> Result<Vec<ShortCutBinding>, ()> {
    use super::plan::{CutKind, EventCondition, EventKind};
    if scenario.cuts.len() > 7 {
        return Err(());
    }
    // Reconcile global ordering and the case identity, not only ordinals within
    // a single operation. This compares against the same proposal derivation;
    // it is not the separate original-MIR validator required for authority.
    let expected = short_scenarios(plan)?
        .into_iter()
        .find(|row| row.case == scenario.case)
        .ok_or(())?;
    if scenario.limits != expected.limits
        || scenario.outcome != expected.outcome
        || scenario.fuel_used != expected.fuel_used
        || scenario.retained_storage != expected.retained_storage
        || scenario.attempted_high_water != expected.attempted_high_water
        || scenario.cuts != expected.cuts
    {
        return Err(());
    }
    let mut result = Vec::new();
    result
        .try_reserve_exact(scenario.cuts.len())
        .map_err(|_| ())?;
    for cut in &scenario.cuts {
        if cut.occurrence != 1 || cut.components.len() != 1 {
            return Err(());
        }
        let op = plan.operations.get(cut.operation).ok_or(())?;
        let facts = op.facts.as_ref().ok_or(())?;
        let (index, step) = facts
            .template
            .iter()
            .enumerate()
            .filter(|(_, step)| {
                step.kind == EventKind::Cut && step.cut == Some(CutKind::LogicalStorage)
            })
            .nth(usize::from(cut.cut_ordinal))
            .ok_or(())?;
        let component = &cut.components[0];
        let growth = component
            .after
            .capacity
            .checked_sub(component.before.capacity)
            .ok_or(())?;
        let prospective = cut
            .current_bytes
            .checked_add(
                u64::from(growth)
                    .checked_mul(unit(component.vector))
                    .ok_or(())?,
            )
            .ok_or(())?;
        let next_ordinal = result
            .iter()
            .filter(|binding: &&ShortCutBinding| binding.operation == cut.operation)
            .count();
        if usize::from(cut.cut_ordinal) != next_ordinal
            || component.unit_bytes != unit(component.vector)
            || component.before.length > component.before.capacity
            || component.after.length != component.before.length
            || component.after.length > component.after.capacity
            || component.grows != (growth != 0)
            || prospective != cut.prospective_bytes
            || cut.limit != scenario.limits.storage
            || cut.succeeded != (prospective <= cut.limit)
            || cut.retained != cut.succeeded
        {
            return Err(());
        }
        let valid = match cut.publication {
            Publication::Frame => {
                component.vector == GeometryVector::Frames
                    && step.condition == EventCondition::Always
                    && step.growth_component.is_none()
            }
            Publication::Task => {
                component.vector == GeometryVector::Tasks
                    && component.grows
                    && step.condition == EventCondition::OnGrowth
                    && step.growth_component == Some(0)
            }
            Publication::Value => {
                component.vector == GeometryVector::Values
                    && matches!(
                        step.condition,
                        EventCondition::Always | EventCondition::OnBranchFalse
                    )
                    && step.growth_component.is_none()
            }
            _ => false,
        };
        if !valid
            || component.instance != 0
            || step.subject != super::plan::EventOperand::Constant(4)
            || step.payload0 != super::plan::EventOperand::CurrentStorage
            || step.payload1 != super::plan::EventOperand::AttemptedStorage
        {
            return Err(());
        }
        result.push(ShortCutBinding {
            operation: cut.operation,
            occurrence: cut.occurrence,
            cut_ordinal: cut.cut_ordinal,
            template_index: index,
        });
    }
    Ok(result)
}

/// Install only the independently checked nominal short geometry proposal.
/// Neighbor controls are checked against their own prefix scenarios; the
/// forced-RHS control and all other complete-plan proofs remain outstanding.
/// This partial operation never constructs a `ValidatedPlan`.
pub(super) fn populate_short_geometry(plan: &mut super::plan::NativePlanV1<'_>) -> Result<(), ()> {
    if !plan.geometry.is_empty() {
        return Err(());
    }
    super::validate::short_template_linkage(plan).map_err(|_| ())?;
    let scenarios = short_scenarios(plan)?;
    super::validate::short_scenarios(plan, &scenarios).map_err(|_| ())?;
    let mut bindings = Vec::new();
    bindings
        .try_reserve_exact(scenarios.len())
        .map_err(|_| ())?;
    for scenario in &scenarios {
        bindings.push(short_cut_bindings(plan, scenario)?);
    }
    super::validate::short_bindings(plan, &scenarios, &bindings).map_err(|_| ())?;
    let nominal = scenarios
        .into_iter()
        .find(|scenario| scenario.case == ShortCase::Nominal)
        .ok_or(())?;
    plan.geometry = nominal.cuts;
    Ok(())
}

/// Associate the ten proposed wide storage cuts with their exact static
/// operation-local template positions. Independent wide MIR/capacity proof is
/// separate; these predicted values must never drive generated runtime state.
pub(super) fn wide_cut_bindings(
    plan: &super::plan::NativePlanV1<'_>,
    book: &GeometryBook,
) -> Result<Vec<ShortCutBinding>, ()> {
    use super::plan::{CutKind, EventCondition, EventKind, EventOperand};
    if plan.root.0 != 6 || book.rows().len() != 10 {
        return Err(());
    }
    let mut result = Vec::new();
    result.try_reserve_exact(10).map_err(|_| ())?;
    for cut in book.rows() {
        if cut.occurrence != 1 || cut.components.len() != 1 {
            return Err(());
        }
        let facts = plan
            .operations
            .get(cut.operation)
            .and_then(|op| op.facts.as_ref())
            .ok_or(())?;
        let (index, step) = facts
            .template
            .iter()
            .enumerate()
            .filter(|(_, step)| {
                step.kind == EventKind::Cut && step.cut == Some(CutKind::LogicalStorage)
            })
            .nth(usize::from(cut.cut_ordinal))
            .ok_or(())?;
        let component = &cut.components[0];
        let growth = component
            .after
            .capacity
            .checked_sub(component.before.capacity)
            .ok_or(())?;
        let prospective = cut
            .current_bytes
            .checked_add(
                u64::from(growth)
                    .checked_mul(unit(component.vector))
                    .ok_or(())?,
            )
            .ok_or(())?;
        let next_ordinal = result
            .iter()
            .filter(|binding: &&ShortCutBinding| binding.operation == cut.operation)
            .count();
        if usize::from(cut.cut_ordinal) != next_ordinal
            || component.instance != 0
            || component.unit_bytes != unit(component.vector)
            || component.before.length > component.before.capacity
            || component.after.length != component.before.length
            || component.after.length > component.after.capacity
            || component.grows != (growth != 0)
            || prospective != cut.prospective_bytes
            || cut.succeeded != (prospective <= cut.limit)
            || cut.retained != cut.succeeded
            || step.subject != EventOperand::Constant(4)
            || step.payload0 != EventOperand::CurrentStorage
            || step.payload1 != EventOperand::AttemptedStorage
        {
            return Err(());
        }
        let valid = match cut.publication {
            Publication::Frame => {
                component.vector == GeometryVector::Frames
                    && step.condition == EventCondition::Always
                    && step.growth_component.is_none()
            }
            Publication::Task => {
                component.vector == GeometryVector::Tasks
                    && component.grows
                    && step.condition == EventCondition::OnGrowth
                    && step.growth_component == Some(0)
            }
            Publication::Value => {
                component.vector == GeometryVector::Values
                    && matches!(
                        step.condition,
                        EventCondition::Always | EventCondition::OnSuccess
                    )
                    && step.growth_component.is_none()
            }
            _ => false,
        };
        if !valid {
            return Err(());
        }
        result.push(ShortCutBinding {
            operation: cut.operation,
            occurrence: cut.occurrence,
            cut_ordinal: cut.cut_ordinal,
            template_index: index,
        });
    }
    Ok(result)
}

/// Install only the independently checked 952 wide geometry proposal; the 951
/// row is checked as its exact prefix ending at the failed right publication.
pub(super) fn populate_wide_geometry(plan: &mut super::plan::NativePlanV1<'_>) -> Result<(), ()> {
    if !plan.geometry.is_empty() {
        return Err(());
    }
    super::validate::template_linkage(plan).map_err(|_| ())?;
    let (lower, lower_published) = wide_neighbors(plan, 951)?;
    let (upper, upper_published) = wide_neighbors(plan, 952)?;
    super::validate::wide_neighbors(plan, 951, &lower, lower_published).map_err(|_| ())?;
    super::validate::wide_neighbors(plan, 952, &upper, upper_published).map_err(|_| ())?;
    if lower_published || !upper_published {
        return Err(());
    }
    let lower_bindings = wide_cut_bindings(plan, &lower)?;
    let upper_bindings = wide_cut_bindings(plan, &upper)?;
    super::validate::wide_bindings(plan, 951, &lower, lower_published, &lower_bindings)
        .map_err(|_| ())?;
    super::validate::wide_bindings(plan, 952, &upper, upper_published, &upper_bindings)
        .map_err(|_| ())?;
    if lower_bindings != upper_bindings {
        return Err(());
    }
    plan.geometry = upper.rows;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{admit, fixture::Fixture, plan};
    use super::*;
    #[test]
    fn compute_first_inner_condition_cuts_follow_mir_operands() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        let shape = super::super::compute_plan::structure(&plan).unwrap();
        let next = &plan.operations[shape.next_let];
        let branch = shape
            .branches
            .iter()
            .copied()
            .find(|&index| plan.operations[index].block == next.block)
            .unwrap();
        let binary = plan.operations[branch].children[0];
        let children = plan.operations[binary].children.clone();
        let [left, right] = children.as_slice() else {
            panic!("condition operands")
        };
        let book = compute_first_inner_condition_geometry(&plan).unwrap();
        assert_eq!(book.rows().len(), 29);
        assert_eq!(
            book.rows()[26..]
                .iter()
                .map(|row| (row.operation, row.publication))
                .collect::<Vec<_>>(),
            vec![
                (*left, Publication::Value),
                (*right, Publication::Value),
                (binary, Publication::Value)
            ]
        );
        assert!(book.rows()[26..]
            .iter()
            .all(|row| row.succeeded && row.retained));
        assert_eq!((book.current(), book.maximum_attempted()), (1_264, 1_328));
        let original = plan.operations[binary].children.clone();
        plan.operations[binary].children.swap(0, 1);
        assert!(compute_first_inner_condition_geometry(&plan).is_err());
        plan.operations[binary].children = original;
        assert!(compute_first_inner_condition_geometry(&plan).is_ok());
    }

    #[test]
    fn short_depth_expectation_folds_only_successful_reached_gates() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let mut limits = ShortLimits {
            fuel: 4,
            call_depth: 1,
            expression_depth: 2,
            storage: 544,
        };
        let (_, outcome, _, depth) = short_trace_with_depth(&plan, limits).unwrap();
        assert_eq!(outcome, ShortOutcome::ReturnedFalse);
        // The nested call is skipped; its limit does not manufacture depth 2.
        assert_eq!(
            depth,
            ShortDepthMaxima {
                call: 1,
                expression: 2
            }
        );
        limits.expression_depth = 1;
        let (_, outcome, _, depth) = short_trace_with_depth(&plan, limits).unwrap();
        assert!(matches!(outcome, ShortOutcome::ExpressionDepthLimit { .. }));
        assert_eq!(
            depth,
            ShortDepthMaxima {
                call: 1,
                expression: 1
            }
        );
        // Once the child's depth gate passes, a later failed value
        // publication cannot roll back the successful expression maximum.
        limits.expression_depth = 2;
        limits.storage = 543;
        let (_, outcome, _, depth) = short_trace_with_depth(&plan, limits).unwrap();
        assert!(matches!(outcome, ShortOutcome::StorageLimit { .. }));
        assert_eq!(
            depth,
            ShortDepthMaxima {
                call: 1,
                expression: 2
            }
        );
        // A storage failure at root frame publication precedes both
        // expression-depth cuts, but follows the successful root call gate.
        limits.storage = 1;
        let (_, outcome, _, depth) = short_trace_with_depth(&plan, limits).unwrap();
        assert!(matches!(outcome, ShortOutcome::StorageLimit { .. }));
        assert_eq!(
            depth,
            ShortDepthMaxima {
                call: 1,
                expression: 0
            }
        );
        limits.storage = 544;
        limits.fuel = 2;
        let (_, outcome, _, depth) = short_trace_with_depth(&plan, limits).unwrap();
        assert!(matches!(outcome, ShortOutcome::FuelLimit { .. }));
        assert_eq!(
            depth,
            ShortDepthMaxima {
                call: 1,
                expression: 0
            }
        );
        limits.fuel = 3;
        let (_, outcome, _, depth) = short_trace_with_depth(&plan, limits).unwrap();
        assert!(matches!(outcome, ShortOutcome::FuelLimit { .. }));
        assert_eq!(
            depth,
            ShortDepthMaxima {
                call: 1,
                expression: 1
            }
        );
    }
    #[test]
    fn wide_publication_neighbors_have_distinct_outcomes_at_one_cut() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let (lower, lower_published) = wide_neighbors(&plan, 951).unwrap();
        let (upper, upper_published) = wide_neighbors(&plan, 952).unwrap();
        assert!(!lower_published && upper_published);
        assert_eq!(lower.current(), 904);
        assert_eq!(upper.current(), 952);
        let failed = lower.rows().last().unwrap();
        let accepted = upper.rows().last().unwrap();
        assert_eq!(
            (
                failed.current_bytes,
                failed.prospective_bytes,
                failed.succeeded
            ),
            (904, 952, false)
        );
        assert_eq!(
            (
                accepted.current_bytes,
                accepted.prospective_bytes,
                accepted.succeeded
            ),
            (904, 952, true)
        );
        assert_eq!(failed.operation, accepted.operation);
        assert_eq!(failed.publication, Publication::Value);
        assert_eq!(lower.rows().len(), 10);
        assert_eq!(upper.rows().len(), 10);
        let seed_return_publication = upper
            .rows()
            .iter()
            .find(|cut| {
                cut.operation != accepted.operation
                    && cut.publication == Publication::Value
                    && cut.current_bytes == 904
                    && cut.prospective_bytes == 904
            })
            .unwrap();
        assert_eq!(seed_return_publication.live_frames_before, 2);
        let task_growths = upper
            .rows()
            .iter()
            .flat_map(|cut| &cut.components)
            .filter(|component| component.vector == GeometryVector::Tasks && component.grows)
            .count();
        assert_eq!(task_growths, 5);
        let mut proposed = plan::lower(&fixture, &contract).unwrap();
        proposed.geometry = lower.rows().to_vec();
        super::super::validate::geometry_arithmetic(&proposed).unwrap();
        proposed.geometry.last_mut().unwrap().prospective_bytes -= 1;
        assert!(super::super::validate::geometry_arithmetic(&proposed).is_err());
    }

    #[test]
    fn wide_depth_storage_prefix_rejects_coordinated_geometry_mutations() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let prefix = wide_depth_storage_prefix(&plan).unwrap();
        assert!(validate_wide_depth_storage_prefix(&plan, &prefix).is_ok());
        let mut wrong_cut = wide_depth_storage_prefix(&plan).unwrap();
        wrong_cut.rows[5].prospective_bytes = 719;
        assert!(validate_wide_depth_storage_prefix(&plan, &wrong_cut).is_err());
        let mut wrong_capacity = wide_depth_storage_prefix(&plan).unwrap();
        wrong_capacity.rows[5].components[0].after.capacity = 1;
        assert!(validate_wide_depth_storage_prefix(&plan, &wrong_capacity).is_err());
        let mut wrong_owner = wide_depth_storage_prefix(&plan).unwrap();
        let root_operation = wrong_owner.rows[0].operation;
        wrong_owner.rows[5].operation = root_operation;
        assert!(validate_wide_depth_storage_prefix(&plan, &wrong_owner).is_err());
        let mut missing_cut = wide_depth_storage_prefix(&plan).unwrap();
        missing_cut.rows.pop();
        assert!(validate_wide_depth_storage_prefix(&plan, &missing_cut).is_err());
        let mut false_success = wide_depth_storage_prefix(&plan).unwrap();
        false_success.rows[5].succeeded = true;
        assert!(validate_wide_depth_storage_prefix(&plan, &false_success).is_err());
        let mut wrong_live_tasks = wide_depth_storage_prefix(&plan).unwrap();
        let (_, task_state) = wrong_live_tasks
            .vectors
            .iter_mut()
            .find(|(key, _)| key.vector == GeometryVector::Tasks)
            .unwrap();
        task_state.length -= 1;
        assert!(validate_wide_storage_prefix(&plan, 719, &wrong_live_tasks, false).is_err());
    }

    #[test]
    fn wide_all_positive_storage_threshold_neighbors_are_source_bound() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        assert!(wide_storage_prefix(&plan, 0).is_err());
        assert!(wide_storage_prefix(
            &plan,
            super::super::super::ExecutionLimits::MAX.working_storage as u64 + 1
        )
        .is_err());
        for threshold in [88_u64, 224, 360, 496, 632, 720, 856, 904, 952] {
            let (below, below_published) = wide_storage_prefix(&plan, threshold - 1).unwrap();
            assert!(!below_published);
            assert!(!below.rows().last().unwrap().succeeded);
            assert_eq!(below.rows().last().unwrap().prospective_bytes, threshold);
            let (at, at_published) = wide_storage_prefix(&plan, threshold).unwrap();
            assert!(at
                .rows()
                .iter()
                .any(|row| row.prospective_bytes == threshold && row.succeeded));
            assert_eq!(at_published, threshold == 952);
        }
    }

    #[test]
    fn wide_gate_order_preserves_seed_depth_before_719_storage_stop() {
        use super::super::plan::CutKind;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let gates = wide_gate_proposal(&plan).unwrap();
        assert_eq!(gates.len(), 24);
        for (kind, count) in [
            (CutKind::Fuel, 8),
            (CutKind::CallDepth, 2),
            (CutKind::ExpressionDepth, 4),
            (CutKind::LogicalStorage, 10),
        ] {
            assert_eq!(gates.iter().filter(|gate| gate.kind == kind).count(), count);
        }
        let frame_cut = gates
            .iter()
            .position(|gate| {
                gate.kind == CutKind::LogicalStorage && gate.current == 632 && gate.attempted == 720
            })
            .unwrap();
        let depth = &gates[frame_cut - 1];
        assert_eq!(
            (depth.kind, depth.current, depth.attempted),
            (CutKind::CallDepth, 1, 2)
        );
        assert_eq!(depth.operation, gates[frame_cut].operation);
    }

    #[test]
    fn independent_wide_gate_order_rejects_redirected_or_changed_cut_records() {
        use super::super::plan::CutKind;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &retained).unwrap();
        plan::populate_wide_proposal(&mut plan).unwrap();
        let gates = wide_gate_proposal(&plan).unwrap();
        assert_eq!(gates.len(), 24);
        assert!(check_wide_gate_order(&plan, &retained, root, &gates).is_ok());
        for mutation in 0..4 {
            let mut changed = gates.clone();
            match mutation {
                0 => changed[4].operation = gates[0].operation,
                1 => changed[0].kind = CutKind::CallDepth,
                2 => changed[1].current += 1,
                _ => changed[23].attempted -= 1,
            }
            assert!(check_wide_gate_order(&plan, &retained, root, &changed).is_err());
            assert!(check_wide_gate_order(&plan, &retained, root, &gates).is_ok());
        }
        let mut reordered = gates.clone();
        reordered.swap(0, 1);
        assert!(check_wide_gate_order(&plan, &retained, root, &reordered).is_err());
        let mut missing = gates.clone();
        missing.remove(10);
        assert!(check_wide_gate_order(&plan, &retained, root, &missing).is_err());
        let mut duplicate = gates.clone();
        duplicate.insert(10, gates[10]);
        assert!(check_wide_gate_order(&plan, &retained, root, &duplicate).is_err());
        let other_fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let other_approval = admit::admit(&other_fixture, root).unwrap();
        assert!(check_wide_gate_order(&plan, &other_approval, root, &gates).is_err());
    }

    #[test]
    fn wide_gate_prefix_respects_precedence_and_successful_depth_folds() {
        use super::super::plan::CutKind;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let mut limits = super::super::super::ExecutionLimits::default();
        limits.working_storage = 719;
        let prefix = wide_gate_prefix(&plan, limits).unwrap();
        assert_eq!(
            (
                prefix.failed,
                prefix.fuel,
                prefix.call_depth,
                prefix.expression_depth
            ),
            (Some(CutKind::LogicalStorage), 5, 2, 2)
        );
        assert_eq!(
            (
                prefix.gates.last().unwrap().current,
                prefix.gates.last().unwrap().attempted
            ),
            (632, 720)
        );
        limits.working_storage = 951;
        let prefix = wide_gate_prefix(&plan, limits).unwrap();
        assert_eq!(
            (
                prefix.failed,
                prefix.fuel,
                prefix.call_depth,
                prefix.expression_depth
            ),
            (Some(CutKind::LogicalStorage), 8, 2, 2)
        );
        limits.working_storage = 952;
        let prefix = wide_gate_prefix(&plan, limits).unwrap();
        assert_eq!(
            (
                prefix.failed,
                prefix.fuel,
                prefix.call_depth,
                prefix.expression_depth
            ),
            (None, 8, 2, 2)
        );
        limits.steps = 7;
        let prefix = wide_gate_prefix(&plan, limits).unwrap();
        assert_eq!(
            (
                prefix.failed,
                prefix.fuel,
                prefix.call_depth,
                prefix.expression_depth
            ),
            (Some(CutKind::Fuel), 7, 2, 2)
        );
        limits.steps = 1_000;
        limits.call_depth = 1;
        let prefix = wide_gate_prefix(&plan, limits).unwrap();
        assert_eq!(
            (
                prefix.failed,
                prefix.fuel,
                prefix.call_depth,
                prefix.expression_depth
            ),
            (Some(CutKind::CallDepth), 5, 1, 2)
        );
        limits.call_depth = 2;
        limits.expression_depth = 1;
        let prefix = wide_gate_prefix(&plan, limits).unwrap();
        assert_eq!(
            (
                prefix.failed,
                prefix.fuel,
                prefix.call_depth,
                prefix.expression_depth
            ),
            (Some(CutKind::ExpressionDepth), 4, 1, 1)
        );
        limits.steps = 0;
        assert!(wide_gate_prefix(&plan, limits).is_err());
    }

    #[test]
    fn independently_checked_wide_limit_tuples_keep_first_failed_gate_and_depths() {
        use super::super::plan::CutKind as K;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &retained).unwrap();
        plan::populate_wide_proposal(&mut plan).unwrap();
        for (steps, call, expression, storage, failed, fuel, call_max, expression_max) in [
            (5, 2, 2, 719, Some(K::LogicalStorage), 5, 2, 2),
            (5, 1, 2, 719, Some(K::CallDepth), 5, 1, 2),
            (4, 1, 2, 719, Some(K::Fuel), 4, 1, 2),
            (4, 2, 1, 719, Some(K::ExpressionDepth), 4, 1, 1),
            (8, 2, 2, 951, Some(K::LogicalStorage), 8, 2, 2),
            (8, 2, 2, 952, None, 8, 2, 2),
        ] {
            let mut limits = super::super::super::ExecutionLimits::default();
            limits.steps = steps;
            limits.call_depth = call;
            limits.expression_depth = expression;
            limits.working_storage = storage;
            let prefix = wide_gate_prefix(&plan, limits).unwrap();
            assert_eq!(
                (
                    prefix.failed,
                    prefix.fuel,
                    prefix.call_depth,
                    prefix.expression_depth
                ),
                (failed, fuel, call_max, expression_max)
            );
            assert!(check_wide_gate_prefix(&plan, &retained, root, limits, &prefix).is_ok());
        }
        let mut limits = super::super::super::ExecutionLimits::default();
        limits.steps = 5;
        limits.call_depth = 2;
        limits.expression_depth = 2;
        limits.working_storage = 719;
        let baseline = wide_gate_prefix(&plan, limits).unwrap();
        assert!(check_wide_gate_prefix(&plan, &retained, root, limits, &baseline).is_ok());
        for mutation in 0..5 {
            let mut changed = wide_gate_prefix(&plan, limits).unwrap();
            match mutation {
                0 => changed.failed = Some(K::Fuel),
                1 => changed.fuel -= 1,
                2 => changed.call_depth -= 1,
                3 => changed.expression_depth -= 1,
                _ => {
                    changed.gates.pop();
                }
            }
            assert!(check_wide_gate_prefix(&plan, &retained, root, limits, &changed).is_err());
            assert!(check_wide_gate_prefix(&plan, &retained, root, limits, &baseline).is_ok());
        }
    }

    #[test]
    fn wide_nominal_event_count_is_not_the_conservative_envelope() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        plan::populate_wide_proposal(&mut plan).unwrap();
        assert_eq!(wide_nominal_event_count_proposal(&plan).unwrap(), 59);
        let order = wide_nominal_template_order(&plan).unwrap();
        assert_eq!(order.len(), 59);
        let reach = plan::wide_reach_proposal(&plan).unwrap();
        let root_entry = reach[0].operation as usize;
        let seed_entry = reach[4].operation as usize;
        let seed_return = reach[5].operation as usize;
        assert!(!order.contains(&WideTemplateOccurrence {
            operation: root_entry,
            template_index: 6
        }));
        let return_complete = WideTemplateOccurrence {
            operation: seed_return,
            template_index: 9,
        };
        let entry_complete = WideTemplateOccurrence {
            operation: seed_entry,
            template_index: 5,
        };
        let seed_return_complete = order
            .iter()
            .position(|row| *row == return_complete)
            .unwrap();
        let seed_entry_complete = order.iter().position(|row| *row == entry_complete).unwrap();
        assert!(seed_return_complete < seed_entry_complete);
        assert_eq!(wide_event_bound_proposal(&plan).unwrap(), 59);
        let maxima = wide_maxima_proposal(&plan).unwrap();
        assert_eq!(
            (
                maxima.frames,
                maxima.tasks,
                maxima.values,
                maxima.slots,
                maxima.events,
                maxima.call_depth,
                maxima.expression_depth,
                maxima.loop_iterations
            ),
            (2, 5, 2, 3, 59, 2, 2, 0)
        );
        plan::attach_wide_metadata_proposal(&mut plan, plan::Backend::DirectLlvm).unwrap();
        let (bytes, digest) =
            plan::check_wide_necessary_candidate(&plan, plan::Backend::DirectLlvm).unwrap();
        assert!(bytes.len() <= 65_536);
        assert_eq!(super::super::sha256::digest(&bytes), Some(digest));
        assert_eq!(
            plan::check_wide_necessary_candidate(&plan, plan::Backend::DirectLlvm)
                .unwrap()
                .0,
            bytes
        );
        assert!(plan::check_wide_necessary_candidate(&plan, plan::Backend::RestrictedC).is_err());
    }

    #[test]
    fn wide_nominal_capacity_guard_rejects_changed_maxima_and_failed_reserve() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &retained).unwrap();
        plan::populate_wide_proposal(&mut plan).unwrap();
        plan::attach_wide_metadata_proposal(&mut plan, plan::Backend::DirectLlvm).unwrap();
        assert!(check_wide_nominal_capacity_maxima(&plan, &retained, root).is_ok());
        let (mut lower, lower_published) = wide_neighbors(&plan, 951).unwrap();
        let (mut upper, upper_published) = wide_neighbors(&plan, 952).unwrap();
        assert_eq!(
            checked_wide_retained_capacities(&plan, 951, &lower, lower_published).unwrap(),
            [2, 5, 1]
        );
        assert_eq!(
            checked_wide_retained_capacities(&plan, 952, &upper, upper_published).unwrap(),
            [2, 5, 2]
        );
        assert!(!lower.rows[9].succeeded && !lower.rows[9].retained);
        assert_eq!(lower.rows[9].components[0].after.capacity, 2); // attempted, not committed

        let original = plan.maxima.unwrap();
        for index in 0..3 {
            let mut wrong = original;
            match index {
                0 => wrong.frames += 1,
                1 => wrong.tasks += 1,
                _ => wrong.values += 1,
            }
            plan.maxima = Some(wrong);
            assert!(check_wide_nominal_capacity_maxima(&plan, &retained, root).is_err());
            plan.maxima = Some(original);
            assert!(check_wide_nominal_capacity_maxima(&plan, &retained, root).is_ok());
        }
        let other_root = fixture.executable().entry("short").unwrap();
        assert!(check_wide_nominal_capacity_maxima(&plan, &retained, other_root).is_err());
        let other_fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let other_approval = admit::admit(&other_fixture, root).unwrap();
        assert!(check_wide_nominal_capacity_maxima(&plan, &other_approval, root).is_err());

        // The independent row guard rejects attempts to retain the failed
        // 951 reservation, corrupt an attempted capacity, or alter high-water.
        lower.rows[9].retained = true;
        assert!(checked_wide_retained_capacities(&plan, 951, &lower, lower_published).is_err());
        lower.rows[9].retained = false;
        lower.rows[9].components[0].after.capacity = 1;
        assert!(checked_wide_retained_capacities(&plan, 951, &lower, lower_published).is_err());
        lower.rows[9].components[0].after.capacity = 2;
        assert!(checked_wide_retained_capacities(&plan, 951, &lower, lower_published).is_ok());
        upper.maximum = 951;
        assert!(checked_wide_retained_capacities(&plan, 952, &upper, upper_published).is_err());
        upper.maximum = 952;
        assert!(checked_wide_retained_capacities(&plan, 952, &upper, upper_published).is_ok());
    }

    #[test]
    fn wide_selected_storage_capacity_guard_checks_first_failure_and_retention() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &retained).unwrap();
        plan::populate_wide_proposal(&mut plan).unwrap();
        plan::attach_wide_metadata_proposal(&mut plan, plan::Backend::DirectLlvm).unwrap();
        for limit in [1, 719, 720, 903, 904, 951, 952] {
            assert!(check_wide_storage_limit_capacities(&plan, &retained, root, limit).is_ok());
        }
        let maximum = super::super::super::ExecutionLimits::MAX.working_storage as u64;
        assert!(check_wide_storage_limit_capacities(&plan, &retained, root, maximum).is_ok());
        assert!(check_wide_storage_limit_capacities(&plan, &retained, root, 0).is_err());
        assert!(check_wide_storage_limit_capacities(&plan, &retained, root, maximum + 1).is_err());
        let (mut below, below_published) = wide_storage_prefix(&plan, 719).unwrap();
        let (at, at_published) = wide_storage_prefix(&plan, 720).unwrap();
        assert!(!below_published && !at_published);
        assert_eq!(
            checked_wide_limit_capacities(&plan, 719, &below, below_published).unwrap(),
            [1, 4, 0]
        );
        assert_eq!(
            checked_wide_limit_capacities(&plan, 720, &at, at_published).unwrap(),
            [2, 4, 0]
        );
        assert_eq!(
            (
                below.rows.len(),
                below.rows[5].current_bytes,
                below.rows[5].prospective_bytes
            ),
            (6, 632, 720)
        );
        assert!(!below.rows[5].succeeded && !below.rows[5].retained);
        // The two 904 cuts share a threshold; the zero-growth Return cut
        // exists only after the first 904 reservation succeeds.
        let (before_904, before_published) = wide_storage_prefix(&plan, 903).unwrap();
        let (at_904, at_904_published) = wide_storage_prefix(&plan, 904).unwrap();
        assert!(!before_published && !at_904_published);
        assert_eq!(
            (
                before_904.rows.len(),
                before_904.current(),
                before_904.rows[7].prospective_bytes
            ),
            (8, 856, 904)
        );
        assert!(!before_904.rows[7].succeeded && !before_904.rows[7].retained);
        assert_eq!(
            checked_wide_limit_capacities(&plan, 903, &before_904, before_published).unwrap(),
            [2, 5, 0]
        );
        assert_eq!(
            (
                at_904.rows.len(),
                at_904.current(),
                at_904.rows[9].prospective_bytes
            ),
            (10, 904, 952)
        );
        assert!(at_904.rows[7].retained && at_904.rows[8].retained);
        assert_eq!(
            (
                at_904.rows[8].current_bytes,
                at_904.rows[8].prospective_bytes
            ),
            (904, 904)
        );
        assert!(!at_904.rows[8].components[0].grows);
        assert!(!at_904.rows[9].succeeded && !at_904.rows[9].retained);
        assert_eq!(
            checked_wide_limit_capacities(&plan, 904, &at_904, at_904_published).unwrap(),
            [2, 5, 1]
        );
        below.rows[5].retained = true;
        assert!(checked_wide_limit_capacities(&plan, 719, &below, below_published).is_err());
        below.rows[5].retained = false;
        below.maximum = 719;
        assert!(checked_wide_limit_capacities(&plan, 719, &below, below_published).is_err());
        below.maximum = 720;
        assert!(checked_wide_limit_capacities(&plan, 719, &below, below_published).is_ok());
        below
            .vectors
            .iter_mut()
            .find(|(key, _)| key.vector == GeometryVector::Frames)
            .unwrap()
            .1
            .capacity += 1;
        assert!(checked_wide_limit_capacities(&plan, 719, &below, below_published).is_err());
        below
            .vectors
            .iter_mut()
            .find(|(key, _)| key.vector == GeometryVector::Frames)
            .unwrap()
            .1
            .capacity -= 1;
        assert!(checked_wide_limit_capacities(&plan, 719, &below, below_published).is_ok());
        let other_root = fixture.executable().entry("short").unwrap();
        assert!(check_wide_storage_limit_capacities(&plan, &retained, other_root, 719).is_err());
    }

    #[test]
    fn wide_candidate_geometry_rejects_each_row_field_and_order_mutation() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &retained).unwrap();
        plan::populate_wide_proposal(&mut plan).unwrap();
        assert!(check_wide_nominal_candidate_geometry(&plan, &retained, root).is_ok());
        let original = plan.geometry[0].clone();
        for field in 0..20 {
            let row = &mut plan.geometry[0];
            match field {
                0 => row.operation += 1,
                1 => row.occurrence += 1,
                2 => row.cut_ordinal += 1,
                3 => row.current_bytes += 1,
                4 => row.prospective_bytes += 1,
                5 => row.live_frames_before += 1,
                6 => row.live_tasks_before += 1,
                7 => row.live_values_before += 1,
                8 => row.limit += 1,
                9 => row.succeeded = !row.succeeded,
                10 => row.retained = !row.retained,
                11 => row.publication = Publication::Value,
                12 => row.components[0].vector = GeometryVector::Tasks,
                13 => row.components[0].instance += 1,
                14 => row.components[0].before.length += 1,
                15 => row.components[0].before.capacity += 1,
                16 => row.components[0].after.length += 1,
                17 => row.components[0].after.capacity += 1,
                18 => row.components[0].unit_bytes += 1,
                _ => row.components[0].grows = !row.components[0].grows,
            }
            assert!(check_wide_nominal_candidate_geometry(&plan, &retained, root).is_err());
            plan.geometry[0] = original.clone();
            assert!(check_wide_nominal_candidate_geometry(&plan, &retained, root).is_ok());
        }
        let component = plan.geometry[0].components.pop().unwrap();
        assert!(check_wide_nominal_candidate_geometry(&plan, &retained, root).is_err());
        plan.geometry[0].components.push(component);
        let extra = plan.geometry[1].components[0].clone();
        plan.geometry[0].components.push(extra);
        assert!(check_wide_nominal_candidate_geometry(&plan, &retained, root).is_err());
        // Every valid wide row has one component. Reversal remains invalid
        // due to the extra component; it is not an isolated order control.
        plan.geometry[0].components.swap(0, 1);
        assert!(check_wide_nominal_candidate_geometry(&plan, &retained, root).is_err());
        plan.geometry[0].components.swap(0, 1);
        plan.geometry[0].components.pop();
        assert!(check_wide_nominal_candidate_geometry(&plan, &retained, root).is_ok());
        plan.geometry.swap(0, 1);
        assert!(check_wide_nominal_candidate_geometry(&plan, &retained, root).is_err());
        plan.geometry.swap(0, 1);
        let first = plan.geometry.remove(0);
        assert!(check_wide_nominal_candidate_geometry(&plan, &retained, root).is_err());
        plan.geometry.insert(0, first);
        plan.geometry.push(original);
        assert!(check_wide_nominal_candidate_geometry(&plan, &retained, root).is_err());
        plan.geometry.pop();
        assert!(check_wide_nominal_candidate_geometry(&plan, &retained, root).is_ok());
    }

    #[test]
    fn short_storage_neighbors_distinguish_publication() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let (lower, lower_published) = short_neighbors(&plan, 543).unwrap();
        let (upper, upper_returned) = short_neighbors(&plan, 544).unwrap();
        assert!(!lower_published && upper_returned);
        assert_eq!(
            (
                lower.current(),
                lower.rows().last().unwrap().prospective_bytes
            ),
            (496, 544)
        );
        assert_eq!(upper.current(), 544);
        assert_eq!(upper.rows().len(), 7);
        assert_eq!(upper.rows().last().unwrap().live_frames_before, 1);
        assert_eq!(
            upper
                .rows()
                .iter()
                .flat_map(|cut| &cut.components)
                .filter(|part| part.vector == GeometryVector::Tasks && part.grows)
                .count(),
            3
        );
    }
    #[test]
    fn forced_short_control_uses_distinct_sufficient_inputs() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let control = short_rhs_control_prediction(&plan).unwrap();
        assert_eq!(
            (
                control.reached.len(),
                control.fuel,
                control.call_depth,
                control.expression_depth,
                control.storage,
                control.slot_capacity,
                control.event_capacity,
                control.trap
            ),
            (12, 12, 2, 4, 1288, 16, 16384, 1002)
        );
    }
    #[test]
    fn short_fuel_and_depth_neighbors_preserve_precedence() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let mut limits = ShortLimits {
            fuel: 3,
            call_depth: 2,
            expression_depth: 2,
            storage: 544,
        };
        let (_, outcome, fuel) = short_trace(&plan, limits).unwrap();
        assert!(matches!(outcome, ShortOutcome::FuelLimit { .. }));
        assert_eq!(fuel, 3);
        limits.fuel = 4;
        limits.expression_depth = 1;
        let (_, outcome, fuel) = short_trace(&plan, limits).unwrap();
        assert!(matches!(outcome, ShortOutcome::ExpressionDepthLimit { .. }));
        assert_eq!(fuel, 4);
        limits.expression_depth = 2;
        for depth in [1, 2] {
            limits.call_depth = depth;
            let (_, outcome, fuel) = short_trace(&plan, limits).unwrap();
            assert_eq!(outcome, ShortOutcome::ReturnedFalse);
            assert_eq!(fuel, 4);
        }
        limits.fuel = 0;
        assert!(short_trace(&plan, limits).is_err());
    }
}
