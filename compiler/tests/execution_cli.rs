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
                } ;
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

// End-to-end CLI regression suite for Issues #284 ([F-274-1]) and #290
// ([OBS-274-1]) verifying that under default CLI admission limits (128 MiB, no
// --max-admission-storage override):
// 1. Both the 14-line (1 Sensor + 9 Copy Reading locals) and 34-line (1 Sensor
//    + 29 Copy Reading locals) --profile sensor-demo programs succeed across
//    bowfin run, bowfin audit, and bowfin build --experimental-native --emit-c.
// 2. Multi-function Result-using Bowfin files past 317 tokens (~170 lines,
//    > 410 tokens) succeed across bowfin check, bowfin run, and bowfin build
//    --experimental-native --emit-c, while tightening --max-admission-storage
//    still fails closed deterministically with zero Markdown backtick bytes.
#[test]
fn issue_284_290_cli_default_budget_sensor_demo_and_multi_function_result_programs() {
    let dir = std::env::temp_dir().join(format!("bowfin-slice2-exec-cli-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);

    for (label, copy_count, expected_lines) in [
        ("sensor_14_lines", 9usize, 14usize),
        ("sensor_34_lines", 29usize, 34usize),
    ] {
        let mut src = String::from(
            "// Minimal sensor-demo reproducer for cleanup effect witness storage over-count
function sample_sum() -> Result<success: Reading, failure: SensorError> effects io {
    let s = sensor_open() or return;
    let v0 = sensor_read(&s) or return;
",
        );
        for idx in 1..copy_count {
            let prev = idx - 1;
            src.push_str(&format!(
                "    let v{idx} = v{prev} + 0;
"
            ));
        }
        let last = copy_count - 1;
        src.push_str(&format!(
            "    return Ok(v{last});
}}
"
        ));
        assert_eq!(src.lines().count(), expected_lines, "{label}");

        let bow_path = dir.join(format!("{label}.bow"));
        let c_path = dir.join(format!("{label}.c"));
        fs::write(&bow_path, &src).unwrap();
        let bow_str = bow_path.to_str().unwrap();
        let c_str = c_path.to_str().unwrap();

        let run_out = run(&[
            "run",
            bow_str,
            "--function",
            "sample_sum",
            "--profile",
            "sensor-demo",
        ]);
        assert!(
            run_out.status.success(),
            "{label} run failed: {}",
            String::from_utf8_lossy(&run_out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&run_out.stdout),
            "Ok(Reading(42))
"
        );

        let audit_out = run(&[
            "audit",
            bow_str,
            "--function",
            "sample_sum",
            "--profile",
            "sensor-demo",
        ]);
        assert!(
            audit_out.status.success(),
            "{label} audit failed: {}",
            String::from_utf8_lossy(&audit_out.stderr)
        );
        assert!(String::from_utf8_lossy(&audit_out.stdout).contains("sample_sum"));

        let build_out = run(&[
            "build",
            bow_str,
            "--function",
            "sample_sum",
            "--experimental-native",
            "--emit-c",
            "--profile",
            "sensor-demo",
            "-o",
            c_str,
        ]);
        assert!(
            build_out.status.success(),
            "{label} build --emit-c failed: {}",
            String::from_utf8_lossy(&build_out.stderr)
        );
        assert!(c_path.is_file(), "{label} emitted C file missing");
        let _ = fs::remove_file(&bow_path);
        let _ = fs::remove_file(&c_path);
    }

    // Issue #290: ~170-line (> 410-token) multi-function Result program at
    // default CLI admission limits (zero --max-admission-storage flags).
    let mut result_src = String::from(
        "// Multi-function Result CLI fixture exceeding 317 tokens.
type Amount = range 0..500;
type Step = range 0..50 of Amount;
type ErrCode = range 1..20;

function mk_err_cli(e: ErrCode) -> ErrCode { return e; }

function checked_add(base: Amount, delta: Step, allow: bool) -> Result<success: Amount, failure: ErrCode> {
    if !allow {
        return Error(mk_err_cli(5));
    }
    let a0 = base + delta;
    let a1 = a0 + 2;
    return Ok(a1);
}

function stage_alpha(seed: Amount) -> Result<success: Amount, failure: ErrCode> {
    let first = checked_add(seed, 3, true) or return;
    let second = checked_add(first, 4, true) or return;
    return Ok(second);
}

function stage_beta(seed: Amount) -> Result<success: Amount, failure: ErrCode> {
    let res = stage_alpha(seed);
    match res {
        Ok(v) => {
            let bumped = v + 5;
            return checked_add(bumped, 1, true);
        }
        Error(e) => {
            return Error(e);
        }
    }
}

",
    );
    for idx in 0..8 {
        result_src.push_str(&format!(
            "// Pure helper stage {idx}
function bump_{idx}(x: Amount) -> Amount {{
    let next = x + 1;
    return next;
}}

"
        ));
    }
    result_src.push_str(
        "function main_result_cli() -> Result<success: Amount, failure: ErrCode> {
    let s0 = bump_0(20);
    let s1 = bump_1(s0);
    let v = stage_beta(s1) or return;
    let s2 = bump_2(v);
    return Ok(s2);
}
",
    );
    while result_src.lines().count() < 170 {
        result_src.push_str(
            "// Padding Engineering Comment Line
",
        );
    }

    let res_bow = dir.join("multi_fn_result_default_limits.bow");
    let res_c = dir.join("multi_fn_result_default_limits.c");
    fs::write(&res_bow, &result_src).unwrap();
    let res_bow_str = res_bow.to_str().unwrap();
    let res_c_str = res_c.to_str().unwrap();

    let check_out = run(&["check", res_bow_str]);
    assert!(
        check_out.status.success(),
        "Result CLI check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let res_run_out = run(&["run", res_bow_str, "--function", "main_result_cli"]);
    assert!(
        res_run_out.status.success(),
        "Result CLI run failed: {}",
        String::from_utf8_lossy(&res_run_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&res_run_out.stdout),
        "Ok(Amount(42))
"
    );

    let res_build_out = run(&[
        "build",
        res_bow_str,
        "--function",
        "main_result_cli",
        "--experimental-native",
        "--emit-c",
        "-o",
        res_c_str,
    ]);
    assert!(
        res_build_out.status.success(),
        "Result CLI build --emit-c failed: {}",
        String::from_utf8_lossy(&res_build_out.stderr)
    );
    assert!(res_c.is_file());

    // Fail-closed CLI control: explicit tiny --max-admission-storage still rejects cleanly.
    let fail_out = run(&[
        "run",
        res_bow_str,
        "--function",
        "main_result_cli",
        "--max-admission-storage",
        "1048576",
    ]);
    assert_eq!(fail_out.status.code(), Some(1));
    let fail_stderr = String::from_utf8_lossy(&fail_out.stderr);
    assert!(!fail_stderr.contains('\x60'));
    assert!(fail_stderr.contains("configured tool limit exhausted"));

    let _ = fs::remove_file(&res_bow);
    let _ = fs::remove_file(&res_c);
    let _ = fs::remove_dir(&dir);
}

// Regression coverage for Issue #291 across bowfin build (--emit-llvm and
// --emit-c): parenthesized Ok(...), Error(...), and Err(...) constructors
// (including nested parentheses, call arguments, match scrutinees, conditional
// branches, and --profile sensor-demo linear Sensor payloads) pass execution
// validation and lower cleanly to both Direct LLVM IR and Restricted C17.
#[test]
fn issue_291_cli_build_emit_llvm_and_emit_c_parenthesized_result_constructors() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "bowfin-issue-291-build-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();

    let ord_bow = dir.join("parenthesized_results_build.bow");
    let ord_ll = dir.join("parenthesized_results_build.ll");
    let ord_c = dir.join("parenthesized_results_build.c");
    fs::write(
        &ord_bow,
        "// Issue #291 native build emission fixture.\n         type Pct = range 0..100;\n         function pct(v: Pct) -> Pct { return v; }\n         function extract(r: Result<success: Pct, failure: Pct>) -> Pct {\n             match (r) {\n                 Ok(v) => { return v; }\n                 Error(e) => { return e; }\n             }\n         }\n         function branch_wrap(flag: bool, x: Pct) -> Result<success: Pct, failure: Pct> {\n             if flag {\n                 return ((Ok(x)));\n             } else {\n                 return (Error(pct(4)));\n             }\n         }\n         function wrap_ok(x: Pct) -> Result<success: Pct, failure: Pct> {\n             return (Ok(x));\n         }\n         function entry() -> Result<success: Pct, failure: Pct> {\n             let base = (wrap_ok(pct(25))) or return;\n             let bonus = extract(((Err(pct(17)))));\n             let checked = (branch_wrap(true, extract((Ok(base))))) or return;\n             return (((Ok(checked + bonus))));\n         }\n",
    )
    .unwrap();

    for (flag, out_path) in [("--emit-llvm", &ord_ll), ("--emit-c", &ord_c)] {
        let out = run(&[
            "build",
            ord_bow.to_str().unwrap(),
            "--function",
            "entry",
            "--experimental-native",
            flag,
            "-o",
            out_path.to_str().unwrap(),
        ]);
        assert!(
            out.status.success(),
            "Issue #291 ordinary build {flag} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out_path.is_file(), "expected emitted file for {flag}");
        let _ = fs::remove_file(out_path);
    }
    let _ = fs::remove_file(&ord_bow);

    let sensor_bow = dir.join("parenthesized_sensor_build.bow");
    let sensor_ll = dir.join("parenthesized_sensor_build.ll");
    let sensor_c = dir.join("parenthesized_sensor_build.c");
    fs::write(
        &sensor_bow,
        "// Issue #291 sensor-demo native build emission fixture.\n         function relay(s: Sensor) -> Result<success: Sensor, failure: SensorError> {\n             return ((Ok(s)));\n         }\n         function monitor() -> Result<success: Reading, failure: SensorError> effects io {\n             let s0 = sensor_open() or return;\n             let s1 = relay(s0) or return;\n             let r = sensor_read(&s1) or return;\n             let _done = sensor_finish(s1) or return;\n             return (Ok(r));\n         }\n",
    )
    .unwrap();

    for (flag, out_path) in [("--emit-llvm", &sensor_ll), ("--emit-c", &sensor_c)] {
        let out = run(&[
            "build",
            sensor_bow.to_str().unwrap(),
            "--function",
            "monitor",
            "--experimental-native",
            "--profile",
            "sensor-demo",
            "--scenario",
            "sample",
            "--grants",
            "all",
            flag,
            "-o",
            out_path.to_str().unwrap(),
        ]);
        assert!(
            out.status.success(),
            "Issue #291 sensor-demo build {flag} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out_path.is_file(),
            "expected sensor-demo emitted file for {flag}"
        );
        let _ = fs::remove_file(out_path);
    }
    let _ = fs::remove_file(&sensor_bow);
    let _ = fs::remove_dir(&dir);
}

// Pull in Target #3 (ARM Cortex-M4F) Phase 3 and Phase 4 CLI integration tests
// and ValidatedOutputPath CLI integration regressions as part of the canonical
// tests/execution_cli.rs integration test target.
include!("execution_cli_parts/cortex_m4f_phase3_4_cli.rs");
include!("execution_cli_parts/output_path_regressions.rs");
