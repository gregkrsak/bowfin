use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use crate::execution::{prepare_execution, AdmissionLimits};

use super::{
    admit_native_build, resolve_authentic_gcc_with_env, resolve_pinned_llc_with_env, NativeBackend,
    NativeBuildError, NativeBuildRequest, NativeOutputMode, ScratchWorkspace,
};

#[test]
fn tool_free_emit_llvm_and_emit_c_succeed_even_with_broken_toolchain_overrides() {
    let source = include_str!("../../../../examples/ordinary_run.bow");
    let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
    let scratch = ScratchWorkspace::new("tool-free-emit").expect("scratch");

    let nonexistent_llc = scratch.dir.join("missing-llc-18");
    let nonexistent_gcc = scratch.dir.join("missing-gcc");
    let out_ll = scratch.dir.join("ordinary_demo.ll");
    let out_c = scratch.dir.join("ordinary_demo.c");

    let session_ll = admit_native_build(&exec, "demo").expect("admit llvm");
    assert_eq!(session_ll.root_function_name(), "demo");
    session_ll
        .finish(&NativeBuildRequest {
            mode: NativeOutputMode::EmitLlvmIr,
            output_path: out_ll.clone(),
            llc_override: Some(nonexistent_llc.clone()),
            gcc_override: Some(nonexistent_gcc.clone()),
        })
        .expect("tool-free --emit-llvm must never probe llc or gcc");

    let ll_text = fs::read_to_string(&out_ll).expect("read .ll");
    assert!(ll_text.contains("target triple = \"x86_64-unknown-linux-gnu\""));
    assert!(ll_text.contains(".note.GNU-stack"));

    let session_c = admit_native_build(&exec, "demo").expect("admit c17");
    session_c
        .finish(&NativeBuildRequest {
            mode: NativeOutputMode::EmitC17,
            output_path: out_c.clone(),
            llc_override: Some(nonexistent_llc),
            gcc_override: Some(nonexistent_gcc),
        })
        .expect("tool-free --emit-c must never probe llc or gcc");

    let c_text = fs::read_to_string(&out_c).expect("read .c");
    assert!(
        !c_text.contains('\x60'),
        "emitted C17 must contain zero backticks"
    );
    for section in [
        "Section 1: Runtime Include & 128-Bit Integer Typedefs",
        "Section 2: Nominal Record Struct Definitions",
        "Section 3: Function ABI Structs & BowfinAbiV2 Prototypes",
        "Section 4: Function Definitions",
        "Section 5: Root Invocation Thunk & Static Rodata Metadata Tables",
    ] {
        assert!(
            c_text.contains(section),
            "emitted C17 missing 5-section banner '{section}'"
        );
    }
}

#[test]
fn toolchain_probes_reject_clang_cc_non_18_llc_and_missing_overrides() {
    let scratch = ScratchWorkspace::new("probe-guards").expect("scratch");

    // Generic cc and cc.exe filenames must be rejected case-insensitively on all platforms.
    for alias in ["cc", "CC", "cc.exe", "CC.EXE", "Cc.Exe"] {
        let alias_path = scratch.dir.join(alias);
        let err = resolve_authentic_gcc_with_env(Some(&alias_path), None)
            .expect_err("reject generic cc/cc.exe alias");
        assert!(err.contains("generic cc alias"), "{err}");
        assert!(!err.as_bytes().contains(&0x60));
    }

    // Missing explicit overrides fail closed on all platforms without falling back to PATH.
    let missing = scratch.dir.join("does-not-exist");
    assert!(resolve_pinned_llc_with_env(None, Some(&missing)).is_err());
    assert!(resolve_authentic_gcc_with_env(None, Some(&missing)).is_err());

    #[cfg(unix)]
    {
        let write_script = |name: &str, body: &str| {
            let p = scratch.dir.join(name);
            fs::write(&p, body).expect("write fake tool script");
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).expect("chmod +x");
            p
        };

        // 1. Fake Clang pretending to be llc or gcc must be rejected.
        let fake_clang = write_script(
        "fake-clang",
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ] || [ \"$1\" = \"-v\" ]; then\n  echo 'Debian clang version 18.1.8'\n  echo 'Registered Targets: x86-64'\n  exit 0\nfi\necho '#define __clang__ 1'\necho '#define __GNUC__ 4'\n",
    );
        let llc_clang_err =
            resolve_pinned_llc_with_env(Some(&fake_clang), None).expect_err("reject clang as llc");
        assert!(llc_clang_err.contains("Clang frontend"));
        let gcc_clang_err = resolve_authentic_gcc_with_env(Some(&fake_clang), None)
            .expect_err("reject clang as gcc");
        assert!(gcc_clang_err.contains("not authentic GNU gcc"));

        // 2. Fake wrapper hiding clang in -v but defining __clang__ in -dM -E must be rejected.
        let sneaky_clang = write_script(
        "sneaky-gcc",
        "#!/bin/sh\nif [ \"$1\" = \"-v\" ]; then\n  echo 'gcc version 12.2.0'\n  exit 0\nfi\necho '#define __GNUC__ 12'\necho '#define __clang__ 1'\n",
    );
        let sneaky_err = resolve_authentic_gcc_with_env(Some(&sneaky_clang), None)
            .expect_err("reject sneaky __clang__ wrapper");
        assert!(sneaky_err.contains("__clang__"));

        // 3. Generic cc and cc.exe filenames must be rejected case-insensitively even as overrides.
        let cc_alias = write_script(
        "cc",
        "#!/bin/sh\nif [ \"$1\" = \"-v\" ]; then echo 'gcc version 12.2.0'; exit 0; fi\necho '#define __GNUC__ 12'\n",
    );
        let cc_err =
            resolve_authentic_gcc_with_env(Some(&cc_alias), None).expect_err("reject cc alias");
        assert!(cc_err.contains("generic cc alias"));

        // 4. Mock LLVM 16 llc is rejected under default LLVM 18 requirement,
        //    but accepted when explicitly supplied via --llc or BOWFIN_LLC.
        let fake_llc_16 = write_script(
        "fake-llc-16",
        "#!/bin/sh\necho 'Debian LLVM version 16.0.6'\necho '  Registered Targets:'\necho '    x86-64 - 64-bit X86'\n",
    );
        assert!(super::verify_llc_candidate(&fake_llc_16, true).is_err());
        assert!(resolve_pinned_llc_with_env(Some(&fake_llc_16), None).is_ok());
        assert!(resolve_pinned_llc_with_env(None, Some(&fake_llc_16)).is_ok());

        // 5. Missing explicit override fails closed without falling back to system binaries.
        let missing = scratch.dir.join("does-not-exist");
        assert!(resolve_pinned_llc_with_env(None, Some(&missing)).is_err());
        assert!(resolve_authentic_gcc_with_env(None, Some(&missing)).is_err());

        // 6. Executable build with invalid override returns NativeBuildError::Toolchain.
        let source = include_str!("../../../../examples/ordinary_run.bow");
        let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
        let session = admit_native_build(&exec, "demo").expect("admit");
        let err = session
            .finish(&NativeBuildRequest {
                mode: NativeOutputMode::Executable(NativeBackend::Llvm),
                output_path: scratch.dir.join("never_created"),
                llc_override: Some(fake_clang),
                gcc_override: None,
            })
            .expect_err("must reject clang override in executable build");
        assert!(matches!(err, NativeBuildError::Toolchain(_)));
    }
}

#[test]
fn rejection_summary_identifies_stage_n2b_and_function_coordinates() {
    // Stage N2B-2a admits explicit_effects.bow and sensor-demo programs while
    // populating Stage N2B guidance and function-scoped site summaries when
    // trusted profile metadata or ABI value ceilings are violated.
    let effects_source = include_str!("../../../../examples/explicit_effects.bow");
    let effects_exec =
        prepare_execution(effects_source, AdmissionLimits::default()).expect("prepare effects");
    assert!(admit_native_build(&effects_exec, "demo").is_ok());

    let sensor_source = include_str!("../../../../examples/trusted_sensor.bow");
    let sel = crate::trusted::Selection::sensor_demo(
        crate::trusted::Scenario::Sample,
        crate::trusted::Grants::ALL,
        &["sample"],
    )
    .expect("Selection::sensor_demo");
    let sensor_exec = crate::execution::prepare_execution_with_profile(
        sensor_source,
        AdmissionLimits::default(),
        &sel,
    )
    .expect("prepare trusted_sensor");
    assert!(admit_native_build(&sensor_exec, "sample").is_ok());

    // Synthetic unapproved resource fixture passes Contract::extract and
    // produces fail-closed Stage N2B resource rejections with coordinates.
    let unapproved_exec = crate::execution::prepare_synthetic(
        crate::hir::resources::fixture_with("fn sample(){let a=acquire();}"),
        AdmissionLimits::default(),
    )
    .expect("prepare synthetic resource fixture");
    let Err(NativeBuildError::Rejected(diag)) = admit_native_build(&unapproved_exec, "sample")
    else {
        panic!("unapproved resource fixture must reject in Stage N2B-2a");
    };
    assert!(diag.involves_stage_n2b);
    assert!(!diag.truncated);
    let rendered_rejection = NativeBuildError::Rejected(diag.clone()).to_string();
    assert!(
        rendered_rejection.starts_with("Stage N2B-2 native admission rejected at "),
        "unexpected driver rejection display: {rendered_rejection}"
    );
    assert!(!rendered_rejection.contains("Stage N2B-2a"));
    assert!(!diag.sites.is_empty());
    assert!(diag
        .sites
        .iter()
        .any(|s| s.function_name.as_deref() == Some("sample")));

    // An oversized 4344-byte nested Result in the call closure fails closed
    // with function coordinates and involves_stage_n2b == false.
    let l1 = "Result<success: Row16, failure: Row16>";
    let l2 = format!("Result<success: {l1}, failure: {l1}>");
    let l3 = format!("Result<success: {l2}, failure: {l2}>");
    let l4 = format!("Result<success: {l3}, failure: {l3}>");
    let l5 = format!("Result<success: {l4}, failure: {l4}>");
    let oversized_src = format!(
        "// Oversized 4344-byte Result fixture exceeding 4096 bytes.\n             type Small = range 0..10;\n             record Row16 {{ f0: Small, f1: Small, f2: Small, f3: Small, f4: Small, f5: Small, f6: Small, f7: Small, f8: Small, f9: Small, f10: Small, f11: Small, f12: Small, f13: Small, f14: Small, f15: Small }}\n             fn mk() -> Row16 {{ return Row16 {{ f0: 1, f1: 1, f2: 1, f3: 1, f4: 1, f5: 1, f6: 1, f7: 1, f8: 1, f9: 1, f10: 1, f11: 1, f12: 1, f13: 1, f14: 1, f15: 1 }}; }}\n             fn drop_l1(x: {l1}) -> bool {{ match x {{ Ok(a) => {{ return a.f0 == 1; }} Error(b) => {{ return b.f0 == 1; }} }} }}\n             fn drop_l2(x: {l2}) -> bool {{ match x {{ Ok(a) => {{ return drop_l1(a); }} Error(b) => {{ return drop_l1(b); }} }} }}\n             fn drop_l3(x: {l3}) -> bool {{ match x {{ Ok(a) => {{ return drop_l2(a); }} Error(b) => {{ return drop_l2(b); }} }} }}\n             fn drop_l4(x: {l4}) -> bool {{ match x {{ Ok(a) => {{ return drop_l3(a); }} Error(b) => {{ return drop_l3(b); }} }} }}\n             fn wide() -> {l5} {{ return Ok(Ok(Ok(Ok(Ok(mk()))))); }}\n             fn demo() -> bool {{ if false {{ match wide() {{ Ok(a) => {{ return drop_l4(a); }} Error(b) => {{ return drop_l4(b); }} }} }} return true; }}\n"
    );
    let wide_limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };
    let oversized_exec = prepare_execution(&oversized_src, wide_limits).expect("prepare oversized");
    let Err(NativeBuildError::Rejected(abi_diag)) = admit_native_build(&oversized_exec, "demo")
    else {
        panic!("oversized Result must reject at BowfinAbiV2 ceiling");
    };
    assert!(!abi_diag.involves_stage_n2b);
    assert!(abi_diag
        .sites
        .iter()
        .any(|s| s.function_name.as_deref() == Some("wide")));
}

#[test]
fn exclusive_scratch_workspace_and_atomic_staging_resist_preexisting_collisions() {
    use std::sync::atomic::{AtomicU64, Ordering};

    let outer = ScratchWorkspace::new("exclusive-outer").expect("outer scratch");
    #[cfg(unix)]
    {
        let outer_mode = fs::metadata(&outer.dir)
            .expect("outer meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            outer_mode, 0o700,
            "ScratchWorkspace must create mode 0o700 on Unix"
        );
    }

    let pid = std::process::id();

    // 1. Pre-populate sequence 0 (directory) and sequence 1 (file or symlink) so
    //    ScratchWorkspace::new_in must retry exclusively onto sequence 2.
    let ws_seq = AtomicU64::new(0);
    let pre_dir_0 = outer.dir.join(format!("bowfin-n2a-driver-retry-{pid}-0"));
    let pre_entry_1 = outer.dir.join(format!("bowfin-n2a-driver-retry-{pid}-1"));
    fs::create_dir(&pre_dir_0).expect("pre-create seq 0 dir");
    fs::write(pre_dir_0.join("keep.txt"), "untouched").expect("seed keep.txt");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outer.dir.join("dangling-target"), &pre_entry_1)
            .expect("pre-create seq 1 symlink");
    }
    #[cfg(not(unix))]
    {
        fs::write(&pre_entry_1, "occupied").expect("pre-create seq 1 file");
    }

    let inner = ScratchWorkspace::new_in(&outer.dir, "retry", &ws_seq).expect("exclusive retry");
    assert_eq!(
        inner.dir,
        outer.dir.join(format!("bowfin-n2a-driver-retry-{pid}-2"))
    );
    assert_eq!(ws_seq.load(Ordering::Relaxed), 3);
    #[cfg(unix)]
    {
        let inner_mode = fs::metadata(&inner.dir)
            .expect("inner meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(inner_mode, 0o700);
    }
    assert_eq!(
        fs::read_to_string(pre_dir_0.join("keep.txt")).expect("keep.txt intact"),
        "untouched"
    );

    // 2. Pre-populate .bowfin-stage-{pid}-0.tmp (file) and .bowfin-stage-{pid}-1.tmp
    //    (symlink on Unix) and verify write_file_atomically_with_seq skips both without
    //    clobbering or following symlinks.
    let stage_seq = AtomicU64::new(0);
    let pre_stage_0 = outer.dir.join(format!(".bowfin-stage-{pid}-0.tmp"));
    let pre_stage_1 = outer.dir.join(format!(".bowfin-stage-{pid}-1.tmp"));
    let victim = outer.dir.join("victim.txt");
    fs::write(&pre_stage_0, "do-not-truncate").expect("seed pre_stage_0");
    fs::write(&victim, "victim-intact").expect("seed victim");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&victim, &pre_stage_1).expect("symlink pre_stage_1");
    }
    #[cfg(not(unix))]
    {
        fs::write(&pre_stage_1, "do-not-truncate-1").expect("seed pre_stage_1");
    }

    let final_out = outer.dir.join("emitted_output.bin");
    super::write_file_atomically_with_seq(
        &super::ValidatedOutputPath::new(&final_out, "driver-test").unwrap(),
        b"atomic-payload",
        true,
        &stage_seq,
    )
    .expect("atomic write after skipping collisions");
    assert_eq!(stage_seq.load(Ordering::Relaxed), 3);
    assert_eq!(
        fs::read(&final_out).expect("read final_out"),
        b"atomic-payload"
    );
    assert_eq!(
        fs::read_to_string(&pre_stage_0).expect("pre_stage_0 intact"),
        "do-not-truncate"
    );
    assert_eq!(
        fs::read_to_string(&victim).expect("victim intact"),
        "victim-intact"
    );
    #[cfg(unix)]
    {
        let out_mode = fs::metadata(&final_out)
            .expect("out meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(out_mode, 0o755);
    }
}

#[test]
fn tool_stderr_summary_caps_oversized_diagnostics_on_utf8_char_boundaries() {
    assert_eq!(super::summarize_tool_stderr(b""), "non-zero exit status");
    assert_eq!(
        super::summarize_tool_stderr(b"   \n  llc-18: error: invalid instruction  \nsecond"),
        "llc-18: error: invalid instruction"
    );

    // Place a 3-byte UTF-8 smart quote (\u{2018} = E2 80 98) straddling byte 256.
    let mut long_line = "a".repeat(super::MAX_TOOL_STDERR_DETAIL_BYTES - 1);
    long_line.push('\u{2018}');
    long_line.push_str(&"b".repeat(4096));
    let summary = super::summarize_tool_stderr(long_line.as_bytes());
    assert!(summary.ends_with("..."));
    assert!(summary.len() <= super::MAX_TOOL_STDERR_DETAIL_BYTES + 3);
}

// Verify Phase 1 driver and session target boundaries: offline EmitLlvmIr
// and EmitC17 succeed for NativeTarget::X86_64PcWindowsGnu without probing
// llc or gcc, whereas PeCoff Executable linking, PeCoff SharedObject
// linking, and PeCoff in-process session loading fail closed with plain,
// human-readable diagnostics containing zero Markdown backticks.
#[test]
fn win64_driver_offline_emission_succeeds_and_pecoff_linking_and_sessions_fail_closed() {
    use super::super::abi::NativeTarget;
    use super::super::session::{validate_session_target, NativeSessionError};
    use super::admit_native_build_for_target;

    let source = include_str!("../../../../examples/ordinary_run.bow");
    let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
    let scratch = ScratchWorkspace::new("win64-phase1").expect("scratch");

    let missing_llc = scratch.dir.join("missing-llc-18");
    let missing_gcc = scratch.dir.join("missing-gcc");
    let win_ll_path = scratch.dir.join("ordinary_win64.ll");
    let win_c_path = scratch.dir.join("ordinary_win64.c");

    let s_ll = admit_native_build_for_target(&exec, "demo", NativeTarget::X86_64PcWindowsGnu)
        .expect("admit win64 llvm");
    assert_eq!(s_ll.target(), NativeTarget::X86_64PcWindowsGnu);
    assert_eq!(s_ll.root_function_name(), "demo");
    s_ll.finish(&NativeBuildRequest {
        mode: NativeOutputMode::EmitLlvmIr,
        output_path: win_ll_path.clone(),
        llc_override: Some(missing_llc.clone()),
        gcc_override: Some(missing_gcc.clone()),
    })
    .expect("offline Win64 LLVM IR emission must not invoke host tools");

    let ll_bytes = fs::read(&win_ll_path).expect("read win64 .ll");
    assert!(!ll_bytes.contains(&0x60));
    let ll_text = String::from_utf8(ll_bytes).expect("utf8 .ll");
    assert!(ll_text.contains("target triple = \"x86_64-pc-windows-gnu\""));
    assert!(ll_text.contains("target datalayout = \"e-m:w-"));
    assert!(!ll_text.contains(".note.GNU-stack"));
    assert!(!ll_text.contains(".previous"));

    let s_c = admit_native_build_for_target(&exec, "demo", NativeTarget::X86_64PcWindowsGnu)
        .expect("admit win64 c17");
    s_c.finish(&NativeBuildRequest {
        mode: NativeOutputMode::EmitC17,
        output_path: win_c_path.clone(),
        llc_override: Some(missing_llc.clone()),
        gcc_override: Some(missing_gcc.clone()),
    })
    .expect("offline Win64 C17 emission must not invoke host tools");

    let c_bytes = fs::read(&win_c_path).expect("read win64 .c");
    assert!(!c_bytes.contains(&0x60));
    let c_text = String::from_utf8(c_bytes).expect("utf8 .c");
    assert!(c_text.contains("Target Triple  : x86_64-pc-windows-gnu"));

    // PeCoff Executable fails closed on non-Windows hosts (cross-target rejection)
    // and fails closed on Windows hosts when missing_gcc / missing_llc overrides are passed.
    for backend in [NativeBackend::Llvm, NativeBackend::C] {
        let never_out = scratch.dir.join("never_linked.exe");
        let session =
            admit_native_build_for_target(&exec, "demo", NativeTarget::X86_64PcWindowsGnu)
                .expect("admit win64 exe check");
        let err = session
            .finish(&NativeBuildRequest {
                mode: NativeOutputMode::Executable(backend),
                output_path: never_out.clone(),
                llc_override: Some(missing_llc.clone()),
                gcc_override: Some(missing_gcc.clone()),
            })
            .expect_err("PeCoff Executable with cross-host or missing tools must fail closed");
        assert!(!never_out.exists());
        match &err {
            NativeBuildError::Toolchain(msg) => {
                if NativeTarget::host() != Some(NativeTarget::X86_64PcWindowsGnu) {
                    assert!(msg.contains("x86_64-pc-windows-gnu"), "{msg}");
                    assert!(msg.contains("requires a matching host platform"), "{msg}");
                } else {
                    assert!(msg.contains("missing-gcc"), "{msg}");
                }
                assert!(!msg.as_bytes().contains(&0x60));
            }
            other => panic!("expected NativeBuildError::Toolchain, got {other:?}"),
        }
        assert!(!err.to_string().as_bytes().contains(&0x60));
    }

    // PeCoff SharedObject linking fails closed on non-Windows hosts (cross-target
    // rejection) and fails closed on Windows hosts when missing tool overrides are passed.
    for backend in [NativeBackend::Llvm, NativeBackend::C] {
        let never_dll = scratch.dir.join("never_linked.dll");
        let session =
            admit_native_build_for_target(&exec, "demo", NativeTarget::X86_64PcWindowsGnu)
                .expect("admit win64 shared-object check");
        let err = session
            .finish(&NativeBuildRequest {
                mode: NativeOutputMode::SharedObject(backend),
                output_path: never_dll.clone(),
                llc_override: Some(missing_llc.clone()),
                gcc_override: Some(missing_gcc.clone()),
            })
            .expect_err("PeCoff SharedObject with cross-host or missing tools must fail closed");
        assert!(!never_dll.exists());
        match &err {
            NativeBuildError::Toolchain(msg) => {
                if NativeTarget::host() != Some(NativeTarget::X86_64PcWindowsGnu) {
                    assert!(msg.contains("x86_64-pc-windows-gnu"), "{msg}");
                    assert!(msg.contains("requires a matching host platform"), "{msg}");
                } else {
                    assert!(msg.contains("missing-gcc"), "{msg}");
                }
                assert!(!msg.as_bytes().contains(&0x60));
            }
            other => panic!("expected NativeBuildError::Toolchain, got {other:?}"),
        }
        assert!(!err.to_string().as_bytes().contains(&0x60));
    }

    // Session target validation succeeds for the running host target and fails
    // closed with UnsupportedPlatform (and zero backticks) for foreign targets.
    if NativeTarget::host() == Some(NativeTarget::X86_64PcWindowsGnu) {
        assert!(validate_session_target(NativeTarget::X86_64PcWindowsGnu).is_ok());
        let foreign_err = validate_session_target(NativeTarget::X86_64UnknownLinuxGnu)
            .expect_err("foreign Linux ELF session target must fail closed on Windows");
        assert!(matches!(
            foreign_err,
            NativeSessionError::UnsupportedPlatform(_)
        ));
        assert!(!foreign_err.to_string().as_bytes().contains(&0x60));
    } else {
        let sess_err = validate_session_target(NativeTarget::X86_64PcWindowsGnu)
            .expect_err("foreign PeCoff session target must fail closed on non-Windows host");
        match &sess_err {
            NativeSessionError::UnsupportedPlatform(msg) => {
                assert!(msg.contains("PE-COFF"), "{msg}");
                assert!(!msg.as_bytes().contains(&0x60));
            }
            other => panic!("expected UnsupportedPlatform, got {other:?}"),
        }
        assert!(!sess_err.to_string().as_bytes().contains(&0x60));
    }
}

// Verify Phase 3 production PE-COFF shared-object compilation audits both
// the compiled COFF module object and the linked PE32+ DLL (including
// IMAGE_FILE_DLL, NX_COMPAT/DYNAMIC_BASE/HIGH_ENTROPY_VA, OS-only DLL
// imports, and all 9 BowfinAbiV2 exports) before materializing output_path,
// failing closed with zero-backtick NativeBuildError::Toolchain and leaving
// output_path absent on any violation.
#[test]
fn pecoff_production_shared_object_driver_audits_coff_and_dll_before_output_write() {
    use super::super::abi::ObjectFormat;
    use super::super::pe_audit::tests::{
        build_synthetic_pe32_plus_dll, default_required_dll_exports_sorted,
    };
    use super::audit_and_write_linked_shared_object;

    let scratch = ScratchWorkspace::new("phase3-pecoff-dll-gate").expect("scratch");
    let req_exports = default_required_dll_exports_sorted();

    let unhardened_dll = build_synthetic_pe32_plus_dll(
        0x0002 | 0x2000,
        0x0040 | 0x0020,
        &["KERNEL32.dll"],
        &req_exports,
    );
    let dyn_runtime_dll = build_synthetic_pe32_plus_dll(
        0x0002 | 0x2000,
        0x0100 | 0x0040 | 0x0020,
        &["KERNEL32.dll", "libwinpthread-1.dll"],
        &req_exports,
    );
    let missing_meta_exports: Vec<(&str, bool)> = req_exports
        .iter()
        .copied()
        .filter(|(name, _)| *name != "bowfin_v2_module_meta")
        .collect();
    let missing_meta_dll = build_synthetic_pe32_plus_dll(
        0x0002 | 0x2000,
        0x0100 | 0x0040 | 0x0020,
        &["KERNEL32.dll"],
        &missing_meta_exports,
    );

    for (idx, (bad_dll, needle)) in [
        (&unhardened_dll, "NX_COMPAT"),
        (&dyn_runtime_dll, "libwinpthread-1.dll"),
        (&missing_meta_dll, "bowfin_v2_module_meta"),
    ]
    .into_iter()
    .enumerate()
    {
        let never_dll = scratch.dir.join(format!("never_written_{idx}.dll"));
        let dll_err =
            audit_and_write_linked_shared_object(ObjectFormat::PeCoff, bad_dll, &never_dll)
                .expect_err("non-compliant PE32+ DLL must fail closed");
        assert!(
            !never_dll.exists(),
            "non-compliant PE32+ DLL must never materialize output_path"
        );
        match &dll_err {
            NativeBuildError::Toolchain(msg) => {
                assert!(
                    msg.contains("PE-COFF shared-library hardening verification failed"),
                    "{msg}"
                );
                assert!(msg.contains(needle), "{msg}");
                assert!(!msg.as_bytes().contains(&0x60));
            }
            other => panic!("expected NativeBuildError::Toolchain, got {other:?}"),
        }
        assert!(!dll_err.to_string().as_bytes().contains(&0x60));
    }

    let valid_dll = build_synthetic_pe32_plus_dll(
        0x0002 | 0x2000,
        0x0100 | 0x0040 | 0x0020,
        &["KERNEL32.dll", "msvcrt.dll"],
        &req_exports,
    );
    let accepted_dll = scratch.dir.join("accepted_hardened.dll");
    audit_and_write_linked_shared_object(ObjectFormat::PeCoff, &valid_dll, &accepted_dll)
        .expect("compliant hardened PE32+ DLL must write atomically");
    assert_eq!(
        fs::read(&accepted_dll).expect("read accepted.dll"),
        valid_dll
    );

    #[cfg(unix)]
    {
        use super::super::abi::NativeTarget;
        use super::super::pe_audit::tests::build_synthetic_coff_object;
        use super::super::prepare_named_native_module_v2_for_target;
        use super::compile_prepared_shared_object_with_host;

        let source = include_str!("../../../../examples/ordinary_run.bow");
        let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
        let prepared = prepare_named_native_module_v2_for_target(
            &exec,
            "demo",
            NativeTarget::X86_64PcWindowsGnu,
        )
        .expect("prepare win64 module");

        let bad_coff_bytes =
            build_synthetic_coff_object(&[("bowfin_rt_v2_charge_fuel", 0, 2), ("memcpy", 0, 2)]);
        let valid_coff_bytes = build_synthetic_coff_object(&[
            ("bowfin_fn_0", 1, 2),
            ("bowfin_rt_v2_charge_fuel", 0, 2),
            ("___chkstk_ms", 0, 2),
        ]);

        let bad_coff_fixture = scratch.dir.join("dll_fixture_bad.obj");
        let good_coff_fixture = scratch.dir.join("dll_fixture_good.obj");
        let bad_dll_fixture = scratch.dir.join("dll_fixture_bad.dll");
        let good_dll_fixture = scratch.dir.join("dll_fixture_good.dll");
        fs::write(&bad_coff_fixture, &bad_coff_bytes).unwrap();
        fs::write(&good_coff_fixture, &valid_coff_bytes).unwrap();
        fs::write(&bad_dll_fixture, &missing_meta_dll).unwrap();
        fs::write(&good_dll_fixture, &valid_dll).unwrap();

        let make_mock_mingw_dll_gcc =
            |name: &str, obj_fixture: &std::path::Path, dll_fixture: &std::path::Path| {
                let script = scratch.dir.join(name);
                let body = format!(
                    "#!/bin/sh\n\
if [ \"$1\" = \"-v\" ]; then\n\
  echo 'gcc version 16.2.0 (MinGW-W64)'\n\
  exit 0\n\
fi\n\
if [ \"$1\" = \"-x\" ]; then\n\
  echo '#define __GNUC__ 16'\n\
  echo '#define __x86_64__ 1'\n\
  echo '#define __MINGW64__ 1'\n\
  exit 0\n\
fi\n\
for arg in \"$@\"; do\n\
  if [ \"$arg\" = \"-fPIC\" ]; then\n\
echo 'error: -fPIC must not be passed for PeCoff C17/DLL builds' >&2\n\
exit 1\n\
  fi\n\
done\n\
is_c=0\n\
out=''\n\
prev=''\n\
for arg in \"$@\"; do\n\
  if [ \"$arg\" = \"-c\" ]; then is_c=1; fi\n\
  if [ \"$prev\" = \"-o\" ]; then out=\"$arg\"; fi\n\
  prev=\"$arg\"\n\
done\n\
if [ \"$is_c\" = \"1\" ]; then\n\
  cp '{}' \"$out\"\n\
else\n\
  cp '{}' \"$out\"\n\
fi\n",
                    obj_fixture.display(),
                    dll_fixture.display()
                );
                fs::write(&script, body).unwrap();
                fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
                script
            };

        let mock_bad_coff = make_mock_mingw_dll_gcc(
            "mock-mingw-dll-bad-coff",
            &bad_coff_fixture,
            &bad_dll_fixture,
        );
        let never_dll_1 = scratch.dir.join("never_e2e_1.dll");
        let err_1 = compile_prepared_shared_object_with_host(
            &prepared,
            NativeBackend::C,
            &never_dll_1,
            None,
            Some(&mock_bad_coff),
            Some(NativeTarget::X86_64PcWindowsGnu),
        )
        .expect_err("forged COFF object must abort compile_prepared_shared_object");
        assert!(!never_dll_1.exists());
        assert!(err_1.to_string().contains("memcpy"), "{err_1}");
        assert!(!err_1.to_string().as_bytes().contains(&0x60));

        let mock_bad_dll = make_mock_mingw_dll_gcc(
            "mock-mingw-dll-missing-export",
            &good_coff_fixture,
            &bad_dll_fixture,
        );
        let never_dll_2 = scratch.dir.join("never_e2e_2.dll");
        let err_2 = compile_prepared_shared_object_with_host(
            &prepared,
            NativeBackend::C,
            &never_dll_2,
            None,
            Some(&mock_bad_dll),
            Some(NativeTarget::X86_64PcWindowsGnu),
        )
        .expect_err("DLL missing bowfin_v2_module_meta must abort before output write");
        assert!(!never_dll_2.exists());
        assert!(
            err_2.to_string().contains("bowfin_v2_module_meta"),
            "{err_2}"
        );
        assert!(!err_2.to_string().as_bytes().contains(&0x60));

        let mock_good_dll =
            make_mock_mingw_dll_gcc("mock-mingw-dll-good", &good_coff_fixture, &good_dll_fixture);
        let ok_dll = scratch.dir.join("ok_e2e.dll");
        compile_prepared_shared_object_with_host(
            &prepared,
            NativeBackend::C,
            &ok_dll,
            None,
            Some(&mock_good_dll),
            Some(NativeTarget::X86_64PcWindowsGnu),
        )
        .expect("compliant COFF + PE32+ DLL must succeed end-to-end");
        assert_eq!(fs::read(&ok_dll).unwrap(), valid_dll);
    }
}

// Verify F-257-01: production PE-COFF executable compilation audits both the
// compiled COFF module object and the linked PE32+ executable before
// materializing output_path, failing closed with NativeBuildError::Toolchain
// (zero Markdown backticks) and leaving output_path absent on any violation.
#[test]
fn pecoff_production_executable_driver_audits_coff_and_pe_before_output_write() {
    use super::super::pe_audit::tests::{build_synthetic_coff_object, build_synthetic_pe32_plus};
    use super::{audit_and_write_linked_executable, audit_compiled_module_object};

    let scratch = ScratchWorkspace::new("f257-01-pecoff-gate").expect("scratch");

    // 1. Non-compliant COFF module object (unauthorized undefined memcpy symbol)
    //    fails audit_compiled_module_object with zero-backtick Toolchain error.
    let bad_coff_bytes =
        build_synthetic_coff_object(&[("bowfin_rt_v2_charge_fuel", 0, 2), ("memcpy", 0, 2)]);
    let bad_coff_path = scratch.dir.join("bad_module.o");
    fs::write(&bad_coff_path, &bad_coff_bytes).expect("write bad COFF");
    let coff_err = audit_compiled_module_object(
        super::super::abi::NativeTarget::X86_64PcWindowsGnu,
        &bad_coff_path,
    )
    .expect_err("COFF object with unauthorized memcpy symbol must fail closed");
    match &coff_err {
        NativeBuildError::Toolchain(msg) => {
            assert!(msg.contains("PE-COFF object verification failed"), "{msg}");
            assert!(msg.contains("memcpy"), "{msg}");
            assert!(!msg.as_bytes().contains(&0x60));
        }
        other => panic!("expected NativeBuildError::Toolchain, got {other:?}"),
    }
    assert!(!coff_err.to_string().as_bytes().contains(&0x60));

    let valid_coff_bytes = build_synthetic_coff_object(&[
        ("bowfin_fn_0", 1, 2),
        ("bowfin_rt_v2_charge_fuel", 0, 2),
        ("___chkstk_ms", 0, 2),
    ]);
    let valid_coff_path = scratch.dir.join("valid_module.o");
    fs::write(&valid_coff_path, &valid_coff_bytes).expect("write valid COFF");
    audit_compiled_module_object(
        super::super::abi::NativeTarget::X86_64PcWindowsGnu,
        &valid_coff_path,
    )
    .expect("compliant COFF module object must pass");

    // 2. Non-compliant PE32+ executable bytes (missing NX_COMPAT, importing
    //    dynamic libwinpthread-1.dll, or zero AddressOfEntryPoint) fail closed
    //    before write_file_atomically and never create output_path.
    let unhardened_pe = build_synthetic_pe32_plus(
        0x8664,
        0x0002,
        0x020B,
        0x0040 | 0x0020,
        0x4000_0040,
        &["KERNEL32.dll"],
    );
    let dyn_runtime_pe = build_synthetic_pe32_plus(
        0x8664,
        0x0002,
        0x020B,
        0x0100 | 0x0040 | 0x0020,
        0x4000_0040,
        &["KERNEL32.dll", "libwinpthread-1.dll"],
    );
    for (idx, bad_pe) in [
        (&unhardened_pe, "NX_COMPAT"),
        (&dyn_runtime_pe, "libwinpthread-1.dll"),
    ]
    .into_iter()
    .enumerate()
    {
        let never_exe = scratch.dir.join(format!("never_written_{idx}.exe"));
        let pe_err = audit_and_write_linked_executable(
            super::super::abi::NativeTarget::X86_64PcWindowsGnu,
            false,
            false,
            bad_pe.0,
            &never_exe,
        )
        .expect_err("non-compliant PE32+ executable must fail closed");
        assert!(
            !never_exe.exists(),
            "non-compliant PE32+ executable must never materialize output_path"
        );
        match &pe_err {
            NativeBuildError::Toolchain(msg) => {
                assert!(
                    msg.contains("PE-COFF executable hardening verification failed"),
                    "{msg}"
                );
                assert!(msg.contains(bad_pe.1), "{msg}");
                assert!(!msg.as_bytes().contains(&0x60));
            }
            other => panic!("expected NativeBuildError::Toolchain, got {other:?}"),
        }
        assert!(!pe_err.to_string().as_bytes().contains(&0x60));
    }

    let valid_pe = build_synthetic_pe32_plus(
        0x8664,
        0x0002,
        0x020B,
        0x0100 | 0x0040 | 0x0020,
        0x4000_0040,
        &["KERNEL32.dll", "msvcrt.dll"],
    );
    let accepted_exe = scratch.dir.join("accepted_hardened.exe");
    audit_and_write_linked_executable(
        super::super::abi::NativeTarget::X86_64PcWindowsGnu,
        false,
        false,
        &valid_pe,
        &accepted_exe,
    )
    .expect("compliant hardened PE32+ executable must write atomically");
    assert_eq!(
        fs::read(&accepted_exe).expect("read accepted.exe"),
        valid_pe
    );

    // 3. Drive the full end-to-end compile_native_executable_with_host pipeline
    //    on Unix with a synthetic MinGW gcc wrapper producing non-compliant COFF
    //    and non-compliant PE32+ outputs, proving output_path is never created.
    #[cfg(unix)]
    {
        use super::super::abi::NativeTarget;
        use super::super::prepare_named_native_module_v2_for_target;
        use super::compile_native_executable_with_host;

        let source = include_str!("../../../../examples/ordinary_run.bow");
        let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
        let prepared = prepare_named_native_module_v2_for_target(
            &exec,
            "demo",
            NativeTarget::X86_64PcWindowsGnu,
        )
        .expect("prepare win64 module");

        let bad_coff_fixture = scratch.dir.join("fixture_bad.obj");
        let good_coff_fixture = scratch.dir.join("fixture_good.obj");
        let bad_pe_fixture = scratch.dir.join("fixture_bad.exe");
        fs::write(&bad_coff_fixture, &bad_coff_bytes).unwrap();
        fs::write(&good_coff_fixture, &valid_coff_bytes).unwrap();
        fs::write(&bad_pe_fixture, &dyn_runtime_pe).unwrap();

        let make_mock_mingw_gcc =
            |name: &str, obj_fixture: &std::path::Path, exe_fixture: &std::path::Path| {
                let script = scratch.dir.join(name);
                let body = format!(
                    r#"#!/bin/sh
if [ "$1" = "-v" ]; then
  echo 'gcc version 16.2.0 (MinGW-W64)'
  exit 0
fi
if [ "$1" = "-x" ]; then
  echo '#define __GNUC__ 16'
  echo '#define __x86_64__ 1'
  echo '#define __MINGW64__ 1'
  exit 0
fi
is_c=0
out=''
prev=''
for arg in "$@"; do
  if [ "$arg" = "-c" ]; then is_c=1; fi
  if [ "$prev" = "-o" ]; then out="$arg"; fi
  prev="$arg"
done
if [ "$is_c" = "1" ]; then
  cp '{}' "$out"
else
  cp '{}' "$out"
fi
"#,
                    obj_fixture.display(),
                    exe_fixture.display()
                );
                fs::write(&script, body).unwrap();
                fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
                script
            };

        // 3a. Forged COFF object fails closed inside compile_native_executable_with_host.
        let mock_gcc_bad_coff = make_mock_mingw_gcc(
            "mock-mingw-bad-coff-gcc",
            &bad_coff_fixture,
            &bad_pe_fixture,
        );
        let never_e2e_1 = scratch.dir.join("never_e2e_1.exe");
        let e2e_err_1 = compile_native_executable_with_host(
            &prepared,
            NativeBackend::C,
            &NativeBuildRequest {
                mode: NativeOutputMode::Executable(NativeBackend::C),
                output_path: never_e2e_1.clone(),
                llc_override: None,
                gcc_override: Some(mock_gcc_bad_coff),
            },
            Some(NativeTarget::X86_64PcWindowsGnu),
        )
        .expect_err("forged COFF object must abort compile_native_executable");
        assert!(!never_e2e_1.exists());
        assert!(e2e_err_1.to_string().contains("memcpy"), "{e2e_err_1}");
        assert!(!e2e_err_1.to_string().as_bytes().contains(&0x60));

        // 3b. Valid COFF object + non-compliant linked PE32+ fails closed before output write.
        let mock_gcc_bad_pe =
            make_mock_mingw_gcc("mock-mingw-bad-pe-gcc", &good_coff_fixture, &bad_pe_fixture);
        let never_e2e_2 = scratch.dir.join("never_e2e_2.exe");
        let e2e_err_2 = compile_native_executable_with_host(
            &prepared,
            NativeBackend::C,
            &NativeBuildRequest {
                mode: NativeOutputMode::Executable(NativeBackend::C),
                output_path: never_e2e_2.clone(),
                llc_override: None,
                gcc_override: Some(mock_gcc_bad_pe),
            },
            Some(NativeTarget::X86_64PcWindowsGnu),
        )
        .expect_err("non-compliant linked PE32+ must abort compile_native_executable");
        assert!(!never_e2e_2.exists());
        assert!(
            e2e_err_2.to_string().contains("libwinpthread-1.dll"),
            "{e2e_err_2}"
        );
        assert!(!e2e_err_2.to_string().as_bytes().contains(&0x60));
    }
}

// Verify Phase 2 toolchain discovery helpers: rustc sysroot llvm-tools-preview
// llc path derivation, case-insensitive cc/cc.exe rejection, and target-authentic
// gcc predefined C macro validation for Linux (__linux__ + __x86_64__) and
// Windows MinGW-w64 (__MINGW64__ + __x86_64__).
#[test]
fn phase2_sysroot_llc_paths_and_gcc_target_macro_authenticity_guards() {
    use super::super::abi::NativeTarget;
    use std::path::Path;

    let cands = super::build_rustc_sysroot_llc_candidates(
        "/opt/rust/toolchains/1.80.0\n",
        "rustc 1.80.0\nbinary: rustc\nhost: x86_64-pc-windows-msvc\nrelease: 1.80.0\n",
    );
    assert_eq!(cands.len(), 2);
    assert!(cands.iter().any(
        |p| p.ends_with("lib/rustlib/x86_64-pc-windows-msvc/bin/llc.exe")
            || p.ends_with(r"lib\rustlib\x86_64-pc-windows-msvc\bin\llc.exe")
    ));
    assert!(
        super::build_rustc_sysroot_llc_candidates("", "host: x86_64-unknown-linux-gnu").is_empty()
    );
    assert!(super::build_rustc_sysroot_llc_candidates("/sysroot", "release: 1.80.0").is_empty());

    let gcc_path = Path::new("x86_64-w64-mingw32-gcc.exe");
    let valid_v = "Using built-in specs.\ngcc version 16.2.0 (MinGW-W64 x86_64-ucrt-posix-seh)\n";
    let linux_macros = "#define __GNUC__ 14\n#define __x86_64__ 1\n#define __linux__ 1\n";
    let win64_macros = "#define __GNUC__ 16\n#define __x86_64__ 1\n#define __MINGW64__ 1\n";
    let win32_macros = "#define __GNUC__ 16\n#define __i386__ 1\n#define __MINGW32__ 1\n#define __MINGW64_VERSION_MAJOR 14\n";

    assert!(super::verify_gcc_banners_and_macros(
        gcc_path,
        valid_v,
        linux_macros,
        NativeTarget::X86_64UnknownLinuxGnu
    )
    .is_ok());
    assert!(super::verify_gcc_banners_and_macros(
        gcc_path,
        valid_v,
        win64_macros,
        NativeTarget::X86_64PcWindowsGnu
    )
    .is_ok());

    // Linux macros fail closed when targeting Windows, and Windows macros fail closed when targeting Linux.
    let cross_err_1 = super::verify_gcc_banners_and_macros(
        gcc_path,
        valid_v,
        linux_macros,
        NativeTarget::X86_64PcWindowsGnu,
    )
    .unwrap_err();
    assert!(cross_err_1.contains("__MINGW64__"), "{cross_err_1}");
    assert!(!cross_err_1.as_bytes().contains(&0x60));

    let cross_err_2 = super::verify_gcc_banners_and_macros(
        gcc_path,
        valid_v,
        win64_macros,
        NativeTarget::X86_64UnknownLinuxGnu,
    )
    .unwrap_err();
    assert!(cross_err_2.contains("__linux__"), "{cross_err_2}");
    assert!(!cross_err_2.as_bytes().contains(&0x60));

    // 32-bit MinGW defining __MINGW64_VERSION_MAJOR without __x86_64__ or __MINGW64__ must fail closed.
    let win32_err = super::verify_gcc_banners_and_macros(
        gcc_path,
        valid_v,
        win32_macros,
        NativeTarget::X86_64PcWindowsGnu,
    )
    .unwrap_err();
    assert!(win32_err.contains("__x86_64__"), "{win32_err}");

    // Prefix-only __MINGW64_VERSION_MAJOR with __x86_64__ still fails closed without exact __MINGW64__.
    let prefix_only =
        "#define __GNUC__ 16\n#define __x86_64__ 1\n#define __MINGW64_VERSION_MAJOR 14\n";
    assert!(super::verify_gcc_banners_and_macros(
        gcc_path,
        valid_v,
        prefix_only,
        NativeTarget::X86_64PcWindowsGnu,
    )
    .unwrap_err()
    .contains("__MINGW64__"));
}

// Resolve an authentic pinned LLVM 18 utility binary (such as opt or llvm-nm)
// across apt llvm-18 locations on ubuntu-latest, BOWFIN_LLC sibling directories,
// the active rustc 1.80.0 llvm-tools sysroot directory, and PATH, verifying that
// --version reports LLVM version 18. and is not a Clang driver wrapper.
fn resolve_pinned_llvm18_tool(stem: &str, versioned_name: &str) -> std::path::PathBuf {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    let exe_ext = std::env::consts::EXE_SUFFIX;
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(llc_env) = std::env::var_os("BOWFIN_LLC").filter(|v| !v.is_empty()) {
        if let Some(parent) = Path::new(&llc_env).parent() {
            if !exe_ext.is_empty() {
                candidates.push(parent.join(format!("{versioned_name}{exe_ext}")));
                candidates.push(parent.join(format!("{stem}{exe_ext}")));
            }
            candidates.push(parent.join(versioned_name));
            candidates.push(parent.join(stem));
        }
    }
    if !exe_ext.is_empty() {
        candidates.push(PathBuf::from(format!("{versioned_name}{exe_ext}")));
    }
    candidates.push(PathBuf::from(versioned_name));
    candidates.push(PathBuf::from(format!("/usr/bin/{versioned_name}")));
    candidates.push(PathBuf::from(format!("/usr/lib/llvm-18/bin/{stem}")));

    if let (Ok(sysroot_out), Ok(vv_out)) = (
        Command::new("rustc").args(["--print", "sysroot"]).output(),
        Command::new("rustc").arg("-vV").output(),
    ) {
        if sysroot_out.status.success() && vv_out.status.success() {
            let sysroot = String::from_utf8_lossy(&sysroot_out.stdout)
                .trim()
                .to_owned();
            let vv = String::from_utf8_lossy(&vv_out.stdout);
            if let Some(host) = vv.lines().find_map(|l| l.strip_prefix("host: ")) {
                let bin_dir = Path::new(&sysroot)
                    .join("lib")
                    .join("rustlib")
                    .join(host.trim())
                    .join("bin");
                if !exe_ext.is_empty() {
                    candidates.push(bin_dir.join(format!("{stem}{exe_ext}")));
                }
                candidates.push(bin_dir.join(stem));
            }
        }
    }
    if !exe_ext.is_empty() {
        candidates.push(PathBuf::from(format!("{stem}{exe_ext}")));
    }
    candidates.push(PathBuf::from(stem));

    for cand in candidates {
        let Ok(out) = Command::new(&cand).arg("--version").output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let banner = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if !banner.to_ascii_lowercase().contains("clang version")
            && banner.contains("LLVM version 18.")
        {
            return cand;
        }
    }
    panic!(
        "pinned LLVM 18 utility {versioned_name} ({stem}) not found; install llvm-18 or rustup component llvm-tools-preview"
    );
}

// Verify Phase 1 of Issue #255 against authentic LLVM 18 tools on Linux:
// (a) opt-18 -mtriple=x86_64-pc-windows-gnu -S -passes=no-op-module synthesizes
//     the exact locked NativeTarget::X86_64PcWindowsGnu datalayout string; and
// (b) emitted Win64 LLVM IR for examples/sentinel.bow compiles cleanly via
//     llc-18 -O0 -filetype=obj -relocation-model=pic -mtriple=x86_64-pc-windows-gnu
//     into an AMD64 COFF object whose undefined symbols reported by llvm-nm-18
//     consist exclusively of expected bowfin_rt_v2_* runtime hooks plus ___chkstk_ms.
#[test]
#[ignore = "requires pinned LLVM 18 opt, llc, and llvm-nm; run with --ignored"]
fn win64_llvm18_synthesized_datalayout_and_sentinel_coff_object_symbols_match_phase1_contract() {
    use std::collections::BTreeSet;
    use std::process::Command;

    use crate::execution::prepare_execution_with_profile;
    use crate::trusted::{Grants, Scenario, Selection};

    use super::super::abi::NativeTarget;
    use super::super::prepare_named_native_module_v2_for_target;
    use super::resolve_pinned_llc;

    let opt_bin = resolve_pinned_llvm18_tool("opt", "opt-18");
    let llc_bin =
        resolve_pinned_llc(None).unwrap_or_else(|_| resolve_pinned_llvm18_tool("llc", "llc-18"));
    let nm_bin = resolve_pinned_llvm18_tool("llvm-nm", "llvm-nm-18");
    let scratch = ScratchWorkspace::new("win64-llvm18-coff").expect("scratch");

    // Part (a): Confirm LLVM 18 synthesizes the exact locked Win64 datalayout.
    let probe_in = scratch.dir.join("datalayout_probe.ll");
    fs::write(
        &probe_in,
        "define void @bowfin_dl_probe() {\n  ret void\n}\n",
    )
    .expect("write datalayout probe");
    let opt_out = Command::new(&opt_bin)
        .args([
            "-mtriple=x86_64-pc-windows-gnu",
            "-S",
            "-passes=no-op-module",
        ])
        .arg(&probe_in)
        .output()
        .expect("run opt-18 Win64 datalayout probe");
    assert!(
        opt_out.status.success(),
        "opt-18 failed on Win64 datalayout probe:\n{}",
        String::from_utf8_lossy(&opt_out.stderr)
    );
    let opt_ir = String::from_utf8_lossy(&opt_out.stdout);
    let synthesized_dl = opt_ir
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("target datalayout = \"")
                .and_then(|rest| rest.strip_suffix('"'))
        })
        .unwrap_or_else(|| panic!("opt-18 output missing target datalayout:\n{opt_ir}"));
    assert_eq!(
        synthesized_dl,
        NativeTarget::X86_64PcWindowsGnu.llvm_datalayout(),
        "LLVM 18 synthesized Win64 datalayout drifted from NativeTarget::X86_64PcWindowsGnu"
    );

    // Part (b): Emit Win64 LLVM IR for examples/sentinel.bow (monitor), compile
    // to a 64-bit PE-COFF object with llc-18, and audit all undefined and
    // defined global symbols with llvm-nm-18.
    let sentinel_src = include_str!("../../../../examples/sentinel.bow");
    let sentinel_limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };
    let selection = Selection::sensor_demo(Scenario::Warning, Grants::ALL, &["monitor"])
        .expect("selection")
        .with_sensor_limit(1)
        .expect("sensor limit");
    let sentinel_exec = prepare_execution_with_profile(sentinel_src, sentinel_limits, &selection)
        .expect("prepare examples/sentinel.bow");
    let prepared = prepare_named_native_module_v2_for_target(
        &sentinel_exec,
        "monitor",
        NativeTarget::X86_64PcWindowsGnu,
    )
    .expect("prepare sentinel.bow for x86_64-pc-windows-gnu");

    let win_ir = prepared
        .emit_llvm_ir()
        .expect("emit sentinel Win64 LLVM IR");
    assert!(!win_ir.as_bytes().contains(&0x60));
    assert!(!win_ir.contains(".note.GNU-stack"));
    assert!(!win_ir.contains(".previous"));

    let sentinel_ll = scratch.dir.join("sentinel_win64.ll");
    let sentinel_obj = scratch.dir.join("sentinel_win64.obj");
    fs::write(&sentinel_ll, win_ir.as_bytes()).expect("write sentinel_win64.ll");

    let llc_out = Command::new(&llc_bin)
        .args([
            "-O0",
            "-filetype=obj",
            "-relocation-model=pic",
            "-mtriple=x86_64-pc-windows-gnu",
        ])
        .arg(&sentinel_ll)
        .arg("-o")
        .arg(&sentinel_obj)
        .output()
        .expect("run llc-18 on sentinel_win64.ll");
    assert!(
        llc_out.status.success(),
        "llc-18 Win64 COFF compilation failed on sentinel.bow:\n{}",
        String::from_utf8_lossy(&llc_out.stderr)
    );

    // Verify COFF IMAGE_FILE_MACHINE_AMD64 (0x8664 little-endian) header magic
    // and audit COFF symbol and string tables directly via pure-Rust pe_audit.
    let obj_bytes = fs::read(&sentinel_obj).expect("read sentinel_win64.obj");
    assert!(
        obj_bytes.len() >= 20 && obj_bytes[0] == 0x64 && obj_bytes[1] == 0x86,
        "expected IMAGE_FILE_MACHINE_AMD64 (0x8664) COFF header, got {:?}",
        &obj_bytes[..obj_bytes.len().min(4)]
    );
    let audited_undef =
        super::super::pe_audit::audit_coff_object_bytes(&obj_bytes, "sentinel_win64.obj")
            .expect("pure-Rust COFF object symbol audit must pass on sentinel_win64.obj");
    assert!(!audited_undef.is_empty());

    let nm_undef = Command::new(&nm_bin)
        .arg("-u")
        .arg(&sentinel_obj)
        .output()
        .expect("run llvm-nm-18 -u on sentinel_win64.obj");
    assert!(
        nm_undef.status.success(),
        "llvm-nm-18 -u failed:\n{}",
        String::from_utf8_lossy(&nm_undef.stderr)
    );
    let undef_text = String::from_utf8_lossy(&nm_undef.stdout);
    let mut undef_syms = BTreeSet::new();
    for line in undef_text.lines() {
        if let Some(sym) = line.split_whitespace().last() {
            if !sym.is_empty() && sym != "U" {
                undef_syms.insert(sym.to_owned());
            }
        }
    }
    assert!(
        !undef_syms.is_empty(),
        "expected undefined runtime symbols in sentinel_win64.obj, got empty output:\n{undef_text}"
    );
    for sym in &undef_syms {
        let allowed = sym == "___chkstk_ms" || sym.starts_with("bowfin_rt_v2_");
        assert!(
            allowed,
            "unexpected external COFF symbol {sym} in sentinel_win64.obj (full set: {undef_syms:?})"
        );
    }
    assert!(
        undef_syms.contains("___chkstk_ms"),
        "expected Win64 stack probe ___chkstk_ms on sentinel.bow monitor frame: {undef_syms:?}"
    );
    assert!(
        undef_syms.iter().any(|s| s.starts_with("bowfin_rt_v2_")),
        "expected bowfin_rt_v2_* runtime imports in sentinel_win64.obj: {undef_syms:?}"
    );

    let nm_def = Command::new(&nm_bin)
        .args(["--defined-only", "-g"])
        .arg(&sentinel_obj)
        .output()
        .expect("run llvm-nm-18 --defined-only -g on sentinel_win64.obj");
    assert!(nm_def.status.success());
    let def_text = String::from_utf8_lossy(&nm_def.stdout);
    assert!(
        def_text.contains("bowfin_v2_module_meta") && def_text.contains("bowfin_fn_0"),
        "expected unprefixed x64 PE-COFF module metadata and function symbols:\n{def_text}"
    );
    // Confirm LLVM 18 emits the COFF .drectve data-export directive for
    // dllexport @bowfin_v2_module_meta in lockstep with BOWFIN_RT_V2_SESSION_EXPORT.
    assert!(
        String::from_utf8_lossy(&obj_bytes).contains("-export:bowfin_v2_module_meta,data"),
        "expected COFF .drectve -export:bowfin_v2_module_meta,data in sentinel_win64.obj"
    );
}

// Compile and execute a standalone ISO C17 verification harness under
// -DBOWFIN_FORCE_PORTABLE_I128 alongside a 6-root Bowfin 128-bit range-math
// and trap fixture linked with bowfin_rt_v2.c under -DBOWFIN_FORCE_PORTABLE_I128,
// verifying edge-case two-limb arithmetic (i64::MIN, i64::MAX, i128::MIN,
// i128::MAX, unsigned low-limb carry and borrow), limb decimal formatting
// (zero __udivmodti4 libcalls), and byte-for-byte range-trap parity with
// the Bowfin reference interpreter.
fn run_portable_i128_c17_verification_suite(gcc_bin: &std::path::Path) {
    use std::process::Command;

    use crate::execution::{
        execute, prepare_execution, write_output, AdmissionLimits, ExecutionLimits,
    };

    use super::super::abi::{NativeTarget, ObjectFormat, TargetEnvironment};
    use super::super::{prepare_named_native_module_v2_for_target, BOWFIN_RT_V2_C, BOWFIN_RT_V2_H};

    let host_target = NativeTarget::host().unwrap_or(NativeTarget::X86_64UnknownLinuxGnu);
    let exe_suffix = host_target.executable_suffix();
    let scratch = ScratchWorkspace::new("portable-i128-c17").expect("scratch");

    let rt_h = scratch.dir.join("bowfin_rt_v2.h");
    let rt_c = scratch.dir.join("bowfin_rt_v2.c");
    fs::write(&rt_h, BOWFIN_RT_V2_H).expect("write bowfin_rt_v2.h");
    fs::write(&rt_c, BOWFIN_RT_V2_C).expect("write bowfin_rt_v2.c");

    // Part 1: Standalone C17 harness directly testing bowfin_i128 struct
    // fallback and bowfin_format_i128 under -DBOWFIN_FORCE_PORTABLE_I128.
    let harness_src = r#"
#define BOWFIN_FORCE_PORTABLE_I128 1
#define BOWFIN_RT_V2_NO_MAIN 1
#include "bowfin_rt_v2.c"
#include <string.h>

static int check_fmt(uint64_t lo, int64_t hi, const char *expected) {
char buf[48];
bowfin_format_i128(lo, hi, buf);
if (strcmp(buf, expected) != 0) {
    fprintf(stderr, "format mismatch: got '%s', expected '%s'\n", buf, expected);
    return 0;
}
return 1;
}

static bowfin_i128 make_limbs(uint64_t lo, int64_t hi) {
bowfin_i128 v;
v.lo = lo;
v.hi = hi;
return v;
}

int main(void) {
const int64_t i64_min = (-INT64_C(9223372036854775807) - INT64_C(1));
const int64_t i64_max = INT64_C(9223372036854775807);

/* Ensure the portable two-limb struct branch is active, not native __int128. */
bowfin_i128 zero = bowfin_i128_from_i64(INT64_C(0));
if (zero.lo != UINT64_C(0) || zero.hi != INT64_C(0)) return 10;

bowfin_i128 pos1 = bowfin_i128_from_i64(INT64_C(1));
if (pos1.lo != UINT64_C(1) || pos1.hi != INT64_C(0)) return 11;

bowfin_i128 neg1 = bowfin_i128_from_i64(INT64_C(-1));
if (neg1.lo != UINT64_MAX || neg1.hi != INT64_C(-1)) return 12;

bowfin_i128 vmin64 = bowfin_i128_from_i64(i64_min);
if (vmin64.lo != UINT64_C(0x8000000000000000) || vmin64.hi != INT64_C(-1)) return 13;

bowfin_i128 vmax64 = bowfin_i128_from_i64(i64_max);
if (vmax64.lo != UINT64_C(0x7FFFFFFFFFFFFFFF) || vmax64.hi != INT64_C(0)) return 14;

/* Unsigned low-limb carry and borrow across 0xFFFFFFFFFFFFFFFF <-> 2^64. */
bowfin_i128 u64_max_pos = make_limbs(UINT64_MAX, INT64_C(0));
bowfin_i128 two_pow_64 = bowfin_i128_add(u64_max_pos, pos1);
if (two_pow_64.lo != UINT64_C(0) || two_pow_64.hi != INT64_C(1)) return 20;

bowfin_i128 borrow_back = bowfin_i128_sub(two_pow_64, pos1);
if (borrow_back.lo != UINT64_MAX || borrow_back.hi != INT64_C(0)) return 21;

/* Signed zero-crossing borrow and carry: 0 - 1 == -1 and -1 + 1 == 0. */
bowfin_i128 z_sub_1 = bowfin_i128_sub(zero, pos1);
if (z_sub_1.lo != UINT64_MAX || z_sub_1.hi != INT64_C(-1)) return 22;
bowfin_i128 n1_add_1 = bowfin_i128_add(neg1, pos1);
if (n1_add_1.lo != UINT64_C(0) || n1_add_1.hi != INT64_C(0)) return 23;

/* 64-bit overflow boundaries into 128-bit range witnesses. */
bowfin_i128 max_plus_max = bowfin_i128_add(vmax64, vmax64);
if (max_plus_max.lo != UINT64_C(0xFFFFFFFFFFFFFFFE) || max_plus_max.hi != INT64_C(0)) return 30;

bowfin_i128 min_plus_min = bowfin_i128_add(vmin64, vmin64);
if (min_plus_min.lo != UINT64_C(0) || min_plus_min.hi != INT64_C(-1)) return 31;

bowfin_i128 min_minus_1 = bowfin_i128_sub(vmin64, pos1);
if (min_minus_1.lo != UINT64_C(0x7FFFFFFFFFFFFFFF) || min_minus_1.hi != INT64_C(-1)) return 32;

bowfin_i128 max_minus_min = bowfin_i128_sub(vmax64, vmin64);
if (max_minus_min.lo != UINT64_MAX || max_minus_min.hi != INT64_C(0)) return 33;

bowfin_i128 min_minus_max = bowfin_i128_sub(vmin64, vmax64);
if (min_minus_max.lo != UINT64_C(1) || min_minus_max.hi != INT64_C(-1)) return 34;

bowfin_i128 i128_min = make_limbs(UINT64_C(0), i64_min);
bowfin_i128 i128_max = make_limbs(UINT64_MAX, i64_max);

/* Strict total order check across negative, zero, and multi-limb positive values. */
bowfin_i128 ordered[14];
size_t i, j;
ordered[0] = i128_min;
ordered[1] = make_limbs(UINT64_MAX, INT64_C(-2));
ordered[2] = min_plus_min;
ordered[3] = min_minus_max;
ordered[4] = min_minus_1;
ordered[5] = vmin64;
ordered[6] = neg1;
ordered[7] = zero;
ordered[8] = pos1;
ordered[9] = vmax64;
ordered[10] = max_plus_max;
ordered[11] = max_minus_min;
ordered[12] = two_pow_64;
ordered[13] = i128_max;
for (i = 0u; i < 14u; ++i) {
    for (j = 0u; j < 14u; ++j) {
        int c = bowfin_i128_cmp(ordered[i], ordered[j]);
        if (i < j && c >= 0) return 40;
        if (i == j && c != 0) return 41;
        if (i > j && c <= 0) return 42;
    }
}

/* Decimal formatting across zero, positive, negative, 64-bit, and 128-bit extremes. */
if (!check_fmt(zero.lo, zero.hi, "0")) return 50;
if (!check_fmt(pos1.lo, pos1.hi, "1")) return 51;
if (!check_fmt(neg1.lo, neg1.hi, "-1")) return 52;
if (!check_fmt(vmin64.lo, vmin64.hi, "-9223372036854775808")) return 53;
if (!check_fmt(vmax64.lo, vmax64.hi, "9223372036854775807")) return 54;
if (!check_fmt(min_minus_1.lo, min_minus_1.hi, "-9223372036854775809")) return 55;
if (!check_fmt(max_plus_max.lo, max_plus_max.hi, "18446744073709551614")) return 56;
if (!check_fmt(max_minus_min.lo, max_minus_min.hi, "18446744073709551615")) return 57;
if (!check_fmt(two_pow_64.lo, two_pow_64.hi, "18446744073709551616")) return 58;
if (!check_fmt(min_minus_max.lo, min_minus_max.hi, "-18446744073709551615")) return 59;
if (!check_fmt(min_plus_min.lo, min_plus_min.hi, "-18446744073709551616")) return 60;
if (!check_fmt(i128_max.lo, i128_max.hi, "170141183460469231731687303715884105727")) return 61;
if (!check_fmt(i128_min.lo, i128_min.hi, "-170141183460469231731687303715884105728")) return 62;
return 0;
}
"#;
    let harness_c = scratch.dir.join("portable_i128_harness.c");
    let harness_obj = scratch.dir.join("portable_i128_harness.o");
    let harness_exe = scratch
        .dir
        .join(format!("portable_i128_harness{exe_suffix}"));
    fs::write(&harness_c, harness_src).expect("write portable_i128_harness.c");

    let mut compile_obj_cmd = Command::new(gcc_bin);
    compile_obj_cmd.args(["-std=c17", "-O0", "-m64"]);
    if (host_target.object_format(), host_target.environment())
        == (ObjectFormat::Elf, TargetEnvironment::HostedOs)
    {
        compile_obj_cmd.arg("-fPIC");
    }
    let obj_out = compile_obj_cmd
        .args(["-fno-strict-aliasing", "-DBOWFIN_FORCE_PORTABLE_I128", "-I"])
        .arg(&scratch.dir)
        .args(["-Wall", "-Wextra", "-Werror", "-c"])
        .arg(&harness_c)
        .arg("-o")
        .arg(&harness_obj)
        .output()
        .expect("compile portable_i128_harness.o");
    assert!(
        obj_out.status.success(),
        "portable_i128_harness.c failed strict C17 compile:\n{}",
        String::from_utf8_lossy(&obj_out.stderr)
    );
    // Confirm zero __udivmodti4 / __divti3 / __modti3 128-bit division helpers in object bytes.
    let obj_bytes = fs::read(&harness_obj).expect("read portable_i128_harness.o");
    let obj_ascii = String::from_utf8_lossy(&obj_bytes);
    assert!(
        !obj_ascii.contains("__udivmodti4")
            && !obj_ascii.contains("__divti3")
            && !obj_ascii.contains("__modti3"),
        "portable_i128_harness.o emitted forbidden 128-bit division helper symbol"
    );

    let link_flags: &[&str] = match (host_target.object_format(), host_target.environment()) {
        (ObjectFormat::Elf, TargetEnvironment::HostedOs) => {
            &["-m64", "-Wl,-z,relro,-z,now,-z,noexecstack"]
        }
        (ObjectFormat::PeCoff, TargetEnvironment::HostedOs) => &[
            "-m64",
            "-static",
            "-Wl,--nxcompat,--dynamicbase,--high-entropy-va",
        ],
        _ => panic!("host target must be HostedOs"),
    };
    let link_out = Command::new(gcc_bin)
        .args(link_flags)
        .arg(&harness_obj)
        .arg("-o")
        .arg(&harness_exe)
        .output()
        .expect("link portable_i128_harness");
    assert!(
        link_out.status.success(),
        "portable_i128_harness link failed:\n{}",
        String::from_utf8_lossy(&link_out.stderr)
    );
    let run_out = Command::new(&harness_exe)
        .output()
        .expect("run portable_i128_harness");
    assert!(
        run_out.status.success(),
        "portable_i128_harness failed with status {:?}:\n{}",
        run_out.status.code(),
        String::from_utf8_lossy(&run_out.stderr)
    );

    // Part 2: End-to-end emitted Restricted C17 + bowfin_rt_v2.c compiled with
    // -DBOWFIN_FORCE_PORTABLE_I128 across in-range extremes and 128-bit range traps,
    // proving exact parity with the Bowfin reference interpreter.
    let bow_src = "// Portable two-limb C17 range-math and 128-bit trap parity fixture.\n\
        type Full64 = range -9223372036854775808..9223372036854775807;\n\
        type Narrow = range -100..100;\n\
        fn mk_narrow(v: Narrow) -> Narrow { return v; }\n\
        fn mk_full(v: Full64) -> Full64 { return v; }\n\
        fn max_i64() -> Full64 { return mk_full(9223372036854775807); }\n\
        fn min_i64() -> Full64 { return mk_full(-9223372036854775807) - 1; }\n\
        fn ok_extremes() -> Narrow {\n\
            let hi = max_i64();\n\
            let lo = min_i64();\n\
            let sum = hi + lo;\n\
            if sum == -1 {\n\
                let n = mk_narrow(42);\n\
                return n - 2;\n\
            }\n\
            return mk_narrow(0);\n\
        }\n\
        fn trap_const_high() -> Narrow {\n\
            let n = mk_narrow(90);\n\
            return n + 11;\n\
        }\n\
        fn trap_add_max_max() -> Full64 {\n\
            return max_i64() + max_i64();\n\
        }\n\
        fn trap_add_min_min() -> Full64 {\n\
            return min_i64() + min_i64();\n\
        }\n\
        fn trap_sub_min_max() -> Full64 {\n\
            return min_i64() - max_i64();\n\
        }\n\
        fn trap_sub_max_min() -> Full64 {\n\
            return max_i64() - min_i64();\n\
        }\n";
    let bow_exec = prepare_execution(bow_src, AdmissionLimits::default())
        .expect("prepare portable i128 Bowfin fixture");

    let rt_portable_obj = scratch.dir.join("rt_portable.o");
    let mut rt_cmd = Command::new(gcc_bin);
    rt_cmd.args(["-std=c17", "-O0", "-m64"]);
    if (host_target.object_format(), host_target.environment())
        == (ObjectFormat::Elf, TargetEnvironment::HostedOs)
    {
        rt_cmd.arg("-fPIC");
    }
    let rt_out = rt_cmd
        .args(["-fno-strict-aliasing", "-DBOWFIN_FORCE_PORTABLE_I128", "-I"])
        .arg(&scratch.dir)
        .args(["-Wall", "-Wextra", "-Werror", "-c"])
        .arg(&rt_c)
        .arg("-o")
        .arg(&rt_portable_obj)
        .output()
        .expect("compile rt_portable.o");
    assert!(
        rt_out.status.success(),
        "bowfin_rt_v2.c failed -DBOWFIN_FORCE_PORTABLE_I128 compile:\n{}",
        String::from_utf8_lossy(&rt_out.stderr)
    );

    for (root, expect_ok, expected_substr) in [
        ("ok_extremes", true, "Narrow(40)"),
        ("trap_const_high", false, "computed 101"),
        ("trap_add_max_max", false, "computed 18446744073709551614"),
        ("trap_add_min_min", false, "computed -18446744073709551616"),
        ("trap_sub_min_max", false, "computed -18446744073709551615"),
        ("trap_sub_max_min", false, "computed 18446744073709551615"),
    ] {
        let entry_id = bow_exec.entry(root).expect("entry");
        let interp_res = execute(&bow_exec, entry_id, ExecutionLimits::default());
        let mut interp_buf: Vec<u8> = Vec::new();
        match &interp_res {
            Ok(val) => {
                assert!(expect_ok, "{root} expected trap");
                let rendered = bow_exec
                    .render_result(val, ExecutionLimits::default().rendered_output)
                    .expect("render ok");
                write_output(&mut interp_buf, &rendered).expect("write ok");
            }
            Err(err) => {
                assert!(!expect_ok, "{root} expected ok, got {err}");
                let rendered = bow_exec
                    .render_error(err, ExecutionLimits::default().rendered_output)
                    .expect("render err");
                write_output(&mut interp_buf, &rendered).expect("write err");
            }
        }
        let interp_text = String::from_utf8(interp_buf).expect("utf8 interp");
        assert!(
            interp_text.contains(expected_substr),
            "{root}: interpreter output '{interp_text}' missing '{expected_substr}'"
        );

        let prepared = prepare_named_native_module_v2_for_target(&bow_exec, root, host_target)
            .expect("prepare root");
        let c17 = prepared.emit_c17().expect("emit c17");
        let mod_c = scratch.dir.join(format!("{root}.c"));
        let mod_o = scratch.dir.join(format!("{root}.o"));
        let mod_exe = scratch.dir.join(format!("{root}{exe_suffix}"));
        fs::write(&mod_c, c17.as_bytes()).expect("write mod .c");

        let mut mod_cmd = Command::new(gcc_bin);
        mod_cmd.args(["-std=c17", "-O0", "-m64"]);
        if (host_target.object_format(), host_target.environment())
            == (ObjectFormat::Elf, TargetEnvironment::HostedOs)
        {
            mod_cmd.arg("-fPIC");
        }
        let mod_out = mod_cmd
            .args(["-fno-strict-aliasing", "-DBOWFIN_FORCE_PORTABLE_I128", "-I"])
            .arg(&scratch.dir)
            .args(["-Wall", "-Wextra", "-Werror", "-c"])
            .arg(&mod_c)
            .arg("-o")
            .arg(&mod_o)
            .output()
            .expect("compile portable mod .o");
        assert!(
            mod_out.status.success(),
            "{root}.c failed -DBOWFIN_FORCE_PORTABLE_I128 compile:\n{}",
            String::from_utf8_lossy(&mod_out.stderr)
        );

        let link_mod = Command::new(gcc_bin)
            .args(link_flags)
            .arg(&mod_o)
            .arg(&rt_portable_obj)
            .arg("-o")
            .arg(&mod_exe)
            .output()
            .expect("link portable mod exe");
        assert!(
            link_mod.status.success(),
            "{root} link failed:\n{}",
            String::from_utf8_lossy(&link_mod.stderr)
        );

        let exec_out = Command::new(&mod_exe)
            .output()
            .expect("run portable mod exe");
        if expect_ok {
            assert_eq!(exec_out.status.code(), Some(0));
            assert!(exec_out.stderr.is_empty());
            let stdout_norm = String::from_utf8_lossy(&exec_out.stdout).replace("\r\n", "\n");
            assert_eq!(stdout_norm, interp_text);
        } else {
            assert_eq!(exec_out.status.code(), Some(1));
            assert!(exec_out.stdout.is_empty());
            let stderr_norm = String::from_utf8_lossy(&exec_out.stderr).replace("\r\n", "\n");
            assert_eq!(stderr_norm, interp_text);
        }
    }
}

// Verify Target #3 Phase 1 driver, toolchain-discovery, and session boundaries
// for NativeTarget::Thumbv7emNoneEabihf: offline EmitLlvmIr and EmitC17 succeed
// without host tools; Executable, SharedObject, gcc target probing, and
// in-process session loading fail closed with zero backticks; and when host
// llc-18 / gcc are present, Cortex-M4F ELF object compilation and the portable
// two-limb -DBOWFIN_FORCE_PORTABLE_I128 C17 fallback execute and pass.
#[test]
fn cortex_m4f_driver_offline_emission_succeeds_and_freestanding_linking_and_sessions_fail_closed() {
    use super::super::abi::NativeTarget;
    use super::super::prepare_named_native_module_v2_for_target;
    use super::super::session::{validate_session_target, NativeSessionError};
    use super::{
        admit_native_build_for_target, compile_native_executable_with_host,
        compile_prepared_shared_object_with_host, resolve_authentic_gcc,
        resolve_authentic_gcc_for_target, resolve_pinned_llc, verify_gcc_banners_and_macros,
    };

    let source = "// Cortex-M4F driver and pointer-alignment smoke fixture.\n\
        type Percent = range 0..100;\n\
        fn mk_pct(p: Percent) -> Percent { return p; }\n\
        fn bump(a: &Percent, b: &mut Percent) -> Percent {\n\
            *b = *a + 5;\n\
            return *b;\n\
        }\n\
        fn demo() -> Percent {\n\
            let a = mk_pct(40);\n\
            let mut b = mk_pct(0);\n\
            return bump(&a, &mut b);\n\
        }\n";
    let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
    let scratch = ScratchWorkspace::new("cm4f-phase1").expect("scratch");

    let missing_llc = scratch.dir.join("missing-llc-18");
    let missing_gcc = scratch.dir.join("missing-arm-none-eabi-gcc");
    let arm_ll_path = scratch.dir.join("ordinary_cm4f.ll");
    let arm_c_path = scratch.dir.join("ordinary_cm4f.c");

    let s_ll = admit_native_build_for_target(&exec, "demo", NativeTarget::Thumbv7emNoneEabihf)
        .expect("admit cm4f llvm");
    assert_eq!(s_ll.target(), NativeTarget::Thumbv7emNoneEabihf);
    assert_eq!(s_ll.root_function_name(), "demo");
    s_ll.finish(&NativeBuildRequest {
        mode: NativeOutputMode::EmitLlvmIr,
        output_path: arm_ll_path.clone(),
        llc_override: Some(missing_llc.clone()),
        gcc_override: Some(missing_gcc.clone()),
    })
    .expect("offline Cortex-M4F LLVM IR emission must not probe host tools");

    let ll_bytes = fs::read(&arm_ll_path).expect("read cm4f .ll");
    assert!(!ll_bytes.contains(&0x60));
    let ll_text = String::from_utf8(ll_bytes).expect("utf8 .ll");
    assert!(ll_text.contains("target triple = \"thumbv7em-none-eabihf\""));
    assert!(ll_text
        .contains("target datalayout = \"e-m:e-p:32:32-Fi8-i64:64-v128:64:128-a:0:32-n32-S64\""));
    assert!(!ll_text.contains(".note.GNU-stack"));
    assert!(!ll_text.contains(".previous"));
    assert!(ll_text.contains("alloca ptr, align 4"));
    assert!(!ll_text.contains("alloca ptr, align 8"));

    let s_c = admit_native_build_for_target(&exec, "demo", NativeTarget::Thumbv7emNoneEabihf)
        .expect("admit cm4f c17");
    s_c.finish(&NativeBuildRequest {
        mode: NativeOutputMode::EmitC17,
        output_path: arm_c_path.clone(),
        llc_override: Some(missing_llc.clone()),
        gcc_override: Some(missing_gcc.clone()),
    })
    .expect("offline Cortex-M4F C17 emission must not probe host tools");

    let c_bytes = fs::read(&arm_c_path).expect("read cm4f .c");
    assert!(!c_bytes.contains(&0x60));
    let c_text = String::from_utf8(c_bytes).expect("utf8 .c");
    assert!(c_text.contains("Target Triple  : thumbv7em-none-eabihf"));
    assert!(!c_text.contains("__int128"));

    // Freestanding Executable cross-linking fails closed cleanly when explicit
    // missing toolchain overrides are provided (creating zero output files),
    // while SharedObject linking and dynamic session loading always fail
    // closed on bare-metal targets with zero-backtick diagnostics.
    let prepared =
        prepare_named_native_module_v2_for_target(&exec, "demo", NativeTarget::Thumbv7emNoneEabihf)
            .expect("prepare cm4f");
    for backend in [NativeBackend::Llvm, NativeBackend::C] {
        let never_elf = scratch.dir.join("never_linked.elf");
        let req_exe = NativeBuildRequest {
            mode: NativeOutputMode::Executable(backend),
            output_path: never_elf.clone(),
            llc_override: Some(missing_llc.clone()),
            gcc_override: Some(missing_gcc.clone()),
        };
        let exe_err = compile_native_executable_with_host(
            &prepared,
            backend,
            &req_exe,
            NativeTarget::host(),
        )
        .expect_err(
            "freestanding executable linking with missing toolchain override must fail closed",
        );
        assert!(!never_elf.exists());
        assert!(exe_err.to_string().contains("missing-arm-none-eabi-gcc"));
        assert!(!exe_err.to_string().as_bytes().contains(&0x60));

        let never_so = scratch.dir.join("never_linked_so");
        let so_err = compile_prepared_shared_object_with_host(
            &prepared,
            backend,
            &never_so,
            None,
            None,
            Some(NativeTarget::Thumbv7emNoneEabihf),
        )
        .expect_err("freestanding shared-object linking must fail closed");
        assert!(!never_so.exists());
        assert!(so_err.to_string().contains("thumbv7em-none-eabihf"));
        assert!(!so_err.to_string().as_bytes().contains(&0x60));
    }

    let missing_gcc_probe_err =
        resolve_authentic_gcc_for_target(Some(&missing_gcc), NativeTarget::Thumbv7emNoneEabihf)
            .expect_err("missing explicit arm-none-eabi-gcc override must fail closed");
    assert!(missing_gcc_probe_err.contains("missing-arm-none-eabi-gcc"));
    assert!(!missing_gcc_probe_err.as_bytes().contains(&0x60));

    // Authentic Cortex-M4F hard-float arm-none-eabi-gcc macros pass, whereas
    // soft-float, Cortex-M0, Clang, or hosted Linux/Windows macros fail closed.
    assert!(verify_gcc_banners_and_macros(
        std::path::Path::new("arm-none-eabi-gcc"),
        "gcc version 13.2.1 20231009\n",
        "#define __GNUC__ 13\n#define __ARM_ARCH_7EM__ 1\n#define __thumb2__ 1\n#define __ARM_PCS_VFP 1\n",
        NativeTarget::Thumbv7emNoneEabihf,
    )
    .is_ok());

    let soft_float_macro_err = verify_gcc_banners_and_macros(
        std::path::Path::new("arm-none-eabi-gcc"),
        "gcc version 13.2.1\n",
        "#define __GNUC__ 13\n#define __ARM_ARCH_7EM__ 1\n#define __thumb2__ 1\n",
        NativeTarget::Thumbv7emNoneEabihf,
    )
    .expect_err("soft-float ARM macros without __ARM_PCS_VFP must fail closed");
    assert!(soft_float_macro_err.contains("__ARM_PCS_VFP"));
    assert!(!soft_float_macro_err.as_bytes().contains(&0x60));

    let hosted_arm_err = verify_gcc_banners_and_macros(
        std::path::Path::new("arm-linux-gnueabihf-gcc"),
        "gcc version 13.2.1\n",
        "#define __GNUC__ 13\n#define __linux__ 1\n#define __ARM_ARCH_7EM__ 1\n#define __thumb2__ 1\n#define __ARM_PCS_VFP 1\n",
        NativeTarget::Thumbv7emNoneEabihf,
    )
    .expect_err("hosted Linux ARM toolchain must fail closed on freestanding target");
    assert!(hosted_arm_err.contains("hosted OS"));
    assert!(!hosted_arm_err.as_bytes().contains(&0x60));

    assert!(super::verify_llc_version_banner_for_target(
        std::path::Path::new("llc-18"),
        "LLVM version 18.1.7\n  Registered Targets:\n    thumb - Thumb\n",
        true,
        NativeTarget::Thumbv7emNoneEabihf,
    )
    .is_ok());
    let no_thumb_llc_err = super::verify_llc_version_banner_for_target(
        std::path::Path::new("llc-18"),
        "LLVM version 18.1.7\n  Registered Targets:\n    x86-64 - 64-bit X86\n",
        true,
        NativeTarget::Thumbv7emNoneEabihf,
    )
    .expect_err("llc lacking thumb target must fail closed for Cortex-M4F");
    assert!(no_thumb_llc_err.contains("thumb"));
    assert!(!no_thumb_llc_err.as_bytes().contains(&0x60));

    let sess_err = validate_session_target(NativeTarget::Thumbv7emNoneEabihf)
        .expect_err("freestanding session target must fail closed");
    assert!(matches!(
        sess_err,
        NativeSessionError::UnsupportedPlatform(_)
    ));
    assert!(!sess_err.to_string().as_bytes().contains(&0x60));

    // When pinned LLVM 18 llc is available in the current environment, also
    // compile the emitted Cortex-M4F LLVM IR directly to a 32-bit ARM ELF object.
    if let Ok(llc_bin) = resolve_pinned_llc(None) {
        let arm_obj = scratch.dir.join("ordinary_cm4f.o");
        let llc_out = std::process::Command::new(&llc_bin)
            .args([
                "-O0",
                "-mtriple=thumbv7em-none-eabihf",
                "-mcpu=cortex-m4",
                "-filetype=obj",
            ])
            .arg(&arm_ll_path)
            .arg("-o")
            .arg(&arm_obj)
            .output()
            .expect("spawn llc Cortex-M4F smoke compile");
        assert!(
            llc_out.status.success(),
            "llc-18 Cortex-M4F compilation failed:\n{}",
            String::from_utf8_lossy(&llc_out.stderr)
        );
        let obj_bytes = fs::read(&arm_obj).expect("read Cortex-M4F ELF object");
        // 0x7fELF, ELFCLASS32 (1), ELFDATA2LSB (1), ET_REL (1), EM_ARM (40 = 0x28).
        assert!(obj_bytes.len() >= 52);
        assert_eq!(&obj_bytes[0..4], b"\x7fELF");
        assert_eq!(obj_bytes[4], 1, "expected 32-bit ELFCLASS32");
        assert_eq!(obj_bytes[5], 1, "expected little-endian ELFDATA2LSB");
        assert_eq!(u16::from_le_bytes([obj_bytes[16], obj_bytes[17]]), 1);
        assert_eq!(u16::from_le_bytes([obj_bytes[18], obj_bytes[19]]), 40);
    }

    // When authentic GNU gcc is available on the host, execute the full
    // -DBOWFIN_FORCE_PORTABLE_I128 two-limb C17 arithmetic, decimal formatting,
    // and range-trap parity verification suite during standard cargo test too.
    if let Ok(gcc_bin) = resolve_authentic_gcc(None) {
        run_portable_i128_c17_verification_suite(&gcc_bin);
    }
}

// Mandatory Stage N2 toolchain-backed verification for Target #3 Phase 1
// (executed in Linux stage-n2a-native and Windows stage-n2-windows-authentic-parity):
// 1. Confirm opt-18 -mtriple=thumbv7em-none-eabihf -mcpu=cortex-m4 synthesizes
//    the exact locked NativeTarget::Thumbv7emNoneEabihf datalayout string.
// 2. Compile emitted thumbv7em-none-eabihf LLVM IR across all 38 eligible
//    corpus examples plus sentinel.bow via llc-18 -O0 -mtriple=thumbv7em-none-eabihf
//    -mcpu=cortex-m4 -filetype=obj, verifying 32-bit EM_ARM hard-float EABI
//    ELF headers and bowfin_rt_v2_*-only undefined external symbols.
// 3. Compile and execute the -DBOWFIN_FORCE_PORTABLE_I128 C17 two-limb
//    arithmetic, decimal formatting, and range-trap parity suite via authentic gcc.
#[test]
#[ignore = "requires pinned LLVM 18 opt, llc, and llvm-nm plus authentic GNU gcc; run with --ignored"]
fn cortex_m4f_llvm18_corpus_object_codegen_and_portable_i128_c17_parity() {
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::process::Command;

    use crate::execution::prepare_execution_with_profile;
    use crate::trusted::{Grants, Scenario, Selection};

    use super::super::abi::NativeTarget;
    use super::super::prepare_named_native_module_v2_for_target;
    use super::super::tests::{prepare_example_executable, ELIGIBLE_EXAMPLE_SPECS};
    use super::{resolve_authentic_gcc, resolve_pinned_llc};

    let opt_bin = resolve_pinned_llvm18_tool("opt", "opt-18");
    let llc_bin =
        resolve_pinned_llc(None).unwrap_or_else(|_| resolve_pinned_llvm18_tool("llc", "llc-18"));
    let nm_bin = resolve_pinned_llvm18_tool("llvm-nm", "llvm-nm-18");
    let gcc_bin =
        resolve_authentic_gcc(None).expect("authentic GNU gcc required for Stage N2 parity");
    let scratch = ScratchWorkspace::new("cm4f-llvm18-corpus").expect("scratch");

    // 1. Confirm LLVM 18 synthesizes the exact locked Cortex-M4F AAPCS datalayout.
    let probe_in = scratch.dir.join("cm4f_dl_probe.ll");
    fs::write(
        &probe_in,
        "define void @bowfin_cm4f_dl_probe() {\n  ret void\n}\n",
    )
    .expect("write Cortex-M4F datalayout probe");
    let opt_out = Command::new(&opt_bin)
        .args([
            "-mtriple=thumbv7em-none-eabihf",
            "-mcpu=cortex-m4",
            "-S",
            "-passes=no-op-module",
        ])
        .arg(&probe_in)
        .output()
        .expect("run opt-18 Cortex-M4F datalayout probe");
    assert!(
        opt_out.status.success(),
        "opt-18 failed on Cortex-M4F datalayout probe:\n{}",
        String::from_utf8_lossy(&opt_out.stderr)
    );
    let opt_ir = String::from_utf8_lossy(&opt_out.stdout);
    let synthesized_dl = opt_ir
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("target datalayout = \"")
                .and_then(|rest| rest.strip_suffix('"'))
        })
        .unwrap_or_else(|| panic!("opt-18 output missing target datalayout:\n{opt_ir}"));
    assert_eq!(
        synthesized_dl,
        NativeTarget::Thumbv7emNoneEabihf.llvm_datalayout(),
        "LLVM 18 synthesized Cortex-M4F datalayout drifted from NativeTarget::Thumbv7emNoneEabihf"
    );

    // Helper compiling one thumbv7em-none-eabihf LLVM IR module to an ARM ELF
    // object via llc-18 -O0 -mtriple=thumbv7em-none-eabihf -mcpu=cortex-m4 and
    // auditing ELF32 EM_ARM headers + bowfin_rt_v2_*-only undefined symbols.
    let compile_and_audit_arm_ir = |stem: &str, ir: &str| {
        let ll_file = scratch.dir.join(format!("{stem}.ll"));
        let obj_file = scratch.dir.join(format!("{stem}.o"));
        fs::write(&ll_file, ir.as_bytes()).expect("write arm .ll");
        let llc_out = Command::new(&llc_bin)
            .args([
                "-O0",
                "-mtriple=thumbv7em-none-eabihf",
                "-mcpu=cortex-m4",
                "-filetype=obj",
            ])
            .arg(&ll_file)
            .arg("-o")
            .arg(&obj_file)
            .output()
            .expect("run llc-18 for thumbv7em-none-eabihf");
        assert!(
            llc_out.status.success(),
            "{stem}: llc-18 Cortex-M4F compile failed:\n{}",
            String::from_utf8_lossy(&llc_out.stderr)
        );
        let obj_bytes = fs::read(&obj_file).expect("read arm .o");
        assert!(obj_bytes.len() >= 52, "{stem}: truncated ELF32 header");
        assert_eq!(&obj_bytes[0..4], b"\x7fELF", "{stem}: bad ELF magic");
        assert_eq!(obj_bytes[4], 1, "{stem}: expected ELFCLASS32");
        assert_eq!(obj_bytes[5], 1, "{stem}: expected ELFDATA2LSB");
        assert_eq!(
            u16::from_le_bytes([obj_bytes[16], obj_bytes[17]]),
            1,
            "{stem}: expected ET_REL"
        );
        assert_eq!(
            u16::from_le_bytes([obj_bytes[18], obj_bytes[19]]),
            40,
            "{stem}: expected EM_ARM (40)"
        );
        let e_flags =
            u32::from_le_bytes([obj_bytes[36], obj_bytes[37], obj_bytes[38], obj_bytes[39]]);
        assert_ne!(
            e_flags & 0x0500_0000,
            0,
            "{stem}: expected ARM EABI version5 flags in e_flags (0x{e_flags:08x})"
        );

        let nm_undef = Command::new(&nm_bin)
            .arg("-u")
            .arg(&obj_file)
            .output()
            .expect("run llvm-nm-18 -u on Cortex-M4F ELF object");
        assert!(nm_undef.status.success());
        let undef_text = String::from_utf8_lossy(&nm_undef.stdout);
        let mut undef_syms = BTreeSet::new();
        for line in undef_text.lines() {
            if let Some(sym) = line.split_whitespace().last() {
                if !sym.is_empty() && sym != "U" {
                    undef_syms.insert(sym.to_owned());
                }
            }
        }
        for sym in &undef_syms {
            assert!(
                sym.starts_with("bowfin_rt_v2_"),
                "{stem}: unauthorized external ARM ELF symbol {sym} (full set: {undef_syms:?})"
            );
        }
    };

    // 2. Compile all 38 eligible corpus examples + sentinel.bow monitor via llc-18.
    let examples_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .join("examples");
    assert_eq!(ELIGIBLE_EXAMPLE_SPECS.len(), 38);
    for (idx, &(file_name, _, driver_suffix, _)) in ELIGIBLE_EXAMPLE_SPECS.iter().enumerate() {
        let source = fs::read_to_string(examples_dir.join(file_name)).expect("read example");
        let wrapped = format!("{source}\n{driver_suffix}\n");
        let executable = prepare_example_executable(file_name, &wrapped, &["__n2a_driver"]);
        let prepared = prepare_named_native_module_v2_for_target(
            &executable,
            "__n2a_driver",
            NativeTarget::Thumbv7emNoneEabihf,
        )
        .expect("prepare Cortex-M4F example");
        let arm_ir = prepared.emit_llvm_ir().expect("emit Cortex-M4F LLVM IR");
        compile_and_audit_arm_ir(&format!("ex_{idx}_{file_name}"), &arm_ir);
    }

    let sentinel_src = include_str!("../../../../examples/sentinel.bow");
    let sentinel_limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };
    let selection = Selection::sensor_demo(Scenario::Warning, Grants::ALL, &["monitor"])
        .expect("selection")
        .with_sensor_limit(1)
        .expect("sensor limit");
    let sentinel_exec = prepare_execution_with_profile(sentinel_src, sentinel_limits, &selection)
        .expect("prepare sentinel");
    let sentinel_arm = prepare_named_native_module_v2_for_target(
        &sentinel_exec,
        "monitor",
        NativeTarget::Thumbv7emNoneEabihf,
    )
    .expect("prepare sentinel arm");
    let sentinel_ir = sentinel_arm.emit_llvm_ir().expect("sentinel arm ir");
    compile_and_audit_arm_ir("sentinel_monitor_cm4f", &sentinel_ir);

    // 3. Execute the mandatory -DBOWFIN_FORCE_PORTABLE_I128 C17 arithmetic,
    //    decimal formatting, and range-trap parity suite.
    run_portable_i128_c17_verification_suite(&gcc_bin);
}

// Verify Target #3 Phase 2 production Cortex-M4F driver gates, 82 KB
// sensor-demo eviction across normal builds, and freestanding zero-libc
// BowfinFixedSliceOut rendering:
// 1. audit_compiled_module_object and audit_and_write_linked_executable
//    enforce ARM ELF32 headers, hard-float EABI5 flags, W^X, Cortex-M4
//    vector table invariants, and the 4,096-byte normal SRAM ceiling before
//    materializing output_path.
// 2. End-to-end mock arm-none-eabi-gcc cross-linking verifies exact Cortex-M4F
//    compiler/linker flags, omits bowfin_rt_v2_sensor_demo.c on normal builds,
//    and includes bowfin_rt_v2_sensor_demo.c only for --profile sensor-demo.
// 3. When host gcc is available, verifies normal host executables omit the
//    82,016-byte bowfin_host_custody_session buffer and executes a live
//    -DBOWFIN_RT_V2_FREESTANDING zero-libc BowfinFixedSliceOut C17 test.
#[test]
fn cortex_m4f_production_executable_driver_audits_arm_elf_and_evicts_sensor_demo_bloat() {
    use super::super::abi::NativeTarget;
    use super::super::elf_arm_audit::tests::{
        build_synthetic_arm_elf_object, build_synthetic_cortex_m4f_elf, SyntheticCortexM4fElfSpec,
    };
    use super::super::elf_arm_audit::EF_ARM_EABI_VER5;
    use super::{audit_and_write_linked_executable, audit_compiled_module_object};

    let scratch = ScratchWorkspace::new("cm4f-phase2-gate").expect("scratch");

    // 1a. Forged ARM ELF object with unauthorized undefined printf symbol fails closed.
    let bad_arm_obj = build_synthetic_arm_elf_object(
        EF_ARM_EABI_VER5,
        0x2 | 0x4,
        &[("bowfin_rt_v2_charge_fuel", false), ("printf", false)],
    );
    let bad_arm_obj_path = scratch.dir.join("bad_arm_mod.o");
    fs::write(&bad_arm_obj_path, &bad_arm_obj).unwrap();
    let obj_err =
        audit_compiled_module_object(NativeTarget::Thumbv7emNoneEabihf, &bad_arm_obj_path)
            .expect_err("ARM object importing printf must fail closed");
    assert!(obj_err.to_string().contains("printf"), "{obj_err}");
    assert!(!obj_err.to_string().as_bytes().contains(&0x60));

    // 1b. Linked Cortex-M4F ELF with 82,016-byte .bss fails closed on normal builds
    //     without creating output_path, and passes only when allow_sensor_demo_sram == true.
    let bloated_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
        bss_size: 82_016,
        ..SyntheticCortexM4fElfSpec::compliant_default()
    });
    let never_bloated = scratch.dir.join("never_bloated.elf");
    let bloat_err = audit_and_write_linked_executable(
        NativeTarget::Thumbv7emNoneEabihf,
        false,
        false,
        &bloated_elf,
        &never_bloated,
    )
    .expect_err("82 KB SRAM bloat must fail closed on normal builds");
    assert!(!never_bloated.exists());
    assert!(
        bloat_err
            .to_string()
            .contains("ARM Cortex-M4F ELF verification failed"),
        "{bloat_err}"
    );
    assert!(!bloat_err.to_string().as_bytes().contains(&0x60));

    let ok_sensor_elf_path = scratch.dir.join("ok_sensor_demo.elf");
    audit_and_write_linked_executable(
        NativeTarget::Thumbv7emNoneEabihf,
        true,
        false,
        &bloated_elf,
        &ok_sensor_elf_path,
    )
    .expect("explicit sensor-demo build permits bounded 82 KB custody buffer");
    assert!(ok_sensor_elf_path.exists());

    let lean_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec::compliant_default());
    let ok_lean_elf_path = scratch.dir.join("ok_lean.elf");
    audit_and_write_linked_executable(
        NativeTarget::Thumbv7emNoneEabihf,
        false,
        false,
        &lean_elf,
        &ok_lean_elf_path,
    )
    .expect("lean Cortex-M4F ELF must write atomically");
    assert_eq!(fs::read(&ok_lean_elf_path).unwrap(), lean_elf);

    // 1c. [F-264-02] Production audit_and_write_linked_executable rejects a linked
    //     Cortex-M4F ELF containing Thumb bkpt 0xab without creating output_path.
    let bkpt_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
        text_bytes: &[0x70, 0x47, 0x00, 0xBF, 0xAB, 0xBE, 0xFE, 0xE7],
        ..SyntheticCortexM4fElfSpec::compliant_default()
    });
    let never_bkpt = scratch.dir.join("never_bkpt.elf");
    let bkpt_write_err = audit_and_write_linked_executable(
        NativeTarget::Thumbv7emNoneEabihf,
        false,
        false,
        &bkpt_elf,
        &never_bkpt,
    )
    .expect_err("production Cortex-M4F build must reject bkpt 0xab before output write");
    assert!(!never_bkpt.exists());
    assert!(
        bkpt_write_err.to_string().contains("bkpt 0xab"),
        "{bkpt_write_err}"
    );
    assert!(!bkpt_write_err.to_string().as_bytes().contains(&0x60));

    // 2. End-to-end mock arm-none-eabi-gcc cross-linking check on Unix.
    #[cfg(unix)]
    {
        use super::super::prepare_named_native_module_v2_for_target;
        use super::compile_native_executable_with_host;

        let good_arm_obj = build_synthetic_arm_elf_object(
            EF_ARM_EABI_VER5,
            0x2 | 0x4,
            &[("bowfin_fn_0", true), ("bowfin_rt_v2_charge_fuel", false)],
        );
        let good_obj_fixture = scratch.dir.join("cm4f_good.o");
        let lean_elf_fixture = scratch.dir.join("cm4f_lean.elf");
        let bloated_elf_fixture = scratch.dir.join("cm4f_bloated.elf");
        let invocation_log = scratch.dir.join("arm_gcc_invocations.log");
        fs::write(&good_obj_fixture, &good_arm_obj).unwrap();
        fs::write(&lean_elf_fixture, &lean_elf).unwrap();
        fs::write(&bloated_elf_fixture, &bloated_elf).unwrap();

        let make_mock_arm_gcc = |name: &str, elf_fixture: &std::path::Path| {
            let script = scratch.dir.join(name);
            let body = format!(
                r#"#!/bin/sh
echo "$*" >> '{}'
if [ "$1" = "-v" ]; then
  echo 'gcc version 13.2.1 20231009 (Arm GNU Toolchain)'
  exit 0
fi
for arg in "$@"; do
  if [ "$arg" = "-dM" ]; then
echo '#define __GNUC__ 13'
echo '#define __ARM_ARCH_7EM__ 1'
echo '#define __thumb2__ 1'
echo '#define __ARM_PCS_VFP 1'
exit 0
  fi
done
is_c=0
out=''
prev=''
for arg in "$@"; do
  if [ "$arg" = "-c" ]; then is_c=1; fi
  if [ "$prev" = "-o" ]; then out="$arg"; fi
  prev="$arg"
done
if [ "$is_c" = "1" ]; then
  cp '{}' "$out"
else
  cp '{}' "$out"
fi
"#,
                invocation_log.display(),
                good_obj_fixture.display(),
                elf_fixture.display()
            );
            fs::write(&script, body).unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
            script
        };

        let ordinary_src = include_str!("../../../../examples/ordinary_run.bow");
        let ordinary_exec = prepare_execution(ordinary_src, AdmissionLimits::default()).unwrap();
        let ordinary_prep = prepare_named_native_module_v2_for_target(
            &ordinary_exec,
            "loop_demo",
            NativeTarget::Thumbv7emNoneEabihf,
        )
        .unwrap();

        // 2a. Normal untrusted Cortex-M4F build rejects 82 KB bloated ELF before write.
        let mock_bloated = make_mock_arm_gcc("mock-arm-gcc-bloated", &bloated_elf_fixture);
        let never_cm4f = scratch.dir.join("never_cm4f.elf");
        let err_bloat = compile_native_executable_with_host(
            &ordinary_prep,
            NativeBackend::C,
            &NativeBuildRequest {
                mode: NativeOutputMode::Executable(NativeBackend::C),
                output_path: never_cm4f.clone(),
                llc_override: None,
                gcc_override: Some(mock_bloated),
            },
            Some(NativeTarget::X86_64UnknownLinuxGnu),
        )
        .expect_err("bloated ELF must fail closed in driver");
        assert!(!never_cm4f.exists());
        assert!(!err_bloat.to_string().as_bytes().contains(&0x60));

        // 2b. Normal untrusted Cortex-M4F build succeeds with lean ELF, passes
        //     exact Cortex-M4F flags, and NEVER compiles bowfin_rt_v2_sensor_demo.c.
        let _ = fs::remove_file(&invocation_log);
        let mock_lean = make_mock_arm_gcc("mock-arm-gcc-lean", &lean_elf_fixture);
        let out_cm4f = scratch.dir.join("out_cm4f.elf");
        compile_native_executable_with_host(
            &ordinary_prep,
            NativeBackend::C,
            &NativeBuildRequest {
                mode: NativeOutputMode::Executable(NativeBackend::C),
                output_path: out_cm4f.clone(),
                llc_override: None,
                gcc_override: Some(mock_lean.clone()),
            },
            Some(NativeTarget::X86_64PcWindowsGnu),
        )
        .expect("freestanding Cortex-M4F cross-link must succeed from any host OS");
        assert_eq!(fs::read(&out_cm4f).unwrap(), lean_elf);

        let log_text = fs::read_to_string(&invocation_log).unwrap();
        for required_flag in [
            "-mthumb",
            "-mcpu=cortex-m4",
            "-mfloat-abi=hard",
            "-mfpu=fpv4-sp-d16",
            "-ffreestanding",
            "-fno-builtin",
            "-nostdlib",
            "-Wl,--gc-sections",
            "-DBOWFIN_RT_V2_FREESTANDING",
            "-DBOWFIN_RT_V2_ROOT_RET_BYTES=8",
        ] {
            assert!(
                log_text.contains(required_flag),
                "missing required Cortex-M4F flag {required_flag} in:\n{log_text}"
            );
        }
        assert!(
            !log_text.contains("bowfin_rt_v2_sensor_demo"),
            "normal untrusted build must NOT compile or link bowfin_rt_v2_sensor_demo:\n{log_text}"
        );

        // 2c. Explicit --profile sensor-demo Cortex-M4F build compiles and links
        //     bowfin_rt_v2_sensor_demo.c with -DBOWFIN_RT_V2_ENABLE_SENSOR_DEMO.
        let _ = fs::remove_file(&invocation_log);
        let sensor_src = include_str!("../../../../examples/trusted_sensor.bow");
        let sel = crate::trusted::Selection::sensor_demo(
            crate::trusted::Scenario::Sample,
            crate::trusted::Grants::ALL,
            &["sample"],
        )
        .unwrap();
        let sensor_exec = crate::execution::prepare_execution_with_profile(
            sensor_src,
            AdmissionLimits::default(),
            &sel,
        )
        .unwrap();
        let sensor_prep = prepare_named_native_module_v2_for_target(
            &sensor_exec,
            "sample",
            NativeTarget::Thumbv7emNoneEabihf,
        )
        .unwrap();
        let out_sensor_cm4f = scratch.dir.join("out_sensor_cm4f.elf");
        compile_native_executable_with_host(
            &sensor_prep,
            NativeBackend::C,
            &NativeBuildRequest {
                mode: NativeOutputMode::Executable(NativeBackend::C),
                output_path: out_sensor_cm4f.clone(),
                llc_override: None,
                gcc_override: Some(mock_lean),
            },
            None,
        )
        .expect("explicit sensor-demo Cortex-M4F cross-link must succeed");
        let sensor_log = fs::read_to_string(&invocation_log).unwrap();
        assert!(sensor_log.contains("bowfin_rt_v2_sensor_demo.c"));
        assert!(sensor_log.contains("-DBOWFIN_RT_V2_ENABLE_SENSOR_DEMO"));

        // 2d. [F-264-02] When module_obj is compliant while a compiled runtime or
        //     startup object (such as bowfin_rt_v2.o) is soft-float or stripped,
        //     the driver fails closed BEFORE invoking the linker.
        use super::super::elf_arm_audit::tests::{
            build_synthetic_arm_attributes, build_synthetic_arm_elf_object_custom,
        };
        let softfp_attrs = build_synthetic_arm_attributes(Some(6), None);
        let bad_rt_obj = build_synthetic_arm_elf_object_custom(
            EF_ARM_EABI_VER5,
            0x2 | 0x4,
            &[0x70, 0x47, 0x00, 0xBF],
            &[("bowfin_rt_v2_charge_fuel", true)],
            Some(&softfp_attrs),
            true,
        );
        let bad_rt_fixture = scratch.dir.join("cm4f_bad_rt.o");
        fs::write(&bad_rt_fixture, &bad_rt_obj).unwrap();
        let rt_audit_log = scratch.dir.join("arm_gcc_bad_rt.log");
        let mock_bad_rt = scratch.dir.join("mock-arm-gcc-bad-rt");
        let mock_bad_rt_body = format!(
            r#"#!/bin/sh
echo "$*" >> '{}'
if [ "$1" = "-v" ]; then
  echo 'gcc version 13.2.1 20231009 (Arm GNU Toolchain)'
  exit 0
fi
for arg in "$@"; do
  if [ "$arg" = "-dM" ]; then
echo '#define __GNUC__ 13'
echo '#define __ARM_ARCH_7EM__ 1'
echo '#define __thumb2__ 1'
echo '#define __ARM_PCS_VFP 1'
exit 0
  fi
done
is_c=0
is_rt=0
out=''
prev=''
for arg in "$@"; do
  if [ "$arg" = "-c" ]; then is_c=1; fi
  case "$arg" in *bowfin_rt_v2.c) is_rt=1 ;; esac
  if [ "$prev" = "-o" ]; then out="$arg"; fi
  prev="$arg"
done
if [ "$is_c" = "1" ]; then
  if [ "$is_rt" = "1" ]; then
cp '{}' "$out"
  else
cp '{}' "$out"
  fi
else
  echo "LINK_INVOKED" >> '{}'
  cp '{}' "$out"
fi
"#,
            rt_audit_log.display(),
            bad_rt_fixture.display(),
            good_obj_fixture.display(),
            rt_audit_log.display(),
            lean_elf_fixture.display()
        );
        fs::write(&mock_bad_rt, mock_bad_rt_body).unwrap();
        fs::set_permissions(&mock_bad_rt, fs::Permissions::from_mode(0o755)).unwrap();

        let never_bad_rt_elf = scratch.dir.join("never_bad_rt.elf");
        let bad_rt_err = compile_native_executable_with_host(
            &ordinary_prep,
            NativeBackend::C,
            &NativeBuildRequest {
                mode: NativeOutputMode::Executable(NativeBackend::C),
                output_path: never_bad_rt_elf.clone(),
                llc_override: None,
                gcc_override: Some(mock_bad_rt),
            },
            None,
        )
        .expect_err("non-compliant bowfin_rt_v2.o must fail closed before linking");
        assert!(!never_bad_rt_elf.exists());
        assert!(
            bad_rt_err.to_string().contains("Tag_ABI_VFP_args"),
            "{bad_rt_err}"
        );
        assert!(!bad_rt_err.to_string().as_bytes().contains(&0x60));
        let bad_rt_log_text = fs::read_to_string(&rt_audit_log).unwrap();
        assert!(
            !bad_rt_log_text.contains("LINK_INVOKED"),
            "linker must never run when bowfin_rt_v2.o fails object audit"
        );
    }

    // 3. When host GNU gcc is installed, verify live host executable builds evict
    //    the 82,016-byte bowfin_host_custody_session on normal programs and
    //    verify zero-libc -DBOWFIN_RT_V2_FREESTANDING BowfinFixedSliceOut rendering.
    if let Ok(gcc_bin) = super::resolve_authentic_gcc(None) {
        let host_target = NativeTarget::host().unwrap_or(NativeTarget::X86_64UnknownLinuxGnu);
        let ordinary_src = include_str!("../../../../examples/ordinary_run.bow");
        let ordinary_exec = prepare_execution(ordinary_src, AdmissionLimits::default()).unwrap();
        let host_lean_exe = scratch
            .dir
            .join(format!("host_lean{}", host_target.executable_suffix()));
        let session =
            super::admit_native_build_for_target(&ordinary_exec, "loop_demo", host_target).unwrap();
        session
            .finish(&NativeBuildRequest {
                mode: NativeOutputMode::Executable(NativeBackend::C),
                output_path: host_lean_exe.clone(),
                llc_override: None,
                gcc_override: Some(gcc_bin.clone()),
            })
            .expect("compile lean host executable");

        let lean_bytes = fs::read(&host_lean_exe).unwrap();
        assert!(
            !String::from_utf8_lossy(&lean_bytes).contains("bowfin_host_custody_session"),
            "lean host executable must not contain bowfin_host_custody_session symbol"
        );
        let run_lean = std::process::Command::new(&host_lean_exe).output().unwrap();
        assert!(run_lean.status.success());
        assert_eq!(
            String::from_utf8_lossy(&run_lean.stdout).replace("\r\n", "\n"),
            "Percent(0)\n"
        );

        // Compile bowfin_rt_v2.c with -DBOWFIN_RT_V2_FREESTANDING -ffreestanding
        // -fno-builtin and drive BowfinFixedSliceOut + machine-receipt formatting.
        let rt_h = scratch.dir.join("bowfin_rt_v2.h");
        let rt_c = scratch.dir.join("bowfin_rt_v2.c");
        let rt_free_o = scratch.dir.join("rt_free_slice.o");
        let slice_drv_c = scratch.dir.join("slice_drv.c");
        let slice_drv_exe = scratch
            .dir
            .join(format!("slice_drv{}", host_target.executable_suffix()));
        fs::write(&rt_h, super::super::BOWFIN_RT_V2_H).unwrap();
        fs::write(&rt_c, super::super::BOWFIN_RT_V2_C).unwrap();
        fs::write(
            &slice_drv_c,
            r#"#include "bowfin_rt_v2.h"
#include <string.h>

static BowfinStatus ok_thunk(BowfinExecCtx *ctx, void *out_ret) {
(void)ctx;
*(int64_t *)out_ret = INT64_C(77);
return BOWFIN_STATUS_OK;
}

static BowfinStatus trap_thunk(BowfinExecCtx *ctx, void *out_ret) {
(void)out_ret;
return bowfin_rt_v2_trap_range(ctx, 0u, UINT64_C(1), INT64_C(-1));
}

static const BowfinRangeMetaV2 k_ranges[1] = {
{ 0u, 7u, "Percent", INT64_C(0), INT64_C(100) }
};
static const BowfinStopSiteV2 k_sites[1] = {
{ 4u, 9u, 0u, 0u, 0u, 0u }
};
static const BowfinCallSiteV2 k_calls[1] = {
{ 0u, 1u, 1u }
};
static const BowfinFunctionMetaV2 k_fns[1] = {
{ 0u, 4u, "demo" }
};

int main(void) {
BowfinModuleMetaV2 meta;
BowfinExecCtx ctx;
int64_t ret_word = 0;
char render_buf[512];
char receipt_buf[1024];
BowfinFixedSliceOut r_out;
BowfinFixedSliceOut m_out;
BowfinStatus st;
int code = -1;

bowfin_rt_v2_zero_bytes(&meta, sizeof(meta));
meta.abi_version = BOWFIN_ABI_V2_VERSION;
meta.root_ret_kind = BOWFIN_RET_KIND_RANGE;
meta.root_ret_type_id = 0u;
meta.root_ret_bytes = 8u;
meta.range_count = 1u;
meta.stop_site_count = 1u;
meta.call_site_count = 1u;
meta.function_count = 1u;
meta.root_thunk = ok_thunk;
meta.ranges = k_ranges;
meta.stop_sites = k_sites;
meta.call_sites = k_calls;
meta.functions = k_fns;

bowfin_rt_v2_ctx_init(&ctx, UINT64_C(100), 16u, 16u, 8u);
st = bowfin_rt_v2_invoke_root(&ctx, &meta, &ret_word);
if (st != BOWFIN_STATUS_OK) return 10;

if (!bowfin_fixed_out_init(&r_out, render_buf, sizeof(render_buf), 256u)) return 11;
if (!bowfin_rt_v2_render_invocation_to_slice(&r_out, &meta, &ctx, st, &ret_word, &code)) return 12;
if (code != 0 || strcmp(r_out.data, "Percent(77)") != 0) return 13;

if (!bowfin_fixed_out_init(&m_out, receipt_buf, sizeof(receipt_buf), 900u)) return 14;
if (!bowfin_rt_v2_format_machine_receipt_to_slice(&m_out, &meta, &ctx, st, code, r_out.data)) return 15;
if (strstr(m_out.data, "status=0\nexit_code=0\nfuel_remaining=99\nfuel_spent=1\n") == NULL) return 16;
if (strstr(m_out.data, "---RENDERED---\nPercent(77)\n") == NULL) return 17;

/* Verify 128-bit negative trap witness (-18446744073709551615) in fixed slice. */
meta.root_thunk = trap_thunk;
bowfin_rt_v2_ctx_init(&ctx, UINT64_C(100), 16u, 16u, 8u);
st = bowfin_rt_v2_invoke_root(&ctx, &meta, &ret_word);
if (st != BOWFIN_STATUS_TRAP_RANGE) return 20;
bowfin_fixed_out_reset(&r_out, 256u);
if (!bowfin_rt_v2_render_invocation_to_slice(&r_out, &meta, &ctx, st, &ret_word, &code)) return 21;
if (code != 1 || strstr(r_out.data, "computed -18446744073709551615") == NULL) return 22;

/* [F-264-01] Verify limit < storage_cap invariant on bowfin_fixed_out_init and reset. */
if (bowfin_fixed_out_init(&r_out, render_buf, sizeof(render_buf), sizeof(render_buf)) != 0) return 30;
if (r_out.fail_kind != BOWFIN_RENDER_HOST) return 31;
if (bowfin_fixed_out_init(&r_out, render_buf, sizeof(render_buf), sizeof(render_buf) + 128u) != 0) return 32;
if (r_out.fail_kind != BOWFIN_RENDER_HOST) return 33;
if (bowfin_fixed_out_init(&r_out, render_buf, sizeof(render_buf), 0u) != 0) return 34;
if (r_out.fail_kind != BOWFIN_RENDER_LIMIT) return 35;
if (!bowfin_fixed_out_init(&r_out, render_buf, sizeof(render_buf), 128u)) return 36;
bowfin_fixed_out_reset(&r_out, sizeof(render_buf));
if (r_out.fail_kind != BOWFIN_RENDER_HOST) return 37;
if (!bowfin_fixed_out_init(&m_out, receipt_buf, sizeof(receipt_buf), sizeof(receipt_buf) - 1u)) return 38;
if (!bowfin_rt_v2_format_machine_receipt_header_to_slice(&m_out, &meta, &ctx, st, 1)) return 39;
if (strstr(m_out.data, "---RENDERED---\n") == NULL) return 40;

return 0;
}
"#,
        )
        .unwrap();

        let mut free_cmd = std::process::Command::new(&gcc_bin);
        free_cmd.args([
            "-std=c17",
            "-O0",
            "-m64",
            "-ffreestanding",
            "-fno-builtin",
            "-fno-strict-aliasing",
            "-DBOWFIN_RT_V2_FREESTANDING",
            "-DBOWFIN_FORCE_PORTABLE_I128",
            "-DBOWFIN_RT_V2_ROOT_RET_BYTES=8",
            "-I",
        ]);
        let free_out = free_cmd
            .arg(&scratch.dir)
            .args(["-Wall", "-Wextra", "-Werror", "-c"])
            .arg(&rt_c)
            .arg("-o")
            .arg(&rt_free_o)
            .output()
            .unwrap();
        assert!(
            free_out.status.success(),
            "freestanding bowfin_rt_v2.c compile failed:\n{}",
            String::from_utf8_lossy(&free_out.stderr)
        );

        let mut link_drv = std::process::Command::new(&gcc_bin);
        link_drv
            .args(["-std=c17", "-O0", "-m64", "-I"])
            .arg(&scratch.dir)
            .args(["-Wall", "-Wextra", "-Werror"])
            .arg(&slice_drv_c)
            .arg(&rt_free_o)
            .arg("-o")
            .arg(&slice_drv_exe);
        let link_res = link_drv.output().unwrap();
        assert!(
            link_res.status.success(),
            "slice_drv link failed:\n{}",
            String::from_utf8_lossy(&link_res.stderr)
        );
        let run_slice = std::process::Command::new(&slice_drv_exe).output().unwrap();
        assert!(
            run_slice.status.success(),
            "slice_drv failed with status {:?}",
            run_slice.status.code()
        );
    }
}

// Verify Target #3 Phase 3 driver firmware packaging, memory-map enforcement,
// SHA3-256 artifact receipts, and fail-closed non-freestanding / collision
// rejections across finish_with_firmware and mock arm-none-eabi-gcc linking.
#[test]
fn cortex_m4f_phase3_driver_packages_bootloader_safe_bin_and_uf2_with_sha3_receipts() {
    use super::super::abi::NativeTarget;
    use super::super::elf_arm_audit::tests::{
        build_synthetic_arm_elf_object, build_synthetic_cortex_m4f_elf, SyntheticCortexM4fElfSpec,
    };
    use super::super::elf_arm_audit::{
        CortexM4fMemoryMap, CORTEX_M4F_SRAM_ORIGIN, CORTEX_M4F_SRAM_SIZE_BYTES, EF_ARM_EABI_VER5,
    };
    use super::super::firmware::audit_uf2_image_bytes;
    use super::{
        admit_native_build_for_target, compile_native_executable_internal, CortexM4fFirmwareOptions,
    };
    use crate::hash::sha3_256;

    let scratch = ScratchWorkspace::new("cm4f-phase3-driver").expect("scratch");
    let ordinary_src = include_str!("../../../../examples/ordinary_run.bow");
    let ordinary_exec = prepare_execution(ordinary_src, AdmissionLimits::default()).unwrap();

    let uf2_map = CortexM4fMemoryMap {
        flash_origin: 0x0000_4000,
        flash_size: 496 * 1024,
        sram_origin: CORTEX_M4F_SRAM_ORIGIN,
        sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
    };

    // 1. Passing Cortex-M4F firmware options on a hosted OS target or with
    //    offline --emit-llvm / --emit-c fails closed before materializing files.
    for non_cm4f_target in [
        NativeTarget::X86_64UnknownLinuxGnu,
        NativeTarget::X86_64PcWindowsGnu,
    ] {
        let session =
            admit_native_build_for_target(&ordinary_exec, "loop_demo", non_cm4f_target).unwrap();
        let never_exe = scratch.dir.join("never_hosted_fw");
        let err = session
            .finish_with_firmware(
                &NativeBuildRequest {
                    mode: NativeOutputMode::Executable(NativeBackend::C),
                    output_path: never_exe.clone(),
                    llc_override: None,
                    gcc_override: None,
                },
                &CortexM4fFirmwareOptions {
                    memory_map: uf2_map,
                    bin_output_path: Some(scratch.dir.join("never.bin")),
                    uf2_output_path: None,
                    uf2_family_id: None,
                },
            )
            .expect_err("hosted targets must reject Cortex-M4F firmware options");
        assert!(!never_exe.exists());
        assert!(!err.to_string().as_bytes().contains(&0x60));
    }

    let emit_session = admit_native_build_for_target(
        &ordinary_exec,
        "loop_demo",
        NativeTarget::Thumbv7emNoneEabihf,
    )
    .unwrap();
    let never_ll = scratch.dir.join("never_fw.ll");
    let emit_fw_err = emit_session
        .finish_with_firmware(
            &NativeBuildRequest {
                mode: NativeOutputMode::EmitLlvmIr,
                output_path: never_ll.clone(),
                llc_override: None,
                gcc_override: None,
            },
            &CortexM4fFirmwareOptions {
                memory_map: uf2_map,
                ..CortexM4fFirmwareOptions::default()
            },
        )
        .expect_err("--emit-llvm must reject bare-metal linker memory-map flags");
    assert!(!never_ll.exists());
    assert!(!emit_fw_err.to_string().as_bytes().contains(&0x60));

    // 2. Offline --emit-llvm with default firmware options returns exact SHA3-256.
    let ok_ll_path = scratch.dir.join("ok_cm4f.ll");
    let ok_emit_session = admit_native_build_for_target(
        &ordinary_exec,
        "loop_demo",
        NativeTarget::Thumbv7emNoneEabihf,
    )
    .unwrap();
    let ll_receipt = ok_emit_session
        .finish_with_firmware(
            &NativeBuildRequest {
                mode: NativeOutputMode::EmitLlvmIr,
                output_path: ok_ll_path.clone(),
                llc_override: None,
                gcc_override: None,
            },
            &CortexM4fFirmwareOptions::default(),
        )
        .expect("offline LLVM IR emission with SHA3 receipt");
    assert_eq!(ll_receipt.primary_output_path, ok_ll_path);
    assert_eq!(
        ll_receipt.primary_sha3_256,
        sha3_256(&fs::read(&ok_ll_path).unwrap())
    );
    assert!(ll_receipt.bin_output_path.is_none());
    assert!(ll_receipt.uf2_output_path.is_none());

    // 3. End-to-end mock arm-none-eabi-gcc link with 0x0000_4000 / 496 KiB map:
    //    - Stages custom MEMORY block in bowfin_cm4f.ld
    //    - Rejects an ELF accidentally linked at 0x0000_0000 (protecting bootloader)
    //      without writing .elf, .bin, or .uf2
    //    - Packages .elf, .bin, and .uf2 (family 0x5511_4460) atomically with
    //      exact SHA3-256 receipts when the ELF matches 0x0000_4000.
    #[cfg(unix)]
    {
        use super::super::prepare_named_native_module_v2_for_target;
        use std::os::unix::fs::PermissionsExt;

        let good_arm_obj = build_synthetic_arm_elf_object(
            EF_ARM_EABI_VER5,
            0x2 | 0x4,
            &[("bowfin_fn_0", true), ("bowfin_rt_v2_charge_fuel", false)],
        );
        let unoffset_elf =
            build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec::compliant_default());
        let offset_4k_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            data_bytes: &[0x42, 0x00, 0x00, 0x00, 0x99, 0x00, 0x00, 0x00],
            ..SyntheticCortexM4fElfSpec::compliant_at_map(&uf2_map)
        });

        let obj_file = scratch.dir.join("p3_good.o");
        let unoffset_file = scratch.dir.join("p3_unoffset.elf");
        let offset_file = scratch.dir.join("p3_offset_4k.elf");
        let captured_ld = scratch.dir.join("captured_cm4f.ld");
        fs::write(&obj_file, &good_arm_obj).unwrap();
        fs::write(&unoffset_file, &unoffset_elf).unwrap();
        fs::write(&offset_file, &offset_4k_elf).unwrap();

        let make_mock = |name: &str, elf_src: &std::path::Path| {
            let script = scratch.dir.join(name);
            let body = format!(
                r#"#!/bin/sh
if [ "$1" = "-v" ]; then
  echo 'gcc version 13.2.1 20231009 (Arm GNU Toolchain)'
  exit 0
fi
for arg in "$@"; do
  if [ "$arg" = "-dM" ]; then
echo '#define __GNUC__ 13'
echo '#define __ARM_ARCH_7EM__ 1'
echo '#define __thumb2__ 1'
echo '#define __ARM_PCS_VFP 1'
exit 0
  fi
done
is_c=0
out=''
ld_script=''
prev=''
for arg in "$@"; do
  if [ "$arg" = "-c" ]; then is_c=1; fi
  if [ "$prev" = "-o" ]; then out="$arg"; fi
  if [ "$prev" = "-T" ]; then ld_script="$arg"; fi
  prev="$arg"
done
if [ "$is_c" = "1" ]; then
  cp '{}' "$out"
else
  cp "$ld_script" '{}'
  cp '{}' "$out"
fi
"#,
                obj_file.display(),
                captured_ld.display(),
                elf_src.display()
            );
            fs::write(&script, body).unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
            script
        };

        let prep = prepare_named_native_module_v2_for_target(
            &ordinary_exec,
            "loop_demo",
            NativeTarget::Thumbv7emNoneEabihf,
        )
        .unwrap();

        // 3a. Mock linker returning 0x0000_0000 ELF under 0x0000_4000 map fails
        //     closed without creating .elf, .bin, or .uf2.
        let mock_unoffset = make_mock("mock-arm-gcc-unoffset", &unoffset_file);
        let bad_elf_out = scratch.dir.join("never_clobber.elf");
        let bad_bin_out = scratch.dir.join("never_clobber.bin");
        let bad_uf2_out = scratch.dir.join("never_clobber.uf2");
        let clobber_err = compile_native_executable_internal(
            &prep,
            NativeBackend::C,
            &NativeBuildRequest {
                mode: NativeOutputMode::Executable(NativeBackend::C),
                output_path: bad_elf_out.clone(),
                llc_override: None,
                gcc_override: Some(mock_unoffset),
            },
            &CortexM4fFirmwareOptions {
                memory_map: uf2_map,
                bin_output_path: Some(bad_bin_out.clone()),
                uf2_output_path: Some(bad_uf2_out.clone()),
                uf2_family_id: Some(0x5511_4460),
            },
            None,
            false,
        )
        .expect_err("bootloader-clobbering 0x00000000 ELF must fail closed");
        assert!(!bad_elf_out.exists());
        assert!(!bad_bin_out.exists());
        assert!(!bad_uf2_out.exists());
        assert!(!clobber_err.to_string().as_bytes().contains(&0x60));

        // 3b. Compliant 0x0000_4000 ELF stages custom linker script and emits
        //     verified .elf, .bin, and .uf2 with matching SHA3-256 receipts.
        let mock_4k = make_mock("mock-arm-gcc-4k", &offset_file);
        let ok_elf_out = scratch.dir.join("firmware.elf");
        let ok_bin_out = scratch.dir.join("firmware.bin");
        let ok_uf2_out = scratch.dir.join("firmware.uf2");
        let summary = compile_native_executable_internal(
            &prep,
            NativeBackend::C,
            &NativeBuildRequest {
                mode: NativeOutputMode::Executable(NativeBackend::C),
                output_path: ok_elf_out.clone(),
                llc_override: None,
                gcc_override: Some(mock_4k),
            },
            &CortexM4fFirmwareOptions {
                memory_map: uf2_map,
                bin_output_path: Some(ok_bin_out.clone()),
                uf2_output_path: Some(ok_uf2_out.clone()),
                uf2_family_id: Some(0x5511_4460),
            },
            None,
            false,
        )
        .expect("bootloader-safe 0x00004000 .elf + .bin + .uf2 packaging must succeed");

        let staged_ld_text = fs::read_to_string(&captured_ld).unwrap();
        assert!(staged_ld_text.contains("ORIGIN = 0x00004000, LENGTH = 507904"));

        let elf_disk = fs::read(&ok_elf_out).unwrap();
        let bin_disk = fs::read(&ok_bin_out).unwrap();
        let uf2_disk = fs::read(&ok_uf2_out).unwrap();
        assert_eq!(summary.primary_sha3_256, sha3_256(&elf_disk));
        assert_eq!(summary.bin_sha3_256, Some(sha3_256(&bin_disk)));
        assert_eq!(summary.uf2_sha3_256, Some(sha3_256(&uf2_disk)));

        let uf2_audit = audit_uf2_image_bytes(
            &uf2_disk,
            &uf2_map,
            Some(0x5511_4460),
            &bin_disk,
            "disk_firmware.uf2",
        )
        .expect("materialized UF2 image must pass round-trip audit");
        assert_eq!(uf2_audit.base_address, 0x0000_4000);
        assert_eq!(uf2_audit.family_id, Some(0x5511_4460));
    }
}

// Verify PR #265 adversarial review repairs [F-265-01] and [F-265-04]:
// 1. [F-265-01] Equivalent non-existent output path aliases (./, .., and
//    symlinked parent directories) are detected as colliding and rejected
//    fail-closed before writing any file.
// 2. [F-265-04] Multi-artifact firmware builds stage and sync all sibling
//    temporary files before committing renames, leaving zero newly created
//    .elf, .bin, .uf2, or .bowfin-stage-*.tmp files on disk when a
//    companion --bin-out or --uf2-out parent directory does not exist.
#[test]
fn f265_01_and_04_driver_normalizes_nonexistent_colliding_paths_and_stages_all_outputs_before_commit(
) {
    use std::path::Path;

    use super::super::abi::NativeTarget;
    use super::super::elf_arm_audit::tests::{
        build_synthetic_cortex_m4f_elf, SyntheticCortexM4fElfSpec,
    };
    use super::super::elf_arm_audit::{
        CortexM4fMemoryMap, CORTEX_M4F_SRAM_ORIGIN, CORTEX_M4F_SRAM_SIZE_BYTES,
    };
    use super::{
        audit_and_write_linked_executable_with_firmware, normalize_path_for_collision_with_base,
        paths_collide_normalized, validate_firmware_options, CortexM4fFirmwareOptions,
    };

    let scratch = ScratchWorkspace::new("f265-01-04-driver").expect("scratch");
    let sub_dir = scratch.dir.join("sub");
    fs::create_dir(&sub_dir).unwrap();

    // 1. Non-existent relative ./ and .. aliases normalize to identical targets.
    assert_eq!(
        normalize_path_for_collision_with_base(Path::new("fw.elf"), Some(&scratch.dir)),
        normalize_path_for_collision_with_base(Path::new("./fw.elf"), Some(&scratch.dir))
    );
    assert_eq!(
        normalize_path_for_collision_with_base(Path::new("fw.elf"), Some(&scratch.dir)),
        normalize_path_for_collision_with_base(Path::new("sub/../fw.elf"), Some(&scratch.dir))
    );
    assert_eq!(
        normalize_path_for_collision_with_base(Path::new("fw.elf"), Some(&scratch.dir)),
        normalize_path_for_collision_with_base(
            Path::new("missing_sub/../fw.elf"),
            Some(&scratch.dir)
        )
    );
    assert_ne!(
        normalize_path_for_collision_with_base(Path::new("fw.elf"), Some(&scratch.dir)),
        normalize_path_for_collision_with_base(Path::new("./fw.bin"), Some(&scratch.dir))
    );

    let abs_fw = scratch.dir.join("fw.elf");
    let dot_alias = scratch.dir.join(".").join("fw.elf");
    let parent_alias = sub_dir.join("..").join("fw.elf");
    assert!(!abs_fw.exists());
    assert!(paths_collide_normalized(&abs_fw, &dot_alias));
    assert!(paths_collide_normalized(&abs_fw, &parent_alias));
    assert!(!paths_collide_normalized(
        &abs_fw,
        &scratch.dir.join("fw.bin")
    ));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let real_out_dir = scratch.dir.join("real_out");
        let link_out_dir = scratch.dir.join("link_out");
        fs::create_dir(&real_out_dir).unwrap();
        symlink(&real_out_dir, &link_out_dir).unwrap();

        assert!(paths_collide_normalized(
            &real_out_dir.join("fw.elf"),
            &link_out_dir.join("fw.elf")
        ));
        assert!(paths_collide_normalized(
            &real_out_dir.join("nested_uncreated").join("fw.uf2"),
            &link_out_dir.join("nested_uncreated").join("fw.uf2")
        ));
    }

    let uf2_map = CortexM4fMemoryMap {
        flash_origin: 0x0000_4000,
        flash_size: 496 * 1024,
        sram_origin: CORTEX_M4F_SRAM_ORIGIN,
        sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
    };

    // 2. validate_firmware_options rejects non-existent ./ and .. collisions
    //    across (-o, --bin-out), (-o, --uf2-out), and (--bin-out, --uf2-out).
    let req_primary = NativeBuildRequest {
        mode: NativeOutputMode::Executable(NativeBackend::C),
        output_path: abs_fw.clone(),
        llc_override: None,
        gcc_override: None,
    };
    for bad_fw in [
        CortexM4fFirmwareOptions {
            memory_map: uf2_map,
            bin_output_path: Some(dot_alias.clone()),
            uf2_output_path: None,
            uf2_family_id: None,
        },
        CortexM4fFirmwareOptions {
            memory_map: uf2_map,
            bin_output_path: None,
            uf2_output_path: Some(parent_alias.clone()),
            uf2_family_id: Some(0x5511_4460),
        },
        CortexM4fFirmwareOptions {
            memory_map: uf2_map,
            bin_output_path: Some(scratch.dir.join("fw.bin")),
            uf2_output_path: Some(scratch.dir.join(".").join("fw.bin")),
            uf2_family_id: Some(0x5511_4460),
        },
    ] {
        let err =
            validate_firmware_options(NativeTarget::Thumbv7emNoneEabihf, &req_primary, &bad_fw)
                .expect_err("non-existent colliding output alias must fail closed");
        assert!(err.to_string().contains("collides"), "{err}");
        assert!(!err.to_string().as_bytes().contains(&0x60));
    }

    // 3. [F-265-04] Missing companion --bin-out or --uf2-out parent directory
    //    aborts during pre-rename staging and leaves zero newly created .elf,
    //    .bin, .uf2, or .bowfin-stage-*.tmp files in out_dir.
    let valid_4k_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
        data_bytes: &[0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80],
        ..SyntheticCortexM4fElfSpec::compliant_at_map(&uf2_map)
    });
    let clean_out_dir = scratch.dir.join("atomic_stage_probe");
    fs::create_dir(&clean_out_dir).unwrap();
    let primary_elf = clean_out_dir.join("partial.elf");
    let valid_bin = clean_out_dir.join("partial.bin");
    let missing_uf2 = clean_out_dir.join("missing_uf2_parent").join("fw.uf2");
    let missing_bin = clean_out_dir.join("missing_bin_parent").join("fw.bin");

    let uf2_parent_err = audit_and_write_linked_executable_with_firmware(
        NativeTarget::Thumbv7emNoneEabihf,
        false,
        false,
        &valid_4k_elf,
        &primary_elf,
        &CortexM4fFirmwareOptions {
            memory_map: uf2_map,
            bin_output_path: Some(valid_bin.clone()),
            uf2_output_path: Some(missing_uf2),
            uf2_family_id: Some(0x5511_4460),
        },
    )
    .expect_err("missing --uf2-out parent directory must fail closed");
    assert!(!uf2_parent_err.to_string().as_bytes().contains(&0x60));
    assert!(
        fs::read_dir(&clean_out_dir).unwrap().next().is_none(),
        "clean_out_dir must contain zero partial .elf/.bin or temp staging files after failed --uf2-out staging"
    );

    let bin_parent_err = audit_and_write_linked_executable_with_firmware(
        NativeTarget::Thumbv7emNoneEabihf,
        false,
        false,
        &valid_4k_elf,
        &primary_elf,
        &CortexM4fFirmwareOptions {
            memory_map: uf2_map,
            bin_output_path: Some(missing_bin),
            uf2_output_path: None,
            uf2_family_id: None,
        },
    )
    .expect_err("missing --bin-out parent directory must fail closed");
    assert!(!bin_parent_err.to_string().as_bytes().contains(&0x60));
    assert!(
        fs::read_dir(&clean_out_dir).unwrap().next().is_none(),
        "clean_out_dir must contain zero partial .elf or temp staging files after failed --bin-out staging"
    );
}

// Verify Target #3 Phase 4 Board Tie Flash and static-SRAM budget ceilings
// enforce max_flash_bytes (across both ELF load bytes and contiguous physical
// Flash LMA span) and max_sram_bytes (.data + .bss) in memory BEFORE writing
// any .elf, .bin, or .uf2 file to disk.
#[test]
fn cortex_m4f_phase4_driver_enforces_board_tie_flash_and_sram_budget_ceilings_atomically() {
    use super::super::abi::NativeTarget;
    use super::super::elf_arm_audit::tests::{
        build_synthetic_cortex_m4f_elf, SyntheticCortexM4fElfSpec,
    };
    use super::super::elf_arm_audit::{
        CortexM4fMemoryMap, CORTEX_M4F_SRAM_ORIGIN, CORTEX_M4F_SRAM_SIZE_BYTES,
    };
    use super::{
        audit_and_write_linked_executable_with_firmware_and_budgets,
        validate_firmware_options_and_budgets, CortexM4fFirmwareOptions, CortexM4fMemoryBudgets,
    };

    let scratch = ScratchWorkspace::new("phase4-budgets").expect("scratch");
    let uf2_map = CortexM4fMemoryMap {
        flash_origin: 0x0000_4000,
        flash_size: 507_904,
        sram_origin: CORTEX_M4F_SRAM_ORIGIN,
        sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
    };

    // 1. Out-of-range budget ceilings exceeding flash_size / sram_size or
    //    used on non-Cortex-M4F targets fail closed in option validation.
    let req_cm4f = NativeBuildRequest {
        mode: NativeOutputMode::Executable(NativeBackend::Llvm),
        output_path: scratch.dir.join("ok.elf"),
        llc_override: None,
        gcc_override: None,
    };
    let fw_opts = CortexM4fFirmwareOptions {
        memory_map: uf2_map,
        bin_output_path: Some(scratch.dir.join("ok.bin")),
        uf2_output_path: Some(scratch.dir.join("ok.uf2")),
        uf2_family_id: Some(0x5511_4460),
    };
    assert!(validate_firmware_options_and_budgets(
        NativeTarget::X86_64UnknownLinuxGnu,
        &req_cm4f,
        &CortexM4fFirmwareOptions::default(),
        CortexM4fMemoryBudgets {
            max_flash_bytes: Some(4096),
            max_sram_bytes: None,
        },
    )
    .is_err());
    assert!(validate_firmware_options_and_budgets(
        NativeTarget::Thumbv7emNoneEabihf,
        &req_cm4f,
        &fw_opts,
        CortexM4fMemoryBudgets {
            max_flash_bytes: Some(0),
            max_sram_bytes: None,
        },
    )
    .is_err());
    assert!(validate_firmware_options_and_budgets(
        NativeTarget::Thumbv7emNoneEabihf,
        &req_cm4f,
        &fw_opts,
        CortexM4fMemoryBudgets {
            max_flash_bytes: Some(600_000),
            max_sram_bytes: None,
        },
    )
    .is_err());
    assert!(validate_firmware_options_and_budgets(
        NativeTarget::Thumbv7emNoneEabihf,
        &req_cm4f,
        &fw_opts,
        CortexM4fMemoryBudgets {
            max_flash_bytes: None,
            max_sram_bytes: Some(300_000),
        },
    )
    .is_err());

    // 2. Zero-SRAM synthetic ELF at 0x00004000 passes with max_sram_bytes = Some(0)
    //    and generous max_flash_bytes = Some(4096), materializing .elf, .bin, and .uf2.
    let zero_sram_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
        data_bytes: &[],
        bss_size: 0,
        ..SyntheticCortexM4fElfSpec::compliant_at_map(&uf2_map)
    });
    let pass_summary = audit_and_write_linked_executable_with_firmware_and_budgets(
        NativeTarget::Thumbv7emNoneEabihf,
        false,
        false,
        &zero_sram_elf,
        &req_cm4f.output_path,
        &fw_opts,
        CortexM4fMemoryBudgets {
            max_flash_bytes: Some(4096),
            max_sram_bytes: Some(0),
        },
    )
    .expect("compliant zero-SRAM ELF within Flash ceiling should materialize");
    assert!(pass_summary.primary_output_path.is_file());
    assert!(pass_summary.bin_output_path.unwrap().is_file());
    assert!(pass_summary.uf2_output_path.unwrap().is_file());

    // 3. Exceeding max_flash_bytes fails closed BEFORE writing .elf, .bin, or .uf2.
    let tight_flash_dir = scratch.dir.join("tight_flash");
    fs::create_dir(&tight_flash_dir).unwrap();
    let flash_err = audit_and_write_linked_executable_with_firmware_and_budgets(
        NativeTarget::Thumbv7emNoneEabihf,
        false,
        false,
        &zero_sram_elf,
        &tight_flash_dir.join("fail.elf"),
        &CortexM4fFirmwareOptions {
            memory_map: uf2_map,
            bin_output_path: Some(tight_flash_dir.join("fail.bin")),
            uf2_output_path: Some(tight_flash_dir.join("fail.uf2")),
            uf2_family_id: Some(0x5511_4460),
        },
        CortexM4fMemoryBudgets {
            max_flash_bytes: Some(68),
            max_sram_bytes: Some(0),
        },
    )
    .expect_err("Flash footprint above max_flash_bytes must fail closed");
    assert!(
        flash_err.to_string().contains("max_flash_bytes")
            && !flash_err.to_string().contains('\x60'),
        "{flash_err}"
    );
    assert!(fs::read_dir(&tight_flash_dir).unwrap().next().is_none());

    // 4. Exceeding max_sram_bytes fails closed BEFORE writing .elf, .bin, or .uf2.
    let nonzero_sram_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
        data_bytes: &[1, 2, 3, 4, 5, 6, 7, 8],
        bss_size: 16,
        ..SyntheticCortexM4fElfSpec::compliant_at_map(&uf2_map)
    });
    let tight_sram_dir = scratch.dir.join("tight_sram");
    fs::create_dir(&tight_sram_dir).unwrap();
    let sram_err = audit_and_write_linked_executable_with_firmware_and_budgets(
        NativeTarget::Thumbv7emNoneEabihf,
        false,
        false,
        &nonzero_sram_elf,
        &tight_sram_dir.join("fail.elf"),
        &CortexM4fFirmwareOptions {
            memory_map: uf2_map,
            bin_output_path: Some(tight_sram_dir.join("fail.bin")),
            uf2_output_path: Some(tight_sram_dir.join("fail.uf2")),
            uf2_family_id: Some(0x5511_4460),
        },
        CortexM4fMemoryBudgets {
            max_flash_bytes: Some(4096),
            max_sram_bytes: Some(16),
        },
    )
    .expect_err("24-byte static SRAM above 16-byte max_sram_bytes must fail closed");
    assert!(
        sram_err.to_string().contains("max_sram_bytes") && !sram_err.to_string().contains('\x60'),
        "{sram_err}"
    );
    assert!(fs::read_dir(&tight_sram_dir).unwrap().next().is_none());
}

// Issue #267 regression: verify NativeBuildSession (EmitLlvmIr, EmitC17,
// Executable, SharedObject), CortexM4fFirmwareOptions (bin_output_path,
// uf2_output_path), and compile_cortex_m4f_qemu_semihosting_elf_with_map
// enforce ValidatedOutputPath across every row of ADVERSARIAL_OUTPUT_PATH_MATRIX
// before invoking external toolchains or staging temporary files.
#[test]
fn issue_267_driver_enforces_shared_adversarial_path_matrix_before_toolchain_or_staging() {
    use super::{
        admit_native_build_for_target, compile_cortex_m4f_qemu_semihosting_elf_with_map,
        CortexM4fFirmwareOptions, CortexM4fMemoryMap, NativeTarget, TargetEnvironment,
    };
    use crate::execution::{prepare_execution, AdmissionLimits};
    use crate::output_path::ADVERSARIAL_OUTPUT_PATH_MATRIX;

    let src = "// minimal ordinary module\ntype Pct = range 0..100;\nfunction entry_demo() -> Pct { return 42; }\n";
    let artifact = prepare_execution(src, AdmissionLimits::default()).unwrap();

    let scratch = ScratchWorkspace::new("issue267-driver-matrix").unwrap();
    let clean_out = scratch.dir.join("clean_out");
    fs::create_dir_all(&clean_out).unwrap();
    let poison_tool = scratch.dir.join("must_never_be_invoked_tool");

    for case in ADVERSARIAL_OUTPUT_PATH_MATRIX {
        let bad_out = case.candidate_under(&clean_out);

        // 1. Primary outputs across all NativeTarget descriptors and output modes.
        for target in NativeTarget::ALL {
            let modes: &[NativeOutputMode] =
                if target.environment() == TargetEnvironment::Freestanding {
                    &[
                        NativeOutputMode::EmitLlvmIr,
                        NativeOutputMode::EmitC17,
                        NativeOutputMode::Executable(NativeBackend::C),
                    ]
                } else {
                    &[
                        NativeOutputMode::EmitLlvmIr,
                        NativeOutputMode::EmitC17,
                        NativeOutputMode::Executable(NativeBackend::C),
                        NativeOutputMode::SharedObject(NativeBackend::C),
                    ]
                };
            for &mode in modes {
                let session =
                    admit_native_build_for_target(&artifact, "entry_demo", target).unwrap();
                let req = NativeBuildRequest {
                    mode,
                    output_path: bad_out.clone(),
                    llc_override: Some(poison_tool.clone()),
                    gcc_override: Some(poison_tool.clone()),
                };
                let err = session
                    .finish(&req)
                    .expect_err("adversarial primary output path must fail closed")
                    .to_string();
                assert!(
                    err.contains(case.expected_reason_substring),
                    "target={} mode={mode:?} case='{}': expected '{}' in '{err}'",
                    target.triple(),
                    case.id,
                    case.expected_reason_substring
                );
                assert!(!err.chars().any(char::is_control), "{err:?}");
                assert!(!err.as_bytes().contains(&0x60), "{err}");
                assert!(
                    fs::read_dir(&clean_out).unwrap().next().is_none(),
                    "clean_out must remain completely empty after rejected output path"
                );
            }
        }

        // 2. Cortex-M4F sidecar bin_output_path and uf2_output_path plus QEMU helper.
        let valid_elf = clean_out.join("valid_primary.elf");
        for (bad_bin, bad_uf2) in [(Some(bad_out.clone()), None), (None, Some(bad_out.clone()))] {
            let session = admit_native_build_for_target(
                &artifact,
                "entry_demo",
                NativeTarget::Thumbv7emNoneEabihf,
            )
            .unwrap();
            let req = NativeBuildRequest {
                mode: NativeOutputMode::Executable(NativeBackend::C),
                output_path: valid_elf.clone(),
                llc_override: Some(poison_tool.clone()),
                gcc_override: Some(poison_tool.clone()),
            };
            let fw = CortexM4fFirmwareOptions {
                memory_map: CortexM4fMemoryMap {
                    flash_origin: 0x0000_4000,
                    flash_size: 507_904,
                    ..CortexM4fMemoryMap::DEFAULT
                },
                bin_output_path: bad_bin,
                uf2_output_path: bad_uf2,
                uf2_family_id: None,
            };
            let err = session
                .finish_with_firmware(&req, &fw)
                .expect_err("adversarial firmware sidecar path must fail closed")
                .to_string();
            assert!(
                err.contains(case.expected_reason_substring),
                "sidecar case='{}': expected '{}' in '{err}'",
                case.id,
                case.expected_reason_substring
            );
            assert!(!err.chars().any(char::is_control), "{err:?}");
            assert!(!err.as_bytes().contains(&0x60), "{err}");
            assert!(fs::read_dir(&clean_out).unwrap().next().is_none());
        }

        let qemu_session = admit_native_build_for_target(
            &artifact,
            "entry_demo",
            NativeTarget::Thumbv7emNoneEabihf,
        )
        .unwrap();
        let qemu_req = NativeBuildRequest {
            mode: NativeOutputMode::Executable(NativeBackend::C),
            output_path: bad_out,
            llc_override: Some(poison_tool.clone()),
            gcc_override: Some(poison_tool.clone()),
        };
        let qemu_err = compile_cortex_m4f_qemu_semihosting_elf_with_map(
            qemu_session,
            NativeBackend::C,
            &qemu_req,
            &CortexM4fMemoryMap::DEFAULT,
        )
        .expect_err("adversarial QEMU ELF path must fail closed")
        .to_string();
        assert!(
            qemu_err.contains(case.expected_reason_substring),
            "{qemu_err}"
        );
        assert!(!qemu_err.as_bytes().contains(&0x60), "{qemu_err}");
        assert!(fs::read_dir(&clean_out).unwrap().next().is_none());
    }
}
