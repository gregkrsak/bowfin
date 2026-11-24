//! Private readiness gates for the original FC6 fixture.
use super::super::ExecutionError;
use super::{
    fixture::{run_accounted_slice, Fixture, Request},
    fixture_test::FixtureApproval,
    plan::{self, Backend},
    validate,
};

const FROZEN_ROOTS: [&str; 4] = ["compute", "trap", "short", "wide_trap"];
const MISSING_FACTS: &str = "N1 missing EV2 operation facts in retained original closure";
const CARRIER_LEDGER_GAP: &str =
    "N1 complete independently validated carrier-event ledger unavailable";
const VIEW_GAP: &str = "N1 complete engine-specific validated views unavailable";

fn prepare() -> Result<(), ExecutionError> {
    FixtureApproval::check_preparation_rejections()?;
    FixtureApproval::check_case_inventory()?;
    let fixture = FixtureApproval::prepare(FixtureApproval::frozen_bytes())?;
    fixture.check_distinct_approval()?;
    fixture.check_root_admission_controls()?;
    fixture.check_incomplete_canonical_controls()?;
    fixture.check_structural_ledger()?;
    fixture.check_structural_plan_controls()?;
    fixture.check_fa3_relationship_controls()?;
    fixture.check_fa4_depth_site_controls()?;
    fixture.check_task_origin_proposals()?;
    fixture.check_short_template_controls()?;
    fixture.check_short_proposal_controls()?;
    fixture.check_compute_structure_controls()?;
    fixture.check_trap_structure_controls()?;
    fixture.check_wide_liveness_controls()?;
    fixture.check_wide_proposal_controls()?;
    Ok(())
}

fn checked_compute_seed<'a>(
    mut plan: plan::NativePlanV1<'a>,
    original: &super::super::contract::Contract<'_>,
) -> Result<plan::NativePlanV1<'a>, ExecutionError> {
    use super::{compute_plan, compute_state_lifetime, events};
    let seed = plan::compute_seed_operations::propose(&plan, original)?;
    let exits = compute_state_lifetime::exits(&plan, original)?;
    events::compute_seed_hold::check(&plan, original)?;
    let colors = events::compute_seed_hold::colors(&plan, original)?;
    if !events::compute_seed_event_order::check_all_paths(&plan, original, colors) {
        return Err(ExecutionError::integrity(
            "N1 seed custody failed-cut correspondence",
        ));
    }
    let geometry = compute_plan::seed_initialization_geometry(&plan)
        .map_err(|_| ExecutionError::integrity("N1 seed custody geometry"))?;
    if !plan.geometry.is_empty()
        || seed
            .facts
            .iter()
            .any(|(operation, _)| plan.operations[*operation].facts.is_some())
        || seed.suffixes.iter().any(|suffix| {
            plan.limit_suffixes.iter().any(|old| {
                (old.operation, old.cut_template_index)
                    == (suffix.operation, suffix.cut_template_index)
            })
        })
    {
        return Err(ExecutionError::integrity(
            "N1 duplicate seed facts installation",
        ));
    }
    plan.limit_suffixes
        .try_reserve_exact(seed.suffixes.len() + 7)
        .map_err(|_| ExecutionError::integrity("N1 seed suffix storage"))?;
    // The plan is owned by this call until its tentative entries agree with
    // the independent carrier-prefix check.
    plan::compute_initial_let::install(&mut plan, original, exits)?;
    for (operation, facts) in seed.facts {
        plan.operations[operation].facts = Some(facts);
    }
    plan.limit_suffixes.extend(seed.suffixes);
    plan.limit_suffixes
        .sort_unstable_by_key(|suffix| (suffix.operation, suffix.cut_template_index));
    plan.geometry = geometry.rows().to_vec();
    if !events::compute_seed_event_order::check_installed(&plan, original, colors) {
        return Err(ExecutionError::integrity(
            "N1 seed custody installed-template correspondence",
        ));
    }
    Ok(plan)
}

fn add_compute_facts(
    plan: &mut plan::NativePlanV1<'_>,
    facts: impl IntoIterator<Item = (usize, plan::OperationFacts)>,
    suffixes: Vec<plan::LimitSuffix>,
) -> Result<(), ExecutionError> {
    let invalid = || ExecutionError::integrity("N1 compute operation installation");
    for (operation, facts) in facts {
        let row = plan.operations.get_mut(operation).ok_or_else(invalid)?;
        if row.facts.is_some() || operation == 8 {
            return Err(invalid());
        }
        row.facts = Some(facts);
    }
    plan.limit_suffixes
        .try_reserve_exact(suffixes.len())
        .map_err(|_| invalid())?;
    for suffix in suffixes {
        let template = &plan
            .operations
            .get(suffix.operation)
            .and_then(|op| op.facts.as_ref())
            .ok_or_else(invalid)?
            .template;
        if template
            .get(suffix.cut_template_index)
            .and_then(|step| step.cut)
            != Some(suffix.cut)
            || plan.limit_suffixes.iter().any(|earlier| {
                (earlier.operation, earlier.cut_template_index)
                    == (suffix.operation, suffix.cut_template_index)
            })
        {
            return Err(invalid());
        }
        plan.limit_suffixes.push(suffix);
    }
    Ok(())
}

pub(super) fn checked_compute_plan<'a>(
    mut candidate: plan::NativePlanV1<'a>,
    original: &super::super::contract::Contract<'_>,
) -> Result<plan::NativePlanV1<'a>, ExecutionError> {
    plan::populate_compute_root_entry(&mut candidate)?;
    validate::compute_root_entry_shape(&candidate)?;
    candidate = checked_compute_seed(candidate, original)?;
    plan::populate_compute_gotos(&mut candidate, original)?;
    let colors = super::compute_loop_colors::colors(&candidate, original)?;
    let branches = plan::compute_loop_branches::propose(&candidate, original, &colors)?;
    let assignments = plan::compute_loop_assignments::propose(&candidate, original, &colors)?;
    let callee = plan::compute_step_operations::propose(&candidate, original, &colors)?;
    let exit = plan::compute_exit_operations::propose(&candidate, original, &colors)?;
    let [Some(state), Some(local), Some(result), Some(argument)] =
        [colors[1], colors[8], colors[9], colors[10]]
    else {
        return Err(ExecutionError::integrity("N1 compute loop next colors"));
    };
    let plan::compute_loop_next::NextOperations {
        binding,
        common,
        common_limits,
    } = plan::compute_loop_next::propose(&candidate, original, [state, local, result, argument])?;
    add_compute_facts(&mut candidate, branches.facts, branches.suffixes)?;
    add_compute_facts(&mut candidate, assignments.facts, assignments.suffixes)?;
    add_compute_facts(&mut candidate, callee.facts, callee.suffixes)?;
    add_compute_facts(&mut candidate, exit.facts, exit.suffixes)?;
    add_compute_facts(&mut candidate, common, common_limits)?;
    plan::compute_loop_next::install(&mut candidate, original, binding)?;

    let geometry = super::compute_plan::nominal_complete_geometry(&candidate)
        .map_err(|_| ExecutionError::integrity("N1 complete compute geometry"))?;
    if !geometry.rows().starts_with(&candidate.geometry) {
        return Err(ExecutionError::integrity(
            "N1 compute loop changed seed geometry",
        ));
    }
    candidate.geometry = geometry.rows().to_vec();
    super::compute_limit_frontier::install_root_suffixes(&mut candidate)?;
    candidate
        .limit_suffixes
        .sort_unstable_by_key(|suffix| (suffix.operation, suffix.cut_template_index));
    super::compute_inventory::check(&candidate, original)?;
    super::compute_return_evidence::check(&candidate, original)?;
    Ok(candidate)
}

/// Check the retained source before reporting missing operation coverage.
/// The partial candidates and their checks do not produce a plan seal.
fn require_ev2_plan_coverage() -> Result<(), ExecutionError> {
    let fixture = Fixture::prepare(Fixture::frozen_bytes())?;
    let mut first_gap = None;
    for name in FROZEN_ROOTS {
        let root = fixture.executable().entry(name)?;
        let original = super::admit::admit(&fixture, root)?;
        let mut candidate = plan::lower(&fixture, &original)?;
        validate::structural_approval(&candidate, &original, root)?;
        validate::relationships(&candidate)?;
        validate::edges(&candidate)?;
        match name {
            "compute" => {
                candidate = checked_compute_plan(candidate, &original)?;
            }
            "trap" => {
                plan::populate_trap_nominal_fragments(&mut candidate)?;
                plan::check_trap_nominal_fragments(&candidate)?;
            }
            "short" => {
                plan::populate_short_proposal(&mut candidate)?;
                validate::short_template_linkage(&candidate)?;
                validate::short_template_shapes(&candidate)?;
                validate::short_all_limit_suffixes(&candidate)?;
            }
            "wide_trap" => {
                plan::populate_wide_proposal(&mut candidate)?;
                plan::attach_wide_metadata_proposal(&mut candidate, Backend::DirectLlvm)?;
                plan::inspect_wide_retained_candidate(
                    &candidate,
                    &original,
                    root,
                    Backend::DirectLlvm,
                )?;
            }
            _ => return Err(ExecutionError::integrity("N1 unexpected frozen root")),
        }
        if let Some(index) =
            (0..candidate.operations.len()).find(|&index| !candidate.has_operation_facts(index))
        {
            if first_gap.is_none() {
                let operation = &candidate.operations[index];
                #[cfg(test)]
                eprintln!(
                    "first absent local facts: root {name}, op {index}, function {}, bb{}:{}, {:?}, [{},{})",
                    operation.function.0,
                    operation.block.0,
                    operation.statement,
                    operation.role,
                    operation.origin.start,
                    operation.origin.end,
                );
                first_gap = Some(MISSING_FACTS);
            }
        }
    }
    if let Some(gap) = first_gap {
        return Err(ExecutionError::integrity(gap));
    }
    // Every operation carrying facts would be necessary, but later proof still
    // has to reconcile all dynamic rows and prove the complete budget contract.
    Err(ExecutionError::integrity(
        "N1 independently validated all-path EV2 plan unavailable",
    ))
}

pub(crate) fn emit() -> Result<(), ExecutionError> {
    prepare()?;
    for name in FROZEN_ROOTS {
        let fixture = Fixture::prepare(Fixture::frozen_bytes())?;
        let root = fixture.executable().entry(name)?;
        let request = Request::new(fixture, root)?;
        run_accounted_slice(&request, 4_000_000, 20_000_000)?;
    }
    plan::check_compute_interpreter(false)?;
    require_ev2_plan_coverage()?;
    Err(ExecutionError::integrity(CARRIER_LEDGER_GAP))
}

pub(crate) fn matrix() -> Result<(), ExecutionError> {
    prepare()?;
    super::interpreter_short_cuts::check()?;
    super::interpreter_capture_fit::check()?;
    plan::check_compute_interpreter(false)?;
    plan::check_trap_interpreter(false)?;
    plan::check_frozen_nominal_paths()?;
    require_ev2_plan_coverage()?;
    Err(ExecutionError::integrity(VIEW_GAP))
}

#[test]
fn seed_custody_installs_only_original_local_facts() {
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let original = super::admit::admit(&fixture, root).unwrap();
    let mut candidate = plan::lower(&fixture, &original).unwrap();
    plan::populate_compute_root_entry(&mut candidate).unwrap();
    candidate = checked_compute_seed(candidate, &original).unwrap();
    plan::populate_compute_gotos(&mut candidate, &original).unwrap();
    let installed: Vec<_> = candidate
        .operations
        .iter()
        .enumerate()
        .filter_map(|(operation, row)| row.facts.as_ref().map(|_| operation))
        .collect();
    assert_eq!(candidate.operations.len(), 40);
    assert_eq!(installed, [0, 1, 2, 3, 19, 24, 29, 30, 31, 32, 33, 34]);
    assert_eq!(candidate.geometry.len(), 15);
    assert_eq!(candidate.limit_suffixes.len(), 29);
    eprintln!(
        "seed custody: installed {installed:?}, 28 absent; 15 seed-prefix geometry cuts, 29 local limit suffixes including four inherited Gotos"
    );
}

#[test]
fn compute_loop_installs_all_local_facts_with_occurrence_qualified_binding() {
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let original = super::admit::admit(&fixture, root).unwrap();
    let source = plan::lower(&fixture, &original).unwrap();
    let checked = checked_compute_plan(source, &original).unwrap();
    assert_eq!(checked.operations.len(), 40);
    assert!((0..40).all(|operation| checked.has_operation_facts(operation)));
    assert_eq!(checked.geometry.len(), 1_425);
    assert_eq!(checked.next_let_qualification(), Some((8, 64, [9, 10], 6)));
    eprintln!(
        "compute local installation: 40 facts, 1,425 storage cuts, {} fixed suffix descriptors, 6 variant descriptors",
        checked.limit_suffixes.len(),
    );
}

#[test]
fn n1_evidence_integration_emission_gate_reports_first_unmet_plan_obligation() {
    let error = emit().unwrap_err();
    assert_eq!(error, ExecutionError::integrity(MISSING_FACTS));
    eprintln!("private emission gate: {error:?}");
}

#[test]
fn n1_evidence_integration_matrix_gate_requires_same_plan_before_engine_views() {
    let error = matrix().unwrap_err();
    assert_eq!(error, ExecutionError::integrity(MISSING_FACTS));
    eprintln!("private matrix gate: {error:?}");
}
