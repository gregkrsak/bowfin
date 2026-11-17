//! Fail-closed preparation entry points for the two private N1 test targets.
//! The actual emit and matrix paths remain blocked until the complete EV2
//! geometry/event proof and engine-specific validated views are implemented.
use super::fixture_test::FixtureApproval;
use super::super::ExecutionError;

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

pub(crate) fn emit() -> Result<(), ExecutionError> {
    prepare()?;
    use super::fixture::{run_accounted_slice, Fixture, Request};
    for name in ["short", "wide_trap", "compute", "trap"] {
        let fixture = Fixture::prepare(FixtureApproval::frozen_bytes())?;
        let root = fixture.executable().entry(name)?;
        let request = Request::new(fixture, root)?;
        run_accounted_slice(&request, 4_000_000, 20_000_000)?;
    }
    Err(ExecutionError::integrity("N1 complete EV2 plan and ledger validation unavailable"))
}

pub(crate) fn matrix() -> Result<(), ExecutionError> {
    prepare()?;
    super::interpreter_short_cuts::check()?;
    super::interpreter_capture_fit::check()?;
    super::plan::check_compute_interpreter(false)?;
    super::plan::check_trap_interpreter(false)?;
    Err(ExecutionError::integrity("N1 complete engine-neutral validated views unavailable"))
}
