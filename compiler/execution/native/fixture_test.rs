//! Test-only original-fixture preparation and structural reconciliation.
//!
//! This is deliberately *not* the EV2 dynamic/geometry proof and grants no
//! emission or execution authority. The same immutable bytes that pass the
//! hash check are the bytes sent to ordinary Bowfin approval.
#![allow(dead_code)] // Support is consumed by the N1 integration driver once available.

#[path = "../../tests/bed_038_n1_data/cases.rs"]
mod cases;
#[path = "../../tests/bed_038_n1_data/controls.rs"]
mod controls;
#[path = "../../tests/bed_038_n1_data/ledger.rs"]
mod ledger;
#[allow(unused_imports)] // Exposed only to the private N1 test driver.
pub(crate) use cases::{Boundary, Case, Controls};

use super::super::{CheckedExecutable, ExecutionError};
use super::fixture::Fixture;
use crate::{
    hir::FunctionId,
    mir::{BasicBlockId, OriginKind},
};

fn fail() -> ExecutionError {
    ExecutionError::integrity("N1 fixture or structural ledger mismatch")
}

/// Independently enumerate the original approved MIR control edges. This
/// fixture control does not grant a plan seal or prove any dynamic edge.
fn edge_table_matches_original(plan: &super::plan::NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::EdgeKind;
    use crate::mir::Terminator;
    super::validate::structural(plan)?;
    if plan.edges.len() > 18 {
        return Err(fail());
    }
    let contract = super::admit::admit(plan.fixture, plan.root)?;
    let mut position = 0_usize;
    for &function in contract.functions() {
        let original = plan.executable.function(function)?;
        for (source, block) in original.blocks() {
            let mut next = |target, kind| -> Result<(), ExecutionError> {
                let edge = plan.edges.get(position).ok_or_else(fail)?;
                if edge.id as usize != position
                    || edge.function != function
                    || edge.source != source
                    || edge.target != target
                    || edge.kind != kind
                {
                    return Err(fail());
                }
                position = position.checked_add(1).ok_or_else(fail)?;
                Ok(())
            };
            match block.terminator() {
                Terminator::Goto { target } => next(*target, EdgeKind::Goto)?,
                Terminator::Branch {
                    then_target,
                    else_target,
                    ..
                } => {
                    next(*then_target, EdgeKind::BranchTrue)?;
                    next(*else_target, EdgeKind::BranchFalse)?;
                }
                Terminator::Return { .. } => (),
                _ => return Err(fail()),
            }
        }
    }
    if position != plan.edges.len() {
        return Err(fail());
    }
    Ok(())
}

/// Bind a requested comparison to one exact independently enumerated ledger
/// row. A caller-supplied lookalike or changed expectation is not authority.
fn ledger_case_work_remaining(
    case: Case,
    limits: super::super::machine::conformance::ComparisonLimits,
) -> Result<usize, super::super::machine::conformance::Incomplete> {
    use super::super::machine::conformance::Incomplete;
    if !ledger::NOMINAL.iter().any(|row| row.root == case.root) {
        return Err(Incomplete::Authority);
    }
    let rows = cases::rows(case.root).ok_or(Incomplete::Allocation)?;
    let bytes = rows
        .capacity()
        .checked_mul(std::mem::size_of::<Case>())
        .ok_or(Incomplete::Work)?;
    if bytes > limits.storage {
        return Err(Incomplete::UncoveredState);
    }
    let remaining = limits
        .work
        .checked_sub(rows.len())
        .ok_or(Incomplete::Work)?;
    let fixed_count = rows.iter().filter(|row| **row == case).count();
    let focused_control = case == cases::fa4_wide_719_control();
    if !((fixed_count == 1 && !focused_control) || (fixed_count == 0 && focused_control)) {
        return Err(Incomplete::Authority);
    }
    Ok(remaining)
}

/// A sealed view must still belong to this exact retained fixture approval and
/// contract. Digest, product, plan, toolchain and run associations remain
/// independently established by the view constructor and evidence driver.
fn ledger_association(
    fixture: &FixtureApproval,
    contract: &super::super::contract::Contract<'_>,
    view: &super::view::ValidatedExecutionView<'_, '_>,
    root: u32,
) -> Result<(), super::super::machine::conformance::Incomplete> {
    use super::super::machine::conformance::Incomplete;
    if !std::ptr::eq(contract.executable, fixture.executable())
        || contract.entry().0 != root as usize
        || view.root() != root
        || !view.matches_contract(contract)
    {
        return Err(Incomplete::Authority);
    }
    Ok(())
}

/// Compare only a locally sealed view's actual outcome and explicitly
/// required retained values with this independently authored fixture ledger.
/// `Ok(true)` is a *partial* match: it does not prove the ordered event, cut,
/// queue, origin, accounting, or complete-census ledger. The matrix driver
/// must reconcile those independently before reporting an overall match.
/// Association, framing, nonce and engine-local validity are prerequisites
/// already established by the only constructors of `ValidatedExecutionView`.
pub(crate) fn compare_outcome_and_retained_state_with_ledger(
    fixture: &FixtureApproval,
    contract: &super::super::contract::Contract<'_>,
    case: Case,
    view: &super::view::ValidatedExecutionView<'_, '_>,
    limits: super::super::machine::conformance::ComparisonLimits,
) -> Result<bool, super::super::machine::conformance::Incomplete> {
    use super::super::machine::conformance::Incomplete;
    use super::view::{Atom, FactKind};
    let mut remaining = ledger_case_work_remaining(case, limits)?;
    if case.boundary != Boundary::Semantic {
        return Err(Incomplete::Admission);
    }
    let nominal = ledger::NOMINAL
        .iter()
        .find(|row| row.root == case.root)
        .ok_or(Incomplete::Authority)?;
    ledger_association(fixture, contract, view, nominal.function_id)?;
    let actual_limits = view.limits();
    if actual_limits.fuel != case.controls.fuel
        || actual_limits.storage != case.controls.logical_storage
        || actual_limits.call_depth != case.controls.call_depth
        || actual_limits.expression_depth != case.controls.expression_depth
    {
        return Err(Incomplete::Admission);
    }
    let facts = view.facts();
    if facts.len() > limits.records {
        return Err(Incomplete::Records);
    }
    let mut outcome = None;
    for fact in facts {
        remaining = remaining.checked_sub(1).ok_or(Incomplete::Work)?;
        if fact.kind == FactKind::Outcome {
            if outcome.replace(fact.atoms).is_some() {
                return Err(Incomplete::InvalidState);
            }
        }
    }
    let Some(
        [_, _, _, _, Atom::Exact(primary), result, Atom::Exact(range), Atom::Exact(low), Atom::Exact(high)],
    ) = outcome
    else {
        return Err(Incomplete::InvalidState);
    };
    let expected_primary = match case.primary {
        ledger::Outcome::ReturnState { .. } | ledger::Outcome::ReturnBool(_) => 2,
        ledger::Outcome::RangeTrap(_) => 3,
        ledger::Outcome::FuelLimit => 4,
        ledger::Outcome::CallDepthLimit => 5,
        ledger::Outcome::ExpressionDepthLimit => 6,
        ledger::Outcome::WorkingStorageLimit => 7,
        ledger::Outcome::InvalidLimit => return Err(Incomplete::Admission),
    };
    if *primary != expected_primary {
        return Ok(false);
    }
    if let ledger::Outcome::RangeTrap(value) = case.primary {
        let (expected_range, _) = case.expected_trap().ok_or(Incomplete::InvalidState)?;
        let bits = value as u128;
        // A checked-range identity mismatch is structural, not a value
        // disagreement. A locally invalid trace must never become Different.
        if *range != u64::from(expected_range) {
            return Err(Incomplete::InvalidState);
        }
        if *low != bits as u64 || *high != (bits >> 64) as u64 {
            return Ok(false);
        }
    }
    let delivered = match case.primary {
        ledger::Outcome::ReturnBool(value) => Some((
            1_u16,
            0xffff_fffe_u32,
            0_u64,
            if value { 1 } else { 0 },
            0_u64,
        )),
        ledger::Outcome::ReturnState { x, left } => {
            Some((3, 0x8000_0000, 3, x as u64, left as u64))
        }
        _ => None,
    };
    match (delivered, result) {
        (None, Atom::Exact(0)) => (),
        (
            Some((kind, nominal_type, expected_mask, expected_low, expected_high)),
            Atom::Slot(delivery),
        ) => {
            if delivery.role != 7
                || delivery.kind != kind
                || delivery.nominal_type != nominal_type
                || delivery.owner_function != nominal.function_id
            {
                return Err(Incomplete::InvalidState);
            }
            let mut found = None;
            for fact in facts {
                remaining = remaining.checked_sub(1).ok_or(Incomplete::Work)?;
                if fact.kind != FactKind::FinalCensus {
                    continue;
                }
                if let [_, _, _, _, Atom::Exact(1), Atom::Slot(slot), Atom::Exact(state), Atom::Exact(mask), Atom::Exact(low), Atom::Exact(high)] =
                    fact.atoms
                {
                    if slot == delivery {
                        if found.replace((*state, *mask, *low, *high)).is_some() {
                            return Err(Incomplete::InvalidState);
                        }
                    }
                }
            }
            let (state, mask, low, high) = found.ok_or(Incomplete::InvalidState)?;
            if state != 3 || mask != expected_mask {
                return Err(Incomplete::InvalidState);
            }
            if (low, high) != (expected_low, expected_high) {
                return Ok(false);
            }
        }
        (None, _) | (Some(_), _) => return Err(Incomplete::InvalidState),
    }
    if let Some((expected_x, expected_left)) = case.required_retained_state {
        let mut found = None;
        for fact in facts {
            remaining = remaining.checked_sub(1).ok_or(Incomplete::Work)?;
            if fact.kind != FactKind::FinalCensus {
                continue;
            }
            if let [_, _, _, _, Atom::Exact(1), Atom::Slot(slot), Atom::Exact(state), Atom::Exact(mask), Atom::Exact(low), Atom::Exact(high)] =
                fact.atoms
            {
                if slot.owner_function == nominal.function_id
                    && slot.role == 2
                    && slot.kind == 3
                    && slot.nominal_type == 0x8000_0000
                {
                    if found.replace((*state, *mask, *low, *high)).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
            }
        }
        match found {
            Some((3, 3, low, high)) if low == expected_x as u64 && high == expected_left as u64 => {
                ()
            }
            Some((3, 3, _, _)) | None => return Ok(false),
            Some(_) => return Err(Incomplete::InvalidState),
        }
    }
    Ok(true)
}

/// Compare only EV2's independently specified nominal occurrence census with
/// a sealed view. The event count is a ceiling, never an event-generation
/// target. This partial check cannot establish ordering, cuts' quantities,
/// actual slot values, origins, or complete semantic correspondence.
pub(crate) fn compare_nominal_census_with_ledger(
    fixture: &FixtureApproval,
    contract: &super::super::contract::Contract<'_>,
    case: Case,
    view: &super::view::ValidatedExecutionView<'_, '_>,
    limits: super::super::machine::conformance::ComparisonLimits,
) -> Result<bool, super::super::machine::conformance::Incomplete> {
    use super::super::machine::conformance::Incomplete;
    use super::view::{Atom, FactKind};
    let mut remaining = ledger_case_work_remaining(case, limits)?;
    let nominal = ledger::NOMINAL
        .iter()
        .find(|row| row.root == case.root)
        .ok_or(Incomplete::Authority)?;
    if case.boundary != Boundary::Semantic
        || case.primary != nominal.outcome
        || case.controls.fuel != nominal.fuel
        || case.controls.logical_storage != nominal.logical_storage
        || case.controls.call_depth != 2
        || case.controls.expression_depth != 2
        || case.controls.slots != ledger::SLOT_CAPACITY
        || case.controls.events != ledger::EVENT_CAPACITY
    {
        return Err(Incomplete::Admission);
    }
    ledger_association(fixture, contract, view, nominal.function_id)?;
    let actual_limits = view.limits();
    if actual_limits.fuel != case.controls.fuel
        || actual_limits.storage != case.controls.logical_storage
        || actual_limits.call_depth != case.controls.call_depth
        || actual_limits.expression_depth != case.controls.expression_depth
    {
        return Err(Incomplete::Admission);
    }
    let facts = view.facts();
    if facts.len() > limits.records {
        return Err(Incomplete::Records);
    }
    let (mut reached, mut cuts, mut generations, mut event_count) = (0_u32, 0_u32, 0_u32, 0_u32);
    let mut final_accounting = None;
    for fact in facts {
        remaining = remaining.checked_sub(1).ok_or(Incomplete::Work)?;
        match fact.kind {
            FactKind::Outcome | FactKind::Origin => continue,
            FactKind::FinalCensus => {
                if let [_, _, _, _, Atom::Exact(0), Atom::Exact(_), Atom::Exact(_), Atom::Exact(fuel), Atom::Exact(storage), Atom::Exact(call_depth), Atom::Exact(expression_depth)] =
                    fact.atoms
                {
                    if final_accounting
                        .replace((*fuel, *storage, *call_depth, *expression_depth))
                        .is_some()
                    {
                        return Err(Incomplete::InvalidState);
                    }
                }
                continue;
            }
            _ => event_count = event_count.checked_add(1).ok_or(Incomplete::Work)?,
        }
        match fact.kind {
            FactKind::WorkReached => reached = reached.checked_add(1).ok_or(Incomplete::Work)?,
            FactKind::Cut => cuts = cuts.checked_add(1).ok_or(Incomplete::Work)?,
            FactKind::SlotWrite => {
                let [_, _, _, _, Atom::Slot(_), Atom::Exact(action), ..] = fact.atoms else {
                    return Err(Incomplete::InvalidState);
                };
                if *action == 1 {
                    generations = generations.checked_add(1).ok_or(Incomplete::Work)?;
                }
            }
            _ => (),
        }
    }
    let (fuel, storage, call_depth, expression_depth) =
        final_accounting.ok_or(Incomplete::InvalidState)?;
    Ok(reached == nominal.reached
        && cuts == nominal.cuts
        && generations == nominal.generations
        && event_count <= nominal.event_bound
        && event_count <= ledger::EVENT_ENVELOPE
        && fuel == nominal.fuel
        && storage == nominal.logical_storage
        && call_depth == u64::from(nominal.call_depth)
        && expression_depth == u64::from(nominal.expression_depth))
}

/// Check one explicitly fixed FA4 endpoint against an already independently
/// sealed view. This is not a local replay proof: cuts, ordering, depth kinds,
/// stop suffixes, association, and per-engine custody must have been validated
/// before a view can exist. A wrong depth is malformed, never Different.
pub(crate) fn check_fa4_focused_depth_against_ledger(
    fixture: &FixtureApproval,
    contract: &super::super::contract::Contract<'_>,
    case: Case,
    view: &super::view::ValidatedExecutionView<'_, '_>,
    limits: super::super::machine::conformance::ComparisonLimits,
) -> Result<(), super::super::machine::conformance::Incomplete> {
    use super::super::machine::conformance::Incomplete;
    use super::view::{Atom, FactKind};
    let mut remaining = ledger_case_work_remaining(case, limits)?;
    let expected = case
        .focused_depth_expectation()
        .ok_or(Incomplete::Admission)?;
    let nominal = ledger::NOMINAL
        .iter()
        .find(|row| row.root == case.root)
        .ok_or(Incomplete::Authority)?;
    ledger_association(fixture, contract, view, nominal.function_id)?;
    let actual_limits = view.limits();
    if actual_limits.fuel != case.controls.fuel
        || actual_limits.storage != case.controls.logical_storage
        || actual_limits.call_depth != case.controls.call_depth
        || actual_limits.expression_depth != case.controls.expression_depth
    {
        return Err(Incomplete::Admission);
    }
    if view.facts().len() > limits.records {
        return Err(Incomplete::Records);
    }
    let mut depth = None;
    for fact in view.facts() {
        remaining = remaining.checked_sub(1).ok_or(Incomplete::Work)?;
        if fact.kind != FactKind::FinalCensus {
            continue;
        }
        match fact.atoms {
            [_, _, _, _, Atom::Exact(0), Atom::Exact(_), Atom::Exact(_), Atom::Exact(_), Atom::Exact(_), Atom::Exact(call), Atom::Exact(expression)] => {
                if depth.replace((*call, *expression)).is_some() {
                    return Err(Incomplete::InvalidState);
                }
            }
            [_, _, _, _, Atom::Exact(1), Atom::Slot(_), Atom::Exact(_), Atom::Exact(_), Atom::Exact(_), Atom::Exact(_)] => {
                ()
            }
            _ => return Err(Incomplete::InvalidState),
        }
    }
    match depth {
        Some((call, expression))
            if call == u64::from(expected.call) && expression == u64::from(expected.expression) =>
        {
            Ok(())
        }
        _ => Err(Incomplete::InvalidState),
    }
}

/// Reconcile the actual sealed view's failed cut and terminal stop with the
/// fixed one-dimensional limit row. This is only a partial structural ledger
/// check: the caller must first validate the view locally and reconcile its
/// actual primary with the row, then still check complete ordering, operands,
/// slots, origins, queues and the remaining accounting independently.
pub(crate) fn check_limit_cut_against_ledger(
    fixture: &FixtureApproval,
    contract: &super::super::contract::Contract<'_>,
    case: Case,
    view: &super::view::ValidatedExecutionView<'_, '_>,
    limits: super::super::machine::conformance::ComparisonLimits,
) -> Result<(), super::super::machine::conformance::Incomplete> {
    use super::super::machine::conformance::Incomplete;
    use super::view::{Atom, FactKind};
    let mut remaining = ledger_case_work_remaining(case, limits)?;
    if case.boundary != Boundary::Semantic {
        return Err(Incomplete::Admission);
    }
    let nominal = ledger::NOMINAL
        .iter()
        .find(|row| row.root == case.root)
        .ok_or(Incomplete::Authority)?;
    ledger_association(fixture, contract, view, nominal.function_id)?;
    let selected = view.limits();
    if selected.fuel != case.controls.fuel
        || selected.storage != case.controls.logical_storage
        || selected.call_depth != case.controls.call_depth
        || selected.expression_depth != case.controls.expression_depth
    {
        return Err(Incomplete::Admission);
    }
    let facts = view.facts();
    if facts.len() > limits.records {
        return Err(Incomplete::Records);
    }
    let expected_kind = match case.primary {
        ledger::Outcome::FuelLimit => Some(1_u64),
        ledger::Outcome::CallDepthLimit => Some(2_u64),
        ledger::Outcome::ExpressionDepthLimit => Some(3_u64),
        ledger::Outcome::WorkingStorageLimit => Some(4_u64),
        ledger::Outcome::ReturnState { .. }
        | ledger::Outcome::ReturnBool(_)
        | ledger::Outcome::RangeTrap(_) => None,
        ledger::Outcome::InvalidLimit => return Err(Incomplete::Admission),
    };
    let mut failed = None;
    let mut stopped = None;
    for fact in facts {
        remaining = remaining.checked_sub(1).ok_or(Incomplete::Work)?;
        match fact.kind {
            FactKind::Cut => {
                let [Atom::Exact(function), Atom::Exact(block), Atom::Exact(operation), Atom::Activation(activation), Atom::Exact(kind), Atom::Exact(before), Atom::Exact(after)] =
                    fact.atoms
                else {
                    return Err(Incomplete::InvalidState);
                };
                if failed.is_some() {
                    return Err(Incomplete::InvalidState);
                }
                let limit = match *kind {
                    1 => case.controls.fuel,
                    2 => u64::from(case.controls.call_depth),
                    3 => u64::from(case.controls.expression_depth),
                    4 => case.controls.logical_storage,
                    _ => return Err(Incomplete::InvalidState),
                };
                if *before > limit {
                    return Err(Incomplete::InvalidState);
                }
                if *after > limit {
                    failed = Some((
                        *function,
                        *block,
                        *operation,
                        *activation,
                        *kind,
                        *before,
                        *after,
                    ));
                }
            }
            FactKind::LimitStop => {
                let [Atom::Exact(function), Atom::Exact(block), Atom::Exact(operation), Atom::Activation(activation), Atom::Exact(kind), Atom::Exact(before), Atom::Exact(after)] =
                    fact.atoms
                else {
                    return Err(Incomplete::InvalidState);
                };
                let actual = (
                    *function,
                    *block,
                    *operation,
                    *activation,
                    *kind,
                    *before,
                    *after,
                );
                if failed != Some(actual) || stopped.replace(actual).is_some() {
                    return Err(Incomplete::InvalidState);
                }
            }
            _ => (),
        }
    }
    match (expected_kind, failed, stopped) {
        (None, None, None) => Ok(()),
        (
            Some(kind),
            Some((function, block, operation, activation, actual_kind, before, after)),
            Some(stop),
        ) => {
            if kind != actual_kind
                || stop
                    != (
                        function,
                        block,
                        operation,
                        activation,
                        actual_kind,
                        before,
                        after,
                    )
            {
                return Err(Incomplete::InvalidState);
            }
            let expected_after = match kind {
                1 => case
                    .controls
                    .fuel
                    .checked_add(1)
                    .ok_or(Incomplete::InvalidState)?,
                2 => u64::from(case.controls.call_depth)
                    .checked_add(1)
                    .ok_or(Incomplete::InvalidState)?,
                3 => u64::from(case.controls.expression_depth)
                    .checked_add(1)
                    .ok_or(Incomplete::InvalidState)?,
                4 if case == cases::fa4_wide_719_control() => 720,
                4 => nominal.logical_storage,
                _ => return Err(Incomplete::InvalidState),
            };
            if after != expected_after
                || before >= after
                || (kind == 1 && before != case.controls.fuel)
                || (kind == 2 && before != u64::from(case.controls.call_depth))
                || (kind == 3 && before != u64::from(case.controls.expression_depth))
                || (kind == 4 && case == cases::fa4_wide_719_control() && before != 632)
                || (kind == 4
                    && case.root == "wide_trap"
                    && case.controls.logical_storage == 951
                    && before != ledger::WIDE_951_LEFT_STORAGE)
            {
                return Err(Incomplete::InvalidState);
            }
            Ok(())
        }
        _ => Err(Incomplete::InvalidState),
    }
}

/// Reconcile each actual sealed origin with the independently inspected
/// frozen source spans. This is a partial identity check, not proof that all
/// required operations or events have been observed in their proper order.
pub(crate) fn check_origins_against_ledger(
    fixture: &FixtureApproval,
    contract: &super::super::contract::Contract<'_>,
    case: Case,
    view: &super::view::ValidatedExecutionView<'_, '_>,
    limits: super::super::machine::conformance::ComparisonLimits,
) -> Result<(), super::super::machine::conformance::Incomplete> {
    use super::super::machine::conformance::Incomplete;
    use super::view::{Atom, FactKind};
    let mut remaining = ledger_case_work_remaining(case, limits)?;
    if case.boundary != Boundary::Semantic {
        return Err(Incomplete::Admission);
    }
    let nominal = ledger::NOMINAL
        .iter()
        .find(|row| row.root == case.root)
        .ok_or(Incomplete::Authority)?;
    ledger_association(fixture, contract, view, nominal.function_id)?;
    let selected = view.limits();
    if selected.fuel != case.controls.fuel
        || selected.storage != case.controls.logical_storage
        || selected.call_depth != case.controls.call_depth
        || selected.expression_depth != case.controls.expression_depth
    {
        return Err(Incomplete::Admission);
    }
    let facts = view.facts();
    if facts.len() > limits.records {
        return Err(Incomplete::Records);
    }
    let mut observed = 0_usize;
    for fact in facts {
        remaining = remaining.checked_sub(1).ok_or(Incomplete::Work)?;
        if fact.kind != FactKind::Origin {
            continue;
        }
        let [Atom::Exact(function), Atom::Exact(block), Atom::Exact(_), Atom::Activation(_), Atom::Exact(tag), Atom::Exact(line), Atom::Exact(column), Atom::Exact(start), Atom::Exact(end)] =
            fact.atoms
        else {
            return Err(Incomplete::InvalidState);
        };
        observed = observed.checked_add(1).ok_or(Incomplete::Work)?;
        let function_id = u32::try_from(*function).map_err(|_| Incomplete::InvalidState)?;
        let block_id = u32::try_from(*block).map_err(|_| Incomplete::InvalidState)?;
        remaining = remaining
            .checked_sub(nominal.closure.len())
            .ok_or(Incomplete::Work)?;
        if !nominal.closure.contains(&function_id) {
            return Err(Incomplete::InvalidState);
        }
        let expected = if *tag == 1 {
            remaining = remaining
                .checked_sub(ledger::FUNCTION_ORIGINS.len())
                .ok_or(Incomplete::Work)?;
            let row = ledger::FUNCTION_ORIGINS
                .iter()
                .find(|row| row.function == function_id)
                .ok_or(Incomplete::InvalidState)?;
            (1_u64, row.line, row.column, row.byte_start, row.byte_end)
        } else {
            remaining = remaining
                .checked_sub(ledger::ORIGINS.len())
                .ok_or(Incomplete::Work)?;
            let row = ledger::ORIGINS
                .iter()
                .find(|row| row.function == function_id && row.block == block_id)
                .ok_or(Incomplete::InvalidState)?;
            let expected_tag = match row.kind {
                "Statement" => 2,
                "If" => 3,
                "While" => 4,
                _ => return Err(Incomplete::InvalidState),
            };
            (
                expected_tag,
                row.line,
                row.column,
                row.byte_start,
                row.byte_end,
            )
        };
        if (*tag, *line, *column, *start, *end)
            != (
                expected.0,
                u64::from(expected.1),
                u64::from(expected.2),
                u64::from(expected.3),
                u64::from(expected.4),
            )
        {
            return Err(Incomplete::InvalidState);
        }
    }
    if observed == 0 {
        return Err(Incomplete::InvalidState);
    }
    Ok(())
}

/// Independently check FA3's selected `short` linkage against this actual
/// invocation's sealed facts and the retained approved original plan. This
/// never constructs a view, substitutes a peer's evidence, or authorizes entry.
/// The engine-local replay remains the first and authoritative guard.
pub(super) fn check_short_linkage_against_ledger(
    fixture: &FixtureApproval,
    contract: &super::super::contract::Contract<'_>,
    validated: &super::plan::ValidatedPlan<'_, '_>,
    case: Case,
    view: &super::view::ValidatedExecutionView<'_, '_>,
    limits: super::super::machine::conformance::ComparisonLimits,
) -> Result<(), super::super::machine::conformance::Incomplete> {
    use super::super::machine::conformance::Incomplete;
    use super::plan::PlanRole;
    use super::view::{Atom, FactKind};
    use crate::{ast::BinaryOp, hir::ExprKind};
    let mut remaining = ledger_case_work_remaining(case, limits)?;
    if case.boundary != Boundary::Semantic || case.root != "short" {
        return Err(Incomplete::Admission);
    }
    let normal = match case.primary {
        ledger::Outcome::ReturnBool(false) if case.controls.fuel == 4 => true,
        ledger::Outcome::FuelLimit if case.controls.fuel == 3 => false,
        _ => return Err(Incomplete::Admission),
    };
    let plan = validated.plan();
    if !std::ptr::eq(plan.fixture, &fixture.fixture)
        || !std::ptr::eq(contract.executable, fixture.executable())
        || plan.root != contract.entry()
        || plan.root.0 != 4
        || !view.matches_contract(contract)
        || view.root() != 4
    {
        return Err(Incomplete::Authority);
    }
    let selected = view.limits();
    if selected.fuel != case.controls.fuel
        || selected.storage != case.controls.logical_storage
        || selected.call_depth != case.controls.call_depth
        || selected.expression_depth != case.controls.expression_depth
    {
        return Err(Incomplete::Admission);
    }
    let facts = view.facts();
    if facts.len() > limits.records {
        return Err(Incomplete::Records);
    }
    let scan_work = plan
        .operations
        .len()
        .checked_mul(3)
        .ok_or(Incomplete::Work)?;
    remaining = remaining.checked_sub(scan_work).ok_or(Incomplete::Work)?;
    let entry = plan
        .operations
        .iter()
        .position(|op| op.function == plan.root && op.role == PlanRole::Entry)
        .ok_or(Incomplete::InvalidState)?;
    let ret = plan
        .operations
        .iter()
        .position(|op| op.function == plan.root && op.role == PlanRole::Terminator)
        .ok_or(Incomplete::InvalidState)?;
    let and = plan
        .operations
        .iter()
        .position(|op| {
            op.function == plan.root
                && matches!(
                    op.expression.as_ref().map(|expr| &expr.kind),
                    Some(ExprKind::Binary {
                        op: BinaryOp::And,
                        ..
                    })
                )
        })
        .ok_or(Incomplete::InvalidState)?;
    let children = &plan.operations[and].children;
    if children.len() != 2 {
        return Err(Incomplete::InvalidState);
    }
    let (lhs, rhs) = (children[0], children[1]);
    if !matches!(
        plan.operations
            .get(lhs)
            .and_then(|op| op.expression.as_ref())
            .map(|expr| &expr.kind),
        Some(ExprKind::BoolLiteral(false))
    ) || !matches!(
        plan.operations
            .get(rhs)
            .and_then(|op| op.expression.as_ref())
            .map(|expr| &expr.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::Equal,
            ..
        })
    ) {
        return Err(Incomplete::InvalidState);
    }
    let expected_operations = [entry, ret, and, lhs];
    let expected_ordinals = [u16::MAX, u16::MAX, 0, ledger::SHORT_LEFT_ORDINAL];
    let expected_arities = [0_u16, 0, 1, ledger::SHORT_AND_ARITY];
    let expected_parents = [None, Some(0_usize), Some(1), Some(2)];
    let expected_producers = [u32::MAX as u64, entry as u64, ret as u64, and as u64];
    let mut work = [0_u32; 4];
    let mut reached = 0_usize;
    let mut activation = None;
    let mut short_records = 0_usize;
    for fact in facts {
        remaining = remaining.checked_sub(1).ok_or(Incomplete::Work)?;
        match fact.kind {
            FactKind::WorkReached => {
                let [Atom::Exact(function), Atom::Exact(block), Atom::Exact(operation), Atom::Activation(current), Atom::Work(id), Atom::Work(parent), Atom::Exact(ordinal), Atom::Exact(arity), Atom::Exact(continuation), Atom::Exact(producer)] =
                    fact.atoms
                else {
                    return Err(Incomplete::InvalidState);
                };
                if reached >= expected_operations.len() || *id == 0 || (reached != 0 && *id <= work[reached - 1])
                    || *function != 4 || *operation != expected_operations[reached] as u64
                    || *block != plan.operations[expected_operations[reached]].block.0 as u64
                    // The entry precedes ACTIVATION_ENTER; this partial
                    // ledger check does not infer its activation field.
                    || (reached != 0 && (*current == 0 || activation.is_some_and(|value| value != *current)))
                    || *ordinal != u64::from(expected_ordinals[reached])
                    || *arity != u64::from(expected_arities[reached])
                    || *continuation != expected_producers[reached] || *producer != expected_producers[reached]
                {
                    return Err(Incomplete::InvalidState);
                }
                let expected_parent = expected_parents[reached].map_or(0, |index| work[index]);
                if *parent != expected_parent {
                    return Err(Incomplete::InvalidState);
                }
                if reached != 0 {
                    activation = Some(*current);
                }
                work[reached] = *id;
                reached += 1;
            }
            FactKind::ShortCircuit => {
                let [Atom::Exact(function), _, Atom::Exact(operation), Atom::Activation(current), Atom::Exact(skipped), Atom::Exact(value), Atom::Exact(continuation)] =
                    fact.atoms
                else {
                    return Err(Incomplete::InvalidState);
                };
                if !normal
                    || *function != 4
                    || *operation != and as u64
                    || *current == 0
                    || activation != Some(*current)
                    || *skipped != rhs as u64
                    || *value != 0
                    || *continuation != ret as u64
                {
                    return Err(Incomplete::InvalidState);
                }
                short_records = short_records.checked_add(1).ok_or(Incomplete::Work)?;
            }
            _ => (),
        }
    }
    if reached != ledger::SHORT_FUEL_THREE_REACHED as usize
        || short_records != (if normal { 1 } else { 0 })
    {
        return Err(Incomplete::InvalidState);
    }
    Ok(())
}

/// Owns the actual opaque approval created from the verified fixture. A digest
/// is merely an association check; it cannot construct or replace approval.
pub(crate) struct FixtureApproval {
    fixture: Fixture,
}

impl FixtureApproval {
    /// FA4 source-plan association controls only. They do not execute a
    /// writer, replay a carrier, or certify a complete plan or view.
    pub(crate) fn check_fa4_depth_site_controls(&self) -> Result<(), ExecutionError> {
        use super::plan::{CutKind, EventOperand, PlanRole};
        for root_name in ["short", "wide_trap"] {
            let root = self.executable().entry(root_name)?;
            let contract = super::admit::admit(&self.fixture, root)?;
            let mut plan = super::plan::lower(&self.fixture, &contract)?;
            if root_name == "short" {
                super::plan::populate_short_proposal(&mut plan)?;
            } else {
                super::plan::populate_wide_proposal(&mut plan)?;
            }
            let sites = super::plan::proposed_depth_update_sites(&plan)?;
            let expected = plan
                .operations
                .iter()
                .filter(|op| matches!(op.role, PlanRole::Entry | PlanRole::Expression))
                .count();
            if sites.len() != expected || sites.is_empty() {
                return Err(fail());
            }
            for site in sites {
                let role = plan.operations.get(site.operation).ok_or_else(fail)?.role;
                let expected_kind = match role {
                    PlanRole::Entry => (CutKind::CallDepth, 84),
                    PlanRole::Expression => (CutKind::ExpressionDepth, 92),
                    _ => return Err(fail()),
                };
                if (site.kind, site.header_offset) != expected_kind {
                    return Err(fail());
                }
                let template = &mut plan.operations[site.operation]
                    .facts
                    .as_mut()
                    .ok_or_else(fail)?
                    .template;
                let original = template
                    .get(site.template_index)
                    .cloned()
                    .ok_or_else(fail)?;
                template[site.template_index].cut = Some(if site.kind == CutKind::CallDepth {
                    CutKind::ExpressionDepth
                } else {
                    CutKind::CallDepth
                });
                if super::plan::proposed_depth_update_site(&plan, site.operation).is_ok() {
                    return Err(fail());
                }
                let template = &mut plan.operations[site.operation]
                    .facts
                    .as_mut()
                    .ok_or_else(fail)?
                    .template;
                template[site.template_index] = original.clone();
                template[site.template_index].payload1 = EventOperand::Constant(u64::MAX);
                if super::plan::proposed_depth_update_site(&plan, site.operation).is_ok() {
                    return Err(fail());
                }
                let template = &mut plan.operations[site.operation]
                    .facts
                    .as_mut()
                    .ok_or_else(fail)?
                    .template;
                template[site.template_index] = original.clone();
                template[site.template_index].subject = EventOperand::Constant(u64::MAX);
                if super::plan::proposed_depth_update_site(&plan, site.operation).is_ok() {
                    return Err(fail());
                }
                let template = &mut plan.operations[site.operation]
                    .facts
                    .as_mut()
                    .ok_or_else(fail)?
                    .template;
                template[site.template_index] = original.clone();
                template[site.template_index].payload0 = EventOperand::Constant(u64::MAX);
                if super::plan::proposed_depth_update_site(&plan, site.operation).is_ok() {
                    return Err(fail());
                }
                let template = &mut plan.operations[site.operation]
                    .facts
                    .as_mut()
                    .ok_or_else(fail)?
                    .template;
                template[site.template_index] = original.clone();
                template[site.template_index].success_target = super::plan::ExitTarget::Return;
                if super::plan::proposed_depth_update_site(&plan, site.operation).is_ok() {
                    return Err(fail());
                }
                let template = &mut plan.operations[site.operation]
                    .facts
                    .as_mut()
                    .ok_or_else(fail)?
                    .template;
                template[site.template_index] = original.clone();
                template[site.template_index].failure_target = super::plan::ExitTarget::Return;
                if super::plan::proposed_depth_update_site(&plan, site.operation).is_ok() {
                    return Err(fail());
                }
                let template = &mut plan.operations[site.operation]
                    .facts
                    .as_mut()
                    .ok_or_else(fail)?
                    .template;
                template[site.template_index] = original.clone();
                template.swap(0, site.template_index);
                if super::plan::proposed_depth_update_site(&plan, site.operation).is_ok() {
                    return Err(fail());
                }
                let template = &mut plan.operations[site.operation]
                    .facts
                    .as_mut()
                    .ok_or_else(fail)?
                    .template;
                template.swap(0, site.template_index);
                template.push(original.clone());
                if super::plan::proposed_depth_update_site(&plan, site.operation).is_ok() {
                    return Err(fail());
                }
                let template = &mut plan.operations[site.operation]
                    .facts
                    .as_mut()
                    .ok_or_else(fail)?
                    .template;
                template.pop();
                template.remove(site.template_index);
                if super::plan::proposed_depth_update_site(&plan, site.operation).is_ok() {
                    return Err(fail());
                }
                let template = &mut plan.operations[site.operation]
                    .facts
                    .as_mut()
                    .ok_or_else(fail)?
                    .template;
                template.insert(site.template_index, original);
            }
        }
        Ok(())
    }

    /// Distinguish each static entry's function-boundary origin from the
    /// actual Invoke task's caller-origin proposal. This is a source-plan
    /// check, not proof of a dynamic invocation or terminal origin.
    pub(crate) fn check_task_origin_proposals(&self) -> Result<(), ExecutionError> {
        use super::plan::PlanRole;
        use crate::hir::ExprKind;
        for root_name in ["compute", "trap", "short", "wide_trap"] {
            let root = self.executable().entry(root_name)?;
            let contract = super::admit::admit(&self.fixture, root)?;
            let plan = super::plan::lower(&self.fixture, &contract)?;
            super::validate::structural(&plan)?;
            let mut distinct_expression_origin = false;
            for (index, op) in plan
                .operations
                .iter()
                .enumerate()
                .filter(|(_, op)| op.role == PlanRole::Expression)
            {
                let actual = super::plan::proposed_task_origin(&plan, index, None)?;
                let expression = op.expression.as_ref().ok_or_else(fail)?;
                if actual.expression != Some(expression.span) {
                    return Err(fail());
                }
                if actual.origin.span != expression.span {
                    distinct_expression_origin = true;
                }
            }
            if !distinct_expression_origin {
                return Err(fail());
            }
            for (entry_index, entry) in plan
                .operations
                .iter()
                .enumerate()
                .filter(|(_, op)| op.role == PlanRole::Entry)
            {
                if entry.origin_kind != crate::mir::OriginKind::FunctionBoundary {
                    return Err(fail());
                }
                if entry.function == root {
                    let origin = super::plan::proposed_task_origin(&plan, entry_index, None)?;
                    if origin.frame.is_some()
                        || origin.origin.kind != crate::mir::OriginKind::FunctionBoundary
                        || super::plan::proposed_task_origin(&plan, entry_index, Some(entry_index))
                            .is_ok()
                    {
                        return Err(fail());
                    }
                    continue;
                }
                let mut calls = plan.operations.iter().enumerate().filter(|(_, candidate)| {
                    matches!(
                    candidate.expression.as_ref().map(|expression| &expression.kind),
                    Some(ExprKind::Call { function, .. }) if *function == entry.function)
                });
                let (caller_index, caller) = calls.next().ok_or_else(fail)?;
                if calls.next().is_some() {
                    return Err(fail());
                }
                let caller_origin = super::plan::proposed_task_origin(&plan, caller_index, None)?;
                let entry_origin =
                    super::plan::proposed_task_origin(&plan, entry_index, Some(caller_index))?;
                if entry_origin != caller_origin
                    || entry_origin.frame != Some((caller.function, caller.block))
                    || super::plan::proposed_task_origin(&plan, entry_index, None).is_ok()
                    || super::plan::proposed_task_origin(&plan, entry_index, Some(entry_index))
                        .is_ok()
                {
                    return Err(fail());
                }
            }
        }
        Ok(())
    }
    pub(crate) fn prepare(bytes: &[u8]) -> Result<Self, ExecutionError> {
        Ok(Self {
            fixture: Fixture::prepare(bytes)?,
        })
    }

    pub(crate) fn frozen_bytes() -> &'static [u8] {
        Fixture::frozen_bytes()
    }

    pub(crate) fn executable(&self) -> &CheckedExecutable {
        self.fixture.executable()
    }

    /// Derive a fresh contract borrowing this retained exact approval.
    pub(super) fn contract(
        &self,
        root: &str,
    ) -> Result<super::super::contract::Contract<'_>, ExecutionError> {
        let entry = self.executable().entry(root)?;
        super::admit::admit(&self.fixture, entry)
    }

    pub(crate) fn control_count() -> usize {
        controls::CONTROLS.len()
    }

    pub(crate) fn case_rows(root: &'static str) -> Option<Vec<Case>> {
        cases::rows(root)
    }

    pub(super) fn fa4_wide_storage_case() -> Case {
        cases::fa4_wide_719_control()
    }

    /// Reject fixture substitution before creating any approval or machine.
    pub(crate) fn check_preparation_rejections() -> Result<(), ExecutionError> {
        if Self::prepare(&[]).is_ok() {
            return Err(fail());
        }
        let mut changed = Vec::new();
        changed
            .try_reserve_exact(Fixture::frozen_bytes().len())
            .map_err(|_| fail())?;
        changed.extend_from_slice(Fixture::frozen_bytes());
        let needle = b"next <= 16";
        let mut matches = changed
            .windows(needle.len())
            .enumerate()
            .filter(|(_, window)| *window == needle)
            .map(|(index, _)| index);
        let position = matches.next().ok_or_else(fail)?;
        if matches.next().is_some() {
            return Err(fail());
        }
        changed[position + needle.len() - 1] = b'7'; // same-span literal substitution
        if Self::prepare(&changed).is_ok() || Self::case_rows("unknown").is_some() {
            return Err(fail());
        }
        Ok(())
    }

    /// Equal source bytes from another preparation do not recreate the same
    /// opaque approval; association remains tied to its original instance.
    pub(crate) fn check_distinct_approval(&self) -> Result<(), ExecutionError> {
        let other = Self::prepare(Fixture::frozen_bytes())?;
        let root = self.executable().entry("compute")?;
        let other_root = other.executable().entry("compute")?;
        let first = super::admit::admit(&self.fixture, root)?;
        let second = super::admit::admit(&other.fixture, other_root)?;
        if first.same_approval(&second) {
            return Err(fail());
        }
        // Even identical fixture bytes from a different preparation are not
        // authority to lower against the first retained approval.
        if super::plan::lower(&self.fixture, &second).is_ok() {
            return Err(fail());
        }
        super::plan::lower(&self.fixture, &first)?;
        Ok(())
    }

    /// Helper functions belong to the admitted closures but are not admitted
    /// roots; unknown identifiers also reject before a plan is constructed.
    pub(crate) fn check_root_admission_controls(&self) -> Result<(), ExecutionError> {
        for function in [
            FunctionId(0),
            FunctionId(1),
            FunctionId(5),
            FunctionId(usize::MAX),
        ] {
            if super::admit::admit(&self.fixture, function).is_ok() {
                return Err(fail());
            }
        }
        for root in ["compute", "trap", "short", "wide_trap"] {
            super::admit::admit(&self.fixture, self.executable().entry(root)?)?;
        }
        Ok(())
    }

    /// Isolate missing-input checks in the proposal serializer for every
    /// root. Populated test fields below are deliberately synthetic and
    /// cannot constitute a validated plan or authority to emit anything.
    pub(crate) fn check_incomplete_canonical_controls(&self) -> Result<(), ExecutionError> {
        use super::plan::{
            Backend, CutKind, EventCondition, EventKind, EventOperand, ExitTarget, GeometryCut,
            LimitSuffix, NativeMode, OperationFacts, PlanAssociation, Publication, Responsibility,
            StaticMaxima, Target, TemplateStep,
        };
        for root_name in ["compute", "trap", "short", "wide_trap"] {
            let root = self.executable().entry(root_name)?;
            let contract = super::admit::admit(&self.fixture, root)?;
            let mut plan = super::plan::lower(&self.fixture, &contract)?;
            if super::canonical::proposal(&plan).is_ok() {
                return Err(fail());
            }
            let association = PlanAssociation {
                fixture_sha256: [1; 32],
                contract_sha256: [2; 32],
                target: Target::X86_64LinuxSysV,
                backend: Backend::DirectLlvm,
                mode: NativeMode::Unoptimized,
                schedule: ledger::SCHEDULE,
            };
            let maxima = StaticMaxima {
                frames: 1,
                tasks: 1,
                values: 1,
                slots: 1,
                events: 1,
                call_depth: 1,
                expression_depth: 1,
                loop_iterations: 0,
            };
            plan.association = Some(association.clone());
            plan.maxima = Some(maxima);
            for operation in &mut plan.operations {
                operation.facts = Some(OperationFacts {
                    fuel_charge: 1,
                    structural_depth: 1,
                    continuation: None,
                    slots: Vec::new(),
                    template: Vec::new(),
                    responsibility: Responsibility::Generated,
                });
            }
            plan.geometry.push(GeometryCut {
                operation: 0,
                occurrence: 1,
                cut_ordinal: 0,
                components: Vec::new(),
                current_bytes: 0,
                prospective_bytes: 0,
                live_frames_before: 0,
                live_tasks_before: 0,
                live_values_before: 0,
                limit: 1,
                succeeded: true,
                retained: false,
                publication: Publication::LookupOnly,
            });
            plan.limit_suffixes.push(LimitSuffix {
                operation: 0,
                cut: CutKind::Fuel,
                cut_template_index: 0,
                storage_ordinal: None,
                primary: 4,
                steps: vec![TemplateStep {
                    kind: EventKind::LimitStop,
                    condition: EventCondition::OnFailure,
                    cut: Some(CutKind::Fuel),
                    activation: EventOperand::Constant(0),
                    child: None,
                    suspension_reason: None,
                    completion: None,
                    source_slot: None,
                    destination_slot: None,
                    transfer: None,
                    slot_action: None,
                    mask_before: 0,
                    mask_after: 0,
                    subject: EventOperand::Constant(1),
                    payload0: EventOperand::CurrentFuel,
                    payload1: EventOperand::AttemptedFuel,
                    growth_component: None,
                    success_target: ExitTarget::LimitUnwind,
                    failure_target: ExitTarget::LimitUnwind,
                    detail: 0,
                }],
            });
            // This confirms encoding only; it deliberately does not validate
            // any of the synthetic inputs or mint a plan seal.
            super::canonical::proposal(&plan)?;
            plan.association = None;
            if super::canonical::proposal(&plan).is_ok() {
                return Err(fail());
            }
            plan.association = Some(association);
            let facts = plan.operations[0].facts.take().ok_or_else(fail)?;
            if super::canonical::proposal(&plan).is_ok() {
                return Err(fail());
            }
            plan.operations[0].facts = Some(facts);
            plan.maxima = None;
            if super::canonical::proposal(&plan).is_ok() {
                return Err(fail());
            }
            plan.maxima = Some(maxima);
            let geometry = plan.geometry.pop().ok_or_else(fail)?;
            if super::canonical::proposal(&plan).is_ok() {
                return Err(fail());
            }
            plan.geometry.push(geometry);
            let suffix = plan.limit_suffixes.pop().ok_or_else(fail)?;
            if super::canonical::proposal(&plan).is_ok() {
                return Err(fail());
            }
            plan.limit_suffixes.push(suffix);
        }
        Ok(())
    }

    /// Exercise FA3's source-derived relationship proposal against the real
    /// approved fixture and separately mutate the proposed rows. These are
    /// plan-side controls only, not dynamic event replay or a plan seal.
    pub(crate) fn check_fa3_relationship_controls(&self) -> Result<(), ExecutionError> {
        use super::plan::{EdgeKind, NativePlanV1, PlanRole, ReachRelationship};
        use crate::{ast::BinaryOp, hir::ExprKind};

        fn unique<T>(items: &[T], predicate: impl Fn(&T) -> bool) -> Result<usize, ExecutionError> {
            let mut indices = items
                .iter()
                .enumerate()
                .filter(|(_, item)| predicate(item))
                .map(|(index, _)| index);
            let first = indices.next().ok_or_else(fail)?;
            if indices.next().is_some() {
                return Err(fail());
            }
            Ok(first)
        }
        fn reject_mutation(
            plan: &mut NativePlanV1<'_>,
            index: usize,
            change: impl FnOnce(&mut ReachRelationship),
        ) -> Result<(), ExecutionError> {
            let original = *plan.relationships.get(index).ok_or_else(fail)?;
            if !super::plan::relationship_matches(plan, original)
                || super::validate::relationships(plan).is_err()
            {
                return Err(fail());
            }
            let mut changed = original;
            change(&mut changed);
            if changed == original {
                return Err(fail());
            }
            // Install the changed row first: rejection must exercise
            // rederivation, not merely notice absent table membership.
            plan.relationships[index] = changed;
            let rejected = !super::plan::relationship_matches(plan, changed)
                && super::validate::relationships(plan).is_err();
            plan.relationships[index] = original;
            if !rejected
                || !super::plan::relationship_matches(plan, original)
                || super::validate::relationships(plan).is_err()
            {
                return Err(fail());
            }
            Ok(())
        }

        for root_name in ["compute", "trap", "short", "wide_trap"] {
            let root = self.executable().entry(root_name)?;
            let contract = super::admit::admit(&self.fixture, root)?;
            let mut plan = super::plan::lower(&self.fixture, &contract)?;
            super::validate::structural(&plan)?;
            super::validate::relationships(&plan)?;
            edge_table_matches_original(&plan)?;
            super::validate::edges(&plan)?;
            for edge in &plan.edges {
                let selected = match edge.kind {
                    EdgeKind::Goto => super::plan::goto_edge(&plan, edge.function, edge.source)?,
                    EdgeKind::BranchTrue => {
                        super::plan::selected_branch_edge(&plan, edge.function, edge.source, true)?
                    }
                    EdgeKind::BranchFalse => {
                        super::plan::selected_branch_edge(&plan, edge.function, edge.source, false)?
                    }
                };
                if selected != *edge {
                    return Err(fail());
                }
            }
            if !plan.edges.is_empty() {
                let first = plan.edges[0];
                plan.edges[0].id ^= 1;
                if edge_table_matches_original(&plan).is_ok()
                    || super::validate::edges(&plan).is_ok()
                {
                    return Err(fail());
                }
                plan.edges[0] = first;
                plan.edges[0].target = BasicBlockId(usize::MAX);
                if edge_table_matches_original(&plan).is_ok()
                    || super::validate::edges(&plan).is_ok()
                {
                    return Err(fail());
                }
                plan.edges[0] = first;
                if plan.edges.len() > 1 {
                    plan.edges.swap(0, 1);
                    if edge_table_matches_original(&plan).is_ok()
                        || super::validate::edges(&plan).is_ok()
                    {
                        return Err(fail());
                    }
                    plan.edges.swap(0, 1);
                    let second = plan.edges[1];
                    plan.edges[1] = first;
                    if edge_table_matches_original(&plan).is_ok()
                        || super::validate::edges(&plan).is_ok()
                    {
                        return Err(fail());
                    }
                    plan.edges[1] = second;
                }
                edge_table_matches_original(&plan)?;
                super::validate::edges(&plan)?;
            }
            let entry = unique(&plan.operations, |op| {
                op.function == root && op.role == PlanRole::Entry
            })?;
            let root_index = unique(&plan.relationships, |row| row.parent_operation == u32::MAX)?;
            let root_row = plan.relationships[root_index];
            if root_row.operation as usize != entry
                || root_row.operand_ordinal != u16::MAX
                || root_row.parent_operand_arity != 0
                || root_row.continuation_operation != u32::MAX
                || root_row.producer_operation != u32::MAX
                || root_row.selected_target.is_some()
                || !super::plan::relationship_matches(&plan, root_row)
            {
                return Err(fail());
            }
            reject_mutation(&mut plan, root_index, |row| row.operand_ordinal = 0)?;
            reject_mutation(&mut plan, root_index, |row| {
                row.producer_operation = entry as u32
            })?;

            // The first body operation is non-operand contained work under
            // the entry; entry is also its exact producer and continuation.
            let body_index = unique(&plan.relationships, |row| {
                row.parent_operation as usize == entry
                    && row.producer_operation as usize == entry
                    && row.operand_ordinal == u16::MAX
                    && row.selected_target.is_none()
            })?;
            let body = plan.relationships[body_index];
            if body.parent_operand_arity != 0
                || body.continuation_operation as usize != entry
                || !super::plan::relationship_matches(&plan, body)
            {
                return Err(fail());
            }
            reject_mutation(&mut plan, body_index, |row| row.operand_ordinal = 0)?;
            reject_mutation(&mut plan, body_index, |row| row.parent_operand_arity = 1)?;

            if root_name == "short" {
                let and = unique(&plan.operations, |op| {
                    op.function == root
                        && matches!(
                            op.expression.as_ref().map(|expr| &expr.kind),
                            Some(ExprKind::Binary {
                                op: BinaryOp::And,
                                ..
                            })
                        )
                })?;
                let and_op = &plan.operations[and];
                if and_op.children.len() != 2 {
                    return Err(fail());
                }
                let lhs = and_op.children[0];
                let rhs = and_op.children[1];
                if !matches!(
                    plan.operations
                        .get(lhs)
                        .and_then(|op| op.expression.as_ref())
                        .map(|e| &e.kind),
                    Some(ExprKind::BoolLiteral(false))
                ) || !matches!(
                    plan.operations
                        .get(rhs)
                        .and_then(|op| op.expression.as_ref())
                        .map(|e| &e.kind),
                    Some(ExprKind::Binary {
                        op: BinaryOp::Equal,
                        ..
                    })
                ) {
                    return Err(fail());
                }
                let equality = plan.operations.get(rhs).ok_or_else(fail)?;
                if equality.children.len() != 2 {
                    return Err(fail());
                }
                let call = equality.children[0];
                let nested_zero = equality.children[1];
                if !matches!(
                    plan.operations
                        .get(call)
                        .and_then(|op| op.expression.as_ref())
                        .map(|e| &e.kind),
                    Some(ExprKind::Call {
                        function: FunctionId(1),
                        ..
                    })
                ) || !matches!(
                    plan.operations
                        .get(nested_zero)
                        .and_then(|op| op.expression.as_ref())
                        .map(|e| &e.kind),
                    Some(ExprKind::IntegerLiteral(0))
                ) {
                    return Err(fail());
                }
                let left_index = unique(&plan.relationships, |row| {
                    row.operation as usize == lhs && row.parent_operation as usize == and
                })?;
                let right_index = unique(&plan.relationships, |row| {
                    row.operation as usize == rhs && row.parent_operation as usize == and
                })?;
                let left = plan.relationships[left_index];
                let right = plan.relationships[right_index];
                if (
                    left.operand_ordinal,
                    left.parent_operand_arity,
                    left.continuation_operation,
                    left.producer_operation,
                ) != (
                    ledger::SHORT_LEFT_ORDINAL,
                    ledger::SHORT_AND_ARITY,
                    and as u32,
                    and as u32,
                ) || (
                    right.operand_ordinal,
                    right.parent_operand_arity,
                    right.continuation_operation,
                    right.producer_operation,
                ) != (
                    ledger::SHORT_SKIPPED_RIGHT_ORDINAL,
                    ledger::SHORT_AND_ARITY,
                    and as u32,
                    and as u32,
                ) || !super::plan::relationship_matches(&plan, left)
                    || !super::plan::relationship_matches(&plan, right)
                {
                    return Err(fail());
                }
                reject_mutation(&mut plan, left_index, |row| row.operand_ordinal = 1)?;
                reject_mutation(&mut plan, left_index, |row| row.parent_operand_arity = 0)?;
                reject_mutation(&mut plan, left_index, |row| {
                    row.parent_operation = entry as u32
                })?;
                reject_mutation(&mut plan, left_index, |row| {
                    row.continuation_operation = entry as u32
                })?;
                reject_mutation(&mut plan, left_index, |row| {
                    row.producer_operation = entry as u32
                })?;
                reject_mutation(&mut plan, right_index, |row| {
                    row.operation = nested_zero as u32
                })?;

                // This is the static relationship for a possible callee
                // entry; it does not assert that short's skipped call ran.
                let callee_index = unique(&plan.relationships, |row| {
                    row.parent_operation as usize == call
                        && row.producer_operation as usize == call
                        && row.operand_ordinal == u16::MAX
                })?;
                let callee = plan.relationships[callee_index];
                if callee.parent_operand_arity != 0
                    || callee.continuation_operation as usize != call
                    || plan
                        .operations
                        .get(callee.operation as usize)
                        .map(|op| (op.function, op.role))
                        != Some((FunctionId(1), PlanRole::Entry))
                    || !super::plan::relationship_matches(&plan, callee)
                {
                    return Err(fail());
                }
                reject_mutation(&mut plan, callee_index, |row| row.operand_ordinal = 0)?;
            }
            if root_name == "compute" {
                // A selected control successor remains contained by the
                // function entry, while the Branch/Goto is its producer.
                let control_index = plan
                    .relationships
                    .iter()
                    .position(|row| {
                        row.selected_target.is_some()
                            && row.parent_operation != row.producer_operation
                    })
                    .ok_or_else(fail)?;
                let control = plan.relationships[control_index];
                if control.operand_ordinal != u16::MAX
                    || control.parent_operand_arity != 0
                    || control.continuation_operation != control.parent_operation
                    || !super::plan::relationship_matches(&plan, control)
                {
                    return Err(fail());
                }
                reject_mutation(&mut plan, control_index, |row| {
                    row.producer_operation = row.parent_operation
                })?;
                reject_mutation(&mut plan, control_index, |row| {
                    row.parent_operation = row.producer_operation
                })?;
                reject_mutation(&mut plan, control_index, |row| {
                    row.selected_target = Some(BasicBlockId(usize::MAX))
                })?;
            }
        }
        Ok(())
    }

    /// Check the currently modeled normal short-operation proposals against
    /// their independently selected MIR sites and liveness colors. These four
    /// partial templates are never a complete plan, a seal or runtime evidence.
    pub(crate) fn check_short_template_controls(&self) -> Result<(), ExecutionError> {
        use super::liveness::SiteRole;
        use super::plan::{EventKind, EventOperand, PlanRole, SlotRole};
        use crate::{ast::BinaryOp, hir::ExprKind};
        let root = self.executable().entry("short")?;
        let contract = super::admit::admit(&self.fixture, root)?;
        let mut plan = super::plan::lower(&self.fixture, &contract)?;
        super::validate::structural(&plan)?;
        super::validate::relationships(&plan)?;
        super::validate::edges(&plan)?;
        let entry = plan
            .operations
            .iter()
            .position(|op| op.function == root && op.role == PlanRole::Entry)
            .ok_or_else(fail)?;
        let ret = plan
            .operations
            .iter()
            .position(|op| op.function == root && op.role == PlanRole::Terminator)
            .ok_or_else(fail)?;
        let and = plan
            .operations
            .iter()
            .position(|op| {
                op.function == root
                    && matches!(
                        op.expression.as_ref().map(|e| &e.kind),
                        Some(ExprKind::Binary {
                            op: BinaryOp::And,
                            ..
                        })
                    )
            })
            .ok_or_else(fail)?;
        let children = &plan.operations[and].children;
        if children.len() != 2 {
            return Err(fail());
        }
        let (lhs, rhs) = (children[0], children[1]);
        if !matches!(
            plan.operations
                .get(lhs)
                .and_then(|op| op.expression.as_ref())
                .map(|e| &e.kind),
            Some(ExprKind::BoolLiteral(false))
        ) || !matches!(
            plan.operations
                .get(rhs)
                .and_then(|op| op.expression.as_ref())
                .map(|e| &e.kind),
            Some(ExprKind::Binary {
                op: BinaryOp::Equal,
                ..
            })
        ) {
            return Err(fail());
        }
        let nested_zero = *plan.operations[rhs].children.get(1).ok_or_else(fail)?;
        if !matches!(
            plan.operations
                .get(nested_zero)
                .and_then(|op| op.expression.as_ref())
                .map(|e| &e.kind),
            Some(ExprKind::IntegerLiteral(0))
        ) {
            return Err(fail());
        }
        let (left_color, and_color, delivery_color) = {
            let proof = super::liveness::validate_short_liveness(&plan).map_err(|_| fail())?;
            let color = |operation: usize, role: SiteRole| -> Result<u16, ExecutionError> {
                let mut sites = proof
                    .sites()
                    .iter()
                    .zip(proof.colors())
                    .filter(|(site, _)| {
                        site.key.operation as usize == operation
                            && site.key.within_operation == 0
                            && site.role == role
                    });
                let first = *sites.next().map(|(_, color)| color).ok_or_else(fail)?;
                if sites.next().is_some() {
                    return Err(fail());
                }
                Ok(first)
            };
            (
                color(lhs, SiteRole::ControlValue)?,
                color(and, SiteRole::Expression)?,
                color(ret, SiteRole::ReturnDelivery)?,
            )
        };
        if and_color == delivery_color {
            return Err(fail());
        }
        super::plan::populate_short_root_entry(&mut plan)?;
        super::plan::populate_short_root_return(&mut plan)?;
        super::plan::populate_short_and(&mut plan)?;
        super::plan::populate_short_left_literal(&mut plan)?;
        for (index, expected_len) in [(entry, 7), (ret, 12), (and, 11), (lhs, 7)] {
            let facts = plan.operations[index].facts.as_ref().ok_or_else(fail)?;
            if facts.template.len() != expected_len {
                return Err(fail());
            }
        }
        let left = plan.operations[lhs].facts.as_ref().ok_or_else(fail)?;
        let and_facts = plan.operations[and].facts.as_ref().ok_or_else(fail)?;
        let return_facts = plan.operations[ret].facts.as_ref().ok_or_else(fail)?;
        if left.slots.len() != 1
            || left.slots[0].role != SlotRole::ControlValue
            || left.slots[0].color != left_color
            || and_facts.slots.len() != 1
            || and_facts.slots[0].role != SlotRole::Expression
            || and_facts.slots[0].color != and_color
            || return_facts.slots.len() != 1
            || return_facts.slots[0].role != SlotRole::ReturnDelivery
            || return_facts.slots[0].color != delivery_color
        {
            return Err(fail());
        }
        let reached = left
            .template
            .iter()
            .find(|step| step.kind == EventKind::OpReached)
            .ok_or_else(fail)?;
        let EventOperand::Pack32_16_16(parent, ordinal, arity) = &reached.payload0 else {
            return Err(fail());
        };
        if !matches!(parent.as_ref(), EventOperand::ParentWorkId)
            || !matches!(ordinal.as_ref(), EventOperand::Constant(value) if *value == u64::from(ledger::SHORT_LEFT_ORDINAL))
            || !matches!(arity.as_ref(), EventOperand::Constant(value) if *value == u64::from(ledger::SHORT_AND_ARITY))
        {
            return Err(fail());
        }
        let mut skips = and_facts
            .template
            .iter()
            .filter(|step| step.kind == EventKind::ShortCircuit);
        let skip = skips.next().ok_or_else(fail)?;
        if skips.next().is_some()
            || !matches!(&skip.subject, EventOperand::Constant(value) if *value == rhs as u64)
            || matches!(&skip.subject, EventOperand::Constant(value) if *value == nested_zero as u64)
        {
            return Err(fail());
        }
        if plan
            .operations
            .iter()
            .filter(|op| op.facts.is_some())
            .count()
            != 4
            || plan.association.is_some()
            || plan.maxima.is_some()
            || !plan.geometry.is_empty()
            || !plan.limit_suffixes.is_empty()
            || super::canonical::proposal(&plan).is_ok()
        {
            return Err(fail());
        }

        // These are source-derived scenario proposals, not observed runtime
        // cuts. Exercise each bound scenario and alter one retained fact at a
        // time so a generic, unrelated rejection cannot satisfy a control.
        use super::geometry::ShortCase;
        let mut scenarios = super::geometry::short_scenarios(&plan).map_err(|_| fail())?;
        if scenarios.iter().map(|row| row.case).ne([
            ShortCase::Nominal,
            ShortCase::Fuel3,
            ShortCase::ExpressionDepth1,
            ShortCase::Storage543,
            ShortCase::CallDepth1,
        ]) {
            return Err(fail());
        }
        super::validate::short_scenarios(&plan, &scenarios)?;
        for scenario in &scenarios {
            let bindings =
                super::geometry::short_cut_bindings(&plan, scenario).map_err(|_| fail())?;
            if bindings.len() != scenario.cuts.len() {
                return Err(fail());
            }
        }
        let nominal = scenarios.get_mut(0).ok_or_else(fail)?;
        if nominal.cuts.len() != 7 || nominal.cuts[0].components.len() != 1 {
            return Err(fail());
        }
        let original = nominal.cuts[0].clone();
        nominal.cuts[0].components[0].unit_bytes += 1;
        if super::geometry::short_cut_bindings(&plan, nominal).is_ok() {
            return Err(fail());
        }
        nominal.cuts[0] = original.clone();
        nominal.cuts[0].prospective_bytes += 1;
        if super::geometry::short_cut_bindings(&plan, nominal).is_ok() {
            return Err(fail());
        }
        nominal.cuts[0] = original.clone();
        nominal.cuts[0].limit += 1;
        if super::geometry::short_cut_bindings(&plan, nominal).is_ok() {
            return Err(fail());
        }
        nominal.cuts[0] = original;
        nominal.cuts.swap(0, 1);
        if super::geometry::short_cut_bindings(&plan, nominal).is_ok() {
            return Err(fail());
        }
        nominal.cuts.swap(0, 1);
        let binding = *super::geometry::short_cut_bindings(&plan, nominal)
            .map_err(|_| fail())?
            .first()
            .ok_or_else(fail)?;
        let step = plan.operations[binding.operation]
            .facts
            .as_mut()
            .ok_or_else(fail)?
            .template
            .get_mut(binding.template_index)
            .ok_or_else(fail)?;
        let original_operand = step.payload0.clone();
        step.payload0 = EventOperand::Constant(0);
        if super::geometry::short_cut_bindings(&plan, nominal).is_ok() {
            return Err(fail());
        }
        plan.operations[binding.operation]
            .facts
            .as_mut()
            .ok_or_else(fail)?
            .template
            .get_mut(binding.template_index)
            .ok_or_else(fail)?
            .payload0 = original_operand;
        super::geometry::short_cut_bindings(&plan, nominal).map_err(|_| fail())?;

        let last = scenarios[3].cuts.len().checked_sub(1).ok_or_else(fail)?;
        if scenarios[3].cuts[last].succeeded {
            return Err(fail());
        }
        scenarios[3].cuts.swap(0, last);
        if super::geometry::short_cut_bindings(&plan, &scenarios[3]).is_ok()
            || super::validate::short_scenarios(&plan, &scenarios).is_ok()
        {
            return Err(fail());
        }
        scenarios[3].cuts.swap(0, last);
        super::validate::short_scenarios(&plan, &scenarios)?;
        let mut partial = super::plan::lower(&self.fixture, &contract)?;
        if super::geometry::populate_short_geometry(&mut partial).is_ok()
            || !partial.geometry.is_empty()
        {
            return Err(fail());
        }
        let expected_geometry = scenarios[0].cuts.clone();
        super::geometry::populate_short_geometry(&mut plan).map_err(|_| fail())?;
        if plan.geometry != expected_geometry || plan.geometry.len() != 7 {
            return Err(fail());
        }
        if super::geometry::populate_short_geometry(&mut plan).is_ok()
            || plan.geometry != expected_geometry
        {
            return Err(fail());
        }

        // A second attempt to populate any same site must fail rather than
        // overwrite its existing proposal.
        if super::plan::populate_short_root_entry(&mut plan).is_ok()
            || super::plan::populate_short_root_return(&mut plan).is_ok()
            || super::plan::populate_short_and(&mut plan).is_ok()
            || super::plan::populate_short_left_literal(&mut plan).is_ok()
        {
            return Err(fail());
        }

        // The forced RHS remains a fault-control path. These checks verify
        // proposals for its actually selected leaves without permitting that
        // path in a lawful short-circuit execution.
        let call = *plan.operations[rhs].children.first().ok_or_else(fail)?;
        let argument = *plan.operations[call].children.first().ok_or_else(fail)?;
        let step_return = plan
            .operations
            .iter()
            .position(|op| op.function == FunctionId(1) && op.role == PlanRole::Terminator)
            .ok_or_else(fail)?;
        let subtract = *plan.operations[step_return]
            .children
            .first()
            .ok_or_else(fail)?;
        if plan.operations[subtract].children.len() != 2 {
            return Err(fail());
        }
        let parameter = plan.operations[subtract].children[0];
        let raw = plan.operations[subtract].children[1];
        if !matches!(
            plan.operations[argument]
                .expression
                .as_ref()
                .map(|e| &e.kind),
            Some(ExprKind::FormedRangeLiteral(999))
        ) || !matches!(
            plan.operations[parameter]
                .expression
                .as_ref()
                .map(|e| &e.kind),
            Some(ExprKind::Parameter(crate::hir::ParameterId(0)))
        ) || !matches!(
            plan.operations[raw].expression.as_ref().map(|e| &e.kind),
            Some(ExprKind::IntegerLiteral(-3))
        ) {
            return Err(fail());
        }
        let forced_colors = {
            let proof = super::liveness::validate_short_liveness(&plan).map_err(|_| fail())?;
            let color = |operation: usize, role: SiteRole| -> Result<u16, ExecutionError> {
                let mut rows = proof
                    .sites()
                    .iter()
                    .zip(proof.colors())
                    .filter(|(site, _)| {
                        site.key.operation as usize == operation
                            && site.key.within_operation == 0
                            && site.role == role
                    });
                let first = *rows.next().map(|(_, color)| color).ok_or_else(fail)?;
                if rows.next().is_some() {
                    return Err(fail());
                }
                Ok(first)
            };
            [
                color(argument, SiteRole::CallArgument)?,
                color(parameter, SiteRole::Expression)?,
                color(raw, SiteRole::Expression)?,
            ]
        };
        super::plan::populate_short_forced_leaves(&mut plan)?;
        for (operation, parent, ordinal, arity, depth, role, nominal, color) in [
            (
                argument,
                call,
                0_u64,
                1_u64,
                4_u8,
                SlotRole::CallArgument,
                0_u32,
                forced_colors[0],
            ),
            (
                parameter,
                subtract,
                0,
                2,
                2,
                SlotRole::Expression,
                0,
                forced_colors[1],
            ),
            (
                raw,
                subtract,
                1,
                2,
                2,
                SlotRole::Expression,
                0xffff_fffd,
                forced_colors[2],
            ),
        ] {
            let facts = plan.operations[operation].facts.as_ref().ok_or_else(fail)?;
            if facts.template.len() != 7
                || facts.structural_depth != depth
                || facts.continuation != Some(parent)
                || facts.slots.len() != 1
                || facts.slots[0].role != role
                || facts.slots[0].nominal_type != nominal
                || facts.slots[0].color != color
            {
                return Err(fail());
            }
            let reached = facts
                .template
                .iter()
                .find(|step| step.kind == EventKind::OpReached)
                .ok_or_else(fail)?;
            let EventOperand::Pack32_16_16(parent_operand, ordinal_operand, arity_operand) =
                &reached.payload0
            else {
                return Err(fail());
            };
            if !matches!(parent_operand.as_ref(), EventOperand::ParentWorkId)
                || !matches!(ordinal_operand.as_ref(), EventOperand::Constant(value) if *value == ordinal)
                || !matches!(arity_operand.as_ref(), EventOperand::Constant(value) if *value == arity)
            {
                return Err(fail());
            }
            if operation == parameter {
                let mut transfers = facts
                    .template
                    .iter()
                    .filter(|step| step.kind == EventKind::SlotTransfer);
                let transfer = transfers.next().ok_or_else(fail)?;
                if transfers.next().is_some()
                    || transfer.transfer != Some(super::plan::Transfer::Copy)
                    || transfer.destination_slot != Some(color)
                    || transfer.source_slot.is_none()
                    || transfer.source_slot == Some(color)
                {
                    return Err(fail());
                }
            } else {
                let expected = if operation == argument {
                    999_u64
                } else {
                    (-3_i64) as u64
                };
                if !facts.template.iter().any(|step| {
                    step.kind == EventKind::SlotWrite
                        && step.slot_action == Some(super::plan::SlotAction::Available)
                        && step.payload0 == EventOperand::Constant(expected)
                        && step.payload1 == EventOperand::Constant(0)
                }) {
                    return Err(fail());
                }
            }
        }
        let previous =
            [argument, parameter, raw].map(|operation| plan.operations[operation].facts.clone());
        if super::plan::populate_short_forced_leaves(&mut plan).is_ok()
            || [argument, parameter, raw].map(|operation| plan.operations[operation].facts.clone())
                != previous
            || plan
                .operations
                .iter()
                .filter(|op| op.facts.is_some())
                .count()
                != 7
            || super::canonical::proposal(&plan).is_ok()
        {
            return Err(fail());
        }
        Ok(())
    }

    /// Exercise the entire currently proposed short closure without claiming
    /// that these local templates, modeled paths or suffixes are validated.
    pub(crate) fn check_short_proposal_controls(&self) -> Result<(), ExecutionError> {
        use super::plan::{CutKind, EventCondition, EventKind, ExitTarget, PlanRole, SlotRole};
        use crate::{ast::BinaryOp, hir::ExprKind};
        let root = self.executable().entry("short")?;
        let contract = super::admit::admit(&self.fixture, root)?;
        let mut plan = super::plan::lower(&self.fixture, &contract)?;
        super::plan::populate_short_proposal(&mut plan)?;
        if plan.operations.len() != 13
            || plan.operations.iter().any(|op| op.facts.is_none())
            || plan.geometry.len() != 7
            || plan.limit_suffixes.is_empty()
            || plan.association.is_some()
            || plan.maxima.is_some()
            || super::canonical::proposal(&plan).is_ok()
        {
            return Err(fail());
        }
        let expected_cut_count = plan
            .operations
            .iter()
            .try_fold(0_usize, |count, operation| {
                count.checked_add(
                    operation
                        .facts
                        .as_ref()?
                        .template
                        .iter()
                        .filter(|step| step.kind == EventKind::Cut)
                        .count(),
                )
            })
            .ok_or_else(fail)?;
        if plan.limit_suffixes.len() != expected_cut_count {
            return Err(fail());
        }
        for (index, suffix) in plan.limit_suffixes.iter().enumerate() {
            let selected = plan
                .operations
                .get(suffix.operation)
                .and_then(|op| op.facts.as_ref())
                .and_then(|facts| facts.template.get(suffix.cut_template_index))
                .ok_or_else(fail)?;
            let primary = match suffix.cut {
                CutKind::Fuel => 4,
                CutKind::CallDepth => 5,
                CutKind::ExpressionDepth => 6,
                CutKind::LogicalStorage => 7,
            };
            if selected.kind != EventKind::Cut
                || selected.cut != Some(suffix.cut)
                || suffix.primary != primary
                || !(2..=4).contains(&suffix.steps.len())
                || suffix.steps[0].kind != EventKind::LimitStop
                || suffix.steps.last().map(|step| step.kind) != Some(EventKind::Terminal)
                || suffix.steps[1..suffix.steps.len() - 1]
                    .iter()
                    .any(|step| step.kind != EventKind::ActivationLeave)
                || suffix
                    .steps
                    .iter()
                    .any(|step| step.condition != EventCondition::OnFailure)
                || plan.limit_suffixes[..index].iter().any(|prior| {
                    prior.operation == suffix.operation
                        && prior.cut_template_index == suffix.cut_template_index
                })
            {
                return Err(fail());
            }
        }
        let lhs = plan
            .operations
            .iter()
            .position(|op| {
                op.function == root
                    && matches!(
                        op.expression.as_ref().map(|expr| &expr.kind),
                        Some(ExprKind::BoolLiteral(false))
                    )
            })
            .ok_or_else(fail)?;
        let expected = [
            (CutKind::Fuel, None, 4, 0_usize),
            (CutKind::ExpressionDepth, None, 6, 2),
            (CutKind::LogicalStorage, Some(0), 7, 3),
        ];
        let mut neighbors = Vec::new();
        neighbors
            .try_reserve_exact(expected.len())
            .map_err(|_| fail())?;
        for (cut, ordinal, primary, site) in expected {
            let mut rows = plan
                .limit_suffixes
                .iter()
                .filter(|suffix| suffix.operation == lhs && suffix.cut_template_index == site);
            let suffix = rows.next().ok_or_else(fail)?;
            if rows.next().is_some()
                || (suffix.cut, suffix.storage_ordinal, suffix.primary) != (cut, ordinal, primary)
                || suffix.steps.len() != 3
                || suffix.steps[1].kind != EventKind::ActivationLeave
            {
                return Err(fail());
            }
            neighbors.push(suffix.clone());
        }
        let all_suffixes = std::mem::replace(&mut plan.limit_suffixes, neighbors);
        super::validate::short_limit_suffixes(&plan)?;
        for index in 0..plan.limit_suffixes.len() {
            let original = plan.limit_suffixes[index].cut_template_index;
            plan.limit_suffixes[index].cut_template_index = usize::MAX;
            if super::validate::short_limit_suffixes(&plan).is_ok() {
                return Err(fail());
            }
            plan.limit_suffixes[index].cut_template_index = original;
        }
        super::validate::short_limit_suffixes(&plan)?;
        plan.limit_suffixes = all_suffixes;
        super::validate::template_linkage(&plan)?;
        super::validate::geometry_arithmetic(&plan)?;
        super::validate::scalar_pairings(&plan)?;
        // The designated forced-RHS path traps inside step before a call
        // result can be generated. Inspect its proposed path only. The two
        // growth positions are conditional and the actual event count must
        // come from runtime evidence, never from this ceiling.
        let and = plan
            .operations
            .iter()
            .position(|op| {
                op.function == root
                    && matches!(
                        op.expression.as_ref().map(|expr| &expr.kind),
                        Some(ExprKind::Binary {
                            op: BinaryOp::And,
                            ..
                        })
                    )
            })
            .ok_or_else(fail)?;
        let equality = *plan.operations[and].children.get(1).ok_or_else(fail)?;
        let call = *plan.operations[equality]
            .children
            .first()
            .ok_or_else(fail)?;
        let step_return = plan
            .operations
            .iter()
            .position(|op| op.function == FunctionId(1) && op.role == PlanRole::Terminator)
            .ok_or_else(fail)?;
        let binary = *plan.operations[step_return]
            .children
            .first()
            .ok_or_else(fail)?;
        let trap = plan.operations[binary].facts.as_ref().ok_or_else(fail)?;
        let expected_trap_path = [
            EventKind::Cut,
            EventKind::OpReached,
            EventKind::Cut,
            EventKind::Cut,
            EventKind::Cut,
            EventKind::OpSuspend,
            EventKind::OpSuspend,
            EventKind::SlotWrite,
            EventKind::SlotWrite,
            EventKind::SlotWrite,
            EventKind::SlotWrite,
            EventKind::RangeTrap,
            EventKind::ActivationLeave,
            EventKind::ActivationLeave,
            EventKind::Terminal,
        ];
        if trap.template.len() < expected_trap_path.len()
            || trap.template[..expected_trap_path.len()]
                .iter()
                .map(|step| step.kind)
                .ne(expected_trap_path)
            || trap.template[3].condition != EventCondition::OnGrowth
            || trap.template[4].condition != EventCondition::OnGrowth
            || trap.template[7..15]
                .iter()
                .any(|step| step.condition != EventCondition::OnTrap)
            || trap.template[14].success_target != ExitTarget::TrapUnwind
            || trap.template[..expected_trap_path.len()]
                .iter()
                .any(|step| step.kind == EventKind::OpComplete)
        {
            return Err(fail());
        }
        let trap_slot = trap
            .slots
            .iter()
            .find(|site| site.role == SlotRole::TrapOperand)
            .ok_or_else(fail)?;
        let forced_geometry = super::geometry::short_forced_rhs(&plan).map_err(|_| fail())?;
        super::validate::short_forced_rhs_geometry(&plan, &forced_geometry)?;
        if forced_geometry
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == binary
                    && cut.publication == super::plan::Publication::Task
                    && cut.components.iter().any(|part| part.grows)
            })
            .count()
            != 2
        {
            return Err(fail());
        }
        let call_facts = plan.operations[call].facts.as_ref().ok_or_else(fail)?;
        let call_result = call_facts
            .slots
            .iter()
            .find(|site| site.role == SlotRole::CallResult)
            .ok_or_else(fail)?;
        if trap_slot.color == call_result.color
            || trap_slot.nominal_type != 0
            || trap_slot.value_kind != super::plan::SlotValueKind::WideSigned
            || call_facts.template.iter().any(|step| {
                step.kind == EventKind::SlotWrite
                    && step.destination_slot == Some(call_result.color)
            })
            || call_facts
                .template
                .iter()
                .filter(|step| step.kind == EventKind::OpComplete)
                .count()
                != 1
            || call_facts
                .template
                .iter()
                .filter(|step| step.kind == EventKind::OpComplete)
                .any(|step| step.condition != EventCondition::OnSuccess)
        {
            return Err(fail());
        }
        let return_facts = plan.operations[step_return]
            .facts
            .as_ref()
            .ok_or_else(fail)?;
        let mut result_reserves = return_facts.template.iter().filter(|step| {
            step.kind == EventKind::SlotWrite
                && step.destination_slot == Some(call_result.color)
                && step.slot_action == Some(super::plan::SlotAction::Reserve)
        });
        let result_reserve = result_reserves.next().ok_or_else(fail)?;
        if result_reserves.next().is_some()
            || result_reserve.condition != EventCondition::OnSuccess
            || return_facts
                .template
                .iter()
                .filter(|step| step.destination_slot == Some(call_result.color))
                .any(|step| step.condition == EventCondition::OnTrap)
        {
            return Err(fail());
        }
        let mut original_facts = Vec::new();
        original_facts
            .try_reserve_exact(plan.operations.len())
            .map_err(|_| fail())?;
        original_facts.extend(
            plan.operations
                .iter()
                .map(|operation| operation.facts.clone()),
        );
        let original_geometry = plan.geometry.clone();
        let original_suffixes = plan.limit_suffixes.clone();
        if super::plan::populate_short_proposal(&mut plan).is_ok()
            || plan
                .operations
                .iter()
                .map(|operation| operation.facts.clone())
                .ne(original_facts)
            || plan.geometry != original_geometry
            || plan.limit_suffixes != original_suffixes
        {
            return Err(fail());
        }
        let other = self.executable().entry("wide_trap")?;
        let other_contract = super::admit::admit(&self.fixture, other)?;
        let mut wrong_root = super::plan::lower(&self.fixture, &other_contract)?;
        if super::plan::populate_short_proposal(&mut wrong_root).is_ok()
            || wrong_root.operations.iter().any(|op| op.facts.is_some())
            || !wrong_root.geometry.is_empty()
            || !wrong_root.limit_suffixes.is_empty()
        {
            return Err(fail());
        }
        Ok(())
    }

    /// Check the non-authorizing compute inventory against approved MIR and
    /// exercise malformed plan bindings. This is source control only: it does
    /// not prove dynamic geometry, liveness, or any native result.
    pub(crate) fn check_compute_structure_controls(&self) -> Result<(), ExecutionError> {
        use super::plan::PlanRole;
        let root = self.executable().entry("compute")?;
        let contract = super::admit::admit(&self.fixture, root)?;
        let mut plan = super::plan::lower(&self.fixture, &contract)?;
        let structure = super::compute_plan::structure(&plan).map_err(|_| fail())?;
        let sites = super::compute_plan::successful_value_sites(&plan).map_err(|_| fail())?;
        let (edge_sites, edges) =
            super::compute_plan::binary_operand_interference(&plan).map_err(|_| fail())?;
        if edge_sites != sites
            || edges.len() != 5
            || edges.windows(2).any(|pair| pair[0] >= pair[1])
            || edges
                .iter()
                .any(|&(left, right)| left >= right || right as usize >= sites.len())
        {
            return Err(fail());
        }
        let templates = super::compute_plan::template_candidates(&plan).map_err(|_| fail())?;
        if templates.len() != plan.operations.len()
            || !templates.iter().any(|candidate| candidate.normal.is_none())
            || templates.iter().enumerate().any(|(index, candidate)| {
                candidate.operation != index
                    || candidate.ceiling == 0
                    || candidate
                        .normal
                        .is_some_and(|steps| steps.len() > candidate.ceiling as usize)
            })
        {
            return Err(fail());
        }
        let prefix = super::compute_plan::seed_prefix_geometry(&plan).map_err(|_| fail())?;
        let expected_prefix = [88, 224, 288, 424, 560, 648, 784, 920, 1_056];
        use super::plan::Publication as P;
        let seed_return = plan
            .operations
            .iter()
            .position(|op| op.function == FunctionId(0) && op.role == PlanRole::Terminator)
            .ok_or_else(fail)?;
        let expected_owner = [
            (structure.root_entry, P::Frame),
            (structure.root_entry, P::Task),
            (structure.initial_let, P::FrameSlot),
            (structure.initial_let, P::Task),
            (structure.initial_let, P::Task),
            (structure.seed_entry, P::Frame),
            (seed_return, P::Task),
            (structure.record_build, P::Task),
            (structure.record_build, P::Task),
        ];
        if prefix.rows().len() != expected_prefix.len()
            || prefix.current() != 1_056
            || prefix.maximum_attempted() != 1_056
            || prefix
                .rows()
                .iter()
                .zip(expected_prefix)
                .zip(expected_owner)
                .any(|((cut, expected), (owner, publication))| {
                    !cut.succeeded
                        || !cut.retained
                        || cut.prospective_bytes != expected
                        || cut.limit != 1_328
                        || cut.operation != owner
                        || cut.publication != publication
                })
        {
            return Err(fail());
        }
        let initialization =
            super::compute_plan::seed_initialization_geometry(&plan).map_err(|_| fail())?;
        if initialization.rows().len() != 15
            || &initialization.rows()[..9] != prefix.rows()
            || initialization.current() != 1_200
            || initialization.maximum_attempted() != 1_200
            || initialization.rows()[9..]
                .iter()
                .map(|cut| cut.prospective_bytes)
                .ne([1_104, 1_152, 1_200, 1_200, 1_200, 1_200])
            || initialization.rows()[11].retained
            || !initialization.rows()[11].succeeded
        {
            return Err(fail());
        }
        let first_loop =
            super::compute_plan::first_loop_condition_geometry(&plan).map_err(|_| fail())?;
        if first_loop.rows().len() != 18
            || &first_loop.rows()[..15] != initialization.rows()
            || first_loop.rows()[15..].iter().any(|cut| {
                cut.current_bytes != 1_200
                    || cut.prospective_bytes != 1_200
                    || !cut.succeeded
                    || !cut.retained
            })
        {
            return Err(fail());
        }
        let (lower, lower_entered) =
            super::compute_plan::first_step_entry_neighbors(&plan, 1_327).map_err(|_| fail())?;
        let (upper, upper_entered) =
            super::compute_plan::first_step_entry_neighbors(&plan, 1_328).map_err(|_| fail())?;
        if lower_entered
            || !upper_entered
            || lower.rows().len() != 21
            || upper.rows().len() != 21
            || &upper.rows()[..18] != first_loop.rows()
            || lower.current() != 1_264
            || lower.maximum_attempted() != 1_328
            || upper.current() != 1_328
            || upper.maximum_attempted() != 1_328
            || lower.rows().last().map(|cut| {
                (
                    cut.operation,
                    cut.current_bytes,
                    cut.prospective_bytes,
                    cut.succeeded,
                )
            }) != Some((structure.step_entry, 1_264, 1_328, false))
            || lower.rows().iter().any(|cut| cut.limit != 1_327)
        {
            return Err(fail());
        }
        for (lower_cut, upper_cut) in lower.rows()[..20].iter().zip(&upper.rows()[..20]) {
            let mut normalized = lower_cut.clone();
            normalized.limit = 1_328;
            if &normalized != upper_cut {
                return Err(fail());
            }
        }
        let first_return =
            super::compute_plan::first_step_return_geometry(&plan).map_err(|_| fail())?;
        if first_return.rows().len() != 26
            || &first_return.rows()[..21] != upper.rows()
            || first_return.current() != 1_264
            || first_return.maximum_attempted() != 1_328
            || first_return.rows()[21..]
                .iter()
                .map(|cut| cut.prospective_bytes)
                .ne([1_328, 1_328, 1_328, 1_328, 1_264])
        {
            return Err(fail());
        }
        let occurrences = super::compute_plan::occurrence_proposal(&plan).map_err(|_| fail())?;
        if occurrences.by_operation.len() != plan.operations.len()
            || occurrences.root_blocks.len() != 7
            || (
                occurrences.entries,
                occurrences.statements,
                occurrences.terminators,
                occurrences.expressions,
            ) != (66, 193, 324, 1_092)
            || occurrences
                .by_operation
                .iter()
                .map(|&value| u64::from(value))
                .sum::<u64>()
                != 1_675
        {
            return Err(fail());
        }
        use super::liveness::SiteRole;
        if sites
            .iter()
            .filter(|site| site.role == SiteRole::Local)
            .count()
            != 2
            || sites
                .iter()
                .filter(|site| site.role == SiteRole::Parameter)
                .count()
                != 1
            || sites
                .iter()
                .filter(|site| site.role == SiteRole::RecordBuild)
                .count()
                != 1
            || sites
                .iter()
                .filter(|site| site.role == SiteRole::CallResult)
                .count()
                != 2
            || sites
                .iter()
                .filter(|site| site.role == SiteRole::CallArgument)
                .count()
                != 1
            || sites
                .iter()
                .filter(|site| site.role == SiteRole::ControlValue)
                .count()
                != 2
            || sites
                .iter()
                .filter(|site| site.role == SiteRole::ReturnDelivery)
                .count()
                != 1
            || sites.iter().any(|site| site.role == SiteRole::TrapOperand)
            || sites.windows(2).any(|pair| pair[0].key >= pair[1].key)
        {
            return Err(fail());
        }
        for (index, function, role) in [
            (structure.root_entry, FunctionId(2), PlanRole::Entry),
            (structure.seed_entry, FunctionId(0), PlanRole::Entry),
            (structure.step_entry, FunctionId(1), PlanRole::Entry),
            (structure.initial_let, FunctionId(2), PlanRole::Statement),
            (structure.next_let, FunctionId(2), PlanRole::Statement),
            (structure.seed_call, FunctionId(2), PlanRole::Expression),
            (structure.step_call, FunctionId(2), PlanRole::Expression),
            (structure.record_build, FunctionId(0), PlanRole::Expression),
            (structure.step_subtract, FunctionId(1), PlanRole::Expression),
            (structure.root_return, FunctionId(2), PlanRole::Terminator),
        ] {
            let op = plan.operations.get(index).ok_or_else(fail)?;
            if op.function != function || op.role != role {
                return Err(fail());
            }
        }
        if structure.branches[0] == structure.branches[1]
            || structure.field_assignments[0] == structure.field_assignments[1]
            || structure.field_assignments[0] == structure.field_assignments[2]
            || structure.field_assignments[1] == structure.field_assignments[2]
            || plan.operations.iter().any(|op| op.facts.is_some())
            || !plan.geometry.is_empty()
            || !plan.limit_suffixes.is_empty()
            || plan.association.is_some()
            || plan.maxima.is_some()
        {
            return Err(fail());
        }
        let saved = plan.operations[structure.step_subtract].children.clone();
        plan.operations[structure.step_subtract].children.clear();
        if super::compute_plan::structure(&plan).is_ok() {
            return Err(fail());
        }
        plan.operations[structure.step_subtract].children = saved;
        if super::compute_plan::structure(&plan).map_err(|_| fail())? != structure {
            return Err(fail());
        }
        plan.root = FunctionId(4);
        if super::compute_plan::structure(&plan).is_ok() {
            return Err(fail());
        }
        Ok(())
    }

    /// Source-only correspondence controls for the trap closure. The
    /// inventory is neither a dynamic path nor validated native evidence.
    pub(crate) fn check_trap_structure_controls(&self) -> Result<(), ExecutionError> {
        use super::plan::PlanRole;
        let root = self.executable().entry("trap")?;
        let contract = super::admit::admit(&self.fixture, root)?;
        let mut plan = super::plan::lower(&self.fixture, &contract)?;
        let shape = super::plan::trap_structure(&plan)?;
        use super::liveness::SiteRole;
        let sites = super::liveness::trap_sites(&plan).map_err(|_| fail())?;
        for (role, expected) in [
            (SiteRole::Parameter, 1),
            (SiteRole::Local, 1),
            (SiteRole::RecordBuild, 1),
            (SiteRole::CallArgument, 1),
            (SiteRole::CallResult, 2),
            (SiteRole::ReturnDelivery, 1),
            (SiteRole::TrapOperand, 1),
        ] {
            if sites.iter().filter(|site| site.role == role).count() != expected {
                return Err(fail());
            }
        }
        let (edge_sites, edges) =
            super::liveness::trap_operand_interference(&plan).map_err(|_| fail())?;
        if edge_sites != sites
            || edges.len() != 7
            || edges.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(fail());
        }
        let index = |operation: usize, role: SiteRole| -> Result<usize, ExecutionError> {
            let mut found = sites
                .iter()
                .enumerate()
                .filter(|(_, site)| site.key.operation as usize == operation && site.role == role);
            let first = found.next().map(|(index, _)| index).ok_or_else(fail)?;
            if found.next().is_some() {
                return Err(fail());
            }
            Ok(first)
        };
        let fields = &plan.operations[shape.seed_record].children;
        let operands = &plan.operations[shape.step_binary].children;
        if fields.len() != 2 || operands.len() != 2 {
            return Err(fail());
        }
        let f0 = index(fields[0], SiteRole::Expression)?;
        let f1 = index(fields[1], SiteRole::Expression)?;
        let left = index(operands[0], SiteRole::Expression)?;
        let right = index(operands[1], SiteRole::Expression)?;
        let parameter = index(shape.step_entry, SiteRole::Parameter)?;
        let trap = index(shape.step_binary, SiteRole::TrapOperand)?;
        for (a, b) in [
            (f0, f1),
            (parameter, left),
            (parameter, right),
            (parameter, trap),
            (left, right),
            (left, trap),
            (right, trap),
        ] {
            let pair = (
                u16::try_from(a.min(b)).map_err(|_| fail())?,
                u16::try_from(a.max(b)).map_err(|_| fail())?,
            );
            if a == b || !edges.contains(&pair) {
                return Err(fail());
            }
        }
        // These are source-level necessary-pair controls, not proof that the
        // complete path interference graph has been validated or sealed.
        let (retained_sites, retained_edges) =
            super::liveness::trap_retained_interference(&plan).map_err(|_| fail())?;
        if retained_sites != sites
            || retained_edges.len() != 26
            || super::liveness::validate_trap_required_pairs(
                &plan,
                &retained_sites,
                &retained_edges,
            )
            .is_err()
        {
            return Err(fail());
        }
        let seed_result = index(shape.seed_call, SiteRole::CallResult)?;
        let step_result = index(shape.step_call, SiteRole::CallResult)?;
        for (a, b) in [(seed_result, f0), (step_result, left)] {
            let pair = (
                u16::try_from(a.min(b)).map_err(|_| fail())?,
                u16::try_from(a.max(b)).map_err(|_| fail())?,
            );
            let mut missing = retained_edges.clone();
            let position = missing.binary_search(&pair).map_err(|_| fail())?;
            missing.remove(position);
            if missing.len() + 1 != retained_edges.len()
                || super::liveness::validate_trap_required_pairs(&plan, &retained_sites, &missing)
                    .is_ok()
            {
                return Err(fail());
            }
        }
        let prefix = super::geometry::trap_seed_prefix(&plan).map_err(|_| fail())?;
        use super::plan::Publication as P;
        let expected = [
            (shape.root_entry, P::Frame, 88),
            (shape.root_entry, P::Task, 224),
            (shape.initial_let, P::FrameSlot, 288),
            (shape.initial_let, P::Task, 424),
            (shape.initial_let, P::Task, 560),
            (shape.seed_entry, P::Frame, 648),
            (shape.seed_return, P::Task, 784),
            (shape.seed_record, P::Task, 920),
            (shape.seed_record, P::Task, 1_056),
        ];
        if prefix.current() != 1_056
            || prefix.maximum_attempted() != 1_056
            || prefix.rows().len() != expected.len()
            || prefix
                .rows()
                .iter()
                .zip(expected)
                .any(|(cut, (op, publication, bytes))| {
                    cut.operation != op
                        || cut.publication != publication
                        || cut.prospective_bytes != bytes
                        || cut.limit != 1_264
                        || !cut.succeeded
                        || !cut.retained
                })
        {
            return Err(fail());
        }
        // Reconcile the independently inspected predecessor accounting and
        // exact 1263/1264 first-failure prefix. This remains a source proposal.
        let (upper, completed) =
            super::geometry::trap_neighbors(&plan, 1_264).map_err(|_| fail())?;
        let (lower, lower_completed) =
            super::geometry::trap_neighbors(&plan, 1_263).map_err(|_| fail())?;
        let expected_full = [
            88, 224, 288, 424, 560, 648, 784, 920, 1_056, 1_104, 1_152, 1_200, 1_200, 1_200, 1_200,
            1_200, 1_200, 1_200, 1_264, 1_264, 1_264,
        ];
        if !completed
            || lower_completed
            || upper.rows().len() != expected_full.len()
            || lower.rows().len() != 19
            || &upper.rows()[..9] != prefix.rows()
            || upper.current() != 1_264
            || upper.maximum_attempted() != 1_264
            || lower.current() != 1_200
            || lower.maximum_attempted() != 1_264
            || upper
                .rows()
                .iter()
                .map(|row| row.prospective_bytes)
                .ne(expected_full)
            || lower.rows().last().map(|row| {
                (
                    row.operation,
                    row.current_bytes,
                    row.prospective_bytes,
                    row.succeeded,
                )
            }) != Some((shape.step_entry, 1_200, 1_264, false))
        {
            return Err(fail());
        }
        for (lower_cut, upper_cut) in lower.rows()[..18].iter().zip(&upper.rows()[..18]) {
            let mut normalized = lower_cut.clone();
            normalized.limit = 1_264;
            if &normalized != upper_cut {
                return Err(fail());
            }
        }
        for (index, function, role) in [
            (shape.root_entry, FunctionId(3), PlanRole::Entry),
            (shape.seed_entry, FunctionId(0), PlanRole::Entry),
            (shape.step_entry, FunctionId(1), PlanRole::Entry),
            (shape.initial_let, FunctionId(3), PlanRole::Statement),
            (shape.assignment, FunctionId(3), PlanRole::Statement),
            (shape.root_return, FunctionId(3), PlanRole::Terminator),
            (shape.seed_return, FunctionId(0), PlanRole::Terminator),
            (shape.step_return, FunctionId(1), PlanRole::Terminator),
            (shape.seed_call, FunctionId(3), PlanRole::Expression),
            (shape.assigned_value, FunctionId(3), PlanRole::Expression),
            (shape.step_call, FunctionId(3), PlanRole::Expression),
            (shape.call_argument, FunctionId(3), PlanRole::Expression),
            (shape.seed_record, FunctionId(0), PlanRole::Expression),
            (shape.step_binary, FunctionId(1), PlanRole::Expression),
        ] {
            let op = plan.operations.get(index).ok_or_else(fail)?;
            if op.function != function || op.role != role {
                return Err(fail());
            }
        }
        if plan.operations.iter().any(|op| op.facts.is_some())
            || !plan.geometry.is_empty()
            || !plan.limit_suffixes.is_empty()
            || plan.maxima.is_some()
            || plan.association.is_some()
            || super::canonical::proposal(&plan).is_ok()
        {
            return Err(fail());
        }
        let original = plan.operations[shape.call_argument].expression.clone();
        plan.operations[shape.call_argument]
            .expression
            .as_mut()
            .ok_or_else(fail)?
            .kind = crate::hir::ExprKind::IntegerLiteral(999);
        if super::plan::trap_structure(&plan).is_ok() {
            return Err(fail());
        }
        plan.operations[shape.call_argument].expression = original;
        if super::plan::trap_structure(&plan)? != shape {
            return Err(fail());
        }
        super::plan::populate_trap_root_entry(&mut plan)?;
        use super::plan::{CutKind, EventCondition as C, EventKind as E, ExitTarget};
        let facts = plan.operations[shape.root_entry]
            .facts
            .as_ref()
            .ok_or_else(fail)?;
        if facts.fuel_charge != 1
            || facts.structural_depth != 0
            || !facts.slots.is_empty()
            || facts.template.iter().map(|step| step.kind).ne([
                E::Cut,
                E::OpReached,
                E::Cut,
                E::Cut,
                E::ActivationEnter,
                E::Cut,
                E::OpComplete,
            ])
            || facts.template[0].cut != Some(CutKind::Fuel)
            || facts.template[2].cut != Some(CutKind::CallDepth)
            || facts.template[3].cut != Some(CutKind::LogicalStorage)
            || facts.template[5].cut != Some(CutKind::LogicalStorage)
            || facts.template[5].condition != C::OnGrowth
            || facts.template[6].success_target == ExitTarget::TrapUnwind
            || plan
                .operations
                .iter()
                .filter(|op| op.facts.is_some())
                .count()
                != 1
            || super::canonical::proposal(&plan).is_ok()
        {
            return Err(fail());
        }
        let original_entry = plan.operations[shape.root_entry].facts.clone();
        if super::plan::populate_trap_root_entry(&mut plan).is_ok()
            || plan.operations[shape.root_entry].facts != original_entry
            || plan
                .operations
                .iter()
                .filter(|op| op.facts.is_some())
                .count()
                != 1
        {
            return Err(fail());
        }
        plan.root = FunctionId(4);
        if super::plan::trap_structure(&plan).is_ok()
            || super::liveness::trap_sites(&plan).is_ok()
            || super::geometry::trap_seed_prefix(&plan).is_ok()
            || super::liveness::trap_operand_interference(&plan).is_ok()
        {
            return Err(fail());
        }
        Ok(())
    }

    /// Inspect the complete current wide proposal and its two storage-prefix
    /// bindings without treating them as a validated plan or runtime evidence.
    pub(crate) fn check_wide_proposal_controls(&self) -> Result<(), ExecutionError> {
        use super::plan::{EventCondition as C, EventKind as E, ExitTarget, PlanRole};
        let root = self.executable().entry("wide_trap")?;
        let contract = super::admit::admit(&self.fixture, root)?;
        let mut plan = super::plan::lower(&self.fixture, &contract)?;
        // Independent original-MIR/schedule storage derivation for FA4's
        // successful nested depth followed by failed frame-reserve control.
        // This checks the storage prefix, not a successful-depth replay seal.
        let focused = super::geometry::wide_depth_storage_prefix(&plan).map_err(|_| fail())?;
        let failed = focused.rows().last().ok_or_else(fail)?;
        if failed.current_bytes != 632
            || failed.prospective_bytes != 720
            || failed.limit != 719
            || failed.succeeded
            || focused.current() != 632
            || focused.maximum_attempted() != 720
        {
            return Err(fail());
        }
        super::plan::populate_wide_proposal(&mut plan)?;
        if plan.operations.len() != 8
            || plan.operations.iter().any(|op| op.facts.is_none())
            || plan.association.is_some()
            || plan.maxima.is_some()
            || plan.geometry.is_empty()
            || plan.limit_suffixes.is_empty()
            || super::canonical::proposal(&plan).is_ok()
        {
            return Err(fail());
        }
        let cut_count = plan
            .operations
            .iter()
            .try_fold(0_usize, |count, operation| {
                count.checked_add(
                    operation
                        .facts
                        .as_ref()?
                        .template
                        .iter()
                        .filter(|step| step.kind == E::Cut)
                        .count(),
                )
            })
            .ok_or_else(fail)?;
        if plan.limit_suffixes.len() != cut_count {
            return Err(fail());
        }
        for (index, suffix) in plan.limit_suffixes.iter().enumerate() {
            let cut = plan
                .operations
                .get(suffix.operation)
                .and_then(|op| op.facts.as_ref())
                .and_then(|facts| facts.template.get(suffix.cut_template_index))
                .ok_or_else(fail)?;
            if cut.kind != E::Cut
                || cut.cut != Some(suffix.cut)
                || suffix.steps.len() < 2
                || suffix.steps.len() > 4
                || suffix.steps.first().map(|step| step.kind) != Some(E::LimitStop)
                || suffix.steps.last().map(|step| step.kind) != Some(E::Terminal)
                || suffix
                    .steps
                    .iter()
                    .any(|step| step.condition != C::OnFailure)
                || plan.limit_suffixes[..index].iter().any(|other| {
                    other.operation == suffix.operation
                        && other.cut_template_index == suffix.cut_template_index
                })
            {
                return Err(fail());
            }
        }
        for limit in [951, 952] {
            let (book, published) =
                super::geometry::wide_neighbors(&plan, limit).map_err(|_| fail())?;
            let mut bindings =
                super::geometry::wide_cut_bindings(&plan, &book).map_err(|_| fail())?;
            super::validate::wide_bindings(&plan, limit, &book, published, &bindings)?;
            if published != (limit == 952)
                || book.rows().len() != 10
                || book
                    .rows()
                    .last()
                    .map(|cut| (cut.current_bytes, cut.prospective_bytes, cut.succeeded))
                    != Some((904, 952, published))
            {
                return Err(fail());
            }
            for index in 0..bindings.len() {
                let original = bindings[index].template_index;
                bindings[index].template_index = usize::MAX;
                if super::validate::wide_bindings(&plan, limit, &book, published, &bindings).is_ok()
                {
                    return Err(fail());
                }
                bindings[index].template_index = original;
            }
        }
        let ret = plan
            .operations
            .iter()
            .position(|op| op.function == root && op.role == PlanRole::Terminator)
            .ok_or_else(fail)?;
        let binary = *plan.operations[ret].children.first().ok_or_else(fail)?;
        let facts = plan.operations[binary].facts.as_ref().ok_or_else(fail)?;
        let trap_path = [
            E::Cut,
            E::OpReached,
            E::Cut,
            E::Cut,
            E::Cut,
            E::OpSuspend,
            E::OpSuspend,
            E::SlotWrite,
            E::SlotWrite,
            E::SlotWrite,
            E::SlotWrite,
            E::RangeTrap,
            E::ActivationLeave,
            E::Terminal,
        ];
        if facts.template.len() < trap_path.len()
            || facts.template[..trap_path.len()]
                .iter()
                .map(|step| step.kind)
                .ne(trap_path)
            || facts.template[3].condition != C::OnGrowth
            || facts.template[4].condition != C::OnGrowth
            || facts.template[7..14]
                .iter()
                .any(|step| step.condition != C::OnTrap)
            || facts.template[13].success_target != ExitTarget::TrapUnwind
            || facts.template[..14]
                .iter()
                .any(|step| step.kind == E::OpComplete)
        {
            return Err(fail());
        }
        let mut original_facts = Vec::new();
        original_facts
            .try_reserve_exact(plan.operations.len())
            .map_err(|_| fail())?;
        original_facts.extend(plan.operations.iter().map(|op| op.facts.clone()));
        let original_geometry = plan.geometry.clone();
        let original_suffixes = plan.limit_suffixes.clone();
        if super::plan::populate_wide_proposal(&mut plan).is_ok()
            || plan
                .operations
                .iter()
                .map(|op| op.facts.clone())
                .ne(original_facts)
            || plan.geometry != original_geometry
            || plan.limit_suffixes != original_suffixes
        {
            return Err(fail());
        }
        Ok(())
    }

    /// Check the currently modeled wide-trap liveness graph against the
    /// admitted MIR sites, including its 951/952 geometry neighbors. This is
    /// a partial proposal check and cannot produce a ValidatedPlan.
    pub(crate) fn check_wide_liveness_controls(&self) -> Result<(), ExecutionError> {
        use super::liveness::SiteRole;
        use super::plan::PlanRole;
        use crate::{ast::BinaryOp, hir::ExprKind};
        let root = self.executable().entry("wide_trap")?;
        let contract = super::admit::admit(&self.fixture, root)?;
        let plan = super::plan::lower(&self.fixture, &contract)?;
        let (sites, edges) = super::liveness::wide_interference(&plan).map_err(|_| fail())?;
        let proof = super::liveness::validate_wide_liveness(&plan).map_err(|_| fail())?;
        if sites.len() != 6
            || edges.len() != 5
            || !std::ptr::eq(proof.plan(), &plan)
            || proof.sites() != sites.as_slice()
            || proof.colors().len() != sites.len()
        {
            return Err(fail());
        }
        let mut colors = Vec::new();
        colors.try_reserve_exact(sites.len()).map_err(|_| fail())?;
        colors.extend_from_slice(proof.colors());
        super::liveness::validate_wide_partial(&plan, &sites, &edges, &colors)
            .map_err(|_| fail())?;
        let find = |role: SiteRole,
                    predicate: &dyn Fn(&super::plan::PlanOperation) -> bool|
         -> Result<usize, ExecutionError> {
            let mut rows = sites.iter().enumerate().filter(|(_, site)| {
                site.role == role
                    && plan
                        .operations
                        .get(site.key.operation as usize)
                        .is_some_and(predicate)
            });
            let first = rows.next().map(|(index, _)| index).ok_or_else(fail)?;
            if rows.next().is_some() {
                return Err(fail());
            }
            Ok(first)
        };
        let delivery = find(SiteRole::ReturnDelivery, &|op| {
            op.function == root && op.role == PlanRole::Terminator
        })?;
        let binary = find(SiteRole::Expression, &|op| {
            op.function == root
                && matches!(
                    op.expression.as_ref().map(|expr| &expr.kind),
                    Some(ExprKind::Binary {
                        op: BinaryOp::Subtract,
                        ..
                    })
                )
        })?;
        let trap = find(SiteRole::TrapOperand, &|op| {
            op.function == root
                && matches!(
                    op.expression.as_ref().map(|expr| &expr.kind),
                    Some(ExprKind::Binary {
                        op: BinaryOp::Subtract,
                        ..
                    })
                )
        })?;
        let call = find(SiteRole::CallResult, &|op| {
            op.function == root
                && matches!(
                    op.expression.as_ref().map(|expr| &expr.kind),
                    Some(ExprKind::Call {
                        function: FunctionId(5),
                        ..
                    })
                )
        })?;
        let right = find(SiteRole::Expression, &|op| {
            op.function == root
                && matches!(
                    op.expression.as_ref().map(|expr| &expr.kind),
                    Some(ExprKind::IntegerLiteral(1))
                )
        })?;
        let seed = find(SiteRole::Expression, &|op| {
            op.function == FunctionId(5)
                && matches!(
            op.expression.as_ref().map(|expr| &expr.kind), Some(ExprKind::FormedRangeLiteral(value)) if *value == i64::MIN)
        })?;
        if sites[trap].key.operation != sites[binary].key.operation
            || sites[trap].key.within_operation != 1
            || [delivery, binary, call, right, seed]
                .iter()
                .any(|index| sites[*index].key.within_operation != 0)
            || sites.iter().any(|site| site.subject != site.key.operation)
        {
            return Err(fail());
        }
        let linked = |a: usize, b: usize| -> bool {
            let pair = (a.min(b) as u16, a.max(b) as u16);
            edges.contains(&pair) && colors[a] != colors[b]
        };
        if !linked(delivery, binary)
            || !linked(trap, call)
            || !linked(trap, right)
            || !linked(call, right)
            || !linked(call, seed)
        {
            return Err(fail());
        }
        // Swap colors globally: all interference inequalities still hold, so
        // rejection must discriminate canonical lowest-color selection.
        let mut nonlowest = colors.clone();
        for color in &mut nonlowest {
            *color = match *color {
                0 => 1,
                1 => 0,
                value => value,
            };
        }
        if nonlowest == colors
            || edges
                .iter()
                .any(|(a, b)| nonlowest[*a as usize] == nonlowest[*b as usize])
            || super::liveness::validate_wide_partial(&plan, &sites, &edges, &nonlowest).is_ok()
        {
            return Err(fail());
        }
        let mut missing = edges.clone();
        missing.remove(0);
        if super::liveness::validate_wide_partial(&plan, &sites, &missing, &colors).is_ok() {
            return Err(fail());
        }
        let mut changed = sites.clone();
        changed[trap].role = SiteRole::Expression;
        if super::liveness::validate_wide_partial(&plan, &changed, &edges, &colors).is_ok() {
            return Err(fail());
        }
        let other = self.executable().entry("short")?;
        let other_contract = super::admit::admit(&self.fixture, other)?;
        let other_plan = super::plan::lower(&self.fixture, &other_contract)?;
        if super::liveness::wide_sites(&other_plan).is_ok() {
            return Err(fail());
        }
        Ok(())
    }

    /// Exercise the existing independent MIR-correspondence guard with an
    /// unmodified structural plan and one mutation at a time. This does not
    /// exercise the still-required complete plan seal or authorize emission.
    pub(crate) fn check_structural_plan_controls(&self) -> Result<(), ExecutionError> {
        use super::plan::PlanRole;
        use crate::hir::ExprKind;
        for root_name in ["compute", "trap", "short", "wide_trap"] {
            let root = self.executable().entry(root_name)?;
            let contract = super::admit::admit(&self.fixture, root)?;
            // Each negative has its own freshly lowered positive peer so a
            // preceding mutation cannot explain the rejection.
            for mutation in 0..9 {
                let mut plan = super::plan::lower(&self.fixture, &contract)?;
                super::validate::structural(&plan)?;
                if plan.operations.len() < 2 {
                    return Err(fail());
                }
                match mutation {
                    0 => {
                        plan.operations.remove(1);
                    }
                    1 => {
                        let duplicate = plan.operations[1].clone();
                        plan.operations.insert(1, duplicate);
                    }
                    2 => plan.operations.swap(0, 1),
                    3 => plan.operations[0].function = FunctionId(usize::MAX),
                    4 => {
                        let index = plan
                            .operations
                            .iter()
                            .position(|op| !op.children.is_empty())
                            .ok_or_else(fail)?;
                        // A self-edge cannot be the next original MIR child.
                        plan.operations[index].children[0] = index;
                    }
                    5 => {
                        let op = plan
                            .operations
                            .iter_mut()
                            .find(|op| op.role == PlanRole::Expression && op.expression.is_some())
                            .ok_or_else(fail)?;
                        let original = op.expression.as_ref().ok_or_else(fail)?.clone();
                        // IfValue is outside N1's admitted expression slice.
                        op.expression.as_mut().ok_or_else(fail)?.kind = ExprKind::IfValue {
                            condition: Box::new(original.clone()),
                            then_value: Box::new(original.clone()),
                            else_value: Box::new(original),
                        };
                    }
                    6 => {
                        // A child expression's task origin is not its own
                        // synthetic function-boundary kind.
                        let op = plan
                            .operations
                            .iter_mut()
                            .find(|op| {
                                op.role == PlanRole::Expression
                                    && op.origin_kind != crate::mir::OriginKind::FunctionBoundary
                            })
                            .ok_or_else(fail)?;
                        op.origin_kind = crate::mir::OriginKind::FunctionBoundary;
                    }
                    7 => {
                        // Static nested-entry origin is its function boundary;
                        // any caller-origin failure is a distinct dynamic fact.
                        let op = plan
                            .operations
                            .iter_mut()
                            .find(|op| op.role == PlanRole::Entry && op.function != root)
                            .ok_or_else(fail)?;
                        if op.origin_kind != crate::mir::OriginKind::FunctionBoundary {
                            return Err(fail());
                        }
                        op.origin_kind = crate::mir::OriginKind::Statement;
                    }
                    8 => {
                        let index = plan
                            .operations
                            .iter()
                            .position(|op| op.role == PlanRole::Expression)
                            .ok_or_else(fail)?;
                        let different = plan
                            .operations
                            .iter()
                            .map(|op| op.origin)
                            .find(|span| *span != plan.operations[index].origin)
                            .ok_or_else(fail)?;
                        plan.operations[index].origin = different;
                    }
                    _ => return Err(fail()),
                }
                if super::validate::structural(&plan).is_ok() {
                    return Err(fail());
                }
            }
        }
        Ok(())
    }

    /// Reconcile the closed case/control descriptors without entering an engine.
    /// This checks the descriptor inventory only, not execution evidence.
    pub(crate) fn check_case_inventory() -> Result<(), ExecutionError> {
        Self::check_independent_event_ledger()?;
        // FA4's analytical focused endpoints must each identify one existing
        // frozen row; they never create extra ordinary matrix executions.
        for (index, expected) in ledger::FA4_DEPTH_EXPECTATIONS.iter().enumerate() {
            if ledger::FA4_DEPTH_EXPECTATIONS[..index]
                .iter()
                .any(|earlier| {
                    earlier.root == expected.root
                        && earlier.dimension == expected.dimension
                        && earlier.endpoint == expected.endpoint
                })
            {
                return Err(fail());
            }
            let rows = cases::rows(expected.root).ok_or_else(fail)?;
            let mut matched = rows
                .into_iter()
                .filter(|row| row.focused_depth_expectation() == Some(*expected));
            if matched.next().is_none() || matched.next().is_some() {
                return Err(fail());
            }
        }
        let focused = cases::fa4_wide_719_control();
        let before = ledger::SCHEDULE[0]
            .checked_add(ledger::SCHEDULE[1].checked_mul(4).ok_or_else(fail)?)
            .ok_or_else(fail)?;
        let attempted = before.checked_add(ledger::SCHEDULE[0]).ok_or_else(fail)?;
        if before != 632
            || attempted != 720
            || focused.controls.logical_storage != 719
            || focused.focused_depth_expectation() != Some(ledger::FA4_WIDE_719_CONTROL)
            || cases::rows("wide_trap")
                .ok_or_else(fail)?
                .contains(&focused)
        {
            return Err(fail());
        }
        let raw = ledger::RAW_NEGATIVE_THREE;
        let raw_one = ledger::RAW_ONE;
        let word = ledger::WORD_TRAP_1002;
        let wide = ledger::WIDE_TRAP_MIN_MINUS_ONE;
        let wide_math = i128::from(i64::MIN).checked_sub(1).ok_or_else(fail)?;
        let wide_bits = wide_math as u128;
        if (
            ledger::SHORT_LEFT_ORDINAL,
            ledger::SHORT_SKIPPED_RIGHT_ORDINAL,
            ledger::SHORT_AND_ARITY,
        ) != (0, 1, 2)
            || ledger::SHORT_FUEL_THREE_REACHED != 4
        {
            return Err(fail());
        }
        if (raw.kind, raw.nominal, raw.payload0, raw.payload1, raw.mask)
            != (2, 0xffff_fffd, (-3_i64) as u64, 0, 0)
            || (
                raw_one.kind,
                raw_one.nominal,
                raw_one.payload0,
                raw_one.payload1,
                raw_one.mask,
            ) != (2, 0xffff_fffd, 1, 0, 0)
            || (
                word.kind,
                word.nominal,
                word.payload0,
                word.payload1,
                word.mask,
            ) != (4, 0, (999_i128 - i128::from(-3_i64)) as u64, 0, 0)
            || (
                wide.kind,
                wide.nominal,
                wide.payload0,
                wide.payload1,
                wide.mask,
            ) != (4, 2, wide_bits as u64, (wide_bits >> 64) as u64, 0)
        {
            return Err(fail());
        }
        for expected in ledger::WIDE_PUBLICATION_NEIGHBORS {
            let row = ledger::STORAGE_NEIGHBORS
                .iter()
                .find(|row| row.root == "wide_trap" && row.limit == expected.limit)
                .ok_or_else(fail)?;
            if row.outcome != expected.primary
                || expected.storage_before != ledger::WIDE_951_LEFT_STORAGE
                || expected.requested != ledger::WIDE_951_PROSPECTIVE_STORAGE
                || expected.storage_before.checked_add(48) != Some(expected.requested)
                || expected.literal_publishes != (expected.requested <= expected.limit)
                || expected.parent_completes
                || expected.parent_prefix_records != ledger::WIDE_951_BINARY_PARENT_EVENTS
                || expected.parent_suspended_at_terminal == expected.literal_publishes
                || expected.trapping_parent_records
                    != (if expected.literal_publishes {
                        Some(ledger::WIDE_952_TRAPPING_BINARY_EVENTS)
                    } else {
                        None
                    })
            {
                return Err(fail());
            }
        }
        for expected in ledger::FUEL_NEIGHBORS {
            let row = Self::case_rows(expected.root)
                .ok_or_else(fail)?
                .into_iter()
                .find(|row| row.dimension == "fuel" && row.controls.fuel == expected.fuel)
                .ok_or_else(fail)?;
            if row.primary != expected.outcome
                || row.required_retained_state != expected.retained_state
                || row.delivery_expected() != expected.delivered
            {
                return Err(fail());
            }
        }
        if controls::CONTROLS.is_empty() {
            return Err(fail());
        }
        for (index, control) in controls::CONTROLS.iter().enumerate() {
            if !control.requires_paired_positive
                || control.id.is_empty()
                || controls::CONTROLS[..index]
                    .iter()
                    .any(|earlier| earlier.id == control.id)
            {
                return Err(fail());
            }
        }
        // Descriptor completeness only. The actual per-invocation driver must
        // still exercise both routes and retain each distinct malformed trace.
        for id in [
            "fa5_trapping_operation_completes",
            "fa5_abandoned_ancestor_completes",
            "fa5_lawful_completion_missing",
            "fa5_count_preserving_completion_swap",
            "fa5_completion_next_work_redirected",
        ] {
            let mut matches = controls::CONTROLS.iter().filter(|row| row.id == id);
            let row = matches.next().ok_or_else(fail)?;
            if matches.next().is_some()
                || row.guard != controls::Guard::LocalReplay
                || row.expected != controls::Classification::MalformedInconclusive
                || !row.requires_paired_positive
                || row.route_scope() != controls::RouteScope::Both
            {
                return Err(fail());
            }
        }
        for nominal in ledger::NOMINAL {
            let rows = Self::case_rows(nominal.root).ok_or_else(fail)?;
            let expected = if nominal.root == "compute" { 17 } else { 13 };
            if rows.len() != expected {
                return Err(fail());
            }
            // Check row identities against the frozen endpoints independently
            // of the descriptor builder's iteration over the ledger tables.
            // This is an inventory guard, not evidence of execution history.
            let expected_fuel: &[u64] = match nominal.root {
                "compute" => &[26, 27, 31, 32, 1674, 1675],
                "trap" => &[17, 18],
                "short" => &[3, 4],
                "wide_trap" => &[7, 8],
                _ => return Err(fail()),
            };
            let expected_storage: &[u64] = match nominal.root {
                "compute" => &[1327, 1328],
                "trap" => &[1263, 1264],
                "short" => &[543, 544],
                "wide_trap" => &[951, 952],
                _ => return Err(fail()),
            };
            if rows
                .iter()
                .filter(|row| row.dimension == "fuel")
                .map(|row| row.controls.fuel)
                .ne(expected_fuel.iter().copied())
                || rows
                    .iter()
                    .filter(|row| row.dimension == "storage")
                    .map(|row| row.controls.logical_storage)
                    .ne(expected_storage.iter().copied())
                || rows
                    .iter()
                    .filter(|row| row.dimension == "call_depth")
                    .map(|row| row.controls.call_depth)
                    .ne([1, 2])
                || rows
                    .iter()
                    .filter(|row| row.dimension == "expression_depth")
                    .map(|row| row.controls.expression_depth)
                    .ne([1, 2])
            {
                return Err(fail());
            }
            // Each nominal endpoint is an existing FC6 matrix descriptor.
            // Independently require its frozen FA4 pair; a missing ledger
            // entry must not silently leave that endpoint unchecked.
            let (expected_call, expected_expression) = match nominal.root {
                "compute" | "trap" | "wide_trap" => (2, 2),
                "short" => (1, 2),
                _ => return Err(fail()),
            };
            for (dimension, endpoint) in [
                ("call_depth", 2_u64),
                ("expression_depth", 2_u64),
                ("fuel", nominal.fuel),
                ("storage", nominal.logical_storage),
            ] {
                let mut matching = rows.iter().filter(|row| {
                    row.dimension == dimension
                        && match dimension {
                            "call_depth" => u64::from(row.controls.call_depth) == endpoint,
                            "expression_depth" => {
                                u64::from(row.controls.expression_depth) == endpoint
                            }
                            "fuel" => row.controls.fuel == endpoint,
                            "storage" => row.controls.logical_storage == endpoint,
                            _ => false,
                        }
                });
                let row = matching.next().ok_or_else(fail)?;
                if matching.next().is_some()
                    || row.focused_depth_expectation()
                        != Some(ledger::DepthExpectation {
                            root: nominal.root,
                            dimension,
                            endpoint,
                            call: expected_call,
                            expression: expected_expression,
                        })
                {
                    return Err(fail());
                }
            }
            for dimension in [
                "zero_fuel",
                "zero_call_depth",
                "zero_expression_depth",
                "zero_storage",
                "event_exhaustion",
            ] {
                if rows.iter().filter(|row| row.dimension == dimension).count() != 1 {
                    return Err(fail());
                }
            }
            for row in rows {
                if row.root != nominal.root
                    || row.controls.slots != ledger::SLOT_CAPACITY
                    || (row.dimension != "event_exhaustion"
                        && row.controls.events != ledger::EVENT_CAPACITY)
                    || (row.dimension == "event_exhaustion"
                        && (row.controls.events != 1
                            || row.boundary != Boundary::EvidenceExhausted))
                {
                    return Err(fail());
                }
                if matches!(row.primary, ledger::Outcome::RangeTrap(_)) {
                    let expected = match nominal.root {
                        "trap" => (0, 1002),
                        "wide_trap" => (2, -9_223_372_036_854_775_809_i128),
                        _ => return Err(fail()),
                    };
                    if row.expected_trap() != Some(expected) {
                        return Err(fail());
                    }
                } else if row.expected_trap().is_some() {
                    return Err(fail());
                }
                let fixed = row.controls;
                let one_dimension = match row.dimension {
                    "zero_fuel" | "fuel" => {
                        fixed.call_depth == 2
                            && fixed.expression_depth == 2
                            && fixed.logical_storage == nominal.logical_storage
                    }
                    "zero_call_depth" | "call_depth" => {
                        fixed.fuel == nominal.fuel
                            && fixed.expression_depth == 2
                            && fixed.logical_storage == nominal.logical_storage
                    }
                    "zero_expression_depth" | "expression_depth" => {
                        fixed.fuel == nominal.fuel
                            && fixed.call_depth == 2
                            && fixed.logical_storage == nominal.logical_storage
                    }
                    "zero_storage" | "storage" => {
                        fixed.fuel == nominal.fuel
                            && fixed.call_depth == 2
                            && fixed.expression_depth == 2
                    }
                    "event_exhaustion" => {
                        fixed.fuel == nominal.fuel
                            && fixed.call_depth == 2
                            && fixed.expression_depth == 2
                            && fixed.logical_storage == nominal.logical_storage
                    }
                    _ => false,
                };
                if !one_dimension {
                    return Err(fail());
                }
                let zero_control = match row.dimension {
                    "zero_fuel" => Some(fixed.fuel == 0),
                    "zero_call_depth" => Some(fixed.call_depth == 0),
                    "zero_expression_depth" => Some(fixed.expression_depth == 0),
                    "zero_storage" => Some(fixed.logical_storage == 0),
                    _ => None,
                };
                if let Some(is_zero) = zero_control {
                    if !is_zero
                        || row.boundary != Boundary::PreEntry
                        || row.primary != ledger::Outcome::InvalidLimit
                    {
                        return Err(fail());
                    }
                } else if row.boundary == Boundary::PreEntry {
                    return Err(fail());
                }
            }
        }
        Ok(())
    }

    /// Reconcile EV2's independently authored census and ceilings by checked
    /// arithmetic. These values constrain later observations; matching a
    /// total here does not prove an emitted event or dynamic execution.
    fn check_independent_event_ledger() -> Result<(), ExecutionError> {
        if ledger::EVENT_BYTES != 48
            || ledger::SLOT_CAPACITY != 16
            || ledger::EVENT_CAPACITY != 16_384
        {
            return Err(fail());
        }
        let carrier_bytes = 160_usize
            .checked_add(64)
            .and_then(|n| n.checked_add(128))
            .and_then(|n| n.checked_add(16 * 48))
            .and_then(|n| n.checked_add(16_384 * ledger::EVENT_BYTES))
            .ok_or_else(fail)?;
        if carrier_bytes != ledger::CARRIER_BYTES {
            return Err(fail());
        }
        let mut largest_bound = 0_u32;
        for (((nominal, census), generations), bounds) in ledger::NOMINAL
            .iter()
            .zip(&ledger::OPERATION_CENSUS)
            .zip(&ledger::GENERATIONS)
            .zip(&ledger::EVENT_BOUNDS)
        {
            if nominal.root != census.root
                || nominal.root != generations.root
                || nominal.root != bounds.root
            {
                return Err(fail());
            }
            let sum = |items: &[u32]| {
                items
                    .iter()
                    .try_fold(0_u32, |total, item| total.checked_add(*item))
            };
            if sum(&[
                census.static_entries,
                census.static_statements,
                census.static_terminators,
                census.static_expressions,
            ]) != Some(nominal.static_ops)
                || sum(&[
                    census.dynamic_entries,
                    census.dynamic_statements,
                    census.dynamic_terminators,
                    census.dynamic_expressions,
                ]) != Some(nominal.reached)
                || sum(&[
                    nominal.reached,
                    census.dynamic_entries,
                    census.dynamic_expressions,
                    census.storage_cuts,
                ]) != Some(nominal.cuts)
                || sum(&[
                    generations.expression_outputs,
                    generations.parameters,
                    generations.locals,
                    generations.trap_operands,
                    generations.root_delivery,
                ]) != Some(generations.total)
                || generations.total != nominal.generations
                || bounds.cuts != nominal.cuts
                || bounds.reached != nominal.reached
                || bounds.slot_lifecycle != generations.total.checked_mul(5).ok_or_else(fail)?
                || sum(&[
                    bounds.cuts,
                    bounds.reached,
                    bounds.completed,
                    bounds.suspensions,
                    bounds.activations,
                    bounds.branch_delivery_terminal,
                    bounds.slot_lifecycle,
                    bounds.field_mutations,
                ]) != Some(bounds.sum)
                || bounds.sum != nominal.event_bound
            {
                return Err(fail());
            }
            largest_bound = largest_bound.max(bounds.sum);
        }
        let compute = ledger::OPERATION_CENSUS
            .iter()
            .find(|row| row.root == "compute")
            .ok_or_else(fail)?;
        let compute_cuts = ledger::COMPUTE_STORAGE_CUTS
            .iter()
            .try_fold(0_u32, |total, (_, count)| total.checked_add(*count))
            .ok_or_else(fail)?;
        if compute_cuts != compute.storage_cuts
            || largest_bound.checked_add(4).and_then(|n| n.checked_add(1))
                != Some(ledger::EVENT_ENVELOPE)
            || ledger::EVENT_CAPACITY.checked_sub(ledger::EVENT_ENVELOPE)
                != Some(ledger::EVENT_SLACK)
        {
            return Err(fail());
        }
        Ok(())
    }

    /// Static closure, origin, operation and schedule checks only. A caller
    /// must still establish all EV2 dynamic, geometry and evidence obligations.
    pub(crate) fn check_structural_ledger(&self) -> Result<(), ExecutionError> {
        for row in ledger::FUNCTION_ORIGINS {
            let span = self
                .executable()
                .program
                .function(FunctionId(row.function as usize))
                .span();
            if span.line != row.line as usize
                || span.column != row.column as usize
                || span.start != row.byte_start as usize
                || span.end != row.byte_end as usize
            {
                return Err(fail());
            }
        }
        for row in ledger::ORIGINS {
            let origin = self.executable().origin(
                FunctionId(row.function as usize),
                BasicBlockId(row.block as usize),
            )?;
            let kind = match row.kind {
                "Statement" => OriginKind::Statement,
                "If" => OriginKind::If,
                "While" => OriginKind::While,
                _ => return Err(fail()),
            };
            if origin.kind != kind
                || origin.span.line != row.line as usize
                || origin.span.column != row.column as usize
                || origin.span.start != row.byte_start as usize
                || origin.span.end != row.byte_end as usize
            {
                return Err(fail());
            }
        }
        for (row, counts) in ledger::NOMINAL.iter().zip(ledger::OPERATION_CENSUS.iter()) {
            let root = self.executable().entry(row.root)?;
            if root.0 != row.function_id as usize || row.root != counts.root {
                return Err(fail());
            }
            let contract = super::admit::admit(&self.fixture, root)?;
            let independent = super::admit::admit(&self.fixture, root)?;
            if !contract.same_approval(&independent)
                || contract.functions().len() != row.closure.len()
                || !contract
                    .functions()
                    .iter()
                    .zip(row.closure)
                    .all(|(id, expected)| id.0 == *expected as usize)
                || contract
                    .schedule()
                    .quantities()
                    .take(8)
                    .ne(ledger::SCHEDULE.into_iter().map(|n| n as usize))
            {
                return Err(fail());
            }
            let plan = super::plan::lower(&self.fixture, &contract)?;
            super::validate::structural(&plan)?;
            if plan.operations.len() != row.static_ops as usize
                || counts.static_entries
                    + counts.static_statements
                    + counts.static_terminators
                    + counts.static_expressions
                    != row.static_ops
            {
                return Err(fail());
            }
        }
        Ok(())
    }
}
