//! BED-038 Stage N2A-2 (`#152`) emitter, zero-`libc`, and 3-way differential
//! verification suite (Interpreter vs. Direct LLVM `-O0` vs. Restricted C17/GCC `-O0`).

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::execution::{
    execute, execution_observations, machine_steps, prepare_execution,
    prepare_execution_with_profile, reset_execution_observations, AdmissionLimits, CallTrace,
    CheckedExecutable, ErrorKind, ExecutionError, ExecutionLimits, ExecutionResult,
    ExecutionSession, TrustedEvent,
};
use crate::hir::{FunctionId, RangeTypeId, ResultTag};
use crate::trusted::{Grants, Scenario, Selection};

use super::abi::{
    encode_trusted_binding, reconstruct_trap_value, BowfinStatus, NativeTarget, ObjectFormat,
    TargetEnvironment, BOWFIN_ABI_V2_VERSION, NO_RANGE_ID, NO_SITE_ID,
};
use super::driver::{
    resolve_authentic_gcc as driver_resolve_gcc, resolve_authentic_gcc_for_target,
    resolve_pinned_llc,
};
use super::emit_c::{compute_reachable_blocks, emit_c17, sanitize_c_comment};
use super::emit_llvm::emit_llvm_ir;
use super::pe_audit::{audit_coff_object_bytes, audit_pe_coff_executable_bytes};
use super::plan::{CallSiteId, NativePlanV2, PlanOpV2, StopSiteId, TempId};
use super::tests::{prepare_example_executable, ELIGIBLE_EXAMPLE_SPECS, STAGE_N1_FIXTURE_SOURCE};
use super::validate::ValidatedNativePlanV2;
use super::{
    prepare_named_native_module_v2, prepare_named_native_module_v2_for_target, NativeEmitErrorV2,
    PreparedNativeModuleV2, BOWFIN_RT_V2_C, BOWFIN_RT_V2_H, BOWFIN_RT_V2_SENSOR_DEMO_C,
};

static SCRATCH_COUNTER: AtomicU64 = AtomicU64::new(0);

const FORBIDDEN_RAW_LIBC_IDENTIFIERS: &[&str] = &[
    "printf", "fprintf", "sprintf", "snprintf", "vprintf", "vfprintf", "puts", "fputs", "putchar",
    "fputc", "fwrite", "fread", "fopen", "fclose", "fflush", "write", "read", "open", "close",
    "malloc", "calloc", "realloc", "free", "memcpy", "memmove", "memset", "memcmp", "strlen",
    "strcmp", "strncmp", "strcpy", "strncpy", "abort", "exit", "_exit", "_Exit", "system",
    "getenv", "dlopen", "dlsym",
];

struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn new(prefix: &str) -> Self {
        let seq = SCRATCH_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = env::temp_dir().join(format!("bowfin-n2a2-{prefix}-{pid}-{seq}"));
        fs::create_dir_all(&dir).expect("create Stage N2A-2 scratch dir");
        Self { path: dir }
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .join("examples")
}

fn audit_llvm_ir_zero_libc_and_abi(ir: &str, plan: &NativePlanV2, label: &str) {
    let target = NativeTarget::from_triple(&plan.target_triple)
        .unwrap_or_else(|| panic!("{label}: unknown plan target triple {}", plan.target_triple));
    let expected_dl = target.llvm_datalayout();
    let expected_triple = target.triple();
    assert!(
        ir.contains(&format!("target datalayout = \"{expected_dl}\"")),
        "{label}: missing frozen LLVM datalayout for {expected_triple}"
    );
    assert!(
        ir.contains(&format!("target triple = \"{expected_triple}\"")),
        "{label}: missing frozen target triple {expected_triple}"
    );
    match (target.object_format(), target.environment()) {
        (ObjectFormat::Elf, TargetEnvironment::HostedOs) => {
            assert!(
                ir.contains("module asm \".section \\22.note.GNU-stack\\22,\\22\\22,@progbits\"")
                    && ir.contains("module asm \".previous\""),
                "{label}: missing .note.GNU-stack module asm directive on hosted ELF target"
            );
        }
        (ObjectFormat::Elf, TargetEnvironment::Freestanding) => {
            assert!(
                !ir.contains(".note.GNU-stack") && !ir.contains(".previous"),
                "{label}: freestanding ELF LLVM IR must omit hosted .note.GNU-stack and .previous directives"
            );
        }
        (ObjectFormat::PeCoff, TargetEnvironment::HostedOs)
        | (ObjectFormat::PeCoff, TargetEnvironment::Freestanding) => {
            assert!(
                !ir.contains(".note.GNU-stack") && !ir.contains(".previous"),
                "{label}: PE-COFF LLVM IR must omit ELF .note.GNU-stack and .previous directives"
            );
        }
    }
    assert!(
        !ir.contains("@llvm.memcpy")
            && !ir.contains("@llvm.memmove")
            && !ir.contains("@llvm.memset"),
        "{label}: emitted LLVM IR must not depend on llvm.mem* intrinsics"
    );
    assert!(
        !ir.contains("define i32 @main(") && !ir.contains("@main("),
        "{label}: emitted LLVM IR must not define or call OS main()"
    );

    for line in ir.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("declare ") {
            let at_pos = trimmed.find('@').expect("declare symbol @");
            let sym_rest = &trimmed[at_pos + 1..];
            let end_pos = sym_rest.find('(').expect("declare (");
            let sym = &sym_rest[..end_pos];
            assert!(
                sym.starts_with("bowfin_rt_v2_"),
                "{label}: unauthorized external declaration `@{sym}` in emitted LLVM IR"
            );
        }
        if let Some(idx) = trimmed.find("call ") {
            let after_call = &trimmed[idx..];
            if let Some(at_pos) = after_call.find('@') {
                let sym_rest = &after_call[at_pos + 1..];
                let end_pos = sym_rest.find('(').expect("call (");
                let sym = &sym_rest[..end_pos];
                assert!(
                    sym.starts_with("bowfin_rt_v2_") || sym.starts_with("bowfin_fn_"),
                    "{label}: unauthorized call target `@{sym}` in emitted LLVM IR"
                );
            }
        }
    }

    for res in &plan.results {
        let expected_res_ty = format!("%{} = type {{ i8, ", res.symbol);
        assert!(
            ir.contains(&expected_res_ty),
            "{label}: missing two-payload LLVM Result struct `{expected_res_ty}`"
        );
    }

    for func in &plan.functions {
        let expected_def = format!(
            "define i32 @{}(ptr %ctx, ptr %args, ptr %out_ret) nounwind {{",
            func.symbol
        );
        assert!(
            ir.contains(&expected_def),
            "{label}: missing uniform BowfinAbiV2 LLVM definition for `{}`",
            func.symbol
        );
    }
}

/// Strip C block comments and string literals before scanning identifier tokens
/// so Bowfin function/record names inside rodata string literals (e.g. `"open"`)
/// are not confused with C identifier tokens.
fn strip_c_comments_and_strings(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
            out.push(' ');
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                if bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            out.push_str("\"\"");
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

fn audit_c17_zero_libc_and_abi(c_src: &str, plan: &NativePlanV2, label: &str) {
    // Emitted Restricted C17 translation units must never contain raw Markdown
    // backticks anywhere in comments, string literals, or declarations.
    assert!(
        !c_src.contains('`'),
        "{label}: emitted Restricted C17 must not contain raw Markdown backticks"
    );
    let target = NativeTarget::from_triple(&plan.target_triple)
        .unwrap_or_else(|| panic!("{label}: unknown plan target triple {}", plan.target_triple));
    let expected_triple_banner = format!("Target Triple  : {}", target.triple());
    for banner_line in [
        "Generated by Bowfin Stage N2B-2a Restricted C17 Emitter (BED-038)",
        "ABI Version    : BowfinAbiV2 (v4)",
        expected_triple_banner.as_str(),
        "Runtime Header : \"bowfin_rt_v2.h\"",
        "Freestanding / zero-libc contract via bowfin_rt_v2_*",
    ] {
        assert!(
            c_src.contains(banner_line),
            "{label}: missing C17 header banner line `{banner_line}`"
        );
    }

    let sections = [
        "Section 1: Runtime Include & 128-Bit Integer Typedefs",
        "Section 2: Nominal Record Struct Definitions",
        "Section 3: Function ABI Structs & BowfinAbiV2 Prototypes",
        "Section 4: Function Definitions",
        "Section 5: Root Invocation Thunk & Static Rodata Metadata Tables",
    ];
    let mut prev_pos = 0usize;
    for sec in sections {
        let pos = c_src
            .find(sec)
            .unwrap_or_else(|| panic!("{label}: missing C17 section banner `{sec}`"));
        assert!(
            pos > prev_pos,
            "{label}: C17 section `{sec}` appeared out of order"
        );
        prev_pos = pos;
    }

    assert!(
        c_src.contains("#include \"bowfin_rt_v2.h\""),
        "{label}: missing #include \"bowfin_rt_v2.h\""
    );
    // Emitted C17 must route all 128-bit range math through bowfin_i128 in
    // bowfin_rt_v2.h with zero unguarded __int128 tokens in module source.
    assert!(
        !c_src.contains("__int128"),
        "{label}: emitted C17 must not contain raw unguarded __int128 tokens"
    );
    assert!(
        c_src.contains("_Static_assert(sizeof(bowfin_i128) == 16u"),
        "{label}: missing _Static_assert(sizeof(bowfin_i128) == 16u) in Section 1"
    );

    for line in c_src.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("#include") {
            assert_eq!(
                trimmed, "#include \"bowfin_rt_v2.h\"",
                "{label}: unauthorized #include `{trimmed}` in emitted Restricted C17"
            );
        }
    }

    for rec in &plan.records {
        let rec_header = format!("/* Bowfin record {} (RecordId({})) */", rec.name, rec.id.0);
        assert!(
            c_src.contains(&rec_header),
            "{label}: missing nominal record comment `{rec_header}`"
        );
        for field in &rec.fields {
            let field_tag = format!("int64_t f_{}; /* field {}:", field.decl_index, field.name);
            assert!(
                c_src.contains(&field_tag),
                "{label}: missing nominal field comment `{field_tag}`"
            );
        }
    }

    for res in &plan.results {
        for expected_res_item in [
            format!("typedef struct {} {{", res.symbol),
            format!(
                "_Static_assert(sizeof({}) == {}u",
                res.symbol, res.byte_size
            ),
            format!("_Static_assert(_Alignof({}) == {}u", res.symbol, res.align),
            format!(
                "_Static_assert(offsetof({}, ok_val) == {}u",
                res.symbol, res.ok_offset
            ),
            format!(
                "_Static_assert(offsetof({}, err_val) == {}u",
                res.symbol, res.err_offset
            ),
        ] {
            assert!(
                c_src.contains(&expected_res_item),
                "{label}: missing C17 Result struct or layout assertion `{expected_res_item}`"
            );
        }
    }

    let stripped = strip_c_comments_and_strings(c_src);
    let tokens: BTreeSet<&str> = stripped
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
        .filter(|tok| !tok.is_empty())
        .collect();

    for &forbidden in FORBIDDEN_RAW_LIBC_IDENTIFIERS {
        assert!(
            !tokens.contains(forbidden),
            "{label}: forbidden raw libc identifier `{forbidden}` present in emitted Restricted C17"
        );
    }
    assert!(
        !tokens.contains("main"),
        "{label}: emitted Restricted C17 must not define or reference OS main()"
    );

    for func in &plan.functions {
        let proto = format!(
            "BowfinStatus {}(\n    BowfinExecCtx *ctx,\n    const {} *args,\n    {} *out_ret\n)",
            func.symbol, func.args_symbol, func.ret_symbol
        );
        assert!(
            c_src.contains(&proto),
            "{label}: missing uniform BowfinAbiV2 C17 signature for `{}`",
            func.symbol
        );
        let fn_doc = format!("* Bowfin function: fn {}(", func.name);
        assert!(
            c_src.contains(&fn_doc) && c_src.contains("* BowfinAbiV2 contract:"),
            "{label}: missing Bowfin function / BowfinAbiV2 contract doc comment for `{}`",
            func.name
        );
        for p in &func.parameters {
            let param_doc = format!("/* param {}:", p.name);
            assert!(
                c_src.contains(&param_doc),
                "{label}: missing parameter comment `{param_doc}` in `{}`",
                func.name
            );
        }
        assert!(
            c_src.contains(&format!(
                "/* Basic block plan_bb_{} (MIR bb{}, function entry) */",
                func.entry_block.0, func.blocks[func.entry_block.0 as usize].mir_block.0
            )),
            "{label}: missing function-entry basic-block comment in `{}`",
            func.name
        );
    }
}

#[test]
fn runtime_adapter_sources_match_frozen_abi_v2_layout_and_status_codes() {
    // Verify `bowfin_rt_v2.h` includes ONLY ISO C17 freestanding headers.
    let includes: Vec<&str> = BOWFIN_RT_V2_H
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("#include"))
        .collect();
    assert_eq!(includes, vec!["#include <stddef.h>", "#include <stdint.h>"]);

    for expected_snippet in [
        "#define BOWFIN_ABI_V2_VERSION UINT32_C(4)",
        "BOWFIN_RET_KIND_RESULT = 4u",
        "BOWFIN_RET_KIND_RESOURCE = 5u",
        "_Static_assert(sizeof(BowfinResultMetaV2) == 32u",
        "_Static_assert(sizeof(BowfinTrustedInvocationMetaV2) == 32u",
        "_Static_assert(sizeof(BowfinModuleMetaV2) == 144u",
        "BOWFIN_STATUS_OK = 0u",
        "BOWFIN_STATUS_TRAP_RANGE = 1u",
        "BOWFIN_STATUS_TRAP_ARITH = 2u",
        "BOWFIN_STATUS_LIMIT_FUEL = 3u",
        "BOWFIN_STATUS_LIMIT_CALL_DEPTH = 4u",
        "BOWFIN_STATUS_LIMIT_EXPR_DEPTH = 5u",
        "BOWFIN_STATUS_LIMIT_STORAGE = 6u",
        "BOWFIN_STATUS_HOST_FAILURE = 7u",
        "BOWFIN_STATUS_INTERNAL_INTEGRITY = 8u",
        "_Static_assert(_Alignof(BowfinExecCtx) == 8u",
        "_Static_assert(sizeof(BowfinExecCtx) == 352u",
        "offsetof(BowfinExecCtx, fuel_remaining) == 0u",
        "offsetof(BowfinExecCtx, fuel_spent) == 8u",
        "offsetof(BowfinExecCtx, call_depth) == 16u",
        "offsetof(BowfinExecCtx, call_depth_limit) == 20u",
        "offsetof(BowfinExecCtx, expr_depth_limit) == 24u",
        "offsetof(BowfinExecCtx, stop_site_id) == 28u",
        "offsetof(BowfinExecCtx, trap_value_lo) == 32u",
        "offsetof(BowfinExecCtx, trap_value_hi) == 40u",
        "offsetof(BowfinExecCtx, trace_limit) == 48u",
        "offsetof(BowfinExecCtx, trace_len) == 52u",
        "offsetof(BowfinExecCtx, trace_truncated) == 56u",
        "offsetof(BowfinExecCtx, trace_pad) == 57u",
        "offsetof(BowfinExecCtx, trace_align_pad) == 60u",
        "offsetof(BowfinExecCtx, trace_call_sites) == 64u",
        "offsetof(BowfinExecCtx, cleanup_frame_head) == 320u",
        "offsetof(BowfinExecCtx, custody_table) == 328u",
        "offsetof(BowfinExecCtx, host_ops) == 336u",
        "offsetof(BowfinExecCtx, terminal_state_tag) == 344u",
        "offsetof(BowfinExecCtx, stop_subkind) == 348u",
        "#if defined(__SIZEOF_INT128__) && !defined(BOWFIN_FORCE_PORTABLE_I128)",
        "__extension__ typedef __int128 bowfin_i128;",
        "bowfin_i128_from_i64",
        "bowfin_i128_add",
        "bowfin_i128_sub",
        "bowfin_i128_cmp",
        "#elif INTPTR_MAX == INT32_MAX",
        "sizeof(BowfinExecCtx) == 344u",
        "offsetof(BowfinExecCtx, stop_subkind) == 336u",
        "sizeof(BowfinCleanupFrameV2) == 12u",
        "offsetof(BowfinRangeMetaV2, min_val) == 16u",
        "sizeof(BowfinFieldMetaV2) == 20u",
        "sizeof(BowfinRecordMetaV2) == 24u",
        "sizeof(BowfinFunctionMetaV2) == 12u",
        "sizeof(BowfinModuleMetaV2) == 112u",
    ] {
        assert!(
            BOWFIN_RT_V2_H.contains(expected_snippet),
            "bowfin_rt_v2.h missing frozen ABI assertion `{expected_snippet}`"
        );
    }
    assert!(BOWFIN_RT_V2_C.contains("bowfin_rt_v2_invoke_root"));
    assert!(BOWFIN_RT_V2_C.contains("bowfin_rt_v2_host_main"));
}

#[test]
fn emitters_consume_validated_plan_and_are_deterministic_across_all_4_n1_roots_and_38_examples() {
    let n1_exec = prepare_execution(STAGE_N1_FIXTURE_SOURCE, AdmissionLimits::default())
        .expect("prepare Stage N1 computational fixture");
    for root in ["compute", "trap", "short", "wide_trap"] {
        let prepared = prepare_named_native_module_v2(&n1_exec, root)
            .unwrap_or_else(|e| panic!("prepare Stage N1 `{root}`: {e}"));
        let validated = prepared.validated().expect("validate Stage N1 root");
        let ir_a = emit_llvm_ir(&validated).expect("emit_llvm_ir A");
        let ir_b = prepared
            .emit_llvm_ir()
            .expect("PreparedNativeModuleV2::emit_llvm_ir");
        assert_eq!(ir_a, ir_b, "non-deterministic LLVM IR on `{root}`");

        let c_a = emit_c17(&validated).expect("emit_c17 A");
        let c_b = prepared
            .emit_c17()
            .expect("PreparedNativeModuleV2::emit_c17");
        assert_eq!(c_a, c_b, "non-deterministic Restricted C17 on `{root}`");

        if root == "compute" {
            for expected_annotation in [
                "/* Pre-frame fuel debit (1 unit) & call-depth check for step",
                "/* Expression fuel debit (1 unit) & expr-depth check (depth=1,",
                "/* Checked range-literal trap guard:",
                "/* Checked 128-bit subtraction & range trap guard:",
            ] {
                assert!(
                    c_a.contains(expected_annotation),
                    "Stage N1 `compute` C17 missing inline annotation `{expected_annotation}`"
                );
            }
        }
        if root == "short" {
            assert!(
                c_a.contains("/* Short-circuit logical-and branch:")
                    || c_a.contains("/* Short-circuit logical-or branch:"),
                "Stage N1 `short` C17 missing short-circuit branch annotation"
            );
        }
    }

    let ex_dir = examples_dir();
    for &(file_name, direct_roots, driver_suffix, _) in ELIGIBLE_EXAMPLE_SPECS {
        let source = fs::read_to_string(ex_dir.join(file_name)).expect("read example");
        if !direct_roots.is_empty() {
            let exec = prepare_example_executable(file_name, &source, direct_roots);
            for &root in direct_roots {
                let prepared = prepare_named_native_module_v2(&exec, root).expect("prepare");
                let ir_1 = prepared.emit_llvm_ir().expect("emit llvm 1");
                let ir_2 = prepared.emit_llvm_ir().expect("emit llvm 2");
                assert_eq!(ir_1, ir_2);
                let c_1 = prepared.emit_c17().expect("emit c 1");
                let c_2 = prepared.emit_c17().expect("emit c 2");
                assert_eq!(c_1, c_2);
            }
        }

        let wrapped = format!("{source}\n{driver_suffix}\n");
        let exec = prepare_example_executable(file_name, &wrapped, &["__n2a_driver"]);
        let prepared =
            prepare_named_native_module_v2(&exec, "__n2a_driver").expect("prepare wrapped module");
        let ir_1 = prepared.emit_llvm_ir().expect("emit wrapped llvm 1");
        let ir_2 = prepared.emit_llvm_ir().expect("emit wrapped llvm 2");
        assert_eq!(ir_1, ir_2);
        let c_1 = prepared.emit_c17().expect("emit wrapped c 1");
        let c_2 = prepared.emit_c17().expect("emit wrapped c 2");
        assert_eq!(c_1, c_2);
    }
}

#[test]
fn negative_emitted_llvm_and_c17_contain_zero_raw_libc_references_across_entire_corpus() {
    let n1_exec = prepare_execution(STAGE_N1_FIXTURE_SOURCE, AdmissionLimits::default())
        .expect("prepare Stage N1 computational fixture");
    for root in ["compute", "trap", "short", "wide_trap"] {
        let prepared = prepare_named_native_module_v2(&n1_exec, root).expect("prepare");
        let ir = prepared.emit_llvm_ir().expect("emit llvm");
        let c_src = prepared.emit_c17().expect("emit c17");
        let label = format!("stage_n1::{root}");
        audit_llvm_ir_zero_libc_and_abi(&ir, prepared.plan(), &label);
        audit_c17_zero_libc_and_abi(&c_src, prepared.plan(), &label);
    }

    let ex_dir = examples_dir();
    for &(file_name, direct_roots, driver_suffix, _) in ELIGIBLE_EXAMPLE_SPECS {
        let source = fs::read_to_string(ex_dir.join(file_name)).expect("read example");
        if !direct_roots.is_empty() {
            let exec = prepare_example_executable(file_name, &source, direct_roots);
            for &root in direct_roots {
                let prepared = prepare_named_native_module_v2(&exec, root).expect("prepare");
                let ir = prepared.emit_llvm_ir().expect("emit llvm");
                let c_src = prepared.emit_c17().expect("emit c17");
                let label = format!("{file_name}::{root}");
                audit_llvm_ir_zero_libc_and_abi(&ir, prepared.plan(), &label);
                audit_c17_zero_libc_and_abi(&c_src, prepared.plan(), &label);
            }
        }

        let wrapped = format!("{source}\n{driver_suffix}\n");
        let exec = prepare_example_executable(file_name, &wrapped, &["__n2a_driver"]);
        let prepared =
            prepare_named_native_module_v2(&exec, "__n2a_driver").expect("prepare wrapped");
        let ir = prepared.emit_llvm_ir().expect("emit llvm");
        let c_src = prepared.emit_c17().expect("emit c17");
        let label = format!("{file_name}::__n2a_driver");
        audit_llvm_ir_zero_libc_and_abi(&ir, prepared.plan(), &label);
        audit_c17_zero_libc_and_abi(&c_src, prepared.plan(), &label);
    }
}

#[test]
fn negative_prepared_module_rejects_emission_if_underlying_plan_is_tampered() {
    let exec = prepare_execution(STAGE_N1_FIXTURE_SOURCE, AdmissionLimits::default()).unwrap();
    let mut prepared: PreparedNativeModuleV2<'_> =
        prepare_named_native_module_v2(&exec, "compute").unwrap();
    prepared.plan.abi_version = BOWFIN_ABI_V2_VERSION + 1;

    let Err(err_llvm @ NativeEmitErrorV2::Validate(_)) = prepared.emit_llvm_ir() else {
        panic!("tampered PreparedNativeModuleV2 must fail validation before LLVM emission");
    };
    assert!(err_llvm.to_string().contains("BowfinAbiV2 version"));

    let Err(err_c @ NativeEmitErrorV2::Validate(_)) = prepared.emit_c17() else {
        panic!("tampered PreparedNativeModuleV2 must fail validation before C17 emission");
    };
    assert!(err_c.to_string().contains("BowfinAbiV2 version"));
}

// ============================================================================
// Authentic Host Toolchain (`llc-18`/`llc` + `gcc`) & 3-Way Differential Suite
// ============================================================================

struct AuthenticToolchain {
    target: NativeTarget,
    llc: PathBuf,
    gcc: PathBuf,
    scratch: ScratchDir,
    rt_lean_obj: PathBuf,
    rt_sensor_main_obj: PathBuf,
    rt_sensor_demo_obj: PathBuf,
}

impl AuthenticToolchain {
    fn resolve_and_stage(label: &str) -> Self {
        let target = NativeTarget::host()
            .expect("AuthenticToolchain requires a supported Stage N2B-2 native host target");
        let llc = resolve_authentic_llc();
        let gcc = resolve_authentic_gcc_for_target(None, target).unwrap_or_else(|e| panic!("{e}"));
        let scratch = ScratchDir::new(label);

        let rt_h = scratch.path.join("bowfin_rt_v2.h");
        let rt_c = scratch.path.join("bowfin_rt_v2.c");
        let rt_sd_c = scratch.path.join("bowfin_rt_v2_sensor_demo.c");
        let rt_lean_obj = scratch.path.join("bowfin_rt_v2_lean.o");
        let rt_sensor_main_obj = scratch.path.join("bowfin_rt_v2_sensor_main.o");
        let rt_sensor_demo_obj = scratch.path.join("bowfin_rt_v2_sensor_demo.o");
        fs::write(&rt_h, BOWFIN_RT_V2_H).expect("stage bowfin_rt_v2.h");
        fs::write(&rt_c, BOWFIN_RT_V2_C).expect("stage bowfin_rt_v2.c");
        fs::write(&rt_sd_c, BOWFIN_RT_V2_SENSOR_DEMO_C).expect("stage bowfin_rt_v2_sensor_demo.c");

        let compile_rt_unit = |src: &Path, dst: &Path, extra: &[&str]| {
            let mut rt_cmd = Command::new(&gcc);
            rt_cmd.args(["-std=c17", "-O0", "-m64"]);
            if (target.object_format(), target.environment())
                == (ObjectFormat::Elf, TargetEnvironment::HostedOs)
            {
                rt_cmd.arg("-fPIC");
            }
            let out = rt_cmd
                .args(["-fno-strict-aliasing", "-I"])
                .arg(&scratch.path)
                .args(extra)
                .args(["-Wall", "-Wextra", "-Werror", "-c"])
                .arg(src)
                .arg("-o")
                .arg(dst)
                .output()
                .expect("compile runtime unit with authentic gcc");
            assert!(
                out.status.success(),
                "{} failed strict GCC C17 compile:\n{}",
                src.display(),
                String::from_utf8_lossy(&out.stderr)
            );
        };

        compile_rt_unit(&rt_c, &rt_lean_obj, &[]);
        compile_rt_unit(
            &rt_c,
            &rt_sensor_main_obj,
            &["-DBOWFIN_RT_V2_ENABLE_SENSOR_DEMO"],
        );
        compile_rt_unit(&rt_sd_c, &rt_sensor_demo_obj, &[]);

        Self {
            target,
            llc,
            gcc,
            scratch,
            rt_lean_obj,
            rt_sensor_main_obj,
            rt_sensor_demo_obj,
        }
    }

    // Lower and validate entry_name for this toolchain's active host NativeTarget.
    fn prepare_module<'a>(
        &self,
        executable: &'a CheckedExecutable,
        entry_name: &str,
    ) -> PreparedNativeModuleV2<'a> {
        prepare_named_native_module_v2_for_target(executable, entry_name, self.target)
            .expect("prepare host-targeted native module")
    }

    fn compile_both_backends(
        &self,
        prepared: &PreparedNativeModuleV2<'_>,
        stem: &str,
    ) -> (PathBuf, PathBuf) {
        assert_eq!(
            prepared.target(),
            self.target,
            "{stem}: prepared module target did not match AuthenticToolchain host target"
        );
        let ir = prepared.emit_llvm_ir().expect("emit Direct LLVM IR");
        let c_src = prepared.emit_c17().expect("emit Restricted C17");
        audit_llvm_ir_zero_libc_and_abi(&ir, prepared.plan(), stem);
        audit_c17_zero_libc_and_abi(&c_src, prepared.plan(), stem);

        let exe_suffix = self.target.executable_suffix();
        let ll_path = self.scratch.path.join(format!("{stem}.ll"));
        let llvm_obj = self.scratch.path.join(format!("{stem}.llvm.o"));
        let llvm_bin = self.scratch.path.join(format!("{stem}_llvm{exe_suffix}"));

        let c_path = self.scratch.path.join(format!("{stem}.c"));
        let c_obj = self.scratch.path.join(format!("{stem}.c.o"));
        let c_bin = self.scratch.path.join(format!("{stem}_c{exe_suffix}"));

        fs::write(&ll_path, &ir).expect("write .ll");
        fs::write(&c_path, &c_src).expect("write .c");

        // 1. Direct LLVM object emission via llc (zero Clang frontend).
        let mtriple_arg = format!("-mtriple={}", self.target.triple());
        let llc_out = Command::new(&self.llc)
            .arg("-O0")
            .arg(&mtriple_arg)
            .args([
                "-mcpu=x86-64",
                "-relocation-model=pic",
                "-code-model=small",
                "-filetype=obj",
            ])
            .arg(&ll_path)
            .arg("-o")
            .arg(&llvm_obj)
            .output()
            .expect("invoke authentic llc");
        assert!(
            llc_out.status.success(),
            "{stem} Direct LLVM llc failed:\n{}",
            String::from_utf8_lossy(&llc_out.stderr)
        );
        audit_compiled_object(
            &llvm_obj,
            self.target.object_format(),
            &format!("{stem}.llvm.o"),
        );

        // 2. Restricted C17 object emission via authentic gcc (omitting -fPIC on PeCoff).
        let mut gcc_c_cmd = Command::new(&self.gcc);
        gcc_c_cmd.args(["-std=c17", "-O0", "-m64"]);
        if (self.target.object_format(), self.target.environment())
            == (ObjectFormat::Elf, TargetEnvironment::HostedOs)
        {
            gcc_c_cmd.arg("-fPIC");
        }
        let gcc_c_out = gcc_c_cmd
            .args(["-fno-strict-aliasing", "-I"])
            .arg(&self.scratch.path)
            .args(["-Wall", "-Wextra", "-Werror", "-c"])
            .arg(&c_path)
            .arg("-o")
            .arg(&c_obj)
            .output()
            .expect("invoke authentic gcc -c");
        assert!(
            gcc_c_out.status.success(),
            "{stem} Restricted C17 gcc failed:\n{}",
            String::from_utf8_lossy(&gcc_c_out.stderr)
        );
        audit_compiled_object(&c_obj, self.target.object_format(), &format!("{stem}.c.o"));

        // 3. Hardened link for both executables (ELF RELRO/NOW/noexecstack vs PE-COFF static + NX/ASLR/HEVA).
        let link_flags: &[&str] = match (self.target.object_format(), self.target.environment()) {
            (ObjectFormat::Elf, TargetEnvironment::HostedOs) => {
                &["-m64", "-Wl,-z,relro,-z,now,-z,noexecstack"]
            }
            (ObjectFormat::PeCoff, TargetEnvironment::HostedOs) => &[
                "-m64",
                "-static",
                "-Wl,--nxcompat,--dynamicbase,--high-entropy-va",
            ],
            (ObjectFormat::Elf, TargetEnvironment::Freestanding)
            | (ObjectFormat::PeCoff, TargetEnvironment::Freestanding) => {
                panic!("AuthenticToolchain hosts only HostedOs targets")
            }
        };
        for (obj, bin, tag) in [
            (&llvm_obj, &llvm_bin, "llvm-link"),
            (&c_obj, &c_bin, "c17-link"),
        ] {
            let mut link_cmd = Command::new(&self.gcc);
            link_cmd.args(link_flags).arg(obj);
            if prepared.plan().trusted_profile.is_some() {
                link_cmd
                    .arg(&self.rt_sensor_main_obj)
                    .arg(&self.rt_sensor_demo_obj);
            } else {
                link_cmd.arg(&self.rt_lean_obj);
            }
            let link_out = link_cmd
                .arg("-o")
                .arg(bin)
                .output()
                .expect("link native executable");
            assert!(
                link_out.status.success(),
                "{stem} ({tag}) link failed:\n{}",
                String::from_utf8_lossy(&link_out.stderr)
            );
            if self.target.object_format() == ObjectFormat::PeCoff {
                let pe_bytes = fs::read(bin).expect("read linked PE32+ executable");
                let _ = audit_pe_coff_executable_bytes(&pe_bytes, &format!("{stem}:{tag}"))
                    .unwrap_or_else(|e| panic!("{e}"));
            }
        }

        (llvm_bin, c_bin)
    }
}

fn resolve_authentic_llc() -> PathBuf {
    resolve_pinned_llc(None).unwrap_or_else(|e| panic!("{e}"))
}

fn resolve_authentic_gcc() -> PathBuf {
    driver_resolve_gcc(None).unwrap_or_else(|e| panic!("{e}"))
}

// Dispatch object-level non-executable-stack and zero-raw-libc symbol auditing
// by target ObjectFormat (readelf + nm on Elf; pure-Rust COFF symbol auditor
// allowlisting bowfin_rt_v2_* and ___chkstk_ms on PeCoff).
fn audit_compiled_object(obj_path: &Path, object_format: ObjectFormat, label: &str) {
    match object_format {
        ObjectFormat::Elf => audit_compiled_object_elf(obj_path, label),
        ObjectFormat::PeCoff => {
            let obj_bytes = fs::read(obj_path)
                .unwrap_or_else(|e| panic!("{label}: unable to read COFF object: {e}"));
            let _ = audit_coff_object_bytes(&obj_bytes, label).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}

/// Audit compiled `.llvm.o` and `.c.o` ELF objects directly to verify:
/// 1. `.note.GNU-stack` section is present and has NO executable (`X`) flag.
/// 2. Every undefined external symbol (`nm -u`) belongs strictly to
///    `bowfin_rt_v2_*` (or `_GLOBAL_OFFSET_TABLE_`), proving zero implicit
///    `memcpy`/`memset` or raw `libc` references even at the ELF object level.
fn audit_compiled_object_elf(obj_path: &Path, label: &str) {
    let readelf = Command::new("readelf")
        .arg("-SW")
        .arg(obj_path)
        .output()
        .expect("invoke readelf -SW for ELF stack audit");
    assert!(readelf.status.success(), "{label}: readelf -SW failed");
    let text = String::from_utf8_lossy(&readelf.stdout);
    let stack_line = text
        .lines()
        .find(|l| l.contains(".note.GNU-stack"))
        .unwrap_or_else(|| panic!("{label}: missing .note.GNU-stack ELF section:\n{text}"));
    assert!(
        !stack_line.contains(" X") && !stack_line.contains("WX") && !stack_line.contains("AX"),
        "{label}: .note.GNU-stack must not carry executable flag: `{stack_line}`"
    );

    let nm = Command::new("nm")
        .arg("-u")
        .arg(obj_path)
        .output()
        .expect("invoke nm -u for ELF symbol audit");
    assert!(nm.status.success(), "{label}: nm -u failed");
    let text = String::from_utf8_lossy(&nm.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let sym = trimmed.split_whitespace().last().unwrap_or("");
        assert!(
            sym.starts_with("bowfin_rt_v2_")
                || sym == "_GLOBAL_OFFSET_TABLE_"
                || sym == "__stack_chk_fail"
                || sym == "__stack_chk_fail_local",
            "{label}: unauthorized undefined ELF symbol `{sym}` in generated object"
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NativeReceipt {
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
    cli_exit_code: i32,
    cli_stdout: String,
    cli_stderr: String,
}

fn encode_reference_trusted_event(
    executable: &CheckedExecutable,
    event: TrustedEvent,
) -> (u32, u64, u32) {
    let approved = executable
        .trusted
        .as_ref()
        .expect("approved trusted profile");
    match event {
        TrustedEvent::Attempt(inv, op_id) => {
            let op = approved.catalog.operation(op_id).expect("catalog op");
            (0, inv, encode_trusted_binding(op.binding))
        }
        TrustedEvent::Received(inv, tag) => (1, inv, u32::from(tag)),
        TrustedEvent::Published(inv, tag) => (2, inv, if tag == ResultTag::Ok { 0 } else { 1 }),
        TrustedEvent::ReleaseAttempt(id, op_id) => {
            let op = approved.catalog.operation(op_id).expect("release op");
            (3, id, encode_trusted_binding(op.binding))
        }
        TrustedEvent::ReleaseComplete(id) => (4, id, 0),
        TrustedEvent::ReleaseFailure(id) => (5, id, 0),
        TrustedEvent::FinishPrefix(inv, units) => (6, inv, u32::from(units)),
        TrustedEvent::FinishProtected(inv, tag) => {
            (7, inv, if tag == ResultTag::Ok { 0 } else { 1 })
        }
    }
}

struct ReferenceSessionOutcome {
    result: Result<ExecutionResult, ExecutionError>,
    live_sensors: u32,
    audit_events: Vec<(u32, u64, u32)>,
}

fn execute_reference_with_optional_session(
    executable: &CheckedExecutable,
    entry: FunctionId,
    limits: ExecutionLimits,
) -> ReferenceSessionOutcome {
    if executable.trusted.is_some() {
        let mut session = ExecutionSession::new(executable, entry, limits)
            .expect("create reference ExecutionSession");
        let result = match session.advance() {
            Ok(v) => Ok(v.clone()),
            Err(e) => Err(e.clone()),
        };
        let live_sensors = session.live_sensors() as u32;
        let audit_events = session
            .events()
            .iter()
            .copied()
            .map(|ev| encode_reference_trusted_event(executable, ev))
            .collect();
        ReferenceSessionOutcome {
            result,
            live_sensors,
            audit_events,
        }
    } else {
        ReferenceSessionOutcome {
            result: execute(executable, entry, limits),
            live_sensors: 0,
            audit_events: Vec::new(),
        }
    }
}

fn run_native_binary_with_zero_interpreter_proof(
    bin: &Path,
    limits: ExecutionLimits,
    engine_label: &str,
) -> NativeReceipt {
    let limit_args = [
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

    // 1. Run structured --machine-receipt invocation while proving interpreter counters == 0.
    reset_execution_observations();
    let receipt_out = Command::new(bin)
        .arg("--machine-receipt")
        .args(&limit_args)
        .output()
        .unwrap_or_else(|e| panic!("{engine_label}: spawn receipt run failed: {e}"));
    assert_eq!(
        machine_steps(),
        0,
        "{engine_label}: interpreter machine_steps() must stay 0 during native execution"
    );
    assert_eq!(
        execution_observations(),
        (0, 0),
        "{engine_label}: interpreter (ENTRY_CHECKS, MACHINE_STARTS) must stay (0, 0) during native execution"
    );

    // 2. Run normal user-facing CLI invocation while proving interpreter counters == 0.
    reset_execution_observations();
    let cli_out = Command::new(bin)
        .args(&limit_args)
        .output()
        .unwrap_or_else(|e| panic!("{engine_label}: spawn CLI run failed: {e}"));
    assert_eq!(
        machine_steps(),
        0,
        "{engine_label}: interpreter machine_steps() must stay 0 during native CLI execution"
    );
    assert_eq!(
        execution_observations(),
        (0, 0),
        "{engine_label}: interpreter (ENTRY_CHECKS, MACHINE_STARTS) must stay (0, 0) during native CLI execution"
    );

    let receipt_text = String::from_utf8(receipt_out.stdout).expect("utf8 receipt stdout");
    let (header_part, rendered_with_nl) = receipt_text
        .split_once("\n---RENDERED---\n")
        .unwrap_or_else(|| panic!("{engine_label}: malformed receipt:\n{receipt_text}"));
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
            other => panic!("unexpected receipt key `{other}`"),
        }
    }

    let cli_exit_code = cli_out.status.code().expect("process exit code");
    let receipt_proc_code = receipt_out.status.code().expect("receipt exit code");
    assert_eq!(cli_exit_code, receipt_proc_code);

    NativeReceipt {
        status: status.unwrap(),
        exit_code: exit_code.unwrap(),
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
        cli_exit_code,
        cli_stdout: String::from_utf8(cli_out.stdout).unwrap(),
        cli_stderr: String::from_utf8(cli_out.stderr).unwrap(),
    }
}

// Execute Interpreter, Direct LLVM (-O0), and Restricted C17/GCC (-O0) on
// identical (executable, entry, limits) and assert exact 3-way parity across
// status codes, values, 128-bit trap witnesses, spans, call traces, fuel
// accounting, retained Sensor custody counts, audit event streams, and
// render.rs output bytes. Returns fuel_spent observed by BowfinExecCtx.
pub(super) fn assert_three_way_run(
    executable: &CheckedExecutable,
    plan: &NativePlanV2,
    entry: FunctionId,
    llvm_bin: &Path,
    c_bin: &Path,
    limits: ExecutionLimits,
    case_label: &str,
) -> u64 {
    // 1. Run Reference Interpreter and confirm its step counter actually advances.
    reset_execution_observations();
    let ref_out = execute_reference_with_optional_session(executable, entry, limits);
    let interp_res = ref_out.result;
    let expected_live_sensors = ref_out.live_sensors;
    let expected_audit_events = ref_out.audit_events;
    let interp_task_steps = machine_steps();
    let (entry_checks, machine_starts) = execution_observations();
    assert_eq!(
        (entry_checks, machine_starts),
        (1, 1),
        "{case_label}: reference interpreter must record (1, 1) start observation"
    );
    assert!(
        interp_task_steps > 0 || interp_res.is_err(),
        "{case_label}: reference interpreter executed"
    );

    // 2. Run Direct LLVM (-O0) and Restricted C17/GCC (-O0), proving
    // interpreter counters stay (0, 0) and 0 during both native executions.
    let llvm_rec = run_native_binary_with_zero_interpreter_proof(
        llvm_bin,
        limits,
        &format!("{case_label} [Direct LLVM -O0]"),
    );
    let c_rec = run_native_binary_with_zero_interpreter_proof(
        c_bin,
        limits,
        &format!("{case_label} [Restricted C17 -O0]"),
    );

    // 3. Direct LLVM (-O0) and Restricted C17/GCC (-O0) receipts must be 100% identical!
    assert_eq!(
        llvm_rec, c_rec,
        "{case_label}: Direct LLVM (-O0) and Restricted C17 (-O0) diverged"
    );
    assert_eq!(
        llvm_rec.call_depth, 0,
        "{case_label}: native call_depth must return to 0 after completion or unwind"
    );
    if executable.trusted.is_none() {
        assert!(
            llvm_rec.n2b_zeroed,
            "{case_label}: Stage N2B custody slots in BowfinExecCtx must remain zeroed on untrusted modules"
        );
        assert_eq!(llvm_rec.live_sensors, 0);
        assert_eq!(llvm_rec.entries_high_water, 0);
        assert!(llvm_rec.audit_events.is_empty());
    } else {
        assert!(
            !llvm_rec.n2b_zeroed,
            "{case_label}: Stage N2B-2a trusted modules bind custody_table and host_ops on BowfinExecCtx"
        );
        assert_eq!(
            llvm_rec.live_sensors, expected_live_sensors,
            "{case_label}: retained live_sensors count diverged from reference ExecutionSession"
        );
        assert!(
            !llvm_rec.audit_truncated,
            "{case_label}: native audit buffer truncated unexpectedly"
        );
        assert_eq!(
            llvm_rec.audit_events, expected_audit_events,
            "{case_label}: native custody audit event stream diverged from reference ExecutionSession"
        );
    }
    assert_eq!(
        llvm_rec.fuel_remaining + llvm_rec.fuel_spent,
        limits.steps,
        "{case_label}: fuel conservation violated"
    );
    assert_eq!(llvm_rec.trace_call_sites.len(), llvm_rec.trace_len as usize);

    // 4. Compare native receipt and rendered CLI streams against Reference Interpreter.
    match &interp_res {
        Ok(exec_val) => {
            assert_eq!(
                llvm_rec.status,
                BowfinStatus::Ok.code(),
                "{case_label}: interpreter succeeded ({exec_val:?}) but native stopped with status={} ({})",
                llvm_rec.status,
                llvm_rec.rendered
            );
            assert_eq!(llvm_rec.stop_site_id, NO_SITE_ID);
            assert_eq!(llvm_rec.trace_len, 0);
            assert!(!llvm_rec.trace_truncated);

            match executable.render_result(exec_val, limits.rendered_output) {
                Ok(expected_text) => {
                    assert_eq!(llvm_rec.exit_code, 0);
                    assert_eq!(llvm_rec.cli_exit_code, 0);
                    assert_eq!(llvm_rec.rendered, expected_text, "{case_label}");
                    assert_eq!(
                        llvm_rec.cli_stdout,
                        format!("{expected_text}\n"),
                        "{case_label}: CLI stdout mismatch"
                    );
                    assert_eq!(
                        llvm_rec.cli_stderr, "",
                        "{case_label}: CLI stderr non-empty"
                    );
                }
                Err(render_err) => {
                    let expected_err = executable
                        .render_error(&render_err, limits.rendered_output)
                        .unwrap_or_else(|_| {
                            "error: diagnostic rendering allowance exhausted [truncated]".to_owned()
                        });
                    assert_eq!(llvm_rec.exit_code, 1);
                    assert_eq!(llvm_rec.cli_exit_code, 1);
                    assert_eq!(llvm_rec.rendered, expected_err, "{case_label}");
                    assert_eq!(llvm_rec.cli_stdout, "");
                    assert_eq!(llvm_rec.cli_stderr, format!("{expected_err}\n"));
                }
            }
        }
        Err(interp_err) => {
            let expected_exit = if matches!(interp_err.kind, ErrorKind::Host(_)) {
                2
            } else {
                1
            };
            assert_eq!(llvm_rec.exit_code, expected_exit);
            assert_eq!(llvm_rec.cli_exit_code, expected_exit);
            assert_eq!(llvm_rec.cli_stdout, "");

            let expected_status = match &interp_err.kind {
                ErrorKind::RangeTrap { .. } => BowfinStatus::TrapRange,
                ErrorKind::ConfiguredLimit("steps") => BowfinStatus::LimitFuel,
                ErrorKind::ConfiguredLimit("call depth") => BowfinStatus::LimitCallDepth,
                ErrorKind::ConfiguredLimit("expression depth") => BowfinStatus::LimitExprDepth,
                ErrorKind::ConfiguredLimit("live Sensor count") => BowfinStatus::LimitStorage,
                ErrorKind::Host(_) => BowfinStatus::HostFailure,
                other => panic!("{case_label}: unexpected interpreter ErrorKind `{other:?}`"),
            };
            assert_eq!(
                llvm_rec.status,
                expected_status.code(),
                "{case_label}: BowfinStatus mismatch vs interpreter `{interp_err:?}`"
            );

            // Verify stop-site descriptor coordinates (origin, expression, range_id).
            let site = plan
                .stop_sites
                .get(llvm_rec.stop_site_id as usize)
                .unwrap_or_else(|| panic!("{case_label}: invalid stop_site_id"));
            assert_eq!(
                (site.op_line as usize, site.op_col as usize),
                (interp_err.origin.line, interp_err.origin.column),
                "{case_label}: stop-site operation span mismatch"
            );
            match interp_err.expression {
                Some(expr_span) => {
                    assert_eq!(site.has_expr, 1, "{case_label}: expected has_expr == 1");
                    assert_eq!(
                        (site.expr_line as usize, site.expr_col as usize),
                        (expr_span.line, expr_span.column),
                        "{case_label}: stop-site expression span mismatch"
                    );
                }
                None => {
                    assert_eq!(site.has_expr, 0, "{case_label}: expected has_expr == 0");
                }
            }

            if let ErrorKind::RangeTrap { ty, computed, .. } = interp_err.kind {
                assert_eq!(
                    site.range_id as usize, ty.0,
                    "{case_label}: RangeTrap RangeTypeId mismatch"
                );
                let native_computed =
                    reconstruct_trap_value(llvm_rec.trap_value_lo, llvm_rec.trap_value_hi);
                assert_eq!(
                    native_computed, computed,
                    "{case_label}: 128-bit RangeTrap witness mismatch"
                );
            } else {
                assert_eq!(site.range_id, NO_RANGE_ID);
            }

            // Verify innermost-first call trace and truncation bit.
            let native_trace: Vec<(FunctionId, usize, usize)> = llvm_rec
                .trace_call_sites
                .iter()
                .map(|&cs_id| {
                    let row = &plan.call_sites[cs_id as usize];
                    (
                        FunctionId(row.callee_function_id as usize),
                        row.call_line as usize,
                        row.call_col as usize,
                    )
                })
                .collect();
            let interp_trace: Vec<(FunctionId, usize, usize)> = interp_err
                .trace
                .iter()
                .map(|t: &CallTrace| (t.function, t.call_site.line, t.call_site.column))
                .collect();
            assert_eq!(
                native_trace, interp_trace,
                "{case_label}: call trace mismatch"
            );
            assert_eq!(
                llvm_rec.trace_truncated, interp_err.trace_truncated,
                "{case_label}: trace_truncated mismatch"
            );

            // Verify byte-for-byte identical diagnostic rendering (including bounded fallback).
            let expected_err_text = executable
                .render_error(interp_err, limits.rendered_output)
                .expect("render::error within valid rendered_output limit");
            assert_eq!(
                llvm_rec.rendered, expected_err_text,
                "{case_label}: rendered diagnostic mismatch"
            );
            assert_eq!(
                llvm_rec.cli_stderr,
                format!("{expected_err_text}\n"),
                "{case_label}: CLI stderr mismatch"
            );
        }
    }

    llvm_rec.fuel_spent
}

fn verify_root_default_exact_and_n_minus_1_fuel(
    tc: &AuthenticToolchain,
    executable: &CheckedExecutable,
    root_name: &str,
    stem: &str,
) -> u64 {
    let entry_id = executable.entry(root_name).expect("entry FunctionId");
    let prepared = tc.prepare_module(executable, root_name);
    let (llvm_bin, c_bin) = tc.compile_both_backends(&prepared, stem);

    let default_limits = ExecutionLimits::default();
    let exact_fuel = assert_three_way_run(
        executable,
        prepared.plan(),
        entry_id,
        &llvm_bin,
        &c_bin,
        default_limits,
        &format!("{stem}@default"),
    );
    assert!(
        exact_fuel >= 2,
        "{stem}: every Bowfin root charges >= 2 fuel (entry + terminator)"
    );

    // Exact (`N`) logical fuel must NOT trigger fuel exhaustion.
    let exact_limits = ExecutionLimits {
        steps: exact_fuel,
        ..default_limits
    };
    let spent_at_exact = assert_three_way_run(
        executable,
        prepared.plan(),
        entry_id,
        &llvm_bin,
        &c_bin,
        exact_limits,
        &format!("{stem}@exact_fuel({exact_fuel})"),
    );
    assert_eq!(spent_at_exact, exact_fuel);

    // `N - 1` logical fuel MUST trigger `ConfiguredLimit("steps")` / `LimitFuel` identically.
    let minus_one_limits = ExecutionLimits {
        steps: exact_fuel - 1,
        ..default_limits
    };
    let interp_minus_one =
        execute_reference_with_optional_session(executable, entry_id, minus_one_limits).result;
    assert!(
        matches!(
            interp_minus_one,
            Err(ExecutionError {
                kind: ErrorKind::ConfiguredLimit("steps"),
                ..
            })
        ),
        "{stem}: steps = {} (`N - 1`) must exhaust logical fuel in interpreter",
        exact_fuel - 1
    );
    let spent_minus_one = assert_three_way_run(
        executable,
        prepared.plan(),
        entry_id,
        &llvm_bin,
        &c_bin,
        minus_one_limits,
        &format!("{stem}@n_minus_1_fuel({})", exact_fuel - 1),
    );
    assert_eq!(spent_minus_one, exact_fuel - 1);

    // `steps = 1` boundary: root entry preflight consumes 1 fuel, then first statement/terminator stops.
    let step_one_limits = ExecutionLimits {
        steps: 1,
        ..default_limits
    };
    let spent_one = assert_three_way_run(
        executable,
        prepared.plan(),
        entry_id,
        &llvm_bin,
        &c_bin,
        step_one_limits,
        &format!("{stem}@steps_1"),
    );
    assert_eq!(spent_one, 1);

    exact_fuel
}

#[test]
#[ignore = "requires authentic llc (BOWFIN_LLC / llc-18 / llc) and gcc (BOWFIN_GCC / gcc); run with --ignored"]
fn three_way_stage_n1_fixture_all_four_roots_default_exact_and_n_minus_1_fuel() {
    let tc = AuthenticToolchain::resolve_and_stage("n1-roots");
    let executable = prepare_execution(STAGE_N1_FIXTURE_SOURCE, AdmissionLimits::default())
        .expect("prepare Stage N1 computational fixture");

    for root in ["compute", "trap", "short", "wide_trap"] {
        let fuel = verify_root_default_exact_and_n_minus_1_fuel(
            &tc,
            &executable,
            root,
            &format!("n1_{root}"),
        );
        // Sanity check expected primary outcomes at default limits.
        let outcome = execute(
            &executable,
            executable.entry(root).unwrap(),
            ExecutionLimits::default(),
        );
        match root {
            "compute" => {
                assert_eq!(
                    executable.render_result(&outcome.unwrap(), 4096).unwrap(),
                    "State { x: Word(140), left: Steps(0) }"
                );
                assert!(fuel > 20);
            }
            "short" => {
                assert_eq!(
                    executable.render_result(&outcome.unwrap(), 4096).unwrap(),
                    "Bool(false)"
                );
            }
            "trap" => {
                let err = outcome.unwrap_err();
                assert_eq!(
                    err.kind,
                    ErrorKind::RangeTrap {
                        ty: RangeTypeId(0),
                        min: 0,
                        max: 1000,
                        computed: 1002,
                    }
                );
            }
            "wide_trap" => {
                let err = outcome.unwrap_err();
                assert_eq!(
                    err.kind,
                    ErrorKind::RangeTrap {
                        ty: RangeTypeId(2),
                        min: i64::MIN,
                        max: i64::MAX,
                        computed: i128::from(i64::MIN) - 1,
                    }
                );
            }
            _ => unreachable!(),
        }
    }
}

#[test]
#[ignore = "requires authentic llc (BOWFIN_LLC / llc-18 / llc) and gcc (BOWFIN_GCC / gcc); run with --ignored"]
fn three_way_all_38_eligible_examples_default_exact_and_n_minus_1_fuel() {
    let tc = AuthenticToolchain::resolve_and_stage("examples-38");
    let ex_dir = examples_dir();
    assert_eq!(ELIGIBLE_EXAMPLE_SPECS.len(), 38);

    let mut verified_programs = 0usize;
    for (idx, &(file_name, direct_roots, driver_suffix, _)) in
        ELIGIBLE_EXAMPLE_SPECS.iter().enumerate()
    {
        let source = fs::read_to_string(ex_dir.join(file_name)).expect("read example");
        let safe_stem = file_name.trim_end_matches(".bow");

        if !direct_roots.is_empty() {
            let direct_exec = prepare_example_executable(file_name, &source, direct_roots);
            for &root in direct_roots {
                verify_root_default_exact_and_n_minus_1_fuel(
                    &tc,
                    &direct_exec,
                    root,
                    &format!("ex_{idx}_{safe_stem}_direct_{root}"),
                );
                verified_programs += 1;
            }
        }

        let wrapped = format!("{source}\n{driver_suffix}\n");
        let wrapped_exec = prepare_example_executable(file_name, &wrapped, &["__n2a_driver"]);
        verify_root_default_exact_and_n_minus_1_fuel(
            &tc,
            &wrapped_exec,
            "__n2a_driver",
            &format!("ex_{idx}_{safe_stem}_driver"),
        );
        verified_programs += 1;
    }

    // 18 direct 0-arg roots across 12 example files + 38 full-closure drivers = 56 distinct native roots.
    assert_eq!(verified_programs, 56);
}

#[test]
#[ignore = "requires authentic llc (BOWFIN_LLC / llc-18 / llc) and gcc (BOWFIN_GCC / gcc); run with --ignored"]
fn three_way_call_depth_and_trace_truncation_exact_and_n_minus_1_boundaries() {
    let tc = AuthenticToolchain::resolve_and_stage("call-depth");
    let valid_source = r#"
type Depth = range 0..32;

fn mk(v: Depth) -> Depth {
    return v;
}

fn touch_void(v: &mut Depth) {
    *v = *v - 0;
}

fn dive(rem: Depth, sink: &mut Depth) -> Depth {
    if rem == 0 {
        let done = *sink;
        touch_void(sink);
        return done;
    }
    *sink = *sink - -1;
    return dive(rem - 1, sink);
}

fn root_dive() -> Depth {
    let mut acc = mk(0);
    return dive(5, &mut acc);
}

fn root_void_call() {
    let mut d = mk(0);
    touch_void(&mut d);
}
"#;
    let executable =
        prepare_execution(valid_source, AdmissionLimits::default()).expect("compile call-depth");

    // `root_dive` (depth 1) -> `dive(5)` (2) -> `dive(4)` (3) -> `dive(3)` (4) ->
    // `dive(2)` (5) -> `dive(1)` (6) -> `dive(0)` (7) -> `touch_void` (8).
    // Exact required `call_depth` is `8`!
    let dive_entry = executable.entry("root_dive").unwrap();
    let dive_prep = tc.prepare_module(&executable, "root_dive");
    let (dive_llvm, dive_c) = tc.compile_both_backends(&dive_prep, "call_depth_dive");

    let defaults = ExecutionLimits::default();
    assert_three_way_run(
        &executable,
        dive_prep.plan(),
        dive_entry,
        &dive_llvm,
        &dive_c,
        ExecutionLimits {
            call_depth: 8,
            ..defaults
        },
        "call_depth@exact_8",
    );
    assert!(execute(
        &executable,
        dive_entry,
        ExecutionLimits {
            call_depth: 8,
            ..defaults
        }
    )
    .is_ok());

    // `call_depth = 7` (`D - 1`) fails on `touch_void(sink)` (`Statement::CallNoValue`, `expression: None`)
    // with 7 active caller frames on the call stack!
    let lim_7_full_trace = ExecutionLimits {
        call_depth: 7,
        trace_depth: 16,
        ..defaults
    };
    let err_7 = execute(&executable, dive_entry, lim_7_full_trace).unwrap_err();
    assert_eq!(err_7.kind, ErrorKind::ConfiguredLimit("call depth"));
    assert_eq!(err_7.expression, None);
    assert_eq!(err_7.trace.len(), 7);
    assert!(!err_7.trace_truncated);
    assert_three_way_run(
        &executable,
        dive_prep.plan(),
        dive_entry,
        &dive_llvm,
        &dive_c,
        lim_7_full_trace,
        "call_depth@d_minus_1_7_full_trace",
    );

    // `call_depth = 7` with `trace_depth = 3` truncates to the 3 innermost frames!
    let lim_7_trunc_3 = ExecutionLimits {
        call_depth: 7,
        trace_depth: 3,
        ..defaults
    };
    let err_trunc = execute(&executable, dive_entry, lim_7_trunc_3).unwrap_err();
    assert_eq!(err_trunc.trace.len(), 3);
    assert!(err_trunc.trace_truncated);
    assert_three_way_run(
        &executable,
        dive_prep.plan(),
        dive_entry,
        &dive_llvm,
        &dive_c,
        lim_7_trunc_3,
        "call_depth@d_minus_1_7_trunc_3",
    );

    // `call_depth = 6` fails on `dive(rem - 1, sink)` (`ExprKind::Call`, `expression: Some(...)`)!
    let lim_6 = ExecutionLimits {
        call_depth: 6,
        trace_depth: 4,
        ..defaults
    };
    let err_6 = execute(&executable, dive_entry, lim_6).unwrap_err();
    assert_eq!(err_6.kind, ErrorKind::ConfiguredLimit("call depth"));
    assert!(err_6.expression.is_some());
    assert_three_way_run(
        &executable,
        dive_prep.plan(),
        dive_entry,
        &dive_llvm,
        &dive_c,
        lim_6,
        "call_depth@expr_call_6_trunc_4",
    );

    // `call_depth = 1` boundary on both `root_dive` (`ExprKind::Call` to `mk(0)`)
    // and `root_void_call` (`Statement::CallNoValue` when `call_depth = 1` after `mk` vs at `mk`).
    assert_three_way_run(
        &executable,
        dive_prep.plan(),
        dive_entry,
        &dive_llvm,
        &dive_c,
        ExecutionLimits {
            call_depth: 1,
            ..defaults
        },
        "call_depth@1_on_mk",
    );

    let void_entry = executable.entry("root_void_call").unwrap();
    let void_prep = tc.prepare_module(&executable, "root_void_call");
    let (void_llvm, void_c) = tc.compile_both_backends(&void_prep, "call_depth_void");
    assert_three_way_run(
        &executable,
        void_prep.plan(),
        void_entry,
        &void_llvm,
        &void_c,
        ExecutionLimits {
            call_depth: 2,
            ..defaults
        },
        "root_void_call@exact_2",
    );
    assert_three_way_run(
        &executable,
        void_prep.plan(),
        void_entry,
        &void_llvm,
        &void_c,
        ExecutionLimits {
            call_depth: 1,
            ..defaults
        },
        "root_void_call@d_minus_1_1",
    );
}

#[test]
#[ignore = "requires authentic llc (BOWFIN_LLC / llc-18 / llc) and gcc (BOWFIN_GCC / gcc); run with --ignored"]
fn three_way_expression_depth_and_fuel_precedence_exact_and_n_minus_1_boundaries() {
    let tc = AuthenticToolchain::resolve_and_stage("expr-depth");
    // Depth breakdown of `return !(!(!(!(true && (10 <= 20)))));`:
    // depth 1: outer `!`
    // depth 2: second `!`
    // depth 3: third `!`
    // depth 4: fourth `!`
    // depth 5: `true && (10 <= 20)`
    // depth 6: `true` (LHS) and `10 <= 20` (RHS)
    // depth 7: `10` and `20` inside `10 <= 20`!
    let source = r#"
fn nested_expr() -> bool {
    return !(!(!(!(true && (10 <= 20)))));
}
"#;
    let executable =
        prepare_execution(source, AdmissionLimits::default()).expect("compile expr-depth");
    let entry = executable.entry("nested_expr").unwrap();
    let prepared = tc.prepare_module(&executable, "nested_expr");
    let (llvm_bin, c_bin) = tc.compile_both_backends(&prepared, "expr_depth_nested");

    let defaults = ExecutionLimits::default();

    // Exact `expression_depth = 7` succeeds across all 3 engines.
    let total_fuel = assert_three_way_run(
        &executable,
        prepared.plan(),
        entry,
        &llvm_bin,
        &c_bin,
        ExecutionLimits {
            expression_depth: 7,
            ..defaults
        },
        "expr_depth@exact_7",
    );
    assert_eq!(
        execute(
            &executable,
            entry,
            ExecutionLimits {
                expression_depth: 7,
                ..defaults
            }
        )
        .unwrap(),
        ExecutionResult::Value(crate::execution::RuntimeValue::Bool(true))
    );

    // `expression_depth = 6` (`E - 1`) stops with `ConfiguredLimit("expression depth")` on `10`!
    let lim_e_minus_1 = ExecutionLimits {
        expression_depth: 6,
        ..defaults
    };
    let err_e6 = execute(&executable, entry, lim_e_minus_1).unwrap_err();
    assert_eq!(err_e6.kind, ErrorKind::ConfiguredLimit("expression depth"));
    let fuel_at_e6_stop = assert_three_way_run(
        &executable,
        prepared.plan(),
        entry,
        &llvm_bin,
        &c_bin,
        lim_e_minus_1,
        "expr_depth@e_minus_1_6",
    );
    assert!(fuel_at_e6_stop < total_fuel);

    // Precedence tie-break (`Machine::expression` charges fuel BEFORE checking expression_depth):
    // With `expression_depth = 6` AND `steps = fuel_at_e6_stop - 1`, all 3 engines MUST report
    // `ConfiguredLimit("steps")` (`LimitFuel`), NOT `expression depth`!
    let tie_fuel_wins = ExecutionLimits {
        steps: fuel_at_e6_stop - 1,
        expression_depth: 6,
        ..defaults
    };
    let err_tie_fuel = execute(&executable, entry, tie_fuel_wins).unwrap_err();
    assert_eq!(err_tie_fuel.kind, ErrorKind::ConfiguredLimit("steps"));
    assert_three_way_run(
        &executable,
        prepared.plan(),
        entry,
        &llvm_bin,
        &c_bin,
        tie_fuel_wins,
        "expr_depth@fuel_precedes_depth_tiebreak",
    );

    // And with one more fuel unit (`steps = fuel_at_e6_stop`, `expression_depth = 6`),
    // fuel succeeds on `10` and `expression depth` immediately triggers!
    let tie_depth_wins = ExecutionLimits {
        steps: fuel_at_e6_stop,
        expression_depth: 6,
        ..defaults
    };
    let err_tie_depth = execute(&executable, entry, tie_depth_wins).unwrap_err();
    assert_eq!(
        err_tie_depth.kind,
        ErrorKind::ConfiguredLimit("expression depth")
    );
    assert_three_way_run(
        &executable,
        prepared.plan(),
        entry,
        &llvm_bin,
        &c_bin,
        tie_depth_wins,
        "expr_depth@depth_after_fuel_tiebreak",
    );
}

#[test]
#[ignore = "requires authentic llc (BOWFIN_LLC / llc-18 / llc) and gcc (BOWFIN_GCC / gcc); run with --ignored"]
fn three_way_range_and_128_bit_subtraction_trap_and_output_limit_boundaries() {
    let tc = AuthenticToolchain::resolve_and_stage("range-128-traps");
    let source = r#"
type Signed = range -50..50;
type Full64 = range -9223372036854775808..9223372036854775807;
record Pair { first_decl: Signed, second_decl: Signed }

fn mk_signed(v: Signed) -> Signed { return v; }
fn mk_full(v: Full64) -> Full64 { return v; }

fn exact_min_ok() -> Signed { return mk_signed(-20) - 30; }
fn under_min_trap() -> Signed { return mk_signed(-20) - 31; }
fn exact_max_ok() -> Signed { return mk_signed(20) - -30; }
fn over_max_trap() -> Signed { return mk_signed(20) - -31; }

fn full64_extremes_ok() -> bool {
    let lo = mk_full(-9223372036854775807) - 1;
    let hi = mk_full(9223372036854775807) + 0;
    return lo <= hi;
}

fn trap_max_minus_min_pos_128() -> Full64 {
    let hi = mk_full(9223372036854775807);
    let lo = mk_full(-9223372036854775807) - 1;
    return hi - lo;
}

fn trap_min_minus_max_neg_128() -> Full64 {
    let lo = mk_full(-9223372036854775807) - 1;
    let hi = mk_full(9223372036854775807);
    return lo - hi;
}

fn fail_a() -> Signed { return mk_signed(40) - -20; }
fn fail_b() -> Signed { return mk_signed(-40) - 20; }

fn written_record_init_trap_order() -> Pair {
    return Pair { second_decl: fail_a(), first_decl: fail_b() };
}

fn deep_trap_chain(d: Signed) -> Signed {
    if d == 0 {
        return fail_b();
    }
    return deep_trap_chain(d - 1);
}

fn trigger_deep_trap() -> Signed {
    return deep_trap_chain(5);
}
"#;
    let executable =
        prepare_execution(source, AdmissionLimits::default()).expect("compile range-128-traps");

    for root in [
        "exact_min_ok",
        "under_min_trap",
        "exact_max_ok",
        "over_max_trap",
        "full64_extremes_ok",
        "trap_max_minus_min_pos_128",
        "trap_min_minus_max_neg_128",
        "written_record_init_trap_order",
        "trigger_deep_trap",
    ] {
        verify_root_default_exact_and_n_minus_1_fuel(
            &tc,
            &executable,
            root,
            &format!("trap_suite_{root}"),
        );
    }

    // Separate companion module for binary addition, compound add-assignment, and
    // 128-bit addition overflow/underflow traps so each module fits comfortably
    // within AdmissionLimits::default() frontend storage reservations.
    let add_source = r#"
type Signed = range -50..50;
type Full64 = range -9223372036854775808..9223372036854775807;
record Pair { first_decl: Signed, second_decl: Signed }

fn mk_signed(v: Signed) -> Signed { return v; }
fn mk_full(v: Full64) -> Full64 { return v; }

fn add_exact_max_ok() -> Signed { return 30 + mk_signed(20); }
fn add_over_max_trap() -> Signed { return mk_signed(20) + 31; }
fn add_exact_min_ok() -> Signed { return -30 + mk_signed(-20); }
fn add_under_min_trap() -> Signed { return -31 + mk_signed(-20); }

fn bump_compound_targets(slot: &mut Signed, pair_ref: &mut Pair, step: Signed) {
    *slot += step;
    *slot += 2;
    pair_ref.first_decl += step;
    pair_ref.second_decl += -3;
}

fn compound_add_all_targets_ok() -> Signed {
    let mut local_s = mk_signed(5);
    local_s += 4;
    let mut p = Pair { first_decl: local_s, second_decl: mk_signed(10) };
    p.first_decl += 3;
    bump_compound_targets(&mut local_s, &mut p, mk_signed(6));
    return local_s + p.first_decl + p.second_decl;
}

fn compound_add_trap_field() -> Signed {
    let mut p = Pair { first_decl: mk_signed(45), second_decl: mk_signed(0) };
    p.first_decl += 6;
    return p.first_decl;
}

fn trap_max_plus_max_pos_128() -> Full64 {
    let hi = mk_full(9223372036854775807);
    return hi + hi;
}

fn trap_min_plus_min_neg_128() -> Full64 {
    let lo = mk_full(-9223372036854775807) - 1;
    return lo + lo;
}
"#;
    let add_executable =
        prepare_execution(add_source, AdmissionLimits::default()).expect("compile add-128-traps");

    for root in [
        "add_exact_max_ok",
        "add_over_max_trap",
        "add_exact_min_ok",
        "add_under_min_trap",
        "compound_add_all_targets_ok",
        "compound_add_trap_field",
        "trap_max_plus_max_pos_128",
        "trap_min_plus_min_neg_128",
    ] {
        verify_root_default_exact_and_n_minus_1_fuel(
            &tc,
            &add_executable,
            root,
            &format!("add_trap_suite_{root}"),
        );
    }

    let add_pos_err = execute(
        &add_executable,
        add_executable.entry("trap_max_plus_max_pos_128").unwrap(),
        ExecutionLimits::default(),
    )
    .unwrap_err();
    assert!(matches!(
        add_pos_err.kind,
        ErrorKind::RangeTrap {
            computed,
            ..
        } if computed == i128::from(i64::MAX) + i128::from(i64::MAX)
    ));

    let add_neg_err = execute(
        &add_executable,
        add_executable.entry("trap_min_plus_min_neg_128").unwrap(),
        ExecutionLimits::default(),
    )
    .unwrap_err();
    assert!(matches!(
        add_neg_err.kind,
        ErrorKind::RangeTrap {
            computed,
            ..
        } if computed == i128::from(i64::MIN) + i128::from(i64::MIN)
    ));

    // Confirm exact 128-bit positive and negative mathematical witnesses.
    let pos_err = execute(
        &executable,
        executable.entry("trap_max_minus_min_pos_128").unwrap(),
        ExecutionLimits::default(),
    )
    .unwrap_err();
    assert!(matches!(
        pos_err.kind,
        ErrorKind::RangeTrap {
            computed,
            ..
        } if computed == i128::from(i64::MAX) - i128::from(i64::MIN)
    ));

    let neg_err = execute(
        &executable,
        executable.entry("trap_min_minus_max_neg_128").unwrap(),
        ExecutionLimits::default(),
    )
    .unwrap_err();
    assert!(matches!(
        neg_err.kind,
        ErrorKind::RangeTrap {
            computed,
            ..
        } if computed == i128::from(i64::MIN) - i128::from(i64::MAX)
    ));

    // Confirm written record initializer order traps in `fail_a()` (+60), not `fail_b()` (-60).
    let order_err = execute(
        &executable,
        executable.entry("written_record_init_trap_order").unwrap(),
        ExecutionLimits::default(),
    )
    .unwrap_err();
    assert!(matches!(
        order_err.kind,
        ErrorKind::RangeTrap { computed: 60, .. }
    ));

    // Confirm deep trap call-trace truncation AND rendered-output exact/L-1 boundary parity!
    let deep_entry = executable.entry("trigger_deep_trap").unwrap();
    let deep_prep = tc.prepare_module(&executable, "trigger_deep_trap");
    let (deep_llvm, deep_c) = tc.compile_both_backends(&deep_prep, "deep_trap_render_bounds");

    let trunc_limits = ExecutionLimits {
        trace_depth: 3,
        ..ExecutionLimits::default()
    };
    assert_three_way_run(
        &executable,
        deep_prep.plan(),
        deep_entry,
        &deep_llvm,
        &deep_c,
        trunc_limits,
        "deep_trap@trace_depth_3",
    );

    let full_diag = executable
        .render_error(
            &execute(&executable, deep_entry, trunc_limits).unwrap_err(),
            65_536,
        )
        .unwrap();
    let exact_len = full_diag.len();

    // `rendered_output = exact_len` renders the full diagnostic; `exact_len - 1` triggers
    // `error: diagnostic truncated at <line>:<col>` identically across all 3 engines!
    assert_three_way_run(
        &executable,
        deep_prep.plan(),
        deep_entry,
        &deep_llvm,
        &deep_c,
        ExecutionLimits {
            rendered_output: exact_len,
            ..trunc_limits
        },
        "deep_trap@rendered_output_exact",
    );
    assert_three_way_run(
        &executable,
        deep_prep.plan(),
        deep_entry,
        &deep_llvm,
        &deep_c,
        ExecutionLimits {
            rendered_output: exact_len - 1,
            ..trunc_limits
        },
        "deep_trap@rendered_output_minus_1_fallback",
    );

    // Also verify `rendered_output` exact `L` vs `L - 1` on a successful value (`Signed(-50)` = 11 bytes).
    let ok_entry = executable.entry("exact_min_ok").unwrap();
    let ok_prep = tc.prepare_module(&executable, "exact_min_ok");
    let (ok_llvm, ok_c) = tc.compile_both_backends(&ok_prep, "ok_render_bounds");
    assert_three_way_run(
        &executable,
        ok_prep.plan(),
        ok_entry,
        &ok_llvm,
        &ok_c,
        ExecutionLimits {
            rendered_output: 11,
            ..ExecutionLimits::default()
        },
        "exact_min_ok@rendered_output_11",
    );
    assert_three_way_run(
        &executable,
        ok_prep.plan(),
        ok_entry,
        &ok_llvm,
        &ok_c,
        ExecutionLimits {
            rendered_output: 10,
            ..ExecutionLimits::default()
        },
        "exact_min_ok@rendered_output_10_overflow",
    );
}

#[test]
fn emitter_dead_block_filtering_parity_and_defensive_call_void_guard() {
    use super::plan::{PlanBlockId, PlanBlockV2, PlanTerminatorV2};

    let source = r#"
// Dead-block and call-return-arity parity check.
fn noop() {}
fn val() -> bool { return true; }
fn entry_with_dead_join() -> bool {
    noop();
    while val() {
        if val() {
            break;
        } else {
            return false;
        }
    }
    return val();
}
"#;
    let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
    let prepared = prepare_named_native_module_v2(&exec, "entry_with_dead_join").expect("n2a");

    // Inject an unreachable PlanBlockV2 carrying a CallVoid before the reachable blocks'
    // calls (or at the tail) and verify both emitters omit dead blocks identically
    // while keeping reachable call-scratch slot ordinals aligned.
    let noop_id = prepared
        .plan()
        .functions
        .iter()
        .find(|f| f.name == "noop")
        .expect("noop fn")
        .id;
    let mut plan_with_dead = prepared.plan().clone();
    let dead_bid = u32::try_from(plan_with_dead.functions[0].blocks.len()).unwrap();
    plan_with_dead.functions[0].blocks.push(PlanBlockV2 {
        id: PlanBlockId(dead_bid),
        mir_block: crate::mir::BasicBlockId(0),
        is_mir_entry: false,
        ops: vec![PlanOpV2::CallVoid {
            callee: noop_id,
            args: Vec::new(),
            call_site: CallSiteId(0),
            invoke_site: StopSiteId(0),
        }],
        terminator: PlanTerminatorV2::ReturnValue {
            value: TempId(0),
            site: StopSiteId(0),
        },
    });

    let reachable = compute_reachable_blocks(&plan_with_dead.functions[0]);
    assert_eq!(reachable.last().copied(), Some(false));
    assert!(reachable.contains(&false));

    let forged_dead = ValidatedNativePlanV2::forge_for_emitter_test(&exec, &plan_with_dead);
    let ir = emit_llvm_ir(&forged_dead).expect("emit llvm with dead block");
    let c_src = emit_c17(&forged_dead).expect("emit c17 with dead block");
    for (b_idx, is_reach) in reachable.iter().enumerate() {
        let llvm_lbl = format!("plan_bb_{b_idx}:");
        let c_lbl = format!("plan_bb_{b_idx}: ;");
        assert_eq!(
            ir.contains(&llvm_lbl),
            *is_reach,
            "LLVM dead-block filtering mismatch on plan_bb_{b_idx}"
        );
        assert_eq!(
            c_src.contains(&c_lbl),
            *is_reach,
            "C17 dead-block filtering mismatch on plan_bb_{b_idx}"
        );
    }

    // Defensive N2A2-M02 guard: `CallVoid` targeting value-returning `val()` must be rejected by both emitters.
    let val_fn_id = prepared
        .plan()
        .functions
        .iter()
        .find(|f| f.name == "val")
        .expect("val fn")
        .id;
    let noop_fn_id = prepared
        .plan()
        .functions
        .iter()
        .find(|f| f.name == "noop")
        .expect("noop fn")
        .id;

    let mut bad_void_plan = prepared.plan().clone();
    let replaced_void = bad_void_plan.functions[0].blocks[0]
        .ops
        .iter_mut()
        .any(|op| {
            if let PlanOpV2::CallVoid { callee, .. } = op {
                *callee = val_fn_id;
                true
            } else {
                false
            }
        });
    assert!(replaced_void);
    let forged_void = ValidatedNativePlanV2::forge_for_emitter_test(&exec, &bad_void_plan);
    let llvm_err = emit_llvm_ir(&forged_void).expect_err("LLVM must reject CallVoid on value fn");
    assert!(llvm_err
        .to_string()
        .contains("CallVoid targets value-returning callee"));
    let c_err = emit_c17(&forged_void).expect_err("C17 must reject CallVoid on value fn");
    assert!(c_err
        .to_string()
        .contains("CallVoid targets value-returning callee"));

    // Symmetric guard: `CallValue` targeting no-value `noop()` must also be rejected by both emitters.
    let mut bad_val_plan = prepared.plan().clone();
    bad_val_plan.functions[0].blocks[0]
        .ops
        .push(PlanOpV2::CallValue {
            dst: TempId(0),
            callee: noop_fn_id,
            args: Vec::new(),
            call_site: CallSiteId(0),
            invoke_site: StopSiteId(0),
        });
    let forged_val = ValidatedNativePlanV2::forge_for_emitter_test(&exec, &bad_val_plan);
    let llvm_val_err =
        emit_llvm_ir(&forged_val).expect_err("LLVM must reject CallValue on no-value fn");
    assert!(llvm_val_err
        .to_string()
        .contains("CallValue targets no-value callee"));
    let c_val_err = emit_c17(&forged_val).expect_err("C17 must reject CallValue on no-value fn");
    assert!(c_val_err
        .to_string()
        .contains("CallValue targets no-value callee"));
}

#[test]
#[ignore = "requires authentic gcc (BOWFIN_GCC / gcc); run with --ignored"]
fn runtime_adapter_host_failure_exit_code_and_render_fallback_guards() {
    let host_target = NativeTarget::host().expect("supported native host target");
    let gcc = resolve_authentic_gcc();
    let scratch = ScratchDir::new("rt-m01-guards");
    let rt_h = scratch.path.join("bowfin_rt_v2.h");
    let rt_c = scratch.path.join("bowfin_rt_v2.c");
    let harness_c = scratch.path.join("harness_m01.c");
    let harness_bin = scratch
        .path
        .join(format!("harness_m01{}", host_target.executable_suffix()));

    fs::write(&rt_h, BOWFIN_RT_V2_H).expect("write bowfin_rt_v2.h");
    fs::write(&rt_c, BOWFIN_RT_V2_C).expect("write bowfin_rt_v2.c");

    let c_driver = r#"#include "bowfin_rt_v2.h"
#include <string.h>

static int g_mode = 0;

static BowfinStatus test_root_thunk(BowfinExecCtx *ctx, void *out_ret) {
    (void)out_ret;
    if (g_mode == 1) {
        ctx->stop_site_id = 0u;
        return BOWFIN_STATUS_HOST_FAILURE;
    }
    return BOWFIN_STATUS_OK;
}

static const BowfinStopSiteV2 k_sites[1] = {
    { 7u, 3u, 0u, 0u, 0u, BOWFIN_V2_NO_RANGE_ID }
};

static const BowfinCallSiteV2 k_calls[1] = {
    { 0u, 7u, 3u }
};

static const BowfinFunctionMetaV2 k_fns[1] = {
    { 0u, 4u, "root" }
};

int main(int argc, char **argv) {
    BowfinModuleMetaV2 meta;
    memset(&meta, 0, sizeof(meta));
    meta.abi_version = BOWFIN_ABI_V2_VERSION;
    meta.root_function_id = 0u;
    meta.root_fuel_site_id = 0u;
    meta.root_call_depth_site_id = 0u;
    meta.root_call_site_id = 0u;
    meta.root_ret_kind = BOWFIN_RET_KIND_VOID;
    meta.root_ret_type_id = BOWFIN_V2_NO_RANGE_ID;
    meta.root_ret_bytes = 0u;
    meta.stop_site_count = 1u;
    meta.call_site_count = 1u;
    meta.function_count = 1u;
    meta.root_thunk = test_root_thunk;
    meta.stop_sites = k_sites;
    meta.call_sites = k_calls;
    meta.functions = k_fns;

    if (argc >= 2 && strcmp(argv[1], "--mode-host") == 0) {
        g_mode = 1;
        argv[1] = argv[0];
        return bowfin_rt_v2_host_main(argc - 1, argv + 1, &meta);
    }
    if (argc >= 2 && strcmp(argv[1], "--mode-bad-ret-kind") == 0) {
        g_mode = 0;
        meta.root_ret_kind = 99u;
        meta.root_ret_bytes = 8u;
        argv[1] = argv[0];
        return bowfin_rt_v2_host_main(argc - 1, argv + 1, &meta);
    }
    return 99;
}
"#;
    fs::write(&harness_c, c_driver).expect("write harness_m01.c");

    let mut harness_cmd = Command::new(&gcc);
    harness_cmd.args(["-std=c17", "-O0", "-m64"]);
    if (host_target.object_format(), host_target.environment())
        == (ObjectFormat::Elf, TargetEnvironment::HostedOs)
    {
        harness_cmd.arg("-fPIC");
    }
    harness_cmd
        .args(["-fno-strict-aliasing", "-DBOWFIN_RT_V2_NO_MAIN", "-I"])
        .arg(&scratch.path)
        .args(["-Wall", "-Wextra", "-Werror"]);
    match (host_target.object_format(), host_target.environment()) {
        (ObjectFormat::Elf, TargetEnvironment::HostedOs) => {
            harness_cmd.arg("-Wl,-z,relro,-z,now,-z,noexecstack");
        }
        (ObjectFormat::PeCoff, TargetEnvironment::HostedOs) => {
            harness_cmd.args(["-static", "-Wl,--nxcompat,--dynamicbase,--high-entropy-va"]);
        }
        (ObjectFormat::Elf, TargetEnvironment::Freestanding)
        | (ObjectFormat::PeCoff, TargetEnvironment::Freestanding) => {
            panic!("host_target is never Freestanding")
        }
    }
    let out = harness_cmd
        .arg(&harness_c)
        .arg(&rt_c)
        .arg("-o")
        .arg(&harness_bin)
        .output()
        .expect("compile N2A2-M01 runtime harness");
    assert!(
        out.status.success(),
        "N2A2-M01 harness compile failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    if host_target.object_format() == ObjectFormat::PeCoff {
        let pe_bytes = fs::read(&harness_bin).expect("read harness_m01.exe");
        let _ = audit_pe_coff_executable_bytes(&pe_bytes, "harness_m01.exe")
            .unwrap_or_else(|e| panic!("{e}"));
    }

    // 1. Host failure at full allowance -> exit code 2 + full diagnostic.
    let full = Command::new(&harness_bin)
        .arg("--mode-host")
        .output()
        .expect("run host full");
    assert_eq!(full.status.code(), Some(2));
    assert!(full.stdout.is_empty());
    let full_err = String::from_utf8_lossy(&full.stderr);
    assert!(
        full_err
            .starts_with("error: detected host/tool failure: native runtime\n  operation at 7:3"),
        "unexpected full host error: {full_err}"
    );

    // 2. Host failure at medium allowance (40 bytes) -> exit code 2 + bounded truncated span.
    let med = Command::new(&harness_bin)
        .args(["--mode-host", "--rendered-output", "40"])
        .output()
        .expect("run host medium");
    assert_eq!(med.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&med.stderr),
        "error: diagnostic truncated at 7:3\n"
    );

    // 3. Host failure at tiny allowance (10 bytes) -> exit code 2 + host-specific emergency string.
    let tiny = Command::new(&harness_bin)
        .args(["--mode-host", "--rendered-output", "10"])
        .output()
        .expect("run host tiny");
    assert_eq!(tiny.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&tiny.stderr),
        "error: detected host/tool failure [diagnostic truncated: rendering allowance exhausted]\n"
    );

    // 4. BOWFIN_STATUS_OK with BOWFIN_RENDER_INTEGRITY -> guarded from BOWFIN_RENDER_LIMIT overwrite!
    let bad_ret = Command::new(&harness_bin)
        .arg("--mode-bad-ret-kind")
        .output()
        .expect("run bad ret kind");
    assert_eq!(bad_ret.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&bad_ret.stderr),
        "error: diagnostic rendering integrity failure [diagnostic unavailable]\n"
    );
}

// Verify without external toolchain dependencies that binary addition and all
// four ordinary compound addition forms lower to CheckedAdd in NativePlanV2,
// pass 1-to-1 MIR replay validation, emit deterministic zero-libc Direct LLVM IR
// and 5-section Restricted C17, match interpreter 128-bit trap witnesses, and
// fail closed when CheckedAdd operands or stop-site range metadata are forged.
#[test]
fn addition_and_compound_assign_emit_valid_deterministic_llvm_ir_and_c17_and_reject_forged_plans() {
    use super::admit::admit_named_entry;
    use super::plan::{lower_plan, PlanTypeV2, StopSiteId};
    use super::validate::validate_plan;
    use crate::execution::RuntimeValue;

    let source = r#"
// Signed and full-width domains exercising binary addition and compound addition.
type Signed = range -50..50;
type Full64 = range -9223372036854775808..9223372036854775807;
record Pair { first: Signed, second: Signed }

function mk_signed(v: Signed) -> Signed { return v; }
function mk_full(v: Full64) -> Full64 { return v; }

function mutate_through_refs(slot: &mut Signed, pair_ref: &mut Pair, delta: Signed) {
    *slot += delta;
    *slot += 3;
    pair_ref.first += delta;
    pair_ref.second += -2;
}

function compute_sum() -> Signed {
    let left_lit = 4 + mk_signed(6);
    let right_lit = mk_signed(5) + 5;
    let mut acc = left_lit + right_lit;
    acc += 2;
    let mut pair = Pair { first: acc, second: mk_signed(-10) };
    pair.first += 3;
    mutate_through_refs(&mut acc, &mut pair, mk_signed(5));
    return (acc + pair.second) + pair.first;
}

function trap_pos_128() -> Full64 {
    let hi = mk_full(9223372036854775807);
    return hi + hi;
}

function trap_neg_128() -> Full64 {
    let lo = mk_full(-9223372036854775807) - 1;
    return lo + lo;
}
"#;

    let exec =
        prepare_execution(source, AdmissionLimits::default()).expect("prepare addition module");

    // Verify interpreter execution and exact 128-bit positive/negative trap witnesses.
    let ok_val = execute(
        &exec,
        exec.entry("compute_sum").unwrap(),
        ExecutionLimits::default(),
    )
    .expect("compute_sum must succeed");
    assert!(matches!(
        ok_val,
        ExecutionResult::Value(RuntimeValue::Range(rv)) if rv.value == 48
    ));

    let pos_trap = execute(
        &exec,
        exec.entry("trap_pos_128").unwrap(),
        ExecutionLimits::default(),
    )
    .expect_err("i64::MAX + i64::MAX must trap");
    assert!(matches!(
        pos_trap.kind,
        ErrorKind::RangeTrap { computed, .. } if computed == i128::from(i64::MAX) * 2
    ));

    let neg_trap = execute(
        &exec,
        exec.entry("trap_neg_128").unwrap(),
        ExecutionLimits::default(),
    )
    .expect_err("i64::MIN + i64::MIN must trap");
    assert!(matches!(
        neg_trap.kind,
        ErrorKind::RangeTrap { computed, .. } if computed == i128::from(i64::MIN) * 2
    ));

    // Verify deterministic LLVM IR and Restricted C17 emission plus zero-libc and ABI audits.
    for root in ["compute_sum", "trap_pos_128", "trap_neg_128"] {
        let prepared = prepare_named_native_module_v2(&exec, root).expect("admit and plan");
        let ir_a = prepared.emit_llvm_ir().expect("emit llvm A");
        let ir_b = prepared.emit_llvm_ir().expect("emit llvm B");
        assert_eq!(ir_a, ir_b);
        assert!(
            ir_a.contains("add i128 "),
            "expected 128-bit add in LLVM IR for {root}"
        );

        let c_a = prepared.emit_c17().expect("emit c17 A");
        let c_b = prepared.emit_c17().expect("emit c17 B");
        assert_eq!(c_a, c_b);
        assert!(
            c_a.contains("/* Checked 128-bit addition & range trap guard:"),
            "expected CheckedAdd inline C17 annotation for {root}"
        );
        audit_llvm_ir_zero_libc_and_abi(&ir_a, prepared.plan(), root);
        audit_c17_zero_libc_and_abi(&c_a, prepared.plan(), root);
    }

    // Forged CheckedAdd with two IntLiteral operands must be rejected by validate_plan.
    let admitted = admit_named_entry(&exec, "compute_sum").expect("admit compute_sum");
    let clean_plan = lower_plan(&admitted).expect("lower compute_sum");
    assert!(validate_plan(&admitted, &clean_plan).is_ok());

    let mut bad_lit_plan = clean_plan.clone();
    let compute_fn = &mut bad_lit_plan.functions[0];
    let checked_add_operands = compute_fn.blocks[0]
        .ops
        .iter()
        .find_map(|op| match op {
            PlanOpV2::CheckedAdd { left, right, .. } => Some((*left, *right)),
            _ => None,
        })
        .expect("compute_sum must contain CheckedAdd");
    compute_fn.temps[checked_add_operands.0 .0 as usize].ty = PlanTypeV2::IntLiteral;
    compute_fn.temps[checked_add_operands.1 .0 as usize].ty = PlanTypeV2::IntLiteral;
    let err = validate_plan(&admitted, &bad_lit_plan)
        .err()
        .expect("CheckedAdd(IntLiteral, IntLiteral) must fail validation");
    assert!(
        err.to_string().contains("TempId static type disagrees")
            || err.to_string().contains("CheckedAdd operand types invalid"),
        "unexpected validation error: {err}"
    );

    // Forged CheckedAdd pointing at an out-of-bounds StopSiteId must fail validation.
    let mut bad_site_plan = clean_plan;
    for op in &mut bad_site_plan.functions[0].blocks[0].ops {
        if let PlanOpV2::CheckedAdd { site, .. } = op {
            *site = StopSiteId(9999);
            break;
        }
    }
    let site_err = validate_plan(&admitted, &bad_site_plan)
        .err()
        .expect("CheckedAdd with OOB StopSiteId must fail validation");
    assert!(site_err.to_string().contains("CheckedAdd stop site OOB"));
}

// Verify Stage N2A support for nominal subrange declarations (including forward
// and chained parent hierarchies), domain-family comparisons, commutative
// ancestor/subrange addition, parent-minus-subrange subtraction, compound
// assignments across locals/fields/references, 128-bit range traps, forged-plan
// and tampered-HIR rejections, and 3-way native execution parity whenever
// authentic llc and gcc binaries are available on the host.
#[test]
fn nominal_subranges_emit_valid_deterministic_llvm_ir_and_c17_and_match_three_way_execution() {
    use super::admit::admit_named_entry;
    use super::plan::{lower_plan, NumericCmpOp, PlanTypeV2};
    use super::validate::validate_plan;
    use crate::execution::RuntimeValue;

    let source = r#"
// Forward-declared chained subranges, sibling subrange, root domain, and unrelated domain.
type Tiny = range 0..1 of Step;
type Step = range 0..3 of Slots;
type Sibling = range 2..5 of Slots;
type Slots = range 0..10;
type Unrelated = range 0..10;

// Two-field counter record storing root and child subrange fields.
record Counter {
    total: Slots,
    stride: Step
}

function mk_slots(v: Slots) -> Slots { return v; }
function mk_step(v: Step) -> Step { return v; }
function mk_tiny(v: Tiny) -> Tiny { return v; }
function mk_sibling(v: Sibling) -> Sibling { return v; }
function mk_unrelated(v: Unrelated) -> Unrelated { return v; }

function adjust_counter(c: &mut Counter, slot_ref: &mut Slots, step: Step, tiny: Tiny) {
    c.total += step;
    c.total = c.total - tiny;
    c.stride += tiny;
    *slot_ref += step;
    *slot_ref = *slot_ref - tiny;
}

function run_subrange_flow() -> Slots {
    let base = mk_slots(4);
    let step = mk_step(3);
    let tiny = mk_tiny(1);
    let sib = mk_sibling(4);
    let unused_unrel = mk_unrelated(4);
    let mut acc = (step + base) - tiny;
    let chained = step - tiny;
    acc = acc + chained;
    let mut counter = Counter { total: acc, stride: chained };
    counter.total = counter.total - step;
    let mut extra = mk_slots(1);
    adjust_counter(&mut counter, &mut extra, step, tiny);
    if (tiny <= step) && (step <= sib) && (sib == base) && (unused_unrel == 4) {
        return (counter.total + counter.stride) - extra;
    }
    return mk_slots(0);
}

function trap_subrange_add() -> Slots {
    let near_top = mk_slots(9);
    let step = mk_step(2);
    return step + near_top;
}

function trap_subrange_sub() -> Slots {
    let near_zero = mk_slots(1);
    let step = mk_step(3);
    return near_zero - step;
}
"#;

    let exec =
        prepare_execution(source, AdmissionLimits::default()).expect("prepare subrange module");

    // Trace expected value of run_subrange_flow:
    // acc = (3 + 4) - 1 = 6; chained = 3 - 1 = 2; acc = 6 + 2 = 8.
    // counter = { total: 8, stride: 2 }; counter.total -= 3 -> 5; extra = 1.
    // adjust_counter: counter.total = 5 + 3 - 1 = 7; counter.stride = 2 + 1 = 3;
    // extra = 1 + 3 - 1 = 3.
    // branch condition true -> returns (7 + 3) - 3 = 7 as Slots(7).
    let flow_val = execute(
        &exec,
        exec.entry("run_subrange_flow").unwrap(),
        ExecutionLimits::default(),
    )
    .expect("run_subrange_flow must succeed");
    assert!(matches!(
        flow_val,
        ExecutionResult::Value(RuntimeValue::Range(rv)) if rv.value == 7
    ));

    let add_trap = execute(
        &exec,
        exec.entry("trap_subrange_add").unwrap(),
        ExecutionLimits::default(),
    )
    .expect_err("2 + 9 must overflow Slots 0..10");
    assert!(matches!(
        add_trap.kind,
        ErrorKind::RangeTrap {
            computed: 11,
            min: 0,
            max: 10,
            ..
        }
    ));

    let sub_trap = execute(
        &exec,
        exec.entry("trap_subrange_sub").unwrap(),
        ExecutionLimits::default(),
    )
    .expect_err("1 - 3 must underflow Slots 0..10");
    assert!(matches!(
        sub_trap.kind,
        ErrorKind::RangeTrap {
            computed: -2,
            min: 0,
            max: 10,
            ..
        }
    ));

    for root in [
        "run_subrange_flow",
        "trap_subrange_add",
        "trap_subrange_sub",
    ] {
        let prepared = prepare_named_native_module_v2(&exec, root).expect("admit and plan");
        let ir_a = prepared.emit_llvm_ir().expect("emit llvm A");
        let ir_b = prepared.emit_llvm_ir().expect("emit llvm B");
        assert_eq!(ir_a, ir_b);
        let c_a = prepared.emit_c17().expect("emit c17 A");
        let c_b = prepared.emit_c17().expect("emit c17 B");
        assert_eq!(c_a, c_b);
        audit_llvm_ir_zero_libc_and_abi(&ir_a, prepared.plan(), root);
        audit_c17_zero_libc_and_abi(&c_a, prepared.plan(), root);
    }

    // When authentic llc and gcc are installed, verify full 3-way native execution parity.
    if resolve_pinned_llc(None).is_ok() && driver_resolve_gcc(None).is_ok() {
        let tc = AuthenticToolchain::resolve_and_stage("nominal-subranges");
        for root in [
            "run_subrange_flow",
            "trap_subrange_add",
            "trap_subrange_sub",
        ] {
            let entry = exec.entry(root).unwrap();
            let prepared = tc.prepare_module(&exec, root);
            let (llvm_bin, c_bin) = tc.compile_both_backends(&prepared, root);
            assert_three_way_run(
                &exec,
                prepared.plan(),
                entry,
                &llvm_bin,
                &c_bin,
                ExecutionLimits::default(),
                root,
            );
        }
    }

    // Forged CheckedSub subtracting parent Slots from child Step must fail plan validation.
    let admitted = admit_named_entry(&exec, "run_subrange_flow").expect("admit run_subrange_flow");
    let clean_plan = lower_plan(&admitted).expect("lower run_subrange_flow");
    assert!(validate_plan(&admitted, &clean_plan).is_ok());

    let step_id = exec
        .program
        .ranges()
        .iter()
        .find(|r| r.name == "Step")
        .unwrap()
        .id;
    let slots_id = exec
        .program
        .ranges()
        .iter()
        .find(|r| r.name == "Slots")
        .unwrap()
        .id;
    let unrelated_id = exec
        .program
        .ranges()
        .iter()
        .find(|r| r.name == "Unrelated")
        .unwrap()
        .id;

    let flow_fn_idx = clean_plan
        .functions
        .iter()
        .position(|f| f.name == "run_subrange_flow")
        .unwrap();

    let mut forged_sub_plan = clean_plan.clone();
    {
        let func = &mut forged_sub_plan.functions[flow_fn_idx];
        let sub_pair = func.blocks[0]
            .ops
            .iter()
            .find_map(|op| match op {
                PlanOpV2::CheckedSub {
                    dst,
                    left,
                    right,
                    range,
                    site,
                } if *range == step_id => Some((*dst, *left, *right, *site)),
                _ => None,
            })
            .expect("expected CheckedSub producing Step");
        func.temps[sub_pair.2 .0 as usize].ty = PlanTypeV2::Range(slots_id);
    }
    assert!(
        validate_plan(&admitted, &forged_sub_plan).is_err(),
        "forged CheckedSub(Step, Slots) must fail plan validation"
    );

    // Forged CompareNumeric comparing Slots against Unrelated must fail plan validation.
    let mut forged_cmp_plan = clean_plan;
    {
        let func = &mut forged_cmp_plan.functions[flow_fn_idx];
        let cmp_right = func
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .find_map(|op| match op {
                PlanOpV2::CompareNumeric {
                    op: NumericCmpOp::Equal,
                    left,
                    right,
                    ..
                } if func.temps[left.0 as usize].ty
                    == PlanTypeV2::Range(
                        exec.program
                            .ranges()
                            .iter()
                            .find(|r| r.name == "Sibling")
                            .unwrap()
                            .id,
                    ) =>
                {
                    Some(*right)
                }
                _ => None,
            })
            .expect("expected Sibling == Slots CompareNumeric");
        func.temps[cmp_right.0 as usize].ty = PlanTypeV2::Range(unrelated_id);
    }
    assert!(
        validate_plan(&admitted, &forged_cmp_plan).is_err(),
        "forged CompareNumeric across unrelated domains must fail plan validation"
    );

    // Tampered HIR range tables (cyclic parent links, out-of-bounds parent IDs,
    // and child bounds exceeding parent bounds) must fail HIR table validation.
    let mut cyclic_hir = exec.program.clone();
    cyclic_hir.ranges[slots_id.0].parent = Some(step_id);
    assert!(
        cyclic_hir.validate_record_expressions().is_err(),
        "cyclic HIR range parent hierarchy must fail HIR validation"
    );

    let mut oob_parent_hir = exec.program.clone();
    oob_parent_hir.ranges[step_id.0].parent = Some(RangeTypeId(999));
    assert!(
        oob_parent_hir.validate_record_expressions().is_err(),
        "out-of-bounds HIR range parent ID must fail HIR validation"
    );

    let mut widened_child_hir = exec.program.clone();
    widened_child_hir.ranges[step_id.0].max = 99;
    assert!(
        widened_child_hir.validate_record_expressions().is_err(),
        "child range exceeding parent max bound must fail HIR validation"
    );
}

// Regression test for Issue #193: verify that Restricted C17 translation units
// emit clear, plain-English comments across all 25 header, record, ABI struct,
// root-thunk, rodata-table, frame-slot, call, record-assembly, place/field, and
// short-circuit comment sites with zero raw Markdown backtick characters.
#[test]
fn emitted_c17_comments_are_plain_english_and_contain_zero_backticks() {
    let source = r#"
// Bounded percentage domain and two-field record exercising all C17 comment sites.
type Percent = range 0..100;

record Pair {
    left: Percent,
    right: Percent
}

function adjust_pair(pair_ref: &mut Pair, slot_ref: &mut Percent, step: Percent) {
    pair_ref.left = pair_ref.right + step;
    *slot_ref = *slot_ref + step;
}

function inspect_pair(view: &Pair, base: Percent) -> Percent {
    return view.left - base;
}

function exercise_c17_comments() -> Percent {
    let seed = Pair { left: 20, right: 30 };
    let copy_seed = seed;
    let mut working = copy_seed;
    working.left = 25;
    let mut tally = working.left;
    tally = tally + 5;
    adjust_pair(&mut working, &mut tally, 10);
    let diff = inspect_pair(&working, 15);
    let view_num = &tally;
    let read_back = *view_num;
    if (diff <= read_back && true) || false {
        return read_back;
    }
    return diff;
}
"#;

    let exec = prepare_execution(source, AdmissionLimits::default())
        .expect("prepare Issue #193 C17 comment fixture");
    let prepared = prepare_named_native_module_v2(&exec, "exercise_c17_comments")
        .expect("admit and plan exercise_c17_comments");
    let c_source = prepared.emit_c17().expect("emit Restricted C17");

    assert!(
        !c_source.contains('`'),
        "emitted C17 source must contain zero backtick characters:\n{c_source}"
    );

    for expected_comment in [
        "* Root Entry     : fn exercise_c17_comments() -> Percent (",
        "* Runtime Model  : Freestanding / zero-libc contract via bowfin_rt_v2_*;",
        "/* Bowfin record Pair (RecordId(0)) */",
        "int64_t f_0; /* field left: Percent [0..=100] */",
        "int64_t f_1; /* field right: Percent [0..=100] */",
        "/* Bowfin fn adjust_pair(pair_ref: &mut Pair, slot_ref: &mut Percent, step: Percent) (",
        "/* param pair_ref: &mut Pair */",
        "* Strictly conforming C17 root thunk for fn exercise_c17_comments() -> Percent (",
        "* Invoked by bowfin_rt_v2_invoke_root after root preflight fuel & call-depth",
        "-> adjust_pair */",
        "-> inspect_pair */",
        "/* Module entry & rodata manifest consumed by bowfin_rt_v2 host adapter */",
        "/* root_function_id (exercise_c17_comments) */",
        "*   - args    : non-NULL const BowfinArgs_",
        "*   - out_ret : non-NULL BowfinRet_",
        "* Bowfin function: fn exercise_c17_comments() -> Percent (",
        "/* local seed: Pair */",
        "/* local mut working: Pair */",
        "/* Pre-frame fuel debit (1 unit) & call-depth check for adjust_pair (",
        "/* Assemble record Pair in canonical field declaration order */",
        "/* Invoke Bowfin function adjust_pair (",
        "/* Bind local seed (local_0) */",
        "/* Assign local tally (",
        "/* Copy local seed */",
        "/* borrow &mut local working */",
        "/* borrow &local tally */",
        "/* deref local view_num */",
        "/* deref-assign param slot_ref */",
        "/* local working -> Pair.left */",
        "/* param pair_ref -> Pair.right */",
        "/* Short-circuit logical-and branch:",
        "/* Short-circuit logical-or branch:",
    ] {
        assert!(
            c_source.contains(expected_comment),
            "missing expected plain-English C17 comment {expected_comment:?}"
        );
    }

    // Defense-in-depth: sanitize_c_comment strips raw backticks and neutralizes nested delimiters.
    assert_eq!(sanitize_c_comment("bad`name*/here"), "bad_name* /here");
    assert!(!sanitize_c_comment("`quoted`").contains('`'));
}

const STAGE_N2B1_NESTED_RESULTS_SOURCE: &str = r#"
// Stage N2B-1 nested Result layout and canonical Error(...) rendering fixture.
type Percent = range 0..100;
type Step = range 0..10 of Percent;
type Code = range 1..5;

record Pair {
    left: Percent,
    right: Step
}

fn stp(v: Step) -> Step { return v; }
fn cod(v: Code) -> Code { return v; }

fn make_pair(a: Percent, b: Step) -> Pair {
    return Pair { right: b, left: a };
}

fn make_bool_res(mode: Code) -> Result<success: bool, failure: bool> {
    if mode == 1 { return Ok(true); }
    if mode == 2 { return Ok(false); }
    if mode == 3 { return Err(true); }
    return Error(false);
}

fn build_nested(mode: Code) -> Result<
    success: Result<success: Pair, failure: Code>,
    failure: Result<success: bool, failure: Step>
> {
    if mode == 1 {
        return Ok(Ok(make_pair(40, 5)));
    }
    if mode == 2 {
        return Ok(Err(cod(3)));
    }
    if mode == 3 {
        return Err(Ok(true));
    }
    return Error(Err(stp(7)));
}

fn root_nested_ok_ok() -> Result<
    success: Result<success: Pair, failure: Code>,
    failure: Result<success: bool, failure: Step>
> {
    return build_nested(1);
}

fn root_nested_ok_err() -> Result<
    success: Result<success: Pair, failure: Code>,
    failure: Result<success: bool, failure: Step>
> {
    return build_nested(2);
}

fn root_nested_err_ok() -> Result<
    success: Result<success: Pair, failure: Code>,
    failure: Result<success: bool, failure: Step>
> {
    return build_nested(3);
}

fn root_nested_err_err() -> Result<
    success: Result<success: Pair, failure: Code>,
    failure: Result<success: bool, failure: Step>
> {
    return build_nested(4);
}

fn root_bool_err_render() -> Result<success: bool, failure: bool> {
    return make_bool_res(3);
}
"#;

const STAGE_N2B1_FLOW_AND_REPLACE_SOURCE: &str = r#"
// Stage N2B-1 companion fixture exercising match, BindResult, or-return
// propagation, Result parameters, multi-block IfValue record regions,
// short-circuit Result calls, and ReplaceOwned loops/traps.
type Percent = range 0..100;
type Step = range 0..10 of Percent;
type Code = range 1..5;

record Pair {
    left: Percent,
    right: Step
}

fn pct(v: Percent) -> Percent { return v; }
fn stp(v: Step) -> Step { return v; }
fn cod(v: Code) -> Code { return v; }

fn make_pair(a: Percent, b: Step) -> Pair {
    return Pair { right: b, left: a };
}

fn step_down(view: &Pair) -> Pair {
    return Pair { left: view.left - view.right, right: view.right };
}

fn make_bool_res(ok_arm: bool) -> Result<success: bool, failure: bool> {
    if ok_arm { return Ok(true); }
    return Err(true);
}

fn consume_res_param(
    first: Result<success: Pair, failure: Code>,
    second: Result<success: bool, failure: bool>
) -> Result<success: Percent, failure: Code> {
    match second {
        Ok(flag) => {
            match first {
                Ok(p) => {
                    if flag {
                        return Ok(p.left + p.right);
                    }
                    return Ok(p.left - p.right);
                }
                Error(c) => {
                    return Err(c);
                }
            }
        }
        Err(err_flag) => {
            match first {
                Ok(unused_p) => {
                    if err_flag {
                        return Error(cod(4));
                    }
                    return Err(cod(5));
                }
                Error(first_err) => {
                    return Error(first_err);
                }
            }
        }
    }
}

fn probe_gate(ok_path: bool, code: Code) -> Result<success: bool, failure: Code> {
    if ok_path {
        return Ok(code <= 3);
    }
    return Err(code);
}

fn mk_pair_res(ok_arm: bool, a: Percent, b: Step, c: Code) -> Result<success: Pair, failure: Code> {
    if ok_arm {
        return Ok(make_pair(a, b));
    }
    return Err(c);
}

fn is_expected_res(r: Result<success: Percent, failure: Code>, target: Percent) -> bool {
    match r {
        Ok(v) => { return v == target; }
        Error(c) => { return false; }
    }
}

fn root_propagate_and_match_ok() -> Result<success: Percent, failure: Code> {
    let gate = probe_gate(true, 2) or return;
    let chosen_pair = if gate {
        if true {
            make_pair(50, 6)
        } else {
            make_pair(10, 1)
        }
    } else {
        make_pair(20, 2)
    };
    let chosen = mk_pair_res(true, chosen_pair.left, chosen_pair.right, 1);
    let unwrapped = chosen or return;
    let mut current = unwrapped;
    current = step_down(&current);
    let sc = (false && is_expected_res(consume_res_param(Ok(make_pair(99, 1)), make_bool_res(true)), 0))
        || is_expected_res(consume_res_param(Ok(make_pair(10, 2)), make_bool_res(true)), 12);
    if sc {
        return consume_res_param(Ok(current), make_bool_res(true));
    }
    return Err(cod(2));
}

fn root_propagate_early_err() -> Result<success: Percent, failure: Code> {
    let gate = probe_gate(false, 4) or return;
    if gate {
        return Ok(pct(99));
    }
    return Ok(pct(0));
}

fn root_replace_owned_loop_and_record_sites() -> Pair {
    let dummy_res = probe_gate(true, 1);
    let mut left_acc = pct(35);
    let mut rounds = stp(4);
    while !(rounds == 0) {
        let mut iter_pair = Pair { right: 3, left: left_acc };
        if rounds == 2 {
            iter_pair = Pair { left: iter_pair.left + 5, right: iter_pair.right };
        } else {
            iter_pair = step_down(&iter_pair);
        }
        left_acc = iter_pair.left;
        rounds = rounds - 1;
    }
    let mut acc = Pair { right: 3, left: left_acc + 3 };
    acc = step_down(&acc);
    match dummy_res {
        Ok(flag) => {
            if flag {
                return acc;
            }
            return make_pair(0, 0);
        }
        Error(c) => {
            return make_pair(0, 0);
        }
    }
}

fn root_replace_owned_rhs_trap() -> Pair {
    let mut cur = make_pair(2, 5);
    cur = step_down(&cur);
    return cur;
}
"#;

// Verify Stage N2B-1 emission determinism, zero-libc compliance, zero-backtick
// C17 output, ABI v3 Result metadata, canonical Error(...) rendering, and 3-way
// native execution parity whenever authentic llc and gcc are present.
#[test]
fn stage_n2b1_results_propagation_and_replace_owned_emit_valid_ir_and_c17_and_match_three_way() {
    let n2b1_limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };
    let nested_exec = prepare_execution(STAGE_N2B1_NESTED_RESULTS_SOURCE, n2b1_limits)
        .expect("prepare Stage N2B-1 nested Results fixture");
    let flow_exec = prepare_execution(STAGE_N2B1_FLOW_AND_REPLACE_SOURCE, n2b1_limits)
        .expect("prepare Stage N2B-1 flow and ReplaceOwned fixture");

    let nested_cases: &[(&str, Option<&str>)] = &[
        (
            "root_nested_ok_ok",
            Some("Ok(Ok(Pair { left: Percent(40), right: Step(5) }))"),
        ),
        ("root_nested_ok_err", Some("Ok(Error(Code(3)))")),
        ("root_nested_err_ok", Some("Error(Ok(Bool(true)))")),
        ("root_nested_err_err", Some("Error(Error(Step(7)))")),
        ("root_bool_err_render", Some("Error(Bool(true))")),
    ];
    let flow_cases: &[(&str, Option<&str>)] = &[
        ("root_propagate_and_match_ok", Some("Ok(Percent(50))")),
        ("root_propagate_early_err", Some("Error(Code(4))")),
        (
            "root_replace_owned_loop_and_record_sites",
            Some("Pair { left: Percent(31), right: Step(3) }"),
        ),
        ("root_replace_owned_rhs_trap", None),
    ];

    for (exec, cases) in [(&nested_exec, nested_cases), (&flow_exec, flow_cases)] {
        for &(root, expected_ok_str) in cases {
            let entry = exec.entry(root).expect("entry id");
            let outcome = execute(exec, entry, ExecutionLimits::default());
            match expected_ok_str {
                Some(expected_text) => {
                    let val =
                        outcome.unwrap_or_else(|e| panic!("{root} interpreter failed: {e:?}"));
                    let rendered = exec.render_result(&val, 4096).expect("render result");
                    assert_eq!(rendered, expected_text, "{root} canonical render mismatch");
                }
                None => {
                    let err = outcome.expect_err("root_replace_owned_rhs_trap must range-trap");
                    assert!(matches!(
                        err.kind,
                        ErrorKind::RangeTrap { computed: -3, .. }
                    ));
                }
            }

            let prepared = prepare_named_native_module_v2(exec, root)
                .unwrap_or_else(|e| panic!("prepare {root}: {e}"));
            let ir_a = prepared.emit_llvm_ir().expect("emit llvm A");
            let ir_b = prepared.emit_llvm_ir().expect("emit llvm B");
            assert_eq!(ir_a, ir_b, "{root}: non-deterministic LLVM IR");

            let c_a = prepared.emit_c17().expect("emit c17 A");
            let c_b = prepared.emit_c17().expect("emit c17 B");
            assert_eq!(c_a, c_b, "{root}: non-deterministic C17");

            audit_llvm_ir_zero_libc_and_abi(&ir_a, prepared.plan(), root);
            audit_c17_zero_libc_and_abi(&c_a, prepared.plan(), root);
        }
    }

    // Verify Result<bool, bool> uses compact 3-byte / 1-byte-aligned layout in ABI v3.
    let bool_prep = prepare_named_native_module_v2(&nested_exec, "root_bool_err_render").unwrap();
    let bool_res_meta = bool_prep
        .plan()
        .results
        .iter()
        .find(|r| {
            Some(super::plan::PlanTypeV2::Result(r.id)) == bool_prep.plan().functions[0].return_type
        })
        .expect("root Result<bool, bool> metadata");
    assert_eq!(
        (
            bool_res_meta.byte_size,
            bool_res_meta.align,
            bool_res_meta.ok_offset,
            bool_res_meta.err_offset
        ),
        (3, 1, 1, 2)
    );

    if resolve_pinned_llc(None).is_ok() && driver_resolve_gcc(None).is_ok() {
        let tc = AuthenticToolchain::resolve_and_stage("n2b1-active-parity");
        for (exec, cases) in [(&nested_exec, nested_cases), (&flow_exec, flow_cases)] {
            for &(root, _) in cases {
                verify_root_default_exact_and_n_minus_1_fuel(
                    &tc,
                    exec,
                    root,
                    &format!("n2b1_active_{root}"),
                );
            }
        }
    }
}

// Exhaustive toolchain-backed 3-way differential verification for Stage N2B-1,
// including step-by-step 1..=N fuel sweeps across Result matching, or-return
// propagation, multi-block IfValue temporary regions, RecordConstruct inside
// Result-bearing modules, ReplaceOwned loops/traps, and rendered-output exact
// L vs L - 1 truncation boundaries on nested Result values.
#[test]
#[ignore = "requires authentic llc (BOWFIN_LLC / llc-18 / llc) and gcc (BOWFIN_GCC / gcc); run with --ignored"]
fn three_way_stage_n2b1_nested_results_propagation_replace_owned_and_fuel_cut_matrix() {
    let tc = AuthenticToolchain::resolve_and_stage("n2b1-matrix");
    let n2b1_limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };
    let nested_exec = prepare_execution(STAGE_N2B1_NESTED_RESULTS_SOURCE, n2b1_limits)
        .expect("prepare Stage N2B-1 nested Results fixture");
    let flow_exec = prepare_execution(STAGE_N2B1_FLOW_AND_REPLACE_SOURCE, n2b1_limits)
        .expect("prepare Stage N2B-1 flow and ReplaceOwned fixture");

    let nested_roots: &[&str] = &[
        "root_nested_ok_ok",
        "root_nested_ok_err",
        "root_nested_err_ok",
        "root_nested_err_err",
        "root_bool_err_render",
    ];
    let flow_roots: &[&str] = &[
        "root_propagate_and_match_ok",
        "root_propagate_early_err",
        "root_replace_owned_loop_and_record_sites",
        "root_replace_owned_rhs_trap",
    ];

    for (exec, roots) in [(&nested_exec, nested_roots), (&flow_exec, flow_roots)] {
        for &root in roots {
            let entry = exec.entry(root).unwrap();
            let prepared = tc.prepare_module(exec, root);
            let (llvm_bin, c_bin) =
                tc.compile_both_backends(&prepared, &format!("n2b1_mat_{root}"));

            let exact_fuel = assert_three_way_run(
                exec,
                prepared.plan(),
                entry,
                &llvm_bin,
                &c_bin,
                ExecutionLimits::default(),
                &format!("n2b1_mat_{root}@default"),
            );

            // Sweep EVERY single fuel budget 1..=exact_fuel so every intermediate
            // ChargeFuel site (temporary_begin, temporary_retire, temporary_take,
            // result_export, cleanup_enter_block, cleanup_exit, Propagate, ForwardError,
            // BindResult, and all 5 ReplaceOwned commit charges) is proven 1-to-1
            // span-identical across Interpreter, Direct LLVM IR, and Restricted C17.
            for step_budget in 1..=exact_fuel {
                assert_three_way_run(
                    exec,
                    prepared.plan(),
                    entry,
                    &llvm_bin,
                    &c_bin,
                    ExecutionLimits {
                        steps: step_budget,
                        ..ExecutionLimits::default()
                    },
                    &format!("n2b1_mat_{root}@sweep_{step_budget}_of_{exact_fuel}"),
                );
            }

            // Verify rendered_output exact L vs L - 1 boundary on nested Result outputs.
            if let Ok(ok_val) = execute(exec, entry, ExecutionLimits::default()) {
                let full_rendered = exec.render_result(&ok_val, 4096).unwrap();
                let exact_bytes = full_rendered.len();
                assert_three_way_run(
                    exec,
                    prepared.plan(),
                    entry,
                    &llvm_bin,
                    &c_bin,
                    ExecutionLimits {
                        rendered_output: exact_bytes,
                        ..ExecutionLimits::default()
                    },
                    &format!("n2b1_mat_{root}@render_exact_{exact_bytes}"),
                );
                assert_three_way_run(
                    exec,
                    prepared.plan(),
                    entry,
                    &llvm_bin,
                    &c_bin,
                    ExecutionLimits {
                        rendered_output: exact_bytes - 1,
                        ..ExecutionLimits::default()
                    },
                    &format!("n2b1_mat_{root}@render_minus_1_{}", exact_bytes - 1),
                );
            }
        }
    }
}

// ============================================================================
// Stage N2B-2a Native Custody, Sensor-Demo, and Sentinel 0 Differential Suite
// ============================================================================

const STAGE_N2B2A_CUSTODY_RELAY_SOURCE: &str = r#"
// Stage N2B-2a multi-sensor custody relay, LIFO lexical cleanup, slot reuse,
// left-to-right owned argument evaluation, and multi-finish parity fixture.
type Acc = range 0..1000;

fn mk_acc(v: Acc) -> Acc {
    return v;
}

fn relay_sensor(s: Sensor) -> Sensor effects io {
    return s;
}

fn read_both_and_finish_second(
    first: &Sensor,
    second: Sensor
) -> Result<success: Acc, failure: SensorError> effects io {
    let r1 = sensor_read(first) or return;
    let forwarded = relay_sensor(second);
    let r2 = sensor_read(&forwarded) or return;
    let receipt = sensor_finish(forwarded) or return;
    if receipt == 1 && r1 <= 500 && r2 <= 500 {
        return Ok(mk_acc(100));
    }
    return Ok(mk_acc(50));
}

fn root_relay_lifo_and_slot_reuse() -> Result<success: Acc, failure: SensorError> effects io {
    // Open two live sensors simultaneously (entries_high_water reaches 2),
    // finish s2 inside helper while s1 cleans up via lexical LIFO scope exit,
    // then open s3 to exercise first-vacated-slot reuse at entries_high_water == 2.
    let mut total = mk_acc(0);
    if true {
        let s1 = sensor_open() or return;
        let s2 = sensor_open() or return;
        let chunk = read_both_and_finish_second(&s1, relay_sensor(s2)) or return;
        total = total + chunk;
    }
    let s3 = sensor_open() or return;
    let r3 = sensor_read(&s3) or return;
    let done3 = sensor_finish(s3) or return;
    if done3 == 1 && r3 <= 500 {
        total = total + 10;
    }
    return Ok(total);
}

fn root_live_sensor_limit_exhausted() -> Result<success: Acc, failure: SensorError> effects io {
    let s1 = sensor_open() or return;
    let s2 = sensor_open() or return;
    let r1 = sensor_read(&s1) or return;
    let r2 = sensor_read(&s2) or return;
    if r1 <= r2 {
        return Ok(mk_acc(1));
    }
    return Ok(mk_acc(0));
}
"#;

// Verify Stage N2B-2a emission determinism, zero-libc compliance, zero-backtick
// C17 output, BowfinAbiV2 v4 trusted invocation metadata, and 3-way native
// custody parity across explicit_effects.bow, trusted_sensor.bow,
// sensor_finish.bow, sentinel.bow, and multi-sensor custody relays.
#[test]
fn stage_n2b2a_custody_sensor_demo_and_sentinel_emit_valid_ir_and_c17_and_match_three_way() {
    let sentinel_limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };

    let effects_src = include_str!("../../../examples/explicit_effects.bow");
    let trusted_src = include_str!("../../../examples/trusted_sensor.bow");
    let finish_src = include_str!("../../../examples/sensor_finish.bow");
    let sentinel_src = include_str!("../../../examples/sentinel.bow");

    let effects_exec =
        prepare_execution(effects_src, AdmissionLimits::default()).expect("explicit_effects");
    let sel_sample = Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["sample"]).unwrap();
    let trusted_exec =
        prepare_execution_with_profile(trusted_src, AdmissionLimits::default(), &sel_sample)
            .expect("trusted_sensor");
    let finish_exec =
        prepare_execution_with_profile(finish_src, AdmissionLimits::default(), &sel_sample)
            .expect("sensor_finish");
    let sel_sentinel = Selection::sensor_demo(Scenario::Critical, Grants::ALL, &["monitor"])
        .unwrap()
        .with_sensor_limit(1)
        .unwrap();
    let sentinel_exec =
        prepare_execution_with_profile(sentinel_src, sentinel_limits, &sel_sentinel)
            .expect("sentinel");

    let sel_relay = Selection::sensor_demo(
        Scenario::Warning,
        Grants::ALL,
        &[
            "root_relay_lifo_and_slot_reuse",
            "root_live_sensor_limit_exhausted",
        ],
    )
    .unwrap()
    .with_sensor_limit(2)
    .unwrap();
    let relay_exec = prepare_execution_with_profile(
        STAGE_N2B2A_CUSTODY_RELAY_SOURCE,
        sentinel_limits,
        &sel_relay,
    )
    .expect("custody relay fixture");

    let sel_limit1 = Selection::sensor_demo(
        Scenario::Sample,
        Grants::ALL,
        &["root_live_sensor_limit_exhausted"],
    )
    .unwrap()
    .with_sensor_limit(1)
    .unwrap();
    let limit1_exec = prepare_execution_with_profile(
        STAGE_N2B2A_CUSTODY_RELAY_SOURCE,
        sentinel_limits,
        &sel_limit1,
    )
    .expect("sensor_limit=1 overflow fixture");

    let modules: &[(&str, &CheckedExecutable, &str, bool)] = &[
        ("explicit_effects", &effects_exec, "demo", false),
        ("trusted_sensor", &trusted_exec, "sample", true),
        ("sensor_finish", &finish_exec, "sample", true),
        ("sentinel_critical", &sentinel_exec, "monitor", true),
        (
            "custody_relay",
            &relay_exec,
            "root_relay_lifo_and_slot_reuse",
            true,
        ),
        (
            "custody_limit1",
            &limit1_exec,
            "root_live_sensor_limit_exhausted",
            true,
        ),
    ];

    for &(label, exec, root, expects_trusted) in modules {
        let prepared = prepare_named_native_module_v2(exec, root)
            .unwrap_or_else(|e| panic!("prepare {label}::{root}: {e}"));
        assert_eq!(
            prepared.plan().trusted_profile.is_some(),
            expects_trusted,
            "{label}: trusted_profile presence mismatch"
        );
        let ir_a = prepared.emit_llvm_ir().expect("emit llvm A");
        let ir_b = prepared.emit_llvm_ir().expect("emit llvm B");
        assert_eq!(ir_a, ir_b, "{label}: non-deterministic LLVM IR");

        let c_a = prepared.emit_c17().expect("emit c17 A");
        let c_b = prepared.emit_c17().expect("emit c17 B");
        assert_eq!(c_a, c_b, "{label}: non-deterministic C17");

        audit_llvm_ir_zero_libc_and_abi(&ir_a, prepared.plan(), label);
        audit_c17_zero_libc_and_abi(&c_a, prepared.plan(), label);
        if expects_trusted {
            assert!(c_a.contains("bowfin_v2_trusted_invocations"));
            assert!(ir_a.contains("@bowfin_v2_trusted_invocations"));
        }
    }

    if resolve_pinned_llc(None).is_ok() && driver_resolve_gcc(None).is_ok() {
        let tc = AuthenticToolchain::resolve_and_stage("n2b2a-active-parity");
        for &(label, exec, root, _) in modules {
            verify_root_default_exact_and_n_minus_1_fuel(
                &tc,
                exec,
                root,
                &format!("n2b2a_active_{label}"),
            );
        }
    }
}

// Exhaustive toolchain-backed 3-way differential verification for Stage N2B-2a:
// - All 9 sensor-demo Scenarios on examples/sentinel.bow across sensor_limit 1 and 2
// - All 5 Scenarios on trusted_sensor.bow and all 7 Scenarios on sensor_finish.bow
// - Live Sensor count limit exhaustion (BowfinStatus::LimitStorage, exit code 1)
// - Step-by-step 1..=exact_fuel 3-way sweeps proving 1-to-1 span, live_sensors,
//   entries_high_water scan fuel, and audit_events parity at every fuel cut.
#[test]
#[ignore = "requires authentic llc (BOWFIN_LLC / llc-18 / llc) and gcc (BOWFIN_GCC / gcc); run with --ignored"]
fn three_way_stage_n2b2a_sentinel_scenarios_custody_relay_multi_finish_and_fuel_cut_matrix() {
    let tc = AuthenticToolchain::resolve_and_stage("n2b2a-matrix");
    let sentinel_limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };

    let trusted_src = include_str!("../../../examples/trusted_sensor.bow");
    let finish_src = include_str!("../../../examples/sensor_finish.bow");
    let sentinel_src = include_str!("../../../examples/sentinel.bow");

    let all_scenarios = [
        ("sample", Scenario::Sample),
        ("no_sensor", Scenario::NoSensor),
        ("open_io_fail", Scenario::OpenIoFailure),
        ("no_sample", Scenario::NoSample),
        ("read_io_fail", Scenario::ReadIoFailure),
        ("finish_io_fail", Scenario::FinishIoFailure),
        ("finish_partial_fail", Scenario::FinishPartialIoFailure),
        ("warning", Scenario::Warning),
        ("critical", Scenario::Critical),
    ];

    // 1. All 9 scenarios on sentinel.bow across sensor_limit 1 and 2.
    for &(sc_name, scenario) in &all_scenarios {
        for sensor_limit in [1usize, 2usize] {
            let sel = Selection::sensor_demo(scenario, Grants::ALL, &["monitor"])
                .unwrap()
                .with_sensor_limit(sensor_limit)
                .unwrap();
            let exec = prepare_execution_with_profile(sentinel_src, sentinel_limits, &sel)
                .expect("prepare sentinel scenario");
            let stem = format!("sentinel_{sc_name}_lim{sensor_limit}");
            let exact_fuel =
                verify_root_default_exact_and_n_minus_1_fuel(&tc, &exec, "monitor", &stem);

            // Step-by-step 1..=exact_fuel sweep on representative success and partial-failure runs.
            if matches!(
                (scenario, sensor_limit),
                (Scenario::Warning, 1)
                    | (Scenario::Critical, 2)
                    | (Scenario::NoSample, 1)
                    | (Scenario::FinishPartialIoFailure, 1)
            ) {
                let entry = exec.entry("monitor").unwrap();
                let prepared = tc.prepare_module(&exec, "monitor");
                let (llvm_bin, c_bin) =
                    tc.compile_both_backends(&prepared, &format!("{stem}_sweep"));
                for step_budget in 1..=exact_fuel {
                    assert_three_way_run(
                        &exec,
                        prepared.plan(),
                        entry,
                        &llvm_bin,
                        &c_bin,
                        ExecutionLimits {
                            steps: step_budget,
                            ..ExecutionLimits::default()
                        },
                        &format!("{stem}@sweep_{step_budget}_of_{exact_fuel}"),
                    );
                }
            }
        }
    }

    // 2. All 9 scenarios on trusted_sensor.bow and sensor_finish.bow, plus full fuel sweeps.
    for (file_tag, src) in [
        ("trusted_sensor", trusted_src),
        ("sensor_finish", finish_src),
    ] {
        for &(sc_name, scenario) in &all_scenarios {
            let sel = Selection::sensor_demo(scenario, Grants::ALL, &["sample"]).unwrap();
            let exec = prepare_execution_with_profile(src, AdmissionLimits::default(), &sel)
                .expect("prepare sensor example");
            let stem = format!("{file_tag}_{sc_name}");
            let exact_fuel =
                verify_root_default_exact_and_n_minus_1_fuel(&tc, &exec, "sample", &stem);

            if matches!(
                scenario,
                Scenario::Sample | Scenario::NoSample | Scenario::FinishPartialIoFailure
            ) {
                let entry = exec.entry("sample").unwrap();
                let prepared = tc.prepare_module(&exec, "sample");
                let (llvm_bin, c_bin) =
                    tc.compile_both_backends(&prepared, &format!("{stem}_sweep"));
                for step_budget in 1..=exact_fuel {
                    assert_three_way_run(
                        &exec,
                        prepared.plan(),
                        entry,
                        &llvm_bin,
                        &c_bin,
                        ExecutionLimits {
                            steps: step_budget,
                            ..ExecutionLimits::default()
                        },
                        &format!("{stem}@sweep_{step_budget}_of_{exact_fuel}"),
                    );
                }
            }
        }
    }

    // 3. Multi-sensor relay, LIFO reverse-init cleanup, first-vacated-slot reuse
    //    (entries_high_water == 2), and sensor_limit=1 live-sensor-count exhaustion,
    //    sweeping every fuel step 1..=exact_fuel on both roots!
    for (tag, limit, root) in [
        ("relay_lifo_reuse", 2usize, "root_relay_lifo_and_slot_reuse"),
        (
            "sensor_limit_exhaust",
            1usize,
            "root_live_sensor_limit_exhausted",
        ),
    ] {
        let sel = Selection::sensor_demo(Scenario::Warning, Grants::ALL, &[root])
            .unwrap()
            .with_sensor_limit(limit)
            .unwrap();
        let exec =
            prepare_execution_with_profile(STAGE_N2B2A_CUSTODY_RELAY_SOURCE, sentinel_limits, &sel)
                .expect("prepare custody relay root");
        let entry = exec.entry(root).unwrap();
        let prepared = tc.prepare_module(&exec, root);
        let (llvm_bin, c_bin) = tc.compile_both_backends(&prepared, tag);
        let exact_fuel = assert_three_way_run(
            &exec,
            prepared.plan(),
            entry,
            &llvm_bin,
            &c_bin,
            ExecutionLimits::default(),
            &format!("{tag}@default"),
        );
        for step_budget in 1..=exact_fuel {
            assert_three_way_run(
                &exec,
                prepared.plan(),
                entry,
                &llvm_bin,
                &c_bin,
                ExecutionLimits {
                    steps: step_budget,
                    ..ExecutionLimits::default()
                },
                &format!("{tag}@sweep_{step_budget}_of_{exact_fuel}"),
            );
        }
    }
}

// Fixture exercising opt-in linear must-consume records across Direct LLVM IR,
// Restricted C17, and the reference MIR interpreter with zero runtime drop flags.
const ISSUE_186A_LINEAR_CUSTODY_SOURCE: &str = r#"
// Domain ranges for 3-way linear custody differential parity.
type Amount = range 0..1000;
type Step = range 0..10 of Amount;
type ErrCode = range 1..9;

// Affine record alongside linear records to verify mixed modules stay zero-overhead.
record PlainNote {
    tag: Step
}

// Must-consume linear grant record.
linear record Grant {
    value: Amount,
    hops: Step
}

// Materialize domain values.
function mk_amount(a: Amount) -> Amount {
    return a;
}

function mk_step(s: Step) -> Step {
    return s;
}

function mk_err(e: ErrCode) -> ErrCode {
    return e;
}

// Wrap a Grant in an Ok Result.
function wrap_grant_ok(g: Grant) -> Result<success: Grant, failure: ErrCode> {
    return Ok(g);
}

// Read Grant fields through a shared borrow without consuming custody.
function inspect_grant(g: &Grant) -> Amount {
    return g.value + g.hops;
}

// Advance Grant fields through an exclusive borrow without consuming custody.
function advance_grant(g: &mutable Grant, delta: Step) {
    g.value = g.value + delta;
    g.hops += 1;
}

// Consume a Grant by value and return an updated linear Grant.
function relay_grant(g: Grant, bonus: Amount) -> Grant {
    let mutable next = g;
    next.value = next.value + bonus;
    next.hops += 1;
    return next;
}

// Fallible Grant consumer returning Result carrying a linear Grant on success.
function try_open_grant(allow: bool, seed: Amount) -> Result<success: Grant, failure: ErrCode> {
    if allow {
        return Ok(Grant { value: seed, hops: 1 });
    }
    return Error(mk_err(3));
}

// Positive 3-way root exercising borrows, Copy-field writes, IfValue, Result,
// or-return propagation, match arms, and multi-iteration while loop progression
// returning a consumed and transformed linear Grant.
function root_linear_pipeline_ok() -> Result<success: Grant, failure: ErrCode> {
    let _unused_affine = PlainNote { tag: 2 };
    let mutable rounds = mk_step(3);
    let mutable bonus_acc = mk_amount(0);
    while !(rounds == 0) {
        if rounds == 1 {
            let mutable g = try_open_grant(true, 50 + bonus_acc) or return;
            advance_grant(&mutable g, 5);
            let seen = inspect_grant(&g);
            let routed = if true {
                relay_grant(g, seen)
            } else {
                relay_grant(g, 1)
            };
            let wrapped = wrap_grant_ok(routed);
            match wrapped {
                Ok(final_grant) => {
                    return Ok(relay_grant(final_grant, 4));
                }
                Error(code) => {
                    return Error(code);
                }
            }
        }
        bonus_acc = bonus_acc + rounds;
        rounds = rounds - 1;
    }
    return Error(mk_err(9));
}

// Positive 3-way root exercising early Error propagation on Result<Grant, ErrCode>.
function root_linear_pipeline_propagated_err() -> Result<success: Grant, failure: ErrCode> {
    let acquired = try_open_grant(false, 30) or return;
    return Ok(relay_grant(acquired, 10));
}
"#;

// Verify deterministic Direct LLVM IR and Restricted C17 emission, zero-backtick
// C17 output, zero runtime cleanup thunks, and exact interpreter outputs for
// opt-in linear record custody programs.
#[test]
fn issue_186a_linear_records_emit_deterministic_zero_cleanup_ir_and_c17() {
    let limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };
    let exec = prepare_execution(ISSUE_186A_LINEAR_CUSTODY_SOURCE, limits)
        .expect("prepare linear custody differential fixture");

    for (root, expected_render) in [
        (
            "root_linear_pipeline_ok",
            "Ok(Grant { value: Amount(126), hops: Step(4) })",
        ),
        ("root_linear_pipeline_propagated_err", "Error(ErrCode(3))"),
    ] {
        let entry = exec.entry(root).expect("entry id");
        let val = execute(&exec, entry, ExecutionLimits::default()).expect("interpreter run");
        let rendered = exec.render_result(&val, 4096).expect("render result");
        assert_eq!(rendered, expected_render, "{root}");

        assert!(
            exec.cleanup_plans.is_empty()
                && exec.mir.functions().iter().all(|f| f.cleanup.is_none()),
            "Slice 1 linear records must not synthesize MIR cleanup::Flow or CleanupPlan entries"
        );
        let prepared = prepare_named_native_module_v2(&exec, root).expect("prepare native v2");
        assert!(
            prepared.plan().trusted_profile.is_none()
                && prepared
                    .plan()
                    .functions
                    .iter()
                    .all(|f| f.cleanup_params_lifo.is_empty()),
            "Slice 1 linear records must not introduce retained custody slots or parameter cleanup"
        );

        let ir_a = prepared.emit_llvm_ir().expect("emit llvm A");
        let ir_b = prepared.emit_llvm_ir().expect("emit llvm B");
        assert_eq!(ir_a, ir_b, "{root}: non-deterministic LLVM IR");

        let c_a = prepared.emit_c17().expect("emit c17 A");
        let c_b = prepared.emit_c17().expect("emit c17 B");
        assert_eq!(c_a, c_b, "{root}: non-deterministic C17");

        audit_llvm_ir_zero_libc_and_abi(&ir_a, prepared.plan(), root);
        audit_c17_zero_libc_and_abi(&c_a, prepared.plan(), root);
    }
}

// Verify live 3-way differential parity (Interpreter == Direct LLVM IR -O0 ==
// Restricted C17 -O0) and step-by-step fuel exhaustion parity across every step
// budget for opt-in linear must-consume record custody programs.
#[test]
#[ignore = "requires authentic llc (BOWFIN_LLC / llc-18 / llc) and gcc (BOWFIN_GCC / gcc); run with --ignored"]
fn three_way_issue_186a_linear_must_consume_custody_and_fuel_sweep() {
    let tc = AuthenticToolchain::resolve_and_stage("issue186a-linear");
    let limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };
    let exec = prepare_execution(ISSUE_186A_LINEAR_CUSTODY_SOURCE, limits)
        .expect("prepare linear custody differential fixture");

    for root in [
        "root_linear_pipeline_ok",
        "root_linear_pipeline_propagated_err",
    ] {
        let exact_fuel = verify_root_default_exact_and_n_minus_1_fuel(
            &tc,
            &exec,
            root,
            &format!("issue186a_{root}"),
        );
        let entry = exec.entry(root).unwrap();
        let prepared = tc.prepare_module(&exec, root);
        let (llvm_bin, c_bin) =
            tc.compile_both_backends(&prepared, &format!("issue186a_{root}_sweep"));
        for step_budget in 1..=exact_fuel {
            assert_three_way_run(
                &exec,
                prepared.plan(),
                entry,
                &llvm_bin,
                &c_bin,
                ExecutionLimits {
                    steps: step_budget,
                    ..ExecutionLimits::default()
                },
                &format!("issue186a_{root}@sweep_{step_budget}_of_{exact_fuel}"),
            );
        }
    }
}

// Multi-handle LSEC Part A (#186b) static on error compensation fixture exercising
// all 5 failure injection cuts plus inner/outer while-loop LIFO error propagation
// across Direct LLVM IR (-O0), Restricted C17 (-O0), and the reference Machine
// interpreter with zero runtime drop flags and zero backend changes.
const ISSUE_186B_LSEC_HEADER: &str = r#"
// Domain ranges and exact LIFO order canary guard for 3-way LSEC parity.
type Amount = range 0..1000;
type Step = range 0..30 of Amount;
type ErrCode = range 1..9;
type LifoGuard = range 1..1;

record TxBus {
    last_aborted: Step,
    aborted: Step,
    committed: Step,
    pings: Step
}

linear record TxSlot {
    id: Step,
    weight: Amount
}

function mk_step(s: Step) -> Step {
    return s;
}

function mk_err(e: ErrCode) -> ErrCode {
    return e;
}

function ping_bus(bus: &mutable TxBus) {
    bus.pings += 1;
}

function read_pings(bus: &TxBus) -> Step {
    return bus.pings;
}

function claim_tx(bus: &mutable TxBus, allow: bool, id: Step, weight: Amount, fail_code: ErrCode) -> Result<success: TxSlot, failure: ErrCode> {
    bus.pings += 1;
    if allow {
        return Ok(TxSlot { id: id, weight: weight });
    }
    return Error(fail_code);
}

function send_frame(bus: &mutable TxBus, allow: bool, payload: Amount, fail_code: ErrCode) -> Result<success: Amount, failure: ErrCode> {
    bus.pings += 1;
    if allow {
        return Ok(payload + bus.pings);
    }
    return Error(fail_code);
}

function commit_tx(bus: &mutable TxBus, slot: TxSlot) -> Amount {
    let TxSlot { id, weight } = slot;
    bus.committed += 1;
    return weight + id;
}

function commit_tx_void(bus: &mutable TxBus, slot: TxSlot) {
    let TxSlot { id: _id, weight: _w } = slot;
    bus.committed += 1;
}

function try_commit_tx(bus: &mutable TxBus, slot: TxSlot, fail_commit: bool) -> Result<success: Amount, failure: ErrCode> {
    let TxSlot { id, weight } = slot;
    let w = weight + id;
    if fail_commit {
        bus.last_aborted = mk_step(25);
        return Error(mk_err(5));
    }
    bus.committed += 1;
    return Ok(w);
}

function mk_lifo(v: LifoGuard) -> LifoGuard {
    return v;
}

function check_lifo_guard(v: LifoGuard) {
    let _v = v;
}

function abort_tx_checked(bus: &mutable TxBus, slot: TxSlot, expected_prev: Step) {
    if bus.last_aborted == expected_prev {
        check_lifo_guard(mk_lifo(1));
    } else {
        check_lifo_guard(mk_lifo(1) + mk_lifo(1));
    }
    let TxSlot { id: slot_id, weight: _w } = slot;
    bus.last_aborted = slot_id;
    bus.aborted += 1;
}
"#;

const ISSUE_186B_LSEC_CUTS_A: &str = r#"
// Cut 0: happy path claiming 3 linear handles, mutating &mutable bus in straight-line
// code while handlers are armed (L3), de-arming middle handle s2 early (L4), and
// committing all remaining handles with zero compensations executed (L1).
function root_lsec_cut0_all_commit_ok() -> Result<success: Amount, failure: ErrCode> {
    let mutable bus = TxBus { last_aborted: 0, aborted: 0, committed: 0, pings: 0 };
    let s1 = claim_tx(&mutable bus, true, 1, 10, 1) or return;
    on error abort_tx_checked(&mutable bus, s1, 3);
    ping_bus(&mutable bus);

    let s2 = claim_tx(&mutable bus, true, 2, 20, 2) or return;
    on error abort_tx_checked(&mutable bus, s2, 9);
    let seen = read_pings(&bus);
    let c2 = commit_tx(&mutable bus, s2);

    let s3 = claim_tx(&mutable bus, true, 3, 30, 3) or return;
    on error abort_tx_checked(&mutable bus, s3, 0);
    let frame = send_frame(&mutable bus, true, 40, 4) or return;

    let c3 = commit_tx(&mutable bus, s3);
    let c1 = commit_tx(&mutable bus, s1);
    if bus.aborted == 0 { check_lifo_guard(mk_lifo(1)); } else { check_lifo_guard(mk_lifo(1) + mk_lifo(1)); }
    return Ok(c1 + c2 + c3 + frame + seen + bus.committed);
}

// Cut 1: error before first linear claim runs zero compensations.
function root_lsec_cut1_before_first_claim_err() -> Result<success: Amount, failure: ErrCode> {
    let mutable bus = TxBus { last_aborted: 0, aborted: 0, committed: 0, pings: 0 };
    let s1 = claim_tx(&mutable bus, false, 1, 10, 1) or return;
    on error abort_tx_checked(&mutable bus, s1, 0);
    return Ok(commit_tx(&mutable bus, s1));
}

"#;

const ISSUE_186B_LSEC_CUTS_A2: &str = r#"
// Cut 2: 2 live handles abort in strict LIFO order (0 -> 2 -> 1) when 3rd claim fails.
function root_lsec_cut2_two_handles_lifo_err() -> Result<success: Amount, failure: ErrCode> {
    let mutable bus = TxBus { last_aborted: 0, aborted: 0, committed: 0, pings: 0 };
    let s1 = claim_tx(&mutable bus, true, 1, 10, 1) or return;
    on error abort_tx_checked(&mutable bus, s1, 2);
    let s2 = claim_tx(&mutable bus, true, 2, 20, 2) or return;
    on error abort_tx_checked(&mutable bus, s2, 0);
    ping_bus(&mutable bus);
    let s3 = claim_tx(&mutable bus, false, 3, 30, 2) or return;
    commit_tx_void(&mutable bus, s3);
    commit_tx_void(&mutable bus, s2);
    return Ok(commit_tx(&mutable bus, s1));
}

// Cut 3: 3 live handles abort in strict LIFO order (0 -> 3 -> 2 -> 1) on send failure.
function root_lsec_cut3_three_handles_lifo_err() -> Result<success: Amount, failure: ErrCode> {
    let mutable bus = TxBus { last_aborted: 0, aborted: 0, committed: 0, pings: 0 };
    let s1 = claim_tx(&mutable bus, true, 1, 10, 1) or return;
    on error abort_tx_checked(&mutable bus, s1, 2);
    let s2 = claim_tx(&mutable bus, true, 2, 20, 2) or return;
    on error abort_tx_checked(&mutable bus, s2, 3);
    let s3 = claim_tx(&mutable bus, true, 3, 30, 3) or return;
    on error abort_tx_checked(&mutable bus, s3, 0);
    let frame = send_frame(&mutable bus, false, 40, 3) or return;
    commit_tx_void(&mutable bus, s3);
    commit_tx_void(&mutable bus, s2);
    let c1 = commit_tx(&mutable bus, s1);
    return Ok(c1 + frame);
}
"#;

const ISSUE_186B_LSEC_CUTS_B: &str = r#"
// Cut 4: middle handle s2 commits and de-arms before s3 is claimed, so send failure
// runs s3 then s1 (0 -> 3 -> 1) while skipping de-armed s2.
function root_lsec_cut4_partial_commit_dearms_middle_err() -> Result<success: Amount, failure: ErrCode> {
    let mutable bus = TxBus { last_aborted: 0, aborted: 0, committed: 0, pings: 0 };
    let s1 = claim_tx(&mutable bus, true, 1, 10, 1) or return;
    on error abort_tx_checked(&mutable bus, s1, 3);
    let s2 = claim_tx(&mutable bus, true, 2, 20, 2) or return;
    on error abort_tx_checked(&mutable bus, s2, 9);
    commit_tx_void(&mutable bus, s2);
    let s3 = claim_tx(&mutable bus, true, 3, 30, 3) or return;
    on error abort_tx_checked(&mutable bus, s3, 0);
    let frame = send_frame(&mutable bus, false, 40, 4) or return;
    commit_tx_void(&mutable bus, s3);
    let c1 = commit_tx(&mutable bus, s1);
    return Ok(c1 + frame);
}

// Cut 5: fallible consuming call try_commit_tx consumes s2 BEFORE or return evaluates
// (setting last_aborted = 25 and returning Error(5)), so s2 is already de-armed on
// the propagation edge and only s1 aborts (25 -> 1).
function root_lsec_cut5_fallible_commit_dearms_before_propagate_err() -> Result<success: Amount, failure: ErrCode> {
    let mutable bus = TxBus { last_aborted: 0, aborted: 0, committed: 0, pings: 0 };
    let s1 = claim_tx(&mutable bus, true, 1, 10, 1) or return;
    on error abort_tx_checked(&mutable bus, s1, 25);
    let s2 = claim_tx(&mutable bus, true, 2, 20, 2) or return;
    on error abort_tx_checked(&mutable bus, s2, 0);
    let committed = try_commit_tx(&mutable bus, s2, true) or return;
    let c1 = commit_tx(&mutable bus, s1);
    return Ok(c1 + committed);
}

// Cut 6 (loop LIFO): outer handle armed outside while loop + inner handle armed
// inside while loop. Iteration 1 commits inner handle; iteration 2 fails inside
// the loop and aborts inner (0 -> 7) followed by outer (7 -> 1).
function root_lsec_loop_inner_outer_lifo_err() -> Result<success: Amount, failure: ErrCode> {
    let mutable bus = TxBus { last_aborted: 0, aborted: 0, committed: 0, pings: 0 };
    let outer = claim_tx(&mutable bus, true, 1, 10, 1) or return;
    on error abort_tx_checked(&mutable bus, outer, 7);
    let mutable round = mk_step(1);
    while round <= 2 {
        let inner = claim_tx(&mutable bus, true, 7, 15, 2) or return;
        on error abort_tx_checked(&mutable bus, inner, 0);
        let ok_now = round == 1;
        let _frame = send_frame(&mutable bus, ok_now, 5, 6) or return;
        commit_tx_void(&mutable bus, inner);
        round += 1;
    }
    return Ok(commit_tx(&mutable bus, outer));
}
"#;

// Verify statically pruned per-site LIFO MIR error_target lowering, zero CleanupPlan / zero
// parameter-cleanup overhead, deterministic Direct LLVM IR and Restricted C17
// emission, zero-backtick C17 comments, and exact reference interpreter outcomes
// across all 7 LSEC Part A (#186b) multi-handle and loop roots.
#[test]
fn issue_186b_lsec_on_error_emits_deduplicated_lifo_error_blocks_and_deterministic_code() {
    let limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };
    let src_a = format!("{ISSUE_186B_LSEC_HEADER}\n{ISSUE_186B_LSEC_CUTS_A}");
    let src_a2 = format!("{ISSUE_186B_LSEC_HEADER}\n{ISSUE_186B_LSEC_CUTS_A2}");
    let src_b = format!("{ISSUE_186B_LSEC_HEADER}\n{ISSUE_186B_LSEC_CUTS_B}");
    let exec_a = prepare_execution(&src_a, limits).expect("prepare Issue 186b fixture A");
    let exec_a2 = prepare_execution(&src_a2, limits).expect("prepare Issue 186b fixture A2");
    let exec_b = prepare_execution(&src_b, limits).expect("prepare Issue 186b fixture B");

    for exec in [&exec_a, &exec_a2, &exec_b] {
        assert!(
            exec.cleanup_plans.is_empty()
                && exec.mir.functions().iter().all(|f| f.cleanup.is_none()),
            "Issue 186b LSEC Part A must not synthesize CleanupPlan or MIR cleanup::Flow metadata"
        );
    }

    let cut4_id = exec_b
        .entry("root_lsec_cut4_partial_commit_dearms_middle_err")
        .unwrap();
    let cut4_mir = exec_b
        .mir
        .functions()
        .iter()
        .find(|f| f.function() == cut4_id)
        .unwrap();
    let cut4_err_counts: Vec<usize> = cut4_mir
        .blocks()
        .filter_map(|(_, block)| match block.terminator() {
            crate::mir::Terminator::Propagate { error_target, .. } => {
                Some(cut4_mir.block(*error_target).statements().len())
            }
            _ => None,
        })
        .collect();
    assert_eq!(cut4_err_counts, vec![0, 1, 1, 2]);

    let suites: &[(&CheckedExecutable, &[(&str, &str)])] = &[
        (
            &exec_a,
            &[
                ("root_lsec_cut0_all_commit_ok", "Ok(Amount(117))"),
                ("root_lsec_cut1_before_first_claim_err", "Error(ErrCode(1))"),
            ],
        ),
        (
            &exec_a2,
            &[
                ("root_lsec_cut2_two_handles_lifo_err", "Error(ErrCode(2))"),
                ("root_lsec_cut3_three_handles_lifo_err", "Error(ErrCode(3))"),
            ],
        ),
        (
            &exec_b,
            &[
                (
                    "root_lsec_cut4_partial_commit_dearms_middle_err",
                    "Error(ErrCode(4))",
                ),
                (
                    "root_lsec_cut5_fallible_commit_dearms_before_propagate_err",
                    "Error(ErrCode(5))",
                ),
                ("root_lsec_loop_inner_outer_lifo_err", "Error(ErrCode(6))"),
            ],
        ),
    ];

    for &(exec, roots) in suites {
        for &(root, expected_render) in roots {
            let entry = exec.entry(root).expect("entry id");
            let val = execute(exec, entry, ExecutionLimits::default()).expect("interpreter run");
            let rendered = exec.render_result(&val, 4096).expect("render result");
            assert_eq!(rendered, expected_render, "{root}");

            let prepared = prepare_named_native_module_v2(exec, root).expect("prepare native v2");
            assert!(
                prepared.plan().trusted_profile.is_none()
                    && prepared
                        .plan()
                        .functions
                        .iter()
                        .all(|f| f.cleanup_params_lifo.is_empty()),
                "Issue 186b LSEC Part A must leave NativePlanV2 cleanup tables empty"
            );

            let ir_a = prepared.emit_llvm_ir().expect("emit llvm A");
            let ir_b = prepared.emit_llvm_ir().expect("emit llvm B");
            assert_eq!(ir_a, ir_b, "{root}: non-deterministic LLVM IR");

            let c_a = prepared.emit_c17().expect("emit c17 A");
            let c_b = prepared.emit_c17().expect("emit c17 B");
            assert_eq!(c_a, c_b, "{root}: non-deterministic C17");
            assert!(
                !c_a.contains('\x60'),
                "{root}: emitted C17 contains backtick"
            );

            audit_llvm_ir_zero_libc_and_abi(&ir_a, prepared.plan(), root);
            audit_c17_zero_libc_and_abi(&c_a, prepared.plan(), root);
        }
    }
}

// Verify live 3-way native differential parity (Interpreter == Direct LLVM IR -O0 ==
// Restricted C17 -O0) and exhaustive step-by-step fuel exhaustion parity across all
// 7 LSEC Part A (#186b) multi-handle LIFO cuts, static de-arming cuts, and while-loop
// inner/outer LIFO error propagation roots.
#[test]
#[ignore = "requires authentic llc (BOWFIN_LLC / llc-18 / llc) and gcc (BOWFIN_GCC / gcc); run with --ignored"]
fn three_way_issue_186b_lsec_on_error_lifo_cuts_and_fuel_sweep() {
    let tc = AuthenticToolchain::resolve_and_stage("issue186b-lsec");
    let limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };
    let src_a = format!("{ISSUE_186B_LSEC_HEADER}\n{ISSUE_186B_LSEC_CUTS_A}");
    let src_a2 = format!("{ISSUE_186B_LSEC_HEADER}\n{ISSUE_186B_LSEC_CUTS_A2}");
    let src_b = format!("{ISSUE_186B_LSEC_HEADER}\n{ISSUE_186B_LSEC_CUTS_B}");
    let exec_a = prepare_execution(&src_a, limits).expect("prepare Issue 186b fixture A");
    let exec_a2 = prepare_execution(&src_a2, limits).expect("prepare Issue 186b fixture A2");
    let exec_b = prepare_execution(&src_b, limits).expect("prepare Issue 186b fixture B");

    let suites: &[(&CheckedExecutable, &[&str])] = &[
        (
            &exec_a,
            &[
                "root_lsec_cut0_all_commit_ok",
                "root_lsec_cut1_before_first_claim_err",
            ],
        ),
        (
            &exec_a2,
            &[
                "root_lsec_cut2_two_handles_lifo_err",
                "root_lsec_cut3_three_handles_lifo_err",
            ],
        ),
        (
            &exec_b,
            &[
                "root_lsec_cut4_partial_commit_dearms_middle_err",
                "root_lsec_cut5_fallible_commit_dearms_before_propagate_err",
                "root_lsec_loop_inner_outer_lifo_err",
            ],
        ),
    ];

    for &(exec, roots) in suites {
        for &root in roots {
            let exact_fuel = verify_root_default_exact_and_n_minus_1_fuel(
                &tc,
                exec,
                root,
                &format!("issue186b_{root}"),
            );
            let entry = exec.entry(root).unwrap();
            let prepared = tc.prepare_module(exec, root);
            let (llvm_bin, c_bin) =
                tc.compile_both_backends(&prepared, &format!("issue186b_{root}_sweep"));
            for step_budget in 1..=exact_fuel {
                assert_three_way_run(
                    exec,
                    prepared.plan(),
                    entry,
                    &llvm_bin,
                    &c_bin,
                    ExecutionLimits {
                        steps: step_budget,
                        ..ExecutionLimits::default()
                    },
                    &format!("issue186b_{root}@sweep_{step_budget}_of_{exact_fuel}"),
                );
            }
        }
    }
}
