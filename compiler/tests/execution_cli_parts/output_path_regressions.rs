// Submodule included into compiler/tests/execution_cli.rs via include! so
// ValidatedOutputPath CLI integration regressions (Issues #267, #269, PR #268
// repairs, and PR #271 symlink-transit regressions) remain compiled inside the
// existing tests/execution_cli.rs Cargo target while keeping source files
// modular and maintainable.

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
// Verify end-to-end CLI fail-closed exit code 2 (with poison gcc and poison llc
// sentinels proving external toolchains are never spawned and zero files are
// written) across --emit-c, --emit-llvm, -o executable, --bin-out, --uf2-out,
// and bowfin tie pack -o whenever an output path traverses a 1-hop or multi-hop
// boomerang symlink chain through a Windows-reserved directory ([O-270-01] and
// [F-271-01]), including:
// - clean cwd (<root>/ws) with clean TMPDIR (<root>/clean_tmp),
// - Case 1: clean cwd (<root>/ws) with TMPDIR=<root>/AUX on 2-hop indirect
//   boomerang links (../ind_hop_abs/escape_back_clean/subdir and
//   ../ind_hop_a/escape_back_clean/subdir),
// - Case 2: clean cwd (<root>/ws) with TMPDIR=<root>/AUX on 1-hop absolute
//   boomerang links (<root>/AUX/escape_back_clean/subdir),
// - Case 3: cwd=<root>/AUX with clean TMPDIR on both 1-hop and 2-hop boomerang
//   links, and
// - Case 4: cwd=<root>/AUX/nested_ws with clean TMPDIR on both 1-hop and 2-hop
//   boomerang links climbing into ancestor AUX,
// while preserving clean multi-segment indirect boomerang links, ambient
// non-portable parent directories strictly above a clean workspace
// (<root>/jane.doe./project/ws with clean_rel_link -> ../sub_out), and clean
// multi-segment relative-leaf symlink DAGs ([F-271-03], depth k = 6).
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

    let src_clean_dir = test_root.join("src_clean");
    let ws_dir = test_root.join("ws");
    let clean_tmp_dir = test_root.join("clean_tmp");
    let clean_primary_dir = test_root.join("clean_primary_out");
    let board_dir = test_root.join("board_src");
    fs::create_dir_all(&src_clean_dir).unwrap();
    fs::create_dir_all(&ws_dir).unwrap();
    fs::create_dir_all(&clean_tmp_dir).unwrap();
    fs::create_dir_all(&clean_primary_dir).unwrap();
    fs::create_dir_all(&board_dir).unwrap();

    let ok_src =
        "// [O-270-01] CLI fixture\ntype Small = range 0..10;\nfn main() -> Small { return 1; }\n";
    let ok_bow_path = src_clean_dir.join("ok.bow");
    fs::write(&ok_bow_path, ok_src).unwrap();
    fs::write(
        board_dir.join("tie.toml"),
        "[tie]\nschema = 1\nname = \"feather-m4-can\"\nversion = \"0.1.0\"\ntriple = \"thumbv7em-none-eabihf\"\nchip = \"atsame51j19a\"\n[memory]\nflash_origin = 0x00004000\nflash_size = 507904\nsram_origin = 0x20000000\nsram_size = 196608\nuf2_family = 0x55114460\n",
    )
    .unwrap();
    fs::write(board_dir.join("board.bow"), ok_src).unwrap();

    let poison_gcc_marker = test_root.join("o270_01_poison_gcc_invoked");
    let poison_llc_marker = test_root.join("o270_01_poison_llc_invoked");

    let assert_all_six_cli_surfaces_reject_aux =
        |case_tag: &str,
         run_cwd: &Path,
         env_tmp: &Path,
         poison_gcc: &Path,
         poison_llc: &Path,
         bad_dir_prefix: &str| {
            let ok_arg = ok_bow_path.to_str().unwrap();
            let board_arg = board_dir.to_str().unwrap();
            let clean_elf = clean_primary_dir.join("fw.elf");
            let clean_elf_arg = clean_elf.to_str().unwrap();

            let bad_c = format!("{bad_dir_prefix}/ib.c");
            let bad_ll = format!("{bad_dir_prefix}/ib.ll");
            let bad_exe = format!("{bad_dir_prefix}/ib_exe");
            let bad_bin = format!("{bad_dir_prefix}/fw.bin");
            let bad_uf2 = format!("{bad_dir_prefix}/fw.uf2");
            let bad_tie = format!("{bad_dir_prefix}/board.tie");

            let invocations: [(&str, &str, Vec<&str>); 6] = [
                (
                    "--emit-c",
                    "error: bowfin build:",
                    vec![
                        "build",
                        ok_arg,
                        "--function",
                        "main",
                        "--experimental-native",
                        "--emit-c",
                        "-o",
                        &bad_c,
                    ],
                ),
                (
                    "--emit-llvm",
                    "error: bowfin build:",
                    vec![
                        "build",
                        ok_arg,
                        "--function",
                        "main",
                        "--experimental-native",
                        "--emit-llvm",
                        "-o",
                        &bad_ll,
                    ],
                ),
                (
                    "-o executable",
                    "error: bowfin build:",
                    vec![
                        "build",
                        ok_arg,
                        "--function",
                        "main",
                        "--experimental-native",
                        "--backend",
                        "c",
                        "--gcc",
                        poison_gcc.to_str().unwrap(),
                        "-o",
                        &bad_exe,
                    ],
                ),
                (
                    "--bin-out",
                    "error: bowfin build --bin-out:",
                    vec![
                        "build",
                        ok_arg,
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
                        clean_elf_arg,
                        "--bin-out",
                        &bad_bin,
                    ],
                ),
                (
                    "--uf2-out",
                    "error: bowfin build --uf2-out:",
                    vec![
                        "build",
                        ok_arg,
                        "--function",
                        "main",
                        "--experimental-native",
                        "--target",
                        "thumbv7em-none-eabihf",
                        "--backend",
                        "c",
                        "--gcc",
                        poison_gcc.to_str().unwrap(),
                        "--flash-origin",
                        "0x00004000",
                        "--flash-size",
                        "507904",
                        "-o",
                        clean_elf_arg,
                        "--uf2-out",
                        &bad_uf2,
                        "--uf2-family",
                        "0x55114460",
                    ],
                ),
                (
                    "tie pack -o",
                    "error: bowfin tie pack:",
                    vec!["tie", "pack", board_arg, "-o", &bad_tie],
                ),
            ];

            for (surface_name, expected_prefix, argv) in invocations {
                let res = Command::new(bin)
                    .current_dir(run_cwd)
                    .env("TMPDIR", env_tmp)
                    .env("TEMP", env_tmp)
                    .env("TMP", env_tmp)
                    .env("BOWFIN_GCC", poison_gcc)
                    .env("BOWFIN_LLC", poison_llc)
                    .args(&argv)
                    .output()
                    .unwrap();
                assert_eq!(
                    res.status.code(),
                    Some(2),
                    "{case_tag} [{surface_name}] ('{bad_dir_prefix}') exited {:?}: {}",
                    res.status.code(),
                    String::from_utf8_lossy(&res.stderr)
                );
                assert!(
                    res.stdout.is_empty(),
                    "{case_tag} [{surface_name}] emitted unexpected stdout"
                );
                let stderr_text = String::from_utf8_lossy(&res.stderr);
                assert!(
                stderr_text.starts_with(expected_prefix),
                "{case_tag} [{surface_name}]: expected prefix '{expected_prefix}', got '{stderr_text}'"
            );
                assert!(
                    stderr_text.contains("Windows reserved device name 'AUX'"),
                    "{case_tag} [{surface_name}]: expected AUX diagnostic, got '{stderr_text}'"
                );
                assert!(
                    !stderr_text.as_bytes().contains(&0x60),
                    "{case_tag} [{surface_name}] leaked 0x60 backtick: {stderr_text}"
                );
                assert!(
                    !stderr_text.chars().any(|c| c != '\n' && c.is_control()),
                    "{case_tag} [{surface_name}] leaked control byte: {stderr_text:?}"
                );
                assert!(
                    !poison_gcc_marker.exists(),
                    "{case_tag} [{surface_name}] spawned external gcc"
                );
                assert!(
                    !poison_llc_marker.exists(),
                    "{case_tag} [{surface_name}] spawned external llc"
                );
                assert!(
                    !clean_elf.exists(),
                    "{case_tag} [{surface_name}] materialized primary fw.elf"
                );
            }
        };

    #[cfg(windows)]
    {
        let poison_gcc = test_root.join("poison_gcc.cmd");
        fs::write(
            &poison_gcc,
            format!(
                "@echo off\r\necho invoked > \"{}\"\r\nexit /b 1\r\n",
                poison_gcc_marker.display()
            ),
        )
        .unwrap();
        let poison_llc = test_root.join("poison_llc.cmd");
        fs::write(
            &poison_llc,
            format!(
                "@echo off\r\necho invoked > \"{}\"\r\nexit /b 1\r\n",
                poison_llc_marker.display()
            ),
        )
        .unwrap();

        let bad_boomerang_dir = test_root
            .join("AUX")
            .join("escape_back_clean")
            .join("..")
            .join("..")
            .join("portable_out")
            .join("subdir");
        let bad_dir_str = bad_boomerang_dir.to_str().unwrap();
        let win_aux_tmp = test_root.join("AUX");

        assert_all_six_cli_surfaces_reject_aux(
            "win-clean-tmp",
            &ws_dir,
            &clean_tmp_dir,
            &poison_gcc,
            &poison_llc,
            bad_dir_str,
        );
        assert_all_six_cli_surfaces_reject_aux(
            "win-aux-tmp",
            &ws_dir,
            &win_aux_tmp,
            &poison_gcc,
            &poison_llc,
            bad_dir_str,
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let poison_gcc = canon_root.join("poison_gcc.sh");
        fs::write(
            &poison_gcc,
            format!(
                "#!/bin/sh\necho invoked > '{}'\nexit 1\n",
                poison_gcc_marker.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&poison_gcc, fs::Permissions::from_mode(0o755)).unwrap();

        let poison_llc = canon_root.join("poison_llc.sh");
        fs::write(
            &poison_llc,
            format!(
                "#!/bin/sh\necho invoked > '{}'\nexit 1\n",
                poison_llc_marker.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&poison_llc, fs::Permissions::from_mode(0o755)).unwrap();

        let aux_dir = canon_root.join("AUX");
        let nested_under_aux = aux_dir.join("nested_ws");
        let portable_out = canon_root.join("portable_out");
        let portable_sub = portable_out.join("subdir");
        let clean_mid = canon_root.join("clean_mid");
        fs::create_dir_all(&nested_under_aux).unwrap();
        fs::create_dir_all(&portable_sub).unwrap();
        fs::create_dir_all(&clean_mid).unwrap();

        // Construct [O-270-01] and [F-271-01] symlink boomerang topologies:
        symlink(Path::new("AUX"), canon_root.join("ind_hop_a")).unwrap();
        symlink(&aux_dir, canon_root.join("ind_hop_abs")).unwrap();
        symlink(&portable_out, aux_dir.join("escape_back_clean")).unwrap();

        symlink(
            Path::new("../ind_hop_a/escape_back_clean/subdir"),
            ws_dir.join("indirect_boomerang_clean"),
        )
        .unwrap();
        symlink(
            Path::new("../ind_hop_abs/escape_back_clean/subdir"),
            ws_dir.join("indirect_via_aux_abs"),
        )
        .unwrap();
        symlink(
            aux_dir.join("escape_back_clean").join("subdir"),
            ws_dir.join("abs_boomerang"),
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

        // Case 3 links inside <root>/AUX:
        symlink(
            Path::new("../ind_hop_abs/escape_back_clean/subdir"),
            aux_dir.join("indirect_from_aux_cwd_abs"),
        )
        .unwrap();
        symlink(
            aux_dir.join("escape_back_clean").join("subdir"),
            aux_dir.join("abs_from_aux_cwd"),
        )
        .unwrap();
        symlink(
            Path::new("escape_back_clean/subdir"),
            aux_dir.join("rel_from_aux_cwd"),
        )
        .unwrap();

        // Case 4 links inside <root>/AUX/nested_ws climbing into ancestor AUX:
        symlink(
            Path::new("../../ind_hop_abs/escape_back_clean/subdir"),
            nested_under_aux.join("indirect_from_nested_abs"),
        )
        .unwrap();
        symlink(
            Path::new("../escape_back_clean/subdir"),
            nested_under_aux.join("rel_climb_from_nested"),
        )
        .unwrap();
        symlink(
            aux_dir.join("escape_back_clean").join("subdir"),
            nested_under_aux.join("abs_from_nested"),
        )
        .unwrap();

        // Baseline: clean cwd (<root>/ws), clean TMPDIR (<root>/clean_tmp).
        for alias_name in [
            "indirect_boomerang_clean",
            "nested_boomerang_clean",
            "dotdot_boomerang_clean",
        ] {
            assert_all_six_cli_surfaces_reject_aux(
                "baseline-clean-cwd-clean-tmp",
                &ws_dir,
                &clean_tmp_dir,
                &poison_gcc,
                &poison_llc,
                alias_name,
            );
        }

        // [F-271-01] Case 1: clean cwd (<root>/ws), TMPDIR=<root>/AUX, 2-hop
        // indirect boomerang (both absolute and relative intermediate hops).
        for alias_name in ["indirect_via_aux_abs", "indirect_boomerang_clean"] {
            assert_all_six_cli_surfaces_reject_aux(
                "f271-01-case1-tmpdir-aux-2hop",
                &ws_dir,
                &aux_dir,
                &poison_gcc,
                &poison_llc,
                alias_name,
            );
        }

        // [F-271-01] Case 2: clean cwd (<root>/ws), TMPDIR=<root>/AUX, 1-hop
        // absolute boomerang.
        assert_all_six_cli_surfaces_reject_aux(
            "f271-01-case2-tmpdir-aux-1hop-abs",
            &ws_dir,
            &aux_dir,
            &poison_gcc,
            &poison_llc,
            "abs_boomerang",
        );

        // [F-271-01] Case 3: cwd=<root>/AUX, clean TMPDIR, 1-hop and 2-hop
        // boomerang links.
        for alias_name in [
            "indirect_from_aux_cwd_abs",
            "abs_from_aux_cwd",
            "rel_from_aux_cwd",
        ] {
            assert_all_six_cli_surfaces_reject_aux(
                "f271-01-case3-cwd-aux",
                &aux_dir,
                &clean_tmp_dir,
                &poison_gcc,
                &poison_llc,
                alias_name,
            );
        }

        // [F-271-01] Case 4: cwd=<root>/AUX/nested_ws, clean TMPDIR, 1-hop and
        // 2-hop boomerang links climbing into ancestor AUX.
        for alias_name in [
            "indirect_from_nested_abs",
            "rel_climb_from_nested",
            "abs_from_nested",
        ] {
            assert_all_six_cli_surfaces_reject_aux(
                "f271-01-case4-cwd-nested-aux",
                &nested_under_aux,
                &clean_tmp_dir,
                &poison_gcc,
                &poison_llc,
                alias_name,
            );
        }

        // Confirm zero files were written anywhere under portable_out/subdir or
        // clean_primary_out across all negative invocations.
        assert!(
            fs::read_dir(&portable_sub).unwrap().next().is_none(),
            "negative boomerang cases must write zero files into portable_out/subdir"
        );
        assert!(
            fs::read_dir(&clean_primary_dir).unwrap().next().is_none(),
            "negative boomerang cases must write zero files into clean_primary_out"
        );

        // Positive control 1: equivalent multi-segment indirect boomerang chain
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
            .env("TMPDIR", &clean_tmp_dir)
            .args([
                "build",
                ok_bow_path.to_str().unwrap(),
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

        // Positive control 2 ([F-271-01]): ambient non-portable parent directory
        // strictly above a clean workspace (<root>/jane.doe./project/ws with
        // clean_rel_link -> ../sub_out and clean_abs_link ->
        // <root>/jane.doe./project/sub_out) succeeds across --emit-c,
        // --emit-llvm, and bowfin tie pack -o.
        let ambient_project = canon_root.join("jane.doe.").join("project");
        let ambient_ws = ambient_project.join("ws");
        let ambient_sub_out = ambient_project.join("sub_out");
        fs::create_dir_all(&ambient_ws).unwrap();
        fs::create_dir_all(&ambient_sub_out).unwrap();
        symlink(Path::new("../sub_out"), ambient_ws.join("clean_rel_link")).unwrap();
        symlink(&ambient_sub_out, ambient_ws.join("clean_abs_link")).unwrap();

        for (flag, out_arg, expected_file) in [
            ("--emit-c", "clean_rel_link/amb_rel.c", "amb_rel.c"),
            ("--emit-llvm", "clean_abs_link/amb_abs.ll", "amb_abs.ll"),
        ] {
            let amb_res = Command::new(bin)
                .current_dir(&ambient_ws)
                .env("TMPDIR", &clean_tmp_dir)
                .args([
                    "build",
                    ok_bow_path.to_str().unwrap(),
                    "--function",
                    "main",
                    "--experimental-native",
                    flag,
                    "-o",
                    out_arg,
                ])
                .output()
                .unwrap();
            assert_eq!(
                amb_res.status.code(),
                Some(0),
                "ambient parent positive control ({flag} {out_arg}) failed: {}",
                String::from_utf8_lossy(&amb_res.stderr)
            );
            assert!(ambient_sub_out.join(expected_file).is_file());
        }

        let amb_tie_res = Command::new(bin)
            .current_dir(&ambient_ws)
            .env("TMPDIR", &clean_tmp_dir)
            .args([
                "tie",
                "pack",
                board_dir.to_str().unwrap(),
                "-o",
                "clean_rel_link/amb_board.tie",
            ])
            .output()
            .unwrap();
        assert_eq!(
            amb_tie_res.status.code(),
            Some(0),
            "ambient parent tie pack failed: {}",
            String::from_utf8_lossy(&amb_tie_res.stderr)
        );
        assert!(ambient_sub_out.join("amb_board.tie").is_file());

        // Positive control 3 ([F-271-03]): clean multi-segment relative-leaf
        // symlink DAG at depth k = 6 (18 OS hops <= 40) succeeds through the CLI.
        let dag_dir = canon_root.join("dag");
        let dag_a0 = dag_dir.join("a0");
        fs::create_dir_all(&dag_a0).unwrap();
        symlink(Path::new("d"), dag_a0.join("c")).unwrap();
        symlink(Path::new("."), dag_a0.join("d")).unwrap();
        for depth in 1..=6usize {
            let rel_target = format!("a{}/c", depth - 1);
            symlink(Path::new(&rel_target), dag_dir.join(format!("a{depth}"))).unwrap();
        }
        let dag_out_arg = dag_dir.join("a6").join("dag_out.c");
        let dag_res = Command::new(bin)
            .current_dir(&ws_dir)
            .env("TMPDIR", &clean_tmp_dir)
            .args([
                "build",
                ok_bow_path.to_str().unwrap(),
                "--function",
                "main",
                "--experimental-native",
                "--emit-c",
                "-o",
                dag_out_arg.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(
            dag_res.status.code(),
            Some(0),
            "clean k=6 symlink DAG CLI build failed: {}",
            String::from_utf8_lossy(&dag_res.stderr)
        );
        assert!(dag_a0.join("dag_out.c").is_file());
    }
}

// Issue #278 ([F-273-2]) CLI regression: bowfin tie pack, bowfin tie verify, and
// bowfin check/verify/build --manifest enforce AdmissionLimits::MAX across every
// bundled .bow entry inside a Board Tie (.tie) archive, rejecting oversized
// identifiers (> 256 bytes), excessive parser traversal depth (> 32), and token
// exhaustion (> 4,096 tokens) with exit code 2 and zero-backtick diagnostics.
#[test]
fn issue_278_cli_tie_pack_verify_and_manifest_enforce_bounded_admission_limits() {
    use std::fs;
    use std::process::Command;

    use bowfin_compiler::hash::sha3_256_hex;
    use bowfin_compiler::tie::zip::encode_deterministic_stored_zip;

    let scratch = CliScratchDir::new("issue278-cli-tie-limits");
    let bin = env!("CARGO_BIN_EXE_bowfin");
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

    let over_ident = format!(
        "// 300-byte identifier.\nfunction {}() -> bool {{ return true; }}\n",
        "x".repeat(300)
    );
    let over_depth = format!(
        "// 35-deep unary negation.\nfunction f() -> bool {{ return {}true; }}\n",
        "!".repeat(35)
    );
    let mut over_tokens = String::from("// Over 4,096 tokens.\nfunction f() -> bool {\n");
    for i in 0..1100 {
        over_tokens.push_str(&format!("    let b_{i} = true;\n"));
    }
    over_tokens.push_str("    return b_0;\n}\n");

    let cases: &[(&str, &str, &str)] = &[
        ("ident", &over_ident, "identifier bytes"),
        ("depth", &over_depth, "parser traversal depth"),
        ("tokens", &over_tokens, "token storage"),
    ];

    for &(tag, payload, expected_limit) in cases {
        // 1. bowfin tie pack rejects the bundled .bow file and writes zero output.
        let bdir = scratch.0.join(format!("board_{tag}"));
        fs::create_dir_all(&bdir).unwrap();
        fs::write(bdir.join("tie.toml"), valid_tie_toml).unwrap();
        fs::write(bdir.join("driver.bow"), payload).unwrap();
        let pack_out = scratch.0.join(format!("never_{tag}.tie"));

        let pack_res = Command::new(bin)
            .args([
                "tie",
                "pack",
                bdir.to_str().unwrap(),
                "-o",
                pack_out.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(pack_res.status.code(), Some(2), "{tag} pack status");
        assert!(pack_res.stdout.is_empty());
        assert!(!pack_out.exists(), "{tag}: failed pack must not create .tie");
        let pack_stderr = String::from_utf8(pack_res.stderr).unwrap();
        assert!(pack_stderr.contains(expected_limit), "{pack_stderr}");
        assert!(!pack_stderr.chars().any(|c| c != '\n' && c.is_control()), "{pack_stderr:?}");
        assert!(!pack_stderr.as_bytes().contains(&0x60), "{pack_stderr}");

        // 2. bowfin tie verify and bowfin check/verify/build --manifest reject a forged .tie.
        let forged_zip = encode_deterministic_stored_zip(
            &[
                ("tie.toml".to_owned(), valid_tie_toml.as_bytes().to_vec()),
                ("driver.bow".to_owned(), payload.as_bytes().to_vec()),
            ],
            "forged.tie",
        )
        .unwrap();
        let proj_dir = scratch.0.join(format!("proj_{tag}"));
        fs::create_dir_all(proj_dir.join("src")).unwrap();
        fs::create_dir_all(proj_dir.join("boards")).unwrap();
        let forged_tie_path = proj_dir.join("boards").join("forged.tie");
        fs::write(&forged_tie_path, &forged_zip).unwrap();

        let ver_res = Command::new(bin)
            .args(["tie", "verify", forged_tie_path.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(ver_res.status.code(), Some(2), "{tag} verify status");
        assert!(ver_res.stdout.is_empty());
        let ver_stderr = String::from_utf8(ver_res.stderr).unwrap();
        assert!(ver_stderr.contains(expected_limit), "{ver_stderr}");
        assert!(!ver_stderr.as_bytes().contains(&0x60), "{ver_stderr}");

        fs::write(
            proj_dir.join("src").join("main.bow"),
            "// App.\ntype Code = range 0..10;\nfunction main() -> Code { return 1; }\n",
        )
        .unwrap();
        let sha = sha3_256_hex(&forged_zip);
        let manifest_path = proj_dir.join("bowfin.toml");
        fs::write(
            &manifest_path,
            format!(
                "[project]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n\
                 [target]\ntriple = \"thumbv7em-none-eabihf\"\ntie = \"boards/forged.tie\"\n\
                 sha3_256 = \"{sha}\"\ntrusted = true\n"
            ),
        )
        .unwrap();

        for cmd_args in [
            vec!["check", "--manifest", manifest_path.to_str().unwrap()],
            vec!["verify", "--manifest", manifest_path.to_str().unwrap()],
            vec![
                "build",
                "--manifest",
                manifest_path.to_str().unwrap(),
                "--emit-c",
            ],
        ] {
            let mres = Command::new(bin).args(&cmd_args).output().unwrap();
            assert_eq!(mres.status.code(), Some(2), "{tag} {cmd_args:?}");
            assert!(mres.stdout.is_empty());
            let mstderr = String::from_utf8(mres.stderr).unwrap();
            assert!(mstderr.contains(expected_limit), "{mstderr}");
            assert!(!mstderr.as_bytes().contains(&0x60), "{mstderr}");
        }
    }
}

// Issues #279 ([F-273-3]) and #280 ([F-273-4]) CLI regressions:
// 1. Forged .tie archive with 0x60 backtick in entry name and 1-bit CRC-32 mismatch
//    escapes 0x60 on stderr during bowfin tie verify.
// 2. Backtick and (on Unix) ANSI 0x1B / C1 U+009B filesystem paths escape all
//    control and 0x60 bytes on stderr during bowfin tie pack.
// 3. Non-ASCII Unicode case-folding collision pairs (S/long-s, Mu/micro,
//    Final_Sigma file & directory, and Capital/Small Sharp S) fail closed across
//    bowfin tie verify (all OSes) and bowfin tie pack (case-sensitive Unix).
#[test]
fn issue_279_280_cli_tie_sanitizes_backticks_ansi_and_rejects_unicode_case_collisions() {
    use std::fs;
    use std::process::Command;

    use bowfin_compiler::tie::zip::{encode_deterministic_stored_zip, ZIP_FLAG_UTF8_PATH};

    let scratch = CliScratchDir::new("issue279-280-cli");
    let bin = env!("CARGO_BIN_EXE_bowfin");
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

    // 1. Forged .tie with 0x60 in entry name + 1-bit CRC-32 flip.
    let bt_entry = "chip\x60bad.bow";
    let mut forged_crc = encode_deterministic_stored_zip(
        &[
            (bt_entry.to_owned(), b"// payload\n".to_vec()),
            ("tie.toml".to_owned(), valid_tie_toml.as_bytes().to_vec()),
        ],
        "forged.tie",
    )
    .unwrap();
    forged_crc[30 + bt_entry.len()] ^= 0x01;
    let forged_crc_file = scratch.0.join("forged\x60crc.tie");
    fs::write(&forged_crc_file, &forged_crc).unwrap();

    let crc_out = Command::new(bin)
        .args(["tie", "verify", forged_crc_file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(crc_out.status.code(), Some(2));
    assert!(crc_out.stdout.is_empty());
    let crc_stderr = String::from_utf8(crc_out.stderr).unwrap();
    assert!(crc_stderr.contains("CRC-32 mismatch"), "{crc_stderr}");
    assert!(crc_stderr.contains("chip\\x60bad.bow"), "{crc_stderr}");
    assert!(crc_stderr.contains("forged\\x60crc.tie"), "{crc_stderr}");
    assert!(
        !crc_stderr.chars().any(|c| c != '\n' && c.is_control()),
        "{crc_stderr:?}"
    );
    assert!(!crc_stderr.as_bytes().contains(&0x60), "{crc_stderr}");

    // 2. Cross-platform dotfile with 0x60 backtick in board directory on bowfin tie pack.
    let bt_board = scratch.0.join("board\x60src");
    fs::create_dir_all(&bt_board).unwrap();
    fs::write(bt_board.join("tie.toml"), valid_tie_toml).unwrap();
    fs::write(bt_board.join(".dot\x60evil.bow"), b"// hidden\n").unwrap();
    let never_bt_out = scratch.0.join("never_bt.tie");
    let bt_pack = Command::new(bin)
        .args([
            "tie",
            "pack",
            bt_board.to_str().unwrap(),
            "-o",
            never_bt_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(bt_pack.status.code(), Some(2));
    let bt_stderr = String::from_utf8(bt_pack.stderr).unwrap();
    assert!(bt_stderr.contains("\\x60"), "{bt_stderr}");
    assert!(
        !bt_stderr.chars().any(|c| c != '\n' && c.is_control()),
        "{bt_stderr:?}"
    );
    assert!(!bt_stderr.as_bytes().contains(&0x60), "{bt_stderr}");
    assert!(!never_bt_out.exists());

    // 3. Forged .tie archives carrying Unicode case-folding collisions fail bowfin tie verify
    //    on all host OSes (Linux and Windows).
    let valid_bow = "// ok\ntype P = range 0..7;\nfunction p() -> P { return 1; }\n";
    let unicode_pairs: &[(&str, &str)] = &[
        ("S.bow", "\u{017f}.bow"),
        ("\u{039c}.bow", "\u{00b5}.bow"),
        ("\u{0391}\u{03a3}_x.bow", "\u{0391}\u{03c3}_x.bow"),
        ("\u{0391}\u{03a3}/a.bow", "\u{0391}\u{03c3}/b.bow"),
        ("\u{1e9e}.bow", "\u{00df}.bow"),
    ];
    for (idx, &(left, right)) in unicode_pairs.iter().enumerate() {
        let (first, second) = if left.as_bytes() < right.as_bytes() {
            (left, right)
        } else {
            (right, left)
        };
        let p1 = format!("a{}", "x".repeat(first.len() - 1));
        let p2 = format!("z{}", "y".repeat(second.len() - 1));
        let mut forged = encode_deterministic_stored_zip(
            &[
                (p1.clone(), valid_bow.as_bytes().to_vec()),
                (p2.clone(), valid_bow.as_bytes().to_vec()),
            ],
            "forged.tie",
        )
        .unwrap();
        let cd0 = usize::try_from(u32::from_le_bytes(
            forged[forged.len() - 6..forged.len() - 2]
                .try_into()
                .unwrap(),
        ))
        .unwrap();
        let lh0 = 0usize;
        let lh1 = 30 + p1.len() + valid_bow.len();
        let cd1 = cd0 + 46 + p1.len();

        forged[lh0 + 30..lh0 + 30 + first.len()].copy_from_slice(first.as_bytes());
        forged[cd0 + 46..cd0 + 46 + first.len()].copy_from_slice(first.as_bytes());
        let f1: u16 = if first.is_ascii() {
            0
        } else {
            ZIP_FLAG_UTF8_PATH
        };
        forged[lh0 + 6..lh0 + 8].copy_from_slice(&f1.to_le_bytes());
        forged[cd0 + 8..cd0 + 10].copy_from_slice(&f1.to_le_bytes());

        forged[lh1 + 30..lh1 + 30 + second.len()].copy_from_slice(second.as_bytes());
        forged[cd1 + 46..cd1 + 46 + second.len()].copy_from_slice(second.as_bytes());
        let f2: u16 = if second.is_ascii() {
            0
        } else {
            ZIP_FLAG_UTF8_PATH
        };
        forged[lh1 + 6..lh1 + 8].copy_from_slice(&f2.to_le_bytes());
        forged[cd1 + 8..cd1 + 10].copy_from_slice(&f2.to_le_bytes());

        let fpath = scratch.0.join(format!("unicode_forged_{idx}.tie"));
        fs::write(&fpath, &forged).unwrap();
        let vres = Command::new(bin)
            .args(["tie", "verify", fpath.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(vres.status.code(), Some(2));
        let vstderr = String::from_utf8(vres.stderr).unwrap();
        assert!(vstderr.contains("case-colliding"), "{vstderr}");
        assert!(!vstderr.as_bytes().contains(&0x60), "{vstderr}");
    }

    // 4. Unix CLI checks: raw ANSI 0x1B + 0x60 symlink rejection and on-disk Unicode pack.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let outside = scratch.0.join("outside.bow");
        fs::write(&outside, valid_bow).unwrap();
        let ansi_dir = scratch.0.join("board_ansi");
        fs::create_dir_all(&ansi_dir).unwrap();
        fs::write(ansi_dir.join("tie.toml"), valid_tie_toml).unwrap();
        symlink(&outside, ansi_dir.join("evil\x1b[31m\x60spoof.bow")).unwrap();

        let ansi_out = scratch.0.join("never_ansi.tie");
        let ares = Command::new(bin)
            .args([
                "tie",
                "pack",
                ansi_dir.to_str().unwrap(),
                "-o",
                ansi_out.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(ares.status.code(), Some(2));
        let astderr = String::from_utf8(ares.stderr).unwrap();
        assert!(astderr.contains("symlink"), "{astderr}");
        assert!(astderr.contains("\\u{1b}"), "{astderr}");
        assert!(astderr.contains("\\x60"), "{astderr}");
        assert!(
            !astderr.chars().any(|c| c != '\n' && c.is_control()),
            "{astderr:?}"
        );
        assert!(!astderr.as_bytes().contains(&0x60), "{astderr}");
        assert!(!ansi_out.exists());

        for (idx, &(f1, f2)) in unicode_pairs.iter().enumerate() {
            let udir = scratch.0.join(format!("upack_{idx}"));
            fs::create_dir_all(&udir).unwrap();
            fs::write(udir.join("tie.toml"), valid_tie_toml).unwrap();
            let p1 = udir.join(f1);
            let p2 = udir.join(f2);
            if let Some(par) = p1.parent() {
                fs::create_dir_all(par).unwrap();
            }
            if let Some(par) = p2.parent() {
                fs::create_dir_all(par).unwrap();
            }
            fs::write(&p1, valid_bow).unwrap();
            fs::write(&p2, valid_bow).unwrap();
            let uout = scratch.0.join(format!("unever_{idx}.tie"));
            let ures = Command::new(bin)
                .args([
                    "tie",
                    "pack",
                    udir.to_str().unwrap(),
                    "-o",
                    uout.to_str().unwrap(),
                ])
                .output()
                .unwrap();
            assert_eq!(ures.status.code(), Some(2));
            let ustderr = String::from_utf8(ures.stderr).unwrap();
            assert!(ustderr.contains("case-colliding"), "{ustderr}");
            assert!(!ustderr.as_bytes().contains(&0x60), "{ustderr}");
            assert!(!uout.exists());
        }
    }
}

// Issue #281 ([F-273-5]) CLI regression: bowfin tie pack rejects bidirectional
// nesting between board_dir and --chip-dir as well as output paths under
// non-existent subdirectories inside board_dir or --chip-dir upfront with exit
// code 2 and zero partial files.
#[test]
fn issue_281_cli_tie_pack_rejects_bidirectional_chip_dir_nesting_and_nonexistent_output_subdirs() {
    use std::fs;
    use std::process::Command;

    let scratch = CliScratchDir::new("issue281-cli-tie-nesting");
    let bin = env!("CARGO_BIN_EXE_bowfin");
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
    let valid_bow = "// clock\ntype D = range 1..10;\nfunction d() -> D { return 1; }\n";

    // 1. --chip-dir nested inside board_dir.
    let board_nested = scratch.0.join("board_nested");
    let mcu_sub = board_nested.join("mcu");
    fs::create_dir_all(&mcu_sub).unwrap();
    fs::write(board_nested.join("tie.toml"), valid_tie_toml).unwrap();
    fs::write(mcu_sub.join("clock.bow"), valid_bow).unwrap();
    let nested_out_1 = scratch.0.join("nested1.tie");

    let res1 = Command::new(bin)
        .args([
            "tie",
            "pack",
            board_nested.to_str().unwrap(),
            "--chip-dir",
            mcu_sub.to_str().unwrap(),
            "-o",
            nested_out_1.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(res1.status.code(), Some(2));
    let err1 = String::from_utf8(res1.stderr).unwrap();
    assert!(
        err1.contains("must not overlap or nest inside one another"),
        "{err1}"
    );
    assert!(!err1.as_bytes().contains(&0x60), "{err1}");
    assert!(!nested_out_1.exists());

    // 2. board_dir nested inside --chip-dir.
    let chip_outer = scratch.0.join("chip_outer");
    let inner_board = chip_outer.join("boards").join("feather");
    fs::create_dir_all(&inner_board).unwrap();
    fs::write(chip_outer.join("clock.bow"), valid_bow).unwrap();
    fs::write(inner_board.join("tie.toml"), valid_tie_toml).unwrap();
    let nested_out_2 = scratch.0.join("nested2.tie");

    let res2 = Command::new(bin)
        .args([
            "tie",
            "pack",
            inner_board.to_str().unwrap(),
            "--chip-dir",
            chip_outer.to_str().unwrap(),
            "-o",
            nested_out_2.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(res2.status.code(), Some(2));
    let err2 = String::from_utf8(res2.stderr).unwrap();
    assert!(
        err2.contains("must not overlap or nest inside one another"),
        "{err2}"
    );
    assert!(!err2.as_bytes().contains(&0x60), "{err2}");
    assert!(!nested_out_2.exists());

    // 3. Non-existent output subdirectory inside board_dir and inside --chip-dir.
    let separate_chip = scratch.0.join("separate_chip");
    fs::create_dir_all(&separate_chip).unwrap();
    fs::write(separate_chip.join("clock.bow"), valid_bow).unwrap();

    let bad_board_sub_out = board_nested.join("nonexistent_sub").join("out.tie");
    let res3 = Command::new(bin)
        .args([
            "tie",
            "pack",
            board_nested.to_str().unwrap(),
            "--chip-dir",
            separate_chip.to_str().unwrap(),
            "-o",
            bad_board_sub_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(res3.status.code(), Some(2));
    let err3 = String::from_utf8(res3.stderr).unwrap();
    assert!(
        err3.contains("must not collide with or reside inside board source directory"),
        "{err3}"
    );
    assert!(!err3.as_bytes().contains(&0x60), "{err3}");

    let bad_chip_sub_out = separate_chip.join("nonexistent_sub").join("out.tie");
    let res4 = Command::new(bin)
        .args([
            "tie",
            "pack",
            board_nested.to_str().unwrap(),
            "--chip-dir",
            separate_chip.to_str().unwrap(),
            "-o",
            bad_chip_sub_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(res4.status.code(), Some(2));
    let err4 = String::from_utf8(res4.stderr).unwrap();
    assert!(
        err4.contains("must not collide with or reside inside --chip-dir"),
        "{err4}"
    );
    assert!(!err4.as_bytes().contains(&0x60), "{err4}");
}

// Issue #283 ([OBS-273-1]) CLI regression: explicit --manifest <path> requires
// a lowercase .toml file extension across bowfin check, bowfin verify, and
// bowfin build (failing closed with exit code 2 and zero-backtick diagnostics on
// weird_name.txt, main.bow, uppercase .TOML, .toml dotfile, and trailing slash),
// while multi-board .toml profile filenames (feather.toml, matrix.toml) succeed
// via --manifest and implicit CWD discovery strictly requires bowfin.toml.
#[test]
fn issue_283_cli_manifest_requires_toml_extension_and_accepts_profile_manifests() {
    use std::fs;
    use std::process::Command;

    let scratch = CliScratchDir::new("issue283-cli-manifest-toml");
    let bin = env!("CARGO_BIN_EXE_bowfin");

    let proj_dir = scratch.0.join("proj");
    fs::create_dir_all(proj_dir.join("src")).unwrap();
    let app_bow = "\
// Multi-board profile app with proven verified contract.\n\
type Duty = range 0..100;\n\
record Channel { level: Duty }\n\
verified function dim(ch: &mut Channel, step: Duty)\n\
    requires step <= ch.level\n\
    ensures ch.level == old(ch.level) - step\n\
{\n\
    ch.level -= step;\n\
}\n\
function main() -> Duty { return 42; }\n";
    let main_bow = proj_dir.join("src").join("main.bow");
    fs::write(&main_bow, app_bow).unwrap();

    let manifest_toml = "\
[project]\n\
name = \"profile-app\"\n\
version = \"0.1.0\"\n\
entry = \"src/main.bow\"\n\
[target]\n\
triple = \"thumbv7em-none-eabihf\"\n";

    // 1. Positive controls: feather.toml and matrix.toml succeed via explicit --manifest
    //    across check, verify --require-proof, and build --emit-c.
    for profile_name in ["feather.toml", "matrix.toml"] {
        let ppath = proj_dir.join(profile_name);
        fs::write(&ppath, manifest_toml).unwrap();

        let chk = Command::new(bin)
            .args(["check", "--manifest", ppath.to_str().unwrap()])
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
                ppath.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(
            ver.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&ver.stderr)
        );

        let out_c = scratch.0.join(format!("{profile_name}.c"));
        let bld = Command::new(bin)
            .args([
                "build",
                "--manifest",
                ppath.to_str().unwrap(),
                "--emit-c",
                "-o",
                out_c.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(
            bld.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&bld.stderr)
        );
        assert!(out_c.is_file());
    }

    // 2. Implicit CWD discovery strictly requires bowfin.toml (even when feather.toml
    //    and matrix.toml exist in proj_dir, running without --manifest fails closed
    //    until bowfin.toml is present, then succeeds once bowfin.toml is written).
    for sub in ["check", "verify", "build"] {
        let no_default = Command::new(bin)
            .current_dir(&proj_dir)
            .arg(sub)
            .output()
            .unwrap();
        assert_eq!(no_default.status.code(), Some(2), "CWD {sub} without bowfin.toml");
    }
    fs::write(proj_dir.join("bowfin.toml"), manifest_toml).unwrap();
    let auto_chk = Command::new(bin)
        .current_dir(&proj_dir)
        .arg("check")
        .output()
        .unwrap();
    assert_eq!(auto_chk.status.code(), Some(0));

    // 3. Negative controls: weird_name.txt (containing valid manifest TOML on disk),
    //    main.bow, uppercase .TOML, bare .toml dotfile, trailing slash, and backtick
    //    filename all fail closed with exit code 2 and zero-backtick diagnostics.
    let weird_txt = proj_dir.join("weird_name.txt");
    fs::write(&weird_txt, manifest_toml).unwrap();
    let bad_candidates = [
        weird_txt.to_string_lossy().into_owned(),
        main_bow.to_string_lossy().into_owned(),
        proj_dir.join("BOWFIN.TOML").to_string_lossy().into_owned(),
        proj_dir.join(".toml").to_string_lossy().into_owned(),
        format!("{}/", proj_dir.join("bowfin.toml").display()),
        "evil\x60manifest.txt".to_owned(),
    ];

    for bad_arg in &bad_candidates {
        for cmd_args in [
            vec!["check", "--manifest", bad_arg.as_str()],
            vec!["verify", "--manifest", bad_arg.as_str()],
            vec!["build", "--manifest", bad_arg.as_str(), "--emit-c"],
        ] {
            let res = Command::new(bin).args(&cmd_args).output().unwrap();
            assert_eq!(
                res.status.code(),
                Some(2),
                "expected exit 2 for {cmd_args:?}, stderr={}",
                String::from_utf8_lossy(&res.stderr)
            );
            assert!(res.stdout.is_empty());
            let stderr = String::from_utf8(res.stderr).unwrap();
            assert!(
                stderr.contains("must use the lowercase .toml extension"),
                "{cmd_args:?}: '{stderr}'"
            );
            assert!(
                !stderr.chars().any(|c| c != '\n' && c.is_control()),
                "{stderr:?}"
            );
            assert!(!stderr.as_bytes().contains(&0x60), "{stderr}");
        }
    }
}
