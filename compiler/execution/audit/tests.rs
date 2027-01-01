use super::*;
use crate::trusted::{Grants, Scenario, Selection};
const SOURCE:&str="fn flag()->bool{return true;}fn helper()->bool{return flag();}fn unused()->Result<success:Reading,failure:SensorError>effects io{let sensor=sensor_open()or return;return sensor_read(&sensor);}fn demo()->bool{return helper();}";
fn artifact(source: &str) -> CheckedExecutable {
    let selection = Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["demo"]).unwrap();
    prepare_execution_with_profile(source, AdmissionLimits::default(), &selection).unwrap()
}
#[test]
fn audit_is_deterministic_and_distinguishes_unused_grants_from_rooted_use() {
    let e = artifact(SOURCE);
    let text = e.render_authority(ExecutionLimits::default()).unwrap();
    assert_eq!(
        text,
        e.render_authority(ExecutionLimits::default()).unwrap()
    );
    assert!(text.contains("root: function=3 name=demo"));
    assert!(text.contains("granted=true; structurally-used=false"));
    assert!(!text.contains("trusted site:"));
    assert!(text.contains("reachable edge: caller=3 callee=Source(FunctionId(1))"));
    assert!(text.contains("reachable edge: caller=1 callee=Source(FunctionId(0))"));
    for required in [
        "assumptions=",
        "scenario=Sample",
        "live-sensor-limit=16",
        "cleanup-only-release=",
        "release-granted=true",
        "release-binding=SensorReleaseV1",
        "Reading=nominal range 0..4095",
        "Error={2:no sample",
        "protected Results",
        "teardown is not successful",
    ] {
        assert!(text.contains(required), "{required}");
    }
}
#[test]
fn structural_audit_includes_both_alternatives_zero_effect_helpers_and_cleanup_sites() {
    let source="fn flag()->bool{return true;}fn helper()->bool{return flag();}fn demo()->Result<success:Reading,failure:SensorError>effects io{let sensor=sensor_open()or return;if helper(){return sensor_read(&sensor);}else{return sensor_read(&sensor);}}";
    let e = artifact(source);
    let text = e.render_authority(ExecutionLimits::default()).unwrap();
    assert_eq!(text.matches("trusted site:").count(), 3);
    assert!(text.contains("granted=true; structurally-used=true"));
    assert!(text.contains("possible cleanup:"));
    assert!(text.contains("possible temporary cleanup:"));
    assert!(text.contains("callee=Source(FunctionId(0))"));
    let mut s =
        ExecutionSession::new(&e, e.entry("demo").unwrap(), ExecutionLimits::default()).unwrap();
    assert!(s.events().is_empty());
    s.advance().unwrap();
    assert_eq!(
        text,
        s.render_authority(ExecutionLimits::default()).unwrap()
    );
}
#[test]
fn audit_exact_output_storage_and_work_neighbors_are_bounded() {
    let e = artifact(SOURCE);
    let normal = e.render_authority(ExecutionLimits::default()).unwrap();
    // M4 changes only these two live prose spellings. Each adds one actual byte;
    // retained historical measurements are not rewritten to hide that difference.
    for (legacy, current) in [
        ("Klyxr-visible Sensor state", "Bowfin-visible Sensor state"),
        ("successful Klyxr cleanup", "successful Bowfin cleanup"),
    ] {
        assert_eq!(normal.matches(current).count(), 1);
        assert!(!normal.contains(legacy));
        assert_eq!(current.len(), legacy.len() + 1);
    }
    let n = normal.len();
    let limits = ExecutionLimits {
        rendered_output: n,
        ..ExecutionLimits::default()
    };
    assert_eq!(e.render_authority(limits).unwrap(), normal);
    assert_eq!(
        e.render_authority(ExecutionLimits {
            rendered_output: n - 1,
            ..limits
        })
        .unwrap_err()
        .kind,
        ErrorKind::ConfiguredLimit("rendered output")
    );
    let bytes = e.program.functions().len() + std::mem::size_of::<render::Output>() + n;
    assert!(e
        .render_authority(ExecutionLimits {
            working_storage: bytes,
            ..limits
        })
        .is_ok());
    assert_eq!(
        e.render_authority(ExecutionLimits {
            working_storage: bytes - 1,
            ..limits
        })
        .unwrap_err()
        .kind,
        ErrorKind::ConfiguredLimit("authority audit storage")
    );
    let mut low = 1;
    let mut high = ExecutionLimits::default().steps;
    while low < high {
        let mid = (low + high) / 2;
        if e.render_authority(ExecutionLimits {
            steps: mid,
            ..limits
        })
        .is_ok()
        {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    assert!(e
        .render_authority(ExecutionLimits {
            steps: low,
            ..limits
        })
        .is_ok());
    assert_eq!(
        e.render_authority(ExecutionLimits {
            steps: low - 1,
            ..limits
        })
        .unwrap_err()
        .kind,
        ErrorKind::ConfiguredLimit("authority audit work")
    );
}
#[test]
fn actual_reachability_and_renderer_allocation_failures_stay_host() {
    let e = artifact(SOURCE);
    FAIL_SCRATCH.with(|f| f.set(true));
    let result = e.render_authority(ExecutionLimits::default());
    FAIL_SCRATCH.with(|f| f.set(false));
    assert_eq!(
        result.unwrap_err().kind,
        ErrorKind::Host("authority reachability allocation")
    );
    assert_eq!(
        render::with_allocation_failure(|| e.render_authority(ExecutionLimits::default()))
            .unwrap_err()
            .kind,
        ErrorKind::Host("render allocation")
    );
}
#[test]
fn no_profile_and_mutated_approval_cannot_gain_authority_from_audit() {
    let e = prepare_execution("fn demo(){}", AdmissionLimits::default()).unwrap();
    assert!(matches!(
        e.render_authority(ExecutionLimits::default())
            .unwrap_err()
            .kind,
        ErrorKind::Integrity(_)
    ));
    let mut e = artifact(SOURCE);
    e.trusted.as_mut().unwrap().roots.clear();
    assert!(matches!(
        e.render_authority(ExecutionLimits::default())
            .unwrap_err()
            .kind,
        ErrorKind::Integrity(_)
    ));
}

fn artifact_with_storage(source: &str, working_storage: usize) -> CheckedExecutable {
    let selection = Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["demo"]).unwrap();
    let limits = AdmissionLimits {
        working_storage,
        ..AdmissionLimits::default()
    };
    prepare_execution_with_profile(source, limits, &selection).unwrap()
}

// Verify Issue #277 ([F-273-1]) Part A: an armed on error compensation call (and
// any ordinary calls inside its infallible companion arguments or nested control
// flow blocks) is recorded once in Approved.edges and surfaced by bowfin audit
// even when the target linear binding is consumed normally with 0 Propagate sites.
#[test]
fn f273_1_on_error_zero_propagate_records_structural_edge_and_trusted_site() {
    let escape_source = "\
linear record Guard { x: Reading }
function comp(g: Guard) effects io {
    let Guard { x } = g;
    match sensor_open() {
        Ok(s) => { return; }
        Error(e) => { return; }
    }
}
function demo() effects io {
    let g = Guard { x: 0 };
    on error comp(g);
    let Guard { x } = g;
}
";
    let e = artifact(escape_source);
    let trusted = e.trusted.as_ref().unwrap();
    let comp_edges: Vec<_> = trusted
        .edges
        .iter()
        .filter(|edge| edge.caller == FunctionId(1) && edge.callee == Callee::Source(FunctionId(0)))
        .collect();
    assert_eq!(comp_edges.len(), 1);
    assert_eq!(comp_edges[0].origin.line, 11);

    let text = e.render_authority(ExecutionLimits::default()).unwrap();
    let open_line = text
        .lines()
        .find(|line| line.contains("binding=SensorOpenV1"))
        .expect("SensorOpenV1 operation row");
    assert!(
        open_line.contains("granted=true; structurally-used=true"),
        "{open_line}"
    );
    assert_eq!(
        text.lines()
            .filter(|line| line.contains("reachable edge: caller=1 callee=Source(FunctionId(0))"))
            .count(),
        1,
        "{text}"
    );
    assert!(
        text.contains("reachable edge: caller=0 callee=Trusted("),
        "{text}"
    );
    assert!(text.contains("trusted site: operation="), "{text}");
    assert!(text.contains("possible cleanup: function=0"), "{text}");

    // Verify nested on error blocks (if/else, match, while) and companion
    // argument call trees (RecordConstruct, Binary, Unary, nested Call) with 0
    // Propagate sites record each structural edge once.
    let nested_source = "\
linear record Guard { x: Reading }
record Boxed { v: Reading }
function leaf() -> Reading { return 1; }
function wrap(v: Reading) -> Reading { return v; }
function flag() -> bool { return false; }
function outcome() -> Result<success: bool, failure: bool> { return Ok(true); }
function comp_tagged(g: Guard, b: Boxed, f: bool) effects io {
    let Guard { x } = g;
    if f {
        match sensor_open() {
            Ok(s) => { return; }
            Error(e) => { return; }
        }
    } else {
        return;
    }
}
function comp_plain(g: Guard) { let Guard { x } = g; }
function demo() effects io {
    if true {
        let g1 = Guard { x: 0 };
        on error comp_tagged(g1, Boxed { v: wrap(leaf()) + 1 }, !flag());
        let Guard { x } = g1;
    } else {
        let g2 = Guard { x: 0 };
        on error comp_plain(g2);
        let Guard { x } = g2;
    }
    match outcome() {
        Ok(ok_flag) => {
            let g3 = Guard { x: 0 };
            on error comp_plain(g3);
            let Guard { x } = g3;
        }
        Error(err_flag) => {
            let mut running = false;
            while running {
                let g4 = Guard { x: 0 };
                on error comp_plain(g4);
                let Guard { x } = g4;
                running = false;
            }
        }
    }
}
";
    let nested_exec = artifact_with_storage(nested_source, AdmissionLimits::MAX.working_storage);
    let nested_edges = &nested_exec.trusted.as_ref().unwrap().edges;
    let count_from_demo = |callee_id: usize| {
        nested_edges
            .iter()
            .filter(|edge| {
                edge.caller == FunctionId(6) && edge.callee == Callee::Source(FunctionId(callee_id))
            })
            .count()
    };
    assert_eq!(count_from_demo(0), 1, "leaf edge count");
    assert_eq!(count_from_demo(1), 1, "wrap edge count");
    assert_eq!(count_from_demo(2), 1, "flag edge count");
    assert_eq!(count_from_demo(3), 1, "outcome edge count");
    assert_eq!(count_from_demo(4), 1, "comp_tagged edge count");
    assert_eq!(
        count_from_demo(5),
        3,
        "three distinct comp_plain on error sites"
    );
}

// Verify Issue #277 ([F-273-1]) Part B: when armed on error statements are live
// across K >= 2 local or return propagation sites, Approved.edges records each
// on error call and its companion-argument calls once per source statement rather
// than emitting K duplicate rows, while preserving distinct spans for multiple
// separate on error statements calling the same compensation function.
#[test]
fn f273_1_on_error_multiple_propagate_sites_deduplicate_structural_edges() {
    let multi_prop_source = "\
linear record Guard { x: Reading }
function nested_tag() -> Reading { return 2; }
function mk_tag(v: Reading) -> Reading { return v; }
function step_io() -> Result<success: bool, failure: bool> { return Ok(true); }
function comp_tagged(g: Guard, tag: Reading) effects io {
    let Guard { x } = g;
    match sensor_open() {
        Ok(s) => { return; }
        Error(e) => { return; }
    }
}
function run_flow() -> Result<success: bool, failure: bool> effects io {
    let g1 = Guard { x: 0 };
    on error comp_tagged(g1, mk_tag(nested_tag()));
    let g2 = Guard { x: 1 };
    on error comp_tagged(g2, 0);
    let a = step_io() or return;
    let b = step_io() or return;
    let c = step_io() or return;
    let Guard { x: x2 } = g2;
    let Guard { x: x1 } = g1;
    return Ok(a);
}
function demo() effects io {
    match run_flow() { Ok(v) => { return; } Error(e) => { return; } }
}
";
    let e = artifact_with_storage(multi_prop_source, AdmissionLimits::MAX.working_storage);
    let run_flow_mir = e.function(FunctionId(4)).unwrap();
    let non_empty_forward_blocks = run_flow_mir
        .blocks()
        .filter(|(_, block)| {
            matches!(block.terminator(), mir::Terminator::ForwardError { .. })
                && !block.statements().is_empty()
        })
        .count();
    assert_eq!(non_empty_forward_blocks, 3);

    let edges = &e.trusted.as_ref().unwrap().edges;
    let count_from_flow = |callee_id: usize| {
        edges
            .iter()
            .filter(|edge| {
                edge.caller == FunctionId(4) && edge.callee == Callee::Source(FunctionId(callee_id))
            })
            .count()
    };
    assert_eq!(
        count_from_flow(0),
        1,
        "nested_tag recorded once across 3 propagates"
    );
    assert_eq!(
        count_from_flow(1),
        1,
        "mk_tag recorded once across 3 propagates"
    );
    assert_eq!(count_from_flow(2), 3, "three distinct step_io() call sites");
    assert_eq!(
        count_from_flow(3),
        2,
        "two distinct source on error statements calling comp_tagged"
    );

    let text = e.render_authority(ExecutionLimits::default()).unwrap();
    assert_eq!(
        text.lines()
            .filter(|line| line.contains("reachable edge: caller=4 callee=Source(FunctionId(1))"))
            .count(),
        1,
        "{text}"
    );
    assert_eq!(
        text.lines()
            .filter(|line| line.contains("reachable edge: caller=4 callee=Source(FunctionId(3))"))
            .count(),
        2,
        "{text}"
    );
}
