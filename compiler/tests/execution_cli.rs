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

    // 2. Cross-OS and freestanding executable linking (--backend llvm or --backend c)
    //    fails closed with exit code 2 and zero backticks across every non-host target.
    if let Some(host) = NativeTarget::host() {
        for foreign in NativeTarget::ALL.into_iter().filter(|&t| t != host) {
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
// - executable linking (--backend llvm or --backend c) fails closed with exit
//   code 2, zero backticks on stderr, and zero output file materialized.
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

    // 3. Executable linking without -o (defaulting to cm4f_sample.elf) fails closed
    //    with exit code 2, zero backticks, and never creates cm4f_sample.elf.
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
            ])
            .output()
            .unwrap();
        assert_eq!(link_attempt.status.code(), Some(2));
        assert!(link_attempt.stdout.is_empty());
        assert!(!never_default_elf.exists());
        assert!(!link_attempt.stderr.contains(&0x60));
        let err_str = String::from_utf8_lossy(&link_attempt.stderr);
        assert!(err_str.contains("thumbv7em-none-eabihf"), "{err_str}");
        assert!(err_str.contains("--emit-llvm or --emit-c"), "{err_str}");
    }
}
