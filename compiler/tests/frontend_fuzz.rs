//! Issue #228 Tier 1 zero-dependency frontend crash, determinism, and
//! diagnostic-hygiene fuzzer.
//!
//! This integration test target exercises parse_source, compile_source,
//! verify::verify_report, mir::lower, and execution::prepare_execution directly
//! on standard Cargo test worker threads across four complementary input streams:
//! 1. Deterministic SplitMix64 PRNG and environment configuration controls
//!    (BOWFIN_FUZZ_SEED defaulting to 2112 and BOWFIN_FUZZ_CASES defaulting to 50).
//! 2. Grammar-driven valid and semantically mutated Bowfin programs spanning
//!    named ranges, nominal subranges, ordinary and linear records, explicit
//!    destructuring, shared and mutable borrows, verified contracts, monotone
//!    while loops, Result, match, or return, and static on error compensation.
//! 3. Repository corpus mutations derived from examples/*.bow via UTF-8
//!    boundary truncation, interior slice deletion, token duplication and
//!    swapping, and cross-file token splicing.
//! 4. Structural boundary probes (63, 64, 65, and 120+ combined nesting depths,
//!    integer literal extremes, identifier length limits, comment boundaries)
//!    and adversarial Unicode, control-character, delimiter, and operator inputs.
//!
//! Every input must terminate without panicking or overflowing a 2 MiB worker
//! stack, produce deterministic results across repeated invocations, and emit
//! zero 0x60 Markdown backtick bytes in any diagnostic message or field.

use std::env;
use std::fs;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;

use bowfin_compiler::diagnostics::Diagnostic;
use bowfin_compiler::execution::{prepare_execution, render_admission_error, AdmissionLimits};
use bowfin_compiler::mir;
use bowfin_compiler::verify::verify_report;
use bowfin_compiler::{compile_source, parse_source, FrontendError};

// Default deterministic master seed shared by Tier 1 and Tier 2 fuzzers when
// BOWFIN_FUZZ_SEED is not set in the process environment.
const DEFAULT_FUZZ_SEED: u64 = 2112;

// Default base fuzz case count per stream multiplier when BOWFIN_FUZZ_CASES is
// not set in the process environment.
const DEFAULT_FUZZ_CASES: usize = 50;

// ASCII byte value for the grave accent / Markdown backtick character, checked
// numerically so neither production diagnostics nor test source contain raw
// Markdown formatting delimiters.
const BACKTICK_BYTE: u8 = 0x60;

// Domain separation tags mixed into SplitMix64::for_case so each Tier 1 stream
// explores an independent deterministic trajectory under the same master seed.
const STREAM_GRAMMAR_TAG: u64 = 0x5431_4752_414d_3031;
const STREAM_CORPUS_TAG: u64 = 0x5431_434f_5250_3032;
const STREAM_ADVERSARIAL_TAG: u64 = 0x5431_4144_5653_3033;

// Pure-Rust deterministic 64-bit SplitMix64 pseudo-random number generator.
// Concrete struct with zero generic parameters to satisfy TC-001.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    // Initialize a SplitMix64 generator directly from a 64-bit seed state.
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    // Derive an isolated per-case generator from master_seed, a fixed stream
    // domain tag, and the zero-based case_index so any individual case can be
    // replayed in O(1) without running preceding cases.
    fn for_case(master_seed: u64, stream_tag: u64, case_index: usize) -> Self {
        let mut mixer = Self::new(master_seed ^ stream_tag);
        let mixed_header = mixer.next_u64();
        let mut case_rng =
            Self::new(mixed_header ^ (case_index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let _ = case_rng.next_u64();
        case_rng
    }

    // Advance the internal state by the golden-ratio Weyl increment and apply
    // Stafford Mix13 bit-avalanche finalization.
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    // Sample an unbiased index in 0..upper_exclusive (panicking if zero).
    fn next_usize(&mut self, upper_exclusive: usize) -> usize {
        assert!(
            upper_exclusive > 0,
            "SplitMix64::next_usize requires positive upper bound"
        );
        (self.next_u64() % (upper_exclusive as u64)) as usize
    }

    // Sample an unbiased boolean bit from the high bit of next_u64.
    fn next_bool(&mut self) -> bool {
        (self.next_u64() >> 63) != 0
    }

    // Sample an inclusive signed 64-bit integer within min..=max.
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

// Parsed fuzz harness configuration obtained from process environment variables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FuzzConfig {
    seed: u64,
    cases: usize,
    only_case: Option<usize>,
}

impl FuzzConfig {
    // Read BOWFIN_FUZZ_SEED (default 2112), BOWFIN_FUZZ_CASES (default 50), and
    // optional BOWFIN_FUZZ_ONLY_CASE from the live process environment.
    fn from_env() -> Self {
        let seed_raw = env::var("BOWFIN_FUZZ_SEED").ok();
        let cases_raw = env::var("BOWFIN_FUZZ_CASES").ok();
        let only_raw = env::var("BOWFIN_FUZZ_ONLY_CASE").ok();
        Self::parse_values(
            seed_raw.as_deref(),
            cases_raw.as_deref(),
            only_raw.as_deref(),
        )
        .unwrap_or_else(|msg| panic!("invalid Bowfin fuzz environment configuration: {msg}"))
    }

    // Parse optional string values for seed, case count, and single-case filter
    // fail-closed so misconfigured environment variables never silently fall
    // back or execute zero cases.
    fn parse_values(
        seed_raw: Option<&str>,
        cases_raw: Option<&str>,
        only_raw: Option<&str>,
    ) -> Result<Self, String> {
        let seed = match seed_raw {
            None => DEFAULT_FUZZ_SEED,
            Some(raw) => parse_u64_seed(raw)?,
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
                let idx = trimmed.parse::<usize>().map_err(|_| {
                    format!("BOWFIN_FUZZ_ONLY_CASE must be a non-negative integer, got '{trimmed}'")
                })?;
                Some(idx)
            }
        };
        Ok(Self {
            seed,
            cases,
            only_case,
        })
    }

    // Expand the case index range for a stream with total_cases = self.cases * multiplier,
    // honoring BOWFIN_FUZZ_ONLY_CASE when set for instant single-case replay.
    fn case_indices(self, multiplier: usize) -> Vec<usize> {
        if let Some(single) = self.only_case {
            vec![single]
        } else {
            let total = self.cases.saturating_mul(multiplier.max(1));
            (0..total).collect()
        }
    }
}

// Parse a decimal or 0x-prefixed hexadecimal 64-bit integer seed string.
fn parse_u64_seed(raw: &str) -> Result<u64, String> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16)
            .map_err(|_| format!("BOWFIN_FUZZ_SEED invalid hex integer '{trimmed}'"))
    } else {
        trimmed
            .parse::<u64>()
            .map_err(|_| format!("BOWFIN_FUZZ_SEED invalid decimal integer '{trimmed}'"))
    }
}

// Format a self-contained failure report with exact replay instructions and
// source text whenever a Tier 1 invariant fails or unwinds.
fn format_tier1_failure(
    seed: u64,
    stream_label: &str,
    case_index: usize,
    source: &str,
    detail: &str,
) -> String {
    format!(
        "Tier 1 frontend fuzz invariant failure\n\
         stream: {stream_label}\n\
         BOWFIN_FUZZ_SEED: {seed}\n\
         case index: {case_index}\n\
         replay command: BOWFIN_FUZZ_SEED={seed} BOWFIN_FUZZ_ONLY_CASE={case_index} cargo test --locked --package bowfin-compiler --test frontend_fuzz -j 2\n\
         detail: {detail}\n\
         --- BEGIN BOWFIN REPRODUCER ({len} bytes) ---\n\
         {source}\n\
         --- END BOWFIN REPRODUCER ---",
        len = source.len()
    )
}

// Assert that a compiler-emitted diagnostic or error string contains zero 0x60
// Markdown backtick bytes whenever the input source itself did not inject 0x60.
fn source_has_non_comment_backtick(source: &str) -> bool {
    for line in source.lines() {
        let code_prefix = line.split("//").next().unwrap_or("");
        if code_prefix.as_bytes().contains(&BACKTICK_BYTE) {
            return true;
        }
    }
    false
}

fn assert_no_backticks_in_text(
    text: &str,
    field_label: &str,
    seed: u64,
    stream_label: &str,
    case_index: usize,
    source: &str,
) {
    if source_has_non_comment_backtick(source) {
        return;
    }
    if text.as_bytes().contains(&BACKTICK_BYTE) {
        panic!(
            "{}",
            format_tier1_failure(
                seed,
                stream_label,
                case_index,
                source,
                &format!("found 0x60 backtick byte in {field_label}: {text:?}"),
            )
        );
    }
}

// Inspect every field of a structured Diagnostic as well as its rendered form
// to guarantee zero 0x60 Markdown backtick bytes across all frontend, verifier,
// and MIR lowering diagnostic paths.
fn assert_diagnostic_clean(
    diag: &Diagnostic,
    phase_label: &str,
    seed: u64,
    stream_label: &str,
    case_index: usize,
    source: &str,
) {
    assert_no_backticks_in_text(
        &diag.message,
        &format!("{phase_label} Diagnostic.message"),
        seed,
        stream_label,
        case_index,
        source,
    );
    assert_no_backticks_in_text(
        &diag.required,
        &format!("{phase_label} Diagnostic.required"),
        seed,
        stream_label,
        case_index,
        source,
    );
    for (idx, fact) in diag.known.iter().enumerate() {
        assert_no_backticks_in_text(
            fact,
            &format!("{phase_label} Diagnostic.known[{idx}]"),
            seed,
            stream_label,
            case_index,
            source,
        );
    }
    assert_no_backticks_in_text(
        &diag.conclusion,
        &format!("{phase_label} Diagnostic.conclusion"),
        seed,
        stream_label,
        case_index,
        source,
    );
    let rendered = diag.render("tier1_fuzz.bow", source);
    if !source.as_bytes().contains(&BACKTICK_BYTE) {
        assert_no_backticks_in_text(
            &rendered,
            &format!("{phase_label} Diagnostic::render"),
            seed,
            stream_label,
            case_index,
            source,
        );
    }
}

// Verify all structured diagnostics inside a FrontendError and its Display text.
fn assert_frontend_error_clean(
    err: &FrontendError,
    seed: u64,
    stream_label: &str,
    case_index: usize,
    source: &str,
) {
    let display_text = err.to_string();
    assert_no_backticks_in_text(
        &display_text,
        "FrontendError Display",
        seed,
        stream_label,
        case_index,
        source,
    );
    match err {
        FrontendError::Lex(lex_err) => {
            assert_no_backticks_in_text(
                &lex_err.message,
                "LexError.message",
                seed,
                stream_label,
                case_index,
                source,
            );
        }
        FrontendError::Parse(parse_err) => {
            assert_no_backticks_in_text(
                &parse_err.message,
                "ParseError.message",
                seed,
                stream_label,
                case_index,
                source,
            );
        }
        FrontendError::Resolve(diags) => {
            for diag in diags {
                assert_diagnostic_clean(diag, "Resolve", seed, stream_label, case_index, source);
            }
        }
        FrontendError::Type(diags) => {
            for diag in diags {
                assert_diagnostic_clean(diag, "Type", seed, stream_label, case_index, source);
            }
        }
        FrontendError::Ownership(diags) => {
            for diag in diags {
                assert_diagnostic_clean(diag, "Ownership", seed, stream_label, case_index, source);
            }
        }
        FrontendError::Effects(diags) => {
            for diag in diags {
                assert_diagnostic_clean(diag, "Effects", seed, stream_label, case_index, source);
            }
        }
    }
}

// Compare two FrontendError values for exact phase, span, and diagnostic parity.
fn frontend_errors_match(left: &FrontendError, right: &FrontendError) -> bool {
    match (left, right) {
        (FrontendError::Lex(a), FrontendError::Lex(b)) => a == b,
        (FrontendError::Parse(a), FrontendError::Parse(b)) => a == b,
        (FrontendError::Resolve(a), FrontendError::Resolve(b)) => a == b,
        (FrontendError::Type(a), FrontendError::Type(b)) => a == b,
        (FrontendError::Ownership(a), FrontendError::Ownership(b)) => a == b,
        (FrontendError::Effects(a), FrontendError::Effects(b)) => a == b,
        _ => false,
    }
}

// Run the complete Tier 1 frontend oracle on a candidate source string:
// - zero panics or aborts across parse_source, compile_source, verify_report,
//   mir::lower, and prepare_execution on the active test worker thread;
// - bit-identical deterministic outputs across repeated calls;
// - zero 0x60 Markdown backticks in any diagnostic message, field, or render.
// Returns true when compile_source accepted the input into canonical HIR.
fn verify_frontend_invariants(
    source: &str,
    seed: u64,
    stream_label: &str,
    case_index: usize,
) -> bool {
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
        // 1. Direct syntactic parse determinism and diagnostic backtick audit.
        let parse_a = parse_source(source);
        let parse_b = parse_source(source);
        match (&parse_a, &parse_b) {
            (Ok(ast_a), Ok(ast_b)) => {
                assert_eq!(ast_a, ast_b, "non-deterministic AST from parse_source");
            }
            (Err(err_a), Err(err_b)) => {
                assert!(
                    frontend_errors_match(err_a, err_b),
                    "non-deterministic error from parse_source: {err_a:?} vs {err_b:?}"
                );
                assert_frontend_error_clean(err_a, seed, stream_label, case_index, source);
            }
            _ => panic!("parse_source flipped between Ok and Err on identical source"),
        }

        // 2. Full compile_source determinism, zero-backtick diagnostic check,
        //    and downstream verifier + MIR lowering checks when HIR succeeds.
        let compile_a = compile_source(source);
        let compile_b = compile_source(source);
        let accepted = match (&compile_a, &compile_b) {
            (Ok(hir_a), Ok(hir_b)) => {
                assert_eq!(hir_a, hir_b, "non-deterministic HIR from compile_source");

                let report_a = verify_report(hir_a);
                let report_b = verify_report(hir_b);
                assert_eq!(
                    report_a.functions_proven, report_b.functions_proven,
                    "non-deterministic functions_proven in verify_report"
                );
                assert_eq!(
                    report_a.calls_checked, report_b.calls_checked,
                    "non-deterministic calls_checked in verify_report"
                );
                assert_eq!(
                    report_a.final_values, report_b.final_values,
                    "non-deterministic final_values in verify_report"
                );
                assert_eq!(
                    report_a.diagnostics, report_b.diagnostics,
                    "non-deterministic diagnostics in verify_report"
                );
                for diag in &report_a.diagnostics {
                    assert_diagnostic_clean(
                        diag,
                        "Verifier",
                        seed,
                        stream_label,
                        case_index,
                        source,
                    );
                }

                let mir_a = mir::lower(hir_a);
                let mir_b = mir::lower(hir_b);
                assert_eq!(mir_a, mir_b, "non-deterministic MIR from mir::lower");
                true
            }
            (Err(err_a), Err(err_b)) => {
                assert!(
                    frontend_errors_match(err_a, err_b),
                    "non-deterministic error from compile_source: {err_a:?} vs {err_b:?}"
                );
                assert_eq!(
                    err_a.to_string(),
                    err_b.to_string(),
                    "non-deterministic FrontendError Display output"
                );
                assert_frontend_error_clean(err_a, seed, stream_label, case_index, source);
                false
            }
            _ => panic!("compile_source flipped between Ok and Err on identical source"),
        };

        // 3. Bounded prepare_execution determinism and admission diagnostic audit.
        let prep_a = prepare_execution(source, AdmissionLimits::default());
        let prep_b = prepare_execution(source, AdmissionLimits::default());
        match (&prep_a, &prep_b) {
            (Ok(_), Ok(_)) => {}
            (Err(err_a), Err(err_b)) => {
                assert_eq!(
                    err_a, err_b,
                    "non-deterministic ExecutionError from prepare_execution"
                );
                assert_no_backticks_in_text(
                    &err_a.to_string(),
                    "prepare_execution ExecutionError Display",
                    seed,
                    stream_label,
                    case_index,
                    source,
                );
                if let Ok(rendered) = render_admission_error(err_a, 65_536) {
                    assert_no_backticks_in_text(
                        &rendered,
                        "render_admission_error",
                        seed,
                        stream_label,
                        case_index,
                        source,
                    );
                }
            }
            _ => panic!("prepare_execution flipped between Ok and Err on identical source"),
        }

        accepted
    }));

    match outcome {
        Ok(accepted) => accepted,
        Err(payload) => {
            let panic_msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_owned()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".to_owned()
            };
            panic!(
                "{}",
                format_tier1_failure(seed, stream_label, case_index, source, &panic_msg)
            );
        }
    }
}

// Synthesize a rich, valid Bowfin program exercising ranges, nominal subranges,
// ordinary and linear records, destructuring, borrows, verified contracts,
// monotone loops, Result, match, or return, and on error compensation.
fn synthesize_valid_grammar_program(rng: &mut SplitMix64) -> String {
    let hi = rng.next_i64_inclusive(120, 400);
    let sub_hi = rng.next_i64_inclusive(20, 60);
    let init_charge = rng.next_i64_inclusive(40, 80);
    let spend = rng.next_i64_inclusive(5, 20);
    let loop_steps = rng.next_i64_inclusive(2, 6);
    let ok_flag = if rng.next_bool() { "true" } else { "false" };
    let short_a = if rng.next_bool() { "true" } else { "false" };
    let short_b = if rng.next_bool() { "true" } else { "false" };

    format!(
        "// Tier 1 grammar-synthesized frontend program.\n\n\
         // Primary bounded integer domain.\n\
         type Meter = range 0..{hi};\n\
         // Narrower nominal subrange inside Meter.\n\
         type Delta = range 0..{sub_hi} of Meter;\n\
         // Error code domain for fallible steps.\n\
         type Code = range 1..9;\n\n\
         // Ordinary mutable accumulator record.\n\
         record Ledger {{\n\
             total: Meter,\n\
             aborted: Delta\n\
         }}\n\n\
         // Linear must-consume lease record.\n\
         linear record Ticket {{\n\
             tag: Delta,\n\
             weight: Meter\n\
         }}\n\n\
         // Verified contract depleting Ledger.total by a bounded Meter amount.\n\
         verified function drain(ledger: &mutable Ledger, amount: Meter)\n\
             requires amount <= ledger.total\n\
             ensures ledger.total == old(ledger.total) - amount\n\
         {{\n\
             ledger.total -= amount;\n\
         }}\n\n\
         // Identity constructor for Delta values.\n\
         function mk_delta(d: Delta) -> Delta {{\n\
             return d;\n\
         }}\n\n\
         // Identity constructor for Meter values.\n\
         function mk_meter(m: Meter) -> Meter {{\n\
             return m;\n\
         }}\n\n\
         // Identity constructor for Code values.\n\
         function mk_code(c: Code) -> Code {{\n\
             return c;\n\
         }}\n\n\
         // Read current total through a shared borrow.\n\
         function inspect_ledger(ledger: &Ledger) -> Meter {{\n\
             return ledger.total;\n\
         }}\n\n\
         // Open a linear Ticket or fail with Code.\n\
         function acquire_ticket(allow: bool, tag: Delta, weight: Meter) -> Result<success: Ticket, failure: Code> {{\n\
             if allow {{\n\
                 return Ok(Ticket {{ weight: weight, tag: tag }});\n\
             }}\n\
             return Error(mk_code(3));\n\
         }}\n\n\
         // Consume a linear Ticket on the happy path via explicit destructuring.\n\
         function commit_ticket(ledger: &mutable Ledger, ticket: Ticket) -> Meter {{\n\
             let Ticket {{ tag, weight }} = ticket;\n\
             let _unused_tag = tag;\n\
             return ledger.total + weight;\n\
         }}\n\n\
         // Consume a linear Ticket on an error propagation edge.\n\
         function abort_ticket(ledger: &mutable Ledger, ticket: Ticket) {{\n\
             let Ticket {{ tag, weight: _w }} = ticket;\n\
             ledger.aborted = tag;\n\
         }}\n\n\
         // Fallible step exercising short-circuit boolean guards and while loops.\n\
         function run_pipeline(seed_total: Meter) -> Result<success: Meter, failure: Code> {{\n\
             let mutable ledger = Ledger {{ total: seed_total, aborted: 0 }};\n\
             let t1 = acquire_ticket(true, 2, {spend}) or return;\n\
             on error abort_ticket(&mutable ledger, t1);\n\
             let mutable idx = mk_delta(0);\n\
             while idx <= {loop_steps} {{\n\
                 idx += 1;\n\
                 if ({short_a} && (idx == 1)) || ({short_b} && false) {{\n\
                     continue;\n\
                 }}\n\
                 if idx == {loop_steps} {{\n\
                     break;\n\
                 }}\n\
             }}\n\
             let t2 = acquire_ticket({ok_flag}, 4, 5) or return;\n\
             on error abort_ticket(&mutable ledger, t2);\n\
             let v2 = commit_ticket(&mutable ledger, t2);\n\
             let v1 = commit_ticket(&mutable ledger, t1);\n\
             let chosen = if v2 <= v1 {{ v1 }} else {{ v2 }};\n\
             return Ok(chosen);\n\
         }}\n\n\
         // Zero-parameter root matching Result outcomes.\n\
         function demo_root() -> Meter {{\n\
             let mutable ledger = Ledger {{ total: {init_charge}, aborted: 0 }};\n\
             let pending = run_pipeline(inspect_ledger(&ledger));\n\
             match pending {{\n\
                 Ok(val) => {{ return val; }}\n\
                 Error(_code) => {{ return inspect_ledger(&ledger); }}\n\
             }}\n\
         }}\n"
    )
}

// Apply one of 16 targeted syntactic, type, ownership, linearity, LSEC, or
// contract fault mutations to a valid synthesized Bowfin program so every error
// phase (lex, parse, resolve, type, ownership, effects, verifier) is exercised.
fn apply_semantic_fault_mutation(base: &str, mutation_kind: usize) -> String {
    match mutation_kind % 16 {
        // 0: Keep valid program intact to exercise positive compile + verify + MIR lowering.
        0 => base.to_owned(),
        // 1: Drop linear consumption on t1 to trigger linear must-consume diagnostic.
        1 => base.replace("let v1 = commit_ticket(&mutable ledger, t1);\n", "let v1 = mk_meter(1);\n"),
        // 2: Double-move linear Ticket t2 to trigger moved-linear-value diagnostic.
        2 => base.replace(
            "let v2 = commit_ticket(&mutable ledger, t2);",
            "let _dup = commit_ticket(&mutable ledger, t2); let v2 = commit_ticket(&mutable ledger, t2);",
        ),
        // 3: Duplicate on error compensation for the same linear binding t1.
        3 => base.replace(
            "on error abort_ticket(&mutable ledger, t1);",
            "on error abort_ticket(&mutable ledger, t1);\n    on error abort_ticket(&mutable ledger, t1);",
        ),
        // 4: Arm on error inside a while loop for outer linear binding t1.
        4 => base.replace(
            "on error abort_ticket(&mutable ledger, t1);",
            "",
        ).replace(
            "idx += 1;",
            "idx += 1;\n        on error abort_ticket(&mutable ledger, t1);",
        ),
        // 5: Strip mutable qualifier from ledger in demo_root to trigger immutable borrow error.
        5 => base.replace("let mutable ledger = Ledger", "let ledger = Ledger"),
        // 6: Violate verified contract postcondition by subtracting wrong amount.
        6 => base.replace("ledger.total -= amount;", "ledger.total -= 1;"),
        // 7: Introduce unknown identifier in resolver phase.
        7 => base.replace("return inspect_ledger(&ledger);", "return unknown_helper(&ledger);"),
        // 8: Introduce domain type mismatch between Code and Meter.
        8 => base.replace("return Error(mk_code(3));", "return Ok(mk_code(3));"),
        // 9: Partial record destructuring missing a declared field.
        9 => base.replace("let Ticket { tag, weight } = ticket;", "let Ticket { tag } = ticket;"),
        // 10: Inverted range bounds (min > max).
        10 => base.replace("type Code = range 1..9;", "type Code = range 9..1;"),
        // 11: Nominal subrange exceeding parent range bounds.
        11 => base.replace("of Meter;", "of Code;"),
        // 12: Unsupported multiplication operator in expression position.
        12 => base.replace("return ledger.total + weight;", "return weight * weight;"),
        // 13: Non-exhaustive match missing Error arm.
        13 => base.replace("Error(_code) => { return inspect_ledger(&ledger); }", ""),
        // 14: Undeclared effects io call mismatch.
        14 => base.replace(
            "function inspect_ledger(ledger: &Ledger) -> Meter {",
            "function inspect_ledger(ledger: &Ledger) -> Meter effects io {",
        ),
        // 15: Truncate trailing closing brace to trigger EOF parse error.
        _ => base[..base.len().saturating_sub(4)].to_owned(),
    }
}

// Collect all valid UTF-8 character boundary byte offsets in text (including 0
// and text.len()) so random slicing never panics inside Rust string indexing.
fn utf8_char_boundaries(text: &str) -> Vec<usize> {
    let mut bounds: Vec<usize> = text.char_indices().map(|(idx, _)| idx).collect();
    bounds.push(text.len());
    bounds
}

// Split Bowfin source into coarse whitespace- and punctuation-delimited slices
// for token-level duplication, deletion, swapping, and cross-file splicing.
fn coarse_tokens(source: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = source.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push(&source[start..i]);
        } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            out.push(&source[start..i]);
        } else if bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push(&source[start..i]);
        } else {
            let start = i;
            if let Some(ch) = source[i..].chars().next() {
                i += ch.len_utf8();
                out.push(&source[start..i]);
            } else {
                break;
            }
        }
    }
    out
}

// Load all repository examples/*.bow files sorted deterministically by filename.
fn load_sorted_examples_corpus() -> Vec<(String, String)> {
    let examples_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root parent of compiler/")
        .join("examples");
    let mut entries: Vec<(String, String)> = fs::read_dir(&examples_dir)
        .expect("read examples/ directory")
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("bow") {
                return None;
            }
            let name = path.file_name()?.to_str()?.to_owned();
            let content = fs::read_to_string(&path).expect("read .bow example as UTF-8");
            Some((name, content))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(
        !entries.is_empty(),
        "examples/ corpus must contain at least one .bow file"
    );
    entries
}

// Mutate one or two corpus programs using UTF-8 boundary slicing or token-level
// splicing, duplication, deletion, and swapping while stripping any accidental
// 0x60 byte so compiler-emitted backtick detection stays exact.
fn mutate_corpus_entry(corpus: &[(String, String)], rng: &mut SplitMix64) -> String {
    let (_, primary) = &corpus[rng.next_usize(corpus.len())];
    let mode = rng.next_usize(6);
    let mutated = match mode {
        // 0: UTF-8 prefix truncation.
        0 => {
            let bounds = utf8_char_boundaries(primary);
            let cut = bounds[rng.next_usize(bounds.len())];
            primary[..cut].to_owned()
        }
        // 1: UTF-8 suffix slice.
        1 => {
            let bounds = utf8_char_boundaries(primary);
            let cut = bounds[rng.next_usize(bounds.len())];
            primary[cut..].to_owned()
        }
        // 2: Delete an interior UTF-8 slice.
        2 => {
            let bounds = utf8_char_boundaries(primary);
            let a = rng.next_usize(bounds.len());
            let b = rng.next_usize(bounds.len());
            let (lo, hi) = if a <= b {
                (bounds[a], bounds[b])
            } else {
                (bounds[b], bounds[a])
            };
            let mut out = String::with_capacity(primary.len());
            out.push_str(&primary[..lo]);
            out.push_str(&primary[hi..]);
            out
        }
        // 3: Duplicate and swap coarse tokens within one example.
        3 => {
            let mut toks: Vec<&str> = coarse_tokens(primary);
            if toks.len() >= 2 {
                let edits = 1 + rng.next_usize(6);
                for _ in 0..edits {
                    let i = rng.next_usize(toks.len());
                    let j = rng.next_usize(toks.len());
                    if rng.next_bool() {
                        toks.swap(i, j);
                    } else if toks.len() < 1024 {
                        let dup = toks[i];
                        toks.insert(j, dup);
                    }
                }
            }
            toks.concat()
        }
        // 4: Delete random non-whitespace tokens from an example.
        4 => {
            let toks = coarse_tokens(primary);
            let mut out = String::with_capacity(primary.len());
            for tok in toks {
                if !tok.trim().is_empty() && rng.next_usize(7) == 0 {
                    continue;
                }
                out.push_str(tok);
            }
            out
        }
        // 5: Cross-file token splice between two distinct examples.
        _ => {
            let (_, secondary) = &corpus[rng.next_usize(corpus.len())];
            let toks_a = coarse_tokens(primary);
            let toks_b = coarse_tokens(secondary);
            let cut_a = if toks_a.is_empty() {
                0
            } else {
                rng.next_usize(toks_a.len())
            };
            let cut_b = if toks_b.is_empty() {
                0
            } else {
                rng.next_usize(toks_b.len())
            };
            let mut out = String::new();
            for t in &toks_a[..cut_a] {
                out.push_str(t);
            }
            out.push('\n');
            for t in &toks_b[cut_b..] {
                out.push_str(t);
            }
            out
        }
    };
    mutated.replace(BACKTICK_BYTE as char, "~")
}

// Fixed block-nesting counts paired with binary addition spine lengths to probe
// combined block + expression depth neighbors below, at, and above
// UNBOUNDED_PARSER_DEPTH_CAP (64) and bounded traversal_depth (24 default, 32 max).
const COMBINED_IF_DEPTH_SAMPLES: &[usize] = &[0, 20, 30, 60, 61, 62, 65, 120];
const COMBINED_ADD_TERM_SAMPLES: &[usize] = &[0, 1, 2, 4, 31, 32, 33, 40, 62, 63, 90];

// Synthesize a valid Bowfin combined block-and-expression nesting probe that
// binds mutable local acc from typed parameter seed (avoiding unsupported local
// let type annotations) and wraps an iterative acc + 0 + ... + 0 assignment
// inside if_depth nested conditional blocks.
//
// Exact combined parser depth accounting under UNBOUNDED_PARSER_DEPTH_CAP (64):
// - Outer function body block enters depth 1; if_depth nested if blocks reach
//   enclosing block depth 1 + if_depth.
// - When add_terms == 0, parsing the lone RHS primary operand enters
//   parse_expression_at (if_depth + 2) and parse_primary_at (if_depth + 3).
// - When add_terms >= 1, parsing each binary + RHS operand enters
//   parse_expression_at (if_depth + 2), parse_unary_at (if_depth + 3), and
//   parse_primary_at (if_depth + 4), while visit_unbounded seeds at
//   if_depth + 2 and descends add_terms binary edges to if_depth + 2 + add_terms.
// Consequently, compile_source accepts the probe iff
// if_depth + 2 + expr_span <= 64 (where expr_span is 1 for add_terms == 0 and
// add_terms.max(2) for add_terms >= 1), and fails closed strictly on the
// 64-level parser nesting cap above that threshold.
fn build_combined_if_add_probe(if_depth: usize, add_terms: usize) -> String {
    let mut src = String::from(
        "// Nesting boundary probe.\ntype N = range 0..100;\nfunction probe(seed: N) -> N {\n    let mutable acc = seed;\n",
    );
    for _ in 0..if_depth {
        src.push_str("    if true { ");
    }
    src.push_str("acc = acc");
    for _ in 0..add_terms {
        src.push_str(" + 0");
    }
    src.push(';');
    for _ in 0..if_depth {
        src.push_str(" }");
    }
    src.push_str("\n    return acc;\n}\n");
    src
}

// Return true iff build_combined_if_add_probe(if_depth, add_terms) fits within
// the 64-level combined parser recursion and expression nesting budget.
const fn combined_if_add_probe_fits_64_cap(if_depth: usize, add_terms: usize) -> bool {
    let expr_span = if add_terms == 0 {
        1
    } else if add_terms == 1 {
        2
    } else {
        add_terms
    };
    if_depth + 2 + expr_span <= 64
}

// Build deterministic boundary probe inputs covering exact combined nesting
// depth neighbors (including 63, 64, 65, and 120+), numeric range/literal
// extremes, identifier length thresholds, and comment/whitespace corner cases.
fn deterministic_boundary_probes() -> Vec<String> {
    // Empty, whitespace-only, and comment-only files (with and without trailing newline).
    let mut probes = vec![
        String::new(),
        "   \t\r\n  \n".to_owned(),
        "// single comment without trailing newline".to_owned(),
        "// first comment\n// second comment with UTF-8: \u{05e9}\u{05dc}\u{05d5}\u{05dd}\n"
            .to_owned(),
    ];

    // Combined block + expression depth neighbors around UNBOUNDED_PARSER_DEPTH_CAP (64)
    // and prepare_execution bounded traversal_depth (24 default, 32 max).
    for &if_depth in COMBINED_IF_DEPTH_SAMPLES {
        for &add_terms in COMBINED_ADD_TERM_SAMPLES {
            probes.push(build_combined_if_add_probe(if_depth, add_terms));
        }
    }

    // Deeply nested parentheses, unary operators, while loops, and match arms.
    for depth in [23usize, 24, 25, 32, 33, 63, 64, 65, 140] {
        let open_parens = "(".repeat(depth);
        let close_parens = ")".repeat(depth);
        probes.push(format!(
            "// Parenthesis depth probe.\nfunction p() -> bool {{ return {open_parens}true{close_parens}; }}\n"
        ));

        let bangs = "!".repeat(depth);
        probes.push(format!(
            "// Unary negation depth probe.\nfunction u() -> bool {{ return {bangs}true; }}\n"
        ));
    }

    // Integer literal and range bound extremes (0, i64::MAX, u64::MAX, overflow digits).
    for literal in [
        "0",
        "9223372036854775807",
        "9223372036854775808",
        "18446744073709551615",
        "18446744073709551616",
        "99999999999999999999999999999999999999999",
    ] {
        probes.push(format!(
            "// Numeric literal boundary probe.\ntype R = range 0..{literal};\nfunction f() -> R {{ return {literal}; }}\n"
        ));
        probes.push(format!(
            "// Signed range minimum boundary probe.\ntype R = range -{literal}..10;\nfunction f() -> R {{ return -{literal}; }}\n"
        ));
    }

    // Identifier byte-length boundaries around 128 (default) and 256 (MAX).
    for ident_len in [1usize, 127, 128, 129, 255, 256, 257, 600] {
        let ident = "x".repeat(ident_len);
        probes.push(format!(
            "// Identifier length boundary probe.\ntype R = range 0..10;\nfunction {ident}() -> R {{ return 1; }}\n"
        ));
    }

    probes
}

// Synthesize an adversarial token/character storm combining unbalanced
// delimiters, reserved Result spellings, unsupported punctuation, control
// bytes, and multi-byte UTF-8 / BiDi codepoints (excluding 0x60 so compiler
// diagnostic backtick checks remain exact).
fn synthesize_adversarial_input(rng: &mut SplitMix64) -> String {
    const FRAGMENTS: &[&str] = &[
        "type",
        "range",
        "linear",
        "record",
        "verified",
        "function",
        "fn",
        "requires",
        "ensures",
        "old",
        "let",
        "mutable",
        "mut",
        "return",
        "while",
        "break",
        "continue",
        "if",
        "else",
        "match",
        "Result",
        "result",
        "RESULT",
        "Ok",
        "ok",
        "Error",
        "Err",
        "err",
        "on",
        "error",
        "or",
        "effects",
        "io",
        "bool",
        "true",
        "false",
        "of",
        "{",
        "}",
        "(",
        ")",
        "<",
        ">",
        "<=",
        ">=",
        "==",
        "!=",
        "&&",
        "||",
        "+",
        "-",
        "+=",
        "-=",
        "*",
        "/",
        "%",
        "^",
        "|",
        "~",
        "?",
        "@",
        "#",
        "$",
        "\\",
        "&",
        ":",
        ";",
        ",",
        ".",
        "..",
        "->",
        "=>",
        "=",
        "!",
        "0",
        "1",
        "18446744073709551616",
        "//",
        "/*",
        "*/",
        "\"unterminated",
        "'a'",
        "\0",
        "\r\n",
        "\t",
        "\x0b",
        "\x0c",
        "\x1b",
        "\x7f",
        "\u{202e}",
        "\u{200d}",
        "\u{05d0}",
        "\u{03b1}",
        "\u{1f980}",
    ];

    let count = 1 + rng.next_usize(96);
    let mut out = String::with_capacity(count * 6);
    for _ in 0..count {
        let frag = FRAGMENTS[rng.next_usize(FRAGMENTS.len())];
        out.push_str(frag);
        match rng.next_usize(5) {
            0 => out.push(' '),
            1 => out.push('\n'),
            _ => {}
        }
    }
    debug_assert!(!out.as_bytes().contains(&BACKTICK_BYTE));
    out
}

// Verify SplitMix64 reference outputs, per-case stream independence, and
// fail-closed parsing of BOWFIN_FUZZ_SEED, BOWFIN_FUZZ_CASES, and
// BOWFIN_FUZZ_ONLY_CASE environment values.
#[test]
fn tier1_prng_seed_and_env_configuration_are_deterministic() {
    let mut rng_a = SplitMix64::new(DEFAULT_FUZZ_SEED);
    let mut rng_b = SplitMix64::new(DEFAULT_FUZZ_SEED);
    let seq_a: [u64; 4] = [
        rng_a.next_u64(),
        rng_a.next_u64(),
        rng_a.next_u64(),
        rng_a.next_u64(),
    ];
    let seq_b: [u64; 4] = [
        rng_b.next_u64(),
        rng_b.next_u64(),
        rng_b.next_u64(),
        rng_b.next_u64(),
    ];
    assert_eq!(seq_a, seq_b);
    assert_ne!(seq_a[0], seq_a[1]);

    // Case k must receive the exact same PRNG state regardless of whether prior
    // cases were generated beforehand.
    let mut direct_case_17 = SplitMix64::for_case(DEFAULT_FUZZ_SEED, STREAM_GRAMMAR_TAG, 17);
    let mut replay_case_17 = SplitMix64::for_case(DEFAULT_FUZZ_SEED, STREAM_GRAMMAR_TAG, 17);
    let mut different_stream = SplitMix64::for_case(DEFAULT_FUZZ_SEED, STREAM_CORPUS_TAG, 17);
    assert_eq!(direct_case_17.next_u64(), replay_case_17.next_u64());
    assert_ne!(
        SplitMix64::for_case(DEFAULT_FUZZ_SEED, STREAM_GRAMMAR_TAG, 17).next_u64(),
        different_stream.next_u64()
    );

    // Default environment configuration resolves to seed 2112 and 50 cases.
    let defaults = FuzzConfig::parse_values(None, None, None).expect("default fuzz config");
    assert_eq!(defaults.seed, 2112);
    assert_eq!(defaults.cases, 50);
    assert_eq!(defaults.only_case, None);
    assert_eq!(defaults.case_indices(2).len(), 100);

    // Hex seed and single-case override parse cleanly.
    let custom =
        FuzzConfig::parse_values(Some("0x840"), Some("12"), Some("7")).expect("hex config");
    assert_eq!(custom.seed, 2112);
    assert_eq!(custom.cases, 12);
    assert_eq!(custom.only_case, Some(7));
    assert_eq!(custom.case_indices(3), vec![7]);

    // Malformed or zero overrides fail closed with zero backticks.
    for bad in [
        FuzzConfig::parse_values(Some("not-a-seed"), None, None),
        FuzzConfig::parse_values(Some(""), None, None),
        FuzzConfig::parse_values(None, Some("0"), None),
        FuzzConfig::parse_values(None, Some("-5"), None),
        FuzzConfig::parse_values(None, Some("abc"), None),
        FuzzConfig::parse_values(None, None, Some("")),
        FuzzConfig::parse_values(None, None, Some("xyz")),
    ] {
        let err = bad.expect_err("invalid fuzz env input must fail closed");
        assert!(!err.as_bytes().contains(&BACKTICK_BYTE));
    }

    // Single-case BOWFIN_FUZZ_ONLY_CASE replay must synthesize the exact same
    // grammar-mutation candidate bytes as the full sweep at every case index
    // across all 16 semantic fault modes and across alternate seeds.
    for seed_str in ["2112", "42"] {
        let sweep_cfg =
            FuzzConfig::parse_values(Some(seed_str), Some("50"), None).expect("sweep config");
        let sweep_candidates = build_grammar_mutation_candidates(sweep_cfg);
        assert_eq!(sweep_candidates.len(), 100);
        for probe_idx in (0usize..32).chain([37, 50, 73, 95, 99]) {
            let idx_text = probe_idx.to_string();
            let replay_cfg = FuzzConfig::parse_values(Some(seed_str), Some("50"), Some(&idx_text))
                .expect("single-case replay config");
            let replay_candidates = build_grammar_mutation_candidates(replay_cfg);
            assert_eq!(
                replay_candidates.len(),
                1,
                "only_case replay must select exactly one candidate"
            );
            assert_eq!(
                replay_candidates[0],
                sweep_candidates[probe_idx],
                "BOWFIN_FUZZ_ONLY_CASE={probe_idx} candidate diverged from full sweep under seed {seed_str}"
            );
        }
    }
}

// Materialize the ordered (case_index, candidate_source) sequence for the Tier 1
// grammar-and-semantic-mutation stream. Computing mutation_kind = case_index % 16
// unconditionally from case_index guarantees that BOWFIN_FUZZ_ONLY_CASE single-case
// replay evaluates the exact same candidate as the full multi-case sweep.
fn build_grammar_mutation_candidates(config: FuzzConfig) -> Vec<(usize, String)> {
    config
        .case_indices(2)
        .into_iter()
        .map(|case_index| {
            let mut rng = SplitMix64::for_case(config.seed, STREAM_GRAMMAR_TAG, case_index);
            let valid = synthesize_valid_grammar_program(&mut rng);
            let mutation_kind = case_index % 16;
            let candidate = apply_semantic_fault_mutation(&valid, mutation_kind);
            (case_index, candidate)
        })
        .collect()
}

// Fuzz compile_source, verify_report, mir::lower, and prepare_execution across
// grammar-synthesized valid and semantically mutated Bowfin programs.
#[test]
fn tier1_frontend_grammar_and_semantic_mutation_fuzz_invariants() {
    let config = FuzzConfig::from_env();
    let mut accepted_count = 0usize;
    let mut rejected_count = 0usize;

    for (case_index, candidate) in build_grammar_mutation_candidates(config) {
        if verify_frontend_invariants(&candidate, config.seed, "grammar-mutation", case_index) {
            accepted_count += 1;
        } else {
            rejected_count += 1;
        }
    }

    if config.only_case.is_none() && config.cases >= 16 {
        assert!(
            accepted_count > 0 && rejected_count > 0,
            "grammar stream must exercise both accepted and rejected programs (accepted={accepted_count}, rejected={rejected_count})"
        );
    }
}

// Fuzz compile_source and prepare_execution across all repository examples/*.bow
// plus deterministic UTF-8 truncations, interior deletions, token permutations,
// and cross-example token splices.
#[test]
fn tier1_frontend_examples_corpus_splicing_and_truncation_fuzz_invariants() {
    let config = FuzzConfig::from_env();
    let corpus = load_sorted_examples_corpus();

    if config.only_case.is_none() {
        for (idx, (_name, content)) in corpus.iter().enumerate() {
            let _ = verify_frontend_invariants(content, config.seed, "examples-baseline", idx);
        }
    }

    for case_index in config.case_indices(3) {
        let mut rng = SplitMix64::for_case(config.seed, STREAM_CORPUS_TAG, case_index);
        let mutated = mutate_corpus_entry(&corpus, &mut rng);
        let _ = verify_frontend_invariants(&mutated, config.seed, "examples-mutated", case_index);
    }
}

// Fuzz compile_source and prepare_execution across exact combined nesting-depth
// boundaries, numeric/identifier extremes, raw 0x60 character rejection, and
// PRNG adversarial operator/delimiter/Unicode/control-byte inputs.
#[test]
fn tier1_frontend_boundary_and_adversarial_input_fuzz_invariants() {
    let config = FuzzConfig::from_env();

    if config.only_case.is_none() {
        for (idx, probe) in deterministic_boundary_probes().iter().enumerate() {
            let _ = verify_frontend_invariants(probe, config.seed, "boundary-probe", idx);
        }

        // Explicitly verify that every combined (if_depth, add_terms) boundary
        // probe compiles all the way through compile_source when within the
        // 64-level combined nesting cap (including exact-cap 64 cases such as
        // (0, 62), (30, 32), (60, 1), (60, 2), and (61, 0)), and fails closed strictly on
        // the 64-level nesting limit (never an early syntax error) when above 64.
        let mut in_cap_accepted = 0usize;
        let mut over_cap_rejected = 0usize;
        for &if_depth in COMBINED_IF_DEPTH_SAMPLES {
            for &add_terms in COMBINED_ADD_TERM_SAMPLES {
                let probe = build_combined_if_add_probe(if_depth, add_terms);
                if combined_if_add_probe_fits_64_cap(if_depth, add_terms) {
                    let hir = compile_source(&probe).unwrap_or_else(|err| {
                        panic!(
                            "in-cap combined depth probe (if_depth={if_depth}, add_terms={add_terms}) unexpectedly failed compile_source: {err}"
                        )
                    });
                    assert_eq!(hir.functions().len(), 1);
                    in_cap_accepted += 1;
                } else {
                    match compile_source(&probe) {
                        Err(FrontendError::Parse(parse_err)) => {
                            assert!(
                                parse_err.message
                                    == "parser recursion depth exceeds maximum supported nesting limit (64)"
                                    || parse_err.message
                                        == "expression nesting depth exceeds maximum supported limit (64)",
                                "over-cap combined depth probe (if_depth={if_depth}, add_terms={add_terms}) failed for wrong reason: {:?}",
                                parse_err.message
                            );
                            over_cap_rejected += 1;
                        }
                        other => panic!(
                            "over-cap combined depth probe (if_depth={if_depth}, add_terms={add_terms}) expected 64-cap ParseError, got {other:?}"
                        ),
                    }
                }
            }
        }
        assert!(
            in_cap_accepted > 0 && over_cap_rejected > 0,
            "combined depth matrix must exercise both in-cap and over-cap probes"
        );

        // Verify that a raw 0x60 byte injected into source text fails closed in
        // the lexer without panicking and only echoes the single-quoted input
        // character rather than emitting Markdown formatting.
        let mut raw_backtick_src = String::from("function bad() { let x = ");
        raw_backtick_src.push(BACKTICK_BYTE as char);
        raw_backtick_src.push_str("; }\n");
        match compile_source(&raw_backtick_src) {
            Err(FrontendError::Lex(err)) => {
                let quoted_grave = format!("'{}'", BACKTICK_BYTE as char);
                let stripped = err.message.replace(&quoted_grave, "'GRAVE'");
                assert!(
                    !stripped.as_bytes().contains(&BACKTICK_BYTE),
                    "unexpected Markdown backtick in LexError message: {:?}",
                    err.message
                );
            }
            other => panic!("expected FrontendError::Lex on raw 0x60 input, got {other:?}"),
        }
    }

    for case_index in config.case_indices(2) {
        let mut rng = SplitMix64::for_case(config.seed, STREAM_ADVERSARIAL_TAG, case_index);
        let adversarial = synthesize_adversarial_input(&mut rng);
        let _ =
            verify_frontend_invariants(&adversarial, config.seed, "adversarial-storm", case_index);
    }
}
