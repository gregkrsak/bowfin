//! Canonical Bowfin CLI identity, stream, output-boundary, and manifest verification.
//! Confirms bowfin is the sole shipped CLI executable and the legacy klyxr alias is retired.
use std::path::Path;
use std::process::{Command, Output};

const BOWFIN: &str = env!("CARGO_BIN_EXE_bowfin");

fn invoke(args: &[&str]) -> Output {
    Command::new(BOWFIN).args(args).output().unwrap()
}

fn invoke_expecting(args: &[&str], status: i32) -> Output {
    let output = invoke(args);
    assert_eq!(output.status.code(), Some(status), "{args:?}");
    output
}

fn example(name: &str) -> String {
    format!("{}/../examples/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn m2_version_and_usage_identify_canonical_bowfin_command() {
    let version = "bowfin 0.0.1 (vertical-slice prototype)\n";
    for flag in ["--version", "-V"] {
        let output = invoke(&[flag]);
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stdout, version.as_bytes());
        assert!(output.stderr.is_empty());
    }
    // The canonical binary prints exact usage synopses without any legacy compatibility-role line.
    for (args, prefix, usage) in [
        (
            vec![],
            "",
            "usage: bowfin <check|verify [--require-proof]> <file.bow>\n",
        ),
        (
            vec!["verify"],
            "error: missing .bow input path\n",
            "usage: bowfin <check|verify [--require-proof]> <file.bow>\n",
        ),
        (
            vec!["--help"],
            "error: unknown command `--help`\n",
            "usage: bowfin <check|verify [--require-proof]> <file.bow>\n",
        ),
        (
            vec!["run"],
            "",
            "usage: bowfin run <file.bow> --function <name> [limit overrides]\n",
        ),
        (
            vec!["build"],
            "",
            "usage: bowfin build <file.bow> --function <name> --experimental-native (--backend <llvm|c> | --emit-llvm | --emit-c) [-o <output>]\n",
        ),
    ] {
        let output = invoke(&args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, format!("{prefix}{usage}").as_bytes());
    }
    // Extra arguments passed alongside --version fail closed with exit code 2.
    let output = invoke_expecting(&["--version", "extra"], 2);
    assert_eq!(output.stderr, b"error: too many arguments\n");
}

#[test]
fn m2_normal_check_verify_and_run_streams_are_exact() {
    let path = example("battery_ok.bow");
    for (command, verb) in [("check", "checked"), ("verify", "verified")] {
        let output = invoke_expecting(&[command, &path], 0);
        assert!(output.stderr.is_empty());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!(
                "{verb} supported integer contracts: {path}\n  function bodies proven: 1 (subtraction safety, field ranges, postconditions)\n  calls checked: 1 (argument ranges, mutable access, preconditions)\n  scope: ordinary control flow with loop-stable Copy state and iteration-local Move/borrowing plus stable carried references and specialized signed i64 contract prototype; general ownership, effects, and code generation are not implemented\n"
            )
        );
    }
    let path = example("ordinary_run.bow");
    let output = invoke_expecting(&["run", &path, "--function", "loop_demo"], 0);
    assert_eq!(output.stdout, b"Percent(0)\n");
    assert!(output.stderr.is_empty());
}

#[test]
fn m2_selected_results_and_audit_preserve_m1_authority() {
    let path = example("trusted_sensor.bow");
    for (scenario, expected) in [
        ("sample", "Ok(Reading(42))\n"),
        ("no-sensor", "Error(SensorError(1))\n"),
        ("no-sample", "Error(SensorError(2))\n"),
        ("read-io-failure", "Error(SensorError(3))\n"),
    ] {
        let output = invoke_expecting(
            &[
                "run",
                &path,
                "--function",
                "sample",
                "--profile",
                "sensor-demo",
                "--scenario",
                scenario,
            ],
            0,
        );
        assert_eq!(output.stdout, expected.as_bytes());
        assert!(output.stderr.is_empty());
    }
    let output = invoke_expecting(
        &[
            "audit",
            &path,
            "--function",
            "sample",
            "--profile",
            "sensor-demo",
        ],
        0,
    );
    assert!(output.stderr.is_empty());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.starts_with("authority account v1\ntarget=bowfin.ordinary-mir.v1\ncompiler=bowfin-compiler/0.0.1\ncatalog=bowfin.sensor-demo.catalog.v1\nprofile=bowfin.sensor-demo.profile.v1\nassumptions=bowfin.sensor-demo.assumptions.v1\n"));
    assert!(text.contains("root: function=0 name=sample"));
    assert!(text.contains("cleanup-only-release="));
    assert!(!text.contains("klyxr."));
    assert!(!text.contains("compatibility command"));
    for extra in [
        &[][..],
        &["--profile", "sensor-demo", "--grants", "open-release"],
    ] {
        let mut args = vec!["run", &path, "--function", "sample"];
        args.extend(extra);
        let output = invoke_expecting(&args, 1);
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn m2_failures_and_option_validation_preserve_results() {
    let path = example("ordinary_run.bow");
    for (args, status, message) in [
        (
            vec!["run", &path, "--function", "trap_demo"],
            1,
            "computed -101",
        ),
        (
            vec!["run", &path, "--function", "demo", "--max-steps", "1"],
            1,
            "configured tool limit exhausted",
        ),
        (
            vec!["run", &path, "--function", "demo", "--max-steps", "0"],
            2,
            "configured run limit is zero or exceeds supported maximum",
        ),
        (
            vec![
                "run",
                &path,
                "--function",
                "demo",
                "--max-steps",
                "1",
                "--max-steps",
                "2",
            ],
            2,
            "invalid or repeated run option",
        ),
        (
            vec!["run", &path, "--function", "demo", "--profile", "unknown"],
            2,
            "unknown profile",
        ),
        (
            vec!["run", &path, "--function", "demo", "--scenario", "sample"],
            2,
            "profile options and audit require --profile sensor-demo",
        ),
        // A missing .bow path passes CLI extension validation and exercises
        // host source-input open failure classification.
        (
            vec![
                "run",
                "/a/nonexistent/bowfin-input.bow",
                "--function",
                "demo",
            ],
            2,
            "detected host/tool failure: source input",
        ),
    ] {
        let output = invoke_expecting(&args, status);
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8(output.stderr).unwrap().contains(message));
    }
    let bad = example("battery_fail.bow");
    let output = invoke_expecting(&["verify", &bad], 1);
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("90 <= 80 is false"));
}

#[test]
fn m2_actual_output_byte_neighbors_are_exact() {
    let path = example("ordinary_run.bow");
    let expected = b"Percent(0)\n";
    // The existing allowance counts rendered text; write_output appends a newline.
    let sufficient = (expected.len() - 1).to_string();
    let insufficient = (expected.len() - 2).to_string();
    let output = invoke_expecting(
        &[
            "run",
            &path,
            "--function",
            "loop_demo",
            "--max-output-bytes",
            &sufficient,
        ],
        0,
    );
    assert_eq!(output.stdout, expected);
    assert!(output.stderr.is_empty());
    let output = invoke_expecting(
        &[
            "run",
            &path,
            "--function",
            "loop_demo",
            "--max-output-bytes",
            &insufficient,
        ],
        1,
    );
    assert!(output.stdout.is_empty());
    assert_eq!(
        output.stderr,
        b"error: diagnostic rendering allowance exhausted [truncated]\n"
    );

    let path = example("trusted_sensor.bow");
    let args = [
        "audit",
        &path,
        "--function",
        "sample",
        "--profile",
        "sensor-demo",
    ];
    let complete = invoke_expecting(&args, 0);
    assert!(complete.stderr.is_empty());
    assert!(complete
        .stdout
        .starts_with(b"authority account v1\ntarget=bowfin.ordinary-mir.v1\n"));
    let sufficient = (complete.stdout.len() - 1).to_string();
    let insufficient = (complete.stdout.len() - 2).to_string();
    let mut bounded = args.to_vec();
    bounded.extend(["--max-output-bytes", &sufficient]);
    let exact = invoke_expecting(&bounded, 0);
    assert_eq!(exact.stdout, complete.stdout);
    assert!(exact.stderr.is_empty());
    *bounded.last_mut().unwrap() = &insufficient;
    let short = invoke_expecting(&bounded, 1);
    assert!(short.stdout.is_empty());
    assert!(String::from_utf8(short.stderr)
        .unwrap()
        .contains("configured tool limit exhausted: rendered output"));
}

#[test]
fn m2_cargo_metadata_selects_sole_canonical_bowfin_binary() {
    assert_eq!(env!("CARGO_PKG_NAME"), "bowfin-compiler");
    assert_eq!(env!("CARGO_CRATE_NAME"), "toolchain_identity");
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.0.1");
    assert_eq!(option_env!("CARGO_BIN_EXE_klyxr"), None);
    assert!(
        !Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("compat_main.rs")
            .exists(),
        "retired compatibility entrypoint must not exist in compiler/"
    );
    let manifest = include_str!("../Cargo.toml");
    assert!(manifest.contains("publish = false\ndefault-run = \"bowfin\""));
    assert!(manifest.contains("name = \"bowfin_compiler\"\npath = \"lib.rs\""));
    assert!(manifest.contains("name = \"bowfin\"\npath = \"main.rs\""));
    assert_eq!(
        manifest.matches("[[bin]]").count(),
        1,
        "bowfin must be the sole binary target in compiler/Cargo.toml"
    );
    assert!(!manifest.contains("klyxr"));
    assert!(!manifest.contains("compat_main.rs"));
    // No legacy Cargo package, library crate, or binary alias facade is declared.
    assert!(!manifest.contains("name = \"klyxr-compiler\""));
    assert!(!manifest.contains("name = \"klyxr_compiler\""));
}
