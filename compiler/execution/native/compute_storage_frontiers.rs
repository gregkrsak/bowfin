//! Compare storage cut frontiers from original MIR geometry to ordinary sessions.

use super::{
    admit,
    carrier::NonceIssuer,
    compute_plan,
    fixture::{Fixture, Request},
    fixture_test::{Boundary, FixtureApproval},
    interpreter_capture_fit, plan,
};
use crate::execution::{
    conformance::{
        n1::{ObservedCut, ObservedCutKind, SyntheticCaptureGuard},
        Session,
    },
    ExecutionLimits,
};

fn storage_matches(actual: &ObservedCut, expected: &plan::GeometryCut) -> bool {
    let ObservedCutKind::Storage(delta) = actual.kind else {
        return false;
    };
    Some(expected.current_bytes) == u64::try_from(actual.actual_storage).ok()
        && Some(expected.prospective_bytes)
            == actual
                .actual_storage
                .checked_add(delta)
                .and_then(|value| u64::try_from(value).ok())
        && Some(expected.live_frames_before) == u32::try_from(actual.frame_count).ok()
        && Some(expected.live_tasks_before) == u32::try_from(actual.task_count).ok()
        && Some(expected.live_values_before) == u32::try_from(actual.value_count).ok()
}

#[test]
fn compute_slice_matches_reachable_storage_frontiers() {
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let request = Request::new(fixture, root).unwrap();
    let attempt = request.begin_attempt(4_000_000, 20_000_000).unwrap();
    {
        let retained = admit::admit_accounted(&attempt).unwrap();
        let original = retained.contract();
        let candidate = plan::lower(request.fixture(), original).unwrap();
        let geometry = compute_plan::nominal_complete_geometry(&candidate).unwrap();
        let cap = geometry.maximum_attempted();
        let case = FixtureApproval::case_rows("compute")
            .unwrap()
            .into_iter()
            .find(|case| {
                case.boundary == Boundary::Semantic
                    && case.dimension == "storage"
                    && case.controls.logical_storage == cap
            })
            .unwrap();
        // Use the admitted ordinary capture bounds for the longest lawful storage run.
        // This only varies the ordinary storage limit, below that row's bound.
        let fit = interpreter_capture_fit::advice(&retained, case).unwrap();
        let compare = fit.comparison();
        let mut high = 0;
        let mut limits = Vec::new();
        for cut in geometry.rows() {
            if cut.prospective_bytes > high {
                high = cut.prospective_bytes;
                limits.extend([high - 1, high]);
            }
        }
        assert_eq!(high, cap);
        assert_eq!(limits.len(), 28);
        let issuer = NonceIssuer::new(limits.len()).unwrap();

        for limit in limits {
            let failure = geometry
                .rows()
                .iter()
                .position(|cut| cut.prospective_bytes > limit);
            let count = failure.map_or(geometry.rows().len(), |index| index + 1);
            let controls = ExecutionLimits {
                working_storage: usize::try_from(limit).unwrap(),
                steps: case.controls.fuel,
                call_depth: usize::try_from(case.controls.call_depth).unwrap(),
                expression_depth: usize::try_from(case.controls.expression_depth).unwrap(),
                ..ExecutionLimits::default()
            };
            let issued = issuer.issue_synthetic().unwrap();
            let nonce = issued.value();
            let guard = SyntheticCaptureGuard::arm_synthetic(issued, compare.work).unwrap();
            let mut session = Session::new(original, controls, fit.observation()).unwrap();
            let _ = session.advance();
            let bound = guard.validate(&session, original, nonce, compare).unwrap();
            let (work, storage) = bound.resources();
            let work = compare.work.checked_sub(work).unwrap();
            let storage = compare.storage.checked_sub(storage).unwrap();
            let cuts = bound
                .project_cuts(fit.maximum_cuts(), work, storage)
                .unwrap();
            let terminal = bound
                .project_terminal(fit.maximum_cuts(), work, storage)
                .unwrap();
            let mut actual = cuts
                .rows()
                .iter()
                .filter(|cut| matches!(cut.kind, ObservedCutKind::Storage(_)));
            for (index, expected) in geometry.rows()[..count].iter().enumerate() {
                let got = actual.next().unwrap();
                assert!(
                    storage_matches(got, expected),
                    "storage {limit}, row {index}, op {}: expected {expected:?}, observed {got:?}",
                    expected.operation,
                );
                if failure == Some(index) {
                    assert_eq!(terminal.failed_cut.unwrap().record_index, got.record_index);
                    assert_eq!(terminal.primary_tag, 7);
                    assert_eq!(terminal.final_cut.actual_storage, got.actual_storage);
                    assert_eq!(
                        terminal.attempted_storage_high as u64,
                        expected.prospective_bytes
                    );
                    eprintln!(
                        "compute storage {limit}: cut {index}, proposed op {}, {} -> {}, retained {}",
                        expected.operation, expected.current_bytes, expected.prospective_bytes,
                        terminal.final_cut.actual_storage,
                    );
                }
            }
            assert!(actual.next().is_none());
            if failure.is_none() {
                assert_eq!(terminal.primary_tag, 2);
                assert!(terminal.failed_cut.is_none());
                assert_eq!(terminal.final_cut.actual_storage, 1_088);
                eprintln!("compute storage {limit}: {count} storage cuts, ordinary delivery");
            }
        }
    }
    attempt.finish_closed().unwrap();
}
