use std::{fs, process::Command};
fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_bowfin"))
        .args(args)
        .output()
        .unwrap()
}
fn example() -> String {
    format!(
        "{}/../examples/ordinary_run.bow",
        env!("CARGO_MANIFEST_DIR")
    )
}
#[test]
fn run_record_loop_and_trap() {
    let p = example();
    for (entry, want) in [
        ("demo", "Pair { first: Percent(89), second: Percent(90) }\n"),
        ("loop_demo", "Percent(0)\n"),
    ] {
        let o = run(&["run", &p, "--function", entry]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(String::from_utf8(o.stdout).unwrap(), want);
    }
    let o = run(&["run", &p, "--function", "trap_demo"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8(o.stderr)
        .unwrap()
        .contains("computed -101"));
}
#[test]
fn cli_invalid_limits_and_entry_selection() {
    let p = example();
    for flags in [
        vec!["--max-steps", "0"],
        vec!["--max-steps", "18446744073709551616"],
        vec!["--max-call-depth", "257"],
        vec!["--max-steps", "1", "--max-steps", "2"],
    ] {
        let mut a = vec!["run", p.as_str(), "--function", "demo"];
        a.extend(flags);
        assert_eq!(run(&a).status.code(), Some(2));
    }
    assert_eq!(
        run(&["run", &p, "--function", "missing"]).status.code(),
        Some(1)
    );
    assert_eq!(run(&["run", &p]).status.code(), Some(2));
    assert_eq!(
        run(&["run", &p, "--function", "demo", "--max-steps", "1"])
            .status
            .code(),
        Some(1)
    );
}
// Verify that a missing .bow input path passes CLI extension validation and is
// classified as an exit-code-2 host source-input failure when opening fails.
#[test]
fn cli_detected_input_failure_is_host_failure() {
    let out = run(&[
        "run",
        "/a/nonexistent/bowfin-input.bow",
        "--function",
        "demo",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("detected host/tool failure: source input")
    );
}
#[test]
fn cli_bounded_input_and_output() {
    let p = example();
    for flags in [
        ["--max-source-bytes", "1"],
        ["--max-output-bytes", "4"],
        ["--max-tokens", "2"],
    ] {
        let o = run(&["run", &p, "--function", "demo", flags[0], flags[1]]);
        assert_eq!(o.status.code(), Some(1));
        assert!(o.stderr.len() < 256);
    }
}
#[test]
fn run_does_not_evaluate_failing_specialized_harness() {
    let p = std::env::temp_dir().join(format!("bowfin-execution-cli-{}.bow", std::process::id()));
    let s = format!(
        "{}\nfn demo()->Percent{{return 80;}}",
        include_str!("../../examples/battery_fail.bow")
    );
    fs::write(&p, s).unwrap();
    let path = p.to_str().unwrap();
    let o = run(&["run", path, "--function", "demo"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.stdout, b"Percent(80)\n");
    let o = run(&["verify", path]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8(o.stderr)
        .unwrap()
        .contains("90 <= 80 is false"));
    fs::remove_file(p).unwrap();
}

#[test]
fn owned_replacement_example_runs_without_claiming_contract_proof() {
    let path = format!(
        "{}/../examples/owned_replacement.bow",
        env!("CARGO_MANIFEST_DIR")
    );
    let output = run(&["run", &path, "--function", "demo"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"Reading { value: Percent(59) }\n");
    assert!(output.stderr.is_empty());
    for mode in ["check", "verify"] {
        let output = run(&[mode, &path]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("no verified function contracts"));
        assert!(text.contains("not executed or verified; constrained results are not proven"));
    }
}

#[test]
fn propagation_cli_examples_select_success_and_failure() {
    let path = format!(
        "{}/../examples/result_propagation.bow",
        env!("CARGO_MANIFEST_DIR")
    );
    for (entry, expected) in [
        ("demo", "Ok(Reading(42))\n"),
        ("failure_demo", "Error(ReadError(1))\n"),
    ] {
        let output = run(&["run", &path, "--function", entry]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    }
}
#[test]
fn propagation_cli_nominal_failure_mismatch_is_frontend_class_one() {
    let path = format!(
        "{}/../examples/result_propagation_mismatch.bow",
        env!("CARGO_MANIFEST_DIR")
    );
    let output = run(&["run", &path, "--function", "demo"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("or return failure payload type mismatch"));
    assert!(output.stdout.is_empty());
}

const N2A_COMMANDS: [(&str, &str); 1] = [(env!("CARGO_BIN_EXE_bowfin"), "bowfin")];

struct CliScratchDir(std::path::PathBuf);

impl CliScratchDir {
    fn new(tag: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("bowfin-n2a3-cli-{tag}-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).expect("create CLI scratch dir");
        Self(dir)
    }
}

impl Drop for CliScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_oversized_result_fixture(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    // Five symmetric Result nesting levels over a 128-byte Row16 record occupy
    // 4344 bytes (> 4096-byte BowfinAbiV2 ceiling) so calling wide() inside
    // demo() passes Contract::extract and triggers NativeBuildError::Rejected.
    let l1 = "Result<success: Row16, failure: Row16>";
    let l2 = format!("Result<success: {l1}, failure: {l1}>");
    let l3 = format!("Result<success: {l2}, failure: {l2}>");
    let l4 = format!("Result<success: {l3}, failure: {l3}>");
    let l5 = format!("Result<success: {l4}, failure: {l4}>");
    let src = format!(
        "// Stage N2B-2a CLI 4344-byte oversized Result admission fixture.\n         type Small = range 0..10;\n         record Row16 {{ f0: Small, f1: Small, f2: Small, f3: Small, f4: Small, f5: Small, f6: Small, f7: Small, f8: Small, f9: Small, f10: Small, f11: Small, f12: Small, f13: Small, f14: Small, f15: Small }}\n         fn mk() -> Row16 {{ return Row16 {{ f0: 1, f1: 1, f2: 1, f3: 1, f4: 1, f5: 1, f6: 1, f7: 1, f8: 1, f9: 1, f10: 1, f11: 1, f12: 1, f13: 1, f14: 1, f15: 1 }}; }}\n         fn drop_l1(x: {l1}) -> bool {{ match x {{ Ok(a) => {{ return a.f0 == 1; }} Error(b) => {{ return b.f0 == 1; }} }} }}\n         fn drop_l2(x: {l2}) -> bool {{ match x {{ Ok(a) => {{ return drop_l1(a); }} Error(b) => {{ return drop_l1(b); }} }} }}\n         fn drop_l3(x: {l3}) -> bool {{ match x {{ Ok(a) => {{ return drop_l2(a); }} Error(b) => {{ return drop_l2(b); }} }} }}\n         fn drop_l4(x: {l4}) -> bool {{ match x {{ Ok(a) => {{ return drop_l3(a); }} Error(b) => {{ return drop_l3(b); }} }} }}\n         fn wide() -> {l5} {{ return Ok(Ok(Ok(Ok(Ok(mk()))))); }}\n         fn demo() -> bool {{ if false {{ match wide() {{ Ok(a) => {{ return drop_l4(a); }} Error(b) => {{ return drop_l4(b); }} }} }} return true; }}\n"
    );
    let path = dir.join(name);
    fs::write(&path, src).expect("write oversized Result fixture");
    path
}

fn example_path(name: &str) -> String {
    format!("{}/../examples/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn stage_n2a_cli_build_emit_llvm_and_emit_c_offline() {
    let scratch = CliScratchDir::new("emit-offline");
    let ordinary = example_path("ordinary_run.bow");
    let missing_llc = scratch.0.join("no-such-llc-18");
    let missing_gcc = scratch.0.join("no-such-gcc");

    for (bin, cmd_name) in N2A_COMMANDS {
        let ll_inline = scratch.0.join(format!("{cmd_name}_inline.ll"));
        let ll_flag_o = scratch.0.join(format!("{cmd_name}_flag_o.ll"));
        let c_inline = scratch.0.join(format!("{cmd_name}_inline.c"));
        let c_flag_o = scratch.0.join(format!("{cmd_name}_flag_o.c"));

        // 1. Offline `--emit-llvm <path>` with broken BOWFIN_LLC / BOWFIN_GCC env vars.
        let out_ll_1 = Command::new(bin)
            .env("BOWFIN_LLC", &missing_llc)
            .env("BOWFIN_GCC", &missing_gcc)
            .args([
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--emit-llvm",
                ll_inline.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            out_ll_1.status.success(),
            "{cmd_name} --emit-llvm failed: {}",
            String::from_utf8_lossy(&out_ll_1.stderr)
        );
        assert!(out_ll_1.stdout.is_empty());
        assert!(out_ll_1.stderr.is_empty());

        // 2. Offline `--backend llvm --emit-llvm -o <path>`.
        let out_ll_2 = Command::new(bin)
            .env("BOWFIN_LLC", &missing_llc)
            .env("BOWFIN_GCC", &missing_gcc)
            .args([
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--backend",
                "llvm",
                "--emit-llvm",
                "-o",
                ll_flag_o.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(out_ll_2.status.success());
        let ir_1 = fs::read_to_string(&ll_inline).unwrap();
        let ir_2 = fs::read_to_string(&ll_flag_o).unwrap();
        assert_eq!(ir_1, ir_2);
        let host_target = bowfin_compiler::execution::NativeTarget::host()
            .expect("supported Stage N2B-2 host target");
        assert!(ir_1.contains(&format!("target triple = \"{}\"", host_target.triple())));
        assert_eq!(
            ir_1.contains(".note.GNU-stack"),
            host_target.object_format() == bowfin_compiler::execution::ObjectFormat::Elf
        );

        // 3. Offline `--emit-c <path>` and `--backend c --emit-c -o <path>`.
        let out_c_1 = Command::new(bin)
            .env("BOWFIN_LLC", &missing_llc)
            .env("BOWFIN_GCC", &missing_gcc)
            .args([
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--emit-c",
                c_inline.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            out_c_1.status.success(),
            "{cmd_name} --emit-c failed: {}",
            String::from_utf8_lossy(&out_c_1.stderr)
        );
        assert!(out_c_1.stdout.is_empty());
        assert!(out_c_1.stderr.is_empty());

        let out_c_2 = Command::new(bin)
            .env("BOWFIN_LLC", &missing_llc)
            .env("BOWFIN_GCC", &missing_gcc)
            .args([
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--backend",
                "c",
                "--emit-c",
                "-o",
                c_flag_o.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(out_c_2.status.success());
        let c_1 = fs::read_to_string(&c_inline).unwrap();
        let c_2 = fs::read_to_string(&c_flag_o).unwrap();
        assert_eq!(c_1, c_2);
        assert!(
            !c_1.contains('`'),
            "CLI --emit-c output must contain zero backticks"
        );
        for sec in [
            "Section 1: Runtime Include & 128-Bit Integer Typedefs",
            "Section 2: Nominal Record Struct Definitions",
            "Section 3: Function ABI Structs & BowfinAbiV2 Prototypes",
            "Section 4: Function Definitions",
            "Section 5: Root Invocation Thunk & Static Rodata Metadata Tables",
        ] {
            assert!(c_1.contains(sec), "missing C17 section `{sec}`");
        }
    }

    // 4. Default derived `<stem>.ll` and `<stem>.c` when `-o` is omitted.
    let cwd_dir = scratch.0.join("default_cwd");
    fs::create_dir_all(&cwd_dir).unwrap();
    for (flag, ext) in [("--emit-llvm", "ll"), ("--emit-c", "c")] {
        let out = Command::new(N2A_COMMANDS[0].0)
            .current_dir(&cwd_dir)
            .args([
                "build",
                &ordinary,
                "--function",
                "loop_demo",
                "--experimental-native",
                flag,
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        assert!(cwd_dir.join(format!("ordinary_run.{ext}")).is_file());
    }
}

#[test]
fn stage_n2a_cli_build_quarantine_usage_and_fail_closed_n2b_rejections() {
    let scratch = CliScratchDir::new("quarantine-and-n2b");
    let ordinary = example_path("ordinary_run.bow");

    for (bin, cmd_name) in N2A_COMMANDS {
        // Invoking build with no arguments prints the canonical build usage line and exits with code 2.
        let bare_build = Command::new(bin).arg("build").output().unwrap();
        assert_eq!(bare_build.status.code(), Some(2));
        let bare_err = String::from_utf8_lossy(&bare_build.stderr);
        assert!(bare_err.starts_with(&format!("usage: {cmd_name} build <file.bow>")));
        assert!(!bare_err.contains("compatibility command"));

        // Missing --experimental-native fails closed with exit code 2 and reports Stage N2B-2.
        let no_exp = Command::new(bin)
            .args([
                "build",
                &ordinary,
                "--function",
                "demo",
                "--backend",
                "llvm",
            ])
            .output()
            .unwrap();
        assert_eq!(no_exp.status.code(), Some(2));
        let no_exp_err = String::from_utf8_lossy(&no_exp.stderr);
        assert!(
            no_exp_err.contains(
                "native compilation is experimental in Stage N2B-2; pass --experimental-native"
            ),
            "{no_exp_err}"
        );
        assert!(!no_exp_err.contains("Stage N2B-2a"), "{no_exp_err}");

        // Conflicting or malformed option combinations exit 2.
        for bad_args in [
            vec![
                "build",
                &ordinary,
                "--experimental-native",
                "--backend",
                "llvm",
            ],
            vec![
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
            ],
            vec![
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--backend",
                "clang",
            ],
            vec![
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--backend",
                "c",
                "--emit-llvm",
            ],
            vec![
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--backend",
                "llvm",
                "--emit-c",
            ],
            vec![
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--emit-llvm",
                "--emit-c",
            ],
            vec![
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--emit-c",
                "-o",
                &ordinary,
            ],
        ] {
            let res = Command::new(bin).args(&bad_args).output().unwrap();
            assert_eq!(
                res.status.code(),
                Some(2),
                "expected exit 2 for {bad_args:?}, got {:?}",
                res.status.code()
            );
        }

        // `--deny commentless-source` blocks output creation with exit code 1.
        let commentless = scratch.0.join(format!("{cmd_name}_nocomment.bow"));
        let denied_out = scratch.0.join(format!("{cmd_name}_denied.c"));
        fs::write(&commentless, "fn demo() -> bool { return true; }\n").unwrap();
        let deny_res = Command::new(bin)
            .args([
                "build",
                commentless.to_str().unwrap(),
                "--function",
                "demo",
                "--experimental-native",
                "--emit-c",
                "-o",
                denied_out.to_str().unwrap(),
                "--deny",
                "commentless-source",
            ])
            .output()
            .unwrap();
        assert_eq!(deny_res.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&deny_res.stderr).starts_with("error[commentless-source]"));
        assert!(!denied_out.exists());

        // Constructs outside the Stage N2B-2 native ABI contract (such as
        // 4216-byte nested Results exceeding the 4096-byte BowfinAbiV2 ceiling)
        // fail closed with exit code 1 and guidance to bowfin run, while
        // profile-dependent programs missing --profile sensor-demo or denied
        // required grants also fail closed with exit code 1.
        let oversized_bow = write_oversized_result_fixture(&scratch.0, "oversized_result.bow");
        let oversized_str = oversized_bow.to_str().unwrap();
        let never_out = scratch.0.join(format!("{cmd_name}_oversized.ll"));
        let res = Command::new(bin)
            .args([
                "build",
                oversized_str,
                "--function",
                "demo",
                "--experimental-native",
                "--emit-llvm",
                "-o",
                never_out.to_str().unwrap(),
                "--max-tokens",
                "2048",
                "--max-frontend-work",
                "10000000000000000",
                "--max-admission-storage",
                "1073741824",
                "--max-diagnostic-storage",
                "4194304",
            ])
            .output()
            .unwrap();
        assert_eq!(res.status.code(), Some(1));
        assert!(res.stdout.is_empty());
        assert!(!never_out.exists());
        let err_text = String::from_utf8_lossy(&res.stderr);
        assert!(
            err_text.contains("Stage N2B-2 native admission rejected"),
            "missing Stage N2B-2 rejection header: {err_text}"
        );
        assert!(
            err_text.contains("help: Stage N2B-2 (--experimental-native) compiles ordinary functions within the 4096-byte BowfinAbiV2 value ceiling"),
            "missing Stage N2B-2 ABI ceiling help guidance: {err_text}"
        );
        assert!(!err_text.contains("Stage N2B-2a"), "{err_text}");
        assert!(
            err_text.contains("Result value layout exceeds 4096-byte native ABI ceiling"),
            "missing oversized Result reason: {err_text}"
        );
        assert!(
            err_text.contains(&format!("{cmd_name} run {oversized_str} --function demo")),
            "missing `{cmd_name} run` guidance: {err_text}"
        );

        let trusted_sensor_path = example_path("trusted_sensor.bow");
        for denied_flags in [
            &[][..],
            &["--profile", "sensor-demo", "--grants", "open-release"][..],
        ] {
            let denied_ll = scratch.0.join(format!("{cmd_name}_trusted_denied.ll"));
            let mut denied_cmd = Command::new(bin);
            denied_cmd.args([
                "build",
                &trusted_sensor_path,
                "--function",
                "sample",
                "--experimental-native",
                "--emit-llvm",
                "-o",
                denied_ll.to_str().unwrap(),
            ]);
            denied_cmd.args(denied_flags);
            let denied_out_res = denied_cmd.output().unwrap();
            assert_eq!(denied_out_res.status.code(), Some(1));
            assert!(denied_out_res.stdout.is_empty());
            assert!(!denied_ll.exists());
        }
    }
}

#[test]
fn stage_n2a_cli_build_honors_max_output_bytes_on_rejections_and_tool_failures() {
    let scratch = CliScratchDir::new("max-output-bytes");
    let oversized_path = write_oversized_result_fixture(&scratch.0, "bounded_oversized.bow");
    let explicit_effects = oversized_path.to_str().unwrap().to_owned();
    let ordinary = example_path("ordinary_run.bow");
    let missing_llc = scratch
        .0
        .join("intentionally-missing-llc-18-binary-with-a-very-long-path-name-exceeding-64-bytes");

    for (bin, cmd_name) in N2A_COMMANDS {
        // 1. N2A3-M02: Stage N2A rejection with `--max-output-bytes 64` stays strictly <= 64 bytes.
        let never_ll = scratch.0.join(format!("{cmd_name}_bounded_reject.ll"));
        let rej_64 = Command::new(bin)
            .args([
                "build",
                &explicit_effects,
                "--function",
                "demo",
                "--experimental-native",
                "--emit-llvm",
                "-o",
                never_ll.to_str().unwrap(),
                "--max-tokens",
                "2048",
                "--max-frontend-work",
                "10000000000000000",
                "--max-admission-storage",
                "1073741824",
                "--max-diagnostic-storage",
                "4194304",
                "--max-output-bytes",
                "64",
            ])
            .output()
            .unwrap();
        assert_eq!(rej_64.status.code(), Some(1));
        assert!(rej_64.stdout.is_empty());
        assert!(!never_ll.exists());
        assert!(
            !rej_64.stderr.is_empty() && rej_64.stderr.len() <= 64,
            "{cmd_name} rejection stderr exceeded 64 bytes ({} bytes): {:?}",
            rej_64.stderr.len(),
            String::from_utf8_lossy(&rej_64.stderr)
        );
        assert!(
            String::from_utf8_lossy(&rej_64.stderr).starts_with("error: diagnostic truncated at "),
            "unexpected bounded rejection diagnostic: {:?}",
            String::from_utf8_lossy(&rej_64.stderr)
        );

        // 2. Host/toolchain failure with `--max-output-bytes 64` also stays strictly <= 64 bytes
        //    while preserving exit code 2.
        if let Some(host_target) = bowfin_compiler::execution::NativeTarget::host() {
            let never_exe = scratch.0.join(format!(
                "{cmd_name}_bounded_tool{}",
                host_target.executable_suffix()
            ));
            let tool_64 = Command::new(bin)
                .args([
                    "build",
                    &ordinary,
                    "--function",
                    "demo",
                    "--experimental-native",
                    "--backend",
                    "llvm",
                    "--llc",
                    missing_llc.to_str().unwrap(),
                    "--gcc",
                    missing_llc.to_str().unwrap(),
                    "-o",
                    never_exe.to_str().unwrap(),
                    "--max-output-bytes",
                    "64",
                ])
                .output()
                .unwrap();
            assert_eq!(tool_64.status.code(), Some(2));
            assert!(tool_64.stdout.is_empty());
            assert!(!never_exe.exists());
            assert!(
                !tool_64.stderr.is_empty() && tool_64.stderr.len() <= 64,
                "{cmd_name} toolchain stderr exceeded 64 bytes ({} bytes): {:?}",
                tool_64.stderr.len(),
                String::from_utf8_lossy(&tool_64.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&tool_64.stderr),
                "error: diagnostic truncated at 1:1\n"
            );
        }

        // 3. Tiny emergency allowance (`--max-output-bytes 16`) matches `run_reporting.rs`
        //    emergency truncation strings and exit codes.
        let rej_16 = Command::new(bin)
            .args([
                "build",
                &explicit_effects,
                "--function",
                "demo",
                "--experimental-native",
                "--emit-llvm",
                "-o",
                never_ll.to_str().unwrap(),
                "--max-tokens",
                "2048",
                "--max-frontend-work",
                "10000000000000000",
                "--max-admission-storage",
                "1073741824",
                "--max-diagnostic-storage",
                "4194304",
                "--max-output-bytes",
                "16",
            ])
            .output()
            .unwrap();
        assert_eq!(rej_16.status.code(), Some(1));
        assert_eq!(
            String::from_utf8_lossy(&rej_16.stderr),
            "error: diagnostic rendering allowance exhausted [truncated]\n"
        );
    }
}

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc (or BOWFIN_GCC); run with --ignored"]
fn stage_n2a_cli_build_native_executables_llvm_and_c_parity() {
    let scratch = CliScratchDir::new("native-exe-smoke");
    let ordinary = example_path("ordinary_run.bow");

    // Also include a NoValue root source file to exercise void return native CLI binaries.
    let void_bow = scratch.0.join("void_smoke.bow");
    fs::write(
        &void_bow,
        "// Stage N2A CLI NoValue smoke test.\ntype Small = range 0..10;\nfn mk(v: Small) -> Small { return v; }\nfn touch(x: &mut Small) { *x = *x - 1; }\nfn void_root() { let mut v = mk(5); touch(&mut v); }\n",
    )
    .unwrap();

    let owned_rep = example_path("owned_replacement.bow");
    let res_handling = example_path("result_handling.bow");
    let res_prop = example_path("result_propagation.bow");

    let cases: &[(&str, &str, i32, &str, &str)] = &[
        (
            &ordinary,
            "demo",
            0,
            "Pair { first: Percent(89), second: Percent(90) }\n",
            "",
        ),
        (&ordinary, "loop_demo", 0, "Percent(0)\n", ""),
        (&ordinary, "trap_demo", 1, "", "computed -101"),
        (void_bow.to_str().unwrap(), "void_root", 0, "NoValue\n", ""),
        (
            &owned_rep,
            "demo",
            0,
            "Reading { value: Percent(59) }\n",
            "",
        ),
        (&res_handling, "demo", 0, "Error(ErrorCode(1))\n", ""),
        (&res_handling, "success_demo", 0, "Reading(42)\n", ""),
        (&res_prop, "demo", 0, "Ok(Reading(42))\n", ""),
        (&res_prop, "failure_demo", 0, "Error(ReadError(1))\n", ""),
    ];

    for (idx, &(src_path, entry_fn, expected_code, expected_out, expected_err_sub)) in
        cases.iter().enumerate()
    {
        // Reference `bowfin run` baseline.
        let interp = Command::new(N2A_COMMANDS[0].0)
            .args(["run", src_path, "--function", entry_fn])
            .output()
            .unwrap();
        assert_eq!(interp.status.code(), Some(expected_code));
        assert_eq!(String::from_utf8_lossy(&interp.stdout), expected_out);
        if expected_code == 0 {
            assert!(interp.stderr.is_empty());
        } else {
            assert!(String::from_utf8_lossy(&interp.stderr).contains(expected_err_sub));
        }

        let host_target = bowfin_compiler::execution::NativeTarget::host()
            .expect("supported Stage N2B-2 host target");
        let exe_suffix = host_target.executable_suffix();

        for &(cli_bin, cmd_name) in &N2A_COMMANDS {
            for backend in ["llvm", "c"] {
                let exe_path = scratch.0.join(format!(
                    "bin_{idx}_{cmd_name}_{entry_fn}_{backend}{exe_suffix}"
                ));
                let build_out = Command::new(cli_bin)
                    .args([
                        "build",
                        src_path,
                        "--function",
                        entry_fn,
                        "--experimental-native",
                        "--backend",
                        backend,
                        "-o",
                        exe_path.to_str().unwrap(),
                    ])
                    .output()
                    .unwrap();
                assert!(
                    build_out.status.success(),
                    "{cmd_name} build ({backend}) failed on {entry_fn}:\n{}",
                    String::from_utf8_lossy(&build_out.stderr)
                );
                assert!(build_out.stdout.is_empty());
                assert!(build_out.stderr.is_empty());
                assert!(exe_path.is_file());

                match host_target.object_format() {
                    bowfin_compiler::execution::ObjectFormat::Elf => {
                        // Audit ELF file header (ET_DYN PIE via -pie), program headers
                        // (GNU_STACK non-executable + GNU_RELRO), and dynamic BIND_NOW.
                        let ehdr = Command::new("readelf")
                            .args(["-h", exe_path.to_str().unwrap()])
                            .output()
                            .expect("invoke readelf -h on linked native binary");
                        assert!(ehdr.status.success());
                        let ehdr_text = String::from_utf8_lossy(&ehdr.stdout);
                        let type_line = ehdr_text
                            .lines()
                            .map(str::trim)
                            .find(|l| l.starts_with("Type:"))
                            .unwrap_or_else(|| {
                                panic!("missing ELF Type header in {exe_path:?}:\n{ehdr_text}")
                            });
                        assert!(
                            type_line.contains("DYN"),
                            "expected ET_DYN PIE executable in {exe_path:?}, got {type_line}"
                        );
                        let phdrs = Command::new("readelf")
                            .args(["-lW", exe_path.to_str().unwrap()])
                            .output()
                            .expect("invoke readelf -lW on linked native binary");
                        assert!(phdrs.status.success());
                        let phdr_text = String::from_utf8_lossy(&phdrs.stdout);
                        assert!(
                            phdr_text.contains("GNU_RELRO"),
                            "missing GNU_RELRO segment in {exe_path:?}:\n{phdr_text}"
                        );
                        let stack_seg = phdr_text
                            .lines()
                            .find(|l| l.contains("GNU_STACK"))
                            .unwrap_or_else(|| panic!("missing GNU_STACK segment:\n{phdr_text}"));
                        assert!(
                            !stack_seg.contains("RWE") && !stack_seg.contains(" E "),
                            "executable stack detected in {exe_path:?}: {stack_seg}"
                        );

                        let dyn_sec = Command::new("readelf")
                            .args(["-dW", exe_path.to_str().unwrap()])
                            .output()
                            .expect("invoke readelf -dW on linked native binary");
                        assert!(dyn_sec.status.success());
                        let dyn_text = String::from_utf8_lossy(&dyn_sec.stdout);
                        assert!(
                            dyn_text.contains("BIND_NOW") || dyn_text.contains("NOW"),
                            "missing BIND_NOW (-z now) in {exe_path:?}:\n{dyn_text}"
                        );
                    }
                    bowfin_compiler::execution::ObjectFormat::PeCoff => {
                        let pe_bytes = fs::read(&exe_path).expect("read linked PE32+ executable");
                        let dlls = bowfin_compiler::execution::audit_pe_coff_executable_bytes(
                            &pe_bytes,
                            &exe_path.display().to_string(),
                        )
                        .unwrap_or_else(|e| panic!("{e}"));
                        assert!(!dlls.is_empty());
                    }
                }

                // Run the compiled native binary directly and verify exact stream & exit-code parity with `bowfin run`!
                let native_out = Command::new(&exe_path).output().unwrap();
                assert_eq!(native_out.status.code(), interp.status.code());
                assert_eq!(native_out.stdout, interp.stdout);
                assert_eq!(native_out.stderr, interp.stderr);

                // Verify fuel-exhaustion parity at `--steps 1` vs `bowfin run --max-steps 1`.
                let interp_step1 = Command::new(cli_bin)
                    .args(["run", src_path, "--function", entry_fn, "--max-steps", "1"])
                    .output()
                    .unwrap();
                let native_step1 = Command::new(&exe_path)
                    .args(["--steps", "1"])
                    .output()
                    .unwrap();
                assert_eq!(native_step1.status.code(), Some(1));
                assert_eq!(native_step1.status.code(), interp_step1.status.code());
                assert_eq!(native_step1.stdout, interp_step1.stdout);
                assert_eq!(native_step1.stderr, interp_step1.stderr);
            }
        }
    }

    // Also verify standalone native executables for Stage N2B-2a explicit_effects,
    // trusted_sensor, sensor_finish, and sentinel.bow with baked profile selections.
    let explicit_eff = example_path("explicit_effects.bow");
    let trusted_sen = example_path("trusted_sensor.bow");
    let sen_finish = example_path("sensor_finish.bow");
    let sentinel = example_path("sentinel.bow");

    let profile_cases: &[(&str, &str, &[&str], &str)] = &[
        (&explicit_eff, "demo", &[], "Bool(true)\n"),
        (
            &trusted_sen,
            "sample",
            &["--profile", "sensor-demo", "--scenario", "sample"],
            "Ok(Reading(42))\n",
        ),
        (
            &trusted_sen,
            "sample",
            &["--profile", "sensor-demo", "--scenario", "no-sample"],
            "Error(SensorError(2))\n",
        ),
        (
            &sen_finish,
            "sample",
            &["--profile", "sensor-demo", "--scenario", "sample"],
            "Ok(Sample { reading: Reading(42), finished: FinishReceipt(1) })\n",
        ),
        (
            &sentinel,
            "monitor",
            &[
                "--profile",
                "sensor-demo",
                "--scenario",
                "warning",
                "--sensor-limit",
                "1",
                "--max-tokens",
                "2048",
                "--max-frontend-work",
                "10000000000000000",
                "--max-admission-storage",
                "1073741824",
                "--max-diagnostic-storage",
                "4194304",
            ],
            "Ok(Report { observations: Count(2), warnings: Count(1), critical: Count(0), peak: Reading(60), disposition: Disposition(1), completed: Count(2) })\n",
        ),
    ];

    for (p_idx, &(src_path, entry_fn, extra_args, expected_out)) in profile_cases.iter().enumerate()
    {
        let mut interp_cmd = Command::new(N2A_COMMANDS[0].0);
        interp_cmd.args(["run", src_path, "--function", entry_fn]);
        interp_cmd.args(extra_args);
        let interp = interp_cmd.output().unwrap();
        assert_eq!(interp.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&interp.stdout), expected_out);
        assert!(interp.stderr.is_empty());

        let host_target = bowfin_compiler::execution::NativeTarget::host()
            .expect("supported Stage N2B-2 host target");
        let exe_suffix = host_target.executable_suffix();

        for &(cli_bin, cmd_name) in &N2A_COMMANDS {
            for backend in ["llvm", "c"] {
                let exe_path = scratch.0.join(format!(
                    "n2b2a_bin_{p_idx}_{cmd_name}_{entry_fn}_{backend}{exe_suffix}"
                ));
                let mut build_cmd = Command::new(cli_bin);
                build_cmd.args([
                    "build",
                    src_path,
                    "--function",
                    entry_fn,
                    "--experimental-native",
                    "--backend",
                    backend,
                    "-o",
                    exe_path.to_str().unwrap(),
                ]);
                build_cmd.args(extra_args);
                let build_out = build_cmd.output().unwrap();
                assert!(
                    build_out.status.success(),
                    "{cmd_name} build ({backend}) failed on Stage N2B-2a {entry_fn}:\n{}",
                    String::from_utf8_lossy(&build_out.stderr)
                );

                if host_target.object_format() == bowfin_compiler::execution::ObjectFormat::PeCoff {
                    let pe_bytes = fs::read(&exe_path).expect("read linked Stage N2B-2a PE32+ exe");
                    let _ = bowfin_compiler::execution::audit_pe_coff_executable_bytes(
                        &pe_bytes,
                        &exe_path.display().to_string(),
                    )
                    .unwrap_or_else(|e| panic!("{e}"));
                }

                let native_out = Command::new(&exe_path).output().unwrap();
                assert_eq!(native_out.status.code(), Some(0));
                assert_eq!(native_out.stdout, interp.stdout);
                assert_eq!(native_out.stderr, interp.stderr);
            }
        }
    }

    // Verify default output filename derivation when -o is omitted produces <stem>.exe
    // on Windows PE-COFF hosts and <stem> on Linux ELF hosts.
    let host_target = bowfin_compiler::execution::NativeTarget::host()
        .expect("supported Stage N2B-2 host target");
    let default_stem_bow = scratch.0.join("default_out_probe.bow");
    fs::write(
        &default_stem_bow,
        "// BED-037 default output derivation probe\ntype Small = range 0..10;\nfn demo() -> Small { return 7; }\n",
    )
    .unwrap();
    let expected_default_exe = scratch.0.join(format!(
        "default_out_probe{}",
        host_target.executable_suffix()
    ));
    let default_build = Command::new(N2A_COMMANDS[0].0)
        .current_dir(&scratch.0)
        .args([
            "build",
            default_stem_bow.to_str().unwrap(),
            "--function",
            "demo",
            "--experimental-native",
            "--backend",
            "c",
        ])
        .output()
        .unwrap();
    assert!(
        default_build.status.success(),
        "default -o omitted build failed: {}",
        String::from_utf8_lossy(&default_build.stderr)
    );
    assert!(expected_default_exe.is_file());
    let default_run = Command::new(&expected_default_exe).output().unwrap();
    assert_eq!(default_run.status.code(), Some(0));
    assert_eq!(
        default_run.stdout,
        b"Small(7)
"
    );

    // [F-268-01] Out-of-directory bowfin build --manifest hello/bowfin.toml
    // (where project directory name matches [project].name and -o is omitted)
    // must materialize <ws>/hello/hello (or hello.exe on Windows) without
    // falsely colliding against directory <ws>/hello in caller CWD.
    let manifest_ws = scratch.0.join("f268_manifest_ws");
    let hello_proj = manifest_ws.join("hello");
    fs::create_dir_all(hello_proj.join("src")).unwrap();
    fs::create_dir_all(manifest_ws.join("hello.exe")).unwrap();
    fs::write(
        hello_proj.join("bowfin.toml"),
        "[project]\nname = \"hello\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n",
    )
    .unwrap();
    fs::write(
        hello_proj.join("src").join("main.bow"),
        "// [F-268-01] hosted out-of-directory project build fixture\ntype Small = range 0..10;\nfn main() -> Small { return 1; }\n",
    )
    .unwrap();
    for backend in ["c", "llvm"] {
        let expected_proj_exe =
            hello_proj.join(format!("hello{}", host_target.executable_suffix()));
        let _ = fs::remove_file(&expected_proj_exe);
        let proj_build = Command::new(N2A_COMMANDS[0].0)
            .current_dir(&manifest_ws)
            .args([
                "build",
                "--manifest",
                "hello/bowfin.toml",
                "--experimental-native",
                "--backend",
                backend,
            ])
            .output()
            .unwrap();
        assert!(
            proj_build.status.success(),
            "out-of-dir manifest build ({backend}) failed: {}",
            String::from_utf8_lossy(&proj_build.stderr)
        );
        assert!(expected_proj_exe.is_file());
        let proj_run = Command::new(&expected_proj_exe).output().unwrap();
        assert_eq!(proj_run.status.code(), Some(0));
        assert_eq!(proj_run.stdout, b"Small(1)\n");
    }
}

// Verify tool-free offline Direct LLVM IR and 5-section Restricted C17 emission
// across all three newly promoted Stage N2B-1 examples (owned_replacement.bow,
// result_handling.bow, and result_propagation.bow).
#[test]
fn stage_n2b1_cli_build_emit_llvm_and_emit_c_for_results_and_owned_replacement() {
    let scratch = CliScratchDir::new("n2b1-offline-emit");
    let missing_llc = scratch.0.join("missing-llc-18");
    let missing_gcc = scratch.0.join("missing-gcc");

    let targets: &[(&str, &[&str], bool)] = &[
        ("owned_replacement.bow", &["demo"], false),
        ("result_handling.bow", &["demo", "success_demo"], true),
        ("result_propagation.bow", &["demo", "failure_demo"], true),
    ];

    for (bin, cmd_name) in N2A_COMMANDS {
        for &(file_name, roots, expects_result_struct) in targets {
            let src_path = example_path(file_name);
            let stem = file_name.trim_end_matches(".bow");
            for &root_fn in roots {
                let ll_out = scratch.0.join(format!("{cmd_name}_{stem}_{root_fn}.ll"));
                let c_out = scratch.0.join(format!("{cmd_name}_{stem}_{root_fn}.c"));

                let res_ll = Command::new(bin)
                    .env("BOWFIN_LLC", &missing_llc)
                    .env("BOWFIN_GCC", &missing_gcc)
                    .args([
                        "build",
                        &src_path,
                        "--function",
                        root_fn,
                        "--experimental-native",
                        "--emit-llvm",
                        "-o",
                        ll_out.to_str().unwrap(),
                    ])
                    .output()
                    .unwrap();
                assert!(
                    res_ll.status.success(),
                    "{cmd_name} --emit-llvm failed on {file_name}::{root_fn}: {}",
                    String::from_utf8_lossy(&res_ll.stderr)
                );
                assert!(res_ll.stdout.is_empty());
                assert!(res_ll.stderr.is_empty());
                let ll_text = fs::read_to_string(&ll_out).unwrap();
                let host_target = bowfin_compiler::execution::NativeTarget::host()
                    .expect("supported Stage N2B-2 host target");
                assert!(ll_text.contains(&format!("target triple = \"{}\"", host_target.triple())));
                if expects_result_struct {
                    assert!(ll_text.contains("%BowfinRes_0 = type { i8, "));
                }

                let res_c = Command::new(bin)
                    .env("BOWFIN_LLC", &missing_llc)
                    .env("BOWFIN_GCC", &missing_gcc)
                    .args([
                        "build",
                        &src_path,
                        "--function",
                        root_fn,
                        "--experimental-native",
                        "--emit-c",
                        "-o",
                        c_out.to_str().unwrap(),
                    ])
                    .output()
                    .unwrap();
                assert!(
                    res_c.status.success(),
                    "{cmd_name} --emit-c failed on {file_name}::{root_fn}: {}",
                    String::from_utf8_lossy(&res_c.stderr)
                );
                assert!(res_c.stdout.is_empty());
                assert!(res_c.stderr.is_empty());
                let c_text = fs::read_to_string(&c_out).unwrap();
                assert!(
                    !c_text.contains('`'),
                    "CLI --emit-c output for {file_name}::{root_fn} must contain zero backticks"
                );
                for sec in [
                    "Section 1: Runtime Include & 128-Bit Integer Typedefs",
                    "Section 2: Nominal Record Struct Definitions",
                    "Section 3: Function ABI Structs & BowfinAbiV2 Prototypes",
                    "Section 4: Function Definitions",
                    "Section 5: Root Invocation Thunk & Static Rodata Metadata Tables",
                ] {
                    assert!(c_text.contains(sec), "missing C17 section {sec}");
                }
                if expects_result_struct {
                    assert!(c_text.contains("typedef struct BowfinRes_0 {"));
                }
            }
        }
    }
}

// Verify tool-free offline Direct LLVM IR and 5-section Restricted C17 emission
// across all four newly promoted Stage N2B-2a examples (explicit_effects.bow,
// trusted_sensor.bow, sensor_finish.bow, and sentinel.bow).
#[test]
fn stage_n2b2a_cli_build_emit_llvm_and_emit_c_for_effects_sensor_demo_and_sentinel() {
    let scratch = CliScratchDir::new("n2b2a-offline-emit");
    let missing_llc = scratch.0.join("missing-llc-18");
    let missing_gcc = scratch.0.join("missing-gcc");

    let targets: &[(&str, &[&str], &[&str], bool)] = &[
        (
            "explicit_effects.bow",
            &["observe", "sample", "demo"],
            &[],
            false,
        ),
        (
            "trusted_sensor.bow",
            &["sample"],
            &["--profile", "sensor-demo", "--scenario", "sample"],
            true,
        ),
        (
            "sensor_finish.bow",
            &["sample"],
            &["--profile", "sensor-demo", "--scenario", "warning"],
            true,
        ),
        (
            "sentinel.bow",
            &["monitor"],
            &[
                "--profile",
                "sensor-demo",
                "--scenario",
                "critical",
                "--sensor-limit",
                "1",
                "--max-tokens",
                "2048",
                "--max-frontend-work",
                "10000000000000000",
                "--max-admission-storage",
                "1073741824",
                "--max-diagnostic-storage",
                "4194304",
            ],
            true,
        ),
    ];

    for (bin, cmd_name) in N2A_COMMANDS {
        for &(file_name, roots, extra_flags, expects_trusted) in targets {
            let src_path = example_path(file_name);
            let stem = file_name.trim_end_matches(".bow");
            for &root_fn in roots {
                let ll_out = scratch.0.join(format!("{cmd_name}_{stem}_{root_fn}.ll"));
                let c_out = scratch.0.join(format!("{cmd_name}_{stem}_{root_fn}.c"));

                let mut cmd_ll = Command::new(bin);
                cmd_ll
                    .env("BOWFIN_LLC", &missing_llc)
                    .env("BOWFIN_GCC", &missing_gcc)
                    .args([
                        "build",
                        &src_path,
                        "--function",
                        root_fn,
                        "--experimental-native",
                        "--emit-llvm",
                        "-o",
                        ll_out.to_str().unwrap(),
                    ])
                    .args(extra_flags);
                let res_ll = cmd_ll.output().unwrap();
                assert!(
                    res_ll.status.success(),
                    "{cmd_name} --emit-llvm failed on {file_name}::{root_fn}: {}",
                    String::from_utf8_lossy(&res_ll.stderr)
                );
                assert!(res_ll.stdout.is_empty());
                assert!(res_ll.stderr.is_empty());
                let ll_text = fs::read_to_string(&ll_out).unwrap();
                let host_target = bowfin_compiler::execution::NativeTarget::host()
                    .expect("supported Stage N2B-2 host target");
                assert!(ll_text.contains(&format!("target triple = \"{}\"", host_target.triple())));
                assert_eq!(
                    ll_text.contains("@bowfin_v2_trusted_invocations"),
                    expects_trusted
                );

                let mut cmd_c = Command::new(bin);
                cmd_c
                    .env("BOWFIN_LLC", &missing_llc)
                    .env("BOWFIN_GCC", &missing_gcc)
                    .args([
                        "build",
                        &src_path,
                        "--function",
                        root_fn,
                        "--experimental-native",
                        "--emit-c",
                        "-o",
                        c_out.to_str().unwrap(),
                    ])
                    .args(extra_flags);
                let res_c = cmd_c.output().unwrap();
                assert!(
                    res_c.status.success(),
                    "{cmd_name} --emit-c failed on {file_name}::{root_fn}: {}",
                    String::from_utf8_lossy(&res_c.stderr)
                );
                assert!(res_c.stdout.is_empty());
                assert!(res_c.stderr.is_empty());
                let c_text = fs::read_to_string(&c_out).unwrap();
                assert!(
                    !c_text.contains('`'),
                    "CLI --emit-c output for {file_name}::{root_fn} must contain zero backticks"
                );
                assert!(c_text.contains("ABI Version    : BowfinAbiV2 (v4)"));
                assert_eq!(
                    c_text.contains("bowfin_v2_trusted_invocations"),
                    expects_trusted
                );
                for sec in [
                    "Section 1: Runtime Include & 128-Bit Integer Typedefs",
                    "Section 2: Nominal Record Struct Definitions",
                    "Section 3: Function ABI Structs & BowfinAbiV2 Prototypes",
                    "Section 4: Function Definitions",
                    "Section 5: Root Invocation Thunk & Static Rodata Metadata Tables",
                ] {
                    assert!(c_text.contains(sec), "missing C17 section {sec}");
                }
            }
        }
    }
}

// Verify Phase 2 of Issue #255 CLI targeting (--target <triple>):
// 1. Offline --emit-llvm and --emit-c succeed on any host for both
//    x86_64-unknown-linux-gnu and x86_64-pc-windows-gnu even with broken
//    BOWFIN_LLC and BOWFIN_GCC overrides, stamping exact target triples,
//    datalayouts, ELF-only .note.GNU-stack directives, and zero 0x60 bytes.
// 2. Cross-OS --backend llvm and --backend c fail closed with exit code 2,
//    creating zero output files and emitting plain human diagnostics with
//    zero 0x60 bytes.
// 3. Unknown, repeated, or adversarial --target values (including an untrusted
//    value containing a 0x60 byte) fail closed with exit code 2 and zero 0x60
//    bytes on stderr.
// 4. High-arity examples/sentinel.bow build invocations combining --target,
//    trusted profile options, lint options, all 10 --max-* admission limits,
//    and toolchain overrides succeed within the raised 64-option loop cap.
#[test]
fn issue_255_phase2_cli_target_flag_cross_emit_fail_closed_link_and_option_cap() {
    use bowfin_compiler::execution::{NativeTarget, ObjectFormat, TargetEnvironment};

    let scratch = CliScratchDir::new("issue255-phase2-target-cli");
    let missing_llc = scratch.0.join("missing-llc-18");
    let missing_gcc = scratch.0.join("missing-gcc");
    let ordinary = example_path("ordinary_run.bow");
    let sentinel = example_path("sentinel.bow");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    // 1. Explicit cross-target --emit-llvm and --emit-c across all closed NativeTarget descriptors.
    for target in NativeTarget::ALL {
        let triple = target.triple();
        let ll_out = scratch.0.join(format!("ordinary_{triple}.ll"));
        let c_out = scratch.0.join(format!("ordinary_{triple}.c"));

        let res_ll = Command::new(bin)
            .env("BOWFIN_LLC", &missing_llc)
            .env("BOWFIN_GCC", &missing_gcc)
            .args([
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--target",
                triple,
                "--emit-llvm",
                "-o",
                ll_out.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            res_ll.status.success(),
            "--target {triple} --emit-llvm failed: {}",
            String::from_utf8_lossy(&res_ll.stderr)
        );
        assert!(res_ll.stdout.is_empty());
        assert!(res_ll.stderr.is_empty());

        let ll_bytes = fs::read(&ll_out).unwrap();
        assert!(!ll_bytes.contains(&0x60));
        let ll_text = String::from_utf8(ll_bytes).unwrap();
        assert!(ll_text.contains(&format!("target triple = \"{triple}\"")));
        assert!(ll_text.contains(&format!(
            "target datalayout = \"{}\"",
            target.llvm_datalayout()
        )));
        match (target.object_format(), target.environment()) {
            (ObjectFormat::Elf, TargetEnvironment::HostedOs) => {
                assert!(ll_text.contains(".note.GNU-stack"));
                assert!(ll_text.contains(".previous"));
            }
            (ObjectFormat::Elf, TargetEnvironment::Freestanding)
            | (ObjectFormat::PeCoff, TargetEnvironment::HostedOs)
            | (ObjectFormat::PeCoff, TargetEnvironment::Freestanding) => {
                assert!(!ll_text.contains(".note.GNU-stack"));
                assert!(!ll_text.contains(".previous"));
            }
        }

        let res_c = Command::new(bin)
            .env("BOWFIN_LLC", &missing_llc)
            .env("BOWFIN_GCC", &missing_gcc)
            .args([
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--target",
                triple,
                "--emit-c",
                "-o",
                c_out.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            res_c.status.success(),
            "--target {triple} --emit-c failed: {}",
            String::from_utf8_lossy(&res_c.stderr)
        );
        assert!(res_c.stdout.is_empty());
        assert!(res_c.stderr.is_empty());

        let c_bytes = fs::read(&c_out).unwrap();
        assert!(!c_bytes.contains(&0x60));
        let c_text = String::from_utf8(c_bytes).unwrap();
        assert!(c_text.contains(&format!("Target Triple  : {triple}")));
    }

    // 2. Cross-OS hosted executable linking (--backend llvm or --backend c)
    //    fails closed with exit code 2 and zero backticks across every non-host
    //    HostedOs target (freestanding targets cross-link via arm-none-eabi-gcc).
    if let Some(host) = NativeTarget::host() {
        for foreign in NativeTarget::ALL
            .into_iter()
            .filter(|&t| t != host && t.environment() == TargetEnvironment::HostedOs)
        {
            for backend in ["llvm", "c"] {
                let never_exe = scratch.0.join(format!(
                    "never_cross_{backend}{}",
                    foreign.executable_suffix()
                ));
                let cross = Command::new(bin)
                    .args([
                        "build",
                        &ordinary,
                        "--function",
                        "demo",
                        "--experimental-native",
                        "--target",
                        foreign.triple(),
                        "--backend",
                        backend,
                        "-o",
                        never_exe.to_str().unwrap(),
                    ])
                    .output()
                    .unwrap();
                assert_eq!(cross.status.code(), Some(2));
                assert!(cross.stdout.is_empty());
                assert!(!never_exe.exists());
                assert!(!cross.stderr.contains(&0x60));
                let err_text = String::from_utf8_lossy(&cross.stderr);
                assert!(err_text.contains(host.triple()), "{err_text}");
                assert!(err_text.contains(foreign.triple()), "{err_text}");
                assert!(err_text.contains("--emit-llvm or --emit-c"), "{err_text}");
            }
        }
    }

    // 3. Unknown, backtick-bearing, or repeated --target options fail closed with exit code 2
    //    and zero 0x60 bytes reflected onto stderr.
    let backtick_target =
        String::from_utf8(vec![b'b', b'a', b'd', 0x60, b't', b'g', b't']).unwrap();
    for bad_target in [
        "x86_64-pc-windows-msvc",
        "aarch64-apple-darwin",
        "",
        backtick_target.as_str(),
    ] {
        let bad = Command::new(bin)
            .args([
                "build",
                &ordinary,
                "--function",
                "demo",
                "--experimental-native",
                "--target",
                bad_target,
                "--emit-c",
            ])
            .output()
            .unwrap();
        assert_eq!(bad.status.code(), Some(2));
        assert!(bad.stdout.is_empty());
        assert!(!bad.stderr.contains(&0x60));
        let err_text = String::from_utf8_lossy(&bad.stderr);
        assert!(err_text.contains("unsupported native target"), "{err_text}");
    }

    let dup_target = Command::new(bin)
        .args([
            "build",
            &ordinary,
            "--function",
            "demo",
            "--experimental-native",
            "--target",
            "x86_64-pc-windows-gnu",
            "--target",
            "x86_64-pc-windows-gnu",
            "--emit-c",
        ])
        .output()
        .unwrap();
    assert_eq!(dup_target.status.code(), Some(2));
    assert!(!dup_target.stderr.contains(&0x60));

    // 4. Full high-arity sentinel.bow build invocation combining --target, profile
    //    options, lint options, all 10 --max-* admission limits, and tool overrides.
    let sentinel_win_ll = scratch.0.join("sentinel_full_flags_win64.ll");
    let high_arity = Command::new(bin)
        .args([
            "build",
            &sentinel,
            "--function",
            "monitor",
            "--experimental-native",
            "--target",
            "x86_64-pc-windows-gnu",
            "--emit-llvm",
            "-o",
            sentinel_win_ll.to_str().unwrap(),
            "--llc",
            missing_llc.to_str().unwrap(),
            "--gcc",
            missing_gcc.to_str().unwrap(),
            "--profile",
            "sensor-demo",
            "--scenario",
            "warning",
            "--grants",
            "all",
            "--sensor-limit",
            "1",
            "--allow",
            "commentless-source",
            "--max-lint-report-bytes",
            "4096",
            "--max-source-bytes",
            "65536",
            "--max-tokens",
            "2048",
            "--max-identifier-bytes",
            "64",
            "--max-frontend-work",
            "10000000000000000",
            "--max-traversal-depth",
            "16",
            "--max-alias-depth",
            "8",
            "--max-alias-work",
            "64",
            "--max-admission-storage",
            "1073741824",
            "--max-diagnostic-storage",
            "4194304",
            "--max-output-bytes",
            "65536",
        ])
        .output()
        .unwrap();
    assert!(
        high_arity.status.success(),
        "high-arity sentinel.bow Win64 --emit-llvm failed: {}",
        String::from_utf8_lossy(&high_arity.stderr)
    );
    let sentinel_ir = fs::read_to_string(&sentinel_win_ll).unwrap();
    assert!(sentinel_ir.contains("target triple = \"x86_64-pc-windows-gnu\""));
    assert!(!sentinel_ir.contains(".note.GNU-stack"));
    assert!(!sentinel_ir.as_bytes().contains(&0x60));
}

// Verify Target #3 Phase 1 CLI support for --target thumbv7em-none-eabihf:
// - --help documents thumbv7em-none-eabihf and <stem>.elf with zero backticks,
// - offline --emit-llvm and --emit-c succeed with zero host tool dependencies,
//   emitting 4-byte AAPCS pointer alignments, omitting .note.GNU-stack, and
//   routing C17 128-bit range math through bowfin_i128_* helpers,
// - executable cross-linking (--backend llvm or --backend c) fails closed with
//   exit code 2, zero backticks on stderr, and zero output file materialized
//   when explicit --llc / --gcc toolchain overrides are missing.
#[test]
fn target_3_phase1_cli_cortex_m4f_offline_emit_default_elf_derivation_and_fail_closed_link() {
    use bowfin_compiler::execution::NativeTarget;

    let scratch = CliScratchDir::new("target3-phase1-cm4f-cli");
    let missing_llc = scratch.0.join("missing-llc-18");
    let missing_gcc = scratch.0.join("missing-arm-none-eabi-gcc");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    // 1. CLI --help lists thumbv7em-none-eabihf and <stem>.elf with zero 0x60 bytes.
    let help = Command::new(bin).arg("--help").output().unwrap();
    assert!(help.status.success());
    assert!(!help.stdout.contains(&0x60));
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(help_text.contains("thumbv7em-none-eabihf"), "{help_text}");
    assert!(help_text.contains("<stem>.elf"), "{help_text}");

    // 2. Stage a borrow-heavy .bow file in scratch and run default-output
    //    --emit-llvm and --emit-c with --target thumbv7em-none-eabihf.
    let src_bow = scratch.0.join("cm4f_sample.bow");
    fs::write(
        &src_bow,
        "// CLI Cortex-M4F offline emission sample.\n\
         type Reading = range -20..120;\n\
         fn mk_reading(v: Reading) -> Reading { return v; }\n\
         fn step(r: &Reading, out: &mut Reading) -> Reading {\n\
             *out = *r + 10;\n\
             return *out - 2;\n\
         }\n\
         fn main_entry() -> Reading {\n\
             let base = mk_reading(30);\n\
             let mut slot = mk_reading(0);\n\
             return step(&base, &mut slot);\n\
         }\n",
    )
    .unwrap();

    let emit_ll = Command::new(bin)
        .current_dir(&scratch.0)
        .env("BOWFIN_LLC", &missing_llc)
        .env("BOWFIN_GCC", &missing_gcc)
        .args([
            "build",
            src_bow.to_str().unwrap(),
            "--function",
            "main_entry",
            "--experimental-native",
            "--target",
            "thumbv7em-none-eabihf",
            "--emit-llvm",
        ])
        .output()
        .unwrap();
    assert!(
        emit_ll.status.success(),
        "CLI Cortex-M4F --emit-llvm failed: {}",
        String::from_utf8_lossy(&emit_ll.stderr)
    );
    assert!(emit_ll.stdout.is_empty());
    assert!(emit_ll.stderr.is_empty());

    let derived_ll = scratch.0.join("cm4f_sample.ll");
    let ll_bytes = fs::read(&derived_ll).expect("derived cm4f_sample.ll");
    assert!(!ll_bytes.contains(&0x60));
    let ll_text = String::from_utf8(ll_bytes).unwrap();
    assert!(ll_text
        .contains("target datalayout = \"e-m:e-p:32:32-Fi8-i64:64-v128:64:128-a:0:32-n32-S64\""));
    assert!(ll_text.contains("target triple = \"thumbv7em-none-eabihf\""));
    assert!(!ll_text.contains(".note.GNU-stack"));
    assert!(!ll_text.contains(".previous"));
    assert!(ll_text.contains("alloca ptr, align 4"));
    assert!(!ll_text.contains("alloca ptr, align 8"));

    let emit_c = Command::new(bin)
        .current_dir(&scratch.0)
        .env("BOWFIN_LLC", &missing_llc)
        .env("BOWFIN_GCC", &missing_gcc)
        .args([
            "build",
            src_bow.to_str().unwrap(),
            "--function",
            "main_entry",
            "--experimental-native",
            "--target",
            "thumbv7em-none-eabihf",
            "--emit-c",
        ])
        .output()
        .unwrap();
    assert!(
        emit_c.status.success(),
        "CLI Cortex-M4F --emit-c failed: {}",
        String::from_utf8_lossy(&emit_c.stderr)
    );
    assert!(emit_c.stdout.is_empty());
    assert!(emit_c.stderr.is_empty());

    let derived_c = scratch.0.join("cm4f_sample.c");
    let c_bytes = fs::read(&derived_c).expect("derived cm4f_sample.c");
    assert!(!c_bytes.contains(&0x60));
    let c_text = String::from_utf8(c_bytes).unwrap();
    assert!(c_text.contains("Target Triple  : thumbv7em-none-eabihf"));
    assert!(!c_text.contains("__int128"));
    assert!(c_text.contains("bowfin_i128_add("));
    assert!(c_text.contains("bowfin_i128_sub("));

    // 3. Executable cross-linking without -o (defaulting to cm4f_sample.elf)
    //    fails closed with exit code 2, zero backticks, and never creates
    //    cm4f_sample.elf when explicit toolchain overrides are missing.
    let never_default_elf = scratch.0.join(format!(
        "cm4f_sample{}",
        NativeTarget::Thumbv7emNoneEabihf.executable_suffix()
    ));
    for backend in ["llvm", "c"] {
        let link_attempt = Command::new(bin)
            .current_dir(&scratch.0)
            .args([
                "build",
                src_bow.to_str().unwrap(),
                "--function",
                "main_entry",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                backend,
                "--llc",
                missing_llc.to_str().unwrap(),
                "--gcc",
                missing_gcc.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(link_attempt.status.code(), Some(2));
        assert!(link_attempt.stdout.is_empty());
        assert!(!never_default_elf.exists());
        assert!(!link_attempt.stderr.contains(&0x60));
        let err_str = String::from_utf8_lossy(&link_attempt.stderr);
        assert!(err_str.contains("missing-arm-none-eabi-gcc"), "{err_str}");
    }
}

// ============================================================================
// Target #3 Phase 2: Live ARM Cortex-M4F Cross-Linking, ELF32 Audit, 82 KB
// sensor-demo Eviction & Layer-A qemu-system-arm 3-Way Parity Suite
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
struct Cm4fQemuReceipt {
    status: u32,
    exit_code: i32,
    fuel_remaining: u64,
    fuel_spent: u64,
    call_depth: u32,
    n2b_zeroed: bool,
    stop_site_id: u32,
    trap_value_lo: u64,
    trap_value_hi: i64,
    trace_len: u32,
    trace_truncated: bool,
    trace_call_sites: Vec<u32>,
    live_sensors: u32,
    entries_high_water: u32,
    audit_truncated: bool,
    audit_events: Vec<(u32, u64, u32)>,
    rendered: String,
    plain_tag: String,
    plain_body: String,
}

const CM4F_ELIGIBLE_EXAMPLE_SPECS: &[(&str, &[&str], &str, usize)] = &[
    (
        "borrow_values.bow",
        &[],
        "fn __n2a_driver() -> Ticket { let mut t = Ticket { value: 10 }; let a = inspect(&t); let b = exclusive(&mut t); if a && b { return borrow_values(t); } return borrow_values(t); }",
        4,
    ),
    (
        "conditional_value.bow",
        &[],
        "fn __n2a_driver() -> Ticket { let p = choose_copy(true, false, 10, 20); return choose(true, Ticket { value: p }, Ticket { value: 30 }); }",
        3,
    ),
    (
        "contextual_range_literals.bow",
        &["full"],
        "fn __n2a_driver() -> Battery { let mut p = identity(50); accept(p); let q = revise(&mut p); let b = full(); if q == b.charge { return b; } return b; }",
        5,
    ),
    (
        "copy_field_assignment.bow",
        &[],
        "fn __n2a_driver() -> Battery { return refresh(Battery { charge: 10, voltage: 3700, health: 80 }); }",
        2,
    ),
    (
        "deref_mutation.bow",
        &[],
        "fn __n2a_driver() -> Percent { let mut p = recover(40, 50); let r1 = shared_read(&p); return update(&mut p, r1); }",
        4,
    ),
    (
        "early_return.bow",
        &[],
        "fn __n2a_driver() -> Percent { return choose(true, 25); }",
        2,
    ),
    (
        "early_return_move.bow",
        &[],
        "fn __n2a_driver() -> Ticket { let t = take(Ticket { value: 15 }); return forward(false, t); }",
        3,
    ),
    (
        "explicit_effects.bow",
        &["observe", "sample", "demo"],
        "fn __n2a_driver() -> bool effects clock, io, unsafe { return demo(); }",
        4,
    ),
    (
        "if_control_flow.bow",
        &[],
        "fn __n2a_driver() -> Percent { return update(true, 30, 60); }",
        2,
    ),
    (
        "local_reassignment.bow",
        &[],
        "fn __n2a_driver() -> Percent { let p = next(10); return update(true, p, 20); }",
        3,
    ),
    (
        "move_values.bow",
        &[],
        "fn __n2a_driver() -> bool { let t1 = identity(Ticket { value: 1 }); let t2 = forward(t1); let t3 = through_call(t2); let t4 = direct(t3); let t5 = nested(t4); let p = repeat(10); let b = both(p == 10); return b && ignore(t5); }",
        9,
    ),
    (
        "multiple_field_records.bow",
        &[],
        "fn __n2a_driver() -> Battery { return forward(80, 4100); }",
        2,
    ),
    (
        "no_value_functions.bow",
        &[],
        "fn __n2a_driver() -> bool { let mut f = true; reset(&mut f); reset_if_needed(&mut f, false); process(true, false); return prepare(&mut f); }",
        5,
    ),
    (
        "ordinary_records.bow",
        &[],
        "fn __n2a_driver() -> Percent { let b1 = make_battery(70); let b2 = inspect_and_forward(b1); inspect_percent(50); let p = observe_until(b2, 40); consume(make_battery(p)); prepare(true, p); return p; }",
        7,
    ),
    (
        "ordinary_run.bow",
        &["demo", "loop_demo", "trap_demo"],
        "fn __n2a_driver() -> Pair { let a = loop_demo(); let b = trap_demo(); if a <= b { return demo(); } return demo(); }",
        6,
    ),
    (
        "owned_replacement.bow",
        &["demo"],
        "fn __n2a_driver() -> Reading { let r = demo(); return rebuild(&r); }",
        3,
    ),
    (
        "path_sensitive_borrowing.bow",
        &[],
        "fn __n2a_driver() -> Percent { return update(true, 20, 40); }",
        2,
    ),
    (
        "reference_field_assignment.bow",
        &[],
        "fn __n2a_driver() -> Battery { let mut b = repair(Battery { charge: 10, health: 90 }); set_charge(&mut b, 50); maintain(false, &mut b, 80); return b; }",
        4,
    ),
    (
        "reference_field_reads.bow",
        &[],
        "fn __n2a_driver() -> Battery { let mut b = Battery { charge: 55, health: 95 }; let a = inspect(&b); let c = inspect_exclusive(&mut b); if a == c { return refresh(b); } return refresh(b); }",
        4,
    ),
    (
        "result_handling.bow",
        &["demo", "success_demo"],
        "fn __n2a_driver() -> Reading { match demo() { Ok(v) => { return v; } Error(e) => { return success_demo(); } } }",
        7,
    ),
    (
        "result_propagation.bow",
        &["demo", "failure_demo"],
        "fn __n2a_driver() -> Result<success: Reading, failure: ReadError> { let ok_reading = demo() or return; return failure_demo(); }",
        7,
    ),
    (
        "sensor_finish.bow",
        &["sample"],
        "fn __n2a_driver() -> Result<success: Sample, failure: SensorError> effects io { return sample(); }",
        2,
    ),
    (
        "sentinel.bow",
        &["monitor"],
        "fn __n2a_driver() -> Result<success: Report, failure: Failure> effects io { return monitor(); }",
        4,
    ),
    (
        "trusted_sensor.bow",
        &["sample"],
        "fn __n2a_driver() -> Result<success: Reading, failure: SensorError> effects io { return sample(); }",
        2,
    ),
    (
        "value_flow.bow",
        &["enabled"],
        "fn __n2a_driver() -> bool { let a = remaining(90, 20); let b = wrapped(a, 10); let c = first(b); let d = second(c); return enabled() && can_use(d, 5); }",
        7,
    ),
    (
        "while_break.bow",
        &[],
        "fn __n2a_driver() -> bool { return update(true, true); }",
        2,
    ),
    (
        "while_break_nested.bow",
        &[],
        "fn __n2a_driver() -> bool { return update(true, true); }",
        2,
    ),
    (
        "while_carried_mutable.bow",
        &[],
        "fn __n2a_driver() -> bool { return update(false, true); }",
        2,
    ),
    (
        "while_carried_nested.bow",
        &[],
        "fn __n2a_driver() -> bool { return observe(false, true); }",
        2,
    ),
    (
        "while_carried_shared.bow",
        &[],
        "fn __n2a_driver() -> Percent { return observe(false, 42); }",
        2,
    ),
    (
        "while_continue.bow",
        &[],
        "fn __n2a_driver() -> bool { return update(false, true); }",
        2,
    ),
    (
        "while_continue_nested.bow",
        &[],
        "fn __n2a_driver() -> bool { return nested(false, true); }",
        2,
    ),
    (
        "while_copy.bow",
        &[],
        "fn __n2a_driver() -> Percent { return update(false, 10, 20); }",
        2,
    ),
    (
        "while_iteration_borrow.bow",
        &[],
        "fn __n2a_driver() -> Percent { return observe(false, 33); }",
        2,
    ),
    (
        "while_iteration_move.bow",
        &["make_ticket"],
        "fn __n2a_driver() -> bool { let t = make_ticket(); return consume(t) && run(false); }",
        4,
    ),
    (
        "while_iteration_move_borrow.bow",
        &["fresh_ticket"],
        "fn __n2a_driver() -> bool { let t = fresh_ticket(); let flag = inspect(&t); return flag && consume(t) && run(false); }",
        5,
    ),
    (
        "while_iteration_mut_borrow.bow",
        &[],
        "fn __n2a_driver() -> Percent { return update(false, 15, 25); }",
        2,
    ),
    (
        "while_nested.bow",
        &[],
        "fn __n2a_driver() -> Percent { return update(false, 10, 20); }",
        2,
    ),
];

fn invoke_qemu_semihosted_cm4f(
    elf_path: &std::path::Path,
    extra_args: &[String],
    label: &str,
) -> (String, String) {
    let mut semihost_cfg = String::from("enable=on,target=native,arg=bowfin");
    for arg in extra_args {
        assert!(
            !arg.contains(',') && !arg.contains(' ') && !arg.contains('\t'),
            "{label}: semihost token must not contain commas or whitespace: {arg}"
        );
        semihost_cfg.push_str(",arg=");
        semihost_cfg.push_str(arg);
    }

    let out = Command::new("qemu-system-arm")
        .args([
            "-machine",
            "mps2-an386",
            "-cpu",
            "cortex-m4",
            "-semihosting-config",
            &semihost_cfg,
            "-nographic",
            "-monitor",
            "none",
            "-serial",
            "none",
            "-kernel",
        ])
        .arg(elf_path)
        .output()
        .unwrap_or_else(|e| panic!("{label}: failed to spawn qemu-system-arm: {e}"));
    assert!(
        out.status.success(),
        "{label}: qemu-system-arm exited with {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
    .replace("\r\n", "\n");

    let begin_marker = "---BOWFIN-SEMIHOST-BEGIN:";
    let end_marker = "---BOWFIN-SEMIHOST-END---\n";
    let start_idx = combined
        .find(begin_marker)
        .unwrap_or_else(|| panic!("{label}: missing semihost begin marker in:\n{combined}"));
    let after_begin = &combined[start_idx + begin_marker.len()..];
    let (tag, after_tag) = after_begin
        .split_once("---\n")
        .unwrap_or_else(|| panic!("{label}: malformed semihost tag header in:\n{combined}"));
    let (payload, _) = after_tag
        .split_once(end_marker)
        .unwrap_or_else(|| panic!("{label}: missing semihost end marker in:\n{combined}"));

    (tag.to_owned(), payload.to_owned())
}

fn run_cm4f_qemu_receipt_and_plain(
    elf_path: &std::path::Path,
    limits: bowfin_compiler::execution::ExecutionLimits,
    extra_profile_args: &[&str],
    label: &str,
) -> Cm4fQemuReceipt {
    let mut base_args = vec![
        "--steps".to_owned(),
        limits.steps.to_string(),
        "--call-depth".to_owned(),
        limits.call_depth.to_string(),
        "--expr-depth".to_owned(),
        limits.expression_depth.to_string(),
        "--trace-depth".to_owned(),
        limits.trace_depth.to_string(),
        "--rendered-output".to_owned(),
        limits.rendered_output.to_string(),
    ];
    for &extra in extra_profile_args {
        base_args.push(extra.to_owned());
    }

    let mut receipt_args = vec!["--machine-receipt".to_owned()];
    receipt_args.extend(base_args.iter().cloned());

    let (receipt_tag, receipt_text) = invoke_qemu_semihosted_cm4f(elf_path, &receipt_args, label);
    let (plain_tag, plain_body) = invoke_qemu_semihosted_cm4f(elf_path, &base_args, label);

    let (header_part, rendered_with_nl) = receipt_text
        .split_once("\n---RENDERED---\n")
        .unwrap_or_else(|| panic!("{label}: malformed QEMU receipt:\n{receipt_text}"));
    let rendered = rendered_with_nl
        .strip_suffix('\n')
        .unwrap_or(rendered_with_nl)
        .to_owned();

    let mut status = None;
    let mut exit_code = None;
    let mut fuel_remaining = None;
    let mut fuel_spent = None;
    let mut call_depth = None;
    let mut n2b_zeroed = None;
    let mut stop_site_id = None;
    let mut trap_value_lo = None;
    let mut trap_value_hi = None;
    let mut trace_len = None;
    let mut trace_truncated = None;
    let mut trace_call_sites = Vec::new();
    let mut live_sensors = None;
    let mut entries_high_water = None;
    let mut audit_truncated = None;
    let mut audit_events = Vec::new();

    for line in header_part.lines() {
        let (k, v) = line.split_once('=').expect("k=v receipt line");
        match k {
            "status" => status = Some(v.parse::<u32>().unwrap()),
            "exit_code" => exit_code = Some(v.parse::<i32>().unwrap()),
            "fuel_remaining" => fuel_remaining = Some(v.parse::<u64>().unwrap()),
            "fuel_spent" => fuel_spent = Some(v.parse::<u64>().unwrap()),
            "call_depth" => call_depth = Some(v.parse::<u32>().unwrap()),
            "n2b_zeroed" => n2b_zeroed = Some(v == "1"),
            "stop_site_id" => stop_site_id = Some(v.parse::<u32>().unwrap()),
            "trap_value_lo" => trap_value_lo = Some(v.parse::<u64>().unwrap()),
            "trap_value_hi" => trap_value_hi = Some(v.parse::<i64>().unwrap()),
            "trace_len" => trace_len = Some(v.parse::<u32>().unwrap()),
            "trace_truncated" => trace_truncated = Some(v != "0"),
            "trace_call_sites" => {
                if !v.is_empty() {
                    trace_call_sites = v
                        .split(',')
                        .map(|item| item.parse::<u32>().unwrap())
                        .collect();
                }
            }
            "live_sensors" => live_sensors = Some(v.parse::<u32>().unwrap()),
            "entries_high_water" => entries_high_water = Some(v.parse::<u32>().unwrap()),
            "audit_truncated" => audit_truncated = Some(v != "0"),
            "audit_events" => {
                if !v.is_empty() {
                    audit_events = v
                        .split(',')
                        .map(|item| {
                            let mut parts = item.split(':');
                            let kind = parts.next().unwrap().parse::<u32>().unwrap();
                            let subj = parts.next().unwrap().parse::<u64>().unwrap();
                            let aux = parts.next().unwrap().parse::<u32>().unwrap();
                            assert!(parts.next().is_none());
                            (kind, subj, aux)
                        })
                        .collect();
                }
            }
            other => panic!("{label}: unexpected receipt key {other}"),
        }
    }

    let parsed_exit = exit_code.unwrap();
    assert_eq!(
        receipt_tag,
        format!("RECEIPT:{parsed_exit}"),
        "{label}: receipt stream tag mismatch"
    );

    Cm4fQemuReceipt {
        status: status.unwrap(),
        exit_code: parsed_exit,
        fuel_remaining: fuel_remaining.unwrap(),
        fuel_spent: fuel_spent.unwrap(),
        call_depth: call_depth.unwrap(),
        n2b_zeroed: n2b_zeroed.unwrap(),
        stop_site_id: stop_site_id.unwrap(),
        trap_value_lo: trap_value_lo.unwrap(),
        trap_value_hi: trap_value_hi.unwrap(),
        trace_len: trace_len.unwrap(),
        trace_truncated: trace_truncated.unwrap(),
        trace_call_sites,
        live_sensors: live_sensors.unwrap(),
        entries_high_water: entries_high_water.unwrap(),
        audit_truncated: audit_truncated.unwrap(),
        audit_events,
        rendered,
        plain_tag,
        plain_body,
    }
}

fn build_cm4f_qemu_pair(
    executable: &bowfin_compiler::execution::CheckedExecutable,
    entry_name: &str,
    scratch: &std::path::Path,
    stem: &str,
    allow_sensor_demo_sram: bool,
) -> (std::path::PathBuf, std::path::PathBuf) {
    use bowfin_compiler::execution::{
        admit_native_build_for_target, audit_arm_cortex_m4f_elf_bytes,
        audit_arm_cortex_m4f_qemu_semihosting_elf_bytes, compile_cortex_m4f_qemu_semihosting_elf,
        NativeBackend, NativeBuildRequest, NativeOutputMode, NativeTarget, CORTEX_M4F_SRAM_END,
        EF_ARM_ABI_FLOAT_HARD, EF_ARM_EABIMASK, EF_ARM_EABI_VER5,
    };

    let llvm_elf = scratch.join(format!("{stem}_llvm.elf"));
    let c17_elf = scratch.join(format!("{stem}_c17.elf"));

    for (backend, out_path, b_label) in [
        (NativeBackend::Llvm, &llvm_elf, "llvm"),
        (NativeBackend::C, &c17_elf, "c17"),
    ] {
        let session = admit_native_build_for_target(
            executable,
            entry_name,
            NativeTarget::Thumbv7emNoneEabihf,
        )
        .unwrap_or_else(|e| panic!("{stem}:{b_label}: admit failed: {e}"));
        compile_cortex_m4f_qemu_semihosting_elf(
            session,
            backend,
            &NativeBuildRequest {
                mode: NativeOutputMode::Executable(backend),
                output_path: out_path.clone(),
                llc_override: None,
                gcc_override: None,
            },
        )
        .unwrap_or_else(|e| panic!("{stem}:{b_label}: Cortex-M4F QEMU ELF build failed: {e}"));

        let elf_bytes = fs::read(out_path).expect("read linked Cortex-M4F QEMU ELF");
        // [F-264-02] Test-only QEMU semihosting ELFs must ALWAYS fail closed when
        // passed to the production audit_arm_cortex_m4f_elf_bytes gate.
        let prod_reject = audit_arm_cortex_m4f_elf_bytes(
            &elf_bytes,
            allow_sensor_demo_sram,
            &format!("{stem}:{b_label}:prod_gate"),
        );
        assert!(
            prod_reject.is_err(),
            "{stem}:{b_label}: production audit_arm_cortex_m4f_elf_bytes must reject QEMU semihosting ELF"
        );

        let summary = audit_arm_cortex_m4f_qemu_semihosting_elf_bytes(
            &elf_bytes,
            allow_sensor_demo_sram,
            &format!("{stem}:{b_label}"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(summary.e_flags & EF_ARM_EABIMASK, EF_ARM_EABI_VER5);
        assert_ne!(summary.e_flags & EF_ARM_ABI_FLOAT_HARD, 0);
        assert_eq!(summary.initial_sp, CORTEX_M4F_SRAM_END);
        assert_eq!(summary.reset_vector & 1, 1);
    }

    (llvm_elf, c17_elf)
}

fn assert_cm4f_three_way_qemu_run(
    executable: &bowfin_compiler::execution::CheckedExecutable,
    entry_name: &str,
    has_trusted_profile: bool,
    (llvm_elf, c17_elf): (&std::path::Path, &std::path::Path),
    limits: bowfin_compiler::execution::ExecutionLimits,
    extra_profile_args: &[&str],
    case_label: &str,
) -> u64 {
    use bowfin_compiler::execution::{
        encode_trusted_audit_event, execute, ErrorKind, ExecutionSession,
    };

    let entry = executable.entry(entry_name).expect("entry FunctionId");
    let (interp_res, expected_live_sensors, expected_events) = if has_trusted_profile {
        let mut sess = ExecutionSession::new(executable, entry, limits).expect("ExecutionSession");
        let res = match sess.advance() {
            Ok(v) => Ok(v.clone()),
            Err(e) => Err(e.clone()),
        };
        let live = sess.live_sensors() as u32;
        let evs: Vec<(u32, u64, u32)> = sess
            .events()
            .iter()
            .copied()
            .map(|ev| {
                encode_trusted_audit_event(executable, ev)
                    .expect("approved trusted audit event tuple")
            })
            .collect();
        (res, live, evs)
    } else {
        (execute(executable, entry, limits), 0u32, Vec::new())
    };

    let llvm_rec = run_cm4f_qemu_receipt_and_plain(
        llvm_elf,
        limits,
        extra_profile_args,
        &format!("{case_label} [Direct LLVM Cortex-M4F]"),
    );
    let c17_rec = run_cm4f_qemu_receipt_and_plain(
        c17_elf,
        limits,
        extra_profile_args,
        &format!("{case_label} [Restricted C17 Cortex-M4F]"),
    );

    assert_eq!(
        llvm_rec, c17_rec,
        "{case_label}: Direct LLVM Cortex-M4F and Restricted C17 Cortex-M4F diverged under QEMU"
    );
    assert_eq!(llvm_rec.call_depth, 0);
    assert_eq!(llvm_rec.fuel_remaining + llvm_rec.fuel_spent, limits.steps);
    assert_eq!(llvm_rec.trace_call_sites.len(), llvm_rec.trace_len as usize);

    if !has_trusted_profile {
        assert!(
            llvm_rec.n2b_zeroed,
            "{case_label}: untrusted n2b slots must remain zeroed"
        );
        assert_eq!(llvm_rec.live_sensors, 0);
        assert_eq!(llvm_rec.entries_high_water, 0);
        assert!(llvm_rec.audit_events.is_empty());
    } else {
        assert!(
            !llvm_rec.n2b_zeroed,
            "{case_label}: trusted profile binds custody session"
        );
        assert_eq!(llvm_rec.live_sensors, expected_live_sensors, "{case_label}");
        assert!(!llvm_rec.audit_truncated);
        assert_eq!(llvm_rec.audit_events, expected_events, "{case_label}");
    }

    match &interp_res {
        Ok(val) => {
            assert_eq!(
                llvm_rec.status, 0,
                "{case_label}: unexpected stop {}",
                llvm_rec.rendered
            );
            assert_eq!(llvm_rec.stop_site_id, u32::MAX);
            assert_eq!(llvm_rec.trace_len, 0);
            assert!(!llvm_rec.trace_truncated);
            match executable.render_result(val, limits.rendered_output) {
                Ok(expected_text) => {
                    assert_eq!(llvm_rec.exit_code, 0);
                    assert_eq!(llvm_rec.rendered, expected_text, "{case_label}");
                    assert_eq!(llvm_rec.plain_tag, "OUT:0");
                    assert_eq!(llvm_rec.plain_body, format!("{expected_text}\n"));
                }
                Err(render_err) => {
                    let expected_err = executable
                        .render_error(&render_err, limits.rendered_output)
                        .unwrap_or_else(|_| {
                            "error: diagnostic rendering allowance exhausted [truncated]".to_owned()
                        });
                    assert_eq!(llvm_rec.exit_code, 1);
                    assert_eq!(llvm_rec.rendered, expected_err, "{case_label}");
                    assert_eq!(llvm_rec.plain_tag, "ERR:1");
                    assert_eq!(llvm_rec.plain_body, format!("{expected_err}\n"));
                }
            }
        }
        Err(interp_err) => {
            let expected_exit = if matches!(interp_err.kind, ErrorKind::Host(_)) {
                2
            } else {
                1
            };
            assert_eq!(llvm_rec.exit_code, expected_exit, "{case_label}");
            let expected_status: u32 = match &interp_err.kind {
                ErrorKind::RangeTrap { computed, .. } => {
                    let reconstructed = (((llvm_rec.trap_value_hi as u64 as u128) << 64)
                        | u128::from(llvm_rec.trap_value_lo))
                        as i128;
                    assert_eq!(
                        reconstructed, *computed,
                        "{case_label}: 128-bit range-trap witness mismatch on 32-bit Thumb-2"
                    );
                    1
                }
                ErrorKind::ConfiguredLimit("steps") => 3,
                ErrorKind::ConfiguredLimit("call depth") => 4,
                ErrorKind::ConfiguredLimit("expression depth") => 5,
                ErrorKind::ConfiguredLimit(_) => 6,
                ErrorKind::Host(_) => 7,
                ErrorKind::Integrity(_) => 8,
                other => panic!("{case_label}: unexpected interpreter error kind {other:?}"),
            };
            assert_eq!(llvm_rec.status, expected_status, "{case_label}");
            assert_eq!(
                llvm_rec.trace_len,
                interp_err.trace.len() as u32,
                "{case_label}"
            );
            assert_eq!(
                llvm_rec.trace_truncated, interp_err.trace_truncated,
                "{case_label}"
            );

            let expected_err = executable
                .render_error(interp_err, limits.rendered_output)
                .unwrap_or_else(|_| {
                    if matches!(interp_err.kind, ErrorKind::Host(_)) {
                        "error: detected host/tool failure [diagnostic truncated: rendering allowance exhausted]"
                            .to_owned()
                    } else {
                        "error: diagnostic rendering allowance exhausted [truncated]".to_owned()
                    }
                });
            assert_eq!(llvm_rec.rendered, expected_err, "{case_label}");
            assert_eq!(llvm_rec.plain_tag, format!("ERR:{expected_exit}"));
            assert_eq!(llvm_rec.plain_body, format!("{expected_err}\n"));
        }
    }

    llvm_rec.fuel_spent
}

// Verify Target #3 Phase 2 end-to-end freestanding Cortex-M4F cross-linking,
// ELF32 auditing, 82 KB sensor-demo eviction, and live qemu-system-arm 3-way
// Layer-A parity (Interpreter == Direct LLVM == Restricted C17 arm-none-eabi-gcc):
// 1. CLI bowfin build --target thumbv7em-none-eabihf --backend llvm and
//    --backend c produce compliant EABI5 hard-float Cortex-M4F .elf files with
//    zero 82 KB custody bloat and zero semihosting symbols in production outputs.
// 2. All 35 untrusted freestanding corpus examples + all 3 sensor-demo corpus
//    examples (38/38 eligible examples), all 4 Stage N1 computational roots,
//    and 32-bit two-limb 128-bit range-trap, call-depth, expression-depth, and
//    output-truncation boundaries achieve exact 3-way parity on emulated
//    Thumb-2 Cortex-M4F with hardware VFPv4-SP-D16 enabled.
#[test]
#[ignore = "requires pinned llc-18, arm-none-eabi-gcc, and qemu-system-arm; run in stage-n2-arm-cortex-m4-qemu-parity"]
fn stage_n2_cm4f_qemu_three_way_corpus_and_trap_parity() {
    use std::collections::BTreeSet;
    use std::path::Path;

    use bowfin_compiler::execution::{
        audit_arm_cortex_m4f_elf_bytes, prepare_execution, prepare_execution_with_profile,
        AdmissionLimits, ExecutionLimits, CORTEX_M4F_SRAM_END, EF_ARM_ABI_FLOAT_HARD,
        EF_ARM_EABIMASK, EF_ARM_EABI_VER5,
    };
    use bowfin_compiler::trusted::{Grants, Scenario, Selection};

    let scratch = CliScratchDir::new("stage-n2-cm4f-qemu");
    let bin = env!("CARGO_BIN_EXE_bowfin");
    let examples_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .join("examples");

    // 1. Production CLI cross-linking verification (--target thumbv7em-none-eabihf
    //    --backend llvm and --backend c, including default <stem>.elf derivation).
    let cli_bow = scratch.0.join("prod_cm4f_smoke.bow");
    fs::write(
        &cli_bow,
        "// Production CLI Cortex-M4F cross-link smoke test.\n\
         type Percent = range 0..100;\n\
         fn demo() -> Percent { return 42; }\n",
    )
    .unwrap();

    for backend in ["llvm", "c"] {
        let default_elf = scratch.0.join("prod_cm4f_smoke.elf");
        let _ = fs::remove_file(&default_elf);
        let cli_res = Command::new(bin)
            .current_dir(&scratch.0)
            .args([
                "build",
                cli_bow.to_str().unwrap(),
                "--function",
                "demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                backend,
            ])
            .output()
            .unwrap();
        assert!(
            cli_res.status.success(),
            "production CLI Cortex-M4F --backend {backend} failed:\n{}",
            String::from_utf8_lossy(&cli_res.stderr)
        );
        assert!(cli_res.stdout.is_empty());
        assert!(cli_res.stderr.is_empty());

        let prod_bytes = fs::read(&default_elf).expect("derived prod_cm4f_smoke.elf");
        let prod_sum = audit_arm_cortex_m4f_elf_bytes(
            &prod_bytes,
            false,
            &format!("prod_cm4f_smoke.elf ({backend})"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(prod_sum.e_flags & EF_ARM_EABIMASK, EF_ARM_EABI_VER5);
        assert_ne!(prod_sum.e_flags & EF_ARM_ABI_FLOAT_HARD, 0);
        assert_eq!(prod_sum.initial_sp, CORTEX_M4F_SRAM_END);
        assert_eq!(prod_sum.sram_static_bytes, 0);

        let prod_ascii = String::from_utf8_lossy(&prod_bytes);
        assert!(
            !prod_ascii.contains("bowfin_host_custody_session"),
            "production non-sensor-demo .elf must not contain bowfin_host_custody_session"
        );
        assert!(
            !prod_ascii.contains("BOWFIN-SEMIHOST"),
            "production .elf must not embed test-only QEMU semihosting framing"
        );
    }

    // 2. Verify complete filesystem census of examples/*.bow (35 untrusted + 3 sensor-demo = 38).
    assert_eq!(CM4F_ELIGIBLE_EXAMPLE_SPECS.len(), 38);
    let known_skip: BTreeSet<&str> = ["battery.bow", "battery_ok.bow", "effects.bow"]
        .into_iter()
        .collect();
    let mut disk_eligible = BTreeSet::new();
    for entry in fs::read_dir(&examples_dir).expect("read examples/") {
        let p = entry.unwrap().path();
        if p.extension().and_then(|s| s.to_str()) != Some("bow") {
            continue;
        }
        let fname = p.file_name().and_then(|s| s.to_str()).unwrap().to_owned();
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap();
        if stem.ends_with("_fail")
            || stem.ends_with("_mismatch")
            || known_skip.contains(fname.as_str())
        {
            continue;
        }
        disk_eligible.insert(fname);
    }
    let spec_names: BTreeSet<String> = CM4F_ELIGIBLE_EXAMPLE_SPECS
        .iter()
        .map(|(n, ..)| (*n).to_owned())
        .collect();
    assert_eq!(disk_eligible, spec_names);

    // 3. Live 3-way QEMU Cortex-M4F parity across all 38 eligible corpus examples
    //    (default limits, exact_fuel N, and N - 1 fuel exhaustion stop).
    let mut untrusted_count = 0usize;
    let mut trusted_count = 0usize;
    for (idx, &(file_name, direct_roots, driver_suffix, _)) in
        CM4F_ELIGIBLE_EXAMPLE_SPECS.iter().enumerate()
    {
        let source = fs::read_to_string(examples_dir.join(file_name)).unwrap();
        let is_trusted = matches!(
            file_name,
            "sensor_finish.bow" | "sentinel.bow" | "trusted_sensor.bow"
        );
        if is_trusted {
            trusted_count += 1;
        } else {
            untrusted_count += 1;
        }

        let adm_limits = if file_name == "sentinel.bow" {
            AdmissionLimits {
                tokens: 2048,
                frontend_work: 10_000_000_000_000_000,
                working_storage: 1_073_741_824,
                diagnostic_storage: 4_194_304,
                ..AdmissionLimits::default()
            }
        } else {
            AdmissionLimits::default()
        };

        // Also run direct roots on ordinary_run.bow (including trap_demo) and sentinel.bow (Warning).
        if file_name == "ordinary_run.bow" || file_name == "sentinel.bow" {
            for &root in direct_roots {
                let exec = if is_trusted {
                    let sel = Selection::sensor_demo(Scenario::Warning, Grants::ALL, &[root])
                        .unwrap()
                        .with_sensor_limit(1)
                        .unwrap();
                    prepare_execution_with_profile(&source, adm_limits, &sel).unwrap()
                } else {
                    prepare_execution(&source, adm_limits).unwrap()
                };
                let (ll_elf, c_elf) = build_cm4f_qemu_pair(
                    &exec,
                    root,
                    &scratch.0,
                    &format!("direct_{idx}_{root}"),
                    is_trusted,
                );
                let profile_args: &[&str] = if file_name == "sentinel.bow" {
                    &["--scenario", "warning", "--sensor-limit", "1"]
                } else {
                    &[]
                };
                let spent = assert_cm4f_three_way_qemu_run(
                    &exec,
                    root,
                    is_trusted,
                    (&ll_elf, &c_elf),
                    ExecutionLimits::default(),
                    profile_args,
                    &format!("{file_name}::{root} [default]"),
                );
                let _ = assert_cm4f_three_way_qemu_run(
                    &exec,
                    root,
                    is_trusted,
                    (&ll_elf, &c_elf),
                    ExecutionLimits {
                        steps: spent,
                        ..ExecutionLimits::default()
                    },
                    profile_args,
                    &format!("{file_name}::{root} [exact_fuel={spent}]"),
                );
                if spent > 1 {
                    let _ = assert_cm4f_three_way_qemu_run(
                        &exec,
                        root,
                        is_trusted,
                        (&ll_elf, &c_elf),
                        ExecutionLimits {
                            steps: spent - 1,
                            ..ExecutionLimits::default()
                        },
                        profile_args,
                        &format!("{file_name}::{root} [fuel_minus_1]"),
                    );
                }
            }
        }

        let wrapped = format!("{source}\n{driver_suffix}\n");
        let exec = if is_trusted {
            let mut sel =
                Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["__n2a_driver"]).unwrap();
            if file_name == "sentinel.bow" {
                sel = sel.with_sensor_limit(1).unwrap();
            }
            prepare_execution_with_profile(&wrapped, adm_limits, &sel).unwrap()
        } else {
            prepare_execution(&wrapped, adm_limits).unwrap()
        };
        let (ll_elf, c_elf) = build_cm4f_qemu_pair(
            &exec,
            "__n2a_driver",
            &scratch.0,
            &format!("corpus_{idx}"),
            is_trusted,
        );
        let spent = assert_cm4f_three_way_qemu_run(
            &exec,
            "__n2a_driver",
            is_trusted,
            (&ll_elf, &c_elf),
            ExecutionLimits::default(),
            &[],
            &format!("{file_name}::__n2a_driver [default]"),
        );
        let _ = assert_cm4f_three_way_qemu_run(
            &exec,
            "__n2a_driver",
            is_trusted,
            (&ll_elf, &c_elf),
            ExecutionLimits {
                steps: spent,
                ..ExecutionLimits::default()
            },
            &[],
            &format!("{file_name}::__n2a_driver [exact_fuel={spent}]"),
        );
        if spent > 1 {
            let _ = assert_cm4f_three_way_qemu_run(
                &exec,
                "__n2a_driver",
                is_trusted,
                (&ll_elf, &c_elf),
                ExecutionLimits {
                    steps: spent - 1,
                    ..ExecutionLimits::default()
                },
                &[],
                &format!("{file_name}::__n2a_driver [fuel_minus_1]"),
            );
        }
    }
    assert_eq!(untrusted_count, 35);
    assert_eq!(trusted_count, 3);

    // 4. Stage N1 4-root computational fixture (compute, trap, short, wide_trap).
    let stage_n1_src = include_str!("bed_038_n1_data/computational.bow");
    let stage_n1_exec = prepare_execution(stage_n1_src, AdmissionLimits::default()).unwrap();
    for root in ["compute", "trap", "short", "wide_trap"] {
        let (ll_elf, c_elf) = build_cm4f_qemu_pair(
            &stage_n1_exec,
            root,
            &scratch.0,
            &format!("stage_n1_{root}"),
            false,
        );
        let spent = assert_cm4f_three_way_qemu_run(
            &stage_n1_exec,
            root,
            false,
            (&ll_elf, &c_elf),
            ExecutionLimits::default(),
            &[],
            &format!("stage_n1::{root} [default]"),
        );
        if spent > 1 {
            let _ = assert_cm4f_three_way_qemu_run(
                &stage_n1_exec,
                root,
                false,
                (&ll_elf, &c_elf),
                ExecutionLimits {
                    steps: spent - 1,
                    ..ExecutionLimits::default()
                },
                &[],
                &format!("stage_n1::{root} [fuel_minus_1]"),
            );
        }
    }

    // 5. 32-bit ARM two-limb 128-bit range-trap extremes, call-depth + trace
    //    truncation, expression-depth, and rendered-output truncation boundaries.
    let extremes_src =
        "// 32-bit Cortex-M4F 128-bit range-math, depth, and output-limit fixture.\n\
        type Full64 = range -9223372036854775808..9223372036854775807;\n\
        type Narrow = range -100..100;\n\
        fn mk_narrow(v: Narrow) -> Narrow { return v; }\n\
        fn mk_full(v: Full64) -> Full64 { return v; }\n\
        fn max_i64() -> Full64 { return mk_full(9223372036854775807); }\n\
        fn min_i64() -> Full64 { return mk_full(-9223372036854775807) - 1; }\n\
        fn ok_extremes() -> Narrow {\n\
            let hi = max_i64();\n\
            let lo = min_i64();\n\
            if (hi + lo) == -1 {\n\
                return mk_narrow(42) - 2;\n\
            }\n\
            return mk_narrow(0);\n\
        }\n\
        fn trap_max_plus_max() -> Full64 { return max_i64() + max_i64(); }\n\
        fn trap_min_plus_min() -> Full64 { return min_i64() + min_i64(); }\n\
        fn trap_min_sub_max() -> Full64 { return min_i64() - max_i64(); }\n\
        fn trap_max_sub_min() -> Full64 { return max_i64() - min_i64(); }\n\
        fn deep_d(v: Narrow) -> Narrow { return v + 10; }\n\
        fn deep_c(v: Narrow) -> Narrow { return deep_d(v); }\n\
        fn deep_b(v: Narrow) -> Narrow { return deep_c(v); }\n\
        fn deep_a() -> Narrow { return deep_b(mk_narrow(95)); }\n\
        fn expr_nest() -> Narrow {\n\
            let a = mk_narrow(1);\n\
            let b = mk_narrow(2);\n\
            return (((a + b) + (a + b)) + ((a + b) + (a + b)));\n\
        }\n";
    let extremes_exec = prepare_execution(extremes_src, AdmissionLimits::default()).unwrap();

    for root in [
        "ok_extremes",
        "trap_max_plus_max",
        "trap_min_plus_min",
        "trap_min_sub_max",
        "trap_max_sub_min",
    ] {
        let (ll_elf, c_elf) = build_cm4f_qemu_pair(
            &extremes_exec,
            root,
            &scratch.0,
            &format!("ext_{root}"),
            false,
        );
        let _ = assert_cm4f_three_way_qemu_run(
            &extremes_exec,
            root,
            false,
            (&ll_elf, &c_elf),
            ExecutionLimits::default(),
            &[],
            &format!("extremes::{root}"),
        );
    }

    // Call-depth exhaustion, trace truncation, and rendered-output truncation on deep_a.
    let (deep_ll, deep_c) =
        build_cm4f_qemu_pair(&extremes_exec, "deep_a", &scratch.0, "ext_deep_a", false);
    for custom_limits in [
        ExecutionLimits {
            trace_depth: 2,
            ..ExecutionLimits::default()
        },
        ExecutionLimits {
            call_depth: 3,
            trace_depth: 2,
            ..ExecutionLimits::default()
        },
        ExecutionLimits {
            rendered_output: 40,
            ..ExecutionLimits::default()
        },
        ExecutionLimits {
            rendered_output: 10,
            ..ExecutionLimits::default()
        },
    ] {
        let _ = assert_cm4f_three_way_qemu_run(
            &extremes_exec,
            "deep_a",
            false,
            (&deep_ll, &deep_c),
            custom_limits,
            &[],
            &format!("extremes::deep_a [{custom_limits:?}]"),
        );
    }

    // Expression-depth exhaustion boundary on expr_nest.
    let (expr_ll, expr_c) = build_cm4f_qemu_pair(
        &extremes_exec,
        "expr_nest",
        &scratch.0,
        "ext_expr_nest",
        false,
    );
    for depth in [2usize, 4, 8] {
        let _ = assert_cm4f_three_way_qemu_run(
            &extremes_exec,
            "expr_nest",
            false,
            (&expr_ll, &expr_c),
            ExecutionLimits {
                expression_depth: depth,
                ..ExecutionLimits::default()
            },
            &[],
            &format!("extremes::expr_nest [expr_depth={depth}]"),
        );
    }
}

// Verify PR #264 adversarial review repairs [F-264-01], [F-264-02], and [F-264-03]
// end-to-end against live llc-18, arm-none-eabi-gcc, Host GNU gcc, and
// qemu-system-arm:
// 1. [F-264-01] A valid recursive Bowfin program within standard CLI admission
//    and execution limits (--max-identifier-bytes 256, --max-call-depth 128,
//    --max-trace-depth 64, default 65,536-byte rendered-output budget) that
//    triggers a > 16,384-byte named-range trap diagnostic executes across
//    Reference Interpreter (in-process and bowfin run CLI), Linux Hosted Native
//    (Direct LLVM and Restricted C17), and Cortex-M4F QEMU (Direct LLVM and
//    Restricted C17, plain stream and --machine-receipt), exiting with status 1
//    and byte-identical diagnostic text across all engines.
// 2. [F-264-01] Requesting --rendered-output 100000 on the freestanding QEMU
//    harness (valid limit <= 1,048,576 exceeding the 65,540-byte static slice)
//    fails closed with BOWFIN_RENDER_HOST (ERR:2 / RECEIPT:2) rather than ERR:1.
// 3. [F-264-02] & [F-264-03] Authentic arm-none-eabi-gcc objects compiled with
//    -mfloat-abi=soft or -mfloat-abi=softfp and authentic stripped ARM ELF
//    objects/executables fail closed in audit_arm_elf_object_bytes and
//    audit_arm_cortex_m4f_elf_bytes.
#[test]
#[ignore = "requires pinned llc-18, arm-none-eabi-gcc, and qemu-system-arm; run in stage-n2-arm-cortex-m4-qemu-parity"]
fn stage_n2_cm4f_f264_over_16k_diagnostic_three_way_and_toolchain_audits() {
    use bowfin_compiler::execution::{
        audit_arm_cortex_m4f_elf_bytes, audit_arm_elf_object_bytes, prepare_execution,
        AdmissionLimits, ExecutionLimits,
    };

    let scratch = CliScratchDir::new("stage-n2-cm4f-f264");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    // 1. Construct a valid recursive Bowfin program with a 256-byte function
    //    identifier whose 64-frame call trace produces a > 16,384-byte range-trap
    //    diagnostic well within the default 65,536-byte rendered-output budget.
    let long_fn = format!("deep_range_trap_trace_{}", "x".repeat(234));
    assert_eq!(long_fn.len(), 256);
    let bow_source = format!(
        "// Recursive >16 KiB range-trap diagnostic parity fixture.\n\
         type Step = range 0..100;\n\
         fn {long_fn}(n: Step) -> Step {{\n\
             if n == 0 {{\n\
                 return n - 1;\n\
             }}\n\
             return {long_fn}(n - 1);\n\
         }}\n\
         fn trigger_large_diag() -> Step {{\n\
             return {long_fn}(70);\n\
         }}\n"
    );
    let bow_path = scratch.0.join("large_trap_diag.bow");
    fs::write(&bow_path, &bow_source).unwrap();

    let adm_limits = AdmissionLimits {
        identifier_bytes: 256,
        ..AdmissionLimits::default()
    };
    let exec_limits = ExecutionLimits {
        call_depth: 128,
        trace_depth: 64,
        ..ExecutionLimits::default()
    };
    let checked_exec = prepare_execution(&bow_source, adm_limits).unwrap();

    // 1a. Build Cortex-M4F QEMU Direct LLVM & Restricted C17 ELFs and assert 3-way
    //     in-process interpreter vs QEMU parity (plain stream + --machine-receipt).
    let (cm4f_llvm_elf, cm4f_c17_elf) = build_cm4f_qemu_pair(
        &checked_exec,
        "trigger_large_diag",
        &scratch.0,
        "f264_large_diag",
        false,
    );
    let _ = assert_cm4f_three_way_qemu_run(
        &checked_exec,
        "trigger_large_diag",
        false,
        (&cm4f_llvm_elf, &cm4f_c17_elf),
        exec_limits,
        &[],
        "f264_large_diag::trigger_large_diag",
    );

    // 1b. Run bowfin run CLI (Reference Interpreter), Linux Hosted Native
    //     (--backend llvm and --backend c), and Cortex-M4F QEMU, asserting exit
    //     code 1 and byte-identical > 16,384-byte stderr diagnostic text.
    let interp_cli = Command::new(bin)
        .args([
            "run",
            bow_path.to_str().unwrap(),
            "--function",
            "trigger_large_diag",
            "--max-identifier-bytes",
            "256",
            "--max-call-depth",
            "128",
            "--max-trace-depth",
            "64",
        ])
        .output()
        .unwrap();
    assert_eq!(interp_cli.status.code(), Some(1));
    assert!(interp_cli.stdout.is_empty());
    let expected_diag = String::from_utf8(interp_cli.stderr).expect("UTF-8 interpreter stderr");
    assert!(
        expected_diag.len() > 16_384 && expected_diag.len() < 65_536,
        "expected diagnostic between 16,385 and 65,535 bytes, got {} bytes",
        expected_diag.len()
    );
    assert!(expected_diag.contains("named-range trap: Step, inclusive 0..100, computed -1"));
    assert!(expected_diag.contains("[call trace truncated]"));
    assert!(!expected_diag.as_bytes().contains(&0x60));

    let qemu_plain = run_cm4f_qemu_receipt_and_plain(
        &cm4f_llvm_elf,
        exec_limits,
        &[],
        "f264_large_diag [QEMU plain check]",
    );
    assert_eq!(qemu_plain.exit_code, 1);
    assert_eq!(qemu_plain.plain_tag, "ERR:1");
    assert_eq!(qemu_plain.plain_body, expected_diag);

    for host_backend in ["llvm", "c"] {
        let host_exe = scratch.0.join(format!("host_large_diag_{host_backend}"));
        let build_host = Command::new(bin)
            .args([
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "trigger_large_diag",
                "--experimental-native",
                "--backend",
                host_backend,
                "--max-identifier-bytes",
                "256",
                "-o",
                host_exe.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            build_host.status.success(),
            "Linux hosted build ({host_backend}) failed:
{}",
            String::from_utf8_lossy(&build_host.stderr)
        );
        let host_run = Command::new(&host_exe)
            .args(["--call-depth", "128", "--trace-depth", "64"])
            .output()
            .unwrap();
        assert_eq!(host_run.status.code(), Some(1));
        assert!(host_run.stdout.is_empty());
        let host_stderr = String::from_utf8(host_run.stderr).expect("UTF-8 host stderr");
        assert_eq!(
            host_stderr, expected_diag,
            "Linux hosted native ({host_backend}) diagnostic diverged from Interpreter & Cortex-M4F QEMU"
        );
    }

    // 2. [F-264-01] Verify --rendered-output 100000 (exceeding the 65,540-byte
    //    static QEMU slice while within 1,048,576 max budget) reports ERR:2
    //    (BOWFIN_RENDER_HOST) rather than misreporting ERR:1.
    let (over_tag, over_body) = invoke_qemu_semihosted_cm4f(
        &cm4f_c17_elf,
        &["--rendered-output".to_owned(), "100000".to_owned()],
        "over_cap_host",
    );
    assert_eq!(over_tag, "ERR:2");
    assert_eq!(
        over_body,
        "error: detected host/tool failure: render allocation [diagnostic unavailable]
"
    );

    // 3. [F-264-02] & [F-264-03] Compile authentic soft, softfp, and stripped ARM
    //    artifacts with arm-none-eabi-gcc / arm-none-eabi-strip and verify they fail closed.
    let probe_c = scratch.0.join("abi_probe.c");
    fs::write(
        &probe_c,
        "float add_f32(float a, float b) { return a + b; }
",
    )
    .unwrap();

    let soft_o = scratch.0.join("probe_soft.o");
    let soft_status = Command::new("arm-none-eabi-gcc")
        .args([
            "-c",
            "-mthumb",
            "-mcpu=cortex-m4",
            "-mfloat-abi=soft",
            probe_c.to_str().unwrap(),
            "-o",
            soft_o.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(soft_status.success());
    let soft_err = audit_arm_elf_object_bytes(&fs::read(&soft_o).unwrap(), "probe_soft.o")
        .expect_err("authentic -mfloat-abi=soft object must fail closed");
    assert!(soft_err.contains(".ARM.attributes"), "{soft_err}");

    let softfp_o = scratch.0.join("probe_softfp.o");
    let softfp_status = Command::new("arm-none-eabi-gcc")
        .args([
            "-c",
            "-mthumb",
            "-mcpu=cortex-m4",
            "-mfloat-abi=softfp",
            "-mfpu=fpv4-sp-d16",
            probe_c.to_str().unwrap(),
            "-o",
            softfp_o.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(softfp_status.success());
    let softfp_err = audit_arm_elf_object_bytes(&fs::read(&softfp_o).unwrap(), "probe_softfp.o")
        .expect_err("authentic -mfloat-abi=softfp object must fail closed");
    assert!(softfp_err.contains("Tag_ABI_VFP_args"), "{softfp_err}");

    let hard_o = scratch.0.join("probe_hard.o");
    let hard_status = Command::new("arm-none-eabi-gcc")
        .args([
            "-c",
            "-mthumb",
            "-mcpu=cortex-m4",
            "-mfloat-abi=hard",
            "-mfpu=fpv4-sp-d16",
            probe_c.to_str().unwrap(),
            "-o",
            hard_o.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(hard_status.success());
    audit_arm_elf_object_bytes(&fs::read(&hard_o).unwrap(), "probe_hard.o")
        .expect("authentic -mfloat-abi=hard object must pass");

    // Strip SHT_SYMTAB from probe_hard.o and a production Cortex-M4F .elf via
    // arm-none-eabi-strip --strip-all and confirm both fail closed.
    let stripped_o = scratch.0.join("probe_hard_stripped.o");
    fs::copy(&hard_o, &stripped_o).unwrap();
    let strip_o_st = Command::new("arm-none-eabi-strip")
        .args(["--strip-all", stripped_o.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(strip_o_st.success());
    assert!(
        audit_arm_elf_object_bytes(&fs::read(&stripped_o).unwrap(), "stripped.o")
            .unwrap_err()
            .contains("SHT_SYMTAB")
    );

    let prod_elf = scratch.0.join("prod_for_strip.elf");
    let prod_build = Command::new(bin)
        .args([
            "build",
            bow_path.to_str().unwrap(),
            "--function",
            "trigger_large_diag",
            "--experimental-native",
            "--target",
            "thumbv7em-none-eabihf",
            "--backend",
            "llvm",
            "--max-identifier-bytes",
            "256",
            "-o",
            prod_elf.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(prod_build.status.success());
    audit_arm_cortex_m4f_elf_bytes(&fs::read(&prod_elf).unwrap(), false, "prod_unstripped.elf")
        .expect("unstripped production Cortex-M4F ELF must pass");
    let strip_elf_st = Command::new("arm-none-eabi-strip")
        .args(["--strip-all", prod_elf.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(strip_elf_st.success());
    assert!(audit_arm_cortex_m4f_elf_bytes(
        &fs::read(&prod_elf).unwrap(),
        false,
        "prod_stripped.elf"
    )
    .unwrap_err()
    .contains("SHT_SYMTAB"));
}

// Verify Target #3 Phase 3 CLI flags (--flash-origin, --flash-size,
// --sram-origin, --sram-size, --bin-out, --uf2-out, --uf2-family, and
// --print-sha3), offline SHA3-256 checksum reporting, default empty stdout
// preservation, and fail-closed exit-code-2 validation across non-freestanding
// targets, offline emission modes, invalid alignments, and path collisions.
#[test]
fn target_3_phase3_cli_firmware_flags_sha3_receipts_and_fail_closed_validation() {
    use bowfin_compiler::hash::sha3_256_hex;

    let scratch = CliScratchDir::new("target-3-phase3-cli");
    let bin = env!("CARGO_BIN_EXE_bowfin");
    let bow_path = scratch.0.join("phase3_cli_demo.bow");
    fs::write(
        &bow_path,
        "// Target #3 Phase 3 CLI validation fixture.\n\
         type Percent = range 0..100;\n\
         fn entry_demo() -> Percent { return 73; }\n",
    )
    .unwrap();

    // 1. Offline --emit-llvm and --emit-c with --print-sha3 print exact 64-char
    //    lowercase SHA3-256 checksum lines, while omitting --print-sha3 keeps
    //    stdout completely empty.
    let ll_out = scratch.0.join("phase3_demo.ll");
    let emit_ll = Command::new(bin)
        .args([
            "build",
            bow_path.to_str().unwrap(),
            "--function",
            "entry_demo",
            "--experimental-native",
            "--target",
            "thumbv7em-none-eabihf",
            "--emit-llvm",
            ll_out.to_str().unwrap(),
            "--print-sha3",
        ])
        .output()
        .unwrap();
    assert!(
        emit_ll.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&emit_ll.stderr)
    );
    assert!(emit_ll.stderr.is_empty());
    let expected_ll_sha3 = sha3_256_hex(&fs::read(&ll_out).unwrap());
    assert_eq!(
        String::from_utf8_lossy(&emit_ll.stdout),
        format!("{expected_ll_sha3}  {}\n", ll_out.display())
    );

    let c_out = scratch.0.join("phase3_demo.c");
    let emit_c_quiet = Command::new(bin)
        .args([
            "build",
            bow_path.to_str().unwrap(),
            "--function",
            "entry_demo",
            "--experimental-native",
            "--target",
            "thumbv7em-none-eabihf",
            "--emit-c",
            c_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(emit_c_quiet.status.success());
    assert!(emit_c_quiet.stdout.is_empty());
    assert!(emit_c_quiet.stderr.is_empty());

    // 2. Fail-closed CLI rejections (exit code 2, zero backticks, zero output files).
    let never_out = scratch.0.join("never_materialized.out");
    let never_bin = scratch.0.join("never_materialized.bin");
    let never_uf2 = scratch.0.join("never_materialized.uf2");

    let invalid_invocations: &[(&str, &[&str])] = &[
        (
            "firmware flags on Linux hosted target",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004000",
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "bin-out on Windows hosted target",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "x86_64-pc-windows-gnu",
                "--backend",
                "llvm",
                "--bin-out",
                never_bin.to_str().unwrap(),
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "memory-map flag with --emit-llvm",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--emit-llvm",
                never_out.to_str().unwrap(),
                "--flash-origin",
                "0x00004000",
            ],
        ),
        (
            "uf2-out with --emit-c",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--emit-c",
                never_out.to_str().unwrap(),
                "--uf2-out",
                never_uf2.to_str().unwrap(),
            ],
        ),
        (
            "uf2-family without uf2-out",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--uf2-family",
                "0x55114460",
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "zero uf2-family ID",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--uf2-out",
                never_uf2.to_str().unwrap(),
                "--uf2-family",
                "0x0",
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "non-128-byte-aligned VTOR flash-origin",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004004",
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "non-256-byte-aligned flash-origin with uf2-out",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004080",
                "--uf2-out",
                never_uf2.to_str().unwrap(),
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "sram-size below 8 KiB stack reserve",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--sram-size",
                "4096",
                "-o",
                never_out.to_str().unwrap(),
            ],
        ),
        (
            "colliding bin-out and uf2-out paths",
            &[
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "-o",
                never_out.to_str().unwrap(),
                "--bin-out",
                never_bin.to_str().unwrap(),
                "--uf2-out",
                never_bin.to_str().unwrap(),
            ],
        ),
    ];

    for &(case_name, argv) in invalid_invocations {
        let out = Command::new(bin).args(argv).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "{case_name} must exit with code 2, got {:?} (stderr: {})",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty(), "{case_name} unexpected stdout");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("error: "),
            "{case_name} missing error prefix: {stderr}"
        );
        assert!(
            !stderr.as_bytes().contains(&0x60),
            "{case_name} emitted Markdown backtick: {stderr}"
        );
        assert!(!never_out.exists(), "{case_name} leaked primary output");
        assert!(!never_bin.exists(), "{case_name} leaked .bin output");
        assert!(!never_uf2.exists(), "{case_name} leaked .uf2 output");
    }
}

// Verify PR #265 adversarial review repairs [F-265-01] and [F-265-04] through
// the public bowfin build CLI:
// 1. [F-265-01] Clean-build invocations with non-existent colliding path
//    aliases (such as -o fw.elf --bin-out ./fw.elf --print-sha3,
//    --bin-out fw.bin --uf2-out ./fw.bin --print-sha3, sub/../ aliases across
//    source/-o/--bin-out/--uf2-out, and symlinked parent directories) exit 2
//    with zero output files written and zero stdout.
// 2. [F-265-04] Multi-artifact firmware builds whose companion --bin-out or
//    --uf2-out points into a missing parent directory exit 2 and roll back all
//    staged sibling temporary files so zero partial .elf or .bin artifacts
//    materialize on disk.
#[test]
fn f265_cli_rejects_nonexistent_path_aliases_and_rolls_back_missing_parent_multi_outputs() {
    let scratch = CliScratchDir::new("f265-cli-collisions-and-staging");
    let bin = env!("CARGO_BIN_EXE_bowfin");
    let work_dir = scratch.0.join("clean_work");
    fs::create_dir_all(work_dir.join("sub")).unwrap();

    let bow_path = work_dir.join("demo.bow");
    fs::write(
        &bow_path,
        "// PR #265 CLI collision and atomic multi-output staging fixture.\n\
         type Percent = range 0..100;\n\
         fn entry_demo() -> Percent { return 73; }\n",
    )
    .unwrap();

    let collision_cases: &[(&str, &[&str])] = &[
        (
            "clean-build -o fw.elf vs --bin-out ./fw.elf with --print-sha3",
            &[
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "-o",
                "fw.elf",
                "--bin-out",
                "./fw.elf",
                "--print-sha3",
            ],
        ),
        (
            "clean-build --bin-out fw.bin vs --uf2-out ./fw.bin with --print-sha3",
            &[
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "llvm",
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "-o",
                "clean.elf",
                "--bin-out",
                "fw.bin",
                "--uf2-out",
                "./fw.bin",
                "--uf2-family",
                "0x55114460",
                "--print-sha3",
            ],
        ),
        (
            "clean-build -o fw.elf vs --uf2-out sub/../fw.elf",
            &[
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "-o",
                "fw.elf",
                "--uf2-out",
                "sub/../fw.elf",
                "--uf2-family",
                "0x55114460",
            ],
        ),
        (
            "source demo.bow vs --emit-c sub/../demo.bow",
            &[
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--emit-c",
                "sub/../demo.bow",
            ],
        ),
        (
            "source ./demo.bow vs --bin-out sub/../demo.bow",
            &[
                "build",
                "./demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "-o",
                "fw.elf",
                "--bin-out",
                "sub/../demo.bow",
            ],
        ),
        (
            "source demo.bow vs --uf2-out ./demo.bow",
            &[
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "-o",
                "fw.elf",
                "--uf2-out",
                "./demo.bow",
            ],
        ),
    ];

    for &(case_name, argv) in collision_cases {
        let out = Command::new(bin)
            .current_dir(&work_dir)
            .args(argv)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "{case_name} must exit 2, got {:?} (stderr: {})",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty(), "{case_name} emitted stdout");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("collides"), "{case_name}: {stderr}");
        assert!(!stderr.as_bytes().contains(&0x60), "{case_name}: {stderr}");
        assert!(!work_dir.join("fw.elf").exists());
        assert!(!work_dir.join("clean.elf").exists());
        assert!(!work_dir.join("fw.bin").exists());
    }

    #[cfg(unix)]
    {
        use bowfin_compiler::execution::{EF_ARM_ABI_FLOAT_HARD, EF_ARM_EABI_VER5};
        use std::os::unix::fs::{symlink, PermissionsExt};

        let real_dir = work_dir.join("real_out");
        let link_dir = work_dir.join("link_out");
        fs::create_dir(&real_dir).unwrap();
        symlink(&real_dir, &link_dir).unwrap();

        let sym_out = Command::new(bin)
            .current_dir(&work_dir)
            .args([
                "build",
                "demo.bow",
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "-o",
                "real_out/fw.elf",
                "--bin-out",
                "link_out/fw.elf",
                "--print-sha3",
            ])
            .output()
            .unwrap();
        assert_eq!(sym_out.status.code(), Some(2));
        assert!(sym_out.stdout.is_empty());
        assert!(!real_dir.join("fw.elf").exists());

        // [F-265-04] End-to-end CLI invocation with a mock arm-none-eabi-gcc
        // producing a valid 0x0000_4000 ELF: when --uf2-out or --bin-out targets
        // a missing parent directory, bowfin build exits 2 and leaves zero
        // newly created .elf or .bin files on disk.
        let mock_dir = scratch.0.join("mock_f265_04");
        fs::create_dir(&mock_dir).unwrap();

        let push_u16 = |b: &mut Vec<u8>, v: u16| b.extend_from_slice(&v.to_le_bytes());
        let push_u32 = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());

        // Minimal compliant relocatable ARM EABI5 hard-float object (.o).
        let mut obj = Vec::new();
        let shstr = b"\0.text\0.symtab\0.strtab\0.ARM.attributes\0.shstrtab\0";
        let strtab = b"\0bowfin_fn_0\0";
        let mut symtab = vec![0u8; 16];
        push_u32(&mut symtab, 1);
        push_u32(&mut symtab, 1);
        push_u32(&mut symtab, 4);
        symtab.extend_from_slice(&[0x12, 0]);
        push_u16(&mut symtab, 1);
        let attrs: &[u8] = &[
            0x41, 21, 0, 0, 0, b'a', b'e', b'a', b'b', b'i', 0, 1, 11, 0, 0, 0, 6, 13, 9, 2, 10, 6,
            28, 1,
        ];
        let text_bytes: &[u8] = &[0x70, 0x47, 0x00, 0xBF];
        let text_off = 52usize;
        let sym_off = text_off + text_bytes.len();
        let str_off = sym_off + symtab.len();
        let attr_off = str_off + strtab.len();
        let shstr_off = attr_off + attrs.len();
        let shoff = shstr_off + shstr.len();
        obj.extend_from_slice(&[0x7F, b'E', b'L', b'F', 1, 1, 1]);
        obj.extend_from_slice(&[0u8; 9]);
        push_u16(&mut obj, 1);
        push_u16(&mut obj, 40);
        push_u32(&mut obj, 1);
        push_u32(&mut obj, 0);
        push_u32(&mut obj, 0);
        push_u32(&mut obj, u32::try_from(shoff).unwrap());
        push_u32(&mut obj, EF_ARM_EABI_VER5);
        push_u16(&mut obj, 52);
        push_u16(&mut obj, 0);
        push_u16(&mut obj, 0);
        push_u16(&mut obj, 40);
        push_u16(&mut obj, 6);
        push_u16(&mut obj, 5);
        obj.extend_from_slice(text_bytes);
        obj.extend_from_slice(&symtab);
        obj.extend_from_slice(strtab);
        obj.extend_from_slice(attrs);
        obj.extend_from_slice(shstr);
        obj.extend_from_slice(&[0u8; 40]);
        let push_sh = |b: &mut Vec<u8>,
                       n: u32,
                       t: u32,
                       f: u32,
                       a: u32,
                       o: usize,
                       s: usize,
                       l: u32,
                       es: u32| {
            push_u32(b, n);
            push_u32(b, t);
            push_u32(b, f);
            push_u32(b, a);
            push_u32(b, u32::try_from(o).unwrap());
            push_u32(b, u32::try_from(s).unwrap());
            push_u32(b, l);
            push_u32(b, 0);
            push_u32(b, 4);
            push_u32(b, es);
        };
        push_sh(&mut obj, 1, 1, 6, 0, text_off, text_bytes.len(), 0, 0);
        push_sh(&mut obj, 7, 2, 0, 0, sym_off, symtab.len(), 3, 16);
        push_sh(&mut obj, 15, 3, 0, 0, str_off, strtab.len(), 0, 0);
        push_sh(&mut obj, 23, 0x7000_0003, 0, 0, attr_off, attrs.len(), 0, 0);
        push_sh(&mut obj, 39, 3, 0, 0, shstr_off, shstr.len(), 0, 0);

        // Minimal compliant linked 0x0000_4000 Cortex-M4F executable (.elf).
        let mut elf = Vec::new();
        let e_shstr = b"\0.isr_vector\0.text\0.symtab\0.strtab\0.shstrtab\0";
        let e_str = b"\0Reset_Handler\0bowfin_v2_module_meta\0";
        let mut e_sym = vec![0u8; 16];
        for &noff in &[1u32, 15u32] {
            push_u32(&mut e_sym, noff);
            push_u32(&mut e_sym, 0x0000_4041);
            push_u32(&mut e_sym, 4);
            e_sym.extend_from_slice(&[0x12, 0]);
            push_u16(&mut e_sym, 2);
        }
        let e_text: &[u8] = &[0x70, 0x47, 0x00, 0xBF, 0x30, 0xBF, 0xFE, 0xE7];
        let isr_off = 52 + 32;
        let e_text_off = isr_off + 64;
        let e_sym_off = e_text_off + e_text.len();
        let e_str_off = e_sym_off + e_sym.len();
        let e_shstr_off = e_str_off + e_str.len();
        let e_shoff = e_shstr_off + e_shstr.len();
        elf.extend_from_slice(&[0x7F, b'E', b'L', b'F', 1, 1, 1]);
        elf.extend_from_slice(&[0u8; 9]);
        push_u16(&mut elf, 2);
        push_u16(&mut elf, 40);
        push_u32(&mut elf, 1);
        push_u32(&mut elf, 0x0000_4041);
        push_u32(&mut elf, 52);
        push_u32(&mut elf, u32::try_from(e_shoff).unwrap());
        push_u32(&mut elf, EF_ARM_EABI_VER5 | EF_ARM_ABI_FLOAT_HARD);
        push_u16(&mut elf, 52);
        push_u16(&mut elf, 32);
        push_u16(&mut elf, 1);
        push_u16(&mut elf, 40);
        push_u16(&mut elf, 6);
        push_u16(&mut elf, 5);
        push_u32(&mut elf, 1);
        push_u32(&mut elf, u32::try_from(isr_off).unwrap());
        push_u32(&mut elf, 0x0000_4000);
        push_u32(&mut elf, 0x0000_4000);
        push_u32(&mut elf, 72);
        push_u32(&mut elf, 72);
        push_u32(&mut elf, 5);
        push_u32(&mut elf, 0x1000);
        push_u32(&mut elf, 0x2003_0000);
        push_u32(&mut elf, 0x0000_4041);
        for slot in 2..16 {
            let v = if matches!(slot, 7..=10 | 13) {
                0u32
            } else {
                0x0000_4045u32
            };
            push_u32(&mut elf, v);
        }
        elf.extend_from_slice(e_text);
        elf.extend_from_slice(&e_sym);
        elf.extend_from_slice(e_str);
        elf.extend_from_slice(e_shstr);
        elf.extend_from_slice(&[0u8; 40]);
        push_sh(&mut elf, 1, 1, 2, 0x0000_4000, isr_off, 64, 0, 0);
        push_sh(
            &mut elf,
            13,
            1,
            6,
            0x0000_4040,
            e_text_off,
            e_text.len(),
            0,
            0,
        );
        push_sh(&mut elf, 19, 2, 0, 0, e_sym_off, e_sym.len(), 4, 16);
        push_sh(&mut elf, 27, 3, 0, 0, e_str_off, e_str.len(), 0, 0);
        push_sh(&mut elf, 35, 3, 0, 0, e_shstr_off, e_shstr.len(), 0, 0);

        let obj_path = mock_dir.join("good.o");
        let elf_path = mock_dir.join("good_4k.elf");
        let mock_gcc = mock_dir.join("mock-arm-gcc");
        fs::write(&obj_path, &obj).unwrap();
        fs::write(&elf_path, &elf).unwrap();
        let script = format!(
            "#!/bin/sh\n\
             if [ \"$1\" = \"-v\" ]; then echo 'gcc version 13.2.1 (Arm GNU Toolchain)'; exit 0; fi\n\
             for a in \"$@\"; do if [ \"$a\" = \"-dM\" ]; then\n\
               echo '#define __GNUC__ 13'; echo '#define __ARM_ARCH_7EM__ 1';\n\
               echo '#define __thumb2__ 1'; echo '#define __ARM_PCS_VFP 1'; exit 0; fi; done\n\
             is_c=0; out=''; prev=''\n\
             for a in \"$@\"; do\n\
               if [ \"$a\" = \"-c\" ]; then is_c=1; fi\n\
               if [ \"$prev\" = \"-o\" ]; then out=\"$a\"; fi\n\
               prev=\"$a\"\n\
             done\n\
             if [ \"$is_c\" = \"1\" ]; then cp '{}' \"$out\"; else cp '{}' \"$out\"; fi\n",
            obj_path.display(),
            elf_path.display()
        );
        fs::write(&mock_gcc, script).unwrap();
        fs::set_permissions(&mock_gcc, fs::Permissions::from_mode(0o755)).unwrap();

        let atomic_probe_dir = scratch.0.join("cli_atomic_probe");
        fs::create_dir(&atomic_probe_dir).unwrap();
        let partial_elf = atomic_probe_dir.join("partial.elf");
        let partial_bin = atomic_probe_dir.join("partial.bin");
        let missing_uf2 = atomic_probe_dir.join("missing_parent_dir").join("fw.uf2");

        let fail_uf2 = Command::new(bin)
            .args([
                "build",
                bow_path.to_str().unwrap(),
                "--function",
                "entry_demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--gcc",
                mock_gcc.to_str().unwrap(),
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "-o",
                partial_elf.to_str().unwrap(),
                "--bin-out",
                partial_bin.to_str().unwrap(),
                "--uf2-out",
                missing_uf2.to_str().unwrap(),
                "--uf2-family",
                "0x55114460",
                "--print-sha3",
            ])
            .output()
            .unwrap();
        assert_eq!(
            fail_uf2.status.code(),
            Some(2),
            "stderr: {}",
            String::from_utf8_lossy(&fail_uf2.stderr)
        );
        assert!(fail_uf2.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&fail_uf2.stderr)
            .as_bytes()
            .contains(&0x60));
        assert!(
            fs::read_dir(&atomic_probe_dir).unwrap().next().is_none(),
            "failed multi-artifact CLI build must leave zero .elf, .bin, or staging files behind"
        );
    }
}

// Verify Target #3 Phase 3 end-to-end bootloader-safe Cortex-M4F firmware
// compilation, pure-Rust .bin extraction (cross-checked byte-for-byte against
// arm-none-eabi-objcopy -O binary), Microsoft .uf2 512-byte packaging and
// structural round-trip auditing, and NIST FIPS 202 SHA3-256 CLI receipts
// across both Direct LLVM 18 (--backend llvm) and Restricted C17 (--backend c).
#[test]
#[ignore = "requires pinned llc-18, arm-none-eabi-gcc, and qemu-system-arm; run in stage-n2-arm-cortex-m4-qemu-parity"]
fn stage_n2_cm4f_phase3_bootloader_safe_llvm_and_c17_elf_bin_uf2_and_objcopy_parity() {
    use std::path::Path;

    use bowfin_compiler::execution::{
        audit_arm_cortex_m4f_elf_bytes_with_map, audit_uf2_image_bytes,
        extract_cortex_m4f_flat_binary, render_cortex_m4f_linker_script, CortexM4fMemoryMap,
        CORTEX_M4F_SRAM_END, CORTEX_M4F_SRAM_ORIGIN, CORTEX_M4F_SRAM_SIZE_BYTES, UF2_BLOCK_BYTES,
        UF2_PAYLOAD_BYTES,
    };
    use bowfin_compiler::hash::sha3_256_hex;

    let scratch = CliScratchDir::new("stage-n2-cm4f-phase3");
    let bin = env!("CARGO_BIN_EXE_bowfin");
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root");
    let ordinary_bow = workspace_root.join("examples").join("ordinary_run.bow");
    let sentinel_bow = workspace_root.join("examples").join("sentinel.bow");

    // 16 KiB bootloader-reserved Cortex-M4F memory map (0x0000_4000 / 496 KiB
    // Flash, 0x2000_0000 / 192 KiB SRAM, 32-bit UF2 family ID 0x5511_4460).
    let uf2_map = CortexM4fMemoryMap {
        flash_origin: 0x0000_4000,
        flash_size: 496 * 1024,
        sram_origin: CORTEX_M4F_SRAM_ORIGIN,
        sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
    };
    let family_id = 0x5511_4460u32;

    // 1. Build both lean untrusted ordinary_run.bow and sensor-demo sentinel.bow
    //    across Direct LLVM (--backend llvm) and Restricted C17 (--backend c).
    for backend in ["llvm", "c"] {
        for (tag, bow_file, entry_fn, is_sensor_demo, extra_args) in [
            ("ordinary", &ordinary_bow, "loop_demo", false, &[][..]),
            (
                "sentinel",
                &sentinel_bow,
                "monitor",
                true,
                &[
                    "--profile",
                    "sensor-demo",
                    "--scenario",
                    "warning",
                    "--sensor-limit",
                    "1",
                    "--max-tokens",
                    "2048",
                    "--max-frontend-work",
                    "10000000000000000",
                    "--max-admission-storage",
                    "1073741824",
                    "--max-diagnostic-storage",
                    "4194304",
                ][..],
            ),
        ] {
            let elf_out = scratch.0.join(format!("{tag}_{backend}.elf"));
            let bin_out = scratch.0.join(format!("{tag}_{backend}.bin"));
            let uf2_out = scratch.0.join(format!("{tag}_{backend}.uf2"));

            let mut cmd = Command::new(bin);
            cmd.args([
                "build",
                bow_file.to_str().unwrap(),
                "--function",
                entry_fn,
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                backend,
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "--sram-origin",
                "0x20000000",
                "--sram-size",
                "196608",
                "-o",
                elf_out.to_str().unwrap(),
                "--bin-out",
                bin_out.to_str().unwrap(),
                "--uf2-out",
                uf2_out.to_str().unwrap(),
                "--uf2-family",
                "0x55114460",
                "--print-sha3",
            ]);
            cmd.args(extra_args);
            let res = cmd.output().unwrap();
            assert!(
                res.status.success(),
                "{tag} ({backend}) Cortex-M4F firmware build failed:\n{}",
                String::from_utf8_lossy(&res.stderr)
            );
            assert!(res.stderr.is_empty());

            let elf_bytes = fs::read(&elf_out).unwrap();
            let bin_bytes = fs::read(&bin_out).unwrap();
            let uf2_bytes = fs::read(&uf2_out).unwrap();

            // Verify 3-line --print-sha3 output matches exact on-disk SHA3-256 digests.
            let expected_stdout = format!(
                "{}  {}\n{}  {}\n{}  {}\n",
                sha3_256_hex(&elf_bytes),
                elf_out.display(),
                sha3_256_hex(&bin_bytes),
                bin_out.display(),
                sha3_256_hex(&uf2_bytes),
                uf2_out.display()
            );
            assert_eq!(String::from_utf8_lossy(&res.stdout), expected_stdout);

            // Verify ELF32 adheres strictly to 0x0000_4000..0x0008_0000 Flash bounds.
            let elf_sum = audit_arm_cortex_m4f_elf_bytes_with_map(
                &elf_bytes,
                &uf2_map,
                is_sensor_demo,
                &format!("{tag}_{backend}.elf"),
            )
            .expect("0x00004000 ELF must pass parameterized ARM ELF32 audit");
            assert_eq!(elf_sum.initial_sp, CORTEX_M4F_SRAM_END);
            assert!(
                elf_sum.reset_vector >= 0x0000_4041 && (elf_sum.reset_vector & 1) == 1,
                "unexpected relocated Reset vector 0x{:08x}",
                elf_sum.reset_vector
            );
            if !is_sensor_demo {
                assert_eq!(elf_sum.sram_static_bytes, 0);
            }

            // Cross-check our pure-Rust .bin extractor byte-for-byte against
            // GNU binutils arm-none-eabi-objcopy -O binary.
            let objcopy_bin = scratch.0.join(format!("{tag}_{backend}_objcopy.bin"));
            let objcopy_st = Command::new("arm-none-eabi-objcopy")
                .args([
                    "-O",
                    "binary",
                    elf_out.to_str().unwrap(),
                    objcopy_bin.to_str().unwrap(),
                ])
                .status()
                .expect("run arm-none-eabi-objcopy -O binary");
            assert!(objcopy_st.success());
            let gnu_bin_bytes = fs::read(&objcopy_bin).unwrap();
            assert_eq!(
                bin_bytes, gnu_bin_bytes,
                "{tag} ({backend}): pure-Rust .bin output diverged from arm-none-eabi-objcopy -O binary"
            );

            // Verify Word 0 and Word 1 at the start of .bin match initial_sp and reset_vector.
            assert_eq!(
                u32::from_le_bytes(bin_bytes[0..4].try_into().unwrap()),
                elf_sum.initial_sp
            );
            assert_eq!(
                u32::from_le_bytes(bin_bytes[4..8].try_into().unwrap()),
                elf_sum.reset_vector
            );

            // Verify UF2 structural and round-trip audit against .bin and 0x0000_4000 map.
            let uf2_sum = audit_uf2_image_bytes(
                &uf2_bytes,
                &uf2_map,
                Some(family_id),
                &bin_bytes,
                &format!("{tag}_{backend}.uf2"),
            )
            .expect("emitted UF2 must pass structural round-trip audit");
            let expected_blocks =
                u32::try_from((bin_bytes.len() + (UF2_PAYLOAD_BYTES - 1)) / UF2_PAYLOAD_BYTES)
                    .unwrap();
            assert_eq!(uf2_sum.block_count, expected_blocks);
            assert_eq!(
                uf2_bytes.len(),
                usize::try_from(expected_blocks).unwrap() * UF2_BLOCK_BYTES
            );
            assert_eq!(uf2_sum.base_address, 0x0000_4000);
            assert_eq!(uf2_sum.family_id, Some(family_id));
        }
    }

    // 2. Also link a freestanding C17 Cortex-M4F ELF with non-zero initialized
    //    SRAM .data (_sidata LMA in Flash) at 0x0000_4000 and prove pure-Rust
    //    extract_cortex_m4f_flat_binary matches arm-none-eabi-objcopy -O binary
    //    across multiple PT_LOAD segments.
    let ld_4k_path = scratch.0.join("data_4k.ld");
    fs::write(
        &ld_4k_path,
        render_cortex_m4f_linker_script(&uf2_map).unwrap(),
    )
    .unwrap();
    let probe_data_c = scratch.0.join("probe_nonzero_data.c");
    fs::write(
        &probe_data_c,
        r#"#include <stdint.h>
extern uint32_t _estack;
extern uint32_t _sidata, _sdata, _edata, _sbss, _ebss;
void Reset_Handler(void);
void Default_H(void) { for (;;) { __asm__ volatile ("wfi"); } }
__attribute__((section(".isr_vector"), used))
const uintptr_t vecs[16] = {
    (uintptr_t)&_estack, (uintptr_t)Reset_Handler,
    (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H,
    (uintptr_t)Default_H, (uintptr_t)Default_H, 0u, 0u, 0u, 0u,
    (uintptr_t)Default_H, (uintptr_t)Default_H, 0u,
    (uintptr_t)Default_H, (uintptr_t)Default_H
};
const uint32_t bowfin_v2_module_meta = 0xCAFEBABEu;
volatile uint32_t g_nonzero_data = 0x13572468u;
volatile uint32_t g_bss_counter;
void Reset_Handler(void) {
    const uint32_t *s = &_sidata;
    uint32_t *d = &_sdata;
    while ((uintptr_t)d < (uintptr_t)&_edata) { *d++ = *s++; }
    g_bss_counter = bowfin_v2_module_meta ^ g_nonzero_data;
    for (;;) { __asm__ volatile ("wfi"); }
}
"#,
    )
    .unwrap();
    let data_elf = scratch.0.join("probe_nonzero_data.elf");
    let data_objcopy_bin = scratch.0.join("probe_nonzero_data_objcopy.bin");
    let gcc_st = Command::new("arm-none-eabi-gcc")
        .args([
            "-std=c17",
            "-O0",
            "-mthumb",
            "-mcpu=cortex-m4",
            "-mfloat-abi=hard",
            "-mfpu=fpv4-sp-d16",
            "-ffreestanding",
            "-fno-builtin",
            "-nostdlib",
            "-T",
            ld_4k_path.to_str().unwrap(),
            probe_data_c.to_str().unwrap(),
            "-o",
            data_elf.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(gcc_st.success());
    let obj_st = Command::new("arm-none-eabi-objcopy")
        .args([
            "-O",
            "binary",
            data_elf.to_str().unwrap(),
            data_objcopy_bin.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(obj_st.success());
    let data_elf_bytes = fs::read(&data_elf).unwrap();
    let extracted_data_bin =
        extract_cortex_m4f_flat_binary(&data_elf_bytes, &uf2_map, false, "probe_nonzero_data.elf")
            .expect("extract multi-segment .data Cortex-M4F flat binary");
    assert_eq!(
        extracted_data_bin.bytes,
        fs::read(&data_objcopy_bin).unwrap()
    );

    // 3. Live arm-none-eabi-gcc + llc-18 adversarial counterexample regressions
    //    for PR #265 findings [F-265-02] and [F-265-03]:
    //    (a0) [F-265-02] Shrinking Flash PT_LOAD p_filesz/p_memsz on
    //         ordinary_llvm.elf so .rodata (bowfin_v2_module_meta) is excluded
    //         fails closed in both ELF32 auditing and flat .bin extraction.
    let real_llvm_bytes = fs::read(scratch.0.join("ordinary_llvm.elf")).unwrap();
    let l_phoff = usize::try_from(u32::from_le_bytes(
        real_llvm_bytes[28..32].try_into().unwrap(),
    ))
    .unwrap();
    let l_phentsize = usize::from(u16::from_le_bytes(
        real_llvm_bytes[42..44].try_into().unwrap(),
    ));
    let l_phnum = usize::from(u16::from_le_bytes(
        real_llvm_bytes[44..46].try_into().unwrap(),
    ));
    let l_shoff = usize::try_from(u32::from_le_bytes(
        real_llvm_bytes[32..36].try_into().unwrap(),
    ))
    .unwrap();
    let l_shentsize = usize::from(u16::from_le_bytes(
        real_llvm_bytes[46..48].try_into().unwrap(),
    ));
    let l_shnum = usize::from(u16::from_le_bytes(
        real_llvm_bytes[48..50].try_into().unwrap(),
    ));
    let l_shstrndx = usize::from(u16::from_le_bytes(
        real_llvm_bytes[50..52].try_into().unwrap(),
    ));
    let shstr_base = l_shoff + l_shstrndx * l_shentsize;
    let shstr_off = usize::try_from(u32::from_le_bytes(
        real_llvm_bytes[shstr_base + 16..shstr_base + 20]
            .try_into()
            .unwrap(),
    ))
    .unwrap();
    let mut rodata_vma: Option<u32> = None;
    for s_idx in 0..l_shnum {
        let sb = l_shoff + s_idx * l_shentsize;
        let name_off = usize::try_from(u32::from_le_bytes(
            real_llvm_bytes[sb..sb + 4].try_into().unwrap(),
        ))
        .unwrap();
        let nul_end = real_llvm_bytes[shstr_off + name_off..]
            .iter()
            .position(|&b| b == 0)
            .unwrap();
        if &real_llvm_bytes[shstr_off + name_off..shstr_off + name_off + nul_end] == b".rodata" {
            rodata_vma = Some(u32::from_le_bytes(
                real_llvm_bytes[sb + 12..sb + 16].try_into().unwrap(),
            ));
        }
    }
    let ro_vma = rodata_vma.expect("ordinary_llvm.elf must carry .rodata");
    let mut dropped_rodata_elf = real_llvm_bytes.clone();
    let mut shrunk_rodata_seg = false;
    for ph_idx in 0..l_phnum {
        let base = l_phoff + ph_idx * l_phentsize;
        let p_type = u32::from_le_bytes(dropped_rodata_elf[base..base + 4].try_into().unwrap());
        let p_vaddr =
            u32::from_le_bytes(dropped_rodata_elf[base + 8..base + 12].try_into().unwrap());
        let p_filesz =
            u32::from_le_bytes(dropped_rodata_elf[base + 16..base + 20].try_into().unwrap());
        if p_type == 1 && p_vaddr < ro_vma && p_vaddr.saturating_add(p_filesz) > ro_vma {
            let cut = ro_vma - p_vaddr;
            dropped_rodata_elf[base + 16..base + 20].copy_from_slice(&cut.to_le_bytes());
            dropped_rodata_elf[base + 20..base + 24].copy_from_slice(&cut.to_le_bytes());
            shrunk_rodata_seg = true;
        }
    }
    assert!(shrunk_rodata_seg);
    assert!(audit_arm_cortex_m4f_elf_bytes_with_map(
        &dropped_rodata_elf,
        &uf2_map,
        false,
        "dropped_rodata_llvm.elf"
    )
    .unwrap_err()
    .contains(".rodata"));
    assert!(extract_cortex_m4f_flat_binary(
        &dropped_rodata_elf,
        &uf2_map,
        false,
        "dropped_rodata_llvm.elf"
    )
    .is_err());

    //    (a1) Live arm-none-eabi-gcc adversarial counterexample regressions for
    //    PR #265 findings [F-265-02] and [F-265-03]:
    //    (a) [F-265-02] Zeroing p_filesz on the writable SRAM .data PT_LOAD
    //        segment of probe_nonzero_data.elf fails closed in both ELF32
    //        auditing and flat .bin extraction.
    let e_phoff = usize::try_from(u32::from_le_bytes(
        data_elf_bytes[28..32].try_into().unwrap(),
    ))
    .unwrap();
    let e_phentsize = usize::from(u16::from_le_bytes(
        data_elf_bytes[42..44].try_into().unwrap(),
    ));
    let e_phnum = usize::from(u16::from_le_bytes(
        data_elf_bytes[44..46].try_into().unwrap(),
    ));
    let mut corrupted_data_elf = data_elf_bytes.clone();
    let mut zeroed_writable_load = false;
    for ph_idx in 0..e_phnum {
        let base = e_phoff + ph_idx * e_phentsize;
        let p_type = u32::from_le_bytes(corrupted_data_elf[base..base + 4].try_into().unwrap());
        let p_flags =
            u32::from_le_bytes(corrupted_data_elf[base + 24..base + 28].try_into().unwrap());
        let p_filesz =
            u32::from_le_bytes(corrupted_data_elf[base + 16..base + 20].try_into().unwrap());
        if p_type == 1 && (p_flags & 2) != 0 && p_filesz > 0 {
            corrupted_data_elf[base + 16..base + 20].copy_from_slice(&0u32.to_le_bytes());
            zeroed_writable_load = true;
        }
    }
    assert!(zeroed_writable_load);
    assert!(audit_arm_cortex_m4f_elf_bytes_with_map(
        &corrupted_data_elf,
        &uf2_map,
        false,
        "dropped_sidata.elf"
    )
    .unwrap_err()
    .contains(".data"));
    assert!(extract_cortex_m4f_flat_binary(
        &corrupted_data_elf,
        &uf2_map,
        false,
        "dropped_sidata.elf"
    )
    .is_err());

    //    (b) [F-265-03] ATSAMD51-sized 153-entry (612-byte) .isr_vector linked
    //        via arm-none-eabi-gcc passes at 1,024-byte-aligned 0x0000_4000 and
    //        fails closed at 256-byte-aligned 0x0000_4100.
    let probe_153_c = scratch.0.join("probe_153_vecs.c");
    fs::write(
        &probe_153_c,
        r#"#include <stdint.h>
extern uint32_t _estack;
void Reset_Handler(void);
void Default_H(void) { for (;;) { __asm__ volatile ("wfi"); } }
#define H8 (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H
__attribute__((section(".isr_vector"), used))
const uintptr_t vecs[153] = {
    (uintptr_t)&_estack, (uintptr_t)Reset_Handler,
    (uintptr_t)Default_H, (uintptr_t)Default_H, (uintptr_t)Default_H,
    (uintptr_t)Default_H, (uintptr_t)Default_H, 0u, 0u, 0u, 0u,
    (uintptr_t)Default_H, (uintptr_t)Default_H, 0u,
    (uintptr_t)Default_H, (uintptr_t)Default_H,
    H8, H8, H8, H8, H8, H8, H8, H8,
    H8, H8, H8, H8, H8, H8, H8, H8,
    H8, (uintptr_t)Default_H
};
const uint32_t bowfin_v2_module_meta = 0xCAFEBABEu;
void Reset_Handler(void) { for (;;) { __asm__ volatile ("wfi"); } }
"#,
    )
    .unwrap();
    let map_4100 = CortexM4fMemoryMap {
        flash_origin: 0x0000_4100,
        flash_size: 495 * 1024,
        sram_origin: CORTEX_M4F_SRAM_ORIGIN,
        sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
    };
    let ld_4100_path = scratch.0.join("vtor_4100.ld");
    fs::write(
        &ld_4100_path,
        render_cortex_m4f_linker_script(&map_4100).unwrap(),
    )
    .unwrap();
    let elf_153_4000 = scratch.0.join("samd51_153_at_4000.elf");
    let elf_153_4100 = scratch.0.join("samd51_153_at_4100.elf");
    for (ld_p, out_p) in [(&ld_4k_path, &elf_153_4000), (&ld_4100_path, &elf_153_4100)] {
        let st = Command::new("arm-none-eabi-gcc")
            .args([
                "-std=c17",
                "-O0",
                "-mthumb",
                "-mcpu=cortex-m4",
                "-mfloat-abi=hard",
                "-mfpu=fpv4-sp-d16",
                "-ffreestanding",
                "-fno-builtin",
                "-nostdlib",
                "-T",
                ld_p.to_str().unwrap(),
                probe_153_c.to_str().unwrap(),
                "-o",
                out_p.to_str().unwrap(),
            ])
            .status()
            .unwrap();
        assert!(st.success());
    }
    audit_arm_cortex_m4f_elf_bytes_with_map(
        &fs::read(&elf_153_4000).unwrap(),
        &uf2_map,
        false,
        "samd51_153_at_4000.elf",
    )
    .expect("153-vector table at 1024-byte-aligned 0x00004000 must pass");
    let vtor_err = audit_arm_cortex_m4f_elf_bytes_with_map(
        &fs::read(&elf_153_4100).unwrap(),
        &map_4100,
        false,
        "samd51_153_at_4100.elf",
    )
    .expect_err("153-vector table at 0x00004100 must fail ARMv7-M 1024-byte VTOR alignment");
    assert!(
        vtor_err.contains("VTOR") && vtor_err.contains("1024-byte"),
        "{vtor_err}"
    );
}

// Verify Target #3 Phase 4 offline Board Tie (bowfin tie pack / bowfin tie verify)
// and bowfin.toml project manifest CLI workflows across Linux and Windows hosts:
// 1. bowfin tie --help / -h parity with bowfin --help and fail-closed rejection
//    of unexpected trailing arguments or --help-profiles.
// 2. Deterministic two-layer bowfin tie pack <board-dir> --chip-dir <chip-dir>
//    -o <out.tie> packaging and bowfin tie verify <file.tie> SHA3-256 receipts,
//    plus fail-closed rejection of tampered .tie archives.
// 3. Zero-flag auto-discovery of ./bowfin.toml and explicit --manifest <path>
//    across bowfin check, bowfin verify --require-proof, and offline Cortex-M4F
//    bowfin build (--emit-llvm and --emit-c).
// 4. Fail-closed exit code 2 gates when trusted is missing or false, sha3_256
//    mismatches, target triples disagree, --manifest is combined with an explicit
//    .bow path, manual memory-map flags are combined with a pinned .tie, or an
//    output path collides with bowfin.toml or the .tie archive.
#[test]
fn target_3_phase4_cli_board_tie_pack_verify_manifest_and_fail_closed_gates() {
    use bowfin_compiler::hash::sha3_256_hex;

    let scratch = CliScratchDir::new("target3-phase4-cli");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    // 1. bowfin tie --help and bowfin tie -h print full help and exit 0;
    //    trailing arguments and --help-profiles fail closed with exit code 2.
    let root_help = Command::new(bin).arg("--help").output().unwrap();
    assert_eq!(root_help.status.code(), Some(0));
    for help_args in [&["tie", "--help"][..], &["tie", "-h"][..]] {
        let out = Command::new(bin).args(help_args).output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        assert!(out.stderr.is_empty());
        assert_eq!(out.stdout, root_help.stdout);
    }
    for bad_tie_help in [
        vec!["tie"],
        vec!["tie", "unknown"],
        vec!["tie", "--help", "extra"],
        vec!["tie", "--help-profiles"],
        vec!["tie", "pack"],
        vec!["tie", "verify"],
    ] {
        let out = Command::new(bin).args(&bad_tie_help).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{bad_tie_help:?}");
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.contains(&0x60));
    }

    // 2. Author a two-layer SAMD51/SAME51-shaped Board Tie (chips/atsame51j19a +
    //    boards/feather-m4-can) and verify deterministic bowfin tie pack + verify.
    let chip_dir = scratch.0.join("chips").join("atsame51j19a");
    let board_src = scratch.0.join("boards_src").join("feather-m4-can");
    fs::create_dir_all(&chip_dir).unwrap();
    fs::create_dir_all(&board_src).unwrap();

    fs::write(
        chip_dir.join("gclk_bounds.bow"),
        "// Shared ATSAME51J19A bounded clock generator index.\n\
         type GclkIndex = range 0..11;\n\
         fn main_gclk() -> GclkIndex { return 0; }\n",
    )
    .unwrap();

    let tie_toml = "\
[tie]\n\
schema = 1\n\
name = \"feather-m4-can\"\n\
version = \"0.1.0\"\n\
triple = \"thumbv7em-none-eabihf\"\n\
chip = \"atsame51j19a\"\n\
\n\
[memory]\n\
flash_origin = 0x00004000\n\
flash_size = 507904\n\
sram_origin = 0x20000000\n\
sram_size = 196608\n\
uf2_family = 0x55114460\n\
max_flash_bytes = 262144\n\
max_sram_bytes = 4096\n";
    fs::write(board_src.join("tie.toml"), tie_toml).unwrap();
    fs::write(
        board_src.join("board.bow"),
        "// Safe board pin channel definitions.\n\
         type StatusLedState = range 0..1;\n\
         fn led_active() -> StatusLedState { return 1; }\n",
    )
    .unwrap();

    let packed_tie_a = scratch.0.join("feather-m4-can-a.tie");
    let packed_tie_b = scratch.0.join("feather-m4-can-b.tie");
    let pack_a = Command::new(bin)
        .args([
            "tie",
            "pack",
            board_src.to_str().unwrap(),
            "--chip-dir",
            chip_dir.to_str().unwrap(),
            "-o",
            packed_tie_a.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        pack_a.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&pack_a.stderr)
    );
    assert!(pack_a.stderr.is_empty());

    let pack_b = Command::new(bin)
        .args([
            "tie",
            "pack",
            "-o",
            packed_tie_b.to_str().unwrap(),
            "--chip-dir",
            chip_dir.to_str().unwrap(),
            board_src.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(pack_b.status.code(), Some(0));
    let tie_bytes_a = fs::read(&packed_tie_a).unwrap();
    let tie_bytes_b = fs::read(&packed_tie_b).unwrap();
    assert_eq!(tie_bytes_a, tie_bytes_b);
    let expected_tie_sha3 = sha3_256_hex(&tie_bytes_a);
    assert_eq!(
        String::from_utf8_lossy(&pack_a.stdout),
        format!("{expected_tie_sha3}  {}\n", packed_tie_a.display())
    );

    let verify_tie = Command::new(bin)
        .args(["tie", "verify", packed_tie_a.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(verify_tie.status.code(), Some(0));
    assert!(verify_tie.stderr.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&verify_tie.stdout),
        format!("{expected_tie_sha3}  {}\n", packed_tie_a.display())
    );

    // Corrupting one byte inside the .tie payload causes bowfin tie verify to fail closed (exit 2).
    let tampered_tie = scratch.0.join("tampered.tie");
    let mut tampered_bytes = tie_bytes_a.clone();
    tampered_bytes[40] ^= 0x01;
    fs::write(&tampered_tie, &tampered_bytes).unwrap();
    let verify_tampered = Command::new(bin)
        .args(["tie", "verify", tampered_tie.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(verify_tampered.status.code(), Some(2));
    assert!(verify_tampered.stdout.is_empty());
    assert!(!verify_tampered.stderr.contains(&0x60));

    // 3. Create a Bowfin project directory with bowfin.toml and src/main.bow
    //    containing both a verified contract and an ordinary main entrypoint.
    let proj_dir = scratch.0.join("pixel_dust_proj");
    fs::create_dir_all(proj_dir.join("src")).unwrap();
    fs::create_dir_all(proj_dir.join("boards")).unwrap();
    let vendored_tie = proj_dir.join("boards").join("feather-m4-can-0.1.0.tie");
    fs::write(&vendored_tie, &tie_bytes_a).unwrap();

    let bow_entry = proj_dir.join("src").join("main.bow");
    fs::write(
        &bow_entry,
        "// Verified frame budget contract + Cortex-M4F firmware entry.\n\
         type Duty = range 0..100;\n\
         record Channel { level: Duty }\n\
         verified function dim(ch: &mut Channel, step: Duty)\n\
             requires step <= ch.level\n\
             ensures ch.level == old(ch.level) - step\n\
         {\n\
             ch.level -= step;\n\
         }\n\
         fn main() -> Duty {\n\
             return 64;\n\
         }\n",
    )
    .unwrap();

    let manifest_file = proj_dir.join("bowfin.toml");
    let valid_manifest = format!(
        "[project]\n\
         name = \"pixel-dust\"\n\
         version = \"0.1.0\"\n\
         entry = \"src/main.bow\"\n\
         \n\
         [target]\n\
         triple = \"thumbv7em-none-eabihf\"\n\
         tie = \"boards/feather-m4-can-0.1.0.tie\"\n\
         sha3_256 = \"{expected_tie_sha3}\"\n\
         trusted = true\n"
    );
    fs::write(&manifest_file, &valid_manifest).unwrap();

    // Explicit --manifest on check, verify --require-proof, and offline build (--emit-llvm / --emit-c).
    let chk = Command::new(bin)
        .args(["check", "--manifest", manifest_file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        chk.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&chk.stderr)
    );

    let ver = Command::new(bin)
        .args([
            "verify",
            "--require-proof",
            "--manifest",
            manifest_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        ver.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ver.stderr)
    );
    assert!(String::from_utf8_lossy(&ver.stdout).contains("function bodies proven: 1"));

    // Auto-discovery of ./bowfin.toml in proj_dir with zero positional paths.
    let auto_chk = Command::new(bin)
        .current_dir(&proj_dir)
        .arg("check")
        .output()
        .unwrap();
    assert_eq!(auto_chk.status.code(), Some(0));

    let auto_ver = Command::new(bin)
        .current_dir(&proj_dir)
        .args(["verify", "--require-proof"])
        .output()
        .unwrap();
    assert_eq!(auto_ver.status.code(), Some(0));

    let emit_ll = Command::new(bin)
        .args([
            "build",
            "--manifest",
            manifest_file.to_str().unwrap(),
            "--emit-llvm",
            "--print-sha3",
        ])
        .output()
        .unwrap();
    assert_eq!(
        emit_ll.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit_ll.stderr)
    );
    let derived_ll = proj_dir.join("pixel-dust.ll");
    assert!(derived_ll.is_file());
    let ll_text = fs::read_to_string(&derived_ll).unwrap();
    assert!(ll_text.contains("target triple = \"thumbv7em-none-eabihf\""));

    let emit_c = Command::new(bin)
        .current_dir(&proj_dir)
        .args(["build", "--emit-c", "--print-sha3"])
        .output()
        .unwrap();
    assert_eq!(
        emit_c.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&emit_c.stderr)
    );
    let derived_c = proj_dir.join("pixel-dust.c");
    assert!(derived_c.is_file());

    // 4. Negative security and CLI boundary gates (all must fail closed with exit code 2).
    // (a) Combining --manifest with an explicit .bow path.
    for cmd in ["check", "verify", "build"] {
        let res = Command::new(bin)
            .args([
                cmd,
                bow_entry.to_str().unwrap(),
                "--manifest",
                manifest_file.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(res.status.code(), Some(2), "cmd={cmd}");
        assert!(!res.stderr.contains(&0x60));
    }

    // (b) Manual --flash-origin or --uf2-family CLI override alongside pinned .tie.
    let map_conflict = Command::new(bin)
        .args([
            "build",
            "--manifest",
            manifest_file.to_str().unwrap(),
            "--backend",
            "llvm",
            "--flash-origin",
            "0x00000000",
        ])
        .output()
        .unwrap();
    assert_eq!(map_conflict.status.code(), Some(2));
    assert!(!map_conflict.stderr.contains(&0x60));

    // (c) Output path colliding with bowfin.toml or the .tie archive.
    for protected_target in [&manifest_file, &vendored_tie] {
        let col = Command::new(bin)
            .args([
                "build",
                "--manifest",
                manifest_file.to_str().unwrap(),
                "--emit-c",
                "-o",
                protected_target.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(col.status.code(), Some(2));
        assert!(!col.stderr.contains(&0x60));
    }

    // (d) trusted missing, trusted = false, sha3_256 mismatch, and target triple mismatch.
    let wrong_sha = format!(
        "{}{}",
        if expected_tie_sha3.starts_with('a') {
            "b"
        } else {
            "a"
        },
        &expected_tie_sha3[1..]
    );
    for (tag, bad_manifest) in [
        (
            "missing_trusted",
            valid_manifest.replace("trusted = true\n", ""),
        ),
        (
            "false_trusted",
            valid_manifest.replace("trusted = true", "trusted = false"),
        ),
        (
            "sha3_mismatch",
            valid_manifest.replace(&expected_tie_sha3, &wrong_sha),
        ),
        (
            "triple_mismatch",
            valid_manifest.replace("thumbv7em-none-eabihf", "x86_64-unknown-linux-gnu"),
        ),
    ] {
        let bad_mpath = scratch.0.join(format!("bad_{tag}_bowfin.toml"));
        // Place in proj_dir as a temporary named manifest so relative paths resolve inside proj_dir.
        let in_proj_bad = proj_dir.join(format!("bad_{tag}.toml"));
        let _ = bad_mpath;
        fs::write(&in_proj_bad, &bad_manifest).unwrap();
        for sub in ["check", "verify", "build"] {
            let res = Command::new(bin)
                .args([sub, "--manifest", in_proj_bad.to_str().unwrap()])
                .output()
                .unwrap();
            assert_eq!(
                res.status.code(),
                Some(2),
                "expected exit 2 on {sub} for {tag}, stderr={}",
                String::from_utf8_lossy(&res.stderr)
            );
            assert!(res.stdout.is_empty());
            assert!(!res.stderr.contains(&0x60));
        }
    }
}

// Verify Target #3 Phase 4 end-to-end Tier-1 Cortex-M4F Board Tie qualification
// against live LLVM 18 (llc-18), arm-none-eabi-gcc, arm-none-eabi-objcopy, and
// qemu-system-arm across both Direct LLVM and Restricted C17 backends:
// 1. Package a two-layer SAMD51/SAME51 bootloader-safe Board Tie (.tie) with
//    flash_origin = 0x00004000, flash_size = 507904, sram_origin = 0x20000000,
//    sram_size = 196608, uf2_family = 0x55114460, max_flash_bytes = 65536, and
//    max_sram_bytes = 0 via bowfin tie pack --chip-dir, and validate it via
//    bowfin tie verify.
// 2. Write bowfin.toml pinning the .tie SHA3-256 with trusted = true and run
//    bowfin check, bowfin verify --require-proof, zero-flag bowfin build (emitting
//    .elf, .bin, and .uf2 automatically), and explicit --backend llvm and
//    --backend c builds with zero manual memory-map or --uf2-family CLI flags.
// 3. Assert ELF32 bootloader protection at 0x00004000, 8-byte aligned SP at
//    0x20030000, Thumb reset vector, 0 B .data / 0 B .bss, byte-for-byte parity
//    with arm-none-eabi-objcopy -O binary, round-trip UF2 verification with
//    family 0x55114460, deterministic SHA3-256 receipts, and live 3-way
//    qemu-system-arm Cortex-M4F execution parity (including booting a relocated
//    0x00004000 ELF image via QEMU bootloader vector handoff).
// 4. Assert fail-closed exit code 2 (leaving zero output files on disk) when
//    either max_flash_bytes or max_sram_bytes in the pinned .tie is exceeded.
#[test]
#[ignore = "requires pinned llc-18, arm-none-eabi-gcc, arm-none-eabi-objcopy, and qemu-system-arm; run in stage-n2-arm-cortex-m4-qemu-parity"]
fn stage_n2_cm4f_phase4_tier1_board_tie_manifest_llvm_and_c17_qualification() {
    use bowfin_compiler::execution::{
        admit_native_build_for_target, audit_arm_cortex_m4f_elf_bytes_with_map,
        audit_arm_cortex_m4f_qemu_semihosting_elf_bytes_with_map, audit_uf2_image_bytes,
        compile_cortex_m4f_qemu_semihosting_elf_with_map, prepare_execution, AdmissionLimits,
        CortexM4fMemoryMap, ExecutionLimits, NativeBackend, NativeBuildRequest, NativeOutputMode,
        NativeTarget, CORTEX_M4F_SRAM_END, CORTEX_M4F_SRAM_ORIGIN, CORTEX_M4F_SRAM_SIZE_BYTES,
        EF_ARM_ABI_FLOAT_HARD, EF_ARM_EABIMASK, EF_ARM_EABI_VER5, UF2_BLOCK_BYTES,
        UF2_PAYLOAD_BYTES,
    };
    use bowfin_compiler::hash::sha3_256_hex;

    let scratch = CliScratchDir::new("stage-n2-cm4f-phase4-tier1");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    let samd51_map = CortexM4fMemoryMap {
        flash_origin: 0x0000_4000,
        flash_size: 507_904,
        sram_origin: CORTEX_M4F_SRAM_ORIGIN,
        sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
    };
    let samd51_family: u32 = 0x5511_4460;

    // 1. Author and package the two-layer SAMD51/SAME51 Board Tie (.tie).
    let chip_dir = scratch
        .0
        .join("authoring")
        .join("chips")
        .join("atsame51j19a");
    let board_dir = scratch
        .0
        .join("authoring")
        .join("boards")
        .join("feather-m4-can");
    fs::create_dir_all(&chip_dir).unwrap();
    fs::create_dir_all(&board_dir).unwrap();

    fs::write(
        chip_dir.join("clock_tree.bow"),
        "// ATSAME51J19A DPLL0 120 MHz bounded multiplier domain.\n\
         type DpllRatio = range 32..255;\n\
         fn dpll_120mhz_ldr() -> DpllRatio { return 119; }\n",
    )
    .unwrap();
    fs::write(
        board_dir.join("board.bow"),
        "// Adafruit Feather M4 CAN Express bounded pin and CAN nominal bit-rate indices.\n\
         type FeatherPin = range 0..31;\n\
         type CanKbps = range 125..1000;\n\
         fn onboard_led_pin() -> FeatherPin { return 13; }\n\
         fn default_can_kbps() -> CanKbps { return 500; }\n",
    )
    .unwrap();
    let base_tie_toml = "\
[tie]\n\
schema = 1\n\
name = \"feather-m4-can\"\n\
version = \"0.1.0\"\n\
triple = \"thumbv7em-none-eabihf\"\n\
chip = \"atsame51j19a\"\n\
\n\
[memory]\n\
flash_origin = 0x00004000\n\
flash_size = 507_904\n\
sram_origin = 0x2000_0000\n\
sram_size = 196_608\n\
uf2_family = 0x55114460\n\
max_flash_bytes = 65_536\n\
max_sram_bytes = 0\n";
    fs::write(board_dir.join("tie.toml"), base_tie_toml).unwrap();

    // Set up project directory and package boards/feather-m4-can-0.1.0.tie directly.
    let proj_dir = scratch.0.join("feather_app");
    fs::create_dir_all(proj_dir.join("src")).unwrap();
    fs::create_dir_all(proj_dir.join("boards")).unwrap();
    let tie_file = proj_dir.join("boards").join("feather-m4-can-0.1.0.tie");

    let pack_out = Command::new(bin)
        .args([
            "tie",
            "pack",
            board_dir.to_str().unwrap(),
            "--chip-dir",
            chip_dir.to_str().unwrap(),
            "-o",
            tie_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        pack_out.status.code(),
        Some(0),
        "bowfin tie pack failed:\n{}",
        String::from_utf8_lossy(&pack_out.stderr)
    );
    let tie_sha3 = sha3_256_hex(&fs::read(&tie_file).unwrap());
    assert_eq!(
        String::from_utf8_lossy(&pack_out.stdout),
        format!("{tie_sha3}  {}\n", tie_file.display())
    );

    let verify_out = Command::new(bin)
        .args(["tie", "verify", tie_file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(verify_out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&verify_out.stdout),
        format!("{tie_sha3}  {}\n", tie_file.display())
    );

    // 2. Write src/main.bow and bowfin.toml pinning SHA3-256 with trusted = true.
    let app_source = "\
// Cortex-M4F CAN frame budget contract and deterministic telemetry accumulator.\n\
type FrameQuota = range 0..256;\n\
type TelemetryScore = range 0..10000;\n\
record BusBudget { remaining: FrameQuota }\n\
verified function reserve_frames(bus: &mut BusBudget, count: FrameQuota)\n\
    requires count <= bus.remaining\n\
    ensures bus.remaining == old(bus.remaining) - count\n\
{\n\
    bus.remaining -= count;\n\
}\n\
fn step_score(a: TelemetryScore, b: TelemetryScore) -> TelemetryScore {\n\
    return (a + b) - 12;\n\
}\n\
fn main() -> TelemetryScore {\n\
    let s1 = step_score(120, 80);\n\
    let s2 = step_score(s1, 52);\n\
    return s2;\n\
}\n";
    let main_bow_path = proj_dir.join("src").join("main.bow");
    fs::write(&main_bow_path, app_source).unwrap();

    let manifest_path = proj_dir.join("bowfin.toml");
    let manifest_body = format!(
        "[project]\n\
         name = \"feather-telemetry\"\n\
         version = \"0.1.0\"\n\
         entry = \"src/main.bow\"\n\
         \n\
         [target]\n\
         triple = \"thumbv7em-none-eabihf\"\n\
         tie = \"boards/feather-m4-can-0.1.0.tie\"\n\
         sha3_256 = \"{tie_sha3}\"\n\
         trusted = true\n"
    );
    fs::write(&manifest_path, &manifest_body).unwrap();

    // Run bowfin check and bowfin verify --require-proof via auto-discovered ./bowfin.toml.
    let chk = Command::new(bin)
        .current_dir(&proj_dir)
        .arg("check")
        .output()
        .unwrap();
    assert_eq!(
        chk.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&chk.stderr)
    );

    let ver = Command::new(bin)
        .current_dir(&proj_dir)
        .args(["verify", "--require-proof"])
        .output()
        .unwrap();
    assert_eq!(
        ver.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ver.stderr)
    );
    assert!(String::from_utf8_lossy(&ver.stdout).contains("function bodies proven: 1"));

    // Run zero-flag bowfin build in proj_dir (auto-emitting feather-telemetry.{elf,bin,uf2}).
    let zero_flag_build = Command::new(bin)
        .current_dir(&proj_dir)
        .arg("build")
        .output()
        .unwrap();
    assert_eq!(
        zero_flag_build.status.code(),
        Some(0),
        "zero-flag bowfin build failed:\n{}",
        String::from_utf8_lossy(&zero_flag_build.stderr)
    );
    let auto_elf = proj_dir.join("feather-telemetry.elf");
    let auto_bin = proj_dir.join("feather-telemetry.bin");
    let auto_uf2 = proj_dir.join("feather-telemetry.uf2");
    assert!(auto_elf.is_file() && auto_bin.is_file() && auto_uf2.is_file());

    // 3. Build and audit across BOTH Direct LLVM (--backend llvm) and Restricted C17
    //    (--backend c) with zero manual memory-map or --uf2-family CLI flags.
    for backend in ["llvm", "c"] {
        let out_elf = scratch.0.join(format!("tier1_{backend}.elf"));
        let out_bin = scratch.0.join(format!("tier1_{backend}.bin"));
        let out_uf2 = scratch.0.join(format!("tier1_{backend}.uf2"));

        let build_res = Command::new(bin)
            .args([
                "build",
                "--manifest",
                manifest_path.to_str().unwrap(),
                "--backend",
                backend,
                "-o",
                out_elf.to_str().unwrap(),
                "--bin-out",
                out_bin.to_str().unwrap(),
                "--uf2-out",
                out_uf2.to_str().unwrap(),
                "--print-sha3",
            ])
            .output()
            .unwrap();
        assert_eq!(
            build_res.status.code(),
            Some(0),
            "Tier-1 manifest build ({backend}) failed:\n{}",
            String::from_utf8_lossy(&build_res.stderr)
        );
        assert!(build_res.stderr.is_empty());

        let elf_bytes = fs::read(&out_elf).unwrap();
        let bin_bytes = fs::read(&out_bin).unwrap();
        let uf2_bytes = fs::read(&out_uf2).unwrap();

        // When backend == llvm, verify byte-for-byte determinism with the zero-flag build.
        if backend == "llvm" {
            assert_eq!(bin_bytes, fs::read(&auto_bin).unwrap());
            assert_eq!(uf2_bytes, fs::read(&auto_uf2).unwrap());
        }

        // Verify --print-sha3 receipts match every materialized file digest.
        let expected_receipts = format!(
            "{}  {}\n{}  {}\n{}  {}\n",
            sha3_256_hex(&elf_bytes),
            out_elf.display(),
            sha3_256_hex(&bin_bytes),
            out_bin.display(),
            sha3_256_hex(&uf2_bytes),
            out_uf2.display()
        );
        assert_eq!(
            String::from_utf8_lossy(&build_res.stdout),
            expected_receipts
        );

        // Audit ELF32 against the Board Tie's 0x00004000 bootloader-safe memory map.
        let elf_sum = audit_arm_cortex_m4f_elf_bytes_with_map(
            &elf_bytes,
            &samd51_map,
            false,
            &format!("tier1_{backend}.elf"),
        )
        .expect("Tier-1 Cortex-M4F ELF must pass bootloader-offset audit");
        assert_eq!(elf_sum.e_flags & EF_ARM_EABIMASK, EF_ARM_EABI_VER5);
        assert_ne!(elf_sum.e_flags & EF_ARM_ABI_FLOAT_HARD, 0);
        assert_eq!(elf_sum.initial_sp, CORTEX_M4F_SRAM_END);
        assert_eq!(elf_sum.initial_sp & 7, 0);
        assert_eq!(elf_sum.reset_vector & 1, 1);
        assert!(elf_sum.reset_vector >= 0x0000_4040);
        assert_eq!(elf_sum.data_bytes, 0);
        assert_eq!(elf_sum.bss_bytes, 0);
        assert_eq!(elf_sum.sram_static_bytes, 0);
        assert!(elf_sum.flash_load_bytes <= 65_536);

        // Cross-check .bin byte-for-byte against GNU arm-none-eabi-objcopy -O binary.
        let objcopy_bin = scratch.0.join(format!("tier1_{backend}_objcopy.bin"));
        let objcopy_st = Command::new("arm-none-eabi-objcopy")
            .args([
                "-O",
                "binary",
                out_elf.to_str().unwrap(),
                objcopy_bin.to_str().unwrap(),
            ])
            .status()
            .expect("arm-none-eabi-objcopy");
        assert!(objcopy_st.success());
        assert_eq!(bin_bytes, fs::read(&objcopy_bin).unwrap());

        // Round-trip audit .uf2 confirming base_address == 0x00004000 and family 0x55114460.
        let uf2_sum = audit_uf2_image_bytes(
            &uf2_bytes,
            &samd51_map,
            Some(samd51_family),
            &bin_bytes,
            &format!("tier1_{backend}.uf2"),
        )
        .expect("Tier-1 UF2 must pass round-trip structural audit");
        let expected_blocks =
            u32::try_from((bin_bytes.len() + (UF2_PAYLOAD_BYTES - 1)) / UF2_PAYLOAD_BYTES).unwrap();
        assert_eq!(uf2_sum.block_count, expected_blocks);
        assert_eq!(
            uf2_bytes.len(),
            usize::try_from(expected_blocks).unwrap() * UF2_BLOCK_BYTES
        );
        assert_eq!(uf2_sum.base_address, 0x0000_4000);
        assert_eq!(uf2_sum.family_id, Some(samd51_family));
    }

    // 4. Live QEMU Cortex-M4F 3-way parity on src/main.bow::main, PLUS live QEMU
    //    boot of the relocated 0x00004000 memory-map ELF across LLVM and C17 using
    //    QEMU generic loader bootloader-vector handoff at 0x00000000..0x00000008.
    let prepared = prepare_execution(app_source, AdmissionLimits::default()).unwrap();
    let (qemu_ll_0, qemu_c_0) =
        build_cm4f_qemu_pair(&prepared, "main", &scratch.0, "tier1_qemu_default", false);
    let _ = assert_cm4f_three_way_qemu_run(
        &prepared,
        "main",
        false,
        (&qemu_ll_0, &qemu_c_0),
        ExecutionLimits::default(),
        &[],
        "feather-telemetry::main [default 0x0]",
    );

    for (backend, b_label) in [(NativeBackend::Llvm, "llvm"), (NativeBackend::C, "c17")] {
        let reloc_elf = scratch.0.join(format!("tier1_qemu_4k_{b_label}.elf"));
        let sess =
            admit_native_build_for_target(&prepared, "main", NativeTarget::Thumbv7emNoneEabihf)
                .unwrap();
        compile_cortex_m4f_qemu_semihosting_elf_with_map(
            sess,
            backend,
            &NativeBuildRequest {
                mode: NativeOutputMode::Executable(backend),
                output_path: reloc_elf.clone(),
                llc_override: None,
                gcc_override: None,
            },
            &samd51_map,
        )
        .unwrap();
        let reloc_bytes = fs::read(&reloc_elf).unwrap();
        let reloc_sum = audit_arm_cortex_m4f_qemu_semihosting_elf_bytes_with_map(
            &reloc_bytes,
            &samd51_map,
            false,
            &format!("tier1_qemu_4k_{b_label}.elf"),
        )
        .unwrap();
        assert!(reloc_sum.reset_vector >= 0x0000_4040);

        // Simulate the 16 KiB UF2 bootloader reset vector handoff into 0x00004000
        // via an 8-byte little-endian boot vector stub loaded at 0x00000000.
        let boot_stub = scratch.0.join(format!("boot_stub_{b_label}.bin"));
        let mut stub_bytes = [0u8; 8];
        stub_bytes[0..4].copy_from_slice(&reloc_sum.initial_sp.to_le_bytes());
        stub_bytes[4..8].copy_from_slice(&reloc_sum.reset_vector.to_le_bytes());
        fs::write(&boot_stub, stub_bytes).unwrap();
        let stub_loader = format!("loader,file={},addr=0x00000000", boot_stub.display());
        let semi_cfg = format!("enable=on,target=native,arg={}", reloc_elf.display());
        let qemu_out = Command::new("qemu-system-arm")
            .args([
                "-machine",
                "mps2-an386",
                "-cpu",
                "cortex-m4",
                "-nographic",
                "-monitor",
                "none",
                "-serial",
                "none",
                "-kernel",
                reloc_elf.to_str().unwrap(),
                "-device",
                &stub_loader,
                "-semihosting-config",
                &semi_cfg,
            ])
            .output()
            .expect("boot relocated 0x00004000 Cortex-M4F ELF on qemu-system-arm");
        assert_eq!(
            qemu_out.status.code(),
            Some(0),
            "QEMU relocated 0x00004000 boot ({b_label}) failed:\n{}",
            String::from_utf8_lossy(&qemu_out.stderr)
        );
        let semi_stream = String::from_utf8_lossy(&qemu_out.stderr);
        assert!(
            semi_stream.contains("TelemetryScore(228)"),
            "expected TelemetryScore(228) from relocated 0x00004000 QEMU run ({b_label}), got:\n{semi_stream}"
        );
    }

    // 5. Negative Tier-1 Flash and SRAM ceiling violations must fail closed with
    //    exit code 2 and leave zero newly created output artifacts on disk.
    // (a) Tight max_flash_bytes = 256 inside tie.toml fails closed on both backends.
    let tight_flash_board = scratch.0.join("tight_flash_board");
    fs::create_dir_all(&tight_flash_board).unwrap();
    fs::write(
        tight_flash_board.join("tie.toml"),
        base_tie_toml.replace("max_flash_bytes = 65_536", "max_flash_bytes = 256"),
    )
    .unwrap();
    let tight_flash_tie = proj_dir.join("boards").join("tight-flash.tie");
    let tf_pack = Command::new(bin)
        .args([
            "tie",
            "pack",
            tight_flash_board.to_str().unwrap(),
            "-o",
            tight_flash_tie.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(tf_pack.status.code(), Some(0));
    let tf_sha3 = sha3_256_hex(&fs::read(&tight_flash_tie).unwrap());
    let tf_manifest = proj_dir.join("tight_flash_bowfin.toml");
    fs::write(
        &tf_manifest,
        manifest_body
            .replace("boards/feather-m4-can-0.1.0.tie", "boards/tight-flash.tie")
            .replace(&tie_sha3, &tf_sha3),
    )
    .unwrap();

    let empty_flash_out = scratch.0.join("empty_flash_violation");
    fs::create_dir_all(&empty_flash_out).unwrap();
    for backend in ["llvm", "c"] {
        let fail_res = Command::new(bin)
            .args([
                "build",
                "--manifest",
                tf_manifest.to_str().unwrap(),
                "--backend",
                backend,
                "-o",
                empty_flash_out.join("f.elf").to_str().unwrap(),
                "--bin-out",
                empty_flash_out.join("f.bin").to_str().unwrap(),
                "--uf2-out",
                empty_flash_out.join("f.uf2").to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(fail_res.status.code(), Some(2));
        let stderr = String::from_utf8_lossy(&fail_res.stderr);
        assert!(
            stderr.contains("max_flash_bytes") && !stderr.contains('\x60'),
            "{stderr}"
        );
        assert!(fs::read_dir(&empty_flash_out).unwrap().next().is_none());
    }

    // (b) max_sram_bytes = 0 rejects --profile sensor-demo (~82 KB static SRAM) with exit code 2.
    let sensor_src = fs::read_to_string(example_path("trusted_sensor.bow")).unwrap();
    let sensor_proj = scratch.0.join("sensor_sram_proj");
    fs::create_dir_all(sensor_proj.join("src")).unwrap();
    fs::create_dir_all(sensor_proj.join("boards")).unwrap();
    fs::write(sensor_proj.join("src").join("main.bow"), &sensor_src).unwrap();
    fs::copy(&tie_file, sensor_proj.join("boards").join("feather.tie")).unwrap();
    let sensor_manifest = sensor_proj.join("bowfin.toml");
    fs::write(
        &sensor_manifest,
        format!(
            "[project]\n\
             name = \"sensor-probe\"\n\
             version = \"0.1.0\"\n\
             entry = \"src/main.bow\"\n\
             function = \"sample\"\n\
             \n\
             [target]\n\
             triple = \"thumbv7em-none-eabihf\"\n\
             tie = \"boards/feather.tie\"\n\
             sha3_256 = \"{tie_sha3}\"\n\
             trusted = true\n"
        ),
    )
    .unwrap();
    let empty_sram_out = scratch.0.join("empty_sram_violation");
    fs::create_dir_all(&empty_sram_out).unwrap();
    let sram_fail = Command::new(bin)
        .args([
            "build",
            "--manifest",
            sensor_manifest.to_str().unwrap(),
            "--profile",
            "sensor-demo",
            "--backend",
            "c",
            "-o",
            empty_sram_out.join("s.elf").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(sram_fail.status.code(), Some(2));
    let sram_stderr = String::from_utf8_lossy(&sram_fail.stderr);
    assert!(
        sram_stderr.contains("max_sram_bytes") && !sram_stderr.contains('\x60'),
        "{sram_stderr}"
    );
    assert!(fs::read_dir(&empty_sram_out).unwrap().next().is_none());

    // (c) F-266-04 live regression: an SWD-only Board Tie (uf2_family omitted,
    //     flash_origin = 0x08000000, and a non-256-byte-multiple flash_size sized
    //     tightly to the actual .bin image) succeeds under zero-flag bowfin build,
    //     emitting <project>.elf and <project>.bin without unsolicitedly emitting
    //     a family-less <project>.uf2 file.
    let measured_bin_len = u32::try_from(fs::read(&auto_bin).unwrap().len()).unwrap();
    let swd_non_256_flash_size = if (measured_bin_len & 0xFF) != 0 {
        measured_bin_len
    } else {
        measured_bin_len + 16
    };
    let swd_board_dir = scratch.0.join("swd_board_src");
    fs::create_dir_all(&swd_board_dir).unwrap();
    fs::write(
        swd_board_dir.join("tie.toml"),
        format!(
            "[tie]\n\
             schema = 1\n\
             name = \"stm32f4-swd\"\n\
             version = \"0.1.0\"\n\
             triple = \"thumbv7em-none-eabihf\"\n\
             chip = \"stm32f405rg\"\n\
             [memory]\n\
             flash_origin = 0x08000000\n\
             flash_size = {swd_non_256_flash_size}\n\
             sram_origin = 0x20000000\n\
             sram_size = 131072\n"
        ),
    )
    .unwrap();
    let swd_proj_dir = scratch.0.join("swd_app");
    fs::create_dir_all(swd_proj_dir.join("src")).unwrap();
    fs::create_dir_all(swd_proj_dir.join("boards")).unwrap();
    fs::write(swd_proj_dir.join("src").join("main.bow"), app_source).unwrap();
    let swd_tie_file = swd_proj_dir.join("boards").join("stm32f4-swd.tie");
    let swd_pack = Command::new(bin)
        .args([
            "tie",
            "pack",
            swd_board_dir.to_str().unwrap(),
            "-o",
            swd_tie_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(swd_pack.status.code(), Some(0));
    let swd_sha3 = sha3_256_hex(&fs::read(&swd_tie_file).unwrap());
    fs::write(
        swd_proj_dir.join("bowfin.toml"),
        format!(
            "[project]\n\
             name = \"swd-fw\"\n\
             version = \"0.1.0\"\n\
             entry = \"src/main.bow\"\n\
             [target]\n\
             triple = \"thumbv7em-none-eabihf\"\n\
             tie = \"boards/stm32f4-swd.tie\"\n\
             sha3_256 = \"{swd_sha3}\"\n\
             trusted = true\n"
        ),
    )
    .unwrap();
    let swd_zero_flag = Command::new(bin)
        .current_dir(&swd_proj_dir)
        .args(["build", "--print-sha3"])
        .output()
        .unwrap();
    assert_eq!(
        swd_zero_flag.status.code(),
        Some(0),
        "SWD non-UF2 zero-flag build failed:\n{}",
        String::from_utf8_lossy(&swd_zero_flag.stderr)
    );
    assert!(swd_proj_dir.join("swd-fw.elf").is_file());
    assert!(swd_proj_dir.join("swd-fw.bin").is_file());
    assert!(
        !swd_proj_dir.join("swd-fw.uf2").exists(),
        "non-UF2 Board Tie must not auto-emit a family-less .uf2 artifact"
    );
}

// Verify all PR #266 pre-staging review repairs (F-266-01 through F-266-05)
// through the shipped bowfin CLI executable across Linux and Windows hosts:
// 1. F-266-01: Bundled .bow modules containing refuted verified-function
//    contracts fail closed on bowfin tie pack (writing zero output),
//    bowfin tie verify, bowfin check --manifest, and bowfin verify --manifest.
// 2. F-266-02: Closed .tie archive entry allowlist rejects dotfiles (.DS_Store,
//    .swp), binary payloads (.exe, .bin), and nested sub/tie.toml files in both
//    bowfin tie pack and bowfin tie verify.
// 3. F-266-03: Canonical STORED ZIP header verification rejects archives with
//    mutated version_made_by, version_needed, ASCII UTF-8 flag bit, zeroed
//    mod_date, internal_file_attributes, or external_file_attributes.
// 4. F-266-04: UF2 Board Ties with flash_size < 256 or max_flash_bytes < 256
//    fail closed on bowfin tie pack / verify, while SWD Board Ties omitting
//    uf2_family succeed and reject explicit --uf2-out when flash_size < 256.
// 5. F-266-05: Untrusted TOML manifests containing escaped or raw control/ANSI
//    sequences (\u001b, \u0007, \b, \r) never leak raw control bytes onto stderr.
#[test]
fn f266_cli_repairs_enforce_bundled_contracts_closed_allowlist_uf2_bounds_and_safe_stderr() {
    use bowfin_compiler::hash::sha3_256_hex;
    use bowfin_compiler::tie::zip::encode_deterministic_stored_zip;

    let scratch = CliScratchDir::new("f266-cli-repairs");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    let base_tie_toml = "\
[tie]\n\
schema = 1\n\
name = \"feather-m4-can\"\n\
version = \"0.1.0\"\n\
triple = \"thumbv7em-none-eabihf\"\n\
chip = \"atsame51j19a\"\n\
[memory]\n\
flash_origin = 0x00004000\n\
flash_size = 507904\n\
sram_origin = 0x20000000\n\
sram_size = 196608\n\
uf2_family = 0x55114460\n";

    // 1. F-266-01: Refuted verified-function contract inside bundled board.bow.
    let refuted_bow = "\
// Refuted subtraction contract (missing step <= ch.level).\n\
type Duty = range 0..100;\n\
record Channel { level: Duty }\n\
verified function broken_dim(ch: &mut Channel, step: Duty)\n\
    requires step <= 100\n\
    ensures ch.level == old(ch.level) - step\n\
{\n\
    ch.level -= step;\n\
}\n\
fn status_led() -> Duty { return 13; }\n";

    let refuted_dir = scratch.0.join("refuted_board_dir");
    fs::create_dir_all(&refuted_dir).unwrap();
    fs::write(refuted_dir.join("tie.toml"), base_tie_toml).unwrap();
    fs::write(refuted_dir.join("board.bow"), refuted_bow).unwrap();
    let refuted_pack_out = scratch.0.join("refuted_pack.tie");
    let pack_refuted = Command::new(bin)
        .args([
            "tie",
            "pack",
            refuted_dir.to_str().unwrap(),
            "-o",
            refuted_pack_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(pack_refuted.status.code(), Some(2));
    assert!(!refuted_pack_out.exists());
    assert!(!pack_refuted.stderr.contains(&0x60));

    let forged_refuted_bytes = encode_deterministic_stored_zip(
        &[
            ("tie.toml".to_owned(), base_tie_toml.as_bytes().to_vec()),
            ("board.bow".to_owned(), refuted_bow.as_bytes().to_vec()),
        ],
        "forged_refuted.tie",
    )
    .unwrap();
    let proj_dir = scratch.0.join("refuted_proj");
    fs::create_dir_all(proj_dir.join("src")).unwrap();
    fs::create_dir_all(proj_dir.join("boards")).unwrap();
    let forged_refuted_tie = proj_dir.join("boards").join("refuted.tie");
    fs::write(&forged_refuted_tie, &forged_refuted_bytes).unwrap();

    let ver_refuted = Command::new(bin)
        .args(["tie", "verify", forged_refuted_tie.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(ver_refuted.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&ver_refuted.stderr)
        .contains("failed Tier-1 contract verification"));

    fs::write(
        proj_dir.join("src").join("main.bow"),
        "// Valid project entry.\ntype Duty = range 0..100;\nfn main() -> Duty { return 10; }\n",
    )
    .unwrap();
    let forged_sha3 = sha3_256_hex(&forged_refuted_bytes);
    let refuted_manifest = proj_dir.join("bowfin.toml");
    fs::write(
        &refuted_manifest,
        format!(
            "[project]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n\
             [target]\ntriple = \"thumbv7em-none-eabihf\"\ntie = \"boards/refuted.tie\"\n\
             sha3_256 = \"{forged_sha3}\"\ntrusted = true\n"
        ),
    )
    .unwrap();
    for cmd_args in [
        vec!["check", "--manifest", refuted_manifest.to_str().unwrap()],
        vec![
            "verify",
            "--require-proof",
            "--manifest",
            refuted_manifest.to_str().unwrap(),
        ],
    ] {
        let out = Command::new(bin).args(&cmd_args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{cmd_args:?}");
        assert!(!out.stderr.contains(&0x60));
    }

    // 2. F-266-02: Closed .tie allowlist rejects .DS_Store, .swp, .exe/.bin, and sub/tie.toml.
    for (idx, bad_entry) in [
        ".DS_Store",
        ".board.bow.swp",
        "payload.exe",
        "blob.bin",
        "sub/tie.toml",
    ]
    .iter()
    .enumerate()
    {
        let p_dir = scratch.0.join(format!("polluted_cli_{idx}"));
        fs::create_dir_all(&p_dir).unwrap();
        fs::write(p_dir.join("tie.toml"), base_tie_toml).unwrap();
        let full = p_dir.join(bad_entry);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&full, b"MZ_OR_JUNK_PAYLOAD").unwrap();

        let p_out = scratch.0.join(format!("polluted_cli_{idx}.tie"));
        let pack_p = Command::new(bin)
            .args([
                "tie",
                "pack",
                p_dir.to_str().unwrap(),
                "-o",
                p_out.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(pack_p.status.code(), Some(2), "entry={bad_entry}");
        assert!(!p_out.exists());

        let forged_p = encode_deterministic_stored_zip(
            &[
                ("tie.toml".to_owned(), base_tie_toml.as_bytes().to_vec()),
                ((*bad_entry).to_owned(), b"MZ_OR_JUNK_PAYLOAD".to_vec()),
            ],
            "polluted.tie",
        )
        .unwrap();
        let forged_p_file = scratch.0.join(format!("forged_polluted_{idx}.tie"));
        fs::write(&forged_p_file, &forged_p).unwrap();
        let ver_p = Command::new(bin)
            .args(["tie", "verify", forged_p_file.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(ver_p.status.code(), Some(2), "entry={bad_entry}");
        assert!(!ver_p.stderr.contains(&0x60));
    }

    // 3. F-266-03: Mutated ZIP header fields (setuid external_file_attributes, version_made_by, etc.)
    //    fail closed under bowfin tie verify.
    let clean_zip = encode_deterministic_stored_zip(
        &[
            (
                "board.bow".to_owned(),
                b"// board\ntype P = range 0..1;\n".to_vec(),
            ),
            ("tie.toml".to_owned(), base_tie_toml.as_bytes().to_vec()),
        ],
        "clean.tie",
    )
    .unwrap();
    let cd_pos = usize::try_from(u32::from_le_bytes(
        clean_zip[clean_zip.len() - 6..clean_zip.len() - 2]
            .try_into()
            .unwrap(),
    ))
    .unwrap();
    let mut mutated_hdr = clean_zip.clone();
    mutated_hdr[cd_pos + 4..cd_pos + 6].copy_from_slice(&0x033Fu16.to_le_bytes());
    let mutated_hdr_path = scratch.0.join("mutated_hdr.tie");
    fs::write(&mutated_hdr_path, &mutated_hdr).unwrap();
    let ver_hdr = Command::new(bin)
        .args(["tie", "verify", mutated_hdr_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(ver_hdr.status.code(), Some(2));
    assert!(!ver_hdr.stderr.contains(&0x60));

    // 4. F-266-04: UF2 tie.toml with flash_size = 192 (< 256) fails closed on bowfin tie pack,
    //    while SWD tie.toml (uf2_family omitted) with flash_size = 192 packs and verifies cleanly
    //    and rejects explicit --uf2-out with exit code 2.
    let tiny_uf2_dir = scratch.0.join("tiny_uf2_dir");
    fs::create_dir_all(&tiny_uf2_dir).unwrap();
    fs::write(
        tiny_uf2_dir.join("tie.toml"),
        base_tie_toml.replace("flash_size = 507904", "flash_size = 192"),
    )
    .unwrap();
    let tiny_uf2_out = scratch.0.join("tiny_uf2.tie");
    let pack_tiny_uf2 = Command::new(bin)
        .args([
            "tie",
            "pack",
            tiny_uf2_dir.to_str().unwrap(),
            "-o",
            tiny_uf2_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(pack_tiny_uf2.status.code(), Some(2));
    assert!(!tiny_uf2_out.exists());

    let tiny_swd_dir = scratch.0.join("tiny_swd_dir");
    fs::create_dir_all(&tiny_swd_dir).unwrap();
    fs::write(
        tiny_swd_dir.join("tie.toml"),
        base_tie_toml
            .replace("flash_size = 507904", "flash_size = 192")
            .replace("uf2_family = 0x55114460\n", ""),
    )
    .unwrap();
    let swd_proj = scratch.0.join("tiny_swd_proj");
    fs::create_dir_all(swd_proj.join("src")).unwrap();
    fs::create_dir_all(swd_proj.join("boards")).unwrap();
    let tiny_swd_tie = swd_proj.join("boards").join("tiny-swd.tie");
    let pack_swd = Command::new(bin)
        .args([
            "tie",
            "pack",
            tiny_swd_dir.to_str().unwrap(),
            "-o",
            tiny_swd_tie.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(pack_swd.status.code(), Some(0));
    let tiny_swd_sha3 = sha3_256_hex(&fs::read(&tiny_swd_tie).unwrap());
    fs::write(
        swd_proj.join("src").join("main.bow"),
        "// Entry.\ntype C = range 0..10;\nfn main() -> C { return 1; }\n",
    )
    .unwrap();
    let swd_manifest = swd_proj.join("bowfin.toml");
    fs::write(
        &swd_manifest,
        format!(
            "[project]\nname = \"swd\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n\
             [target]\ntriple = \"thumbv7em-none-eabihf\"\ntie = \"boards/tiny-swd.tie\"\n\
             sha3_256 = \"{tiny_swd_sha3}\"\ntrusted = true\n"
        ),
    )
    .unwrap();
    let explicit_uf2_fail = Command::new(bin)
        .args([
            "build",
            "--manifest",
            swd_manifest.to_str().unwrap(),
            "--backend",
            "llvm",
            "--uf2-out",
            scratch.0.join("bad.uf2").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(explicit_uf2_fail.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&explicit_uf2_fail.stderr).contains("256 bytes"));

    // 5. F-266-05: Untrusted .tie with ANSI/BEL/C1 escapes in tie.toml emits zero raw
    //    control characters onto stderr (other than the single trailing linefeed).
    let ansi_toml = base_tie_toml.replace(
        "feather-m4-can",
        "\\u001b[31mSPOOFED_TERMINAL_OUTPUT\\u0007\\u009b2J",
    );
    let evil_zip = encode_deterministic_stored_zip(
        &[("tie.toml".to_owned(), ansi_toml.as_bytes().to_vec())],
        "evil.tie",
    )
    .unwrap();
    let evil_tie_path = scratch.0.join("evil.tie");
    fs::write(&evil_tie_path, &evil_zip).unwrap();
    let evil_out = Command::new(bin)
        .args(["tie", "verify", evil_tie_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(evil_out.status.code(), Some(2));
    assert!(evil_out.stdout.is_empty());
    let stderr_text = std::str::from_utf8(&evil_out.stderr).unwrap();
    let trimmed_stderr = stderr_text.strip_suffix('\n').unwrap_or(stderr_text);
    assert!(
        !trimmed_stderr.chars().any(char::is_control),
        "stderr leaked raw control character: {stderr_text:?}"
    );
    assert!(!stderr_text.contains('\x60'));
}

// Verify Issue #267 cross-platform ValidatedOutputPath CLI choke-point and
// shared table-driven ADVERSARIAL_OUTPUT_PATH_MATRIX across every output-
// producing command, flag, and closed NativeTarget descriptor:
// 1. Primary bowfin build outputs (-o, --output, inline --emit-llvm / --emit-c,
//    and default stem-derived <stem>.bow outputs) across NativeTarget::ALL.
// 2. Freestanding Cortex-M4F firmware sidecar outputs (--bin-out and --uf2-out).
// 3. Board Tie packaging outputs (bowfin tie pack -o / --output) and forged
//    in-memory .tie archive verification (bowfin tie verify).
// 4. Non-regular existing destinations (directories, parent-is-regular-file,
//    and Unix symlinks / character devices).
// Proves every rejection exits 2 before invoking external toolchains (verified
// via a poison sentinel tool script), leaves zero partial outputs or temporary
// staging files in the working directory, and emits sanitized plain-text
// diagnostics containing zero raw control characters and zero 0x60 backticks.
#[test]
fn issue_267_cli_shared_adversarial_output_path_matrix_covers_all_commands_and_targets() {
    use std::fs;
    use std::process::Command;

    use bowfin_compiler::execution::NativeTarget;
    use bowfin_compiler::output_path::ADVERSARIAL_OUTPUT_PATH_MATRIX;
    use bowfin_compiler::tie::zip::{encode_deterministic_stored_zip, ZIP_FLAG_UTF8_PATH};

    let scratch = CliScratchDir::new("issue267-cli-matrix");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    let valid_bow_src =
        "// ordinary fixture\ntype Pct = range 0..100;\nfunction demo() -> Pct { return 7; }\n";
    let src_dir = scratch.0.join("inputs");
    fs::create_dir_all(&src_dir).unwrap();
    let ok_bow = src_dir.join("ok.bow");
    fs::write(&ok_bow, valid_bow_src).unwrap();

    let board_dir = src_dir.join("board");
    fs::create_dir_all(&board_dir).unwrap();
    let valid_tie_toml = "[tie]\n\
schema = 1\n\
name = \"feather-m4-can\"\n\
version = \"0.1.0\"\n\
triple = \"thumbv7em-none-eabihf\"\n\
chip = \"atsame51j19a\"\n\
[memory]\n\
flash_origin = 0x00004000\n\
flash_size = 507904\n\
sram_origin = 0x20000000\n\
sram_size = 196608\n\
uf2_family = 0x55114460\n";
    fs::write(board_dir.join("tie.toml"), valid_tie_toml).unwrap();
    fs::write(board_dir.join("board.bow"), valid_bow_src).unwrap();

    // Poison toolchain script that drops sentinel_invoked if bowfin ever spawns
    // llc or gcc instead of failing closed upfront at ValidatedOutputPath.
    let sentinel_marker = scratch.0.join("toolchain_was_invoked_marker");
    let poison_tool = if cfg!(windows) {
        let p = src_dir.join("poison_tool.cmd");
        fs::write(
            &p,
            format!(
                "@echo off\r\necho invoked > \"{}\"\r\nexit /b 1\r\n",
                sentinel_marker.display()
            ),
        )
        .unwrap();
        p
    } else {
        let p = src_dir.join("poison_tool.sh");
        fs::write(
            &p,
            format!(
                "#!/bin/sh\necho invoked > '{}'\nexit 1\n",
                sentinel_marker.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        p
    };

    let clean_work = scratch.0.join("clean_work");
    fs::create_dir_all(&clean_work).unwrap();

    let assert_rejected_cleanly =
        |out: &std::process::Output, expected_substr: &str, context: &str| {
            assert_eq!(
                out.status.code(),
                Some(2),
                "{context}: expected exit code 2, got {:?}\nstderr: {}",
                out.status.code(),
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                out.stdout.is_empty(),
                "{context}: expected empty stdout, got {:?}",
                String::from_utf8_lossy(&out.stdout)
            );
            let stderr_text = std::str::from_utf8(&out.stderr)
                .unwrap_or_else(|e| panic!("{context}: stderr must be valid UTF-8: {e}"));
            assert!(
                stderr_text.contains(expected_substr),
                "{context}: expected '{expected_substr}' in stderr '{stderr_text}'"
            );
            assert!(
                !stderr_text.as_bytes().contains(&0x60),
                "{context}: stderr leaked 0x60 backtick: {stderr_text}"
            );
            for raw_line in stderr_text.split('\n') {
                let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
                assert!(
                    !line.chars().any(char::is_control),
                    "{context}: stderr leaked raw control character: {stderr_text:?}"
                );
            }
            assert!(
                !sentinel_marker.exists(),
                "{context}: external toolchain must never be invoked before ValidatedOutputPath"
            );
            assert!(
                fs::read_dir(&clean_work).unwrap().next().is_none(),
                "{context}: clean_work must contain zero partial outputs or temp staging files"
            );
        };

    let cli_cases: Vec<_> = ADVERSARIAL_OUTPUT_PATH_MATRIX
        .iter()
        .filter(|c| !c.contains_nul_byte)
        .collect();
    assert_eq!(cli_cases.len(), 47);

    for case in cli_cases {
        // 1. Primary bowfin build -o <bad> (--backend c) and inline --emit-c <bad>
        //    across every closed NativeTarget in NativeTarget::ALL.
        for target in NativeTarget::ALL {
            let out_exec = Command::new(bin)
                .current_dir(&clean_work)
                .env("BOWFIN_LLC", &poison_tool)
                .env("BOWFIN_GCC", &poison_tool)
                .args([
                    "build",
                    ok_bow.to_str().unwrap(),
                    "--function",
                    "demo",
                    "--experimental-native",
                    "--target",
                    target.triple(),
                    "--backend",
                    "c",
                    "--llc",
                    poison_tool.to_str().unwrap(),
                    "--gcc",
                    poison_tool.to_str().unwrap(),
                    "-o",
                    case.rel_path,
                ])
                .output()
                .unwrap();
            assert_rejected_cleanly(
                &out_exec,
                case.expected_reason_substring,
                &format!("build -o [{} / {}]", target.triple(), case.id),
            );

            if !case.rel_path.starts_with('-') {
                let out_inline = Command::new(bin)
                    .current_dir(&clean_work)
                    .args([
                        "build",
                        ok_bow.to_str().unwrap(),
                        "--function",
                        "demo",
                        "--experimental-native",
                        "--target",
                        target.triple(),
                        "--emit-c",
                        case.rel_path,
                    ])
                    .output()
                    .unwrap();
                assert_rejected_cleanly(
                    &out_inline,
                    case.expected_reason_substring,
                    &format!("build --emit-c inline [{} / {}]", target.triple(), case.id),
                );
            }

            // Default stem-derived output path when input .bow carries the
            // adversarial stem (single-component cases without trailing spaces
            // or dots after .bow).
            if !case.tests_raw_prefix
                && !case.rel_path.contains('/')
                && !case.rel_path.contains('\\')
                && !case.rel_path.ends_with(' ')
                && !case.rel_path.ends_with('.')
            {
                let derived_bow_arg = format!("{}.bow", case.rel_path);
                let out_derived = Command::new(bin)
                    .current_dir(&clean_work)
                    .env("BOWFIN_LLC", &poison_tool)
                    .env("BOWFIN_GCC", &poison_tool)
                    .args([
                        "build",
                        &derived_bow_arg,
                        "--function",
                        "demo",
                        "--experimental-native",
                        "--target",
                        target.triple(),
                        "--backend",
                        "c",
                        "--gcc",
                        poison_tool.to_str().unwrap(),
                    ])
                    .output()
                    .unwrap();
                assert_rejected_cleanly(
                    &out_derived,
                    case.expected_reason_substring,
                    &format!("build stem-derived [{} / {}]", target.triple(), case.id),
                );
            }
        }

        // 2. Cortex-M4F firmware sidecar outputs (--bin-out and --uf2-out).
        let out_bin_sidecar = Command::new(bin)
            .current_dir(&clean_work)
            .args([
                "build",
                ok_bow.to_str().unwrap(),
                "--function",
                "demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--gcc",
                poison_tool.to_str().unwrap(),
                "-o",
                "valid_primary.elf",
                "--bin-out",
                case.rel_path,
            ])
            .output()
            .unwrap();
        assert_rejected_cleanly(
            &out_bin_sidecar,
            case.expected_reason_substring,
            &format!("build --bin-out [{}]", case.id),
        );

        let out_uf2_sidecar = Command::new(bin)
            .current_dir(&clean_work)
            .args([
                "build",
                ok_bow.to_str().unwrap(),
                "--function",
                "demo",
                "--experimental-native",
                "--target",
                "thumbv7em-none-eabihf",
                "--backend",
                "c",
                "--gcc",
                poison_tool.to_str().unwrap(),
                "--flash-origin",
                "0x00004000",
                "--flash-size",
                "507904",
                "-o",
                "valid_primary.elf",
                "--uf2-out",
                case.rel_path,
            ])
            .output()
            .unwrap();
        assert_rejected_cleanly(
            &out_uf2_sidecar,
            case.expected_reason_substring,
            &format!("build --uf2-out [{}]", case.id),
        );

        // 3. Board Tie packager destination (bowfin tie pack <dir> -o <bad>).
        let out_tie_pack = Command::new(bin)
            .current_dir(&clean_work)
            .args([
                "tie",
                "pack",
                board_dir.to_str().unwrap(),
                "-o",
                case.rel_path,
            ])
            .output()
            .unwrap();
        assert_rejected_cleanly(
            &out_tie_pack,
            case.expected_reason_substring,
            &format!("tie pack -o [{}]", case.id),
        );
    }

    // 4. Forged .tie archive containing a Windows-reserved entry ("CON.bow")
    //    is rejected by bowfin tie verify with exit code 2 and sanitized stderr.
    let mut forged_con_tie = encode_deterministic_stored_zip(
        &[
            ("aaa.bow".to_owned(), valid_bow_src.as_bytes().to_vec()),
            ("tie.toml".to_owned(), valid_tie_toml.as_bytes().to_vec()),
        ],
        "template.tie",
    )
    .unwrap();
    let cd_con = usize::try_from(u32::from_le_bytes(
        forged_con_tie[forged_con_tie.len() - 6..forged_con_tie.len() - 2]
            .try_into()
            .unwrap(),
    ))
    .unwrap();
    forged_con_tie[30..37].copy_from_slice(b"CON.bow");
    forged_con_tie[cd_con + 46..cd_con + 53].copy_from_slice(b"CON.bow");
    let _ = ZIP_FLAG_UTF8_PATH;
    let forged_con_path = src_dir.join("forged_con.tie");
    fs::write(&forged_con_path, &forged_con_tie).unwrap();

    let verify_con = Command::new(bin)
        .current_dir(&clean_work)
        .args(["tie", "verify", forged_con_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_rejected_cleanly(
        &verify_con,
        "Windows reserved device name 'CON'",
        "tie verify forged CON.bow",
    );

    // 5. Non-regular existing destinations (existing directory) fail closed
    //    before invoking external toolchains.
    let existing_dir_target = src_dir.join("existing_dir_out.tie");
    fs::create_dir_all(&existing_dir_target).unwrap();
    let dir_build_out = Command::new(bin)
        .current_dir(&clean_work)
        .args([
            "build",
            ok_bow.to_str().unwrap(),
            "--function",
            "demo",
            "--experimental-native",
            "--emit-c",
            "-o",
            existing_dir_target.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_rejected_cleanly(
        &dir_build_out,
        "existing directory",
        "build -o existing dir",
    );

    let dir_tie_out = Command::new(bin)
        .current_dir(&clean_work)
        .args([
            "tie",
            "pack",
            board_dir.to_str().unwrap(),
            "-o",
            existing_dir_target.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_rejected_cleanly(
        &dir_tie_out,
        "existing directory",
        "tie pack -o existing dir",
    );

    let parent_is_file_target = ok_bow.join("nested_under_regular_file.c");
    let parent_file_out = Command::new(bin)
        .current_dir(&clean_work)
        .args([
            "build",
            ok_bow.to_str().unwrap(),
            "--function",
            "demo",
            "--experimental-native",
            "--emit-c",
            "-o",
            parent_is_file_target.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_rejected_cleanly(
        &parent_file_out,
        "not a directory",
        "build -o under regular file parent",
    );

    // 6. bowfin.toml project mode with reserved [project].name ("CON") fails
    //    closed before invoking external toolchains.
    let bad_proj_dir = src_dir.join("bad_proj_con");
    fs::create_dir_all(&bad_proj_dir).unwrap();
    fs::write(bad_proj_dir.join("main.bow"), valid_bow_src).unwrap();
    fs::write(
        bad_proj_dir.join("bowfin.toml"),
        "[project]\nname = \"CON\"\nversion = \"0.1.0\"\nentry = \"main.bow\"\nfunction = \"demo\"\n",
    )
    .unwrap();
    let bad_proj_out = Command::new(bin)
        .current_dir(&clean_work)
        .env("BOWFIN_LLC", &poison_tool)
        .env("BOWFIN_GCC", &poison_tool)
        .args([
            "build",
            "--manifest",
            bad_proj_dir.join("bowfin.toml").to_str().unwrap(),
            "--emit-c",
        ])
        .output()
        .unwrap();
    assert_rejected_cleanly(
        &bad_proj_out,
        "Windows reserved device name 'CON'",
        "build --manifest with [project].name = CON",
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let sym_target = src_dir.join("sym_dest.c");
        symlink(&ok_bow, &sym_target).unwrap();
        let sym_build_out = Command::new(bin)
            .current_dir(&clean_work)
            .args([
                "build",
                ok_bow.to_str().unwrap(),
                "--function",
                "demo",
                "--experimental-native",
                "--emit-c",
                "-o",
                sym_target.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_rejected_cleanly(&sym_build_out, "symbolic link", "build -o existing symlink");

        // Zero-flag bowfin.toml project living inside an AUX/ directory on Unix
        // rejects derived AUX/<name>.c output via ValidatedOutputPath.
        let aux_proj_dir = src_dir.join("AUX");
        fs::create_dir_all(&aux_proj_dir).unwrap();
        fs::write(aux_proj_dir.join("main.bow"), valid_bow_src).unwrap();
        fs::write(
            aux_proj_dir.join("bowfin.toml"),
            "[project]\nname = \"clean_app\"\nversion = \"0.1.0\"\nentry = \"main.bow\"\nfunction = \"demo\"\n",
        )
        .unwrap();
        let aux_proj_out = Command::new(bin)
            .current_dir(&clean_work)
            .args([
                "build",
                "--manifest",
                aux_proj_dir.join("bowfin.toml").to_str().unwrap(),
                "--emit-c",
            ])
            .output()
            .unwrap();
        assert_rejected_cleanly(
            &aux_proj_out,
            "Windows reserved device name 'AUX'",
            "build --manifest inside AUX/ parent directory",
        );
        assert!(!aux_proj_dir.join("clean_app.c").exists());
    }
}

// Regression suite for PR #268 review repairs ([F-268-01] and [F-268-03]):
// 1. [F-268-01]: Out-of-directory bowfin build --manifest hello/bowfin.toml
//    without -o (where <dir> equals [project].name and caller CWD also contains
//    hello.c, hello.ll, and hello.exe directories) validates the joined
//    <project_root>/<derived> output path rather than inspecting <ws>/hello in
//    caller CWD, succeeding across --emit-c, --emit-llvm, and hosted native
//    executable mode (--experimental-native --backend c).
// 2. [F-268-03] Case A: Output paths beneath a dangling symbolic-link parent
//    (direct or nested) or symlink-to-regular-file parent fail closed with exit
//    code 2 inside ValidatedOutputPath before external toolchains execute.
// 3. [F-268-03] Case B: Output paths beneath a symbolic-link parent resolving
//    into a Windows-reserved directory name (alias_dir -> AUX, single-hop or
//    multi-hop, relative or absolute, new or pre-existing leaf file) fail
//    closed with exit code 2 without writing into AUX/ or invoking toolchains,
//    while a symbolic-link parent targeting a portable directory succeeds.
#[test]
fn f268_cli_repairs_enforce_out_of_dir_manifest_builds_and_symlink_ancestor_guards() {
    use std::fs;
    use std::process::Command;

    use bowfin_compiler::execution::NativeTarget;

    let scratch = CliScratchDir::new("f268-cli-repairs");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    // 1. [F-268-01] Out-of-directory project workspace <ws>/hello/bowfin.toml
    //    with [project] name = "hello" and colliding CWD directories in <ws>/.
    let ws_dir = scratch.0.join("ws");
    let hello_dir = ws_dir.join("hello");
    fs::create_dir_all(hello_dir.join("src")).unwrap();
    fs::create_dir_all(ws_dir.join("hello.c")).unwrap();
    fs::create_dir_all(ws_dir.join("hello.ll")).unwrap();
    fs::create_dir_all(ws_dir.join("hello.exe")).unwrap();

    let hello_src =
        "// [F-268-01] out-of-directory project build\ntype Small = range 0..10;\nfn main() -> Small { return 1; }\n";
    fs::write(hello_dir.join("src").join("main.bow"), hello_src).unwrap();
    fs::write(
        hello_dir.join("bowfin.toml"),
        "[project]\nname = \"hello\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n",
    )
    .unwrap();

    let out_emit_c = Command::new(bin)
        .current_dir(&ws_dir)
        .args(["build", "--manifest", "hello/bowfin.toml", "--emit-c"])
        .output()
        .unwrap();
    assert_eq!(
        out_emit_c.status.code(),
        Some(0),
        "out-of-dir --emit-c failed: {}",
        String::from_utf8_lossy(&out_emit_c.stderr)
    );
    assert!(hello_dir.join("hello.c").is_file());

    let out_emit_ll = Command::new(bin)
        .current_dir(&ws_dir)
        .args(["build", "--manifest", "hello/bowfin.toml", "--emit-llvm"])
        .output()
        .unwrap();
    assert_eq!(
        out_emit_ll.status.code(),
        Some(0),
        "out-of-dir --emit-llvm failed: {}",
        String::from_utf8_lossy(&out_emit_ll.stderr)
    );
    assert!(hello_dir.join("hello.ll").is_file());

    // Hosted native executable mode (--experimental-native --backend c) from
    // <ws>/ without -o:
    // (a) Deterministic cross-host probe proving ValidatedOutputPath accepts
    //     <ws>/hello/hello (or hello.exe) and reaches toolchain invocation
    //     rather than falsely failing with "existing directory" on <ws>/hello.
    if let Some(host_target) = NativeTarget::host() {
        let probe_dir = scratch.0.join("probe_tools");
        fs::create_dir_all(&probe_dir).unwrap();
        let reached_gcc_marker = probe_dir.join("reached_gcc_marker");
        let probe_gcc = if cfg!(windows) {
            let p = probe_dir.join("probe_gcc.cmd");
            fs::write(
                &p,
                format!(
                    "@echo off\r\necho reached > \"{}\"\r\nexit /b 1\r\n",
                    reached_gcc_marker.display()
                ),
            )
            .unwrap();
            p
        } else {
            let p = probe_dir.join("probe_gcc.sh");
            fs::write(
                &p,
                format!(
                    "#!/bin/sh\necho reached > '{}'\nexit 1\n",
                    reached_gcc_marker.display()
                ),
            )
            .unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
            }
            p
        };

        let probe_exec = Command::new(bin)
            .current_dir(&ws_dir)
            .args([
                "build",
                "--manifest",
                "hello/bowfin.toml",
                "--experimental-native",
                "--backend",
                "c",
                "--gcc",
                probe_gcc.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        let probe_stderr = String::from_utf8_lossy(&probe_exec.stderr);
        assert!(
            !probe_stderr.contains("existing directory"),
            "ValidatedOutputPath falsely matched CWD directory <ws>/hello: {probe_stderr}"
        );
        assert!(
            reached_gcc_marker.exists(),
            "expected ValidatedOutputPath to admit <ws>/hello/hello{} and reach gcc; stderr: {probe_stderr}",
            host_target.executable_suffix()
        );

        // (b) When authentic GNU gcc is installed on the host (true on both
        //     ubuntu-latest and windows-2022 CI runners), build and execute the
        //     real native binary <ws>/hello/hello (or hello.exe) end-to-end.
        let gcc_cmd =
            std::env::var_os("BOWFIN_GCC").unwrap_or_else(|| std::ffi::OsString::from("gcc"));
        let has_authentic_gnu_gcc = Command::new(&gcc_cmd)
            .arg("-v")
            .output()
            .map(|o| {
                let combined = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr)
                )
                .to_ascii_lowercase();
                o.status.success()
                    && combined.contains("gcc version")
                    && !combined.contains("clang version")
            })
            .unwrap_or(false);

        if has_authentic_gnu_gcc {
            let expected_exe = hello_dir.join(format!("hello{}", host_target.executable_suffix()));
            let live_build = Command::new(bin)
                .current_dir(&ws_dir)
                .args([
                    "build",
                    "--manifest",
                    "hello/bowfin.toml",
                    "--experimental-native",
                    "--backend",
                    "c",
                ])
                .output()
                .unwrap();
            assert_eq!(
                live_build.status.code(),
                Some(0),
                "live out-of-dir hosted native build failed: {}",
                String::from_utf8_lossy(&live_build.stderr)
            );
            assert!(
                expected_exe.is_file(),
                "expected materialized executable at {}",
                expected_exe.display()
            );
            let live_run = Command::new(&expected_exe).output().unwrap();
            assert_eq!(live_run.status.code(), Some(0));
            assert_eq!(live_run.stdout, b"Small(1)\n");
        }
    }

    // 2. [F-268-03] Unix ancestor symlink reproducers (Case A dangling symlink
    //    parent and Case B symlinked parent resolving into AUX/).
    #[cfg(unix)]
    {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let sym_work = scratch.0.join("sym_work");
        fs::create_dir_all(&sym_work).unwrap();
        let ok_bow = sym_work.join("ok.bow");
        fs::write(&ok_bow, hello_src).unwrap();

        let board_dir = sym_work.join("board");
        fs::create_dir_all(&board_dir).unwrap();
        fs::write(
            board_dir.join("tie.toml"),
            "[tie]\nschema = 1\nname = \"feather-m4-can\"\nversion = \"0.1.0\"\ntriple = \"thumbv7em-none-eabihf\"\nchip = \"atsame51j19a\"\n[memory]\nflash_origin = 0x00004000\nflash_size = 507904\nsram_origin = 0x20000000\nsram_size = 196608\nuf2_family = 0x55114460\n",
        )
        .unwrap();
        fs::write(board_dir.join("board.bow"), hello_src).unwrap();

        let poison_marker = scratch.0.join("f268_03_poison_invoked");
        let poison_gcc = scratch.0.join("poison_gcc.sh");
        fs::write(
            &poison_gcc,
            format!(
                "#!/bin/sh\necho invoked > '{}'\nexit 1\n",
                poison_marker.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&poison_gcc, fs::Permissions::from_mode(0o755)).unwrap();

        // Case A: Dangling-symlink parent and symlink-to-file parent must fail
        // closed with exit code 2 before external gcc is ever spawned.
        let dangling_dir = sym_work.join("dangling_dir");
        symlink(sym_work.join("does_not_exist_target"), &dangling_dir).unwrap();

        let file_link_dir = sym_work.join("file_link_dir");
        symlink(&ok_bow, &file_link_dir).unwrap();

        for (out_arg, expected_reason) in [
            ("dangling_dir/out_bin", "dangling or broken symbolic link"),
            (
                "dangling_dir/nested/out_bin",
                "dangling or broken symbolic link",
            ),
            ("file_link_dir/out_bin", "not a directory"),
        ] {
            let res = Command::new(bin)
                .current_dir(&sym_work)
                .env("BOWFIN_GCC", &poison_gcc)
                .args([
                    "build",
                    "ok.bow",
                    "--function",
                    "main",
                    "--experimental-native",
                    "--backend",
                    "c",
                    "--gcc",
                    poison_gcc.to_str().unwrap(),
                    "-o",
                    out_arg,
                ])
                .output()
                .unwrap();
            assert_eq!(res.status.code(), Some(2), "{out_arg}");
            assert!(res.stdout.is_empty(), "{out_arg}");
            let stderr_text = String::from_utf8_lossy(&res.stderr);
            assert!(
                stderr_text.contains(expected_reason),
                "case '{out_arg}': expected '{expected_reason}' in '{stderr_text}'"
            );
            assert!(!stderr_text.as_bytes().contains(&0x60), "{stderr_text}");
            assert!(
                !poison_marker.exists(),
                "case '{out_arg}' spawned external gcc despite invalid symlink parent"
            );
        }

        let tie_dangling = Command::new(bin)
            .current_dir(&sym_work)
            .args([
                "tie",
                "pack",
                board_dir.to_str().unwrap(),
                "-o",
                "dangling_dir/out.tie",
            ])
            .output()
            .unwrap();
        assert_eq!(tie_dangling.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&tie_dangling.stderr)
            .contains("dangling or broken symbolic link"));

        // Case B: Symlinked parent directory targeting AUX/ (relative, absolute,
        // multi-hop, and pre-existing leaf inside AUX/) must fail closed with
        // exit code 2 without writing AUX/out.c or spawning external gcc.
        let aux_dir = sym_work.join("AUX");
        fs::create_dir_all(aux_dir.join("sub")).unwrap();
        fs::write(aux_dir.join("preexisting.c"), b"/* sentinel */\n").unwrap();

        symlink(std::path::Path::new("AUX"), sym_work.join("alias_dir")).unwrap();
        symlink(&aux_dir, sym_work.join("abs_alias_dir")).unwrap();
        symlink(
            std::path::Path::new("alias_dir/sub"),
            sym_work.join("multihop_dir"),
        )
        .unwrap();

        for bad_out in [
            "alias_dir/out.c",
            "alias_dir/preexisting.c",
            "abs_alias_dir/out.c",
            "multihop_dir/out.c",
        ] {
            let emit_res = Command::new(bin)
                .current_dir(&sym_work)
                .args([
                    "build",
                    "ok.bow",
                    "--function",
                    "main",
                    "--experimental-native",
                    "--emit-c",
                    "-o",
                    bad_out,
                ])
                .output()
                .unwrap();
            assert_eq!(emit_res.status.code(), Some(2), "{bad_out}");
            let stderr_text = String::from_utf8_lossy(&emit_res.stderr);
            assert!(
                stderr_text.contains("Windows reserved device name 'AUX'"),
                "case '{bad_out}': unexpected stderr '{stderr_text}'"
            );
            assert!(!stderr_text.as_bytes().contains(&0x60), "{stderr_text}");

            let exec_res = Command::new(bin)
                .current_dir(&sym_work)
                .env("BOWFIN_GCC", &poison_gcc)
                .args([
                    "build",
                    "ok.bow",
                    "--function",
                    "main",
                    "--experimental-native",
                    "--backend",
                    "c",
                    "--gcc",
                    poison_gcc.to_str().unwrap(),
                    "-o",
                    bad_out,
                ])
                .output()
                .unwrap();
            assert_eq!(exec_res.status.code(), Some(2), "{bad_out}");
            assert!(!poison_marker.exists(), "{bad_out} invoked external gcc");
        }
        assert!(!aux_dir.join("out.c").exists());
        assert!(!aux_dir.join("sub").join("out.c").exists());
        assert_eq!(
            fs::read(aux_dir.join("preexisting.c")).unwrap(),
            b"/* sentinel */\n"
        );

        let tie_aux = Command::new(bin)
            .current_dir(&sym_work)
            .args([
                "tie",
                "pack",
                board_dir.to_str().unwrap(),
                "-o",
                "alias_dir/board.tie",
            ])
            .output()
            .unwrap();
        assert_eq!(tie_aux.status.code(), Some(2));
        assert!(
            String::from_utf8_lossy(&tie_aux.stderr).contains("Windows reserved device name 'AUX'")
        );
        assert!(!aux_dir.join("board.tie").exists());

        // Positive control: symlinked parent directory targeting a valid
        // portable directory succeeds cleanly.
        let valid_real_dir = sym_work.join("portable_out_dir");
        fs::create_dir_all(&valid_real_dir).unwrap();
        symlink(
            std::path::Path::new("portable_out_dir"),
            sym_work.join("portable_alias"),
        )
        .unwrap();
        let ok_sym_dir = Command::new(bin)
            .current_dir(&sym_work)
            .args([
                "build",
                "ok.bow",
                "--function",
                "main",
                "--experimental-native",
                "--emit-c",
                "-o",
                "portable_alias/out.c",
            ])
            .output()
            .unwrap();
        assert_eq!(
            ok_sym_dir.status.code(),
            Some(0),
            "valid symlinked directory output failed: {}",
            String::from_utf8_lossy(&ok_sym_dir.stderr)
        );
        assert!(valid_real_dir.join("out.c").is_file());
    }
}

// Regression suite for Issue #269 / Sarah [F-268-05]:
// Verify that when bowfin executes from <outside_root>/ws (strictly outside
// std::env::temp_dir()), a pre-existing absolute symbolic-link ancestor
// pointing outside both current_dir() and temp_dir() into a clean-named
// subdirectory under a Windows-reserved directory name (such as
// <outside_root>/AUX/subdir, plus multi-hop indirect and boomerang variants)
// fails closed with exit code 2 ("Windows reserved device name 'AUX'") across
// bowfin build (--emit-c and --experimental-native --backend c with a poison
// gcc sentinel proving external gcc is never invoked) and bowfin tie pack,
// matching relative symlink behavior while preserving valid out-of-tree
// portable directory symlinks.
#[test]
fn issue_269_cli_rejects_out_of_tree_absolute_symlink_ancestors_under_reserved_dirs() {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static ISSUE_269_CLI_SEQ: AtomicU64 = AtomicU64::new(0);

    let bin = env!("CARGO_BIN_EXE_bowfin");
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root parent of compiler/");
    let outside_base: PathBuf = workspace_root.join("target").join(format!(
        "bowfin-issue-269-cli-{}-{}",
        std::process::id(),
        ISSUE_269_CLI_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&outside_base).unwrap();
    let scratch = CliScratchDir(outside_base);

    let tmp_dir = std::env::temp_dir();
    let canon_tmp = fs::canonicalize(&tmp_dir).unwrap_or_else(|_| tmp_dir.clone());
    let canon_root = fs::canonicalize(&scratch.0).unwrap_or_else(|_| scratch.0.clone());
    assert!(
        !scratch.0.starts_with(&tmp_dir) && !canon_root.starts_with(&canon_tmp),
        "Issue #269 CLI scratch root must reside outside std::env::temp_dir()"
    );

    // On Windows, fs::canonicalize prepends the \\?\ extended-length verbatim
    // prefix, which ValidatedOutputPath::new intentionally rejects upfront at
    // the verbatim-namespace gate before inspecting individual path segments.
    // Keep the Windows CLI root as the ordinary rooted drive path (scratch.0)
    // while using canon_root on Unix so intermediate ancestor symlinks above
    // target/ do not confound the fixture.
    #[cfg(windows)]
    let test_root = scratch.0.clone();
    #[cfg(not(windows))]
    let test_root = canon_root.clone();

    let ws_dir = test_root.join("ws");
    fs::create_dir_all(&ws_dir).unwrap();

    let ok_src =
        "// Issue #269 CLI fixture\ntype Small = range 0..10;\nfn main() -> Small { return 1; }\n";
    fs::write(ws_dir.join("ok.bow"), ok_src).unwrap();

    let poison_marker = test_root.join("issue_269_poison_gcc_invoked");

    #[cfg(windows)]
    {
        let poison_gcc = test_root.join("poison_gcc.cmd");
        fs::write(
            &poison_gcc,
            format!(
                "@echo off\r\necho invoked > \"{}\"\r\nexit /b 1\r\n",
                poison_marker.display()
            ),
        )
        .unwrap();

        for bad_abs_out in [
            test_root.join("AUX").join("subdir").join("out.exe"),
            test_root.join("com1.dir").join("subdir").join("out.exe"),
        ] {
            let res = Command::new(bin)
                .current_dir(&ws_dir)
                .env("BOWFIN_GCC", &poison_gcc)
                .args([
                    "build",
                    "ok.bow",
                    "--function",
                    "main",
                    "--experimental-native",
                    "--backend",
                    "c",
                    "--gcc",
                    poison_gcc.to_str().unwrap(),
                    "-o",
                    bad_abs_out.to_str().unwrap(),
                ])
                .output()
                .unwrap();
            assert_eq!(res.status.code(), Some(2), "{}", bad_abs_out.display());
            assert!(res.stdout.is_empty());
            let stderr_text = String::from_utf8_lossy(&res.stderr);
            assert!(
                stderr_text.contains("Windows reserved device name"),
                "{stderr_text}"
            );
            assert!(!stderr_text.as_bytes().contains(&0x60), "{stderr_text}");
            assert!(!poison_marker.exists(), "external gcc must not be invoked");
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let poison_gcc = canon_root.join("poison_gcc.sh");
        fs::write(
            &poison_gcc,
            format!(
                "#!/bin/sh\necho invoked > '{}'\nexit 1\n",
                poison_marker.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&poison_gcc, fs::Permissions::from_mode(0o755)).unwrap();

        let board_dir = ws_dir.join("board");
        fs::create_dir_all(&board_dir).unwrap();
        fs::write(
            board_dir.join("tie.toml"),
            "[tie]\nschema = 1\nname = \"feather-m4-can\"\nversion = \"0.1.0\"\ntriple = \"thumbv7em-none-eabihf\"\nchip = \"atsame51j19a\"\n[memory]\nflash_origin = 0x00004000\nflash_size = 507904\nsram_origin = 0x20000000\nsram_size = 196608\nuf2_family = 0x55114460\n",
        )
        .unwrap();
        fs::write(board_dir.join("board.bow"), ok_src).unwrap();

        // Sibling directories under canon_root (<root>/AUX/subdir and
        // <root>/clean_ext/subdir) sit strictly outside both ws_dir
        // (current_dir of child bowfin process) and std::env::temp_dir().
        let aux_sub = canon_root.join("AUX").join("subdir");
        let clean_sub = canon_root.join("clean_ext").join("subdir");
        fs::create_dir_all(&aux_sub).unwrap();
        fs::create_dir_all(&clean_sub).unwrap();
        assert!(!aux_sub.starts_with(&ws_dir));
        assert!(!aux_sub.starts_with(&canon_tmp));

        // 1-hop absolute symlink (<ws>/abs_sub_alias -> <root>/AUX/subdir),
        // matching 1-hop relative symlink (<ws>/rel_sub_alias -> ../AUX/subdir),
        // 2-hop indirect symlink (<ws>/indirect_sub_alias -> ../hop_aux/subdir
        // where <root>/hop_aux -> AUX), and 2-hop boomerang symlink
        // (<ws>/boomerang_sub_alias -> <root>/AUX/hop_clean -> <root>/clean_ext/subdir).
        symlink(&aux_sub, ws_dir.join("abs_sub_alias")).unwrap();
        symlink(Path::new("../AUX/subdir"), ws_dir.join("rel_sub_alias")).unwrap();
        symlink(Path::new("AUX"), canon_root.join("hop_aux")).unwrap();
        symlink(
            Path::new("../hop_aux/subdir"),
            ws_dir.join("indirect_sub_alias"),
        )
        .unwrap();
        let hop_clean = canon_root.join("AUX").join("hop_clean");
        symlink(&clean_sub, &hop_clean).unwrap();
        symlink(&hop_clean, ws_dir.join("boomerang_sub_alias")).unwrap();

        for alias_name in [
            "abs_sub_alias",
            "rel_sub_alias",
            "indirect_sub_alias",
            "boomerang_sub_alias",
        ] {
            let emit_arg = format!("{alias_name}/out.c");
            let emit_res = Command::new(bin)
                .current_dir(&ws_dir)
                .args([
                    "build",
                    "ok.bow",
                    "--function",
                    "main",
                    "--experimental-native",
                    "--emit-c",
                    "-o",
                    &emit_arg,
                ])
                .output()
                .unwrap();
            assert_eq!(
                emit_res.status.code(),
                Some(2),
                "case '{emit_arg}' unexpectedly exited {:?}: {}",
                emit_res.status.code(),
                String::from_utf8_lossy(&emit_res.stderr)
            );
            assert!(emit_res.stdout.is_empty(), "{emit_arg}");
            let emit_stderr = String::from_utf8_lossy(&emit_res.stderr);
            assert!(
                emit_stderr.contains("Windows reserved device name 'AUX'"),
                "case '{emit_arg}': unexpected stderr '{emit_stderr}'"
            );
            assert!(!emit_stderr.as_bytes().contains(&0x60), "{emit_stderr}");

            let exec_arg = format!("{alias_name}/out_bin");
            let exec_res = Command::new(bin)
                .current_dir(&ws_dir)
                .env("BOWFIN_GCC", &poison_gcc)
                .args([
                    "build",
                    "ok.bow",
                    "--function",
                    "main",
                    "--experimental-native",
                    "--backend",
                    "c",
                    "--gcc",
                    poison_gcc.to_str().unwrap(),
                    "-o",
                    &exec_arg,
                ])
                .output()
                .unwrap();
            assert_eq!(exec_res.status.code(), Some(2), "{exec_arg}");
            assert!(exec_res.stdout.is_empty(), "{exec_arg}");
            let exec_stderr = String::from_utf8_lossy(&exec_res.stderr);
            assert!(
                exec_stderr.contains("Windows reserved device name 'AUX'"),
                "case '{exec_arg}': unexpected stderr '{exec_stderr}'"
            );
            assert!(!exec_stderr.as_bytes().contains(&0x60), "{exec_stderr}");
            assert!(
                !poison_marker.exists(),
                "case '{exec_arg}' spawned external gcc despite reserved symlink ancestor"
            );

            let tie_arg = format!("{alias_name}/board.tie");
            let tie_res = Command::new(bin)
                .current_dir(&ws_dir)
                .args(["tie", "pack", "board", "-o", &tie_arg])
                .output()
                .unwrap();
            assert_eq!(tie_res.status.code(), Some(2), "{tie_arg}");
            let tie_stderr = String::from_utf8_lossy(&tie_res.stderr);
            assert!(
                tie_stderr.contains("Windows reserved device name 'AUX'"),
                "case '{tie_arg}': unexpected stderr '{tie_stderr}'"
            );
            assert!(!tie_stderr.as_bytes().contains(&0x60), "{tie_stderr}");
        }

        assert!(!aux_sub.join("out.c").exists());
        assert!(!aux_sub.join("out_bin").exists());
        assert!(!aux_sub.join("board.tie").exists());

        // Positive control: out-of-workspace, out-of-temp_dir absolute symlink
        // targeting a clean portable subdirectory succeeds cleanly.
        symlink(&clean_sub, ws_dir.join("abs_clean_sub_alias")).unwrap();
        let clean_res = Command::new(bin)
            .current_dir(&ws_dir)
            .args([
                "build",
                "ok.bow",
                "--function",
                "main",
                "--experimental-native",
                "--emit-c",
                "-o",
                "abs_clean_sub_alias/out.c",
            ])
            .output()
            .unwrap();
        assert_eq!(
            clean_res.status.code(),
            Some(0),
            "clean out-of-tree absolute symlink failed: {}",
            String::from_utf8_lossy(&clean_res.stderr)
        );
        assert!(clean_sub.join("out.c").is_file());
    }
}

// Regression suite for Sarah [O-270-01] (PR #270 comment 8245633434):
// Verify end-to-end CLI fail-closed exit code 2 (with a poison gcc sentinel
// proving external toolchains are never spawned) when an output path traverses
// a multi-segment indirect boomerang symlink chain that enters a Windows-reserved
// directory and escapes back into a clean portable directory before the final
// leaf parent (for example, ind_hop_a -> AUX, AUX/escape_back_clean ->
// <root>/portable_out, and ws/indirect_boomerang_clean ->
// ../ind_hop_a/escape_back_clean/subdir), while preserving clean multi-segment
// indirect symlink chains.
#[test]
fn o270_01_cli_rejects_multi_segment_indirect_boomerang_symlink_transit() {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static O270_01_CLI_SEQ: AtomicU64 = AtomicU64::new(0);

    let bin = env!("CARGO_BIN_EXE_bowfin");
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root parent of compiler/");
    let outside_base: PathBuf = workspace_root.join("target").join(format!(
        "bowfin-o270-01-cli-{}-{}",
        std::process::id(),
        O270_01_CLI_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&outside_base).unwrap();
    let scratch = CliScratchDir(outside_base);

    let tmp_dir = std::env::temp_dir();
    let canon_tmp = fs::canonicalize(&tmp_dir).unwrap_or_else(|_| tmp_dir.clone());
    let canon_root = fs::canonicalize(&scratch.0).unwrap_or_else(|_| scratch.0.clone());
    assert!(
        !scratch.0.starts_with(&tmp_dir) && !canon_root.starts_with(&canon_tmp),
        "[O-270-01] CLI scratch root must reside outside std::env::temp_dir()"
    );

    #[cfg(windows)]
    let test_root = scratch.0.clone();
    #[cfg(not(windows))]
    let test_root = canon_root.clone();

    let ws_dir = test_root.join("ws");
    fs::create_dir_all(&ws_dir).unwrap();

    let ok_src =
        "// [O-270-01] CLI fixture\ntype Small = range 0..10;\nfn main() -> Small { return 1; }\n";
    fs::write(ws_dir.join("ok.bow"), ok_src).unwrap();

    let poison_marker = test_root.join("o270_01_poison_gcc_invoked");

    #[cfg(windows)]
    {
        let poison_gcc = test_root.join("poison_gcc.cmd");
        fs::write(
            &poison_gcc,
            format!(
                "@echo off\r\necho invoked > \"{}\"\r\nexit /b 1\r\n",
                poison_marker.display()
            ),
        )
        .unwrap();

        let bad_boomerang_path = test_root
            .join("AUX")
            .join("escape_back_clean")
            .join("..")
            .join("..")
            .join("portable_out")
            .join("subdir")
            .join("ib.exe");
        let res = Command::new(bin)
            .current_dir(&ws_dir)
            .env("BOWFIN_GCC", &poison_gcc)
            .args([
                "build",
                "ok.bow",
                "--function",
                "main",
                "--experimental-native",
                "--backend",
                "c",
                "--gcc",
                poison_gcc.to_str().unwrap(),
                "-o",
                bad_boomerang_path.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(
            res.status.code(),
            Some(2),
            "{}",
            bad_boomerang_path.display()
        );
        assert!(res.stdout.is_empty());
        let stderr_text = String::from_utf8_lossy(&res.stderr);
        assert!(
            stderr_text.contains("Windows reserved device name 'AUX'"),
            "{stderr_text}"
        );
        assert!(!stderr_text.as_bytes().contains(&0x60), "{stderr_text}");
        assert!(!poison_marker.exists(), "external gcc must not be invoked");
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let poison_gcc = canon_root.join("poison_gcc.sh");
        fs::write(
            &poison_gcc,
            format!(
                "#!/bin/sh\necho invoked > '{}'\nexit 1\n",
                poison_marker.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&poison_gcc, fs::Permissions::from_mode(0o755)).unwrap();

        let board_dir = ws_dir.join("board");
        fs::create_dir_all(&board_dir).unwrap();
        fs::write(
            board_dir.join("tie.toml"),
            "[tie]\nschema = 1\nname = \"feather-m4-can\"\nversion = \"0.1.0\"\ntriple = \"thumbv7em-none-eabihf\"\nchip = \"atsame51j19a\"\n[memory]\nflash_origin = 0x00004000\nflash_size = 507904\nsram_origin = 0x20000000\nsram_size = 196608\nuf2_family = 0x55114460\n",
        )
        .unwrap();
        fs::write(board_dir.join("board.bow"), ok_src).unwrap();

        let aux_dir = canon_root.join("AUX");
        let portable_out = canon_root.join("portable_out");
        let portable_sub = portable_out.join("subdir");
        let clean_mid = canon_root.join("clean_mid");
        let clean_primary_dir = ws_dir.join("clean_primary");
        fs::create_dir_all(&aux_dir).unwrap();
        fs::create_dir_all(&portable_sub).unwrap();
        fs::create_dir_all(&clean_mid).unwrap();
        fs::create_dir_all(&clean_primary_dir).unwrap();

        // Exact [O-270-01] reproducer + nested proper-prefix + '..'-climb variants:
        symlink(Path::new("AUX"), canon_root.join("ind_hop_a")).unwrap();
        symlink(&portable_out, aux_dir.join("escape_back_clean")).unwrap();
        symlink(
            Path::new("../ind_hop_a/escape_back_clean/subdir"),
            ws_dir.join("indirect_boomerang_clean"),
        )
        .unwrap();

        symlink(
            aux_dir.join("escape_back_clean"),
            canon_root.join("ind_hop_b"),
        )
        .unwrap();
        symlink(
            Path::new("../ind_hop_b/subdir"),
            ws_dir.join("nested_boomerang_clean"),
        )
        .unwrap();

        symlink(
            Path::new("../ind_hop_a/../portable_out/subdir"),
            ws_dir.join("dotdot_boomerang_clean"),
        )
        .unwrap();

        for alias_name in [
            "indirect_boomerang_clean",
            "nested_boomerang_clean",
            "dotdot_boomerang_clean",
        ] {
            let emit_arg = format!("{alias_name}/ib.c");
            let emit_res = Command::new(bin)
                .current_dir(&ws_dir)
                .args([
                    "build",
                    "ok.bow",
                    "--function",
                    "main",
                    "--experimental-native",
                    "--emit-c",
                    "-o",
                    &emit_arg,
                ])
                .output()
                .unwrap();
            assert_eq!(
                emit_res.status.code(),
                Some(2),
                "case '{emit_arg}' unexpectedly exited {:?}: {}",
                emit_res.status.code(),
                String::from_utf8_lossy(&emit_res.stderr)
            );
            assert!(emit_res.stdout.is_empty(), "{emit_arg}");
            let emit_stderr = String::from_utf8_lossy(&emit_res.stderr);
            assert!(
                emit_stderr.contains("Windows reserved device name 'AUX'"),
                "case '{emit_arg}': unexpected stderr '{emit_stderr}'"
            );
            assert!(!emit_stderr.as_bytes().contains(&0x60), "{emit_stderr}");

            let exec_arg = format!("{alias_name}/ib_bin");
            let exec_res = Command::new(bin)
                .current_dir(&ws_dir)
                .env("BOWFIN_GCC", &poison_gcc)
                .args([
                    "build",
                    "ok.bow",
                    "--function",
                    "main",
                    "--experimental-native",
                    "--backend",
                    "c",
                    "--gcc",
                    poison_gcc.to_str().unwrap(),
                    "-o",
                    &exec_arg,
                ])
                .output()
                .unwrap();
            assert_eq!(exec_res.status.code(), Some(2), "{exec_arg}");
            assert!(exec_res.stdout.is_empty(), "{exec_arg}");
            let exec_stderr = String::from_utf8_lossy(&exec_res.stderr);
            assert!(
                exec_stderr.contains("Windows reserved device name 'AUX'"),
                "case '{exec_arg}': unexpected stderr '{exec_stderr}'"
            );
            assert!(!exec_stderr.as_bytes().contains(&0x60), "{exec_stderr}");
            assert!(
                !poison_marker.exists(),
                "case '{exec_arg}' spawned external gcc despite reserved symlink transit"
            );

            let sidecar_bin_arg = format!("{alias_name}/fw.bin");
            let sidecar_res = Command::new(bin)
                .current_dir(&ws_dir)
                .env("BOWFIN_GCC", &poison_gcc)
                .args([
                    "build",
                    "ok.bow",
                    "--function",
                    "main",
                    "--experimental-native",
                    "--target",
                    "thumbv7em-none-eabihf",
                    "--backend",
                    "c",
                    "--gcc",
                    poison_gcc.to_str().unwrap(),
                    "-o",
                    "clean_primary/fw.elf",
                    "--bin-out",
                    &sidecar_bin_arg,
                ])
                .output()
                .unwrap();
            assert_eq!(sidecar_res.status.code(), Some(2), "{sidecar_bin_arg}");
            assert!(!poison_marker.exists(), "{sidecar_bin_arg}");

            let tie_arg = format!("{alias_name}/board.tie");
            let tie_res = Command::new(bin)
                .current_dir(&ws_dir)
                .args(["tie", "pack", "board", "-o", &tie_arg])
                .output()
                .unwrap();
            assert_eq!(tie_res.status.code(), Some(2), "{tie_arg}");
            let tie_stderr = String::from_utf8_lossy(&tie_res.stderr);
            assert!(
                tie_stderr.contains("Windows reserved device name 'AUX'"),
                "case '{tie_arg}': unexpected stderr '{tie_stderr}'"
            );
            assert!(!tie_stderr.as_bytes().contains(&0x60), "{tie_stderr}");
        }

        assert!(!portable_sub.join("ib.c").exists());
        assert!(!portable_sub.join("ib_bin").exists());
        assert!(!portable_sub.join("fw.bin").exists());
        assert!(!portable_sub.join("board.tie").exists());

        // Positive control: equivalent multi-segment indirect boomerang chain
        // transiting exclusively clean portable directories succeeds cleanly.
        symlink(Path::new("clean_mid"), canon_root.join("clean_hop_a")).unwrap();
        symlink(&portable_out, clean_mid.join("escape_back_clean")).unwrap();
        symlink(
            Path::new("../clean_hop_a/escape_back_clean/subdir"),
            ws_dir.join("clean_indirect_boomerang"),
        )
        .unwrap();
        let clean_res = Command::new(bin)
            .current_dir(&ws_dir)
            .args([
                "build",
                "ok.bow",
                "--function",
                "main",
                "--experimental-native",
                "--emit-c",
                "-o",
                "clean_indirect_boomerang/clean_ib.c",
            ])
            .output()
            .unwrap();
        assert_eq!(
            clean_res.status.code(),
            Some(0),
            "clean indirect boomerang failed: {}",
            String::from_utf8_lossy(&clean_res.stderr)
        );
        assert!(portable_sub.join("clean_ib.c").is_file());
    }
}
