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
        assert!(ir_1.contains("target triple = \"x86_64-unknown-linux-gnu\""));
        assert!(ir_1.contains(".note.GNU-stack"));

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

        // Missing `--experimental-native` fails closed with exit code 2.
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
        assert!(String::from_utf8_lossy(&no_exp.stderr).contains("--experimental-native"));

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

        // Stage N2B-2 programs (non-empty effects, linear resources, and trusted profiles)
        // fail closed with exit code 1 and guidance to bowfin run.
        let n2b_cases: &[(&str, &str, &[&str], &str)] = &[
            (
                "explicit_effects.bow",
                "demo",
                &[],
                "non-empty effect set deferred to Stage N2B-2",
            ),
            (
                "trusted_sensor.bow",
                "sample",
                &["--profile", "sensor-demo"],
                "deferred to Stage N2B-2",
            ),
            (
                "sensor_finish.bow",
                "sample",
                &["--profile", "sensor-demo"],
                "deferred to Stage N2B-2",
            ),
        ];

        for (file_name, entry_fn, extra_flags, expected_reason) in n2b_cases {
            let src_path = example_path(file_name);
            let never_out = scratch.0.join(format!("{cmd_name}_{file_name}.ll"));
            let mut cmd = Command::new(bin);
            cmd.args([
                "build",
                &src_path,
                "--function",
                entry_fn,
                "--experimental-native",
                "--emit-llvm",
                "-o",
                never_out.to_str().unwrap(),
            ]);
            cmd.args(*extra_flags);
            let res = cmd.output().unwrap();
            assert_eq!(
                res.status.code(),
                Some(1),
                "{cmd_name} build {file_name} must exit 1"
            );
            assert!(res.stdout.is_empty());
            assert!(!never_out.exists());
            let err_text = String::from_utf8_lossy(&res.stderr);
            assert!(
                err_text.contains("Stage N2B-1 native admission rejected"),
                "missing rejection header on {file_name}: {err_text}"
            );
            assert!(
                err_text.contains(expected_reason),
                "missing `{expected_reason}` on {file_name}: {err_text}"
            );
            assert!(
                err_text.contains(&format!("{cmd_name} run {src_path} --function {entry_fn}")),
                "missing `{cmd_name} run` guidance on {file_name}: {err_text}"
            );
        }
    }
}

#[test]
fn stage_n2a_cli_build_honors_max_output_bytes_on_rejections_and_tool_failures() {
    let scratch = CliScratchDir::new("max-output-bytes");
    let explicit_effects = example_path("explicit_effects.bow");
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
        if cfg!(all(target_arch = "x86_64", target_os = "linux")) {
            let never_exe = scratch.0.join(format!("{cmd_name}_bounded_tool"));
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

        for &(cli_bin, cmd_name) in &N2A_COMMANDS {
            for backend in ["llvm", "c"] {
                let exe_path = scratch
                    .0
                    .join(format!("bin_{idx}_{cmd_name}_{entry_fn}_{backend}"));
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

                // Audit ELF file header (`ET_DYN` PIE via `-pie`), program headers (`GNU_STACK`
                // non-executable + `GNU_RELRO`), and dynamic `BIND_NOW`.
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
                    "expected ET_DYN PIE executable in {exe_path:?}, got `{type_line}`"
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
                    "executable stack detected in {exe_path:?}: `{stack_seg}`"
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
                assert!(ll_text.contains("target triple = \"x86_64-unknown-linux-gnu\""));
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
