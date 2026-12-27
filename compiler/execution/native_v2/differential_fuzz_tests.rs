//! Issue #228 Tier 2 zero-dependency grammar-aware 3-way native differential
//! fuzzer (Reference Machine Interpreter vs Direct LLVM IR -O0 shared object vs
//! Restricted C17 -O0 shared object).
//!
//! Architecture and invariants:
//! - Controlled deterministically by BOWFIN_FUZZ_SEED (default 2112),
//!   BOWFIN_FUZZ_CASES (default 50), and optional BOWFIN_FUZZ_ONLY_CASE for
//!   one-command single-case replay, with zero external crate dependencies.
//! - Precompiles bowfin_rt_v2.c once per fuzz run with -fPIC,
//!   -DBOWFIN_RT_V2_SHARED_OBJECT, and -DBOWFIN_RT_V2_NO_MAIN, then links each
//!   generated Direct LLVM (-O0) and Restricted C17 (-O0) module object against
//!   that shared runtime object and loads both artifacts in-process via
//!   NativeExecutionSessionV2::from_shared_object (~60 ms per case).
//! - Exercises all four Stage N2B-2 skeleton families:
//!   1. RangeAndShortCircuit: named ranges, nominal subranges, short-circuiting
//!      && and || with observable side effects, skipped range-trap bombs, and
//!      controlled narrow and 128-bit wide range traps.
//!   2. MonotoneWhileBreakContinue: monotone counting-up and counting-down outer
//!      and nested inner while loops with break, continue, mutable reference
//!      dereference updates, shared borrows, and iteration-local plus post-loop
//!      owned record replacement.
//!   3. ResultMatchAndOrReturn: single-layer and nested two-layer Result types,
//!      exhaustive match recovery and re-wrapping, and multi-hop or return
//!      error propagation with observable pre-propagation state mutations.
//!   4. RecordLinearDestructuringBorrowsAndLsec: ordinary and opt-in linear
//!      records, explicit destructuring, shared and mutable borrows, static
//!      de-arming on consumption, loop-scoped inner/outer obligations, and
//!      canary-verified strict LIFO on error compensation chains.
//! - Verifies exact 3-way parity across primary outcomes (completed values and
//!   traps/stops), rendered strings, exact execution fuel spent (proven to the
//!   single fuel unit via N and N - 1 boundary runs plus mid-run fuel cuts),
//!   zero-interpreter-execution proof on native runs, session tail zeroing, and
//!   zero 0x60 Markdown backtick bytes across emitted code, rendered outputs,
//!   and negative-mutation frontend diagnostics.
//! - Formats a self-contained Bowfin reproducer beginning with a BED-037
//!   top-line comment header alongside exact BOWFIN_FUZZ_SEED and case index
//!   replay metadata whenever any check fails.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::execution::{
    execute, execution_observations, machine_steps, prepare_execution, render_admission_error,
    reset_execution_observations, AdmissionLimits, CheckedExecutable, ExecutionError,
    ExecutionLimits, ExecutionResult, NativeBackend, NativeExecutionSessionV2, RangeValue,
    ResultPayload, RuntimeValue,
};
use crate::hir::FieldId;
use crate::{compile_source, compile_source_with_facts, FrontendError};

use super::abi::{NativeTarget, ObjectFormat, BOWFIN_ABI_V2_VERSION};
use super::differential_tests::assert_three_way_run;
use super::driver::{resolve_authentic_gcc, resolve_authentic_gcc_for_target, resolve_pinned_llc};
use super::pe_audit::{audit_coff_object_bytes, audit_pe_coff_executable_bytes};
use super::{
    prepare_named_native_module_v2, prepare_named_native_module_v2_for_target,
    PreparedNativeModuleV2, BOWFIN_RT_V2_C, BOWFIN_RT_V2_H,
};

// Monotonic counter ensuring concurrent or repeated scratch workspaces never collide.
static TIER2_SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);

// Default deterministic master seed shared across Tier 1 and Tier 2 fuzzers.
const DEFAULT_FUZZ_SEED: u64 = 2112;

// Default number of live 3-way native differential cases per fuzz run.
const DEFAULT_FUZZ_CASES: usize = 50;

// Numeric ASCII byte for the grave accent / Markdown backtick delimiter, tested
// as a byte constant so this file contains zero 0x60 bytes in source or comments.
const BACKTICK_BYTE: u8 = 0x60;

// Domain-separation salt mixed into SplitMix64::for_case for Tier 2 synthesis.
const TIER2_STREAM_TAG: u64 = 0x5432_4e32_4232_465a;

// Rendered output byte allowance used when comparing value and error rendering
// across the three execution backends.
const FUZZ_RENDER_ALLOWANCE: usize = 65_536;

// Pure-Rust deterministic 64-bit SplitMix64 PRNG with zero generic parameters
// so it satisfies TC-001 (scripts/verify-rustc-164250.py).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    // Construct a SplitMix64 state directly from a 64-bit seed integer.
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    // Derive an independent deterministic PRNG stream for case_index so any
    // failing case replays identically in O(1) via BOWFIN_FUZZ_ONLY_CASE.
    fn for_case(master_seed: u64, case_index: usize) -> Self {
        let mut header = Self::new(master_seed ^ TIER2_STREAM_TAG);
        let mixed = header.next_u64();
        let mut rng = Self::new(mixed ^ (case_index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let _ = rng.next_u64();
        rng
    }

    // Advance internal Weyl state and apply Stafford Mix13 bit mixing.
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    // Sample an index uniformly modulo upper_exclusive (requires upper_exclusive > 0).
    fn next_usize(&mut self, upper_exclusive: usize) -> usize {
        assert!(
            upper_exclusive > 0,
            "SplitMix64::next_usize upper bound must be positive"
        );
        (self.next_u64() % (upper_exclusive as u64)) as usize
    }

    // Sample a boolean value from the top bit of next_u64.
    fn next_bool(&mut self) -> bool {
        (self.next_u64() >> 63) != 0
    }

    // Sample a signed 64-bit integer uniformly from the inclusive range min..=max.
    fn next_i64_inclusive(&mut self, min: i64, max: i64) -> i64 {
        assert!(
            min <= max,
            "SplitMix64::next_i64_inclusive requires min <= max"
        );
        let span = (i128::from(max) - i128::from(min) + 1) as u128;
        let offset = u128::from(self.next_u64()) % span;
        (i128::from(min) + (offset as i128)) as i64
    }
}

// Environment-driven configuration for Tier 2 differential fuzz runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tier2FuzzConfig {
    seed: u64,
    cases: usize,
    only_case: Option<usize>,
}

impl Tier2FuzzConfig {
    // Load BOWFIN_FUZZ_SEED (default 2112), BOWFIN_FUZZ_CASES (default 50), and
    // optional BOWFIN_FUZZ_ONLY_CASE from environment variables, panicking
    // fail-closed on malformed values.
    fn from_env() -> Self {
        let seed_raw = env::var("BOWFIN_FUZZ_SEED").ok();
        let cases_raw = env::var("BOWFIN_FUZZ_CASES").ok();
        let only_raw = env::var("BOWFIN_FUZZ_ONLY_CASE").ok();
        Self::parse_values(
            seed_raw.as_deref(),
            cases_raw.as_deref(),
            only_raw.as_deref(),
        )
        .unwrap_or_else(|msg| panic!("invalid Tier 2 fuzz environment configuration: {msg}"))
    }

    // Parse optional seed, case count, and single-case replay strings cleanly.
    fn parse_values(
        seed_raw: Option<&str>,
        cases_raw: Option<&str>,
        only_raw: Option<&str>,
    ) -> Result<Self, String> {
        let seed = match seed_raw {
            None => DEFAULT_FUZZ_SEED,
            Some(raw) => {
                let trimmed = raw.trim();
                if let Some(hex) = trimmed
                    .strip_prefix("0x")
                    .or_else(|| trimmed.strip_prefix("0X"))
                {
                    u64::from_str_radix(hex, 16)
                        .map_err(|_| format!("BOWFIN_FUZZ_SEED invalid hex integer '{trimmed}'"))?
                } else {
                    trimmed.parse::<u64>().map_err(|_| {
                        format!("BOWFIN_FUZZ_SEED invalid decimal integer '{trimmed}'")
                    })?
                }
            }
        };
        let cases = match cases_raw {
            None => DEFAULT_FUZZ_CASES,
            Some(raw) => {
                let trimmed = raw.trim();
                let parsed = trimmed.parse::<usize>().map_err(|_| {
                    format!("BOWFIN_FUZZ_CASES must be a positive integer, got '{trimmed}'")
                })?;
                if parsed == 0 {
                    return Err("BOWFIN_FUZZ_CASES must be at least 1, got 0".to_owned());
                }
                parsed
            }
        };
        let only_case = match only_raw {
            None => None,
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err("BOWFIN_FUZZ_ONLY_CASE cannot be empty when set".to_owned());
                }
                let parsed = trimmed.parse::<usize>().map_err(|_| {
                    format!("BOWFIN_FUZZ_ONLY_CASE must be a non-negative integer, got '{trimmed}'")
                })?;
                Some(parsed)
            }
        };
        Ok(Self {
            seed,
            cases,
            only_case,
        })
    }

    // Produce the ordered list of case indices to execute for this fuzz run.
    fn case_indices(self) -> Vec<usize> {
        if let Some(single) = self.only_case {
            vec![single]
        } else {
            (0..self.cases).collect()
        }
    }
}

// The four Stage N2B-2 semantic skeleton families required by Issue #228.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SkeletonFamily {
    RangeAndShortCircuit,
    MonotoneWhileBreakContinue,
    ResultMatchAndOrReturn,
    RecordLinearDestructuringBorrowsAndLsec,
}

impl SkeletonFamily {
    // Deterministically map case_index across all four skeleton families in
    // round-robin order so every 4 consecutive indices cover every family.
    const fn from_case_index(case_index: usize) -> Self {
        match case_index % 4 {
            0 => Self::RangeAndShortCircuit,
            1 => Self::MonotoneWhileBreakContinue,
            2 => Self::ResultMatchAndOrReturn,
            _ => Self::RecordLinearDestructuringBorrowsAndLsec,
        }
    }

    // Return a plain-English hyphenated identifier suitable for BED-037 headers
    // and diagnostic failure labels.
    const fn slug(self) -> &'static str {
        match self {
            Self::RangeAndShortCircuit => "range-short-circuit",
            Self::MonotoneWhileBreakContinue => "monotone-while-break-continue",
            Self::ResultMatchAndOrReturn => "result-match-or-return",
            Self::RecordLinearDestructuringBorrowsAndLsec => "record-linear-destructuring-lsec",
        }
    }
}

// Synthesized positive Tier 2 fuzz case paired with its deterministic negative
// fault-mutation companion for zero-backtick rejection verification.
#[derive(Clone, Debug)]
struct GeneratedTier2Case {
    seed: u64,
    case_index: usize,
    family: SkeletonFamily,
    source: String,
    negative_mutation: String,
}

// Format the mandatory BED-037 top-line comment header for a generated Bowfin
// source file, providing seed, case index, skeleton family, and exact replay
// command in plain comment prose with zero Markdown backticks.
fn build_bed037_reproducer_header(seed: u64, case_index: usize, family: SkeletonFamily) -> String {
    format!(
        "// BED-037 Tier 2 native differential fuzz reproducer (seed {seed}, case {case_index}, family {slug}).\n\
// One-command replay: BOWFIN_FUZZ_SEED={seed} BOWFIN_FUZZ_ONLY_CASE={case_index} cargo test --locked --package bowfin-compiler --lib -j 2 execution::native_v2::differential_fuzz_tests::three_way_tier2_differential_fuzzer_across_all_four_skeleton_families -- --ignored --test-threads=1\n\
// Standalone CLI run: bowfin run repro.bow --function fuzz_root\n\n",
        slug = family.slug()
    )
}

// Render a complete, copy-pasteable failure report containing the exact
// BOWFIN_FUZZ_SEED, case index, engine observations, and self-contained Bowfin
// source with its BED-037 top-line comment header.
fn format_tier2_reproducer_report(case: &GeneratedTier2Case, failure_detail: &str) -> String {
    format!(
        "Tier 2 3-way native differential fuzzer failure\n\
BOWFIN_FUZZ_SEED={seed}\n\
case index={idx}\n\
skeleton family={slug}\n\
replay: BOWFIN_FUZZ_SEED={seed} BOWFIN_FUZZ_ONLY_CASE={idx} cargo test --locked --package bowfin-compiler --lib -j 2 execution::native_v2::differential_fuzz_tests::three_way_tier2_differential_fuzzer_across_all_four_skeleton_families -- --ignored --test-threads=1\n\
detail: {failure_detail}\n\
=== BEGIN SELF-CONTAINED BOWFIN REPRODUCER ===\n\
{src}\
=== END SELF-CONTAINED BOWFIN REPRODUCER ===",
        seed = case.seed,
        idx = case.case_index,
        slug = case.family.slug(),
        src = case.source,
    )
}

// Admission limits sized for generated multi-function Stage N2B-2 programs while
// remaining strictly within AdmissionLimits::MAX.
fn tier2_admission_limits() -> AdmissionLimits {
    AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    }
}

// Generate a complete, self-contained, Stage N2B-2 admitted Bowfin program and
// its companion negative mutation for (seed, case_index).
fn generate_tier2_case(seed: u64, case_index: usize) -> GeneratedTier2Case {
    let family = SkeletonFamily::from_case_index(case_index);
    let mut rng = SplitMix64::for_case(seed, case_index);
    let header = build_bed037_reproducer_header(seed, case_index, family);
    let (body, negative_mutation) = match family {
        SkeletonFamily::RangeAndShortCircuit => {
            generate_family_range_short_circuit(&header, &mut rng)
        }
        SkeletonFamily::MonotoneWhileBreakContinue => {
            generate_family_monotone_while(&header, &mut rng)
        }
        SkeletonFamily::ResultMatchAndOrReturn => {
            generate_family_result_match_or_return(&header, &mut rng)
        }
        SkeletonFamily::RecordLinearDestructuringBorrowsAndLsec => {
            generate_family_record_linear_lsec(&header, &mut rng)
        }
    };
    debug_assert!(
        !body.as_bytes().contains(&BACKTICK_BYTE),
        "generated positive Tier 2 source must contain zero 0x60 bytes"
    );
    debug_assert!(
        !negative_mutation.as_bytes().contains(&BACKTICK_BYTE),
        "generated negative Tier 2 mutation must contain zero 0x60 bytes"
    );
    GeneratedTier2Case {
        seed,
        case_index,
        family,
        source: body,
        negative_mutation,
    }
}

// Family (a): range and nominal subrange arithmetic combined with short-circuit
// && and || trees, side-effecting RHS probe calls, skipped range-trap bombs,
// and controlled narrow or 128-bit wide range-trap outcomes.
fn generate_family_range_short_circuit(header: &str, rng: &mut SplitMix64) -> (String, String) {
    let a0 = rng.next_i64_inclusive(-60, 60);
    let b0 = rng.next_i64_inclusive(-60, 60);
    let d1 = rng.next_i64_inclusive(1, 12);
    let d2 = rng.next_i64_inclusive(1, 12);
    let d3 = rng.next_i64_inclusive(1, 12);
    let thresh_a = rng.next_i64_inclusive(-40, 40);
    let thresh_b = rng.next_i64_inclusive(-40, 40);
    let flip_a = if rng.next_bool() { "true" } else { "false" };
    let flip_b = if rng.next_bool() { "true" } else { "false" };
    let trap_mode = rng.next_usize(7);

    // Submodes 0..=4 complete normally while guarding trap bombs behind false && ...
    // and true || ... short-circuit arms; submode 5 triggers an exact narrow
    // TightVal trap; submode 6 triggers an exact 128-bit wide trap outside i64.
    let tail_stmt = match trap_mode {
        5 => "    let _narrow_trap = bomb_tight(mk_tight(18), mk_tight(19));\n",
        6 => "    let _wide_trap = trigger_wide_trap(mk_wide(9223372036854775700), mk_wide(-9223372036854775700));\n",
        _ => "",
    };

    let return_record_expr = if rng.next_bool() {
        "ShortSummary { flags: flags, probes: probes, score: acc }"
    } else {
        "ShortSummary { score: acc, probes: probes, flags: flags }"
    };

    let source = format!(
        r#"{header}// Primary signed integer domain for arithmetic and accumulator state.
type SpanVal = range -400..400;

// Nominal subrange nested inside SpanVal for bounded step deltas.
type StepVal = range -25..25 of SpanVal;

// Narrow signed range used to verify short-circuit arms skip traps.
type TightVal = range -25..25;

// Near-full 64-bit signed range used to exercise 128-bit trap witnesses.
type WideVal = range -9223372036854775800..9223372036854775800;

// Output record capturing arithmetic score, probe count, and boolean flags.
record ShortSummary {{
    score: SpanVal,
    probes: SpanVal,
    flags: SpanVal
}}

// Form a typed SpanVal from a literal.
function mk_span(v: SpanVal) -> SpanVal {{ return v; }}

// Form a typed StepVal nominal subrange value from a literal.
function mk_step(v: StepVal) -> StepVal {{ return v; }}

// Form a typed TightVal from a literal.
function mk_tight(v: TightVal) -> TightVal {{ return v; }}

// Form a typed WideVal from a literal.
function mk_wide(v: WideVal) -> WideVal {{ return v; }}

// Mutate *probes by delta and return verdict so skipped RHS calls are observable.
function bump_probe(probes: &mutable SpanVal, delta: StepVal, verdict: bool) -> bool {{
    *probes = *probes + delta;
    return verdict;
}}

// Compute x + y in TightVal and return true; traps if evaluated out of -25..25.
function bomb_tight(x: TightVal, y: TightVal) -> bool {{
    let sum = x + y;
    return sum <= 25;
}}

// Compute hi - lo in WideVal to exercise 128-bit wide range-trap witnesses.
function trigger_wide_trap(hi: WideVal, lo: WideVal) -> WideVal {{
    return hi - lo;
}}

// Root entry combining nominal subrange arithmetic and short-circuit diamonds.
function fuzz_root() -> ShortSummary {{
    let mutable acc = mk_span({a0}) + mk_step({d1});
    let mutable probes = mk_span(0);
    let mutable flags = mk_span(0);
    let other = mk_span({b0}) - mk_step({d2});
    let guard_one = (acc <= mk_span({thresh_a})) && bump_probe(&mutable probes, mk_step({d1}), {flip_a});
    let guard_two = (other <= mk_span({thresh_b})) || bump_probe(&mutable probes, mk_step({d2}), {flip_b});
    let skipped_and = false && bomb_tight(mk_tight(20), mk_tight(20));
    let skipped_or = true || bomb_tight(mk_tight(-20), mk_tight(-20));
    let nested = (guard_one || (!guard_two && bump_probe(&mutable probes, mk_step({d3}), true))) && (skipped_or && !skipped_and);
    if nested == true {{
        acc += mk_step({d3});
        flags += 4;
    }} else {{
        acc = acc - mk_step({d1});
        flags += 1;
    }}
    let delta_pick = if guard_one == guard_two {{ mk_span(7) }} else {{ mk_span(-5) }};
    acc = acc + delta_pick;
{tail_stmt}    return {return_record_expr};
}}
"#
    );

    // Negative mutation: strip mutable from probes while passing &mutable probes.
    let negative = source.replace(
        "let mutable probes = mk_span(0);",
        "let probes = mk_span(0);",
    );
    assert_ne!(source, negative);
    (source, negative)
}

// Family (b): monotone outer and nested inner while loops with break and
// continue, mutable reference dereference updates, shared borrows, and
// iteration-local plus post-loop owned record replacement.
fn generate_family_monotone_while(header: &str, rng: &mut SplitMix64) -> (String, String) {
    let outer_limit = rng.next_i64_inclusive(3, 9);
    let inner_limit = rng.next_i64_inclusive(2, 6);
    let skip_at = rng.next_i64_inclusive(1, outer_limit);
    let break_outer_at = rng.next_i64_inclusive(2, outer_limit + 1);
    let inner_break_at = rng.next_i64_inclusive(1, inner_limit + 1);
    let step_gain = rng.next_i64_inclusive(-7, 11);
    let init_acc = rng.next_i64_inclusive(-50, 50);
    let count_down = rng.next_bool();

    let (outer_init, outer_cond, outer_advance) = if count_down {
        (
            format!("mk_idx({outer_limit})"),
            "1 <= outer_cur".to_owned(),
            "outer_cur = outer_cur - 1;".to_owned(),
        )
    } else {
        (
            "mk_idx(0)".to_owned(),
            format!("outer_cur <= mk_idx({})", outer_limit - 1),
            "outer_cur += 1;".to_owned(),
        )
    };

    let source = format!(
        r#"{header}// Signed accumulator domain sized so bounded loop sums never overflow unintentionally.
type AccDomain = range -10000..10000;

// Non-negative loop counter subrange nested inside AccDomain.
type LoopIdx = range 0..80 of AccDomain;

// Multi-field loop state updated via in-place fields and whole-record replacement.
record LoopLedger {{
    acc: AccDomain,
    outer_ticks: LoopIdx,
    skipped_ticks: LoopIdx,
    inner_ticks: LoopIdx
}}

// Form a typed AccDomain integer.
function mk_acc(v: AccDomain) -> AccDomain {{ return v; }}

// Form a typed LoopIdx counter.
function mk_idx(v: LoopIdx) -> LoopIdx {{ return v; }}

// Read current accumulator through a shared borrow of LoopLedger.
function peek_acc(state: &LoopLedger) -> AccDomain {{
    return state.acc;
}}

// Advance a borrowed LoopIdx counter by one through dereference assignment.
function inc_counter(slot: &mutable LoopIdx) {{
    *slot = *slot + 1;
}}

// Build an updated LoopLedger from a shared borrow, evaluating fields in reverse order.
function rebuild_ledger(view: &LoopLedger, delta: AccDomain) -> LoopLedger {{
    return LoopLedger {{
        inner_ticks: view.inner_ticks,
        skipped_ticks: view.skipped_ticks,
        outer_ticks: view.outer_ticks,
        acc: view.acc + delta
    }};
}}

// Root entry executing nested monotone while loops with continue and break.
function fuzz_root() -> LoopLedger {{
    let mutable state = LoopLedger {{
        acc: mk_acc({init_acc}),
        outer_ticks: mk_idx(0),
        skipped_ticks: mk_idx(0),
        inner_ticks: mk_idx(0)
    }};
    let mutable outer_cur = {outer_init};
    let mutable local_hits = mk_idx(0);
    while {outer_cond} {{
        {outer_advance}
        state.outer_ticks += 1;
        if outer_cur == mk_idx({skip_at}) {{
            state.skipped_ticks += 1;
            continue;
        }}
        let mutable inner_cur = mk_idx(0);
        while inner_cur <= mk_idx({inner_last}) {{
            inner_cur += 1;
            inc_counter(&mutable local_hits);
            if inner_cur == mk_idx({inner_break_at}) {{
                break;
            }}
            state.inner_ticks += 1;
            if inner_cur == mk_idx(1) {{
                state.acc += mk_acc({step_gain});
                continue;
            }}
            state.acc = state.acc - 1;
        }}
        if outer_cur == mk_idx({break_outer_at}) {{
            break;
        }}
        let mutable iter_box = LoopLedger {{
            acc: peek_acc(&state),
            outer_ticks: state.outer_ticks,
            skipped_ticks: state.skipped_ticks,
            inner_ticks: state.inner_ticks
        }};
        iter_box = rebuild_ledger(&iter_box, mk_acc({step_gain}) + local_hits);
        state.acc = iter_box.acc;
    }}
    state = rebuild_ledger(&state, mk_acc(0) + local_hits);
    return state;
}}
"#,
        inner_last = inner_limit - 1
    );

    // Negative mutation: place continue outside any while loop in peek_acc.
    let negative = source.replace("return state.acc;", "continue;");
    assert_ne!(source, negative);
    (source, negative)
}

// Family (c): single-layer and two-layer nested Result types, exhaustive match
// recovery and re-wrapping, and multi-hop or return propagation with observable
// mutable side effects prior to propagation.
fn generate_family_result_match_or_return(header: &str, rng: &mut SplitMix64) -> (String, String) {
    let base_val = rng.next_i64_inclusive(-80, 120);
    let step_a = rng.next_i64_inclusive(3, 25);
    let step_b = rng.next_i64_inclusive(2, 20);
    let err_a = rng.next_i64_inclusive(1, 9);
    let err_b = rng.next_i64_inclusive(1, 9);
    let cut_stage = rng.next_usize(5);
    let recover_in_root = rng.next_bool();

    let allow_s1 = if cut_stage == 0 { "false" } else { "true" };
    let allow_s2 = if cut_stage == 1 { "false" } else { "true" };
    let allow_inner = if cut_stage == 2 { "false" } else { "true" };
    let allow_s3 = if cut_stage == 3 { "false" } else { "true" };

    let root_section = if recover_in_root {
        r#"// Root entry matching two-layer pipeline Result into a concrete StageRecord.
function fuzz_root() -> StageRecord {
    let mutable box_state = StageRecord { total: mk_val(0), hops: mk_val(0) };
    let outcome = run_outer_pipeline(&box_state);
    match outcome {
        Ok(inner_res) => {
            match inner_res {
                Ok(done_box) => { return done_box; }
                Error(inner_code) => {
                    box_state.total = box_state.total - inner_code;
                    return box_state;
                }
            }
        }
        Error(outer_code) => {
            box_state.total += outer_code;
            return box_state;
        }
    }
}
"#
    } else {
        r#"// Root entry returning Result directly across the native ABI v4 Result layout.
function fuzz_root() -> Result<success: StageRecord, failure: FaultTag> {
    let box_state = StageRecord { total: mk_val(0), hops: mk_val(0) };
    let inner_res = run_outer_pipeline(&box_state) or return;
    match inner_res {
        Ok(done_box) => { return Ok(done_box); }
        Error(inner_code) => { return Error(inner_code); }
    }
}
"#
    };

    // Functions owning a local StageRecord pass &mutable local_state across
    // multiple fallible steps without moving a named &mutable parameter handle.
    let source = format!(
        r#"{header}// Primary signed payload domain for Result pipelines.
type PayloadDomain = range -2000..2000;

// Fault code subrange nested inside PayloadDomain so codes fold cleanly into totals.
type FaultTag = range 1..15 of PayloadDomain;

// Record threaded through fallible pipeline stages.
record StageRecord {{
    total: PayloadDomain,
    hops: PayloadDomain
}}

// Form a typed PayloadDomain integer.
function mk_val(v: PayloadDomain) -> PayloadDomain {{ return v; }}

// Form a typed FaultTag code.
function mk_fault(c: FaultTag) -> FaultTag {{ return c; }}

// Fallible step mutating state.hops before returning Ok or Error.
function run_stage(state: &mutable StageRecord, allow: bool, seed_v: PayloadDomain, code: FaultTag) -> Result<success: PayloadDomain, failure: FaultTag> {{
    state.hops += 1;
    if allow {{
        state.total += seed_v;
        return Ok(state.total);
    }}
    return Error(code);
}}

// Inner pipeline chaining two fallible calls via or return and match.
function run_pair_stages(init_total: PayloadDomain, allow_first: bool, allow_second: bool) -> Result<success: StageRecord, failure: FaultTag> {{
    let mutable local_state = StageRecord {{ total: init_total, hops: mk_val(0) }};
    let v1 = run_stage(&mutable local_state, allow_first, mk_val({base_val}), mk_fault({err_a})) or return;
    let probe = run_stage(&mutable local_state, allow_second, mk_val({step_a}), mk_fault({err_b}));
    match probe {{
        Ok(v2) => {{
            local_state.total = v1 + v2;
            return Ok(local_state);
        }}
        Error(fault) => {{
            return Error(fault);
        }}
    }}
}}

// Outer pipeline producing a nested two-layer Result value.
function run_outer_pipeline(seed_box: &StageRecord) -> Result<success: Result<success: StageRecord, failure: FaultTag>, failure: FaultTag> {{
    let mutable stage_box = run_pair_stages(seed_box.total, {allow_s1}, {allow_s2}) or return;
    let extra = run_stage(&mutable stage_box, {allow_s3}, mk_val({step_b}), mk_fault({err_a})) or return;
    if {allow_inner} {{
        let snap = StageRecord {{ hops: stage_box.hops, total: stage_box.total + extra }};
        return Ok(Ok(snap));
    }}
    return Ok(Error(mk_fault({err_b})));
}}

{root_section}"#
    );

    // Negative mutation: use or return inside non-Result function mk_val.
    let negative = source.replace(
        "function mk_val(v: PayloadDomain) -> PayloadDomain { return v; }",
        "function mk_val(v: PayloadDomain) -> PayloadDomain { let _x = v or return; return v; }",
    );
    assert_ne!(source, negative);
    (source, negative)
}

// Family (d): ordinary and linear records, explicit record destructuring,
// shared and mutable borrows, static de-arming on consumption, loop-scoped
// inner/outer obligations, and canary-verified strict LIFO on error cleanup.
fn generate_family_record_linear_lsec(header: &str, rng: &mut SplitMix64) -> (String, String) {
    let w1 = rng.next_i64_inclusive(5, 40);
    let w2 = rng.next_i64_inclusive(5, 40);
    let w3 = rng.next_i64_inclusive(5, 40);
    let tag1 = rng.next_i64_inclusive(1, 9);
    let tag2 = rng.next_i64_inclusive(10, 19);
    let tag3 = rng.next_i64_inclusive(20, 29);
    let loop_tag = rng.next_i64_inclusive(30, 35);
    let loop_rounds = rng.next_i64_inclusive(2, 4);
    let init_seed = rng.next_i64_inclusive(1, 15);
    let cut_mode = rng.next_usize(6);
    let return_result_directly = rng.next_bool();

    // Select failure injection cut across 6 LSEC topologies, each enforcing exact
    // LIFO execution order and static de-arming via LifoCanary (range 1..1):
    // 0: all 3 handles commit cleanly with zero compensations executed;
    // 1: 2 armed handles (h1, h2) unwind in LIFO order 0 -> tag2 -> tag1;
    // 2: 3 armed handles (h1, h2, h3) unwind in LIFO order 0 -> tag3 -> tag2 -> tag1;
    // 3: middle handle h2 commits early (de-arming h2) before h3 is claimed and
    //    send_pulse fails, unwinding 0 -> tag3 -> tag1 while skipping h2;
    // 4: fallible try_commit_aux consumes h2 (setting last_aborted = tag2) and
    //    fails, unwinding only h1 (tag2 -> tag1);
    // 5: outer_h armed before while loop + iteration-local inner_h armed inside
    //    while loop, failing on final round to unwind 0 -> loop_tag -> tag1.
    let core_body = match cut_mode {
        0 => format!(
            r#"    let mutable ledger = CustodyLedger {{ last_aborted: mk_tag(0), aborted_count: mk_tag(0), committed_count: mk_tag(0), trace_hash: mk_ledger({init_seed}) }};
    let h1 = claim_primary(&mutable ledger, true, mk_tag({tag1}), mk_ledger({w1}), mk_lsec_err(1)) or return;
    on error abort_primary(&mutable ledger, h1, mk_tag({tag2}));
    ping_ledger(&mutable ledger);
    let h2 = claim_aux(&mutable ledger, true, mk_tag({tag2}), mk_ledger({w2}), mk_tag(3), mk_lsec_err(2)) or return;
    on error abort_aux(&mutable ledger, h2, mk_tag({tag3}));
    let snap = inspect_primary(&h1) + inspect_trace(&ledger);
    let h3 = claim_primary(&mutable ledger, true, mk_tag({tag3}), mk_ledger({w3}), mk_lsec_err(3)) or return;
    on error abort_primary(&mutable ledger, h3, mk_tag(0));
    let c3 = commit_primary(&mutable ledger, h3);
    let c2 = commit_aux(&mutable ledger, h2);
    let c1 = commit_primary(&mutable ledger, h1);
    if ledger.aborted_count == mk_tag(0) {{
        check_canary(mk_canary(1));
    }} else {{
        check_canary(mk_canary(1) + mk_canary(1));
    }}
    ledger.trace_hash += c1 + c2 + c3 + snap;
    return Ok(ledger);"#
        ),
        1 => format!(
            r#"    let mutable ledger = CustodyLedger {{ last_aborted: mk_tag(0), aborted_count: mk_tag(0), committed_count: mk_tag(0), trace_hash: mk_ledger({init_seed}) }};
    let h1 = claim_primary(&mutable ledger, true, mk_tag({tag1}), mk_ledger({w1}), mk_lsec_err(1)) or return;
    on error abort_primary(&mutable ledger, h1, mk_tag({tag2}));
    let h2 = claim_aux(&mutable ledger, true, mk_tag({tag2}), mk_ledger({w2}), mk_tag(2), mk_lsec_err(2)) or return;
    on error abort_aux(&mutable ledger, h2, mk_tag(0));
    ping_ledger(&mutable ledger);
    let h3 = claim_primary(&mutable ledger, false, mk_tag({tag3}), mk_ledger({w3}), mk_lsec_err(4)) or return;
    let c3 = commit_primary(&mutable ledger, h3);
    let c2 = commit_aux(&mutable ledger, h2);
    let c1 = commit_primary(&mutable ledger, h1);
    ledger.trace_hash += c1 + c2 + c3;
    return Ok(ledger);"#
        ),
        2 => format!(
            r#"    let mutable ledger = CustodyLedger {{ last_aborted: mk_tag(0), aborted_count: mk_tag(0), committed_count: mk_tag(0), trace_hash: mk_ledger({init_seed}) }};
    let h1 = claim_primary(&mutable ledger, true, mk_tag({tag1}), mk_ledger({w1}), mk_lsec_err(1)) or return;
    on error abort_primary(&mutable ledger, h1, mk_tag({tag2}));
    let h2 = claim_aux(&mutable ledger, true, mk_tag({tag2}), mk_ledger({w2}), mk_tag(4), mk_lsec_err(2)) or return;
    on error abort_aux(&mutable ledger, h2, mk_tag({tag3}));
    let h3 = claim_primary(&mutable ledger, true, mk_tag({tag3}), mk_ledger({w3}), mk_lsec_err(3)) or return;
    on error abort_primary(&mutable ledger, h3, mk_tag(0));
    let _frame = send_pulse(&mutable ledger, false, mk_ledger(10), mk_lsec_err(5)) or return;
    let c3 = commit_primary(&mutable ledger, h3);
    let c2 = commit_aux(&mutable ledger, h2);
    let c1 = commit_primary(&mutable ledger, h1);
    ledger.trace_hash += c1 + c2 + c3;
    return Ok(ledger);"#
        ),
        3 => format!(
            r#"    let mutable ledger = CustodyLedger {{ last_aborted: mk_tag(0), aborted_count: mk_tag(0), committed_count: mk_tag(0), trace_hash: mk_ledger({init_seed}) }};
    let h1 = claim_primary(&mutable ledger, true, mk_tag({tag1}), mk_ledger({w1}), mk_lsec_err(1)) or return;
    on error abort_primary(&mutable ledger, h1, mk_tag({tag3}));
    let h2 = claim_aux(&mutable ledger, true, mk_tag({tag2}), mk_ledger({w2}), mk_tag(2), mk_lsec_err(2)) or return;
    on error abort_aux(&mutable ledger, h2, mk_tag(49));
    let early_c2 = commit_aux(&mutable ledger, h2);
    let h3 = claim_primary(&mutable ledger, true, mk_tag({tag3}), mk_ledger({w3}), mk_lsec_err(3)) or return;
    on error abort_primary(&mutable ledger, h3, mk_tag(0));
    let _frame = send_pulse(&mutable ledger, false, early_c2, mk_lsec_err(6)) or return;
    let c3 = commit_primary(&mutable ledger, h3);
    let c1 = commit_primary(&mutable ledger, h1);
    ledger.trace_hash += c1 + c3;
    return Ok(ledger);"#
        ),
        4 => format!(
            r#"    let mutable ledger = CustodyLedger {{ last_aborted: mk_tag(0), aborted_count: mk_tag(0), committed_count: mk_tag(0), trace_hash: mk_ledger({init_seed}) }};
    let h1 = claim_primary(&mutable ledger, true, mk_tag({tag1}), mk_ledger({w1}), mk_lsec_err(1)) or return;
    on error abort_primary(&mutable ledger, h1, mk_tag({tag2}));
    let h2 = claim_aux(&mutable ledger, true, mk_tag({tag2}), mk_ledger({w2}), mk_tag(3), mk_lsec_err(2)) or return;
    on error abort_aux(&mutable ledger, h2, mk_tag(0));
    let committed_two = try_commit_aux(&mutable ledger, h2, true) or return;
    let c1 = commit_primary(&mutable ledger, h1);
    ledger.trace_hash += c1 + committed_two;
    return Ok(ledger);"#
        ),
        _ => format!(
            r#"    let mutable ledger = CustodyLedger {{ last_aborted: mk_tag(0), aborted_count: mk_tag(0), committed_count: mk_tag(0), trace_hash: mk_ledger({init_seed}) }};
    let outer_h = claim_primary(&mutable ledger, true, mk_tag({tag1}), mk_ledger({w1}), mk_lsec_err(1)) or return;
    on error abort_primary(&mutable ledger, outer_h, mk_tag({loop_tag}));
    let mutable round = mk_tag(0);
    while round <= mk_tag({last_round}) {{
        round += 1;
        let inner_h = claim_aux(&mutable ledger, true, mk_tag({loop_tag}), mk_ledger({w2}), round, mk_lsec_err(2)) or return;
        on error abort_aux(&mutable ledger, inner_h, mk_tag(0));
        let pulse_ok = !(round == mk_tag({loop_rounds}));
        let _pulse = send_pulse(&mutable ledger, pulse_ok, mk_ledger(5), mk_lsec_err(8)) or return;
        let _c_in = commit_aux(&mutable ledger, inner_h);
    }}
    let c_out = commit_primary(&mutable ledger, outer_h);
    ledger.trace_hash += c_out;
    return Ok(ledger);"#,
            last_round = loop_rounds - 1
        ),
    };

    let root_fn = if return_result_directly {
        r#"// Root entry returning Result<CustodyLedger, LsecErr> directly across BowfinAbiV2.
function fuzz_root() -> Result<success: CustodyLedger, failure: LsecErr> {
    return run_lsec_pipeline();
}
"#
    } else {
        r#"// Root entry matching LSEC Result into an ordinary destructured CustodyLedger.
function fuzz_root() -> CustodyLedger {
    let outcome = run_lsec_pipeline();
    match outcome {
        Ok(done_ledger) => {
            let CustodyLedger { last_aborted, aborted_count, committed_count, trace_hash } = done_ledger;
            return CustodyLedger {
                trace_hash: trace_hash + committed_count,
                committed_count: committed_count,
                aborted_count: aborted_count,
                last_aborted: last_aborted
            };
        }
        Error(err_code) => {
            return CustodyLedger {
                last_aborted: mk_tag(0),
                aborted_count: mk_tag(1),
                committed_count: mk_tag(0),
                trace_hash: mk_ledger(100) + err_code
            };
        }
    }
}
"#
    };

    let source = format!(
        r#"{header}// Bounded unsigned accumulator domain for non-commutative LIFO trace hashing.
type LedgerVal = range 0..50000;

// Handle identifier and counter subrange nested inside LedgerVal.
type SlotTag = range 0..50 of LedgerVal;

// Error code subrange nested inside LedgerVal.
type LsecErr = range 1..12 of LedgerVal;

// Exact LIFO ordering canary range that traps immediately on out-of-order cleanup.
type LifoCanary = range 1..1;

// Ordinary mutable custody ledger recording exact LIFO abort order and commits.
record CustodyLedger {{
    last_aborted: SlotTag,
    aborted_count: SlotTag,
    committed_count: SlotTag,
    trace_hash: LedgerVal
}}

// First opt-in linear must-consume lease record.
linear record PrimaryLease {{
    tag: SlotTag,
    amount: LedgerVal
}}

// Second opt-in linear must-consume lease record with three fields.
linear record AuxLease {{
    aux_tag: SlotTag,
    quota: LedgerVal,
    bonus: SlotTag
}}

// Form a typed LedgerVal.
function mk_ledger(v: LedgerVal) -> LedgerVal {{ return v; }}

// Form a typed SlotTag.
function mk_tag(t: SlotTag) -> SlotTag {{ return t; }}

// Form a typed LsecErr.
function mk_lsec_err(e: LsecErr) -> LsecErr {{ return e; }}

// Form a typed LifoCanary witness.
function mk_canary(c: LifoCanary) -> LifoCanary {{ return c; }}

// Observe a LifoCanary value so out-of-order 1 + 1 traps across all backends.
function check_canary(c: LifoCanary) {{
    let _checked = c;
}}

// Mutate ledger in straight-line code while on error compensations are armed (L3).
function ping_ledger(ledger: &mutable CustodyLedger) {{
    ledger.trace_hash += 1;
}}

// Read ledger.trace_hash via shared borrow.
function inspect_trace(ledger: &CustodyLedger) -> LedgerVal {{
    return ledger.trace_hash;
}}

// Read PrimaryLease.amount via shared borrow without consuming linear custody.
function inspect_primary(lease: &PrimaryLease) -> LedgerVal {{
    return lease.amount;
}}

// Claim a linear PrimaryLease or fail with LsecErr.
function claim_primary(ledger: &mutable CustodyLedger, allow: bool, tag: SlotTag, amount: LedgerVal, fail_code: LsecErr) -> Result<success: PrimaryLease, failure: LsecErr> {{
    ledger.trace_hash += 1;
    if allow {{
        return Ok(PrimaryLease {{ amount: amount, tag: tag }});
    }}
    return Error(fail_code);
}}

// Claim a linear AuxLease or fail with LsecErr.
function claim_aux(ledger: &mutable CustodyLedger, allow: bool, aux_tag: SlotTag, quota: LedgerVal, bonus: SlotTag, fail_code: LsecErr) -> Result<success: AuxLease, failure: LsecErr> {{
    ledger.trace_hash += 2;
    if allow {{
        return Ok(AuxLease {{ quota: quota, bonus: bonus, aux_tag: aux_tag }});
    }}
    return Error(fail_code);
}}

// Fallible non-consuming helper triggering or return while handles are armed.
function send_pulse(ledger: &mutable CustodyLedger, allow: bool, weight: LedgerVal, fail_code: LsecErr) -> Result<success: LedgerVal, failure: LsecErr> {{
    ledger.trace_hash += 3;
    if allow {{
        return Ok(weight + 1);
    }}
    return Error(fail_code);
}}

// Consume PrimaryLease on the happy path via explicit destructuring.
function commit_primary(ledger: &mutable CustodyLedger, lease: PrimaryLease) -> LedgerVal {{
    let PrimaryLease {{ tag, amount }} = lease;
    ledger.committed_count += 1;
    return amount + tag;
}}

// Consume AuxLease on the happy path via explicit renamed destructuring.
function commit_aux(ledger: &mutable CustodyLedger, lease: AuxLease) -> LedgerVal {{
    let AuxLease {{ aux_tag: tag_id, quota, bonus }} = lease;
    ledger.committed_count += 1;
    return quota + tag_id + bonus;
}}

// Fallible consuming commit that discharges AuxLease before returning Error.
function try_commit_aux(ledger: &mutable CustodyLedger, lease: AuxLease, fail_now: bool) -> Result<success: LedgerVal, failure: LsecErr> {{
    let AuxLease {{ aux_tag, quota, bonus }} = lease;
    if fail_now {{
        ledger.last_aborted = aux_tag;
        ledger.trace_hash = ledger.trace_hash + aux_tag + bonus;
        return Error(mk_lsec_err(7));
    }}
    ledger.committed_count += 1;
    return Ok(quota + bonus);
}}

// Compensate PrimaryLease on error propagation, enforcing expected_prev LIFO order.
function abort_primary(ledger: &mutable CustodyLedger, lease: PrimaryLease, expected_prev: SlotTag) {{
    if ledger.last_aborted == expected_prev {{
        check_canary(mk_canary(1));
    }} else {{
        check_canary(mk_canary(1) + mk_canary(1));
    }}
    let PrimaryLease {{ tag, amount: _amt }} = lease;
    ledger.trace_hash = ledger.trace_hash + ledger.trace_hash + tag;
    ledger.last_aborted = tag;
    ledger.aborted_count += 1;
}}

// Compensate AuxLease on error propagation, enforcing expected_prev LIFO order.
function abort_aux(ledger: &mutable CustodyLedger, lease: AuxLease, expected_prev: SlotTag) {{
    if ledger.last_aborted == expected_prev {{
        check_canary(mk_canary(1));
    }} else {{
        check_canary(mk_canary(1) + mk_canary(1));
    }}
    let AuxLease {{ aux_tag, quota: _q, bonus }} = lease;
    ledger.trace_hash = ledger.trace_hash + ledger.trace_hash + aux_tag + bonus;
    ledger.last_aborted = aux_tag;
    ledger.aborted_count += 1;
}}

// Execute the selected LSEC pipeline with canary-checked LIFO compensations.
function run_lsec_pipeline() -> Result<success: CustodyLedger, failure: LsecErr> {{
{core_body}
}}

{root_fn}"#
    );

    // Negative mutation: remove explicit linear destructuring in abort_primary so
    // PrimaryLease parameter lease goes unconsumed at function exit.
    let negative = source.replace(
        "    let PrimaryLease { tag, amount: _amt } = lease;\n    ledger.trace_hash = ledger.trace_hash + ledger.trace_hash + tag;\n    ledger.last_aborted = tag;",
        "    ledger.aborted_count += 1;",
    );
    assert_ne!(source, negative);
    (source, negative)
}

// Verify that a negative-mutation companion fails closed in compile_source and
// prepare_execution with zero panics and zero 0x60 Markdown backticks.
fn verify_negative_mutation_fails_closed_cleanly(case: &GeneratedTier2Case) {
    match compile_source(&case.negative_mutation) {
        Ok(_) => panic!(
            "{}",
            format_tier2_reproducer_report(
                case,
                "negative mutation unexpectedly passed compile_source"
            )
        ),
        Err(err) => {
            let rendered = err.to_string();
            assert!(
                !rendered.as_bytes().contains(&BACKTICK_BYTE),
                "{}",
                format_tier2_reproducer_report(
                    case,
                    &format!("negative mutation FrontendError contained 0x60 byte: {rendered:?}")
                )
            );
            match &err {
                FrontendError::Lex(e) => assert!(!e.message.as_bytes().contains(&BACKTICK_BYTE)),
                FrontendError::Parse(e) => assert!(!e.message.as_bytes().contains(&BACKTICK_BYTE)),
                FrontendError::Resolve(ds)
                | FrontendError::Type(ds)
                | FrontendError::Ownership(ds)
                | FrontendError::Effects(ds) => {
                    for d in ds {
                        assert!(!d.message.as_bytes().contains(&BACKTICK_BYTE));
                        assert!(!d.required.as_bytes().contains(&BACKTICK_BYTE));
                        assert!(!d.conclusion.as_bytes().contains(&BACKTICK_BYTE));
                        for k in &d.known {
                            assert!(!k.as_bytes().contains(&BACKTICK_BYTE));
                        }
                    }
                }
            }
        }
    }

    match prepare_execution(&case.negative_mutation, tier2_admission_limits()) {
        Ok(_) => panic!(
            "{}",
            format_tier2_reproducer_report(
                case,
                "negative mutation unexpectedly passed prepare_execution"
            )
        ),
        Err(exec_err) => {
            let text = exec_err.to_string();
            assert!(!text.as_bytes().contains(&BACKTICK_BYTE));
            if let Ok(adm) = render_admission_error(&exec_err, FUZZ_RENDER_ALLOWANCE) {
                assert!(!adm.as_bytes().contains(&BACKTICK_BYTE));
            }
        }
    }
}

// Scoped private scratch workspace for staging precompiled bowfin_rt_v2_shared.o
// and per-case Direct LLVM / Restricted C17 PIC shared objects.
struct FuzzScratchDir {
    dir: PathBuf,
}

impl FuzzScratchDir {
    fn create(tag: &str) -> Self {
        let pid = std::process::id();
        let seq = TIER2_SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("bowfin-tier2-fuzz-{tag}-{pid}-{seq}"));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&dir)
            .expect("create private 0o700 Tier 2 fuzz scratch directory");
        Self { dir }
    }
}

impl Drop for FuzzScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

// Cached native toolchain handle that precompiles bowfin_rt_v2.c with -fPIC,
// -DBOWFIN_RT_V2_SHARED_OBJECT, and -DBOWFIN_RT_V2_NO_MAIN once per fuzz sweep
// so each case only compiles its own module object and links against rt_pic_obj.
struct PrecompiledSharedObjectToolchain {
    llc: PathBuf,
    gcc: PathBuf,
    scratch: FuzzScratchDir,
    rt_pic_obj: PathBuf,
}

impl PrecompiledSharedObjectToolchain {
    // Resolve pinned llc and authentic GNU gcc, stage bowfin_rt_v2.{h,c}, and
    // precompile the PIC shared-object runtime adapter object once.
    fn resolve_and_precompile_runtime(tag: &str) -> Self {
        let llc = resolve_pinned_llc(None)
            .unwrap_or_else(|e| panic!("Tier 2 fuzzer failed to resolve pinned llc: {e}"));
        let gcc = resolve_authentic_gcc(None)
            .unwrap_or_else(|e| panic!("Tier 2 fuzzer failed to resolve authentic gcc: {e}"));
        let scratch = FuzzScratchDir::create(tag);

        let rt_h = scratch.dir.join("bowfin_rt_v2.h");
        let rt_c = scratch.dir.join("bowfin_rt_v2.c");
        let rt_pic_obj = scratch.dir.join("bowfin_rt_v2_shared_pic.o");

        fs::write(&rt_h, BOWFIN_RT_V2_H).expect("stage bowfin_rt_v2.h");
        fs::write(&rt_c, BOWFIN_RT_V2_C).expect("stage bowfin_rt_v2.c");

        let out = Command::new(&gcc)
            .args([
                "-std=c17",
                "-O0",
                "-m64",
                "-fPIC",
                "-fno-strict-aliasing",
                "-I",
            ])
            .arg(&scratch.dir)
            .args([
                "-DBOWFIN_RT_V2_SHARED_OBJECT",
                "-DBOWFIN_RT_V2_NO_MAIN",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-c",
            ])
            .arg(&rt_c)
            .arg("-o")
            .arg(&rt_pic_obj)
            .output()
            .expect("invoke authentic gcc to precompile PIC bowfin_rt_v2.c");
        assert!(
            out.status.success(),
            "precompiling PIC bowfin_rt_v2.c failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );

        Self {
            llc,
            gcc,
            scratch,
            rt_pic_obj,
        }
    }

    // Emit, compile, and link both Direct LLVM IR (-O0) and Restricted C17 (-O0)
    // PIC shared objects against the precompiled bowfin_rt_v2_shared_pic.o.
    fn compile_case_shared_objects(
        &self,
        prepared: &PreparedNativeModuleV2<'_>,
        case: &GeneratedTier2Case,
    ) -> (PathBuf, PathBuf, Vec<PathBuf>) {
        let ir = prepared.emit_llvm_ir().unwrap_or_else(|e| {
            panic!(
                "{}",
                format_tier2_reproducer_report(case, &format!("emit_llvm_ir failed: {e}"))
            )
        });
        let ir_repeat = prepared.emit_llvm_ir().expect("repeat emit_llvm_ir");
        if ir != ir_repeat || ir.as_bytes().contains(&BACKTICK_BYTE) {
            panic!(
                "{}",
                format_tier2_reproducer_report(
                    case,
                    "Direct LLVM IR emission was non-deterministic or contained 0x60 byte"
                )
            );
        }

        let c_src = prepared.emit_c17().unwrap_or_else(|e| {
            panic!(
                "{}",
                format_tier2_reproducer_report(case, &format!("emit_c17 failed: {e}"))
            )
        });
        let c_repeat = prepared.emit_c17().expect("repeat emit_c17");
        if c_src != c_repeat || c_src.as_bytes().contains(&BACKTICK_BYTE) {
            panic!(
                "{}",
                format_tier2_reproducer_report(
                    case,
                    "Restricted C17 emission was non-deterministic or contained 0x60 byte"
                )
            );
        }

        let stem = format!("fuzz_s{}_c{}", case.seed, case.case_index);
        let ll_path = self.scratch.dir.join(format!("{stem}.ll"));
        let llvm_obj = self.scratch.dir.join(format!("{stem}.llvm.o"));
        let llvm_so = self.scratch.dir.join(format!("lib{stem}_llvm.so"));

        let c_path = self.scratch.dir.join(format!("{stem}.c"));
        let c_obj = self.scratch.dir.join(format!("{stem}.c.o"));
        let c17_so = self.scratch.dir.join(format!("lib{stem}_c17.so"));

        fs::write(&ll_path, ir.as_bytes()).expect("write case .ll");
        fs::write(&c_path, c_src.as_bytes()).expect("write case .c");

        let llc_out = Command::new(&self.llc)
            .args([
                "-O0",
                "-mtriple=x86_64-unknown-linux-gnu",
                "-mcpu=x86-64",
                "-relocation-model=pic",
                "-code-model=small",
                "-filetype=obj",
            ])
            .arg(&ll_path)
            .arg("-o")
            .arg(&llvm_obj)
            .output()
            .expect("spawn llc for Direct LLVM fuzz case");
        if !llc_out.status.success() {
            panic!(
                "{}",
                format_tier2_reproducer_report(
                    case,
                    &format!(
                        "llc Direct LLVM object compile failed: {}",
                        String::from_utf8_lossy(&llc_out.stderr)
                    )
                )
            );
        }

        let gcc_c_out = Command::new(&self.gcc)
            .args([
                "-std=c17",
                "-O0",
                "-m64",
                "-fPIC",
                "-fno-strict-aliasing",
                "-I",
            ])
            .arg(&self.scratch.dir)
            .args(["-Wall", "-Wextra", "-Werror", "-c"])
            .arg(&c_path)
            .arg("-o")
            .arg(&c_obj)
            .output()
            .expect("spawn gcc -c for Restricted C17 fuzz case");
        if !gcc_c_out.status.success() {
            panic!(
                "{}",
                format_tier2_reproducer_report(
                    case,
                    &format!(
                        "gcc Restricted C17 object compile failed: {}",
                        String::from_utf8_lossy(&gcc_c_out.stderr)
                    )
                )
            );
        }

        for (obj, so_path, label) in [
            (&llvm_obj, &llvm_so, "Direct LLVM shared-object link"),
            (&c_obj, &c17_so, "Restricted C17 shared-object link"),
        ] {
            let link_out = Command::new(&self.gcc)
                .args([
                    "-m64",
                    "-shared",
                    "-fPIC",
                    "-Wl,-Bsymbolic,-z,relro,-z,now,-z,noexecstack",
                ])
                .arg(obj)
                .arg(&self.rt_pic_obj)
                .arg("-o")
                .arg(so_path)
                .output()
                .expect("spawn gcc -shared link");
            if !link_out.status.success() {
                panic!(
                    "{}",
                    format_tier2_reproducer_report(
                        case,
                        &format!(
                            "{label} failed: {}",
                            String::from_utf8_lossy(&link_out.stderr)
                        )
                    )
                );
            }
        }

        let cleanup_paths = vec![
            ll_path,
            llvm_obj,
            llvm_so.clone(),
            c_path,
            c_obj,
            c17_so.clone(),
        ];
        (llvm_so, c17_so, cleanup_paths)
    }
}

// Compare two engine primary outcomes across Interpreter and Native sessions,
// matching ExecutionResult bit-identically and matching ExecutionError by exact
// ErrorKind (including 128-bit RangeTrap witnesses), authoritative line and
// column coordinates, call-trace function identities and call-site line/column
// coordinates, and trace_truncated flag (matching ActualCustodyView::corresponds_to).
// Compare two record field lists by FieldId -> RangeValue mapping so written
// initializer order in the interpreter and canonical declaration-order layout in
// native ABI decoding compare by semantic field identity while side effects and
// render_result verify evaluation and declaration order respectively.
fn record_fields_correspond(
    left: &[(FieldId, RangeValue)],
    right: &[(FieldId, RangeValue)],
) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut a: Vec<(usize, &RangeValue)> = left.iter().map(|(id, v)| (id.0, v)).collect();
    let mut b: Vec<(usize, &RangeValue)> = right.iter().map(|(id, v)| (id.0, v)).collect();
    a.sort_by_key(|(id, _)| *id);
    b.sort_by_key(|(id, _)| *id);
    a.windows(2).all(|w| w[0].0 != w[1].0) && b.windows(2).all(|w| w[0].0 != w[1].0) && a == b
}

// Compare two ResultPayload values across interpreter and native ABI decoding.
fn result_payloads_correspond(left: &ResultPayload, right: &ResultPayload) -> bool {
    match (left, right) {
        (ResultPayload::Bool(a), ResultPayload::Bool(b)) => a == b,
        (ResultPayload::Range(a), ResultPayload::Range(b)) => a == b,
        (
            ResultPayload::Record {
                record: ra,
                fields: fa,
            },
            ResultPayload::Record {
                record: rb,
                fields: fb,
            },
        ) => ra == rb && record_fields_correspond(fa, fb),
        _ => false,
    }
}

// Compare two ExecutionResult values across interpreter and native ABI decoding.
fn execution_results_correspond(left: &ExecutionResult, right: &ExecutionResult) -> bool {
    match (left, right) {
        (ExecutionResult::NoValue, ExecutionResult::NoValue) => true,
        (ExecutionResult::Value(va), ExecutionResult::Value(vb)) => match (va, vb) {
            (RuntimeValue::Bool(a), RuntimeValue::Bool(b)) => a == b,
            (RuntimeValue::Range(a), RuntimeValue::Range(b)) => a == b,
            (
                RuntimeValue::Record {
                    record: ra,
                    fields: fa,
                },
                RuntimeValue::Record {
                    record: rb,
                    fields: fb,
                },
            ) => ra == rb && record_fields_correspond(fa, fb),
            (RuntimeValue::Result(la), RuntimeValue::Result(lb)) => {
                la.len() == lb.len()
                    && la.iter().zip(lb.iter()).all(|(a, b)| {
                        a.ty == b.ty
                            && a.tag == b.tag
                            && match (&a.payload, &b.payload) {
                                (None, None) => true,
                                (Some(pa), Some(pb)) => result_payloads_correspond(pa, pb),
                                _ => false,
                            }
                    })
            }
            _ => false,
        },
        _ => false,
    }
}

fn engine_outcomes_correspond(
    left: &Result<ExecutionResult, ExecutionError>,
    right: &Result<ExecutionResult, ExecutionError>,
) -> bool {
    match (left, right) {
        (Ok(a), Ok(b)) => execution_results_correspond(a, b),
        (Err(ea), Err(eb)) => {
            ea.kind == eb.kind
                && ea.origin.line == eb.origin.line
                && ea.origin.column == eb.origin.column
                && ea.expression.map(|s| (s.line, s.column))
                    == eb.expression.map(|s| (s.line, s.column))
                && ea.trace_truncated == eb.trace_truncated
                && ea.trace.len() == eb.trace.len()
                && ea.trace.iter().zip(eb.trace.iter()).all(|(ta, tb)| {
                    ta.function == tb.function
                        && ta.call_site.line == tb.call_site.line
                        && ta.call_site.column == tb.call_site.column
                })
        }
        _ => false,
    }
}

// Execute all three engines under identical ExecutionLimits via in-process
// NativeExecutionSessionV2::from_shared_object and assert exact 3-way parity,
// zero interpreter invocation during native runs, and zero 0x60 backticks.
// Returns the exact Bowfin fuel units spent by the native execution context.
fn assert_three_way_shared_object_parity(
    exec: &CheckedExecutable,
    llvm_so: &Path,
    c17_so: &Path,
    limits: ExecutionLimits,
    case: &GeneratedTier2Case,
    run_label: &str,
) -> u64 {
    let entry = exec.entry("fuzz_root").unwrap_or_else(|e| {
        panic!(
            "{}",
            format_tier2_reproducer_report(case, &format!("missing fuzz_root entry: {e}"))
        )
    });

    // 1. Reference Machine Interpreter execution and observation counter proof.
    reset_execution_observations();
    let interp_outcome = execute(exec, entry, limits);
    let interp_internal_ticks = machine_steps();
    let (entry_checks, machine_starts) = execution_observations();
    assert_eq!((entry_checks, machine_starts), (1, 1));
    assert!(interp_internal_ticks > 0 || interp_outcome.is_err());
    let interp_rendered = render_outcome_checked(exec, &interp_outcome, case, "Interpreter");

    // 2. Direct LLVM IR (-O0) dlopen session via from_shared_object with zero-interpreter proof.
    let mut llvm_session = NativeExecutionSessionV2::from_shared_object(
        exec,
        "fuzz_root",
        NativeBackend::Llvm,
        llvm_so,
        limits,
    )
    .unwrap_or_else(|e| {
        panic!(
            "{}",
            format_tier2_reproducer_report(
                case,
                &format!("{run_label}: Direct LLVM from_shared_object failed: {e}")
            )
        )
    });
    assert_eq!(llvm_session.provenance().backend, NativeBackend::Llvm);
    assert_eq!(llvm_session.provenance().abi_version, BOWFIN_ABI_V2_VERSION);
    reset_execution_observations();
    let llvm_outcome = match llvm_session.advance() {
        Ok(val) => Ok(val.clone()),
        Err(err) => Err(err.clone()),
    };
    assert_eq!(
        (machine_steps(), execution_observations()),
        (0, (0, 0)),
        "Direct LLVM session must not invoke the reference interpreter"
    );
    if !llvm_session.n2b_slots_are_zeroed()
        || llvm_session.live_sensors() != 0
        || !llvm_session.events().is_empty()
    {
        panic!(
            "{}",
            format_tier2_reproducer_report(
                case,
                &format!("{run_label}: Direct LLVM session left non-zero Stage N2B custody state")
            )
        );
    }
    let llvm_fuel = llvm_session.fuel_spent();
    let llvm_rendered = render_outcome_checked(exec, &llvm_outcome, case, "Direct LLVM -O0");

    // 3. Restricted C17 (-O0) dlopen session via from_shared_object with zero-interpreter proof.
    let mut c17_session = NativeExecutionSessionV2::from_shared_object(
        exec,
        "fuzz_root",
        NativeBackend::C,
        c17_so,
        limits,
    )
    .unwrap_or_else(|e| {
        panic!(
            "{}",
            format_tier2_reproducer_report(
                case,
                &format!("{run_label}: Restricted C17 from_shared_object failed: {e}")
            )
        )
    });
    assert_eq!(c17_session.provenance().backend, NativeBackend::C);
    assert_eq!(c17_session.provenance().abi_version, BOWFIN_ABI_V2_VERSION);
    reset_execution_observations();
    let c17_outcome = match c17_session.advance() {
        Ok(val) => Ok(val.clone()),
        Err(err) => Err(err.clone()),
    };
    assert_eq!(
        (machine_steps(), execution_observations()),
        (0, (0, 0)),
        "Restricted C17 session must not invoke the reference interpreter"
    );
    if !c17_session.n2b_slots_are_zeroed()
        || c17_session.live_sensors() != 0
        || !c17_session.events().is_empty()
    {
        panic!(
            "{}",
            format_tier2_reproducer_report(
                case,
                &format!(
                    "{run_label}: Restricted C17 session left non-zero Stage N2B custody state"
                )
            )
        );
    }
    let c17_fuel = c17_session.fuel_spent();
    let c17_rendered = render_outcome_checked(exec, &c17_outcome, case, "Restricted C17 -O0");

    if llvm_outcome != c17_outcome
        || llvm_fuel != c17_fuel
        || llvm_rendered != c17_rendered
        || !engine_outcomes_correspond(&interp_outcome, &llvm_outcome)
        || interp_rendered != llvm_rendered
    {
        panic!(
            "{}",
            format_tier2_reproducer_report(
                case,
                &format!(
                    "{run_label}: 3-way execution mismatch!\n  Interpreter:      outcome={interp_outcome:?}, rendered={interp_rendered:?}\n  Direct LLVM -O0:  outcome={llvm_outcome:?}, fuel={llvm_fuel}, rendered={llvm_rendered:?}\n  Restricted C17:   outcome={c17_outcome:?}, fuel={c17_fuel}, rendered={c17_rendered:?}"
                )
            )
        );
    }

    llvm_fuel
}

// Render a completed ExecutionResult or ExecutionError and verify zero 0x60
// Markdown backtick bytes appear anywhere in the rendered text.
fn render_outcome_checked(
    exec: &CheckedExecutable,
    outcome: &Result<ExecutionResult, ExecutionError>,
    case: &GeneratedTier2Case,
    engine_label: &str,
) -> String {
    let text = match outcome {
        Ok(res) => exec
            .render_result(res, FUZZ_RENDER_ALLOWANCE)
            .unwrap_or_else(|e| {
                panic!(
                    "{}",
                    format_tier2_reproducer_report(
                        case,
                        &format!("{engine_label}: render_result failed: {e}")
                    )
                )
            }),
        Err(err) => exec
            .render_error(err, FUZZ_RENDER_ALLOWANCE)
            .unwrap_or_else(|e| {
                panic!(
                    "{}",
                    format_tier2_reproducer_report(
                        case,
                        &format!("{engine_label}: render_error failed: {e}")
                    )
                )
            }),
    };
    if text.as_bytes().contains(&BACKTICK_BYTE) {
        panic!(
            "{}",
            format_tier2_reproducer_report(
                case,
                &format!("{engine_label}: rendered output contained 0x60 byte: {text:?}")
            )
        );
    }
    text
}

// Fast offline (tool-free) active test verifying that across all four skeleton
// families, generated positive programs carry valid BED-037 top-line comment
// headers, admit through prepare_execution and prepare_named_native_module_v2,
// emit deterministic Direct LLVM IR and Restricted C17 with zero 0x60 bytes,
// execute in the reference interpreter, format complete BED-037 reproducers,
// and fail closed with zero 0x60 bytes under negative mutations.
#[test]
fn tier2_offline_skeleton_families_admit_emit_zero_backticks_and_reject_mutations() {
    let defaults = Tier2FuzzConfig::parse_values(None, None, None).expect("default Tier 2 config");
    assert_eq!(defaults.seed, DEFAULT_FUZZ_SEED);
    assert_eq!(defaults.cases, DEFAULT_FUZZ_CASES);
    assert_eq!(defaults.only_case, None);

    let limits = tier2_admission_limits();
    let mut saw_family = [false; 4];

    for case_index in 0..24 {
        let case = generate_tier2_case(DEFAULT_FUZZ_SEED, case_index);
        saw_family[case_index % 4] = true;

        // Every generated source must begin with a BED-037 standalone // prose
        // comment header and register has_comment() == true in SourceFacts.
        assert!(
            case.source
                .starts_with("// BED-037 Tier 2 native differential fuzz reproducer"),
            "missing BED-037 top-line comment header on case {case_index}"
        );
        let compiled = compile_source_with_facts(&case.source).unwrap_or_else(|e| {
            panic!(
                "{}",
                format_tier2_reproducer_report(
                    &case,
                    &format!("compile_source_with_facts failed: {e}")
                )
            )
        });
        let (_, facts) = compiled.into_parts();
        assert!(
            facts.has_comment(),
            "BED-037 header comment was not recognized by SourceFacts on case {case_index}"
        );

        let exec = prepare_execution(&case.source, limits).unwrap_or_else(|e| {
            panic!(
                "{}",
                format_tier2_reproducer_report(&case, &format!("prepare_execution failed: {e}"))
            )
        });
        let prepared = prepare_named_native_module_v2(&exec, "fuzz_root").unwrap_or_else(|e| {
            panic!(
                "{}",
                format_tier2_reproducer_report(
                    &case,
                    &format!("prepare_named_native_module_v2 failed: {e}")
                )
            )
        });

        let ir_a = prepared.emit_llvm_ir().expect("offline emit_llvm_ir A");
        let ir_b = prepared.emit_llvm_ir().expect("offline emit_llvm_ir B");
        assert_eq!(ir_a, ir_b);
        assert!(!ir_a.as_bytes().contains(&BACKTICK_BYTE));

        let c_a = prepared.emit_c17().expect("offline emit_c17 A");
        let c_b = prepared.emit_c17().expect("offline emit_c17 B");
        assert_eq!(c_a, c_b);
        assert!(!c_a.as_bytes().contains(&BACKTICK_BYTE));

        // Also verify offline Win64 (Target #2) lowering and emission determinism across every skeleton case.
        let win_prepared = prepare_named_native_module_v2_for_target(
            &exec,
            "fuzz_root",
            NativeTarget::X86_64PcWindowsGnu,
        )
        .expect("prepare offline Win64 module");
        let win_ir_a = win_prepared
            .emit_llvm_ir()
            .expect("offline Win64 emit_llvm_ir A");
        let win_ir_b = win_prepared
            .emit_llvm_ir()
            .expect("offline Win64 emit_llvm_ir B");
        assert_eq!(win_ir_a, win_ir_b);
        assert!(!win_ir_a.as_bytes().contains(&BACKTICK_BYTE));
        assert!(win_ir_a.contains("target triple = \"x86_64-pc-windows-gnu\""));
        assert!(!win_ir_a.contains(".note.GNU-stack"));
        let win_c_a = win_prepared.emit_c17().expect("offline Win64 emit_c17 A");
        let win_c_b = win_prepared.emit_c17().expect("offline Win64 emit_c17 B");
        assert_eq!(win_c_a, win_c_b);
        assert!(!win_c_a.as_bytes().contains(&BACKTICK_BYTE));
        assert!(win_c_a.contains("Target Triple  : x86_64-pc-windows-gnu"));

        let entry = exec.entry("fuzz_root").expect("fuzz_root entry");
        let interp_res = execute(&exec, entry, ExecutionLimits::default());
        let _ = render_outcome_checked(&exec, &interp_res, &case, "Offline Interpreter");

        // Verify reproducer report formatter preserves BED-037 header, seed, and case index.
        let sample_report = format_tier2_reproducer_report(&case, "synthetic mismatch check");
        assert!(sample_report.contains(&format!("BOWFIN_FUZZ_SEED={DEFAULT_FUZZ_SEED}")));
        assert!(sample_report.contains(&format!("case index={case_index}")));
        assert!(sample_report.contains("// BED-037 Tier 2 native differential fuzz reproducer"));
        assert!(!sample_report.as_bytes().contains(&BACKTICK_BYTE));

        // Verify companion negative mutation rejects cleanly with zero backticks.
        verify_negative_mutation_fails_closed_cleanly(&case);
    }

    assert_eq!(saw_family, [true, true, true, true]);
}

// Live 3-way native differential fuzzer executed automatically by the
// stage-n2a-native CI job in both debug and release modes with --test-threads=1.
// Precompiles bowfin_rt_v2.c once with -fPIC and loads per-case Direct LLVM (-O0)
// and Restricted C17 (-O0) shared objects via NativeExecutionSessionV2::from_shared_object,
// verifying exact 3-way parity on full runs, exact-fuel N boundary runs, N - 1
// fuel-exhaustion boundary runs, and randomized mid-execution fuel cuts across
// all four Stage N2B-2 skeleton families.
// Cached Windows PE-COFF standalone executable toolchain for Phase 2 Tier 2
// fuzzing on x86_64-pc-windows-gnu before Phase 3 enables in-process DLL sessions.
// Precompiles bowfin_rt_v2.c once without -fPIC in standalone host-main mode,
// audits every generated COFF object and linked PE32+ executable, and links
// hardened static-runtime .exe pairs per case.
struct PrecompiledExecutableToolchain {
    target: NativeTarget,
    llc: PathBuf,
    gcc: PathBuf,
    scratch: FuzzScratchDir,
    rt_exe_obj: PathBuf,
}

impl PrecompiledExecutableToolchain {
    fn resolve_and_precompile_runtime(tag: &str, target: NativeTarget) -> Self {
        let llc = resolve_pinned_llc(None)
            .unwrap_or_else(|e| panic!("Tier 2 fuzzer failed to resolve pinned llc: {e}"));
        let gcc = resolve_authentic_gcc_for_target(None, target)
            .unwrap_or_else(|e| panic!("Tier 2 fuzzer failed to resolve authentic gcc: {e}"));
        let scratch = FuzzScratchDir::create(tag);

        let rt_h = scratch.dir.join("bowfin_rt_v2.h");
        let rt_c = scratch.dir.join("bowfin_rt_v2.c");
        let rt_exe_obj = scratch.dir.join("bowfin_rt_v2_exe.o");

        fs::write(&rt_h, BOWFIN_RT_V2_H).expect("stage bowfin_rt_v2.h");
        fs::write(&rt_c, BOWFIN_RT_V2_C).expect("stage bowfin_rt_v2.c");

        let mut rt_cmd = Command::new(&gcc);
        rt_cmd.args(["-std=c17", "-O0", "-m64"]);
        if target.object_format() == ObjectFormat::Elf {
            rt_cmd.arg("-fPIC");
        }
        let out = rt_cmd
            .args(["-fno-strict-aliasing", "-I"])
            .arg(&scratch.dir)
            .args(["-Wall", "-Wextra", "-Werror", "-c"])
            .arg(&rt_c)
            .arg("-o")
            .arg(&rt_exe_obj)
            .output()
            .expect("invoke authentic gcc to precompile standalone bowfin_rt_v2.c");
        assert!(
            out.status.success(),
            "precompiling standalone bowfin_rt_v2.c failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );

        Self {
            target,
            llc,
            gcc,
            scratch,
            rt_exe_obj,
        }
    }

    fn compile_case_executables(
        &self,
        prepared: &PreparedNativeModuleV2<'_>,
        case: &GeneratedTier2Case,
    ) -> (PathBuf, PathBuf, Vec<PathBuf>) {
        let ir = prepared.emit_llvm_ir().unwrap_or_else(|e| {
            panic!(
                "{}",
                format_tier2_reproducer_report(case, &format!("emit_llvm_ir failed: {e}"))
            )
        });
        let ir_repeat = prepared.emit_llvm_ir().expect("repeat emit_llvm_ir");
        if ir != ir_repeat || ir.as_bytes().contains(&BACKTICK_BYTE) {
            panic!(
                "{}",
                format_tier2_reproducer_report(
                    case,
                    "Direct LLVM IR emission was non-deterministic or contained 0x60 byte"
                )
            );
        }

        let c_src = prepared.emit_c17().unwrap_or_else(|e| {
            panic!(
                "{}",
                format_tier2_reproducer_report(case, &format!("emit_c17 failed: {e}"))
            )
        });
        let c_repeat = prepared.emit_c17().expect("repeat emit_c17");
        if c_src != c_repeat || c_src.as_bytes().contains(&BACKTICK_BYTE) {
            panic!(
                "{}",
                format_tier2_reproducer_report(
                    case,
                    "Restricted C17 emission was non-deterministic or contained 0x60 byte"
                )
            );
        }

        let exe_suffix = self.target.executable_suffix();
        let stem = format!("fuzz_s{}_c{}", case.seed, case.case_index);
        let ll_path = self.scratch.dir.join(format!("{stem}.ll"));
        let llvm_obj = self.scratch.dir.join(format!("{stem}.llvm.o"));
        let llvm_exe = self.scratch.dir.join(format!("{stem}_llvm{exe_suffix}"));

        let c_path = self.scratch.dir.join(format!("{stem}.c"));
        let c_obj = self.scratch.dir.join(format!("{stem}.c.o"));
        let c17_exe = self.scratch.dir.join(format!("{stem}_c17{exe_suffix}"));

        fs::write(&ll_path, ir.as_bytes()).expect("write case .ll");
        fs::write(&c_path, c_src.as_bytes()).expect("write case .c");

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
            .expect("spawn llc for Direct LLVM fuzz case");
        if !llc_out.status.success() {
            panic!(
                "{}",
                format_tier2_reproducer_report(
                    case,
                    &format!(
                        "llc Direct LLVM object compile failed: {}",
                        String::from_utf8_lossy(&llc_out.stderr)
                    )
                )
            );
        }
        if self.target.object_format() == ObjectFormat::PeCoff {
            let obj_bytes = fs::read(&llvm_obj).expect("read Direct LLVM COFF object");
            if let Err(err) = audit_coff_object_bytes(&obj_bytes, &format!("{stem}.llvm.o")) {
                panic!("{}", format_tier2_reproducer_report(case, &err));
            }
        }

        let mut gcc_c_cmd = Command::new(&self.gcc);
        gcc_c_cmd.args(["-std=c17", "-O0", "-m64"]);
        if self.target.object_format() == ObjectFormat::Elf {
            gcc_c_cmd.arg("-fPIC");
        }
        let gcc_c_out = gcc_c_cmd
            .args(["-fno-strict-aliasing", "-I"])
            .arg(&self.scratch.dir)
            .args(["-Wall", "-Wextra", "-Werror", "-c"])
            .arg(&c_path)
            .arg("-o")
            .arg(&c_obj)
            .output()
            .expect("spawn gcc -c for Restricted C17 fuzz case");
        if !gcc_c_out.status.success() {
            panic!(
                "{}",
                format_tier2_reproducer_report(
                    case,
                    &format!(
                        "gcc Restricted C17 object compile failed: {}",
                        String::from_utf8_lossy(&gcc_c_out.stderr)
                    )
                )
            );
        }
        if self.target.object_format() == ObjectFormat::PeCoff {
            let obj_bytes = fs::read(&c_obj).expect("read Restricted C17 COFF object");
            if let Err(err) = audit_coff_object_bytes(&obj_bytes, &format!("{stem}.c.o")) {
                panic!("{}", format_tier2_reproducer_report(case, &err));
            }
        }

        let link_flags: &[&str] = match self.target.object_format() {
            ObjectFormat::Elf => &["-m64", "-pie", "-Wl,-z,relro,-z,now,-z,noexecstack"],
            ObjectFormat::PeCoff => &[
                "-m64",
                "-static",
                "-Wl,--nxcompat,--dynamicbase,--high-entropy-va",
            ],
        };
        for (obj, exe_path, label) in [
            (&llvm_obj, &llvm_exe, "Direct LLVM executable link"),
            (&c_obj, &c17_exe, "Restricted C17 executable link"),
        ] {
            let link_out = Command::new(&self.gcc)
                .args(link_flags)
                .arg(obj)
                .arg(&self.rt_exe_obj)
                .arg("-o")
                .arg(exe_path)
                .output()
                .expect("spawn gcc executable link");
            if !link_out.status.success() {
                panic!(
                    "{}",
                    format_tier2_reproducer_report(
                        case,
                        &format!(
                            "{label} failed: {}",
                            String::from_utf8_lossy(&link_out.stderr)
                        )
                    )
                );
            }
            if self.target.object_format() == ObjectFormat::PeCoff {
                let pe_bytes = fs::read(exe_path).expect("read linked PE32+ executable");
                if let Err(err) = audit_pe_coff_executable_bytes(&pe_bytes, label) {
                    panic!("{}", format_tier2_reproducer_report(case, &err));
                }
            }
        }

        let cleanup_paths = vec![
            ll_path,
            llvm_obj,
            llvm_exe.clone(),
            c_path,
            c_obj,
            c17_exe.clone(),
        ];
        (llvm_exe, c17_exe, cleanup_paths)
    }
}

fn run_tier2_pecoff_executable_fuzz_sweep(config: Tier2FuzzConfig, host_target: NativeTarget) {
    let toolchain = PrecompiledExecutableToolchain::resolve_and_precompile_runtime(
        "three-way-tier2-pe",
        host_target,
    );
    let admission_limits = tier2_admission_limits();

    for case_index in config.case_indices() {
        let case = generate_tier2_case(config.seed, case_index);
        verify_negative_mutation_fails_closed_cleanly(&case);

        let exec = prepare_execution(&case.source, admission_limits).unwrap_or_else(|e| {
            panic!(
                "{}",
                format_tier2_reproducer_report(&case, &format!("prepare_execution failed: {e}"))
            )
        });
        let entry = exec.entry("fuzz_root").expect("fuzz_root entry");
        let prepared = prepare_named_native_module_v2_for_target(&exec, "fuzz_root", host_target)
            .unwrap_or_else(|e| {
                panic!(
                    "{}",
                    format_tier2_reproducer_report(
                        &case,
                        &format!("prepare_named_native_module_v2_for_target failed: {e}")
                    )
                )
            });

        let (llvm_exe, c17_exe, cleanup_paths) =
            toolchain.compile_case_executables(&prepared, &case);

        let label_prefix = format!("tier2-case-{case_index}");
        let exact_fuel = assert_three_way_run(
            &exec,
            prepared.plan(),
            entry,
            &llvm_exe,
            &c17_exe,
            ExecutionLimits::default(),
            &format!("{label_prefix}:full-budget"),
        );
        assert!(
            exact_fuel >= 2,
            "every Bowfin root charges at least 2 fuel units (entry + terminator)"
        );

        let exact_spent = assert_three_way_run(
            &exec,
            prepared.plan(),
            entry,
            &llvm_exe,
            &c17_exe,
            ExecutionLimits {
                steps: exact_fuel,
                ..ExecutionLimits::default()
            },
            &format!("{label_prefix}:exact-fuel"),
        );
        assert_eq!(exact_spent, exact_fuel);

        let boundary_cut = exact_fuel - 1;
        let boundary_spent = assert_three_way_run(
            &exec,
            prepared.plan(),
            entry,
            &llvm_exe,
            &c17_exe,
            ExecutionLimits {
                steps: boundary_cut,
                ..ExecutionLimits::default()
            },
            &format!("{label_prefix}:n-minus-1-fuel-cut"),
        );
        assert_eq!(boundary_spent, boundary_cut);

        if boundary_cut > 1 {
            let mut cut_rng = SplitMix64::for_case(config.seed ^ 0x55aa_55aa_55aa_55aa, case_index);
            let mid_cut = 1 + (cut_rng.next_u64() % (boundary_cut - 1));
            let mid_spent = assert_three_way_run(
                &exec,
                prepared.plan(),
                entry,
                &llvm_exe,
                &c17_exe,
                ExecutionLimits {
                    steps: mid_cut,
                    ..ExecutionLimits::default()
                },
                &format!("{label_prefix}:mid-run-fuel-cut"),
            );
            assert_eq!(mid_spent, mid_cut);
        }

        for path in cleanup_paths {
            let _ = fs::remove_file(path);
        }
    }
}

#[test]
#[ignore = "requires authentic llc (BOWFIN_LLC / llc-18 / llc) and gcc (BOWFIN_GCC / gcc); run with --ignored --test-threads=1"]
fn three_way_tier2_differential_fuzzer_across_all_four_skeleton_families() {
    let config = Tier2FuzzConfig::from_env();
    let host_target = NativeTarget::host()
        .expect("Tier 2 differential fuzzer requires a supported Stage N2B-2 native host target");
    if host_target.object_format() == ObjectFormat::PeCoff {
        run_tier2_pecoff_executable_fuzz_sweep(config, host_target);
        return;
    }

    let toolchain =
        PrecompiledSharedObjectToolchain::resolve_and_precompile_runtime("three-way-tier2");
    let admission_limits = tier2_admission_limits();

    for case_index in config.case_indices() {
        let case = generate_tier2_case(config.seed, case_index);
        verify_negative_mutation_fails_closed_cleanly(&case);

        let exec = prepare_execution(&case.source, admission_limits).unwrap_or_else(|e| {
            panic!(
                "{}",
                format_tier2_reproducer_report(&case, &format!("prepare_execution failed: {e}"))
            )
        });
        let prepared = prepare_named_native_module_v2(&exec, "fuzz_root").unwrap_or_else(|e| {
            panic!(
                "{}",
                format_tier2_reproducer_report(
                    &case,
                    &format!("prepare_named_native_module_v2 failed: {e}")
                )
            )
        });

        let (llvm_so, c17_so, cleanup_paths) =
            toolchain.compile_case_shared_objects(&prepared, &case);

        // 1. Default fuel budget run: verify exact 3-way completion or RangeTrap parity.
        let exact_fuel = assert_three_way_shared_object_parity(
            &exec,
            &llvm_so,
            &c17_so,
            ExecutionLimits::default(),
            &case,
            "full-budget",
        );
        assert!(
            exact_fuel >= 2,
            "every Bowfin root charges at least 2 fuel units (entry + terminator)"
        );

        // 2. Exact-fuel boundary (steps == exact_fuel) and N - 1 fuel-cut boundary
        //    (steps == exact_fuel - 1), proving to the single fuel unit that all
        //    three engines charge the exact same step budget, plus a randomized
        //    mid-execution fuel cut reusing the prebuilt .so files via
        //    NativeExecutionSessionV2::from_shared_object.
        let exact_spent = assert_three_way_shared_object_parity(
            &exec,
            &llvm_so,
            &c17_so,
            ExecutionLimits {
                steps: exact_fuel,
                ..ExecutionLimits::default()
            },
            &case,
            "exact-fuel",
        );
        assert_eq!(exact_spent, exact_fuel);

        let boundary_cut = exact_fuel - 1;
        let boundary_spent = assert_three_way_shared_object_parity(
            &exec,
            &llvm_so,
            &c17_so,
            ExecutionLimits {
                steps: boundary_cut,
                ..ExecutionLimits::default()
            },
            &case,
            "n-minus-1-fuel-cut",
        );
        assert_eq!(boundary_spent, boundary_cut);

        if boundary_cut > 1 {
            let mut cut_rng = SplitMix64::for_case(config.seed ^ 0x55aa_55aa_55aa_55aa, case_index);
            let mid_cut = 1 + (cut_rng.next_u64() % (boundary_cut - 1));
            let mid_spent = assert_three_way_shared_object_parity(
                &exec,
                &llvm_so,
                &c17_so,
                ExecutionLimits {
                    steps: mid_cut,
                    ..ExecutionLimits::default()
                },
                &case,
                "mid-run-fuel-cut",
            );
            assert_eq!(mid_spent, mid_cut);
        }

        // Remove per-case artifacts immediately so deep multi-thousand-case sweeps
        // consume constant scratch disk space.
        for path in cleanup_paths {
            let _ = fs::remove_file(path);
        }
    }
}
