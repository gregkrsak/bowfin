use std::{path::PathBuf, process::Command};

fn example(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../examples")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_bowfin"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn explicit_effect_contracts_check_transitively_without_changing_proof_scope() {
    for command in ["check", "verify"] {
        let good = run(&[command, &example("explicit_effects.bow")]);
        assert!(good.status.success());
        assert!(good.stderr.is_empty());
        let text = String::from_utf8(good.stdout).unwrap();
        assert!(text.contains(
            "ordinary effects: explicit upper bounds and complete callee contracts checked"
        ));
        assert!(text.contains("not effects-aware verification"));
        assert!(text.contains("function bodies proven: 0"));
        assert!(text.contains("calls checked: 0"));
        let bad = run(&[command, &example("explicit_effects_fail.bow")]);
        assert_eq!(bad.status.code(), Some(1));
        assert!(bad.stdout.is_empty());
        let text = String::from_utf8(bad.stderr).unwrap();
        assert!(text.contains("unadmitted effect io"));
        assert!(text.contains("call to middle"));
    }
    let good = run(&[
        "run",
        &example("explicit_effects.bow"),
        "--function",
        "demo",
    ]);
    assert!(good.status.success());
    assert!(good.stderr.is_empty());
    assert_eq!(String::from_utf8(good.stdout).unwrap().trim(), "Bool(true)");
    let bad = run(&[
        "run",
        &example("explicit_effects_fail.bow"),
        "--function",
        "demo",
    ]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(bad.stdout.is_empty());
    assert!(String::from_utf8(bad.stderr)
        .unwrap()
        .contains("unadmitted effect io"));
}

#[test]
fn success_reports_only_supported_proofs() {
    for (command, status) in [("verify", "verified"), ("check", "checked")] {
        let output = run(&[command, &example("battery_ok.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.starts_with(&format!("{status} supported integer contracts:")));
        assert!(text.contains("function bodies proven: 1"));
        assert!(text.contains("calls checked: 1"));
        assert!(
            text.contains("general ownership, effects, and code generation are not implemented")
        );
    }
}

#[test]
fn rejected_programs_return_one_and_no_success_message() {
    for (name, message) in [
        ("battery_fail.bow", "90 <= 80 is false"),
        ("battery_sequence_fail.bow", "50 <= 30 is false"),
        (
            "battery_body_fail.bow",
            "postcondition cannot be established",
        ),
        ("effects.bow", "supported grammar"),
    ] {
        for command in ["verify", "check"] {
            let output = run(&[command, &example(name)]);
            assert_eq!(output.status.code(), Some(1), "{name}");
            assert!(output.stdout.is_empty());
            let text = String::from_utf8(output.stderr).unwrap();
            assert!(text.contains(message), "{text}");
            assert!(text.contains("-->"));
            assert!(text.contains(name));
        }
    }
}

#[test]
fn usage_and_io_errors_return_two() {
    for args in [
        vec!["build"],
        vec!["verify"],
        vec!["--version", "extra"],
        vec!["--help", "extra"],
        vec!["verify", "one.bow", "two.bow"],
        vec!["verify", "file-that-does-not-exist.bow"],
    ] {
        let output = run(&args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty());
    }
    assert!(run(&[]).status.success());
    assert!(run(&["--help"]).status.success());
    assert!(run(&["--version"]).status.success());
}

#[test]
fn ordinary_functions_report_typing_without_execution_or_proof() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("value_flow.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            text.starts_with("checked ordinary value functions; no verified function contracts:")
        );
        assert!(text.contains("ordinary value functions type-checked: 6"));
        assert!(text.contains("not executed or verified; constrained results are not proven"));
        assert!(text.contains("function bodies proven: 0"));
        assert!(text.contains("calls checked: 0"));
        assert!(!text.contains("verified supported integer contracts"));
    }
}

#[test]
fn record_moves_are_checked_without_claiming_execution_or_verification() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("move_values.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("ordinary value functions type-checked: 8"));
        assert!(text.contains("core Copy/move checking passed"));
        assert!(text.contains("whole-value loans checked; Copy-safe borrowed access checked; destruction is not implemented"));
        assert!(text.contains("not executed or verified"));
        assert!(text.contains("function bodies proven: 0"));
    }
}

#[test]
fn ownership_failure_exits_one_and_reports_both_move_sites() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("move_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("use of moved value ticket"));
        assert!(text.contains("move_fail.bow:14:12"));
        assert!(text.contains("into local next at line 12, column 16"));
        assert!(text.contains("ownership checking stopped"));
    }
}

#[test]
fn borrowing_success_reports_loans_without_execution_or_proof() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("borrow_values.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("whole-value loans checked"));
        assert!(text.contains("not executed or verified"));
        assert!(text.contains("function bodies proven: 0"));
        assert!(text.contains("calls checked: 0"));
        assert!(text.contains("destruction is not implemented"));
    }
}

#[test]
fn borrowing_failure_reports_the_conflict_and_earlier_loan_location() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("borrow_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("cannot move ticket while it is shared-borrowed"));
        assert!(text.contains("borrow_fail.bow:20:17"));
        assert!(text.contains("borrow began at line 18, column 16"));
        assert!(text.contains("ownership checking stopped"));
        assert!(!text.contains("LoanId"));
    }
}

#[test]
fn copy_safe_mutation_reports_frontend_acceptance_without_runtime_claims() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("deref_mutation.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("Copy-safe borrowed access checked"));
        assert!(text.contains("not executed or verified"));
        assert!(text.contains("function bodies proven: 0"));
        assert!(text.contains("calls checked: 0"));
        assert!(text.contains("destruction is not implemented"));
    }
}
#[test]
fn non_copy_mutation_failure_explains_the_replacement_boundary() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("deref_mutation_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("cannot replace non-Copy value Ticket"));
        assert!(text.contains("before destruction semantics are defined"));
        assert!(text.contains("deref_mutation_fail.bow:13:5"));
        assert!(text.contains("ownership checking stopped"));
    }
}

#[test]
fn conditional_success_reports_mir_without_execution_or_ordinary_proof() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("if_control_flow.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("ordinary MIR control-flow lowering passed: 1 functions"));
        assert!(text.contains("not executed or verified"));
        assert!(text.contains("function bodies proven: 0"));
    }
}
#[test]
fn conditional_move_failure_reports_prior_path_and_move_location() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("if_move_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("ticket may have been moved on a previous control-flow path"));
        assert!(text.contains("a move occurred at line 13"));
        assert!(text.contains("-->"));
    }
}

#[test]
fn path_sensitive_borrowing_reports_acceptance_and_valid_mir_without_runtime_claims() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("path_sensitive_borrowing.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("ordinary MIR control-flow lowering passed: 1 functions"));
        assert!(text.contains("not executed or verified"));
        assert!(text.contains("function bodies proven: 0"));
    }
}
#[test]
fn post_join_future_reference_reports_original_borrow_conflict() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("path_sensitive_borrowing_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(
            text.contains("cannot create exclusive borrow of owned while shared borrow is active")
        );
        assert!(text.contains("the conflicting borrow began at line 12"));
        assert!(text.contains("-->"));
    }
}

#[test]
fn conditional_initializer_cli_parity() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("conditional_value.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("not executed or verified"));
        assert!(text.contains("function bodies proven: 0"));
        let output = run(&[command, &example("conditional_value_move_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("may have been moved on a previous control-flow path"));
        assert!(text.contains("conditional_value_move_fail.bow"));
    }
}

#[test]
fn local_reassignment_cli_reports_frontend_only_and_borrow_conflict() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("local_reassignment.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("not executed or verified"));
        assert!(text.contains("function bodies proven: 0"));
        let output = run(&[command, &example("local_reassignment_borrow_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("cannot assign current while it is borrowed"));
        assert!(text.contains("conflicting borrow began at line 11"));
        assert!(text.contains("local_reassignment_borrow_fail.bow:13:5"));
        assert!(text.contains("ownership checking stopped"));
    }
}

#[test]
fn while_cli_reports_frontend_only_and_cyclic_ownership_boundaries() {
    for command in ["check", "verify"] {
        for file in ["while_copy.bow", "while_nested.bow"] {
            let output = run(&[command, &example(file)]);
            assert!(output.status.success());
            assert!(output.stderr.is_empty());
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(text.contains("not executed or verified"));
            assert!(text.contains("function bodies proven: 0"));
            assert!(text.contains("ordinary MIR control-flow lowering passed: 1 functions"));
        }
        for (file, message) in [
            (
                "while_reference_fail.bow",
                "cannot move loop-carried mutable reference",
            ),
            (
                "while_move_fail.bow",
                "cannot move pre-existing non-Copy value",
            ),
        ] {
            let output = run(&[command, &example(file)]);
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
            let text = String::from_utf8(output.stderr).unwrap();
            assert!(text.contains(message));
            assert!(
                text.contains("unchanged provenance") || text.contains("future generalized cyclic")
            );
            assert!(text.contains("ownership checking stopped"));
        }
    }
}

#[test]
fn iteration_local_move_cli_parity_and_nested_boundary_diagnostics() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("while_iteration_move.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("ordinary MIR control-flow lowering passed: 3 functions"));
        assert!(text.contains("not executed or verified"));
        assert!(text.contains("function bodies proven: 0"));
        assert!(text.contains("iteration-local Move"));
        for (file, owner) in [
            ("while_carried_move_fail.bow", "ticket"),
            ("while_nested_carried_move_fail.bow", "outer"),
        ] {
            let output = run(&[command, &example(file)]);
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
            let text = String::from_utf8(output.stderr).unwrap();
            assert!(text.contains(&format!(
                "cannot move pre-existing non-Copy value {owner} in while loop"
            )));
            assert!(text.contains("future generalized cyclic ownership analysis"));
            assert!(text.contains("-->"));
            assert!(text.contains("ownership checking stopped"));
        }
    }
}

#[test]
fn iteration_local_borrow_cli_parity_and_relative_reference_boundaries() {
    for command in ["check", "verify"] {
        for file in [
            "while_iteration_borrow.bow",
            "while_iteration_mut_borrow.bow",
            "while_iteration_move_borrow.bow",
        ] {
            let output = run(&[command, &example(file)]);
            assert!(output.status.success());
            assert!(output.stderr.is_empty());
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(text.contains("ordinary MIR control-flow lowering passed"));
            assert!(text.contains("not executed or verified"));
            assert!(text.contains("function bodies proven: 0"));
            assert!(text.contains("iteration-local Move/borrowing"));
        }
        for file in [
            "while_carried_reference_fail.bow",
            "while_nested_reference_fail.bow",
        ] {
            let output = run(&[command, &example(file)]);
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
            let text = String::from_utf8(output.stderr).unwrap();
            assert!(text.contains("cannot move loop-carried mutable reference access"));
            assert!(text.contains("unchanged provenance"));
            assert!(text.contains("-->"));
            assert!(text.contains("ownership checking stopped"));
        }
    }
}

#[test]
fn stable_carried_reference_cli_parity_and_recurrent_conflict() {
    for command in ["check", "verify"] {
        for file in [
            "while_carried_shared.bow",
            "while_carried_mutable.bow",
            "while_carried_nested.bow",
        ] {
            let output = run(&[command, &example(file)]);
            assert!(output.status.success());
            assert!(output.stderr.is_empty());
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(text.contains("not executed or verified"));
            assert!(text.contains("function bodies proven: 0"));
            assert!(text.contains("ordinary MIR control-flow lowering passed"));
        }
        let output = run(&[command, &example("while_recurrent_borrow_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("cannot assign owned while it is borrowed"));
        assert!(text.contains("-->"));
        assert!(text.contains("ownership checking stopped"));
    }
}

#[test]
fn no_value_functions_report_honest_completion_without_proof() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("no_value_functions.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.starts_with("checked ordinary functions; no verified function contracts:"));
        assert!(
            text.contains("ordinary no-value functions type-checked: 3 (not executed or verified)")
        );
        assert!(text.contains("ordinary value functions type-checked: 1"));
        assert!(text.contains("ordinary MIR control-flow lowering passed: 4 functions"));
        assert!(text.contains("function bodies proven: 0"));
        assert!(text.contains("calls checked: 0"));
        for (name, message) in [
            ("no_value_call_fail.bow", "moved"),
            ("no_value_recurrent_fail.bow", "borrow"),
        ] {
            let output = run(&[command, &example(name)]);
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
            let text = String::from_utf8(output.stderr).unwrap();
            assert!(text.contains(message), "{text}");
            assert!(text.contains(name));
        }
    }
}

#[test]
fn ordinary_record_cli_checks_preserve_the_proof_boundary() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("ordinary_records.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("ordinary MIR control-flow lowering passed: 6 functions"));
        assert!(text.contains("function bodies proven: 0"));
        assert!(text.contains("calls checked: 0"));
        assert!(text.contains("not executed or verified"));
        for (name, message) in [
            (
                "ordinary_record_move_fail.bow",
                "use of moved value battery",
            ),
            (
                "ordinary_record_condition_fail.bow",
                "record construction is unsupported in recurring while conditions",
            ),
        ] {
            let output = run(&[command, &example(name)]);
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
            let text = String::from_utf8(output.stderr).unwrap();
            assert!(text.contains(message), "{text}");
            assert!(text.contains(name));
        }
    }
}

#[test]
fn multi_field_record_cli_preserves_whole_record_and_proof_boundaries() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("multiple_field_records.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("ordinary MIR control-flow lowering passed: 1 functions"));
        assert!(text.contains("function bodies proven: 0"));
        assert!(text.contains("calls checked: 0"));
        assert!(text.contains("not executed or verified"));
        let output = run(&[command, &example("multiple_field_record_move_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8(output.stderr)
            .unwrap()
            .contains("use of moved value ticket"));
    }
}

#[test]
fn copy_field_assignment_cli_checks_and_lowers_without_execution_or_proof() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("copy_field_assignment.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("ordinary MIR control-flow lowering passed: 1 functions"));
        assert!(text.contains("function bodies proven: 0"));
        assert!(text.contains("calls checked: 0"));
        assert!(text.contains("not executed or verified"));
        let output = run(&[command, &example("copy_field_assignment_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("cannot assign working.charge while it is borrowed"));
        assert!(text.contains("the conflicting borrow began at line 17"));
    }
}

#[test]
fn reference_field_reads_cli_preserves_last_use_and_whole_record_proof_boundaries() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("reference_field_reads.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("ordinary MIR control-flow lowering passed: 3 functions"));
        assert!(text.contains("function bodies proven: 0"));
        assert!(text.contains("calls checked: 0"));
        assert!(text.contains("not executed or verified"));
        let output = run(&[command, &example("reference_field_reads_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        for context in [
            "working.health",
            "Battery.health",
            "Percent",
            "active shared whole-record loan",
            "the conflicting borrow began at line 15",
        ] {
            assert!(text.contains(context), "{text}");
        }
    }
}

#[test]
fn exclusive_reference_field_write_cli_preserves_proof_scope_and_final_gate_diagnostic() {
    for command in ["check", "verify"] {
        let output = run(&[command, &example("reference_field_assignment.bow")]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("ordinary MIR control-flow lowering passed: 3 functions"));
        assert!(text.contains("function bodies proven: 0"));
        assert!(text.contains("calls checked: 0"));
        let output = run(&[command, &example("reference_field_assignment_fail.bow")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("moved value access"));
        assert!(text.contains("reference_field_assignment_fail.bow"));
    }
}

// Verify strict --require-proof enforcement on bowfin verify:
// 1. Default verify without --require-proof remains backwards-compatible (exits 0
//    while printing function bodies proven: 0) on ordinary-only programs,
//    including an ordinary function that traps with range underflow under run.
// 2. Passing --require-proof either before or after the .bow path fails closed
//    with exit code 1, empty stdout, and a clear stderr diagnostic whenever
//    zero verified function bodies are proven (both ordinary-only and
//    declarations-only files), while succeeding with exit code 0 when at least
//    one verified function body is proven (both pure verified and mixed files)
//    and preserving primary verifier diagnostics when a proof fails.
// 3. Passing --require-proof to check, repeating --require-proof, or omitting
//    the input path after --require-proof fails closed with exit code 2.
#[test]
fn strict_require_proof_mode_enforces_at_least_one_proven_body_and_validates_flags() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("bowfin-issue-175-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();

    let underflow_path = dir.join("ordinary_underflow.bow");
    let underflow_source =
        "// Constrained ten-point domain used to exercise runtime underflow vs static proof.
type Small = range 0..10;

// Helper that returns the minimum Small value so subtracting one underflows at runtime.
function zero_small() -> Small {
    return 0;
}

// Ordinary function that unconditionally underflows Small at runtime without a verified contract.
function trap_underflow() -> Small {
    let zero = zero_small();
    return zero - 1;
}
";
    fs::write(&underflow_path, underflow_source).unwrap();
    let underflow_str = underflow_path.to_str().unwrap();

    let decl_only_path = dir.join("declarations_only.bow");
    fs::write(
        &decl_only_path,
        "// Declarations-only file containing zero functions to verify.
type Percent = range 0..100;
",
    )
    .unwrap();
    let decl_only_str = decl_only_path.to_str().unwrap();

    let mixed_path = dir.join("mixed_verified_and_ordinary.bow");
    let mixed_source = format!(
        "{}
// Companion ordinary helper alongside a proven verified contract.
function helper() -> Percent {{
    return 50;
}}
",
        fs::read_to_string(example("battery_ok.bow")).unwrap()
    );
    fs::write(&mixed_path, mixed_source).unwrap();
    let mixed_str = mixed_path.to_str().unwrap();

    // Runtime execution of the ordinary underflow function traps with exit code 1.
    let trapped = run(&["run", underflow_str, "--function", "trap_underflow"]);
    assert_eq!(trapped.status.code(), Some(1));
    assert!(trapped.stdout.is_empty());

    // Default bowfin verify preserves backwards compatibility (exit 0, honest 0-proof count).
    let default_verify = run(&["verify", underflow_str]);
    assert_eq!(default_verify.status.code(), Some(0));
    assert!(default_verify.stderr.is_empty());
    assert!(String::from_utf8(default_verify.stdout)
        .unwrap()
        .contains("function bodies proven: 0"));

    // Strict --require-proof fails closed (exit 1, empty stdout) in both flag
    // positions and alongside lint options on ordinary-only and declarations-only files.
    for binary in [env!("CARGO_BIN_EXE_bowfin")] {
        for args in [
            vec!["verify", "--require-proof", underflow_str],
            vec!["verify", underflow_str, "--require-proof"],
            vec![
                "verify",
                "--require-proof",
                underflow_str,
                "--deny",
                "commentless-source",
            ],
            vec![
                "verify",
                underflow_str,
                "--allow",
                "commentless-source",
                "--require-proof",
            ],
            vec!["verify", "--require-proof", decl_only_str],
            vec!["verify", decl_only_str, "--require-proof"],
        ] {
            let out = Command::new(binary).args(&args).output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{args:?}");
            assert!(
                out.stdout.is_empty(),
                "stdout must be empty on --require-proof failure: {args:?}"
            );
            let err_text = String::from_utf8(out.stderr).unwrap();
            assert!(err_text.contains("--require-proof failed"), "{err_text}");
            assert!(
                err_text.contains("no verified function bodies were proven"),
                "{err_text}"
            );
            assert!(err_text.contains("function bodies proven: 0"), "{err_text}");
        }

        // Files with >= 1 proven verified function body succeed (exit 0) in both flag positions.
        let battery_ok = example("battery_ok.bow");
        let battery_canonical = example("battery.bow");
        for args in [
            vec!["verify", "--require-proof", &battery_ok],
            vec!["verify", &battery_ok, "--require-proof"],
            vec!["verify", "--require-proof", &battery_canonical],
            vec!["verify", "--require-proof", mixed_str],
            vec![
                "verify",
                mixed_str,
                "--deny",
                "commentless-source",
                "--require-proof",
            ],
        ] {
            let out = Command::new(binary).args(&args).output().unwrap();
            assert_eq!(
                out.status.code(),
                Some(0),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(out.stderr.is_empty(), "{args:?}");
            let stdout_text = String::from_utf8(out.stdout).unwrap();
            assert!(stdout_text.contains("verified supported integer contracts:"));
            assert!(stdout_text.contains("function bodies proven: 1"));
        }

        // When a verified function fails proof, primary verifier diagnostics still take precedence.
        let battery_body_fail = example("battery_body_fail.bow");
        let failed_proof = Command::new(binary)
            .args(["verify", "--require-proof", &battery_body_fail])
            .output()
            .unwrap();
        assert_eq!(failed_proof.status.code(), Some(1));
        assert!(failed_proof.stdout.is_empty());
        let failed_err = String::from_utf8(failed_proof.stderr).unwrap();
        assert!(failed_err.contains("postcondition cannot be established"));
        assert!(!failed_err.contains("--require-proof failed"));

        // Invalid CLI combinations (check with --require-proof, duplicate --require-proof,
        // and missing input path) fail closed with exit code 2.
        for bad_args in [
            vec!["check", "--require-proof", &battery_ok],
            vec!["check", &battery_ok, "--require-proof"],
            vec!["check", "--require-proof"],
            vec!["verify", "--require-proof", "--require-proof", &battery_ok],
            vec!["verify", "--require-proof", &battery_ok, "--require-proof"],
            vec!["verify", &battery_ok, "--require-proof", "--require-proof"],
            vec!["verify", "--require-proof"],
        ] {
            let out = Command::new(binary).args(&bad_args).output().unwrap();
            assert_eq!(out.status.code(), Some(2), "{bad_args:?}");
            assert!(out.stdout.is_empty(), "{bad_args:?}");
            assert!(
                String::from_utf8(out.stderr).unwrap().starts_with("error:"),
                "{bad_args:?}"
            );
        }
    }

    let _ = fs::remove_file(&underflow_path);
    let _ = fs::remove_file(&decl_only_path);
    let _ = fs::remove_file(&mixed_path);
    let _ = fs::remove_dir(&dir);
}

// Verify through the public CLI binary that unsupported operators in verified
// contracts render clear prototype-boundary diagnostics with accurate line and
// column locations instead of parser delimiter or unexpected-character errors.
#[test]
fn cli_renders_clear_unsupported_operator_diagnostics_in_contracts() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("bowfin-issue-176-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file_path = dir.join("unsupported_contract_op.bow");

    for (contract_expr, expected_col, expected_hint) in [
        ("amount < battery.charge", 21, "<="),
        ("battery.charge >= amount", 29, "<="),
        ("battery.charge != amount", 29, "=="),
        (
            "amount * 2 <= battery.charge",
            21,
            "addition (+) and subtraction (-)",
        ),
    ] {
        let content = format!(
            "// Percentage domain for contract diagnostic check.
type Percent = range 0..100;
// Single-field battery record.
record Battery {{
    charge: Percent
}}
// Verified contract intentionally using an unimplemented operator.
verified function consume(battery: &mut Battery, amount: Percent)
    requires {contract_expr}
    ensures battery.charge == old(battery.charge) - amount
{{
    battery.charge -= amount;
}}
"
        );
        fs::write(&file_path, &content).unwrap();
        let path_str = file_path.to_str().unwrap();

        let out = run(&["verify", path_str]);
        assert_eq!(out.status.code(), Some(1), "{contract_expr}");
        assert!(out.stdout.is_empty(), "{contract_expr}");
        let stderr_text = String::from_utf8(out.stderr).unwrap();
        assert!(
            stderr_text.contains("not yet supported in this prototype"),
            "{stderr_text}"
        );
        assert!(stderr_text.contains(expected_hint), "{stderr_text}");
        assert!(
            stderr_text.contains(&format!("{path_str}:9:{expected_col}")),
            "expected column {expected_col} in:
{stderr_text}"
        );
        assert!(!stderr_text.contains("expected Ensures"), "{stderr_text}");
        assert!(
            !stderr_text.contains("unexpected character"),
            "{stderr_text}"
        );
    }

    let _ = fs::remove_file(&file_path);
    let _ = fs::remove_dir(&dir);
}

// Verify through the public CLI binary that verified replenishment contracts
// pass strict --require-proof verification, emit clear counterexamples when the
// upper bound can be exceeded, and execute ordinary + and += with named-range
// overflow trapping under bowfin run.
#[test]
fn cli_verifies_replenishment_contracts_and_runs_ordinary_addition_with_range_traps() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("bowfin-issue-178-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();

    let ok_path = dir.join("replenish_ok.bow");
    fs::write(
        &ok_path,
        r#"// Percentage domain for verified replenishment and ordinary simulation.
type Percent = range 0..100;

// Single-field storage pool record.
record Pool {
    free_slots: Percent
}

// Verified replenishment proving upper-bound preservation and exact addition.
verified function release_slots(pool: &mut Pool, count: Percent)
    requires pool.free_slots + count <= 100
    ensures pool.free_slots == old(pool.free_slots) + count
{
    pool.free_slots += count;
}

// Helper materializing a literal at a Percent parameter boundary.
function pct(value: Percent) -> Percent {
    return value;
}

// Ordinary simulation using + and += across locals, fields, and mutable references.
function simulate() -> Percent {
    let mut copies = pct(10) + 5;
    copies += 20;
    let mut pool = Pool { free_slots: copies };
    pool.free_slots += 15;
    let slot_ref = &mut copies;
    *slot_ref += 5;
    return pool.free_slots + *slot_ref;
}

// Ordinary function intentionally exceeding Percent upper bound via +=.
function trap_overflow() -> Percent {
    let mut copies = pct(80) + 10;
    copies += 15;
    return copies;
}
"#,
    )
    .unwrap();
    let ok_str = ok_path.to_str().unwrap();

    let verify_out = run(&["verify", "--require-proof", ok_str]);
    assert_eq!(
        verify_out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&verify_out.stderr)
    );
    assert!(verify_out.stderr.is_empty());
    assert!(String::from_utf8_lossy(&verify_out.stdout).contains("function bodies proven: 1"));

    let run_ok = run(&["run", ok_str, "--function", "simulate"]);
    assert_eq!(
        run_ok.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&run_ok.stderr)
    );
    assert!(run_ok.stderr.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&run_ok.stdout).trim(),
        "Percent(90)"
    );

    let run_trap = run(&["run", ok_str, "--function", "trap_overflow"]);
    assert_eq!(run_trap.status.code(), Some(1));
    assert!(run_trap.stdout.is_empty());
    let trap_stderr = String::from_utf8_lossy(&run_trap.stderr);
    assert!(trap_stderr.contains("Percent"), "{trap_stderr}");
    assert!(trap_stderr.contains("105"), "{trap_stderr}");

    let bad_path = dir.join("replenish_bad.bow");
    fs::write(
        &bad_path,
        r#"// Percentage domain for unprovable replenishment check.
type Percent = range 0..100;

// Single-field battery record.
record Battery {
    charge: Percent
}

// Ceiling 101 allows charge + amount == 101, violating Percent upper bound 100.
verified function overcharge(battery: &mut Battery, amount: Percent)
    requires battery.charge + amount <= 101
    ensures battery.charge == old(battery.charge) + amount
{
    battery.charge += amount;
}
"#,
    )
    .unwrap();
    let bad_str = bad_path.to_str().unwrap();
    let bad_out = run(&["verify", "--require-proof", bad_str]);
    assert_eq!(bad_out.status.code(), Some(1));
    assert!(bad_out.stdout.is_empty());
    let bad_stderr = String::from_utf8_lossy(&bad_out.stderr);
    assert!(
        bad_stderr.contains("field range preservation cannot be established"),
        "{bad_stderr}"
    );
    assert!(bad_stderr.contains("<= 101 is true"), "{bad_stderr}");

    let _ = fs::remove_file(&ok_path);
    let _ = fs::remove_file(&bad_path);
    let _ = fs::remove_dir(&dir);
}

// Verify end-to-end CLI behavior for non-zero floor preconditions and nominal
// subrange types across bowfin verify --require-proof and bowfin run.
#[test]
fn cli_verifies_nonzero_floors_and_nominal_subranges_and_runs_ordinary_subrange_arithmetic() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("bowfin-issue-177-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();

    let ok_path = dir.join("subrange_floor_ok.bow");
    fs::write(
        &ok_path,
        r#"// Capacity domain and single-unit step subrange within the same domain family.
type Slots = range 0..8;
type Step = range 0..1 of Slots;

// Backup copy domain requiring at least one surviving local copy.
type Copies = range 1..4;
type RemoveStep = range 1..2 of Copies;

// Single-field slot counter record.
record Counter {
    remaining: Slots
}

// Single-field backup vault record.
record Vault {
    copies: Copies
}

// Verified slot reserve keeping at least one slot untouched.
verified function take_with_floor(counter: &mut Counter, step: Step)
    requires step <= counter.remaining - 1
    ensures counter.remaining == old(counter.remaining) - step
{
    counter.remaining -= step;
}

// Verified backup pruning keeping at least one backup copy in 1..4.
verified function prune_backups(vault: &mut Vault, count: RemoveStep)
    requires 1 <= vault.copies - count
    ensures vault.copies == old(vault.copies) - count
{
    vault.copies -= count;
}

// Helper materializing a Slots value.
function mk_slots(v: Slots) -> Slots {
    return v;
}

// Helper materializing a Step value.
function mk_step(v: Step) -> Step {
    return v;
}

// Helper materializing a Copies value.
function mk_copies(v: Copies) -> Copies {
    return v;
}

// Helper materializing a RemoveStep value.
function mk_remove(v: RemoveStep) -> RemoveStep {
    return v;
}

// Ordinary simulation combining ancestor and subrange operands without casts.
function simulate_subranges() -> Slots {
    let base = mk_slots(5);
    let step = mk_step(1);
    let mut current = (step + base) - step;
    current += step;
    if step <= current {
        return current - step;
    }
    return mk_slots(0);
}

// Ordinary function intentionally violating the Copies 1..4 lower bound at runtime.
function trap_below_floor() -> Copies {
    let have = mk_copies(2);
    let drop_two = mk_remove(2);
    return have - drop_two;
}
"#,
    )
    .unwrap();
    let ok_str = ok_path.to_str().unwrap();

    let verify_out = run(&["verify", "--require-proof", ok_str]);
    assert_eq!(
        verify_out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&verify_out.stderr)
    );
    assert!(verify_out.stderr.is_empty());
    assert!(String::from_utf8_lossy(&verify_out.stdout).contains("function bodies proven: 2"));

    let run_ok = run(&["run", ok_str, "--function", "simulate_subranges"]);
    assert_eq!(
        run_ok.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&run_ok.stderr)
    );
    assert!(run_ok.stderr.is_empty());
    assert_eq!(String::from_utf8_lossy(&run_ok.stdout).trim(), "Slots(5)");

    let run_trap = run(&["run", ok_str, "--function", "trap_below_floor"]);
    assert_eq!(run_trap.status.code(), Some(1));
    assert!(run_trap.stdout.is_empty());
    let trap_stderr = String::from_utf8_lossy(&run_trap.stderr);
    assert!(trap_stderr.contains("Copies"), "{trap_stderr}");
    assert!(trap_stderr.contains("1..4"), "{trap_stderr}");

    let bad_path = dir.join("subrange_floor_bad.bow");
    fs::write(
        &bad_path,
        r#"// Non-zero lower-bound copy count without a positive floor guard.
type Copies = range 1..4;
type RemoveStep = range 1..2 of Copies;

// Single-field backup vault record.
record Vault {
    copies: Copies
}

// Floor 0 allows vault.copies == 1 and count == 1, producing 0 outside 1..4.
verified function broken_prune(vault: &mut Vault, count: RemoveStep)
    requires 0 <= vault.copies - count
    ensures vault.copies == old(vault.copies) - count
{
    vault.copies -= count;
}
"#,
    )
    .unwrap();
    let bad_str = bad_path.to_str().unwrap();
    let bad_out = run(&["verify", "--require-proof", bad_str]);
    assert_eq!(bad_out.status.code(), Some(1));
    assert!(bad_out.stdout.is_empty());
    let bad_stderr = String::from_utf8_lossy(&bad_out.stderr);
    assert!(
        bad_stderr.contains("field range preservation cannot be established"),
        "{bad_stderr}"
    );
    assert!(bad_stderr.contains("0 <= 1 - 1 is true"), "{bad_stderr}");

    let _ = fs::remove_file(&ok_path);
    let _ = fs::remove_file(&bad_path);
    let _ = fs::remove_dir(&dir);
}

// Verify end-to-end CLI handling for multi-field verified state records, coupled
// RAID10 survival invariants, multi-field top-level harness execution, and
// field-qualified counterexample diagnostics under strict --require-proof mode.
#[test]
fn cli_verifies_multifield_raid10_contracts_and_reports_field_qualified_counterexamples() {
    use std::fs;
    let dir = std::env::temp_dir().join(format!(
        "bowfin_cli_multifield_raid10_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();

    let ok_path = dir.join("raid10_ok.bow");
    fs::write(
        &ok_path,
        r#"// Spare disk count per mirror leg and single-disk pull step subrange.
type Spare = range 0..2;
type Pull = range 1..1 of Spare;

// Coupled RAID10 striped pair of two-disk mirrors.
record Array {
    mirror_a: Spare,
    mirror_b: Spare
}

// Pull from mirror A while preserving at least one healthy spare across the pair.
verified function pull_mirror_a(array: &mut Array, amount: Pull)
    requires amount <= array.mirror_a && 1 <= array.mirror_a + array.mirror_b - amount
    ensures array.mirror_a == old(array.mirror_a) - amount
        && array.mirror_b == old(array.mirror_b)
        && 1 <= array.mirror_a + array.mirror_b
{
    array.mirror_a -= amount;
}

// Rebuild mirror A back up to full two-disk redundancy.
verified function rebuild_mirror_a(array: &mut Array, amount: Pull)
    requires array.mirror_a + amount <= 2
    ensures array.mirror_a == old(array.mirror_a) + amount
{
    array.mirror_a += amount;
}

// Execute a three-call verification harness over the coupled two-field record.
let mut array = Array { mirror_a: 2, mirror_b: 1 };
pull_mirror_a(&mut array, 1);
pull_mirror_a(&mut array, 1);
rebuild_mirror_a(&mut array, 1);
"#,
    )
    .unwrap();
    let ok_str = ok_path.to_str().unwrap();

    let verify_out = run(&["verify", "--require-proof", ok_str]);
    assert_eq!(
        verify_out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&verify_out.stderr)
    );
    assert!(verify_out.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&verify_out.stdout);
    assert!(stdout.contains("function bodies proven: 2"), "{stdout}");
    assert!(stdout.contains("calls checked: 3"), "{stdout}");

    let bad_path = dir.join("raid10_bad.bow");
    fs::write(
        &bad_path,
        r#"// Spare disk count per mirror leg and single-disk pull step subrange.
type Spare = range 0..2;
type Pull = range 1..1 of Spare;

// Coupled RAID10 striped pair of two-disk mirrors.
record Array {
    mirror_a: Spare,
    mirror_b: Spare
}

// Omitting the coupled sum floor allows pulling the last healthy disk in the array.
verified function unsafe_pull_mirror_a(array: &mut Array, amount: Pull)
    requires amount <= array.mirror_a
    ensures array.mirror_a == old(array.mirror_a) - amount
        && 1 <= array.mirror_a + array.mirror_b
{
    array.mirror_a -= amount;
}
"#,
    )
    .unwrap();
    let bad_str = bad_path.to_str().unwrap();
    let bad_out = run(&["verify", "--require-proof", bad_str]);
    assert_eq!(bad_out.status.code(), Some(1));
    assert!(bad_out.stdout.is_empty());
    let bad_stderr = String::from_utf8_lossy(&bad_out.stderr);
    assert!(
        bad_stderr.contains("postcondition cannot be established"),
        "{bad_stderr}"
    );
    assert!(
        bad_stderr.contains("old(array.mirror_a) == 1"),
        "{bad_stderr}"
    );
    assert!(
        bad_stderr.contains("old(array.mirror_b) == 0"),
        "{bad_stderr}"
    );
    assert!(
        bad_stderr.contains("computed array.mirror_a + array.mirror_b == 0"),
        "{bad_stderr}"
    );

    let _ = fs::remove_file(&ok_path);
    let _ = fs::remove_file(&bad_path);
    let _ = fs::remove_dir(&dir);
}

// Verify that trailing arguments after `--help` / `-h` / `help`, help flags
// mixed alongside positional paths or other subcommand flags, and unknown
// top-level command typos all fail closed on stderr with exit code 2, empty
// stdout, and zero welcome-banner chatter.
#[test]
fn issue_207_subcommand_help_trailing_arguments_and_unknown_commands_fail_closed() {
    let sample_path = example("battery_ok.bow");

    // Trailing arguments after top-level or subcommand help fail closed with
    // `error: too many arguments` on stderr and exit code 2.
    for args in [
        vec!["--help", "extra"],
        vec!["-h", "extra"],
        vec!["help", "extra"],
        vec!["help", "check"],
        vec!["check", "--help", "extra"],
        vec!["verify", "-h", "extra"],
        vec!["run", "--help", &sample_path],
        vec!["build", "-h", "--experimental-native"],
        vec!["audit", "--help", "extra"],
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert_eq!(out.stderr, b"error: too many arguments\n", "{args:?}");
    }

    // Help flags mixed after positional source paths or other subcommand flags
    // fail closed on stderr with exit code 2 rather than silently executing or
    // printing help mid-invocation.
    for (args, expected_flag) in [
        (vec!["check", &sample_path, "--help"], "--help"),
        (vec!["verify", "--require-proof", "-h"], "-h"),
        (vec!["run", &sample_path, "--help"], "--help"),
        (vec!["run", &sample_path, "--function", "main", "-h"], "-h"),
        (vec!["audit", &sample_path, "-h"], "-h"),
        (vec!["build", &sample_path, "--help"], "--help"),
        (
            vec![
                "build",
                &sample_path,
                "--experimental-native",
                "--emit-c",
                "-h",
            ],
            "-h",
        ),
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(
            stderr,
            format!("error: unexpected arguments alongside {expected_flag}\n"),
            "{args:?}"
        );
    }

    // Unknown top-level commands report a crisp error and `--help` hint on
    // stderr with exit code 2 and never print the welcome banner.
    for unknown in ["foo", "--bogus", "-x"] {
        let out = run(&[unknown]);
        assert_eq!(out.status.code(), Some(2), "{unknown}");
        assert!(out.stdout.is_empty(), "{unknown}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(
            stderr,
            format!("error: unknown command '{unknown}'\nrun 'bowfin --help' for usage\n")
        );
        assert!(!stderr.contains("Welcome!"));
    }
}

// Verify end-to-end CLI check and run execution for opt-in linear records and
// plain-English zero-backtick diagnostics on unconsumed linear paths.
#[test]
fn issue_186a_cli_checks_and_runs_linear_records_and_renders_plain_english_diagnostics() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("bowfin-issue-186a-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();

    let ok_path = dir.join("linear_ok.bow");
    fs::write(
        &ok_path,
        r#"// Domain range for linear CLI workflow verification.
type Amount = range 0..200;

// Opt-in must-consume linear voucher record.
linear record Voucher {
    credit: Amount
}

// Read voucher credit by shared borrow without consuming custody.
function read_credit(v: &Voucher) -> Amount {
    return v.credit;
}

// Add bonus credit through an exclusive borrow without consuming custody.
function add_bonus(v: &mutable Voucher, bonus: Amount) {
    v.credit += bonus;
}

// Consume a Voucher by value and issue a settled Voucher with matching credit.
function settle_voucher(v: Voucher, extra: Amount) -> Voucher {
    let mutable next = v;
    next.credit = next.credit + extra;
    return next;
}

// Execute a linear lifecycle through borrows, mutation, consuming call, and return.
function main_flow() -> Voucher {
    let mutable v = Voucher { credit: 40 };
    add_bonus(&mutable v, 15);
    let snapshot = read_credit(&v);
    let settled = settle_voucher(v, snapshot);
    return settled;
}
"#,
    )
    .unwrap();
    let ok_str = ok_path.to_str().unwrap();

    let check_ok = run(&["check", ok_str]);
    assert_eq!(
        check_ok.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&check_ok.stderr)
    );
    assert!(check_ok.stderr.is_empty());

    let run_ok = run(&["run", ok_str, "--function", "main_flow"]);
    assert_eq!(
        run_ok.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&run_ok.stderr)
    );
    assert!(run_ok.stderr.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&run_ok.stdout).trim(),
        "Voucher { credit: Amount(110) }"
    );

    let leak_path = dir.join("linear_leak.bow");
    fs::write(
        &leak_path,
        r#"// Domain range for negative linear CLI diagnostic verification.
type Amount = range 0..200;

// Opt-in must-consume linear voucher record.
linear record Voucher {
    credit: Amount
}

// Intentionally leak Voucher on function fallthrough after reading a Copy field.
function leak_demo() {
    let leaked = Voucher { credit: 25 };
    let _copy = leaked.credit;
}
"#,
    )
    .unwrap();
    let leak_str = leak_path.to_str().unwrap();

    let check_fail = run(&["check", leak_str]);
    assert_eq!(check_fail.status.code(), Some(1));
    assert!(check_fail.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&check_fail.stderr);
    assert!(
        stderr.contains("unconsumed linear binding leaked of type Voucher at function fallthrough"),
        "{stderr}"
    );
    assert!(
        stderr.contains("linear binding leaked of type Voucher was introduced at line 11"),
        "{stderr}"
    );
    assert!(
        !stderr.contains('`'),
        "unexpected backtick in CLI stderr: {stderr}"
    );

    let non_linear_wrap_path = dir.join("non_linear_wrap.bow");
    fs::write(
        &non_linear_wrap_path,
        r#"// Domain range and linear record for [F-218-01] CLI wrapper checks.
type Amount = range 0..200;

// Linear token record.
linear record Token {
    credit: Amount
}

// Non-linear wrapper attempting to embed Token.
record Wrapper {
    inner: Token
}
"#,
    )
    .unwrap();
    let nl_out = run(&["check", non_linear_wrap_path.to_str().unwrap()]);
    assert_eq!(nl_out.status.code(), Some(1));
    let nl_stderr = String::from_utf8_lossy(&nl_out.stderr);
    assert!(
        nl_stderr
            .contains("non-linear record Wrapper cannot contain linear field inner of type Token"),
        "{nl_stderr}"
    );
    assert!(
        nl_stderr.contains("nested record fields are not yet supported in source"),
        "{nl_stderr}"
    );
    assert!(!nl_stderr.contains('`'), "{nl_stderr}");

    let linear_wrap_path = dir.join("linear_wrap.bow");
    fs::write(
        &linear_wrap_path,
        r#"// Domain range and linear record for [F-218-01] CLI linear wrapper check.
type Amount = range 0..200;

// Linear token record.
linear record Token {
    credit: Amount
}

// Linear wrapper attempting to embed Token in source.
linear record Wrapper {
    inner: Token
}
"#,
    )
    .unwrap();
    let lw_out = run(&["check", linear_wrap_path.to_str().unwrap()]);
    assert_eq!(lw_out.status.code(), Some(1));
    let lw_stderr = String::from_utf8_lossy(&lw_out.stderr);
    assert!(
        lw_stderr
            .contains("linear record Wrapper field inner cannot have nested record type Token"),
        "{lw_stderr}"
    );
    assert!(
        lw_stderr.contains("nested record fields are not yet supported in source"),
        "{lw_stderr}"
    );
    assert!(!lw_stderr.contains("unknown range type"), "{lw_stderr}");
    assert!(!lw_stderr.contains('`'), "{lw_stderr}");

    let _ = fs::remove_file(&ok_path);
    let _ = fs::remove_file(&leak_path);
    let _ = fs::remove_file(&non_linear_wrap_path);
    let _ = fs::remove_file(&linear_wrap_path);
    let _ = fs::remove_dir(&dir);
}

// Verify Issue #219 CLI help and argument-ordering requirements:
// 1. Top-level bowfin --help leads with <file.bow> across all five subcommand
//    Usage lines, documents --help-profiles, and omits detailed sensor-demo
//    fixture scenario and capability grant catalogs.
// 2. Top-level bowfin --help-profiles exits 0 on stdout with complete plain-text
//    documentation for --profile, --scenario, --grants, and --sensor-limit and
//    rejects unexpected extra or subcommand-mixed arguments fail-closed on
//    stderr with exit code 2.
// 3. bowfin check and bowfin verify accept their CLI flags in any order (both
//    before and after <file.bow>), and run/audit/build preserve full runtime
//    behavior for all four sensor-demo profile flags.
#[test]
fn issue_219_help_profiles_normalized_usage_and_order_independent_flags() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let help_out = run(&["--help"]);
    assert_eq!(help_out.status.code(), Some(0));
    assert!(help_out.stderr.is_empty());
    let help_stdout = String::from_utf8(help_out.stdout).unwrap();

    // Every subcommand Usage synopsis in top-level --help must lead with <file.bow>.
    for usage_line in [
        "  bowfin check <file.bow> [options]\n",
        "  bowfin verify <file.bow> [--require-proof] [options]\n",
        "  bowfin run <file.bow> --function <name> [options]\n",
        "  bowfin audit <file.bow> --function <name> --profile sensor-demo [options]\n",
        "  bowfin build <file.bow> --function <name> --experimental-native (--backend <llvm|c> | --emit-llvm [<path>] | --emit-c [<path>]) [options]\n",
        "  bowfin --help-profiles\n",
    ] {
        assert!(
            help_stdout.contains(usage_line),
            "missing Usage line {usage_line:?} in bowfin --help"
        );
    }
    assert!(!help_stdout.contains("bowfin check [options] <file.bow>"));
    assert!(!help_stdout.contains("bowfin verify [--require-proof] [options] <file.bow>"));
    assert!(!help_stdout.contains('\x60'));
    assert!(!help_stdout.contains('*'));

    // Top-level --help must omit the detailed sensor-demo fixture options.
    for omitted in [
        "--profile <name>",
        "--scenario",
        "--grants",
        "--sensor-limit",
        "no-sensor",
        "open-io-failure",
        "finish-partial-io-failure",
        "open-finish-release",
    ] {
        assert!(
            !help_stdout.contains(omitted),
            "unexpected sensor-demo detail '{omitted}' in top-level bowfin --help"
        );
    }

    // Top-level bowfin --help-profiles prints the complete plain-text profile
    // and sensor-demo fixture reference on stdout and exits 0.
    let profiles_out = run(&["--help-profiles"]);
    assert_eq!(profiles_out.status.code(), Some(0));
    assert!(profiles_out.stderr.is_empty());
    let profiles_stdout = String::from_utf8(profiles_out.stdout).unwrap();
    assert!(!profiles_stdout.contains('\x60'));
    assert!(!profiles_stdout.contains('*'));
    for expected in [
        "Trusted execution profiles and sensor-demo fixture options.",
        "Trusted Profile & sensor-demo Fixture Options:",
        "--profile <name>",
        "--scenario <name>",
        "sample, no-sensor, open-io-failure, no-sample,",
        "read-io-failure, finish-io-failure,",
        "finish-partial-io-failure, warning, critical",
        "--grants <set>",
        "all, none, finish-release, open-finish-release,",
        "open-release, read-release, release",
        "--sensor-limit <count>",
        "(default: 16, max: 1024)",
        "Run 'bowfin --help' for general commands, options, budget ceilings, and exit codes.",
    ] {
        assert!(
            profiles_stdout.contains(expected),
            "missing '{expected}' in bowfin --help-profiles"
        );
    }

    // Extra trailing arguments after top-level --help-profiles fail closed on
    // stderr with exit code 2 and empty stdout.
    for extra_args in [
        vec!["--help-profiles", "extra"],
        vec!["--help-profiles", "sensor-demo"],
        vec!["--help-profiles", "--help"],
    ] {
        let out = run(&extra_args);
        assert_eq!(out.status.code(), Some(2), "{extra_args:?}");
        assert!(out.stdout.is_empty(), "{extra_args:?}");
        assert_eq!(out.stderr, b"error: too many arguments\n", "{extra_args:?}");
    }

    // Mixing --help-profiles with any subcommand or subcommand arguments fails
    // closed on stderr with exit code 2 and empty stdout.
    let battery_ok = example("battery_ok.bow");
    for mixed_args in [
        vec!["check", "--help-profiles"],
        vec!["check", &battery_ok, "--help-profiles"],
        vec!["verify", "--help-profiles"],
        vec!["verify", &battery_ok, "--require-proof", "--help-profiles"],
        vec!["run", "--help-profiles"],
        vec!["run", &battery_ok, "--help-profiles"],
        vec!["run", &battery_ok, "--function", "main", "--help-profiles"],
        vec!["audit", "--help-profiles"],
        vec!["audit", &battery_ok, "--help-profiles"],
        vec!["build", "--help-profiles"],
        vec!["build", &battery_ok, "--help-profiles"],
        vec![
            "build",
            &battery_ok,
            "--experimental-native",
            "--emit-c",
            "--help-profiles",
        ],
    ] {
        let out = run(&mixed_args);
        assert_eq!(out.status.code(), Some(2), "{mixed_args:?}");
        assert!(out.stdout.is_empty(), "{mixed_args:?}");
        assert_eq!(
            out.stderr, b"error: unexpected arguments alongside --help-profiles\n",
            "{mixed_args:?}"
        );
    }

    // Create a temporary commentless .bow file and a temporary output path to
    // verify order-independent check/verify flags and preserved sensor-demo
    // runtime flag behavior across run, audit, and build.
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("bowfin-issue-219-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let commentless_path = dir.join("commentless_order.bow");
    fs::write(
        &commentless_path,
        "type Count = range 0..10;\nfunction id(x: Count) -> Count { return x; }\n",
    )
    .unwrap();
    let commentless_str = commentless_path.to_str().unwrap();

    // bowfin check accepts lint flags both after <file.bow> and before <file.bow>.
    let check_deny_after = run(&["check", commentless_str, "--deny", "commentless-source"]);
    let check_deny_before = run(&["check", "--deny", "commentless-source", commentless_str]);
    assert_eq!(check_deny_after.status.code(), Some(1));
    assert_eq!(check_deny_before.status.code(), Some(1));
    assert_eq!(check_deny_after.stdout, check_deny_before.stdout);
    assert_eq!(check_deny_after.stderr, check_deny_before.stderr);

    let check_allow_after = run(&[
        "check",
        commentless_str,
        "--allow",
        "commentless-source",
        "--max-lint-report-bytes",
        "1024",
    ]);
    let check_allow_before = run(&[
        "check",
        "--allow",
        "commentless-source",
        "--max-lint-report-bytes",
        "1024",
        commentless_str,
    ]);
    let check_allow_split = run(&[
        "check",
        "--allow",
        "commentless-source",
        commentless_str,
        "--max-lint-report-bytes",
        "1024",
    ]);
    assert_eq!(check_allow_after.status.code(), Some(0));
    assert_eq!(check_allow_before.status.code(), Some(0));
    assert_eq!(check_allow_split.status.code(), Some(0));
    assert!(check_allow_after.stderr.is_empty());
    assert_eq!(check_allow_after.stdout, check_allow_before.stdout);
    assert_eq!(check_allow_after.stdout, check_allow_split.stdout);

    // bowfin verify accepts --require-proof and lint flags both after and before <file.bow>.
    let verify_ok_after = run(&[
        "verify",
        &battery_ok,
        "--require-proof",
        "--allow",
        "commentless-source",
    ]);
    let verify_ok_before = run(&[
        "verify",
        "--require-proof",
        "--allow",
        "commentless-source",
        &battery_ok,
    ]);
    let verify_ok_split = run(&[
        "verify",
        "--require-proof",
        &battery_ok,
        "--allow",
        "commentless-source",
    ]);
    assert_eq!(verify_ok_after.status.code(), Some(0));
    assert_eq!(verify_ok_before.status.code(), Some(0));
    assert_eq!(verify_ok_split.status.code(), Some(0));
    assert!(verify_ok_after.stderr.is_empty());
    assert_eq!(verify_ok_after.stdout, verify_ok_before.stdout);
    assert_eq!(verify_ok_after.stdout, verify_ok_split.stdout);

    let verify_fail_after = run(&[
        "verify",
        commentless_str,
        "--require-proof",
        "--allow",
        "commentless-source",
    ]);
    let verify_fail_before = run(&[
        "verify",
        "--require-proof",
        "--allow",
        "commentless-source",
        commentless_str,
    ]);
    assert_eq!(verify_fail_after.status.code(), Some(1));
    assert_eq!(verify_fail_before.status.code(), Some(1));
    assert_eq!(verify_fail_after.stdout, verify_fail_before.stdout);
    assert_eq!(verify_fail_after.stderr, verify_fail_before.stderr);

    // Runtime handling for --profile, --scenario, --grants, and --sensor-limit
    // remains unchanged across run, audit, and build.
    let trusted_sensor = example("trusted_sensor.bow");
    let run_sensor = run(&[
        "run",
        &trusted_sensor,
        "--function",
        "sample",
        "--profile",
        "sensor-demo",
        "--scenario",
        "no-sensor",
        "--grants",
        "all",
        "--sensor-limit",
        "8",
    ]);
    assert_eq!(run_sensor.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&run_sensor.stdout).trim(),
        "Error(SensorError(1))"
    );

    let audit_sensor = run(&[
        "audit",
        &trusted_sensor,
        "--function",
        "sample",
        "--profile",
        "sensor-demo",
        "--scenario",
        "sample",
        "--grants",
        "all",
        "--sensor-limit",
        "8",
    ]);
    assert_eq!(audit_sensor.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&audit_sensor.stdout).contains("authority account v1"));

    let audit_denied = run(&[
        "audit",
        &trusted_sensor,
        "--function",
        "sample",
        "--profile",
        "sensor-demo",
        "--scenario",
        "sample",
        "--grants",
        "open-release",
        "--sensor-limit",
        "8",
    ]);
    assert_eq!(audit_denied.status.code(), Some(1));

    let emitted_c = dir.join("trusted_sensor.c");
    let build_sensor = run(&[
        "build",
        &trusted_sensor,
        "--function",
        "sample",
        "--experimental-native",
        "--emit-c",
        emitted_c.to_str().unwrap(),
        "--profile",
        "sensor-demo",
        "--scenario",
        "sample",
        "--grants",
        "all",
        "--sensor-limit",
        "8",
    ]);
    assert_eq!(
        build_sensor.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&build_sensor.stderr)
    );
    assert!(emitted_c.is_file());

    let _ = fs::remove_file(&emitted_c);
    let _ = fs::remove_file(&commentless_path);
    let _ = fs::remove_dir(&dir);
}

// Verify Issue #222 user-facing CLI wording across bowfin --help and all
// bowfin build diagnostic paths:
// 1. Top-level bowfin --help reports Stage N2B-2 under build Options with zero
//    Stage N2B-2a strings and zero Markdown formatting.
// 2. Invoking bowfin build without --experimental-native exits 2 and reports
//    Stage N2B-2 on stderr.
// 3. Native admission rejections (4096-byte BowfinAbiV2 value-ceiling rejection
//    across both --emit-c and --emit-llvm) exit 1 and report Stage N2B-2 in
//    both the error header and the help hint with zero Stage N2B-2a strings or
//    Markdown backticks, and compiler/main.rs retains zero stale Stage N2B-2a
//    literals across all diagnostic branches.
#[test]
fn issue_222_cli_help_and_native_build_diagnostics_report_stage_n2b2() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let main_source = include_str!("../main.rs");
    assert!(
        !main_source.contains("Stage N2B-2a"),
        "compiler/main.rs must not contain stale Stage N2B-2a user-facing strings"
    );
    assert!(
        main_source.contains(
            "help: Stage N2B-2 (--experimental-native) supports ordinary functions, explicit effects, and the sensor-demo linear Sensor profile;"
        ),
        "compiler/main.rs must carry Stage N2B-2 wording on the resource/profile admission help branch"
    );

    let help_out = run(&["--help"]);
    assert_eq!(help_out.status.code(), Some(0));
    assert!(help_out.stderr.is_empty());
    let help_stdout = String::from_utf8(help_out.stdout).unwrap();
    assert!(
        help_stdout.contains(
            "  --experimental-native              Enable experimental Stage N2B-2 native compilation (required)\n"
        ),
        "{help_stdout}"
    );
    assert!(!help_stdout.contains("Stage N2B-2a"), "{help_stdout}");
    assert!(!help_stdout.contains('\x60'), "{help_stdout}");

    let ordinary = example("ordinary_run.bow");
    let missing_flag = run(&["build", &ordinary, "--function", "demo", "--emit-c"]);
    assert_eq!(missing_flag.status.code(), Some(2));
    assert!(missing_flag.stdout.is_empty());
    let missing_stderr = String::from_utf8(missing_flag.stderr).unwrap();
    assert_eq!(
        missing_stderr,
        "error: native compilation is experimental in Stage N2B-2; pass --experimental-native (or use 'bowfin run' for interpreter execution)\n"
    );
    assert!(!missing_stderr.contains("Stage N2B-2a"));
    assert!(!missing_stderr.contains('\x60'));

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("bowfin-issue-222-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();

    // An oversized 4344-byte nested Result value exceeding the 4096-byte
    // BowfinAbiV2 ceiling triggers native admission rejection and reports
    // Stage N2B-2 in both the error header and the help hint.
    let l1 = "Result<success: Row16, failure: Row16>";
    let l2 = format!("Result<success: {l1}, failure: {l1}>");
    let l3 = format!("Result<success: {l2}, failure: {l2}>");
    let l4 = format!("Result<success: {l3}, failure: {l3}>");
    let l5 = format!("Result<success: {l4}, failure: {l4}>");
    let oversized_path = dir.join("oversized_n2b2.bow");
    fs::write(
        &oversized_path,
        format!(
            "// Oversized 4344-byte Result fixture for Stage N2B-2 CLI diagnostic check.\ntype Small = range 0..10;\nrecord Row16 {{ f0: Small, f1: Small, f2: Small, f3: Small, f4: Small, f5: Small, f6: Small, f7: Small, f8: Small, f9: Small, f10: Small, f11: Small, f12: Small, f13: Small, f14: Small, f15: Small }}\nfunction mk() -> Row16 {{ return Row16 {{ f0: 1, f1: 1, f2: 1, f3: 1, f4: 1, f5: 1, f6: 1, f7: 1, f8: 1, f9: 1, f10: 1, f11: 1, f12: 1, f13: 1, f14: 1, f15: 1 }}; }}\nfunction drop_l1(x: {l1}) -> bool {{ match x {{ Ok(a) => {{ return a.f0 == 1; }} Error(b) => {{ return b.f0 == 1; }} }} }}\nfunction drop_l2(x: {l2}) -> bool {{ match x {{ Ok(a) => {{ return drop_l1(a); }} Error(b) => {{ return drop_l1(b); }} }} }}\nfunction drop_l3(x: {l3}) -> bool {{ match x {{ Ok(a) => {{ return drop_l2(a); }} Error(b) => {{ return drop_l2(b); }} }} }}\nfunction drop_l4(x: {l4}) -> bool {{ match x {{ Ok(a) => {{ return drop_l3(a); }} Error(b) => {{ return drop_l3(b); }} }} }}\nfunction wide() -> {l5} {{ return Ok(Ok(Ok(Ok(Ok(mk()))))); }}\nfunction demo() -> bool {{ if false {{ match wide() {{ Ok(a) => {{ return drop_l4(a); }} Error(b) => {{ return drop_l4(b); }} }} }} return true; }}\n"
        ),
    )
    .unwrap();
    let oversized_str = oversized_path.to_str().unwrap();

    for (emit_flag, out_file) in [("--emit-llvm", "never_b.ll"), ("--emit-c", "never_b.c")] {
        let out_path = dir.join(out_file);
        let rej_abi = run(&[
            "build",
            oversized_str,
            "--function",
            "demo",
            "--experimental-native",
            emit_flag,
            out_path.to_str().unwrap(),
            "--max-tokens",
            "2048",
            "--max-frontend-work",
            "10000000000000000",
            "--max-admission-storage",
            "1073741824",
            "--max-diagnostic-storage",
            "4194304",
        ]);
        assert_eq!(rej_abi.status.code(), Some(1));
        assert!(rej_abi.stdout.is_empty());
        assert!(!out_path.exists());
        let rej_abi_err = String::from_utf8(rej_abi.stderr).unwrap();
        assert!(
            rej_abi_err.contains(&format!(
                "error: Stage N2B-2 native admission rejected '{oversized_str}' (entry 'demo'):"
            )),
            "{rej_abi_err}"
        );
        assert!(
            rej_abi_err.contains(
                "help: Stage N2B-2 (--experimental-native) compiles ordinary functions within the 4096-byte BowfinAbiV2 value ceiling;"
            ),
            "{rej_abi_err}"
        );
        assert!(!rej_abi_err.contains("Stage N2B-2a"), "{rej_abi_err}");
        assert!(!rej_abi_err.contains('\x60'), "{rej_abi_err}");
    }

    let _ = fs::remove_file(&oversized_path);
    let _ = fs::remove_dir(&dir);
}

// End-to-end CLI check and run verification for Issue #186 Slice 2 (#186b)
// LSEC Part A static on error compensation, confirming happy-path execution,
// LIFO error-path compensation execution, and plain-English zero-backtick
// CLI diagnostics on invalid on error programs.
#[test]
fn cli_runs_lsec_on_error_compensations_and_renders_plain_english_diagnostics() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("bowfin-issue-186b-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();

    let valid_path = dir.join("lsec_valid.bow");
    fs::write(
        &valid_path,
        "// LSEC Part A CLI test fixture.
type Step = range 0..10;
type ErrCode = range 1..9;
record Bus { last: Step }
linear record Slot { id: Step }
function claim(allow: bool, id: Step, fail_code: ErrCode) -> Result<success: Slot, failure: ErrCode> {
    if allow { return Ok(Slot { id: id }); }
    return Error(fail_code);
}
function abort_slot(bus: &mutable Bus, slot: Slot) {
    let Slot { id } = slot;
    bus.last = id;
}
function run_flow(fail_third: bool) -> Result<success: Step, failure: ErrCode> {
    let mutable bus = Bus { last: 0 };
    let a = claim(true, 1, 1) or return;
    on error abort_slot(&mutable bus, a);
    let b = claim(!fail_third, 2, 7) or return;
    let Slot { id: id_b } = b;
    let Slot { id: id_a } = a;
    return Ok(id_a + id_b);
}
function run_ok() -> Result<success: Step, failure: ErrCode> { return run_flow(false); }
function run_lifo_err() -> Result<success: Step, failure: ErrCode> { return run_flow(true); }
",
    )
    .unwrap();
    let valid_str = valid_path.to_str().unwrap();

    let check_out = run(&["check", valid_str]);
    assert_eq!(check_out.status.code(), Some(0));
    assert!(check_out.stderr.is_empty());

    let ok_out = run(&["run", valid_str, "--function", "run_ok"]);
    assert_eq!(
        ok_out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    assert!(ok_out.stderr.is_empty());
    assert!(String::from_utf8(ok_out.stdout)
        .unwrap()
        .contains("Ok(Step(3))"));

    let err_out = run(&["run", valid_str, "--function", "run_lifo_err"]);
    assert_eq!(err_out.status.code(), Some(0));
    assert!(err_out.stderr.is_empty());
    assert!(String::from_utf8(err_out.stdout)
        .unwrap()
        .contains("Error(ErrCode(7))"));

    let invalid_path = dir.join("lsec_invalid.bow");
    fs::write(
        &invalid_path,
        "// LSEC Part A negative CLI test fixture: duplicate on error arming.
type Step = range 0..10;
linear record Slot { id: Step }
function abort_slot(s: Slot) { let Slot { id: _id } = s; }
function bad() {
    let s = Slot { id: 1 };
    on error abort_slot(s);
    on error abort_slot(s);
    abort_slot(s);
}
",
    )
    .unwrap();
    let invalid_str = invalid_path.to_str().unwrap();

    let bad_out = run(&["check", invalid_str]);
    assert_eq!(bad_out.status.code(), Some(1));
    assert!(bad_out.stdout.is_empty());
    let bad_stderr = String::from_utf8(bad_out.stderr).unwrap();
    assert!(
        bad_stderr.contains("duplicate on error compensation for linear binding s of type Slot"),
        "{bad_stderr}"
    );
    assert!(
        !bad_stderr.contains('\x60') && !bad_stderr.contains('*'),
        "{bad_stderr}"
    );

    let arm_invalid_path = dir.join("lsec_arm_mut_invalid.bow");
    fs::write(
        &arm_invalid_path,
        "// LSEC Part A negative CLI test fixture for [F-225-01]: &mutable of immutable parameter before de-arming.
type Step = range 0..10;
type ErrCode = range 1..9;
record Bus { last: Step }
linear record Slot { id: Step }
function abort_bus(bus: &mutable Bus, s: Slot) {
    let Slot { id } = s;
    bus.last = id;
}
function commit_slot(s: Slot) -> Result<success: Step, failure: ErrCode> {
    let Slot { id } = s;
    return Ok(id);
}
function bad(imm_bus: Bus) -> Result<success: Step, failure: ErrCode> {
    let s = Slot { id: 1 };
    on error abort_bus(&mutable imm_bus, s);
    let out = commit_slot(s) or return;
    return Ok(out);
}
",
    )
    .unwrap();
    let arm_invalid_str = arm_invalid_path.to_str().unwrap();
    let arm_bad_out = run(&["check", arm_invalid_str]);
    assert_eq!(arm_bad_out.status.code(), Some(1));
    assert!(arm_bad_out.stdout.is_empty());
    let arm_bad_stderr = String::from_utf8(arm_bad_out.stderr).unwrap();
    assert!(
        arm_bad_stderr.contains(
            "invalid on error compensation for s: cannot mutably borrow immutable value imm_bus"
        ),
        "{arm_bad_stderr}"
    );
    assert!(
        !arm_bad_stderr.contains('\x60') && !arm_bad_stderr.contains('*'),
        "{arm_bad_stderr}"
    );

    let _ = fs::remove_file(&valid_path);
    let _ = fs::remove_file(&invalid_path);
    let _ = fs::remove_file(&arm_invalid_path);
    let _ = fs::remove_dir(&dir);
}

// Verify Issues #233 and #234 end-to-end through the bowfin CLI binary:
// 1. 4,000-deep parentheses and 3,000-deep blocks fail closed cleanly with exit
//    code 1 and a structured zero-backtick diagnostic under check and verify.
// 2. Representative diagnostics across every frontend and verifier phase
//    (lexer, parser, resolve, types, ownership, outcomes, effects, and verify)
//    render zero Markdown backtick bytes (0x60) on stderr.
#[test]
fn issue_233_and_234_cli_deep_nesting_and_all_phase_diagnostics_contain_zero_backticks() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "bowfin-issues-233-234-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();

    let deep_parens_src = format!(
        "// Issue 233 deep parenthesis CLI fixture.
function deep() -> bool {{
    return {}true{};
}}
",
        "(".repeat(4_000),
        ")".repeat(4_000)
    );
    let deep_blocks_src = format!(
        "// Issue 233 deep statement-block CLI fixture.
function deep() {{
    {}let x = true;{}
}}
",
        "if true { ".repeat(3_000),
        " }".repeat(3_000)
    );

    let combined_block_spine_src = format!(
        "// Issue 233 combined block and binary expression spine CLI fixture.
type P = range 0..100;
function deep_combined(a: P) -> P {{
    {}return a{};{}
}}
",
        "if true { ".repeat(30),
        " + 0".repeat(40),
        " } else { return a; }".repeat(30)
    );

    for (name, src, expected_msg) in [
        (
            "deep_parens.bow",
            deep_parens_src.as_str(),
            "parser recursion depth exceeds maximum supported nesting limit (64)",
        ),
        (
            "deep_blocks.bow",
            deep_blocks_src.as_str(),
            "parser recursion depth exceeds maximum supported nesting limit (64)",
        ),
        (
            "combined_block_spine.bow",
            combined_block_spine_src.as_str(),
            "expression nesting depth exceeds maximum supported limit (64)",
        ),
    ] {
        let path = dir.join(name);
        fs::write(&path, src).unwrap();
        let path_str = path.to_str().unwrap();
        for subcommand in ["check", "verify"] {
            let out = run(&[subcommand, path_str]);
            assert_eq!(out.status.code(), Some(1), "{subcommand} {name}");
            assert!(out.stdout.is_empty(), "{subcommand} {name}");
            let stderr = String::from_utf8(out.stderr).unwrap();
            assert!(
                stderr.contains(expected_msg),
                "{subcommand} {name}: {stderr}"
            );
            assert!(
                !stderr.contains('\x60'),
                "{subcommand} {name} emitted backtick: {stderr}"
            );
        }
        let _ = fs::remove_file(&path);
    }

    let phase_cases: &[(&str, &str, &str, &str)] = &[
        (
            "lex_bad_char.bow",
            "check",
            "// Lexer invalid character fixture.
#
",
            "unexpected character '#'",
        ),
        (
            "parse_bad_op.bow",
            "check",
            "// Parser unsupported operator fixture.
type P = range 0..10;
function f(a: P, b: P) -> P { return a * b; }
",
            "only addition (+) and subtraction (-) are currently supported",
        ),
        (
            "resolve_unknown_type.bow",
            "check",
            "// Resolver unknown range type fixture.
record Bad { v: MissingRange }
",
            "unknown range type MissingRange",
        ),
        (
            "types_immutable_assign.bow",
            "check",
            "// Typechecker immutable local assignment fixture.
type P = range 0..10;
function f(a: P) -> P { let x = a; x = a; return x; }
",
            "cannot assign immutable local x",
        ),
        (
            "ownership_use_after_move.bow",
            "check",
            "// Ownership use-after-move fixture.
type P = range 0..10;
record Ticket { v: P }
function consume(t: Ticket) {}
function f(t: Ticket) { consume(t); consume(t); }
",
            "use of moved value t",
        ),
        (
            "outcomes_unresolved_result.bow",
            "check",
            "// Unresolved Result outcome fixture.
type P = range 0..10;
type E = range 1..5;
function produce(p: P) -> Result<success: P, failure: E> { return Ok(p); }
function f(p: P) { let pending = produce(p); }
",
            "unresolved Result outcome",
        ),
        (
            "effects_unadmitted.bow",
            "check",
            "// Unadmitted declared effect fixture.
function leaf() effects io {}
function caller() { leaf(); }
",
            "unadmitted effect io in caller: call to leaf",
        ),
        (
            "verify_immutable_harness.bow",
            "verify",
            "// Verifier immutable harness binding fixture.
type P = range 0..100;
record Battery { charge: P }
verified function drain(b: &mutable Battery, a: P)
    requires a <= b.charge
    ensures b.charge == old(b.charge) - a
{
    b.charge -= a;
}
let battery = Battery { charge: 80 };
drain(&mutable battery, 10);
",
            "declare battery with let mut or let mutable",
        ),
    ];

    for &(filename, subcommand, src, expected) in phase_cases {
        let path = dir.join(filename);
        fs::write(&path, src).unwrap();
        let path_str = path.to_str().unwrap();
        let out = run(&[subcommand, path_str]);
        assert_eq!(out.status.code(), Some(1), "{filename}");
        assert!(out.stdout.is_empty(), "{filename}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(
            stderr.contains(expected),
            "{filename}: expected '{expected}' in:
{stderr}"
        );
        assert!(
            !stderr.contains('\x60'),
            "{filename}: stderr contained Markdown backtick:
{stderr}"
        );
        let _ = fs::remove_file(&path);
    }

    let _ = fs::remove_dir(&dir);
}

// End-to-end CLI regression for Issue #282 ([F-273-6]): verify that bowfin verify
// points rendered diagnostics directly at the offending conjunct line and column
// across multi-line ensures, multi-line requires, and multi-line non-disjoint
// coupled-group requires contracts.
#[test]
fn f273_6_cli_verify_multiline_requires_and_ensures_point_at_offending_conjunct() {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("bowfin_f273_6_multiline_{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);

    let cases: &[(&str, &str, &str, &str, &str)] = &[
        (
            "multiline_ensures.bow",
            "// Conjunct 1 on line 6 is valid; conjunct 2 on line 7 is unsupported.
type Pct = range 0..100;
record Pair { a: Pct, b: Pct }
verified function bad_ensures(p: &mutable Pair, amount: Pct)
    requires amount <= p.a
    ensures p.a == old(p.a) - amount
         && p.b == old(p.a)
{
    p.a -= amount;
}
",
            ":7:13",
            "7 |          && p.b == old(p.a)",
            "6 |     ensures p.a == old(p.a) - amount",
        ),
        (
            "multiline_requires.bow",
            "// Conjunct 1 on line 5 is valid; conjunct 2 on line 6 is unsupported.
type Pct = range 0..100;
record Pair { a: Pct, b: Pct }
verified function bad_requires(p: &mutable Pair, amount: Pct)
    requires amount <= p.a
          && p.a == p.b
    ensures p.a == old(p.a) - amount
{
    p.a -= amount;
}
",
            ":6:14",
            "6 |           && p.a == p.b",
            "5 |     requires amount <= p.a",
        ),
        (
            "multiline_overlap_requires.bow",
            "// Coupled group {a, b} on line 5 is overlapped by {b, c} on line 7.
type Pct = range 0..100;
record Triple { a: Pct, b: Pct, c: Pct }
verified function bad_overlap(t: &mutable Triple, amount: Pct)
    requires 1 <= t.a + t.b
          && amount <= t.a
          && 1 <= t.b + t.c
    ensures t.a == old(t.a) - amount
{
    t.a -= amount;
}
",
            ":7:14",
            "7 |           && 1 <= t.b + t.c",
            "5 |     requires 1 <= t.a + t.b",
        ),
    ];

    for &(filename, src, expected_loc, expected_line, forbidden_line) in cases {
        let path = dir.join(filename);
        fs::write(&path, src).unwrap();
        let path_str = path.to_str().unwrap();
        let out = run(&["verify", path_str]);
        assert_eq!(out.status.code(), Some(1), "{filename}");
        assert!(out.stdout.is_empty(), "{filename}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(
            stderr.contains("well-typed expression is not yet supported by the prototype verifier"),
            "{filename}: {stderr}"
        );
        assert!(
            stderr.contains(&format!("{path_str}{expected_loc}")),
            "{filename}: expected {path_str}{expected_loc} in:\n{stderr}"
        );
        assert!(
            stderr.contains(expected_line),
            "{filename}: expected '{expected_line}' in:\n{stderr}"
        );
        assert!(
            !stderr.contains(forbidden_line),
            "{filename}: unexpected first-line snippet '{forbidden_line}' in:\n{stderr}"
        );
        assert!(
            !stderr.contains('\x60'),
            "{filename}: stderr contained Markdown backtick:\n{stderr}"
        );
        let _ = fs::remove_file(&path);
    }

    let _ = fs::remove_dir(&dir);
}

// End-to-end CLI regression suite for Slice 2 Issues #285, #286, #287, #288,
// and #289 verifying that bowfin check rejects all five cross-handler LIFO
// on error conflicts while admitting sequential LIFO re-borrows, omits false
// borrow-conflict provenance on unresolved Result outcomes, produces identical
// conditional Result diagnostics regardless of branch arm order, reports record
// destructuring moves without leaking _destructure, renders resolved Result
// payload types without arena indices, and emits zero Markdown backtick bytes.
#[test]
fn issue_285_286_287_288_289_cli_slice2_ownership_and_type_diagnostics() {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("bowfin-slice2-cli-diags-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);

    let on_error_header = "
type Val = range 0..100;
type ErrCode = range 1..10;
record Boxed { x: Val }
linear record Guard { id: Val }
function drop_guard(g: Guard) { let Guard { id: _id } = g; }
function drop_ref(v: &Boxed, g: Guard) { let Guard { id } = g; let _s = v.x + id; }
function drop_mut(v: &mutable Boxed, g: Guard) { let Guard { id } = g; v.x = id; }
function drop_move(b: Boxed, g: Guard) { let Guard { id } = g; let _s = b.x + id; }
function drop_watch(other: &Guard, g: Guard) { let Guard { id } = g; let _s = other.id + id; }
";

    let negative_cases: Vec<(&str, String, &[&str], &[&str])> = vec![
        (
            "issue285_case1_named_view_and_move.bow",
            format!(
                "{on_error_header}
function bad() {{
    let b = Boxed {{ x: 1 }};
    let view = &b;
    let g1 = Guard {{ id: 1 }};
    on error drop_ref(view, g1);
    let g2 = Guard {{ id: 2 }};
    on error drop_move(b, g2);
    drop_guard(g2);
    drop_guard(g1);
}}
"
            ),
            &["invalid on error compensation for g2"],
            &[],
        ),
        (
            "issue285_case2_inline_ref_and_move.bow",
            format!(
                "{on_error_header}
function bad() {{
    let b = Boxed {{ x: 1 }};
    let g1 = Guard {{ id: 1 }};
    on error drop_ref(&b, g1);
    let g2 = Guard {{ id: 2 }};
    on error drop_move(b, g2);
    drop_guard(g2);
    drop_guard(g1);
}}
"
            ),
            &["invalid on error compensation for g2: conflicts with active on error compensation for g1"],
            &[],
        ),
        (
            "issue285_case3_double_move_boxed.bow",
            format!(
                "{on_error_header}
function bad() {{
    let b = Boxed {{ x: 1 }};
    let g1 = Guard {{ id: 1 }};
    on error drop_move(b, g1);
    let g2 = Guard {{ id: 2 }};
    on error drop_move(b, g2);
    drop_guard(g2);
    drop_guard(g1);
}}
"
            ),
            &["invalid on error compensation for g2: conflicts with active on error compensation for g1"],
            &[],
        ),
        (
            "issue285_case4_double_move_mut_handle.bow",
            format!(
                "{on_error_header}
function bad() {{
    let mutable b = Boxed {{ x: 1 }};
    let r = &mutable b;
    let g1 = Guard {{ id: 1 }};
    on error drop_mut(r, g1);
    let g2 = Guard {{ id: 2 }};
    on error drop_mut(r, g2);
    drop_guard(g2);
    drop_guard(g1);
}}
"
            ),
            &["invalid on error compensation for g2: conflicts with active on error compensation for g1"],
            &[],
        ),
        (
            "issue285_case5_borrow_newer_guard.bow",
            format!(
                "{on_error_header}
function bad() {{
    let g1 = Guard {{ id: 1 }};
    let g2 = Guard {{ id: 2 }};
    on error drop_watch(&g2, g1);
    on error drop_guard(g2);
    drop_guard(g2);
    drop_guard(g1);
}}
"
            ),
            &["invalid on error compensation for g2: conflicts with active on error compensation for g1"],
            &[],
        ),
        (
            "issue286_unresolved_result_no_borrow_note.bow",
            "
type Val = range 0..10;
type ErrCode = range 1..5;
function mk_val(v: Val) -> Val { return v; }
function fallible() -> Result<success: Val, failure: ErrCode> { return Ok(mk_val(1)); }
function bad() { let r = fallible(); }
"
            .to_owned(),
            &[
                "unresolved Result outcome r at structured exit",
                "Result outcome r was introduced at line",
            ],
            &["conflicting borrow"],
        ),
        (
            "issue287_conditional_then_arm_order.bow",
            "
type Val = range 0..10;
type ErrCode = range 1..5;
function mk_val(v: Val) -> Val { return v; }
function fallible() -> Result<success: Val, failure: ErrCode> { return Ok(mk_val(1)); }
function sink(res: Result<success: Val, failure: ErrCode>) -> bool {
    match res { Ok(_v) => { return true; } Error(_e) => { return false; } }
}
function bad(f1: bool, f2: bool) {
    let r = fallible();
    if f1 { let _u = f2 && sink(r); } else {}
}
"
            .to_owned(),
            &[
                "conditionally unresolved Result outcome r at structured exit",
                "Result outcome r was introduced at line",
                "conditional handling diverged at line",
            ],
            &["conflicting borrow"],
        ),
        (
            "issue287_conditional_else_arm_order.bow",
            "
type Val = range 0..10;
type ErrCode = range 1..5;
function mk_val(v: Val) -> Val { return v; }
function fallible() -> Result<success: Val, failure: ErrCode> { return Ok(mk_val(1)); }
function sink(res: Result<success: Val, failure: ErrCode>) -> bool {
    match res { Ok(_v) => { return true; } Error(_e) => { return false; } }
}
function bad(f1: bool, f2: bool) {
    let r = fallible();
    if f1 {} else { let _u = f2 && sink(r); }
}
"
            .to_owned(),
            &[
                "conditionally unresolved Result outcome r at structured exit",
                "Result outcome r was introduced at line",
                "conditional handling diverged at line",
            ],
            &["conflicting borrow"],
        ),
        (
            "issue288_destructure_with_user_destructure_local.bow",
            "
type Val = range 0..10;
linear record Pair { a: Val, b: Val }
function bad(p: Pair, other: Pair) -> Val {
    let _destructure = other;
    let Pair { a: oa, b: ob } = _destructure;
    let Pair { a, b } = p;
    let Pair { a: a2, b: b2 } = p;
    return oa + ob + a + b + a2 + b2;
}
"
            .to_owned(),
            &[
                "p was previously moved by record destructuring of Pair",
                "a non-Copy value cannot be reused after record destructuring; use its unpacked field bindings",
            ],
            &["into local _destructure"],
        ),
        (
            "issue289_return_and_condition_display_type.bow",
            "
type Val = range 0..10;
type ErrCode = range 1..5;
function mk_val(v: Val) -> Val { return v; }
function fallible() -> Result<success: Val, failure: ErrCode> { return Ok(mk_val(1)); }
function bad() -> bool { return fallible(); }
"
            .to_owned(),
            &["expected Bool, found Result<success: range Val, failure: range ErrCode>"],
            &["Result type #", "Result #"],
        ),
        (
            "issue289_or_return_failure_mismatch.bow",
            "
type Val = range 0..10;
type InnerErr = range 1..5;
type OuterErr = range 10..20;
function mk_val(v: Val) -> Val { return v; }
function fallible() -> Result<success: Val, failure: InnerErr> { return Ok(mk_val(1)); }
function bad() -> Result<success: Val, failure: OuterErr> {
    let v = fallible() or return;
    return Ok(v);
}
"
            .to_owned(),
            &[
                "propagated Result<success: range Val, failure: range InnerErr> and enclosing return type Result<success: range Val, failure: range OuterErr> require exact failure identity: range InnerErr versus range OuterErr",
            ],
            &["Result type #", "Result #"],
        ),
    ];

    for (filename, src, must_contain, must_exclude) in &negative_cases {
        let path = dir.join(filename);
        fs::write(&path, src).unwrap();
        let out = run(&["check", path.to_str().unwrap()]);
        assert_eq!(out.status.code(), Some(1), "{filename}");
        assert!(out.stdout.is_empty(), "{filename}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(
            !stderr.contains('\x60'),
            "{filename}: unexpected Markdown backtick in stderr:
{stderr}"
        );
        for needle in *must_contain {
            assert!(
                stderr.contains(needle),
                "{filename}: expected '{needle}' in stderr:
{stderr}"
            );
        }
        for forbidden in *must_exclude {
            assert!(
                !stderr.contains(forbidden),
                "{filename}: forbidden '{forbidden}' appeared in stderr:
{stderr}"
            );
        }
        let _ = fs::remove_file(&path);
    }

    // Positive CLI control for Issue #285: sequential LIFO re-borrows pass check.
    let ok_path = dir.join("issue285_valid_sequential_reborrow.bow");
    fs::write(
        &ok_path,
        format!(
            "{on_error_header}
function ok_stack() {{
    let mutable b = Boxed {{ x: 2 }};
    let g1 = Guard {{ id: 1 }};
    on error drop_mut(&mutable b, g1);
    let g2 = Guard {{ id: 2 }};
    on error drop_mut(&mutable b, g2);
    drop_guard(g2);
    drop_guard(g1);
}}
"
        ),
    )
    .unwrap();
    let ok_out = run(&["check", ok_path.to_str().unwrap()]);
    assert!(
        ok_out.status.success(),
        "valid LIFO re-borrow failed: {}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    let _ = fs::remove_file(&ok_path);
    let _ = fs::remove_dir(&dir);
}

// End-to-end CLI regressions for Slice 3 frontend audit findings (#291, #292,
// #293, #294, #295, and #297):
// 1. Issue #291: parenthesized Result constructors ((Ok(x)), (Error(x)),
//    (Err(x)), nested parentheses, call arguments, match scrutinees, and
//    branches) pass bowfin check, bowfin verify (with verified companion), and
//    bowfin run across ordinary and sensor-demo profile modes.
// 2. Issue #292: bare '\r' (without '\n') fails closed both inside '//'
//    comments (blocking Trojan-source comment smuggling) and outside comments,
//    escaping '\r' visibly in diagnostic source rendering so raw 0x0D bytes
//    never overwrite terminal line gutters, while CRLF ('\r\n') passes cleanly.
// 3. Issue #293: UTF-8 BOM (U+FEFF), multi-byte UTF-8 scalars ('\u{2212}',
//    '\u{03b1}'), backticks (0x60), ANSI escapes (0x1B), and UTF-8 '//'
//    comments at EOF report full scalar codepoints, sanitize raw 0x60 and
//    control bytes out of stderr, and align diagnostic carets by character
//    columns rather than raw UTF-8 byte lengths.
// 4. Issue #294: unclosed '{' blocks at EOF report the missing '}' delimiter,
//    unary '-x' reports unsupported unary negation on general expressions, and
//    syntax errors emit human-readable token descriptions with zero leaked Rust
//    TokenKind Debug enum names.
// 5. Issue #295: non-linear record declarations with nested record, bool,
//    Result, or Sensor fields emit explicit nested-record or non-range
//    diagnostics rather than misdiagnosing them as unknown range identifiers.
// 6. Issue #297: multi-line ordinary and verified function signatures anchor
//    resolution and type diagnostics at the exact offending type/parameter line
//    and column rather than line 1 of the function header.
#[test]
fn issue_291_292_293_294_295_297_cli_slice3_frontend_audit_regressions() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("bowfin-slice3-cli-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();

    // --- Issue #291: positive CLI check, verify, and run on parenthesized Result constructors ---
    let ok_291_path = dir.join("issue291_parenthesized_results.bow");
    fs::write(
        &ok_291_path,
        "// Slice 3 Issue #291 CLI regression fixture.\n         type Pct = range 0..100;\n         function pct(v: Pct) -> Pct { return v; }\n         record Meter { level: Pct }\n         verified function add_level(m: &mutable Meter, delta: Pct)\n             requires m.level + delta <= 100\n             ensures m.level == old(m.level) + delta\n         {\n             m.level += delta;\n         }\n         function take_res(r: Result<success: Pct, failure: Pct>) -> Pct {\n             match (r) {\n                 Ok(v) => { return v; }\n                 Error(e) => { return e; }\n             }\n         }\n         function step(flag: bool, x: Pct) -> Result<success: Pct, failure: Pct> {\n             if flag {\n                 return ((Ok(x)));\n             } else {\n                 return (Err(pct(9)));\n             }\n         }\n         function wrap_ok(x: Pct) -> Result<success: Pct, failure: Pct> {\n             return (Ok(x));\n         }\n         function demo() -> Result<success: Pct, failure: Pct> {\n             let first = (wrap_ok(pct(30))) or return;\n             let second = take_res(((Error(pct(12)))));\n             let third = (step(true, take_res((Ok(first))))) or return;\n             match (wrap_ok(third + second)) {\n                 Ok(sum) => { return (Ok(sum)); }\n                 Err(code) => { return (Error(code)); }\n             }\n         }\n",
    )
    .unwrap();
    let check_291 = run(&["check", ok_291_path.to_str().unwrap()]);
    assert!(
        check_291.status.success(),
        "Issue #291 check failed: {}",
        String::from_utf8_lossy(&check_291.stderr)
    );
    let verify_291 = run(&["verify", ok_291_path.to_str().unwrap()]);
    assert!(
        verify_291.status.success(),
        "Issue #291 verify failed: {}",
        String::from_utf8_lossy(&verify_291.stderr)
    );
    let run_291 = run(&["run", ok_291_path.to_str().unwrap(), "--function", "demo"]);
    assert!(
        run_291.status.success(),
        "Issue #291 run failed: {}",
        String::from_utf8_lossy(&run_291.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run_291.stdout), "Ok(Pct(42))\n");
    let _ = fs::remove_file(&ok_291_path);

    // Issue #291 under --profile sensor-demo with linear Sensor payload.
    let sensor_291_path = dir.join("issue291_sensor_parenthesized.bow");
    fs::write(
        &sensor_291_path,
        "// Slice 3 Issue #291 sensor-demo parenthesized Result fixture.\n         function forward(s: Sensor) -> Result<success: Sensor, failure: SensorError> {\n             return ((Ok(s)));\n         }\n         function sample() -> Result<success: Reading, failure: SensorError> effects io {\n             let opened = sensor_open() or return;\n             let wrapped = forward(opened) or return;\n             let reading = sensor_read(&wrapped) or return;\n             let _done = sensor_finish(wrapped) or return;\n             return (Ok(reading));\n         }\n",
    )
    .unwrap();
    let run_sensor_291 = run(&[
        "run",
        sensor_291_path.to_str().unwrap(),
        "--function",
        "sample",
        "--profile",
        "sensor-demo",
        "--scenario",
        "sample",
        "--grants",
        "all",
    ]);
    assert!(
        run_sensor_291.status.success(),
        "Issue #291 sensor-demo run failed: {}",
        String::from_utf8_lossy(&run_sensor_291.stderr)
    );
    let _ = fs::remove_file(&sensor_291_path);

    // Issue #292 positive CRLF control: standard Windows '\r\n' line endings pass cleanly.
    let crlf_ok_path = dir.join("issue292_crlf_valid.bow");
    fs::write(
        &crlf_ok_path,
        b"// valid CRLF comment\r\ntype Pct = range 0..100;\r\nfunction valid_crlf(x: Pct) -> Pct {\r\n    return x;\r\n}\r\n",
    )
    .unwrap();
    let crlf_ok = run(&["check", crlf_ok_path.to_str().unwrap()]);
    assert!(
        crlf_ok.status.success(),
        "valid CRLF file failed check: {}",
        String::from_utf8_lossy(&crlf_ok.stderr)
    );
    let _ = fs::remove_file(&crlf_ok_path);

    // --- Negative CLI rejection matrix across #292, #293, #294, #295, and #297 ---
    // Named table-entry alias keeps the rejection fixture signature self-documenting.
    type NegativeCliCase<'a> = (&'a str, Vec<u8>, &'a [&'a str], &'a [&'a str]);
    let negative_cases: Vec<NegativeCliCase<'_>> = vec![
        // Issue #292: bare CR inside '//' comment must fail closed (never swallow code).
        (
            "issue292_comment_bare_cr.bow",
            b"// header comment\rfunction main() { let bad: bool = 123; }\n".to_vec(),
            &[
                "unexpected bare carriage return (U+000D) inside line comment; use LF or CRLF line endings",
                ":1:18",
                "\\rfunction main()",
            ],
            &["checked declarations"],
        ),
        // Issue #292: bare CR outside comments must fail closed and escape '\r' in source line.
        (
            "issue292_code_bare_cr.bow",
            b"// header\nfunction f() {\r    let x = 1;\n}\n".to_vec(),
            &[
                "unexpected bare carriage return (U+000D); use LF or CRLF line endings",
                ":2:15",
                "2 | function f() {\\r    let x = 1;",
            ],
            &[],
        ),
        // Issue #293: UTF-8 BOM (U+FEFF) diagnosed explicitly with zero Latin-1 'ï' mojibake.
        (
            "issue293_utf8_bom.bow",
            "\u{feff}// comment\nfunction main() {}\n".as_bytes().to_vec(),
            &[
                "unexpected UTF-8 byte order mark (U+FEFF); save the .bow file as UTF-8 without BOM",
                ":1:1",
            ],
            &["unexpected character '\u{00ef}'"],
        ),
        // Issue #293: multi-byte Unicode minus (U+2212) reports full scalar, not 0xE2 ('â').
        (
            "issue293_unicode_minus.bow",
            "// comment\ntype Pct = range 0..100;\nfunction f(x: Pct) -> Pct { return x \u{2212} 1; }\n"
                .as_bytes()
                .to_vec(),
            &["unexpected character '\u{2212}' (U+2212)", ":3:38"],
            &["unexpected character '\u{00e2}'"],
        ),
        // Issue #293: backtick (0x60) and raw ANSI ESC (0x1B) are sanitized out of stderr.
        (
            "issue293_backtick.bow",
            b"// comment\nfunction \x60main\x60() {}\n".to_vec(),
            &["unexpected character '\\x60' (U+0060)", "\\x60main\\x60"],
            &[],
        ),
        (
            "issue293_ansi_escape.bow",
            b"// comment\nfunction main() { \x1b[31m }\n".to_vec(),
            &["unexpected control character '\\u{1b}' (U+001B)", "\\u{1b}[31m"],
            &[],
        ),
        // Issue #293 & #294: UTF-8 comment at EOF tracks char column (column 24, not byte 27)
        // and reports unclosed '{' block rather than value-returning bare expression error.
        (
            "issue293_294_utf8_comment_eof.bow",
            "function f() { // caf\u{00e9}\u{2615}".as_bytes().to_vec(),
            &["unclosed '{'", ":1:24"],
            &["value-returning Bowfin functions", ":1:27"],
        ),
        // Issue #294: unclosed no-value function block at EOF.
        (
            "issue294_unclosed_void_fn.bow",
            b"// comment\nfunction init() {\n".to_vec(),
            &["unclosed '{' block; expected '}' before end of file"],
            &["value-returning Bowfin functions", "RBrace", "Eof"],
        ),
        // Issue #294: unary negation on identifier '-x' reports direct diagnostic with zero Ident(...).
        (
            "issue294_unary_minus_ident.bow",
            b"// comment\ntype Val = range -10..10;\nfunction neg(x: Val) -> Val { return -x; }\n".to_vec(),
            &["unary operator - is supported only on integer literals in this prototype; unary negation of general expressions is not yet supported"],
            &["Ident(", "expected integer"],
        ),
        // Issue #294: missing semicolon reports human-readable token names with zero Semicolon/RBrace enum leaks.
        (
            "issue294_missing_semicolon.bow",
            b"// comment\nfunction bad() { let x = true }\n".to_vec(),
            &["expected ';', found '}'"],
            &["Semicolon", "RBrace"],
        ),
        // Issue #295: non-linear nested record field reports nested record diagnostic, not unknown range type.
        (
            "issue295_nested_record.bow",
            b"// comment\ntype Pct = range 0..100;\nrecord Inner { x: Pct }\nrecord Outer { inner: Inner }\n".to_vec(),
            &["record Outer field inner cannot have nested record type Inner"],
            &["unknown range type"],
        ),
        // Issue #295: non-linear record with bool or Result field reports non-range type diagnostic.
        (
            "issue295_bool_field.bow",
            b"// comment\nrecord Outer { inner: bool }\n".to_vec(),
            &["record Outer field inner cannot have non-range type bool"],
            &["unknown range type", "Bool"],
        ),
        (
            "issue295_result_field.bow",
            b"// comment\ntype Pct = range 0..100;\nrecord Outer { inner: Result<success: Pct, failure: Pct> }\n".to_vec(),
            &["record Outer field inner cannot have non-range type Result"],
            &["unknown range type", "cannot be identifiers"],
        ),
        // Issue #297: multi-line ordinary function unknown return type anchors at line 6 column 8.
        (
            "issue297_multiline_ordinary_return.bow",
            b"// comment\ntype Pct = range 0..100;\nfunction compute(\n    a: Pct,\n    b: Pct\n) ->\n       UnknownReturn\n{\n    return a;\n}\n".to_vec(),
            &["unknown value type UnknownReturn", ":7:8", "7 |        UnknownReturn"],
            &[":3:1"],
        ),
        // Issue #297: multi-line verified function unknown parameter range type anchors at line 7 column 8.
        (
            "issue297_multiline_verified_param.bow",
            b"// comment\ntype Pct = range 0..100;\nrecord Bat { c: Pct }\nverified function chg(\n    b: &mutable Bat,\n    a:\n       UnknownRange\n)\nrequires a <= b.c\nensures b.c == old(b.c) - a\n{\n    b.c -= a;\n}\n".to_vec(),
            &["unknown range type UnknownRange", ":7:8", "7 |        UnknownRange"],
            &[":4:1"],
        ),
    ];

    for (filename, raw_bytes, must_contain, must_exclude) in &negative_cases {
        let path = dir.join(filename);
        fs::write(&path, raw_bytes).unwrap();
        let out = run(&["check", path.to_str().unwrap()]);
        assert_eq!(out.status.code(), Some(1), "{filename}");
        assert!(out.stdout.is_empty(), "{filename}");
        assert!(
            !out.stderr.contains(&0x60),
            "{filename}: raw 0x60 backtick byte leaked to stderr"
        );
        assert!(
            !out.stderr.contains(&0x1b),
            "{filename}: raw 0x1B ANSI escape byte leaked to stderr"
        );
        assert!(
            !out.stderr.contains(&b'\r'),
            "{filename}: raw 0x0D carriage-return byte leaked to stderr"
        );
        let stderr = String::from_utf8(out.stderr).unwrap();
        for needle in *must_contain {
            assert!(
                stderr.contains(needle),
                "{filename}: expected '{needle}' in stderr:\n{stderr}"
            );
        }
        for forbidden in *must_exclude {
            assert!(
                !stderr.contains(forbidden),
                "{filename}: forbidden '{forbidden}' appeared in stderr:\n{stderr}"
            );
        }
        let _ = fs::remove_file(&path);
    }

    // Issue #295 under --profile sensor-demo: Sensor field inside non-linear record
    // reports explicit non-range diagnostic via bowfin run.
    let sensor_field_path = dir.join("issue295_sensor_field.bow");
    fs::write(
        &sensor_field_path,
        "// comment\nrecord Bad { handle: Sensor }\nfunction demo() {}\n",
    )
    .unwrap();
    let sensor_field_out = run(&[
        "run",
        sensor_field_path.to_str().unwrap(),
        "--function",
        "demo",
        "--profile",
        "sensor-demo",
        "--scenario",
        "sample",
        "--grants",
        "all",
    ]);
    assert_eq!(sensor_field_out.status.code(), Some(1));
    assert!(!sensor_field_out.stderr.contains(&0x60));
    let sensor_field_stderr = String::from_utf8(sensor_field_out.stderr).unwrap();
    assert!(
        sensor_field_stderr.contains("record Bad field handle cannot have non-range type Sensor"),
        "{sensor_field_stderr}"
    );
    assert!(
        !sensor_field_stderr.contains("unknown range type"),
        "{sensor_field_stderr}"
    );
    let _ = fs::remove_file(&sensor_field_path);
    let _ = fs::remove_dir(&dir);
}
