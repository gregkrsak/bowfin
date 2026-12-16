//! Canonical fact and suffix order for the live accounted compute owner.

use super::super::{
    accounted_occurrences::OrderedNominal, admit::AdmittedAttempt, compute_join_budget::Budget,
    compute_limit_frontier, compute_loop_colors::LoopSource, validate,
};
use super::{
    compute_loop_next, CutKind, EventCondition, EventKind, Fa8OccurrenceCase, LimitSuffix,
    NativePlanV1, OperationFacts, PlanOperation,
};
use crate::execution::ExecutionError;

const VARIANTS: [u32; 2] = [1, 2];

/// A borrow of the checked owner in source operation order. The fixed suffix
/// slice has been matched to that order and each operation's written cuts.
/// The two occurrence representatives dispatch first-use and reuse in order.
pub(in crate::execution::native) struct FactSchedule<'p, 'a> {
    candidate: &'p NativePlanV1<'a>,
    binding: usize,
    visits: usize,
    suffixes: usize,
}

impl<'a> FactSchedule<'_, 'a> {
    pub(super) fn plan(&self) -> &NativePlanV1<'a> {
        self.candidate
    }

    pub(super) fn operations(&self) -> &[PlanOperation] {
        &self.candidate.operations
    }

    pub(super) fn fixed_suffixes(&self) -> &[LimitSuffix] {
        &self.candidate.limit_suffixes
    }

    pub(super) fn qualified(&self) -> usize {
        self.binding
    }

    pub(super) fn variants(&self) -> [u32; 2] {
        VARIANTS
    }

    pub(super) fn census(&self) -> (usize, usize, usize, usize, usize) {
        let operations = self.candidate.operations.len();
        (
            operations,
            operations - 1,
            VARIANTS.len(),
            self.visits,
            self.suffixes,
        )
    }
}

fn rejected() -> ExecutionError {
    ExecutionError::integrity("N1 compute canonical fact/suffix schedule")
}

pub(in crate::execution::native) fn check_facts_and_suffixes<'p, 'a>(
    plan: &'p NativePlanV1<'a>,
    admitted: &AdmittedAttempt<'_, '_>,
    source: &LoopSource,
    ordered: &OrderedNominal,
    budget: &Budget<'_, '_, '_>,
) -> Result<FactSchedule<'p, 'a>, ExecutionError> {
    let attempt = admitted.attempt();
    budget.require_attempt(attempt)?;
    let original = admitted.contract();
    budget.work(1)?;
    if !std::ptr::eq(plan.fixture, attempt.fixture())
        || plan.association.is_some()
        || plan.maxima.is_some()
    {
        return Err(rejected());
    }
    validate::structural_approval_accounted(plan, original, budget)?;
    validate::edges_accounted(plan, original, budget)?;
    validate::relationships_accounted(plan, budget)?;

    budget.work(1)?;
    let binding = source.shape.next_let;
    let owner = plan.operations.get(binding).ok_or_else(rejected)?;
    let qualified = plan.qualified_next_let.as_ref().ok_or_else(rejected)?;
    let (owned, visits, sizes, suffix_count) = qualified.summary();
    if owner.facts.is_some()
        || (owned, sizes, suffix_count) != (binding, [9, 10], 6)
        || u32::try_from(visits).ok() != source.occurrences.get(binding).copied()
    {
        return Err(rejected());
    }
    for (occurrence, expected) in VARIANTS
        .into_iter()
        .zip([Fa8OccurrenceCase::First, Fa8OccurrenceCase::Reused])
    {
        budget.work(1)?;
        let (selection, _, _) = qualified
            .schedule_variant(occurrence)
            .ok_or_else(rejected)?;
        if selection != expected {
            return Err(rejected());
        }
    }

    let mut fixed = plan.limit_suffixes.iter();
    let mut suffixes = 0;
    for (operation, owner) in plan.operations.iter().enumerate() {
        budget.work(1)?;
        if operation == binding {
            continue;
        }
        let facts = owner.facts.as_ref().ok_or_else(rejected)?;
        suffixes += check_cuts(plan, source, operation, facts, &mut fixed, budget)?;
    }
    budget.work(1)?;
    if fixed.next().is_some() {
        return Err(rejected());
    }

    for occurrence in VARIANTS {
        budget.work(1)?;
        let (_, facts, descriptors) = qualified
            .schedule_variant(occurrence)
            .ok_or_else(rejected)?;
        let mut descriptors = descriptors.iter();
        suffixes += check_cuts(plan, source, binding, facts, &mut descriptors, budget)?;
        budget.work(1)?;
        if descriptors.next().is_some() {
            return Err(rejected());
        }
    }
    compute_loop_next::check_accounted_facts(plan, admitted, source, budget)?;
    compute_loop_next::check_accounted_qualification(plan, admitted, source, ordered, budget)?;

    budget.work(1)?;
    Ok(FactSchedule {
        candidate: plan,
        binding,
        visits,
        suffixes,
    })
}

fn check_cuts(
    plan: &NativePlanV1<'_>,
    source: &LoopSource,
    operation: usize,
    facts: &OperationFacts,
    suffixes: &mut std::slice::Iter<'_, LimitSuffix>,
    budget: &Budget<'_, '_, '_>,
) -> Result<usize, ExecutionError> {
    let mut storage_ordinal = Some(0u16);
    let mut count = 0;
    let work = |units| budget.work(units);
    for (index, row) in facts.template.iter().enumerate() {
        budget.work(1)?;
        let Some(kind) = row.cut else {
            if row.kind == EventKind::Cut {
                return Err(rejected());
            }
            continue;
        };
        let ordinal = if kind == CutKind::LogicalStorage {
            let ordinal = storage_ordinal;
            storage_ordinal = if row.condition == EventCondition::OnGrowth {
                None
            } else {
                storage_ordinal.and_then(|at| at.checked_add(1))
            };
            ordinal
        } else {
            None
        };
        budget.work(1)?;
        let suffix = suffixes.next().ok_or_else(rejected)?;
        if row.kind != EventKind::Cut
            || (
                suffix.operation,
                suffix.cut_template_index,
                suffix.cut,
                suffix.storage_ordinal,
            ) != (operation, index, kind, ordinal)
        {
            return Err(rejected());
        }
        compute_limit_frontier::check_suffix(
            plan,
            source.shape.root_entry,
            &facts.template,
            suffix,
            &work,
        )?;
        // The checked stop payload identifies the same semantic meter as
        // this source-selected cut, even if a growth cut is conditional.
        budget.work(1)?;
        let stopped = suffix.steps.first().ok_or_else(rejected)?;
        if (&row.subject, &row.payload0, &row.payload1)
            != (&stopped.subject, &stopped.payload0, &stopped.payload1)
        {
            return Err(rejected());
        }
        count += 1;
    }
    Ok(count)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QualificationFault {
    OmitVariant,
    DuplicateVariant,
    DualOwnership,
    ReuseCutIndex,
    OccurrenceLink,
}

/// Mutate only existing payload or move an existing fact. No control may
/// allocate or produce an unaccounted owner outside the disposable proposal.
pub(super) fn corrupt_qualification(
    plan: &mut NativePlanV1<'_>,
    fault: QualificationFault,
    budget: &Budget<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    budget.work(1)?;
    if let QualificationFault::DualOwnership = fault {
        let qualified = plan.qualified_next_let.as_ref().ok_or_else(rejected)?;
        let operation = qualified.operation();
        let [root, .., binding] = plan.operations.get_mut(..=operation).ok_or_else(rejected)?
        else {
            return Err(rejected());
        };
        if binding.facts.is_some() || root.facts.is_none() {
            return Err(rejected());
        }
        std::mem::swap(&mut binding.facts, &mut root.facts);
        return Ok(());
    }
    let qualified = plan.qualified_next_let.as_mut().ok_or_else(rejected)?;
    qualified.corrupt_schedule(fault)
}
