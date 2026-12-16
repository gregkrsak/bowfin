//! Original-approval and source checks for the isolated dictionary-plan route.

use super::{
    accounted_compute_cut_ledger::ComputeCut, accounted_occurrences::OrderedNominal,
    admit::AdmittedAttempt, compute_join_budget::Budget, compute_joined_evidence,
    dictionary_plan_compare, dictionary_plan_decode::Decoded, dictionary_plan_encode::Profile,
    joined_characterization::phase, plan::NativePlanV1,
};
use crate::{execution::ExecutionError, hir::FunctionId};

/// Hold the originating admission through decoding and source comparison.
pub(super) struct Original<'held, 'fixture, 'attempt> {
    admission: &'held AdmittedAttempt<'fixture, 'attempt>,
}

impl<'held, 'fixture, 'attempt> Original<'held, 'fixture, 'attempt> {
    pub(super) fn retain(admission: &'held AdmittedAttempt<'fixture, 'attempt>) -> Self {
        Self { admission }
    }
}

/// A successful local comparison returns the source timeline digest.
pub(super) fn check<'p>(
    origin: Original<'_, '_, '_>,
    presented: &AdmittedAttempt<'_, '_>,
    profile: Profile,
    decoded: &Decoded<'_, '_>,
    plan: &'p NativePlanV1<'p>,
    (cuts, ordered, geometry_order): (&'p [ComputeCut], &OrderedNominal, &[usize]),
    budget: &Budget<'_, '_, '_>,
) -> Result<[u8; 32], ExecutionError> {
    let admitted = origin.admission;
    let attempt = admitted.attempt();
    phase("p2/authority", attempt);
    budget.require_attempt(attempt)?;
    budget.work(7)?;
    let original = admitted.contract();
    if !original.same_approval(presented.contract())
        || !std::ptr::eq(original, presented.contract())
        || !std::ptr::eq(attempt, presented.attempt())
        || !std::ptr::eq(original.executable, plan.executable)
        || !std::ptr::eq(attempt.fixture(), plan.fixture)
    {
        return Err(ExecutionError::integrity(
            "N1 dictionary plan original approval",
        ));
    }
    if profile != Profile::RESTRICTED_COMPUTE
        || original.entry() != FunctionId(2)
        || attempt.root() != original.entry()
        || plan.root != original.entry()
    {
        return Err(ExecutionError::integrity(
            "N1 dictionary plan selected profile",
        ));
    }
    phase("p2/source", attempt);
    let (maxima, timeline) = compute_joined_evidence::check_dictionary_source(
        admitted,
        plan,
        cuts,
        ordered,
        geometry_order,
        budget,
    )?;
    phase("p2/compare", attempt);
    dictionary_plan_compare::check(decoded, admitted, plan, geometry_order, maxima, budget)?;
    phase("p2/binding", attempt);
    budget.work(timeline.len())?;
    Ok(timeline)
}
