use std::process::{Command, Output};
fn run(command: &str, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_bowfin"))
        .args([
            command,
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../examples/trusted_sensor.bow"
            ),
            "--function",
            "sample",
        ])
        .args(extra)
        .output()
        .unwrap()
}
#[test]
fn explicit_profile_executes_all_five_fixed_outcomes_as_source_results() {
    for (scenario, result) in [
        ("sample", "Ok(Reading(42))"),
        ("no-sensor", "Error(SensorError(1))"),
        ("open-io-failure", "Error(SensorError(3))"),
        ("no-sample", "Error(SensorError(2))"),
        ("read-io-failure", "Error(SensorError(3))"),
    ] {
        let output = run("run", &["--profile", "sensor-demo", "--scenario", scenario]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{result}\n")
        );
    }
}
#[test]
fn profile_is_never_implicit_and_io_does_not_grant_denied_read() {
    for options in [
        &[][..],
        &["--profile", "sensor-demo", "--grants", "open-release"],
    ] {
        let output = run("run", options);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
    }
}
#[test]
fn audit_reports_roots_grants_pairing_and_origins_without_execution() {
    let output = run(
        "audit",
        &[
            "--profile",
            "sensor-demo",
            "--scenario",
            "no-sample",
            "--sensor-limit",
            "2",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.starts_with(&format!(
        "authority account v1\ntarget=bowfin.ordinary-mir.v1\ncompiler=bowfin-compiler/{}\ncatalog=bowfin.sensor-demo.catalog.v1\nprofile=bowfin.sensor-demo.profile.v1\nassumptions=bowfin.sensor-demo.assumptions.v1\n",
        env!("CARGO_PKG_VERSION")
    )));
    assert!(!text.contains("klyxr.sensor-demo."));
    assert!(!text.contains("klyxr.ordinary-mir."));
    assert!(!text.contains("klyxr-compiler/"));
    for required in [
        "root: function=0 name=sample",
        "scenario=NoSample; live-sensor-limit=2",
        "binding=SensorOpenV1",
        "binding=SensorReadV1",
        "cleanup-only-release=",
        "possible cleanup:",
        "source=Span",
        "only enumerated binding outcomes",
    ] {
        assert!(text.contains(required), "{required}");
    }
    assert!(!text.contains("Error(SensorError(2))"));
}
#[test]
fn invalid_profile_configuration_is_class_two_and_limits_are_terminal_class_one() {
    for options in [
        &["--profile", "unknown"][..],
        &["--scenario", "sample"],
        &["--profile", "sensor-demo", "--scenario", "unknown"],
        &["--profile", "sensor-demo", "--grants", "unknown"],
        &["--profile", "sensor-demo", "--sensor-limit", "1025"],
    ] {
        let output = run("run", options);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
    for options in [
        &["--profile", "sensor-demo", "--max-steps", "1"][..],
        &["--profile", "sensor-demo", "--max-working-storage", "1"],
    ] {
        let output = run("run", options);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        assert!(!String::from_utf8(output.stderr)
            .unwrap()
            .contains("Error(SensorError"));
    }
    let output = run(
        "audit",
        &["--profile", "sensor-demo", "--max-output-bytes", "1"],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

// End-to-end CLI regression for Issue #277 ([F-273-1]): verify that bowfin audit
// reports armed on error compensation calls (and companion-argument helper calls)
// as structurally reachable when 0 or return propagation sites survive, and emits
// each source on error edge once across multiple or return sites.
#[test]
fn f273_1_cli_bowfin_audit_reports_on_error_compensation_once_across_zero_and_multiple_propagates()
{
    let dir = std::env::temp_dir().join(format!("bowfin_f273_1_audit_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);

    let zero_prop_path = dir.join("t1_escape.bow");
    std::fs::write(
        &zero_prop_path,
        "\
// Reproducer for Issue #277 Part A: on error with 0 or return sites.
linear record Guard { x: Reading }
function comp(g: Guard) effects io {
    let Guard { x } = g;
    match sensor_open() { Ok(s) => { return; } Error(e) => { return; } }
}
function main() effects io {
    let g = Guard { x: 0 };
    on error comp(g);
    let Guard { x } = g;
}
",
    )
    .unwrap();

    let zero_out = Command::new(env!("CARGO_BIN_EXE_bowfin"))
        .args([
            "audit",
            zero_prop_path.to_str().unwrap(),
            "--function",
            "main",
            "--profile",
            "sensor-demo",
        ])
        .output()
        .unwrap();
    assert!(
        zero_out.status.success(),
        "{}",
        String::from_utf8_lossy(&zero_out.stderr)
    );
    assert!(zero_out.stderr.is_empty());
    let zero_stdout = String::from_utf8(zero_out.stdout).unwrap();
    assert!(!zero_stdout.contains('\x60'), "{zero_stdout}");
    let open_row = zero_stdout
        .lines()
        .find(|line| line.contains("binding=SensorOpenV1"))
        .expect("SensorOpenV1 row");
    assert!(
        open_row.contains("granted=true; structurally-used=true"),
        "{open_row}"
    );
    assert_eq!(
        zero_stdout
            .lines()
            .filter(|line| line.contains("reachable edge: caller=1 callee=Source(FunctionId(0))"))
            .count(),
        1,
        "{zero_stdout}"
    );
    assert!(
        zero_stdout.contains("reachable edge: caller=0 callee=Trusted("),
        "{zero_stdout}"
    );
    assert!(
        zero_stdout.contains("trusted site: operation="),
        "{zero_stdout}"
    );
    assert!(
        zero_stdout.contains("possible cleanup: function=0"),
        "{zero_stdout}"
    );

    let multi_prop_path = dir.join("t1_multi_propagate.bow");
    std::fs::write(
        &multi_prop_path,
        "\
// Reproducer for Issue #277 Part B: on error live across 2 or return sites.
linear record Guard { x: Reading }
function mk_tag() -> Reading { return 7; }
function step() -> Result<success: bool, failure: bool> { return Ok(true); }
function comp_tagged(g: Guard, tag: Reading) effects io {
    let Guard { x } = g;
    match sensor_open() { Ok(s) => { return; } Error(e) => { return; } }
}
function flow() -> Result<success: bool, failure: bool> effects io {
    let g = Guard { x: 0 };
    on error comp_tagged(g, mk_tag());
    let a = step() or return;
    let b = step() or return;
    let Guard { x } = g;
    return Ok(a);
}
function main() effects io {
    match flow() { Ok(v) => { return; } Error(e) => { return; } }
}
",
    )
    .unwrap();

    let multi_out = Command::new(env!("CARGO_BIN_EXE_bowfin"))
        .args([
            "audit",
            multi_prop_path.to_str().unwrap(),
            "--function",
            "main",
            "--profile",
            "sensor-demo",
            "--max-admission-storage",
            "1073741824",
        ])
        .output()
        .unwrap();
    assert!(
        multi_out.status.success(),
        "{}",
        String::from_utf8_lossy(&multi_out.stderr)
    );
    assert!(multi_out.stderr.is_empty());
    let multi_stdout = String::from_utf8(multi_out.stdout).unwrap();
    assert!(!multi_stdout.contains('\x60'), "{multi_stdout}");
    let multi_open_row = multi_stdout
        .lines()
        .find(|line| line.contains("binding=SensorOpenV1"))
        .expect("SensorOpenV1 row");
    assert!(
        multi_open_row.contains("granted=true; structurally-used=true"),
        "{multi_open_row}"
    );
    assert_eq!(
        multi_stdout
            .lines()
            .filter(|line| line.contains("reachable edge: caller=3 callee=Source(FunctionId(2))"))
            .count(),
        1,
        "{multi_stdout}"
    );
    assert_eq!(
        multi_stdout
            .lines()
            .filter(|line| line.contains("reachable edge: caller=3 callee=Source(FunctionId(0))"))
            .count(),
        1,
        "{multi_stdout}"
    );

    let _ = std::fs::remove_file(&zero_prop_path);
    let _ = std::fs::remove_file(&multi_prop_path);
    let _ = std::fs::remove_dir(&dir);
}
