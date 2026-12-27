//! Canonical Bowfin CLI identity, stream, output-boundary, and manifest verification.
//! Confirms bowfin is the sole shipped CLI executable and the legacy klyxr alias is retired.
use bowfin_compiler::RELEASE_CODENAME;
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
    // Derive the expected --version and -V banner dynamically from Cargo
    // package metadata and the library crate's canonical RELEASE_CODENAME.
    let version = format!(
        "Bowfin v{} ({RELEASE_CODENAME})\n",
        env!("CARGO_PKG_VERSION")
    );
    for flag in ["--version", "-V"] {
        let output = invoke(&[flag]);
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stdout, version.as_bytes());
        assert!(output.stderr.is_empty());
    }
    // Subcommands invoked without their required .bow path or with an unknown
    // top-level command name fail closed on stderr with exit code 2.
    for (args, prefix, usage) in [
        (
            vec!["verify"],
            "error: missing .bow input path\n",
            "usage: bowfin <check|verify [--require-proof]> <file.bow>\n",
        ),
        (
            vec!["foo"],
            "error: unknown command 'foo'\n",
            "run 'bowfin --help' for usage\n",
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
    // Extra arguments passed alongside --version or -V fail closed with exit code 2.
    for flag in ["--version", "-V"] {
        let output = invoke_expecting(&[flag, "extra"], 2);
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, b"error: too many arguments\n");
    }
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
    // Derive the expected authority-account compiler identity line dynamically
    // from CARGO_PKG_VERSION; historical M1 migration and candidate-binding
    // digest fixtures remain intentionally pinned in their dedicated unit tests.
    let expected_authority_header = format!(
        "authority account v1\ntarget=bowfin.ordinary-mir.v1\ncompiler=bowfin-compiler/{}\ncatalog=bowfin.sensor-demo.catalog.v1\nprofile=bowfin.sensor-demo.profile.v1\nassumptions=bowfin.sensor-demo.assumptions.v1\n",
        env!("CARGO_PKG_VERSION")
    );
    assert!(text.starts_with(&expected_authority_header));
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
    // Validate that CARGO_PKG_VERSION has strict three-component numeric
    // semver shape (three dot-separated non-empty ASCII digit segments with no
    // multi-digit leading zeros) and that RELEASE_CODENAME is non-empty ASCII
    // alphabetic, avoiding brittle hardcoded release literals in identity tests.
    let pkg_version = env!("CARGO_PKG_VERSION");
    let semver_parts: Vec<&str> = pkg_version.split('.').collect();
    assert_eq!(
        semver_parts.len(),
        3,
        "CARGO_PKG_VERSION must have three dot-separated numeric components, got '{pkg_version}'"
    );
    for part in &semver_parts {
        assert!(
            !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_digit())
                && !(part.len() > 1 && part.starts_with('0')),
            "CARGO_PKG_VERSION component '{part}' in '{pkg_version}' must be a canonical non-empty ASCII integer"
        );
    }
    assert!(
        !RELEASE_CODENAME.is_empty() && RELEASE_CODENAME.bytes().all(|b| b.is_ascii_alphabetic()),
        "RELEASE_CODENAME must be non-empty ASCII alphabetic, got '{RELEASE_CODENAME}'"
    );
    assert_eq!(option_env!("CARGO_BIN_EXE_klyxr"), None);
    assert!(
        !Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("compat_main.rs")
            .exists(),
        "retired compatibility entrypoint must not exist in compiler/"
    );
    let manifest = include_str!("../Cargo.toml");
    assert!(manifest.contains(&format!("version = \"{pkg_version}\"")));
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

// Verify that invoking bowfin with zero arguments exits 0 with empty stderr
// and prints the exact welcome banner derived dynamically from
// CARGO_PKG_VERSION and bowfin_compiler::RELEASE_CODENAME, matching the
// --version and -V identity header.
#[test]
fn issue_207_no_args_welcome_banner_and_version_codename_are_exact() {
    let pkg_version = env!("CARGO_PKG_VERSION");
    let expected_welcome = format!(
        "\
Bowfin v{pkg_version} ({RELEASE_CODENAME})
Copyright (c) 2026 Greg M. Krsak
Licensed under Apache-2.0 WITH LLVM-exception
https://bowfin-lang.com/

Welcome! Systems programming you can reason about.

Usage: bowfin <command> [arguments]

Commands:
  check    Type-check, ownership-check, and effect-check a .bow file
  verify   Verify contracts (use --require-proof to require >= 1 proof)
  run      Execute a .bow program in the reference interpreter
  build    Compile a .bow program (--experimental-native)
  audit    Inspect execution trace and custody audit output

Run 'bowfin --help' for all commands, options, and exit codes.\n"
    );

    let output = invoke_expecting(&[], 0);
    assert!(output.stderr.is_empty());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected_welcome);

    let version_out = invoke_expecting(&["--version"], 0);
    assert!(version_out.stderr.is_empty());
    let version_str = String::from_utf8(version_out.stdout).unwrap();
    assert_eq!(
        version_str,
        format!("Bowfin v{pkg_version} ({RELEASE_CODENAME})\n")
    );
    assert!(expected_welcome.starts_with(version_str.trim_end()));
    assert!(!expected_welcome.contains("Sturgeon"));
    assert!(!expected_welcome.contains("vertical-slice prototype"));
}

// Verify that --help, -h, help, and <command> --help or -h across all five
// primary subcommands exit 0 on stdout with identical reference text that
// leads with <file.bow> across every subcommand Usage line, points to
// --help-profiles instead of embedding sensor-demo fixture catalogs, and
// pairs with --help-profiles to cover every CLI flag in compiler/main.rs
// without Markdown backticks.
#[test]
fn issue_207_help_reference_covers_every_main_flag_command_and_exit_code() {
    let canonical = invoke_expecting(&["--help"], 0);
    assert!(canonical.stderr.is_empty());
    let help_text = String::from_utf8(canonical.stdout).unwrap();

    let profiles_out = invoke_expecting(&["--help-profiles"], 0);
    assert!(profiles_out.stderr.is_empty());
    let profiles_help_text = String::from_utf8(profiles_out.stdout).unwrap();

    // Both help surfaces must open with the live Cargo package version and
    // canonical library release codename header.
    let expected_header = format!(
        "Bowfin v{} ({RELEASE_CODENAME})\n",
        env!("CARGO_PKG_VERSION")
    );
    assert!(help_text.starts_with(&expected_header), "{help_text}");
    assert!(
        profiles_help_text.starts_with(&expected_header),
        "{profiles_help_text}"
    );

    for required_fragment in [
        "Copyright (c) 2026 Greg M. Krsak",
        "Licensed under Apache-2.0 WITH LLVM-exception",
        "https://bowfin-lang.com/",
        "  bowfin check <file.bow> [options]",
        "  bowfin verify <file.bow> [--require-proof] [options]",
        "  bowfin run <file.bow> --function <name> [options]",
        "  bowfin audit <file.bow> --function <name> --profile sensor-demo [options]",
        "  bowfin build <file.bow> --function <name> --experimental-native (--backend <llvm|c> | --emit-llvm [<path>] | --emit-c [<path>]) [options]",
        "  bowfin --help-profiles",
        "Global Options:",
        "  --help-profiles                    Print trusted execution profile and sensor-demo fixture options and exit 0",
        "check & verify Options:",
        "run & audit Options:",
        "  (Run 'bowfin --help-profiles' for trusted execution profile and sensor-demo fixture options.)",
        "build Options:",
        "  --experimental-native              Enable experimental Stage N2B-2 native compilation (required)",
        "Exit Codes:",
        "commentless-source",
        "BOWFIN_LLC",
        "BOWFIN_GCC",
    ] {
        assert!(
            help_text.contains(required_fragment),
            "missing '{required_fragment}' in --help output"
        );
    }

    // Detailed sensor-demo fixture flags and enumerated fault scenarios/grant
    // sets must stay tucked inside --help-profiles rather than cluttering
    // top-level --help.
    for tucked_fragment in [
        "--profile <name>",
        "--scenario",
        "--grants",
        "--sensor-limit",
        "no-sensor",
        "open-io-failure",
        "no-sample",
        "read-io-failure",
        "finish-io-failure",
        "finish-partial-io-failure",
        "finish-release",
        "open-finish-release",
        "open-release",
        "read-release",
    ] {
        assert!(
            !help_text.contains(tucked_fragment),
            "unexpected sensor-demo fixture detail '{tucked_fragment}' in top-level --help"
        );
    }

    for required_profile_fragment in [
        "Trusted Profile & sensor-demo Fixture Options:",
        "--profile <name>",
        "sensor-demo",
        "--scenario <name>",
        "sample, no-sensor, open-io-failure, no-sample,",
        "read-io-failure, finish-io-failure,",
        "finish-partial-io-failure, warning, critical",
        "--grants <set>",
        "all, none, finish-release, open-finish-release,",
        "open-release, read-release, release",
        "--sensor-limit <count>             sensor-demo Sensor handle ceiling\n                                     (default: 16, max: 1024)",
    ] {
        assert!(
            profiles_help_text.contains(required_profile_fragment),
            "missing '{required_profile_fragment}' in --help-profiles output"
        );
    }

    // Both the reference interpreter (Selection::with_sensor_limit) and Stage
    // N2B-2a native compilation (BOWFIN_V2_MAX_CUSTODY_SLOTS = 1024) support
    // the full 1..=1024 Sensor handle range; 64 is the --max-trace-depth
    // ceiling and must never be claimed as a native --sensor-limit cap.
    assert!(
        !help_text.contains("native build max: 64")
            && !profiles_help_text.contains("native build max: 64"),
        "help output must not claim a 64-handle native build cap for --sensor-limit"
    );
    assert!(
        !help_text.contains("Stage N2B-2a") && !profiles_help_text.contains("Stage N2B-2a"),
        "CLI help output must report Stage N2B-2 rather than stale Stage N2B-2a"
    );

    // Terminal help output must never contain Markdown backticks, which are
    // noisy in raw stdout and act as shell command-substitution footguns when
    // users copy flags or values into bash or zsh.
    assert!(
        !help_text.contains('\x60'),
        "bowfin --help output must not contain Markdown backticks"
    );
    assert!(
        !profiles_help_text.contains('\x60'),
        "bowfin --help-profiles output must not contain Markdown backticks"
    );

    // Extract every --<name> CLI option literal directly from compiler/main.rs
    // so any future flag added to main.rs cannot silently drift out of --help
    // or --help-profiles.
    let main_src = include_str!("../main.rs");
    let mut discovered_long_flags = std::collections::BTreeSet::new();
    let bytes = main_src.as_bytes();
    let mut i = 0;
    while i + 3 < bytes.len() {
        if bytes[i] == b'"'
            && bytes[i + 1] == b'-'
            && bytes[i + 2] == b'-'
            && bytes[i + 3].is_ascii_lowercase()
        {
            let start = i + 1;
            let mut end = i + 4;
            while end < bytes.len()
                && (bytes[end].is_ascii_lowercase()
                    || bytes[end].is_ascii_digit()
                    || bytes[end] == b'-')
            {
                end += 1;
            }
            if end < bytes.len() && bytes[end] == b'"' {
                discovered_long_flags.insert(&main_src[start..end]);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    assert!(
        discovered_long_flags.len() >= 28,
        "expected full CLI flag set from compiler/main.rs, found {discovered_long_flags:?}"
    );
    let profile_only_flags = ["--scenario", "--grants", "--sensor-limit"];
    for flag in discovered_long_flags {
        if profile_only_flags.contains(&flag) {
            assert!(
                profiles_help_text.contains(flag),
                "profile flag '{flag}' from compiler/main.rs is missing from bowfin --help-profiles"
            );
            assert!(
                !help_text.contains(flag),
                "profile flag '{flag}' must live in bowfin --help-profiles, not top-level bowfin --help"
            );
        } else if flag == "--profile" {
            assert!(
                profiles_help_text.contains("--profile <name>"),
                "--profile <name> is missing from bowfin --help-profiles"
            );
        } else {
            assert!(
                help_text.contains(flag),
                "CLI flag '{flag}' from compiler/main.rs is missing from bowfin --help"
            );
        }
    }
    for short_flag in ["-h,", "-V,", "-o,"] {
        assert!(
            help_text.contains(short_flag),
            "short flag '{short_flag}' missing from bowfin --help"
        );
    }
    for exit_line in ["  0    ", "  1    ", "  2    "] {
        assert!(
            help_text.contains(exit_line),
            "exit code row '{exit_line}' missing from bowfin --help"
        );
    }

    // Top-level aliases (-h, help) and <command> --help or -h for every
    // shipped subcommand must emit the exact same reference text on stdout.
    for alias in [
        &["-h"][..],
        &["help"][..],
        &["check", "--help"][..],
        &["check", "-h"][..],
        &["verify", "--help"][..],
        &["verify", "-h"][..],
        &["run", "--help"][..],
        &["run", "-h"][..],
        &["build", "--help"][..],
        &["build", "-h"][..],
        &["audit", "--help"][..],
        &["audit", "-h"][..],
    ] {
        let out = invoke_expecting(alias, 0);
        assert!(out.stderr.is_empty(), "{alias:?}");
        assert_eq!(out.stdout, help_text.as_bytes(), "{alias:?}");
    }
}
