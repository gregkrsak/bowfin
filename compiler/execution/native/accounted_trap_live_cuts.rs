//! Symbolic FA7-R1 hold and EV2 generation occupancy at every nominal trap cut.
//!
//! The caller supplies the independent original-MIR fact, nominal occurrence
//! and cut checks in that order. The masks name source sites, not carrier
//! rows. A first-stop interval describes only the retained state at the
//! cut. It grants no color, terminal event or native evidence authority.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_facts::{ColorFreeFact, FactKind};
use super::accounted_machine_next::NextGate;
use super::accounted_occurrences::OrderedNominal;
use super::accounted_trap_cut_ledger::{TrapCut, TrapCutLedger, TrapCutSite};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::liveness::{Site, SiteRole, TrapBuilderCutState, TrapLifetimeBoundary, ValueSite};
use crate::ast::BinaryOp;
use crate::hir::FunctionId;

const TRAP: FunctionId = FunctionId(3);
const CUT_COUNT: usize = 52;
const STORAGE_COUNT: usize = 21;
const SITE_COUNT: usize = 11;

// Each bit names the corresponding entry in the source-site inventory.
const SEED_RESULT: u16 = 1 << 0;
const LEFT_FIELD: u16 = 1 << 1;
const X_FIELD: u16 = 1 << 2;
const BUILDER: u16 = 1 << 3;
const LOCAL: u16 = 1 << 4;
const ASSIGNMENT: u16 = 1 << 5;
const ARGUMENT: u16 = 1 << 6;
const STEP_RESULT: u16 = 1 << 7;
const PARAMETER: u16 = 1 << 8;
const LEFT: u16 = 1 << 9;
const RIGHT: u16 = 1 << 10;

type Identity = (u64, u64, FunctionId, *const CheckedExecutable);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FirstStop {
    /// Inclusive limits, with the other axes large enough to reach this gate.
    pub(super) limits: (u64, u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TrapLiveCut {
    pub(super) index: usize,
    pub(super) cut: TrapCut,
    pub(super) boundary: TrapLifetimeBoundary,
    pub(super) builder: TrapBuilderCutState,
    pub(super) first_stop: Option<FirstStop>,
}

pub(super) struct TrapLiveCuts {
    identity: Identity,
    /// Symbolic sites in mask-bit order. This is not FC6's coloring order.
    pub(super) sites: [Site; SITE_COUNT],
    pub(super) rows: Vec<TrapLiveCut>,
}

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 nominal trap cut occupancy")
}

fn require(attempt: &Attempt<'_>, predicate: bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if predicate {
        Ok(())
    } else {
        Err(mismatch())
    }
}

fn identity(admitted: &AdmittedAttempt<'_, '_>) -> Identity {
    let attempt = admitted.attempt();
    (
        attempt.request_identity(),
        attempt.identity(),
        attempt.root(),
        admitted.contract().executable,
    )
}

fn require_sources(
    admitted: &AdmittedAttempt<'_, '_>,
    ordered: &OrderedNominal,
    cuts: &TrapCutLedger,
) -> Result<Identity, ExecutionError> {
    cuts.require(admitted)?;
    let expected = identity(admitted);
    if expected.2 != TRAP
        || (
            ordered.request_id,
            ordered.attempt_id,
            ordered.root,
            ordered.executable,
        ) != expected
    {
        return Err(mismatch());
    }
    Ok(expected)
}

/// Join checked original-MIR static facts to their same-attempt dynamic
/// occurrences. The containment links name source ownership, not task pops.
fn source_sites(
    admitted: &AdmittedAttempt<'_, '_>,
    facts: &[ColorFreeFact],
    ordered: &OrderedNominal,
) -> Result<[Site; SITE_COUNT], ExecutionError> {
    let attempt = admitted.attempt();
    let expected = identity(admitted);
    require(attempt, facts.len() == 18 && ordered.rows.len() == 18)?;
    let mut kinds = [FactKind::Return; 18];
    let parents = [
        None,
        Some(0),
        Some(1),
        Some(2),
        Some(3),
        Some(4),
        Some(5),
        Some(5),
        Some(0),
        Some(8),
        Some(0),
        Some(10),
        Some(11),
        Some(11),
        Some(13),
        Some(14),
        Some(15),
        Some(15),
    ];
    for (index, row) in ordered.rows.iter().enumerate() {
        attempt.work(1)?;
        let fact = facts
            .get(usize::try_from(row.operation).map_err(|_| mismatch())?)
            .ok_or_else(mismatch)?;
        // The exact original function and activation are part of the site;
        // a different same-role value or another activation cannot substitute.
        let (function, activation) = match index {
            3..=7 => (FunctionId(0), 1),
            13..=17 => (FunctionId(1), 2),
            _ => (TRAP, 0),
        };
        require(
            attempt,
            (row.request_id, row.attempt_id, row.root, row.executable) == expected
                && (fact.request_id, fact.attempt_id, fact.root, fact.executable) == expected
                && usize::try_from(row.ordinal) == Ok(index)
                && row.lexical_parent == parents[index]
                && row.activation == activation
                && row.function == function
                && (
                    row.operation,
                    row.function,
                    row.block,
                    row.statement,
                    row.role,
                    row.origin,
                    row.contract_site,
                ) == (
                    fact.operation,
                    fact.function,
                    fact.block,
                    fact.statement,
                    fact.role,
                    fact.origin,
                    fact.contract_site,
                ),
        )?;
        kinds[index] = fact.kind;
    }
    use FactKind as K;
    let (
        K::Let { local, .. },
        K::RecordConstruct { record, .. },
        K::CopyFieldAssign {
            owner,
            record: target_record,
            ..
        },
        K::Entry {
            parameter: Some(parameter),
            ..
        },
        K::Parameter(read_parameter),
    ) = (kinds[1], kinds[5], kinds[8], kinds[13], kinds[16])
    else {
        return Err(mismatch());
    };
    require(
        attempt,
        local == owner && record == target_record && parameter == read_parameter,
    )?;
    let local = u32::try_from(local.0).map_err(|_| mismatch())?;
    let parameter = u32::try_from(parameter.0).map_err(|_| mismatch())?;
    require(
        attempt,
        matches!(
            kinds,
            [
                K::Entry { parameters: 0, .. },
                K::Let { .. },
                K::Call {
                    callee: FunctionId(0),
                    arguments: 0
                },
                K::Entry { parameters: 0, .. },
                K::Return,
                K::RecordConstruct {
                    fields: [crate::hir::FieldId(1), crate::hir::FieldId(0)],
                    ..
                },
                K::FormedRangeLiteral(64),
                K::FormedRangeLiteral(10),
                K::CopyFieldAssign {
                    field: crate::hir::FieldId(0),
                    ..
                },
                K::FormedRangeLiteral(11),
                K::Return,
                K::Call {
                    callee: FunctionId(1),
                    arguments: 1
                },
                K::FormedRangeLiteral(999),
                K::Entry { parameters: 1, .. },
                K::Return,
                K::Binary {
                    op: BinaryOp::Subtract
                },
                K::Parameter(_),
                K::IntegerLiteral(-3),
            ]
        ),
    )?;
    let site =
        |ordinal: usize, role: SiteRole, subject: Option<u32>| -> Result<Site, ExecutionError> {
            attempt.work(1)?;
            let operation = ordered
                .rows
                .get(ordinal)
                .map(|row| row.operation)
                .ok_or_else(mismatch)?;
            Ok(Site {
                key: ValueSite {
                    operation,
                    within_operation: 0,
                },
                role,
                subject: subject.unwrap_or(operation),
            })
        };
    use SiteRole as R;
    Ok([
        site(2, R::CallResult, None)?,
        site(6, R::Expression, None)?,
        site(7, R::Expression, None)?,
        site(5, R::RecordBuild, None)?,
        site(1, R::Local, Some(local))?,
        site(9, R::Expression, None)?,
        site(12, R::CallArgument, None)?,
        site(11, R::CallResult, None)?,
        site(13, R::Parameter, Some(parameter))?,
        site(16, R::Expression, None)?,
        site(17, R::Expression, None)?,
    ])
}

fn axis(kind: NextGate) -> usize {
    match kind {
        NextGate::Fuel => 0,
        NextGate::CallDepth => 1,
        NextGate::ExpressionDepth => 2,
        NextGate::Storage => 3,
    }
}

fn interval(previous: u64, requested: u64) -> Option<FirstStop> {
    let bottom = previous.max(1);
    if requested <= bottom {
        return None;
    }
    Some(FirstStop {
        limits: (bottom, requested - 1),
    })
}

/// Source-specific terminal positions of the ten storage reservations that
/// change occupancy before a later cut. Root/seed growth and the initial local
/// reservation cut have no live carrier generation effect yet.
fn update_at_storage(
    index: usize,
    state: &mut TrapLifetimeBoundary,
    builder: &mut TrapBuilderCutState,
) {
    use TrapBuilderCutState as B;
    let mut start = 0;
    let mut retire = 0;
    match index {
        5 => state.held |= SEED_RESULT,
        9 => start = LEFT_FIELD,
        10 => start = X_FIELD,
        11 => {
            start = BUILDER;
            retire = LEFT_FIELD | X_FIELD;
            *builder = B::PartialMask3;
        }
        12 => *builder = B::AvailableMask3,
        13 => {
            state.held &= !SEED_RESULT;
            start = SEED_RESULT;
            retire = BUILDER;
            *builder = B::Transferred;
        }
        14 => {
            start = LOCAL;
            retire = SEED_RESULT;
        }
        15 => start = ASSIGNMENT,
        16 => retire = ASSIGNMENT,
        17 => start = ARGUMENT,
        18 => {
            state.held |= STEP_RESULT;
            start = PARAMETER;
            retire = ARGUMENT;
        }
        19 => start = LEFT,
        20 => start = RIGHT,
        _ => (),
    }
    state.live = (state.live & !retire) | start;
    state.seen |= start | state.held;
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    facts: &[ColorFreeFact],
    ordered: &OrderedNominal,
    cuts: &TrapCutLedger,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<TrapLiveCuts, ExecutionError> {
    let identity = require_sources(admitted, ordered, cuts)?;
    let attempt = admitted.attempt();
    cleanup.require_attempt(attempt)?;
    let build = (|| {
        let sites = source_sites(admitted, facts, ordered)?;
        require(attempt, cuts.rows.len() == CUT_COUNT)?;
        let mut rows = Vec::new();
        cleanup.reserve_allocation(1)?;
        attempt.reserve_vec(&mut rows, CUT_COUNT, cleanup)?;
        let mut boundary = TrapLifetimeBoundary::default();
        let mut builder = TrapBuilderCutState::NotReserved;
        let mut ceilings = [0; 4];
        let mut storage = 0;
        for (index, cut) in cuts.rows.iter().copied().enumerate() {
            attempt.work(1)?;
            let ceiling = &mut ceilings[axis(cut.kind)];
            rows.push(TrapLiveCut {
                index,
                cut,
                boundary,
                builder,
                first_stop: interval(*ceiling, cut.prospective),
            });
            *ceiling = (*ceiling).max(cut.prospective);
            if cut.kind == NextGate::Storage {
                update_at_storage(storage, &mut boundary, &mut builder);
                storage += 1;
            }
        }
        require(attempt, storage == STORAGE_COUNT)?;
        Ok(TrapLiveCuts {
            identity,
            sites,
            rows,
        })
    })();
    build.map_err(|error| attempt.fail(error))
}

fn storage_endpoints(
    attempt: &Attempt<'_>,
    ordered: &OrderedNominal,
    cuts: &[TrapCut],
) -> Result<[usize; STORAGE_COUNT], ExecutionError> {
    use TrapCutSite as S;
    let expected = [
        (0, S::ReserveFrame),
        (0, S::RootDriveGrowth),
        (1, S::ReserveLocal),
        (1, S::LetCommitGrowth),
        (1, S::LetOperandGrowth),
        (3, S::ReserveFrame),
        (4, S::ReturnOperandGrowth),
        (5, S::RecordRightGrowth),
        (5, S::RecordLeftGrowth),
        (6, S::ValuePublication),
        (7, S::ValuePublication),
        (5, S::ReserveRecordFields),
        (5, S::RecordPublication),
        (4, S::ReturnPublication),
        (1, S::LetPublication),
        (9, S::ValuePublication),
        (8, S::LookupFieldOwner),
        (12, S::ValuePublication),
        (13, S::ReserveFrame),
        (16, S::ValuePublication),
        (17, S::ValuePublication),
    ];
    let mut positions = [0; STORAGE_COUNT];
    let mut storage = 0;
    for (position, cut) in cuts.iter().enumerate() {
        attempt.work(1)?;
        let ordinal = usize::try_from(cut.ordinal).map_err(|_| mismatch())?;
        require(
            attempt,
            ordered.rows.get(ordinal).map(|row| row.operation) == Some(cut.operation),
        )?;
        if cut.kind == NextGate::Storage {
            require(
                attempt,
                expected.get(storage) == Some(&(cut.ordinal, cut.site)),
            )?;
            positions[storage] = position;
            storage += 1;
        }
    }
    require(attempt, storage == STORAGE_COUNT)?;
    Ok(positions)
}

/// The checker uses interval endpoints, independent of the producer's forward
/// transition fold. Builder after field retirement is still PARTIAL at its
/// final publication cut, then AVAILABLE at the distinct Return cut.
fn at_cut(
    attempt: &Attempt<'_>,
    position: usize,
    storage: &[usize; STORAGE_COUNT],
) -> Result<(TrapLifetimeBoundary, TrapBuilderCutState), ExecutionError> {
    use TrapBuilderCutState as B;
    let after = |index: usize| position > storage[index];
    let mut live = 0;
    let mut seen = 0;
    for (site, start, end) in [
        (SEED_RESULT, 13, Some(14)),
        (LEFT_FIELD, 9, Some(11)),
        (X_FIELD, 10, Some(11)),
        (BUILDER, 11, Some(13)),
        (LOCAL, 14, None),
        (ASSIGNMENT, 15, Some(16)),
        (ARGUMENT, 17, Some(18)),
        (PARAMETER, 18, None),
        (LEFT, 19, None),
        (RIGHT, 20, None),
    ] {
        attempt.work(1)?;
        if after(start) {
            seen |= site;
            if !end.is_some_and(after) {
                live |= site;
            }
        }
    }
    let mut held = 0;
    if after(5) {
        seen |= SEED_RESULT;
        if !after(13) {
            held |= SEED_RESULT;
        }
    }
    if after(18) {
        held |= STEP_RESULT;
        seen |= STEP_RESULT;
    }
    let builder = match (after(11), after(12), after(13)) {
        (_, _, true) => B::Transferred,
        (_, true, false) => B::AvailableMask3,
        (true, false, false) => B::PartialMask3,
        _ => B::NotReserved,
    };
    Ok((TrapLifetimeBoundary { held, live, seen }, builder))
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    facts: &[ColorFreeFact],
    ordered: &OrderedNominal,
    cuts: &TrapCutLedger,
    proposed: &TrapLiveCuts,
) -> Result<(), ExecutionError> {
    let identity = require_sources(admitted, ordered, cuts)?;
    if proposed.identity != identity {
        return Err(mismatch());
    }
    let attempt = admitted.attempt();
    let validate = || {
        require(
            attempt,
            proposed.sites == source_sites(admitted, facts, ordered)?,
        )?;
        require(
            attempt,
            proposed.rows.len() == CUT_COUNT && cuts.rows.len() == CUT_COUNT,
        )?;
        let storage = storage_endpoints(attempt, ordered, &cuts.rows)?;
        for (index, (actual, cut)) in proposed.rows.iter().zip(&cuts.rows).enumerate() {
            let (boundary, builder) = at_cut(attempt, index, &storage)?;
            // Derive the least permissible limit at this cut from the actual
            // preceding gates. A zero-growth lookup never raises that bound.
            let mut minimum = 1;
            for prior in &cuts.rows[..index] {
                attempt.work(1)?;
                if prior.kind == cut.kind {
                    minimum = minimum.max(prior.prospective);
                }
            }
            let expected = if minimum < cut.prospective {
                Some(FirstStop {
                    limits: (minimum, cut.prospective - 1),
                })
            } else {
                None
            };
            require(
                attempt,
                actual.index == index
                    && actual.cut == *cut
                    && actual.boundary == boundary
                    && actual.builder == builder
                    && actual.first_stop == expected,
            )?;
        }
        Ok(())
    };
    validate().map_err(|error| attempt.fail(error))
}

const NOMINAL_SITES: usize = SITE_COUNT + 1;
const NOMINAL_PAIRS: usize = 26;
const TRAP_OPERAND: u16 = 1 << SITE_COUNT;
const NOMINAL_MASK: u16 = (1 << NOMINAL_SITES) - 1;
const CARRIER_ROWS: u16 = 16;

/// Conditional fit of the selected nominal trap source path only. The
/// unexecuted Binary success and root delivery sites are outside this graph.
/// These colors cannot select carrier rows or establish full-plan coloring.
pub(super) struct TrapNominalInterference {
    identity: Identity,
    pub(super) sites: [Site; NOMINAL_SITES],
    /// Sorted pairs of canonical site positions.
    pub(super) edges: [(u16, u16); NOMINAL_PAIRS],
    pub(super) colors: [u16; NOMINAL_SITES],
}

fn graph_mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 nominal trap interference")
}

fn require_graph(attempt: &Attempt<'_>, predicate: bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if predicate {
        Ok(())
    } else {
        Err(graph_mismatch())
    }
}

fn graph_sources(
    admitted: &AdmittedAttempt<'_, '_>,
    ordered: &OrderedNominal,
    cuts: &TrapCutLedger,
    live: &TrapLiveCuts,
) -> Result<Identity, ExecutionError> {
    let identity = require_sources(admitted, ordered, cuts)?;
    if live.identity != identity {
        return Err(graph_mismatch());
    }
    Ok(identity)
}

fn with_trap_operand(
    attempt: &Attempt<'_>,
    ordered: &OrderedNominal,
    sites: [Site; SITE_COUNT],
) -> Result<[Site; NOMINAL_SITES], ExecutionError> {
    attempt.work(1)?;
    // The nominal occurrence checker binds ordinal 15 to the exact
    // original subtract. Its trap site follows its (absent) result site.
    let operation = ordered.rows.get(15).ok_or_else(graph_mismatch)?.operation;
    let trap = Site {
        key: ValueSite {
            operation,
            within_operation: 1,
        },
        role: SiteRole::TrapOperand,
        subject: operation,
    };
    let mut all = [trap; NOMINAL_SITES];
    all[..SITE_COUNT].copy_from_slice(&sites);
    Ok(all)
}

fn add_overlaps(
    attempt: &Attempt<'_>,
    pairs: &mut [u16; NOMINAL_SITES],
    mut occupied: u16,
) -> Result<(), ExecutionError> {
    require_graph(attempt, occupied & !NOMINAL_MASK == 0)?;
    while occupied != 0 {
        attempt.work(1)?;
        let site = occupied.trailing_zeros() as usize;
        occupied &= occupied - 1;
        pairs[site] |= occupied;
    }
    Ok(())
}

/// Collect occupancy before each cut and at the maximal intermediate
/// coexistences. The events between these maxima only convert an existing
/// hold into same-site ownership, write a value, or remove an occupied site.
fn nominal_overlap_masks(
    attempt: &Attempt<'_>,
    cuts: &TrapCutLedger,
    live: &TrapLiveCuts,
) -> Result<[u16; NOMINAL_SITES], ExecutionError> {
    use TrapCutSite as S;
    require_graph(
        attempt,
        live.rows.len() == CUT_COUNT && cuts.rows.len() == CUT_COUNT,
    )?;
    let mut pairs = [0; NOMINAL_SITES];
    for (index, (row, cut)) in live.rows.iter().zip(&cuts.rows).enumerate() {
        require_graph(attempt, row.index == index && row.cut == *cut)?;
        let active = row.boundary.held | row.boundary.live;
        add_overlaps(attempt, &mut pairs, active)?;
        let added = match (cut.ordinal, cut.site) {
            // FA6: builder reserve precedes both PARTIAL/VACATE pairs.
            (5, S::ReserveRecordFields) => BUILDER,
            // The seed call result is still available at local reserve,
            // then becomes terminal TRANSFERRED on the Move.
            (1, S::LetPublication) => LOCAL,
            // FA7-R1: enter starts the hold while the argument is still
            // available. The parameter reserve and Copy precede its vacancy.
            (13, S::ReserveFrame) => STEP_RESULT | PARAMETER,
            // The RHS publishes, and the trap operand is reserved before
            // the Binary's input vacancies or the step hold is abandoned.
            (17, S::ValuePublication) => RIGHT | TRAP_OPERAND,
            _ => 0,
        };
        if added != 0 {
            require_graph(attempt, active & added == 0)?;
            add_overlaps(attempt, &mut pairs, active | added)?;
        }
    }
    Ok(pairs)
}

/// Rank the small fixed inventory without allocating or hiding comparison
/// work inside a sort. Each result is its position in the symbolic inventory.
fn canonical_order(
    attempt: &Attempt<'_>,
    symbolic: &[Site; NOMINAL_SITES],
) -> Result<[usize; NOMINAL_SITES], ExecutionError> {
    let mut positions = [usize::MAX; NOMINAL_SITES];
    for (index, site) in symbolic.iter().enumerate() {
        let mut target = 0;
        for &other in symbolic {
            attempt.work(1)?;
            if other.key < site.key {
                target += 1;
            }
        }
        require_graph(attempt, positions[target] == usize::MAX)?;
        positions[target] = index;
    }
    Ok(positions)
}

pub(super) fn build_nominal_interference(
    admitted: &AdmittedAttempt<'_, '_>,
    ordered: &OrderedNominal,
    cuts: &TrapCutLedger,
    live: &TrapLiveCuts,
) -> Result<TrapNominalInterference, ExecutionError> {
    let identity = graph_sources(admitted, ordered, cuts, live)?;
    let attempt = admitted.attempt();
    let result = (|| {
        let symbolic = with_trap_operand(attempt, ordered, live.sites)?;
        let pairs = nominal_overlap_masks(attempt, cuts, live)?;
        let order = canonical_order(attempt, &symbolic)?;
        let sites = order.map(|index| symbolic[index]);
        let mut edges = [(0, 0); NOMINAL_PAIRS];
        let mut count = 0;
        let mut unavailable = [0u16; NOMINAL_SITES];
        let mut colors = [0u16; NOMINAL_SITES];
        for (left, &a) in order.iter().enumerate() {
            attempt.work(1)?;
            let chosen = unavailable[left].trailing_ones() as u16;
            require_graph(attempt, chosen < CARRIER_ROWS)?;
            colors[left] = chosen;
            for (right, &b) in order.iter().enumerate().skip(left + 1) {
                attempt.work(1)?;
                if pairs[a.min(b)] & (1u16 << a.max(b)) != 0 {
                    *edges.get_mut(count).ok_or_else(graph_mismatch)? = (left as u16, right as u16);
                    count += 1;
                    unavailable[right] |= 1u16 << chosen;
                }
            }
        }
        require_graph(attempt, count == NOMINAL_PAIRS)?;
        Ok(TrapNominalInterference {
            identity,
            sites,
            edges,
            colors,
        })
    })();
    result.map_err(|error| attempt.fail(error))
}

/// Endpoints name source-relative phases, not physical event/generated
/// indices. The final marker bounds the comparison of intervals retained at
/// terminal and does not retire those generations.
fn nominal_intervals(storage: &[usize; STORAGE_COUNT]) -> [(usize, usize); NOMINAL_SITES] {
    let time = |gate: usize, phase| 8 * storage[gate] + phase;
    let terminal = 8 * CUT_COUNT;
    [
        // Seed hold converts without a gap at the Return-owned reserve.
        (time(5, 1), time(14, 2)),
        // Consume FA6 field children in written pre-drain Copy/vacancy order.
        (time(9, 1), time(11, 3)),
        (time(10, 1), time(11, 5)),
        (time(11, 1), time(13, 2)),
        (time(14, 1), terminal),
        (time(15, 1), time(16, 2)),
        (time(17, 1), time(18, 3)),
        // Step hold persists through the trap and never materializes.
        (time(18, 1), time(20, 6)),
        (time(18, 2), terminal),
        (time(19, 1), time(20, 5)),
        (time(20, 1), time(20, 4)),
        (time(20, 2), terminal),
    ]
}

/// Reconstruct every intersecting site pair from original-source lifetimes,
/// including those wholly between cuts. Check the coloring independently of
/// the occupancy fold and bitset greedy choice in the proposal builder.
pub(super) fn validate_nominal_interference(
    admitted: &AdmittedAttempt<'_, '_>,
    facts: &[ColorFreeFact],
    ordered: &OrderedNominal,
    cuts: &TrapCutLedger,
    live: &TrapLiveCuts,
    graph: &TrapNominalInterference,
) -> Result<(), ExecutionError> {
    let identity = graph_sources(admitted, ordered, cuts, live)?;
    if graph.identity != identity {
        return Err(graph_mismatch());
    }
    let attempt = admitted.attempt();
    let validate = || {
        require_graph(attempt, cuts.rows.len() == CUT_COUNT)?;
        let sites = source_sites(admitted, facts, ordered)?;
        let symbolic = with_trap_operand(attempt, ordered, sites)?;
        let mut order = [0; NOMINAL_SITES];
        for (index, (output, site)) in order.iter_mut().zip(&graph.sites).enumerate() {
            require_graph(attempt, index == 0 || graph.sites[index - 1].key < site.key)?;
            let mut original = None;
            for (ordinal, candidate) in symbolic.iter().enumerate() {
                attempt.work(1)?;
                if candidate == site {
                    require_graph(attempt, original.replace(ordinal).is_none())?;
                }
            }
            *output = original.ok_or_else(graph_mismatch)?;
        }
        let storage = storage_endpoints(attempt, ordered, &cuts.rows)?;
        let intervals = nominal_intervals(&storage);
        let mut remaining = graph.edges.iter();
        for (left, &a) in order.iter().enumerate() {
            let (start, end) = intervals[a];
            for (right, &b) in order.iter().enumerate().skip(left + 1) {
                attempt.work(1)?;
                let (other_start, other_end) = intervals[b];
                if start < other_end && other_start < end {
                    require_graph(
                        attempt,
                        remaining.next() == Some(&(left as u16, right as u16)),
                    )?;
                }
            }
        }
        require_graph(attempt, remaining.next().is_none())?;

        // The intervals also supply the coloring oracle. Every smaller color
        // must collide with a predecessor; the chosen one must not.
        for (index, (&color, &site)) in graph.colors.iter().zip(&order).enumerate() {
            require_graph(attempt, color < CARRIER_ROWS)?;
            let (start, end) = intervals[site];
            for candidate in 0..=color {
                let mut collision = false;
                for (prior, &previous) in order[..index].iter().enumerate() {
                    attempt.work(1)?;
                    let (prior_start, prior_end) = intervals[previous];
                    if graph.colors[prior] == candidate && start < prior_end && prior_start < end {
                        collision = true;
                        break;
                    }
                }
                require_graph(attempt, collision == (candidate < color))?;
            }
        }
        Ok(())
    };
    validate().map_err(|error| attempt.fail(error))
}
