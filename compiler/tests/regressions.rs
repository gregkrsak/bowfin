use bowfin_compiler::{
    compile_source,
    verify::{verify_report, VerificationReport},
    FrontendError,
};

const PREFIX: &str = "\
type Percent = range 0..100;
record Battery { charge: Percent }
verified fn consume(battery: &mut Battery, amount: Percent)
    requires amount <= battery.charge
    ensures battery.charge == old(battery.charge) - amount
{ battery.charge -= amount; }
";

fn report(source: &str) -> VerificationReport {
    match compile_source(source) {
        Ok(program) => verify_report(&program),
        Err(FrontendError::Resolve(diagnostics)) | Err(FrontendError::Type(diagnostics)) => {
            VerificationReport {
                diagnostics,
                ..VerificationReport::default()
            }
        }
        Err(error) => panic!("fixture should parse: {error}"),
    }
}

fn fails(source: &str, message: &str) {
    let result = report(source);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|error| error.message.contains(message)),
        "expected {message:?}, got {:?}",
        result.diagnostics
    );
}

#[test]
fn canonical_examples_and_keyword_aliases() {
    let result = report(include_str!("../../examples/battery_ok.bow"));
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.functions_proven, 1);
    assert_eq!(result.calls_checked, 1);
    assert_eq!(result.final_values["battery"], 30);
    fails(
        include_str!("../../examples/battery_fail.bow"),
        "precondition cannot be established",
    );
    let compact = report(&format!(
        "{PREFIX}let mut battery = Battery {{ charge: 80 }}; consume(&mut battery, 50);"
    ));
    assert_eq!(compact.final_values, result.final_values);
}

#[test]
fn calls_use_updated_state_and_stop_after_failure() {
    let result = report(&format!(
        "{PREFIX}let mut battery = Battery {{ charge: 80 }};
        consume(&mut battery, 50); consume(&mut battery, 50); consume(&mut battery, 0);"
    ));
    assert_eq!(result.calls_checked, 1);
    assert_eq!(result.final_values["battery"], 30);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].conclusion, "50 <= 30 is false");
    assert!(result.diagnostics[0]
        .known
        .contains(&"battery.charge == 30".into()));
}

#[test]
fn independent_records_and_interleaved_construction() {
    let result = report(&format!(
        "{PREFIX}let mut first = Battery {{ charge: 80 }};
        consume(&mut first, 50); let mutable second = Battery {{ charge: 90 }};
        consume(&mutable second, 90); consume(&mut first, 30);"
    ));
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.calls_checked, 3);
    assert_eq!(result.final_values["first"], 0);
    assert_eq!(result.final_values["second"], 0);
}

#[test]
fn body_is_proven_without_call_sites() {
    assert_eq!(report(PREFIX).functions_proven, 1);
    fails(
        &PREFIX.replace("battery.charge -= amount;", ""),
        "postcondition cannot be established",
    );
    fails(
        &PREFIX.replace("battery.charge -= amount;", "battery.charge -= 1;"),
        "field range preservation",
    );
    fails(
        &PREFIX.replace(
            "battery.charge -= amount;",
            "battery.charge -= amount; battery.charge -= amount;",
        ),
        "field range preservation",
    );
}

#[test]
fn unknown_declarations_and_references_never_succeed() {
    for (source, message) in [
        (
            PREFIX.replace("charge: Percent", "charge: Missing"),
            "unknown range type",
        ),
        (
            PREFIX.replace("&mut Battery", "&mut Missing"),
            "unknown record type",
        ),
        (
            PREFIX.replace("amount: Percent", "amount: Missing"),
            "unknown range type",
        ),
        (
            PREFIX.replace(
                "requires amount <= battery.charge",
                "requires amount <= battery.missing",
            ),
            "invalid field reference",
        ),
        (
            PREFIX.replace("old(battery.charge)", "old(other.charge)"),
            "invalid field reference",
        ),
        (
            PREFIX.replace("old(battery.charge)", "old(battery.missing)"),
            "invalid field reference",
        ),
        (
            PREFIX.replace("ensures battery.charge", "ensures other.charge"),
            "invalid field reference",
        ),
        (
            PREFIX.replace("- amount\n", "- missing\n"),
            "unknown parameter",
        ),
        (
            PREFIX.replace("battery.charge -= amount", "battery.missing -= amount"),
            "invalid field reference",
        ),
        (
            PREFIX.replace("battery.charge -= amount", "other.charge -= amount"),
            "invalid field reference",
        ),
        (
            PREFIX.replace("battery.charge -= amount", "battery.charge -= missing"),
            "unknown parameter",
        ),
    ] {
        fails(&source, message);
    }
    for (suffix, message) in [
        ("let mut b = Missing { charge: 80 };", "unknown record type"),
        (
            "let mut b = Battery { missing: 80 };",
            "unknown initializer field",
        ),
        ("consume(&mut missing, 50);", "unknown binding"),
        (
            "let mut b = Battery { charge: 80 }; missing(&mut b, 50);",
            "unknown function",
        ),
        (
            "consume(&mut b, 50); let mut b = Battery { charge: 80 };",
            "unknown binding",
        ),
    ] {
        fails(&format!("{PREFIX}{suffix}"), message);
    }
}

#[test]
fn rejects_immutable_and_distinct_record_arguments() {
    fails(
        &format!("{PREFIX}let b = Battery {{ charge: 80 }}; consume(&mut b, 50);"),
        "immutable binding",
    );
    fails(
        &format!(
            "{PREFIX}record Other {{ charge: Percent }}
        let mut b = Other {{ charge: 80 }}; consume(&mut b, 50);"
        ),
        "record argument type mismatch",
    );
}

#[test]
fn rejects_duplicate_names_and_invalid_ranges() {
    for suffix in [
        "type Percent = range 0..100;",
        "record Battery { charge: Percent }",
        "record Percent { charge: Percent }",
    ] {
        fails(&format!("{PREFIX}{suffix}"), "duplicate declaration");
    }
    fails(&format!("{PREFIX}{PREFIX}"), "duplicate declaration");
    fails(
        &format!("{PREFIX}let b = Battery {{ charge: 80 }}; let b = Battery {{ charge: 90 }};"),
        "duplicate declaration",
    );
    fails(
        &PREFIX.replace("amount", "battery"),
        "duplicate declaration",
    );
    fails(
        &PREFIX.replace("0..100", "100..0"),
        "invalid range declaration",
    );
}

#[test]
fn validates_initial_values_and_argument_boundaries() {
    fails(
        &format!("{PREFIX}let mut b = Battery {{ charge: 101 }};"),
        "range constraint",
    );
    for amount in [-1, 101] {
        fails(
            &format!("{PREFIX}let mut b = Battery {{ charge: 80 }}; consume(&mut b, {amount});"),
            "argument violates range",
        );
    }
    for (initial, amount) in [(0, 0), (100, 100), (100, 0)] {
        let result = report(&format!(
            "{PREFIX}let mut b = Battery {{ charge: {initial} }}; consume(&mut b, {amount});"
        ));
        assert!(result.diagnostics.is_empty());
        assert_eq!(result.final_values["b"], initial - amount);
    }
}

#[test]
fn unsupported_and_malformed_syntax_is_not_skipped() {
    for source in [
        PREFIX.replace(
            "battery.charge -= amount;",
            "if amount { battery.charge -= amount; }",
        ),
        PREFIX.replace("battery.charge -= amount;", "unknown(&mut battery, 1);"),
        PREFIX.replace("battery.charge -= amount;", "battery.charge = 0;"),
        PREFIX.replace("battery.charge -= amount;", "{ battery.charge -= amount; }"),
        PREFIX.replace("== old(battery.charge) - amount", "<= old(battery.charge)"),
        PREFIX.replace(
            "== old(battery.charge) - amount",
            "= old(battery.charge) - amount",
        ),
        PREFIX.replace("ensures battery.charge == old(battery.charge) - amount", ""),
        PREFIX.replace("- amount\n", "- amount - 1\n"),
        PREFIX.replace(
            "requires amount <= battery.charge",
            "requires wrong <= battery.charge",
        ),
        PREFIX.replace(
            "requires amount <= battery.charge",
            "requires amount <= other.charge",
        ),
        PREFIX.replace(
            "{ battery.charge -= amount; }",
            "{ battery.charge -= amount;",
        ),
        format!("{PREFIX}unsafe {{}}"),
    ] {
        let rejected = match compile_source(&source) {
            Err(_) => true,
            Ok(program) => !verify_report(&program).diagnostics.is_empty(),
        };
        assert!(rejected, "silently accepted: {source}");
    }
    assert!(compile_source(include_str!("../../examples/effects.bow")).is_err());
}

#[test]
fn signed_i64_limits_parse_and_arithmetic_overflow_is_rejected() {
    let bounds = "type Full = range -9223372036854775808..9223372036854775807;";
    let result = report(bounds);
    assert!(result.diagnostics.is_empty());
    for value in [
        "9223372036854775808",
        "-9223372036854775809",
        "18446744073709551616",
    ] {
        assert!(compile_source(&format!("type Bad = range {value}..0;")).is_err());
    }
    let source = PREFIX
        .replace("type Percent = range 0..100;", bounds)
        .replace("Percent", "Full");
    fails(&source, "subtraction overflow cannot be excluded");
}

#[test]
fn rejects_nonzero_lower_bound_range_damage() {
    fails(
        &PREFIX.replace("0..100", "10..100"),
        "field range preservation",
    );
}

#[test]
fn zero_only_amount_can_have_an_empty_body() {
    let source = PREFIX
        .replace("range 0..100", "range 0..0")
        .replace("battery.charge -= amount;", "");
    assert!(report(&source).diagnostics.is_empty());
}

#[test]
fn subtraction_accepts_the_same_named_range_type() {
    let result = report(PREFIX);
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.functions_proven, 1);
}

#[test]
fn distinct_named_ranges_are_rejected_regardless_of_numeric_bounds() {
    for bounds in ["0..100", "0..50", "101..200"] {
        let source = PREFIX
            .replace(
                "record Battery",
                &format!("type Amount = range {bounds}; record Battery"),
            )
            .replace("amount: Percent", "amount: Amount");
        let result = report(&source);
        assert_eq!(result.diagnostics.len(), 1);
        assert_eq!(result.functions_proven, 0);
        assert_eq!(result.calls_checked, 0);
        let diagnostic = &result.diagnostics[0];
        assert_eq!(
            diagnostic.message,
            "incompatible named range types for <=: Amount and Percent"
        );
        let text = diagnostic.render("nominal.bow", &source);
        assert!(text.contains("range Percent"));
        assert!(text.contains("range Amount"));
        assert!(text.contains(
            "does not permit implicit arithmetic or comparison between distinct named range types"
        ));
        assert!(text.contains("nominal.bow:"));
    }
}

#[test]
fn postcondition_subtraction_cannot_bypass_nominal_compatibility() {
    for body in ["", "battery.charge -= 0;"] {
        let source = PREFIX
            .replace("record Battery", "type Amount = range 0..0; record Battery")
            .replace("amount: Percent", "amount: Amount")
            .replace("battery.charge -= amount;", body);
        fails(&source, "incompatible named range types");
    }
}

const ISSUE_226_LSEC_HEADER: &str = "// Shared domain types and helpers for LSEC Part A (#186b) tests.
type Code = range 0..1000;
type Step = range 0..20 of Code;
type ErrCode = range 1..9;
type LifoGuard = range 1..1;

// Affine state bus mutated in straight-line code and inside on error handlers.
record Bus {
    last_aborted: Step,
    aborted_count: Step,
    committed_count: Step,
    pings: Step
}

// Affine helper record used to test companion-argument moves and borrows.
record Plain {
    tag: Step
}

// Opt-in must-consume linear handle record.
linear record TxSlot {
    id: Step
}

function mk_code(c: Code) -> Code {
    return c;
}

function mk_step(s: Step) -> Step {
    return s;
}

function mk_err(e: ErrCode) -> ErrCode {
    return e;
}

function ping_bus(bus: &mutable Bus) {
    bus.pings += 1;
}

function read_bus_pings(bus: &Bus) -> Step {
    return bus.pings;
}

function claim_slot(bus: &mutable Bus, allow: bool, id: Step, fail_code: ErrCode) -> Result<success: TxSlot, failure: ErrCode> {
    bus.pings += 1;
    if allow {
        return Ok(TxSlot { id: id });
    }
    return Error(fail_code);
}

function step_gate(bus: &mutable Bus, allow: bool, fail_code: ErrCode) -> Result<success: Code, failure: ErrCode> {
    bus.pings += 1;
    if allow {
        return Ok(mk_code(10));
    }
    return Error(fail_code);
}

function commit_slot(bus: &mutable Bus, slot: TxSlot) {
    let TxSlot { id: _id } = slot;
    bus.committed_count += 1;
}

function fallible_commit_slot(bus: &mutable Bus, slot: TxSlot, fail_now: bool) -> Result<success: Code, failure: ErrCode> {
    let TxSlot { id: _id } = slot;
    if fail_now {
        bus.last_aborted = mk_step(19);
        return Error(mk_err(5));
    }
    bus.committed_count += 1;
    return Ok(mk_code(42));
}

function mk_lifo(v: LifoGuard) -> LifoGuard {
    return v;
}

function check_lifo_guard(v: LifoGuard) {
    let _v = v;
}

// Infallible consuming compensation checking exact expected_prev LIFO predecessor.
function abort_checked(bus: &mutable Bus, slot: TxSlot, expected_prev: Step) {
    if bus.last_aborted == expected_prev {
        check_lifo_guard(mk_lifo(1));
    } else {
        check_lifo_guard(mk_lifo(1) + mk_lifo(1));
    }
    let TxSlot { id: slot_id } = slot;
    bus.last_aborted = slot_id;
    bus.aborted_count += 1;
}

function abort_plain(slot: TxSlot) {
    let TxSlot { id } = slot;
    let _used = id;
}

function abort_with_shared_bus(bus_ref: &Bus, slot: TxSlot) {
    let TxSlot { id } = slot;
    let _seen = bus_ref.pings + id;
}

function abort_with_companion(companion: Plain, slot: TxSlot) {
    let Plain { tag } = companion;
    let TxSlot { id } = slot;
    let _sum = tag + id;
}

function take_plain(p: Plain) {
    let _t = p.tag;
}
";

// Issue 226 coverage regression suite for ownership, linear parameter LSEC
// compensation, branch-divergence orderings, block-local companion escape
// detection across all nested expression kinds, and reuse-after-move transfer
// descriptions. Every rendered diagnostic is checked for zero Markdown bytes.
#[test]
fn issue_226_ownership_linear_parameter_lsec_branch_divergence_and_transfer_diagnostics() {
    use bowfin_compiler::execution::{
        execute, prepare_execution, AdmissionLimits, ExecutionLimits,
    };
    use bowfin_compiler::{compile_source, FrontendError};

    // 1. Positive linear-parameter on error arming, error-path LIFO execution,
    // and happy-path static de-arming via explicit record destructuring.
    let param_lsec_src = format!(
        "{ISSUE_226_LSEC_HEADER}
function consume_param_with_on_error(
    incoming: TxSlot,
    allow_first: bool,
    allow_second: bool
) -> Result<success: Code, failure: ErrCode> {{
    let mutable bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    on error abort_checked(&mutable bus, incoming, 0);
    let first_ack = step_gate(&mutable bus, allow_first, 6) or return;
    let TxSlot {{ id }} = incoming;
    bus.committed_count += 1;
    let second_ack = step_gate(&mutable bus, allow_second, 7) or return;
    return Ok(first_ack + second_ack + id + bus.committed_count + bus.aborted_count);
}}

function run_param_lsec_happy() -> Result<success: Code, failure: ErrCode> {{
    let slot = TxSlot {{ id: 5 }};
    return consume_param_with_on_error(slot, true, true);
}}

function run_param_lsec_armed_err() -> Result<success: Code, failure: ErrCode> {{
    let slot = TxSlot {{ id: 8 }};
    return consume_param_with_on_error(slot, false, true);
}}

function run_param_lsec_dearmed_err() -> Result<success: Code, failure: ErrCode> {{
    let slot = TxSlot {{ id: 8 }};
    return consume_param_with_on_error(slot, true, false);
}}
"
    );

    let limits = AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    };
    let exec =
        prepare_execution(&param_lsec_src, limits).expect("prepare linear-parameter LSEC fixture");
    for (entry_name, expected) in [
        ("run_param_lsec_happy", "Ok(Code(26))"),
        ("run_param_lsec_armed_err", "Error(ErrCode(6))"),
        ("run_param_lsec_dearmed_err", "Error(ErrCode(7))"),
    ] {
        let entry = exec.entry(entry_name).expect(entry_name);
        let value = execute(&exec, entry, ExecutionLimits::default()).expect(entry_name);
        let rendered = exec.render_result(&value, 4096).expect("render result");
        assert_eq!(rendered, expected, "{entry_name}");
    }

    // 2. Negative branch-divergence diagnostics covering Ordering::Less (else-only
    // armed), Ordering::Equal (both arms armed with different compensation handlers),
    // and RecordDestructure as the final statement of a divergent linear branch.
    let helper_defs = "
function abort_with_step_val(step_val: Step, s: TxSlot) {
    let TxSlot { id } = s;
    let _v = step_val + id;
}

function abort_with_flag(flag_val: bool, s: TxSlot) {
    let TxSlot { id } = s;
    if flag_val {
        let _v = id;
    }
}
";

    let lsec_negative_cases: &[(&str, &str, &str)] = &[
        (
            "else_only_arms_outer_linear_ordering_less",
            "function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    if flag {
        ping_bus(&mutable bus);
    } else {
        on error abort_checked(&mutable bus, s, 0);
    }
    commit_slot(&mutable bus, s);
    return Ok(mk_code(1));
}",
            "conditional branches disagree on armed on error compensations at branch join",
        ),
        (
            "both_arms_arm_different_handlers_ordering_equal",
            "function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    if flag {
        on error abort_checked(&mutable bus, s, 0);
    } else {
        on error abort_plain(s);
    }
    commit_slot(&mutable bus, s);
    return Ok(mk_code(1));
}",
            "conditional branches disagree on armed on error compensations at branch join",
        ),
        (
            "divergent_linear_branch_ending_with_record_destructure",
            "function bad(flag: bool) {
    let s = TxSlot { id: 3 };
    let p = Plain { tag: 2 };
    if flag {
        let Plain { tag } = p;
        let _u = tag;
    } else {
        let TxSlot { id } = s;
        let _u = id;
    }
}",
            "unconsumed linear binding s of type TxSlot on conditional branch; sibling branch consumes it",
        ),
        (
            "escape_via_copy_field_read",
            "function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    if flag {
        abort_plain(s);
        return Error(mk_err(1));
    } else {
        let local_plain = Plain { tag: 4 };
        on error abort_with_step_val(local_plain.tag, s);
    }
    commit_slot(&mutable bus, s);
    return Ok(mk_code(1));
}",
            "captures block-local value local_plain that goes out of scope at block exit",
        ),
        (
            "escape_via_scalar_deref",
            "function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    if flag {
        abort_plain(s);
        return Error(mk_err(1));
    } else {
        let local_step = mk_step(4);
        let local_ref = &local_step;
        on error abort_with_step_val(*local_ref, s);
    }
    commit_slot(&mutable bus, s);
    return Ok(mk_code(1));
}",
            "captures block-local value local_ref that goes out of scope at block exit",
        ),
        (
            "escape_via_copy_reference_field_read",
            "function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    if flag {
        abort_plain(s);
        return Error(mk_err(1));
    } else {
        let local_plain = Plain { tag: 4 };
        let local_pref = &local_plain;
        on error abort_with_step_val(local_pref.tag, s);
    }
    commit_slot(&mutable bus, s);
    return Ok(mk_code(1));
}",
            "captures block-local value local_pref that goes out of scope at block exit",
        ),
        (
            "escape_via_record_construct",
            "function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    if flag {
        abort_plain(s);
        return Error(mk_err(1));
    } else {
        let local_step = mk_step(4);
        on error abort_with_companion(Plain { tag: local_step }, s);
    }
    commit_slot(&mutable bus, s);
    return Ok(mk_code(1));
}",
            "captures block-local value local_step that goes out of scope at block exit",
        ),
        (
            "escape_via_nested_call",
            "function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    if flag {
        abort_plain(s);
        return Error(mk_err(1));
    } else {
        let local_step = mk_step(4);
        on error abort_with_step_val(mk_step(local_step), s);
    }
    commit_slot(&mutable bus, s);
    return Ok(mk_code(1));
}",
            "captures block-local value local_step that goes out of scope at block exit",
        ),
        (
            "escape_via_unary_not",
            "function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    if flag {
        abort_plain(s);
        return Error(mk_err(1));
    } else {
        let local_flag = true;
        on error abort_with_flag(!local_flag, s);
    }
    commit_slot(&mutable bus, s);
    return Ok(mk_code(1));
}",
            "captures block-local value local_flag that goes out of scope at block exit",
        ),
        (
            "escape_via_binary_addition",
            "function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    if flag {
        abort_plain(s);
        return Error(mk_err(1));
    } else {
        let local_step = mk_step(4);
        on error abort_with_step_val(mk_step(1) + local_step, s);
    }
    commit_slot(&mutable bus, s);
    return Ok(mk_code(1));
}",
            "captures block-local value local_step that goes out of scope at block exit",
        ),
    ];

    for &(label, snippet, expected_msg) in lsec_negative_cases {
        let src = format!("{ISSUE_226_LSEC_HEADER}\n{helper_defs}\n{snippet}\n");
        let err = compile_source(&src).expect_err(label);
        let rendered = err.to_string();
        assert!(
            !rendered.contains('\x60') && !rendered.contains('*'),
            "{label}: unexpected Markdown formatting in diagnostic: {rendered}"
        );
        let FrontendError::Ownership(diags) = err else {
            panic!("{label}: expected Ownership error, got {rendered}");
        };
        assert!(
            diags[0].message.contains(expected_msg)
                || diags[0].known.iter().any(|k| k.contains(expected_msg)),
            "{label}: expected '{expected_msg}' in {:?}",
            diags[0]
        );
    }

    // 3. Move-transfer diagnostics covering Transfer::Propagate, Transfer::ResultPayload,
    // and short-circuit evaluation after a prior conditional branch move.
    let transfer_cases: &[(&str, &str, &str)] = &[
        (
            "reuse_after_or_return_propagate",
            "type Code = range 0..10;
record Boxed { v: Code }
function mk_res() -> Result<success: Boxed, failure: Code> {
    return Ok(Boxed { v: 1 });
}
function bad() -> Result<success: Boxed, failure: Code> {
    let outcome = mk_res();
    let unpacked = outcome or return;
    let _again = outcome or return;
    return Ok(unpacked);
}",
            "by or return into success local",
        ),
        (
            "reuse_after_result_payload_wrap",
            "type Code = range 0..10;
record Boxed { v: Code }
function id_res(r: Result<success: Boxed, failure: Code>) -> Result<success: Boxed, failure: Code> {
    return r;
}
function wrap_ok(b: Boxed) -> Result<success: Boxed, failure: Code> {
    let res = id_res(Ok(b));
    let _dup = b;
    return res;
}",
            "into a Result payload",
        ),
        (
            "short_circuit_move_after_conditional_branch_move",
            "type Code = range 0..10;
record Boxed { v: Code }
function eat(b: Boxed) -> bool {
    return b.v == 1;
}
function bad(flag: bool) -> bool {
    let item = Boxed { v: 1 };
    if flag {
        let _gone = eat(item);
    }
    return flag && eat(item);
}",
            "may have been moved",
        ),
    ];

    for &(label, src, expected_note) in transfer_cases {
        let err = compile_source(src).expect_err(label);
        let FrontendError::Ownership(diags) = err else {
            panic!("{label}: expected Ownership error");
        };
        assert!(
            diags[0].message.contains(expected_note)
                || diags[0].known.iter().any(|k| k.contains(expected_note)),
            "{label}: expected '{expected_note}' in {:?}",
            diags[0]
        );
    }
}

// Issue 226 verifier coverage suite exercising verify::verify, all multi-field
// RequiresClause and EnsuresClause variants (literal bounds, coupled sum bounds,
// floor depletion with amount on the left, both state_first orientations of
// coupled sum replenishment, literal deltas, group addition, level-2 polytope
// affine crossovers), counterexample diagnostics, and harness call diagnostics.
#[test]
fn issue_226_verifier_clause_forms_counterexamples_and_harness_diagnostics() {
    use bowfin_compiler::{
        compile_source,
        verify::{verify, verify_report},
    };

    // 1. Sound multi-field verified contracts and top-level harness sequence
    // exercising literal preconditions, coupled group bounds, literal delta
    // postconditions, group addition postconditions, and level-2 crossovers.
    let sound_src = "
type Unit = range 0..20;
type Step = range 0..6 of Unit;
record Tank {
    a: Unit,
    b: Unit
}

// Exercises FieldAtMostLiteral, AmountAtLeastLiteral, AmountAtMostLiteral,
// GroupAtLeastLiteral, GroupAtMostLiteral, GroupAmountAtMost, and level-2
// group affine crossover vertices alongside GroupAddAmount and FieldAtMostLiteral
// and GroupAtMostLiteral postconditions.
verified function topped_transfer(t: &mut Tank, amount: Step)
    requires t.a <= 10
        && 1 <= amount
        && amount <= 4
        && 4 <= t.a + t.b
        && t.a + t.b <= 12
        && amount <= t.a + t.b
        && t.a + t.b + amount <= 16
        && amount + t.a + t.b <= 16
    ensures t.a == old(t.a) + amount
        && t.a <= 14
        && t.a + t.b == old(t.a) + old(t.b) + amount
        && t.a + t.b <= 16
{
    t.a += amount;
}

// Exercises GroupFloorDepletion with amount_on_left == true.
verified function floor_left_pull(t: &mut Tank, amount: Step)
    requires amount <= t.a && amount <= t.a + t.b - 2
    ensures t.a == old(t.a) - amount
{
    t.a -= amount;
}

// Exercises FieldSubLiteral, FieldAddLiteral, GroupSubLiteral, and GroupAddLiteral
// plus top-level harness state updates for literal-delta functional postconditions.
verified function fixed_step_down(t: &mut Tank, amount: Step)
    requires 2 <= t.a && 1 <= t.b && amount <= 6
    ensures t.a == old(t.a) - 2
        && t.b == old(t.b) - 1
        && t.a + t.b == old(t.a) + old(t.b) - 3
{
    t.a -= 2;
    t.b -= 1;
}

verified function fixed_step_up(t: &mut Tank, amount: Step)
    requires t.a <= 15 && t.b <= 15 && amount <= 6
    ensures t.a == old(t.a) + 2
        && t.b == old(t.b) + 3
        && t.a + t.b == old(t.a) + old(t.b) + 5
{
    t.a += 2;
    t.b += 3;
}

let mut tank = Tank { a: 6, b: 4 };
topped_transfer(&mut tank, 2);
floor_left_pull(&mut tank, 3);
fixed_step_down(&mut tank, 1);
fixed_step_up(&mut tank, 1);
";
    let sound_prog = compile_source(sound_src).expect("compile sound verifier suite");
    assert!(
        verify(&sound_prog).is_empty(),
        "verify() convenience entrypoint"
    );
    let sound_rep = verify_report(&sound_prog);
    assert!(
        sound_rep.diagnostics.is_empty(),
        "{:?}",
        sound_rep.diagnostics
    );
    assert_eq!(sound_rep.functions_proven, 4);
    assert_eq!(sound_rep.calls_checked, 4);
    assert_eq!(sound_rep.final_values.get("tank.a"), Some(&5));
    assert_eq!(sound_rep.final_values.get("tank.b"), Some(&6));

    // 2. Unprovable multi-field postconditions exercising counterexample formatting
    // across allRequiresClause known-premise arms and EnsuresClause failure branches.
    let counterexample_cases: &[(&str, &str, &str, &str)] = &[
        (
            "field_at_least_literal_post_fail",
            "t.a <= 10 && 1 <= amount && amount <= 5 && 3 <= t.a + t.b && t.a + t.b <= 15 && amount <= t.a",
            "5 <= t.a",
            "t.a -= amount;",
        ),
        (
            "field_at_most_literal_post_fail",
            "amount <= t.a + t.b && t.a + t.b + amount <= 18 && amount + t.a + t.b <= 18 && t.a <= 12",
            "t.a <= 8",
            "t.a += amount;",
        ),
        (
            "group_at_most_literal_post_fail",
            "amount <= t.a && amount <= t.a + t.b - 1 && t.a + t.b + amount <= 18",
            "t.a + t.b <= 10",
            "t.b += amount;",
        ),
        (
            "group_add_literal_mismatch_post_fail",
            "t.a <= 15 && t.b <= 15",
            "t.a + t.b == old(t.a) + old(t.b) + 4",
            "t.a += 2;",
        ),
    ];

    for &(label, req, ens, stmt) in counterexample_cases {
        let bad_src = format!(
            "
type Unit = range 0..20;
type Step = range 0..5 of Unit;
record Tank {{ a: Unit, b: Unit }}
verified function bad_post(t: &mut Tank, amount: Step)
    requires {req}
    ensures {ens}
{{
    {stmt}
}}
"
        );
        let prog = compile_source(&bad_src).expect(label);
        let diags = verify(&prog);
        assert_eq!(diags.len(), 1, "{label}");
        assert_eq!(
            diags[0].message, "postcondition cannot be established",
            "{label}"
        );
    }

    // 3. Failing top-level harness calls exercising every RequiresClause failure
    // diagnostic formatter arm (FieldSumAtMost state_first==false, FieldAtLeastLiteral,
    // FieldAtMostLiteral, AmountAtLeastLiteral, AmountAtMostLiteral, GroupAtLeastLiteral,
    // GroupAtMostLiteral, GroupAmountAtMost, GroupFloorDepletion amount_on_left==true,
    // and GroupSumAtMost state_first==true and state_first==false).
    type HarnessFailureRow<'a> = (&'a str, &'a str, &'a str, (i64, i64), i64, &'a str);
    let harness_failures: &[HarnessFailureRow<'_>] = &[
        (
            "field_sum_amount_first",
            "record One { a: Unit }",
            "requires amount + s.a <= 10 ensures s.a == old(s.a) + amount { s.a += amount; }",
            (8, 0),
            5,
            "5 + 8 <= 10 is false",
        ),
        (
            "field_at_least_literal",
            "record Tank { a: Unit, b: Unit }",
            "requires 5 <= s.a ensures s.a == old(s.a) - 1 { s.a -= 1; }",
            (3, 4),
            1,
            "5 <= 3 is false",
        ),
        (
            "field_at_most_literal",
            "record Tank { a: Unit, b: Unit }",
            "requires s.a <= 10 ensures s.a == old(s.a) + 1 { s.a += 1; }",
            (12, 4),
            1,
            "12 <= 10 is false",
        ),
        (
            "amount_at_least_literal",
            "record Tank { a: Unit, b: Unit }",
            "requires 3 <= amount && s.a <= 10 ensures s.a == old(s.a) + 1 { s.a += 1; }",
            (4, 4),
            1,
            "3 <= 1 is false",
        ),
        (
            "amount_at_most_literal",
            "record Tank { a: Unit, b: Unit }",
            "requires amount <= 2 && s.a <= 10 ensures s.a == old(s.a) + 1 { s.a += 1; }",
            (4, 4),
            5,
            "5 <= 2 is false",
        ),
        (
            "group_at_least_literal",
            "record Tank { a: Unit, b: Unit }",
            "requires 10 <= s.a + s.b && 1 <= s.a ensures s.a == old(s.a) - 1 { s.a -= 1; }",
            (3, 4),
            1,
            "10 <= 3 + 4 is false",
        ),
        (
            "group_at_most_literal",
            "record Tank { a: Unit, b: Unit }",
            "requires s.a + s.b <= 10 && s.a <= 15 ensures s.a == old(s.a) + 1 { s.a += 1; }",
            (7, 6),
            1,
            "7 + 6 <= 10 is false",
        ),
        (
            "group_amount_at_most",
            "record Tank { a: Unit, b: Unit }",
            "requires amount <= s.a + s.b && amount <= s.a ensures s.a == old(s.a) - amount { s.a -= amount; }",
            (2, 1),
            5,
            "5 <= 2 + 1 is false",
        ),
        (
            "group_floor_depletion_amount_left",
            "record Tank { a: Unit, b: Unit }",
            "requires amount <= s.a && amount <= s.a + s.b - 4 ensures s.a == old(s.a) - amount { s.a -= amount; }",
            (4, 2),
            3,
            "3 <= 4 + 2 - 4 is false",
        ),
        (
            "group_sum_at_most_state_first",
            "record Tank { a: Unit, b: Unit }",
            "requires s.a + s.b + amount <= 12 && s.a + amount <= 20 ensures s.a == old(s.a) + amount { s.a += amount; }",
            (6, 5),
            4,
            "6 + 5 + 4 <= 12 is false",
        ),
        (
            "group_sum_at_most_amount_first",
            "record Tank { a: Unit, b: Unit }",
            "requires amount + s.a + s.b <= 12 && s.a + amount <= 20 ensures s.a == old(s.a) + amount { s.a += amount; }",
            (6, 5),
            4,
            "4 + 6 + 5 <= 12 is false",
        ),
    ];

    for &(label, rec_decl, fn_tail, (init_a, init_b), call_amt, expected_conc) in harness_failures {
        let is_single = rec_decl.contains("One");
        let rec_name = if is_single { "One" } else { "Tank" };
        let binding_init = if is_single {
            format!("One {{ a: {init_a} }}")
        } else {
            format!("Tank {{ a: {init_a}, b: {init_b} }}")
        };
        let src = format!(
            "
type Unit = range 0..20;
{rec_decl}
verified function step_fn(s: &mut {rec_name}, amount: Unit)
    {fn_tail}
let mut inst = {binding_init};
step_fn(&mut inst, {call_amt});
"
        );
        let prog = compile_source(&src).expect(label);
        let rep = verify_report(&prog);
        assert_eq!(rep.functions_proven, 1, "{label}: {:?}", rep.diagnostics);
        assert_eq!(rep.calls_checked, 0, "{label}");
        assert_eq!(
            rep.diagnostics[0].message, "precondition cannot be established",
            "{label}"
        );
        assert_eq!(rep.diagnostics[0].conclusion, expected_conc, "{label}");
    }
}

// Verify Issue #233 and Issue #234: unbounded public frontend entry points
// (parse_source and compile_source, when bounded::Context is None) enforce a
// conservative fail-closed recursion and expression-nesting cap (64) across
// 4,000-deep parentheses, 4,000-deep unary chains, 3,000-deep statement blocks,
// 3,000-deep conditional initializers, 4,000-term left-associative binary
// spines, and 4,000-deep call/constructor chains without overflowing a 2 MiB
// worker stack, while keeping prepare_execution's stricter bounded limits
// (24 default, 32 max) unchanged and emitting zero Markdown backticks.
#[test]
fn issue_233_unbounded_parser_recursion_and_expression_depth_cap_fails_closed() {
    use bowfin_compiler::diagnostics::Diagnostic;
    use bowfin_compiler::execution::{prepare_execution, AdmissionLimits, ErrorKind};
    use bowfin_compiler::{compile_source, parse_source, FrontendError};

    let worker = std::thread::Builder::new()
        .name("issue-233-2mib-stack-guard".into())
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            // 1. 4,000-deep nested parentheses in ordinary and verified functions.
            let deep_parens_expr = format!("{}true{}", "(".repeat(4_000), ")".repeat(4_000));
            let ord_parens = format!("function deep() -> bool {{ return {deep_parens_expr}; }}");
            let ver_parens = format!(
                "type P = range 0..100;
record R {{ v: P }}
verified function f(s: &mutable R, a: P) requires {}a <= s.v{} ensures s.v == old(s.v) - a {{ s.v -= a; }}",
                "(".repeat(4_000),
                ")".repeat(4_000)
            );

            // 2. 4,000-deep unary negation chain.
            let deep_unary = format!(
                "function deep_not() -> bool {{ return {}true; }}",
                "!".repeat(4_000)
            );

            // 3. 3,000-deep nested blocks across if, else, and while statements.
            let deep_if_blocks = format!(
                "function deep_if() {{ {}let x = true;{} }}",
                "if true { ".repeat(3_000),
                " }".repeat(3_000)
            );
            let deep_while_blocks = format!(
                "function deep_while() {{ {}break;{} }}",
                "while true { ".repeat(3_000),
                " }".repeat(3_000)
            );

            // 4. 3,000-deep nested conditional let initializers.
            let mut deep_init_src = String::from("function deep_init() -> bool { let x = ");
            for _ in 0..3_000 {
                deep_init_src.push_str("if true { ");
            }
            deep_init_src.push_str("true");
            for _ in 0..3_000 {
                deep_init_src.push_str(" } else { false }");
            }
            deep_init_src.push_str("; return x; }");

            // 5. 4,000-term iterative left-associative binary addition spine.
            let mut binary_spine = String::from(
                "type P = range 0..100;
function deep_add() -> P { return 0",
            );
            for _ in 0..4_000 {
                binary_spine.push_str(" + 0");
            }
            binary_spine.push_str("; }");

            // 6. 4,000-deep nested function call chain and Result constructor chain.
            let deep_calls = format!(
                "function id(v: bool) -> bool {{ return v; }}
function deep_call() -> bool {{ return {}true{}; }}",
                "id(".repeat(4_000),
                ")".repeat(4_000)
            );
            let deep_ok = format!(
                "type E = range 1..5;
function deep_res() -> bool {{ let r = {}true{}; return true; }}",
                "Ok(".repeat(4_000),
                ")".repeat(4_000)
            );

            for (label, source, expected_substring) in [
                ("ordinary_4000_parens", &ord_parens, "parser recursion depth exceeds maximum supported nesting limit (64)"),
                ("verified_4000_parens", &ver_parens, "parser recursion depth exceeds maximum supported nesting limit (64)"),
                ("ordinary_4000_unary_not", &deep_unary, "parser recursion depth exceeds maximum supported nesting limit (64)"),
                ("ordinary_3000_if_blocks", &deep_if_blocks, "parser recursion depth exceeds maximum supported nesting limit (64)"),
                ("ordinary_3000_while_blocks", &deep_while_blocks, "parser recursion depth exceeds maximum supported nesting limit (64)"),
                ("ordinary_3000_if_initializers", &deep_init_src, "parser recursion depth exceeds maximum supported nesting limit (64)"),
                ("ordinary_4000_binary_add_spine", &binary_spine, "expression nesting depth exceeds maximum supported limit (64)"),
                ("ordinary_4000_nested_calls", &deep_calls, "parser recursion depth exceeds maximum supported nesting limit (64)"),
                ("ordinary_4000_nested_ok", &deep_ok, "parser recursion depth exceeds maximum supported nesting limit (64)"),
            ] {
                for (entry_label, err) in [
                    ("parse_source", parse_source(source).expect_err(label)),
                    ("compile_source", compile_source(source).expect_err(label)),
                ] {
                    let FrontendError::Parse(parse_err) = err else {
                        panic!("{label} ({entry_label}): expected FrontendError::Parse, got {err}");
                    };
                    assert!(
                        parse_err.message.contains(expected_substring),
                        "{label} ({entry_label}): unexpected message: {}",
                        parse_err.message
                    );
                    assert!(
                        !parse_err.message.contains('\x60'),
                        "{label} ({entry_label}): message contains backtick: {}",
                        parse_err.message
                    );
                    assert!(parse_err.span.start <= parse_err.span.end);
                    assert!(parse_err.span.end <= source.len());

                    let rendered = Diagnostic::semantic(
                        parse_err.span,
                        parse_err.message,
                        "use only the supported Bowfin subset and exact prototype syntax",
                    )
                    .render("deep_case.bow", "function deep() {}");
                    assert!(
                        !rendered.contains('\x60'),
                        "{label} ({entry_label}): rendered diagnostic contains backtick"
                    );
                }
            }

            // 7. Moderate nesting well below 64 continues to compile cleanly via
            // compile_source, while prepare_execution's stricter default traversal_depth
            // (24) remains completely unchanged when bounded::Context is Some.
            // 23 nested if blocks + 1 outer function block + 2 expression frames
            // for return true; reaches parser traversal depth 26 (> 24 default, <= 32 max).
            let depth_23_blocks = format!(
                "function moderate() -> bool {{ {}return true;{} return false; }}",
                "if true { ".repeat(23),
                " }".repeat(23)
            );
            assert!(
                compile_source(&depth_23_blocks).is_ok(),
                "23-deep blocks must remain accepted by compile_source under the 64 cap"
            );
            let bounded_err = prepare_execution(&depth_23_blocks, AdmissionLimits::default())
                .err()
                .expect("23-deep blocks (depth 26) must still fail closed at default bounded traversal_depth 24");
            assert!(
                matches!(
                    bounded_err.kind,
                    ErrorKind::ConfiguredLimit("parser traversal depth")
                ),
                "unexpected bounded error kind: {:?}",
                bounded_err.kind
            );

            let max_32_limits = AdmissionLimits {
                traversal_depth: 32,
                ..AdmissionLimits::default()
            };
            assert!(
                prepare_execution(&depth_23_blocks, max_32_limits).is_ok(),
                "23-deep blocks (depth 26) must remain admitted when bounded traversal_depth is 32"
            );
            // 30 nested if blocks + 1 outer function block + 2 expression frames
            // reaches parser traversal depth 33 (> 32 max, <= 64 unbounded cap).
            let depth_30_blocks = format!(
                "function over_32() -> bool {{ {}return true;{} return false; }}",
                "if true { ".repeat(30),
                " }".repeat(30)
            );
            assert!(
                compile_source(&depth_30_blocks).is_ok(),
                "30-deep blocks (depth 33) must compile under compile_source (64 cap)"
            );
            let over_32_err = prepare_execution(&depth_30_blocks, max_32_limits)
                .err()
                .expect("30-deep blocks (depth 33) must still fail closed at max bounded traversal_depth 32");
            assert!(matches!(
                over_32_err.kind,
                ErrorKind::ConfiguredLimit("parser traversal depth")
            ));
        })
        .expect("spawn 2 MiB worker thread");

    worker
        .join()
        .expect("2 MiB worker must complete without panic or stack overflow");
}

// Verify [F-236-01] combined block-recursion and expression-nesting boundary
// invariants on an explicit 2 MiB worker thread stack:
// 1. Maximum-accepted programs right below the combined depth cap of 64
//    (pure nested if blocks, pure nested while blocks, pure nested match arms,
//    pure nested conditional let initializers, flat binary + 0 spines, and
//    combined nested if blocks plus chained + 0 spines including += compound
//    addition) complete parse_source, compile_source, mir::lower, and
//    verify::verify_report cleanly without overflowing a 2 MiB dev stack.
// 2. Programs exceeding the combined depth cap of 64 (exact off-by-one 65
//    boundaries, 65+ pure if/while/match nesting, and 30 nested if/while/match
//    blocks plus 40+ chained + 0 terms, as well as 60 nested if blocks plus
//    126 chained + 0 terms) fail closed with a clean backtick-free Diagnostic
//    in both parse_source and compile_source.
#[test]
fn issue_233_combined_block_and_expression_depth_boundary_fits_2mib_worker_stack() {
    use bowfin_compiler::diagnostics::Diagnostic;
    use bowfin_compiler::mir;
    use bowfin_compiler::verify::verify_report;
    use bowfin_compiler::{compile_source, parse_source, FrontendError};

    fn build_nested_if_with_add(if_depth: usize, add_terms: usize) -> String {
        let mut src = String::from(
            "// Combined nested if blocks and chained binary addition fixture.
type P = range 0..100;
function check_if_add(flag: bool, a: P) -> P {
",
        );
        for _ in 0..if_depth {
            src.push_str("if flag { ");
        }
        src.push_str("return a");
        for _ in 0..add_terms {
            src.push_str(" + 0");
        }
        src.push(';');
        for _ in 0..if_depth {
            src.push_str(" } else { return a; }");
        }
        src.push_str(
            "
}
",
        );
        src
    }

    fn build_nested_if_compound_add(if_depth: usize, rhs_add_terms: usize) -> String {
        let mut src = String::from(
            "// Combined nested if blocks and compound += addition fixture.
type P = range 0..100;
function check_compound(flag: bool, a: P) -> P {
    let mutable cur = a;
",
        );
        for _ in 0..if_depth {
            src.push_str("if flag { ");
        }
        src.push_str("cur += a");
        for _ in 0..rhs_add_terms {
            src.push_str(" + 0");
        }
        src.push(';');
        for _ in 0..if_depth {
            src.push_str(" }");
        }
        src.push_str(
            "
    return cur;
}
",
        );
        src
    }

    fn build_nested_while_blocks(while_depth: usize) -> String {
        let mut src = String::from(
            "// Pure nested while blocks boundary fixture.
function check_while(flag: bool) -> bool {
",
        );
        for _ in 0..while_depth {
            src.push_str("while flag { ");
        }
        src.push_str("break;");
        for _ in 0..while_depth {
            src.push_str(" break; }");
        }
        src.replace_range(
            src.find("break; break; }").expect("innermost while break")
                ..src.find("break; break; }").unwrap() + "break; break; }".len(),
            "break; }",
        );
        src.push_str(
            "
    return flag;
}
",
        );
        src
    }

    fn build_nested_while_with_add(while_depth: usize, add_terms: usize) -> String {
        let mut src = String::from(
            "// Combined nested while blocks and chained binary addition fixture.
type P = range 0..100;
function check_while_add(flag: bool, a: P) -> P {
    let mutable cur = a;
",
        );
        for _ in 0..while_depth {
            src.push_str("while flag { ");
        }
        src.push_str("cur = cur");
        for _ in 0..add_terms {
            src.push_str(" + 0");
        }
        src.push_str("; break;");
        if while_depth > 0 {
            src.push_str(" }");
        }
        for _ in 1..while_depth {
            src.push_str(" break; }");
        }
        src.push_str(
            "
    return cur;
}
",
        );
        src
    }

    fn build_nested_match_arms(match_depth: usize, add_terms: usize) -> String {
        let mut src = String::from(
            "// Nested Result match arms and optional binary addition fixture.
type P = range 0..100;
type E = range 1..5;
function mk_p(p: P) -> P {
    return p;
}
function mk_res() -> Result<success: P, failure: E> {
    return Ok(mk_p(1));
}
function check_match(fallback: P) -> P {
",
        );
        for i in 0..match_depth {
            src.push_str(&format!("match mk_res() {{ Ok(v{i}) => {{ "));
        }
        let leaf_name = if match_depth == 0 {
            String::from("fallback")
        } else {
            format!("v{}", match_depth - 1)
        };
        src.push_str(&format!("return {leaf_name}"));
        for _ in 0..add_terms {
            src.push_str(" + 0");
        }
        src.push(';');
        for i in (0..match_depth).rev() {
            src.push_str(&format!(" }} Error(_e{i}) => {{ return fallback; }} }}"));
        }
        src.push_str(
            "
}
",
        );
        src
    }

    fn build_nested_if_initializers(init_depth: usize) -> String {
        let mut src = String::from(
            "// Pure nested conditional let initializers boundary fixture.
function check_init(flag: bool) -> bool {
    let out = ",
        );
        for _ in 0..init_depth {
            src.push_str("if flag { ");
        }
        src.push_str("true");
        for _ in 0..init_depth {
            src.push_str(" } else { false }");
        }
        src.push_str(
            ";
    return out;
}
",
        );
        src
    }

    fn build_nested_if_with_short_circuit_and(if_depth: usize, and_terms: usize) -> String {
        let mut src = String::from(
            "// Combined nested if blocks and short-circuit && diamond spine fixture.
function check_if_and(flag: bool) -> bool {
",
        );
        for _ in 0..if_depth {
            src.push_str("if flag { ");
        }
        src.push_str("return flag");
        for _ in 0..and_terms {
            src.push_str(" && flag");
        }
        src.push(';');
        for _ in 0..if_depth {
            src.push_str(" } else { return false; }");
        }
        src.push_str("\n}\n");
        src
    }

    fn build_nested_if_with_live_record_and_loan(if_depth: usize) -> String {
        let mut src = String::from(
            "// Maximum nested if blocks carrying Move-record and active loan snapshots across joins.
type P = range 0..100;
record Ticket { v: P }
function read_ticket(r: &Ticket) -> P {
    return r.v;
}
function check_snapshots(flag: bool, t: Ticket) -> P {
    let borrowed = &t;
    let mutable acc = read_ticket(borrowed);
",
        );
        for _ in 0..if_depth {
            src.push_str("if flag { ");
        }
        src.push_str("acc = read_ticket(borrowed);");
        for _ in 0..if_depth {
            src.push_str(" } else { acc = acc; }");
        }
        src.push_str("\n    return acc;\n}\n");
        src
    }

    fn build_nested_if_with_lsec_propagate(if_depth: usize) -> String {
        let mut src = String::from(
            "// Maximum nested if blocks propagating Result across armed linear on error custody.
type P = range 0..100;
type E = range 1..5;
linear record Slot { id: P }
function mk_p(p: P) -> P {
    return p;
}
function abort_slot(s: Slot) {
    let Slot { id: _id } = s;
}
function step_ok() -> Result<success: P, failure: E> {
    return Ok(mk_p(1));
}
function check_lsec_depth(flag: bool) -> Result<success: P, failure: E> {
    let slot = Slot { id: 1 };
    on error abort_slot(slot);
",
        );
        for _ in 0..if_depth {
            src.push_str("if flag { ");
        }
        src.push_str("let _ack = step_ok() or return;");
        for _ in 0..if_depth {
            src.push_str(" }");
        }
        src.push_str(
            "
    let Slot { id } = slot;
    return Ok(id);
}
",
        );
        src
    }

    let worker = std::thread::Builder::new()
        .name("issue-233-2mib-boundary-guard".into())
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            // Part A: Exact maximum-accepted programs at combined depth == 64.
            // Every accepted case must complete parse_source, compile_source,
            // mir::lower, and verify_report cleanly on this 2 MiB thread stack.
            let accepted_cases: Vec<(&str, String)> = vec![
                // 1 outer block + 61 nested if blocks + 2 frames for return a; = 64.
                ("max_pure_if_61", build_nested_if_with_add(61, 0)),
                // 1 outer block + 61 outer while blocks + 2 frames for 62nd condition = 64.
                ("max_pure_while_62", build_nested_while_blocks(62)),
                // 1 outer block + 61 nested match Ok blocks + 2 frames for return v60; = 64.
                ("max_pure_match_61", build_nested_match_arms(61, 0)),
                // 1 outer block + 61 parse_initializer frames (60 nested ifs + leaf) + 2 = 64.
                (
                    "max_pure_if_initializer_60",
                    build_nested_if_initializers(60),
                ),
                // 1 outer block + 1 parse_expression_at frame (seed 2) + 62 binary + 0 edges = 64.
                ("max_flat_binary_add_62", build_nested_if_with_add(0, 62)),
                // Combined nested if blocks + chained binary + 0 spines right at depth 64:
                // seed = if_depth + 2, so (if_depth + 2) + add_terms == 64.
                (
                    "combined_30_if_32_add_at_cap_64",
                    build_nested_if_with_add(30, 32),
                ),
                (
                    "combined_15_if_47_add_at_cap_64",
                    build_nested_if_with_add(15, 47),
                ),
                (
                    "combined_45_if_17_add_at_cap_64",
                    build_nested_if_with_add(45, 17),
                ),
                // Compound += synthesizes 1 BinaryOp::Add plus 31 RHS + 0 edges = 32 additions:
                // seed = 30 + 2 = 32, 32 + 32 == 64.
                (
                    "combined_30_if_compound_add_at_cap_64",
                    build_nested_if_compound_add(30, 31),
                ),
                // Combined 30 nested while blocks + 32 chained + 0 terms = 64.
                (
                    "combined_30_while_32_add_at_cap_64",
                    build_nested_while_with_add(30, 32),
                ),
                // Combined 30 nested match arms + 32 chained + 0 terms = 64.
                (
                    "combined_30_match_32_add_at_cap_64",
                    build_nested_match_arms(30, 32),
                ),
                // Combined 30 nested if blocks + 32 short-circuit && diamond edges = 64.
                (
                    "combined_30_if_32_short_circuit_and_at_cap_64",
                    build_nested_if_with_short_circuit_and(30, 32),
                ),
                // 60 nested if/else blocks forking/joining ownership & loan snapshots:
                // 1 outer + 60 if blocks + 1 parse_expression_at + 1 parse_primary_at (call) + 2 arg frames -> 59 ifs = 64.
                (
                    "max_if_59_with_live_record_and_loan_snapshots",
                    build_nested_if_with_live_record_and_loan(59),
                ),
                // 60 nested if blocks containing or return under armed linear on error:
                // 1 outer + 60 if blocks + 1 parse_initializer + 2 call frames = 64.
                (
                    "max_if_60_with_armed_linear_on_error_propagate",
                    build_nested_if_with_lsec_propagate(60),
                ),
            ];

            for (label, src) in &accepted_cases {
                let parsed = parse_source(src).unwrap_or_else(|err| {
                    panic!("{label}: parse_source rejected valid boundary program: {err}")
                });
                assert!(!parsed.functions.is_empty(), "{label}");

                let checked = compile_source(src).unwrap_or_else(|err| {
                    panic!("{label}: compile_source rejected valid boundary program: {err}")
                });
                let lowered = mir::lower(&checked);
                assert_eq!(lowered.functions().len(), parsed.functions.len(), "{label}");

                let verification = verify_report(&checked);
                assert!(
                    verification.diagnostics.is_empty(),
                    "{label}: unexpected verifier diagnostics: {:?}",
                    verification.diagnostics
                );
            }

            // Part B: Exact off-by-one (depth 65) and deeper combined/pure
            // nesting cases above 64 must fail closed cleanly in both
            // parse_source and compile_source with zero Markdown backticks.
            let rejected_cases: Vec<(&str, String, &str)> = vec![
                (
                    "off_by_one_pure_if_62",
                    build_nested_if_with_add(62, 0),
                    "parser recursion depth exceeds maximum supported nesting limit (64)",
                ),
                (
                    "pure_if_65",
                    build_nested_if_with_add(65, 0),
                    "parser recursion depth exceeds maximum supported nesting limit (64)",
                ),
                (
                    "off_by_one_pure_while_63",
                    build_nested_while_blocks(63),
                    "parser recursion depth exceeds maximum supported nesting limit (64)",
                ),
                (
                    "pure_while_65",
                    build_nested_while_blocks(65),
                    "parser recursion depth exceeds maximum supported nesting limit (64)",
                ),
                (
                    "off_by_one_pure_match_62",
                    build_nested_match_arms(62, 0),
                    "parser recursion depth exceeds maximum supported nesting limit (64)",
                ),
                (
                    "pure_match_65",
                    build_nested_match_arms(65, 0),
                    "parser recursion depth exceeds maximum supported nesting limit (64)",
                ),
                (
                    "off_by_one_if_initializer_61",
                    build_nested_if_initializers(61),
                    "parser recursion depth exceeds maximum supported nesting limit (64)",
                ),
                (
                    "if_initializer_65",
                    build_nested_if_initializers(65),
                    "parser recursion depth exceeds maximum supported nesting limit (64)",
                ),
                (
                    "off_by_one_flat_binary_add_63",
                    build_nested_if_with_add(0, 63),
                    "expression nesting depth exceeds maximum supported limit (64)",
                ),
                (
                    "off_by_one_combined_30_if_33_add",
                    build_nested_if_with_add(30, 33),
                    "expression nesting depth exceeds maximum supported limit (64)",
                ),
                (
                    "combined_30_if_40_add",
                    build_nested_if_with_add(30, 40),
                    "expression nesting depth exceeds maximum supported limit (64)",
                ),
                (
                    "sarah_reproducer_60_if_126_add",
                    build_nested_if_with_add(60, 126),
                    "expression nesting depth exceeds maximum supported limit (64)",
                ),
                (
                    "off_by_one_combined_30_if_compound_add_32",
                    build_nested_if_compound_add(30, 32),
                    "expression nesting depth exceeds maximum supported limit (64)",
                ),
                (
                    "off_by_one_combined_30_while_33_add",
                    build_nested_while_with_add(30, 33),
                    "expression nesting depth exceeds maximum supported limit (64)",
                ),
                (
                    "combined_30_while_40_add",
                    build_nested_while_with_add(30, 40),
                    "expression nesting depth exceeds maximum supported limit (64)",
                ),
                (
                    "off_by_one_combined_30_match_33_add",
                    build_nested_match_arms(30, 33),
                    "expression nesting depth exceeds maximum supported limit (64)",
                ),
                (
                    "combined_30_match_40_add",
                    build_nested_match_arms(30, 40),
                    "expression nesting depth exceeds maximum supported limit (64)",
                ),
                (
                    "off_by_one_combined_30_if_33_short_circuit_and",
                    build_nested_if_with_short_circuit_and(30, 33),
                    "expression nesting depth exceeds maximum supported limit (64)",
                ),
            ];

            for (label, src, expected_msg) in &rejected_cases {
                for (entry_label, err) in [
                    ("parse_source", parse_source(src).expect_err(label)),
                    ("compile_source", compile_source(src).expect_err(label)),
                ] {
                    let FrontendError::Parse(parse_err) = err else {
                        panic!("{label} ({entry_label}): expected FrontendError::Parse, got {err}");
                    };
                    assert!(
                        parse_err.message.contains(expected_msg),
                        "{label} ({entry_label}): expected '{expected_msg}', got '{}'",
                        parse_err.message
                    );
                    assert!(
                        !parse_err.message.contains('\x60'),
                        "{label} ({entry_label}): backtick in parse error: {}",
                        parse_err.message
                    );
                    let rendered = Diagnostic::semantic(
                        parse_err.span,
                        parse_err.message,
                        "use only the supported Bowfin subset and exact prototype syntax",
                    )
                    .render("boundary_case.bow", "function f() {}");
                    assert!(
                        !rendered.contains('\x60'),
                        "{label} ({entry_label}): backtick in rendered diagnostic"
                    );
                }
            }
        })
        .expect("spawn 2 MiB boundary worker thread");

    worker
        .join()
        .expect("2 MiB boundary worker must complete without panic or stack overflow");
}
