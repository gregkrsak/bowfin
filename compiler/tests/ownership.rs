use bowfin_compiler::{
    compile_source, diagnostics::Diagnostic, hir::*, ownership, parse_source, resolve, types,
    verify::verify_report, FrontendError,
};

const DECLARATIONS: &str = "type Percent = range 0..100; record Ticket { value: Percent } record Voucher { value: Percent }";
const IDENTITY: &str = "fn identity(ticket: Ticket) -> Ticket { return ticket; }";
const INSPECT: &str = "fn inspect(ticket: Ticket) -> bool { return true; }";

fn source(body: &str) -> String {
    format!("{DECLARATIONS}\n{body}")
}
fn compile(body: &str) -> Program {
    compile_source(&source(body)).unwrap()
}
fn typed(body: &str) -> Program {
    types::check(resolve::resolve(&parse_source(&source(body)).unwrap()).unwrap()).unwrap()
}
fn moved(body: &str) -> Diagnostic {
    let Err(FrontendError::Ownership(errors)) = compile_source(&source(body)) else {
        panic!("expected ownership error: {body}")
    };
    assert_eq!(errors.len(), 1);
    errors.into_iter().next().unwrap()
}
fn type_error(body: &str) -> Diagnostic {
    let Err(FrontendError::Type(errors)) = compile_source(&source(body)) else {
        panic!("expected type error before ownership: {body}")
    };
    errors.into_iter().next().unwrap()
}

#[test]
fn record_signatures_parameters_locals_calls_and_returns_have_canonical_types() {
    let program = compile(&format!("{IDENTITY} fn forward(ticket: Ticket) -> Ticket {{ let first = ticket; let next = identity(first); return next; }}"));
    let ticket = program.records()[0].id;
    let identity = program.functions()[0].as_ordinary().unwrap();
    let forward = program.functions()[1].as_ordinary().unwrap();
    assert_eq!(identity.return_type, Some(ValueType::Record(ticket)));
    assert_eq!(forward.return_type, Some(ValueType::Record(ticket)));
    assert_eq!(
        program.parameter(forward.parameters[0]).ty,
        ParameterType::Value(ValueType::Record(ticket))
    );
    let locals: &[Local] = program.locals();
    assert_eq!(locals.len(), 2);
    for local in locals {
        assert_eq!(local.ty, ValueType::Record(ticket));
        assert_eq!(local.function, forward.id);
        assert_eq!(program.local(local.id), local);
    }
    let ValueStatement::Let { initializer, .. } = &forward.body[0] else {
        panic!("let")
    };
    assert_eq!(initializer.ty, ExprType::Record(ticket));
    assert_eq!(initializer.kind, ExprKind::Parameter(forward.parameters[0]));
    let ValueStatement::Let { initializer, .. } = &forward.body[1] else {
        panic!("let")
    };
    let ExprKind::Call {
        function,
        arguments,
    } = &initializer.kind
    else {
        panic!("call")
    };
    assert_eq!(*function, identity.id);
    assert_eq!(initializer.ty, ExprType::Record(ticket));
    assert_eq!(arguments[0].kind, ExprKind::Local(locals[0].id));
    let ValueStatement::Return { value, .. } = &forward.body[2] else {
        panic!("return")
    };
    assert_eq!(value.ty, ExprType::Record(ticket));
    assert_eq!(value.kind, ExprKind::Local(locals[1].id));
}

#[test]
fn owned_parameters_and_locals_move_through_bindings_and_returns() {
    compile("fn forward(ticket: Ticket) -> Ticket { let first = ticket; let second = first; return second; } fn direct(ticket: Ticket) -> Ticket { return ticket; }");
}

#[test]
fn copy_parameters_and_locals_remain_reusable_after_bindings_and_calls() {
    for ty in ["bool", "Percent"] {
        compile(&format!("fn identity(value: {ty}) -> {ty} {{ return value; }} fn repeat(value: {ty}) -> {ty} {{ let first = value; let second = value; let third = first; let fourth = first; let predecessor_result = identity(value); let again = identity(value); return value; }} fn local_repeat(value: {ty}) -> {ty} {{ let first = value; let a = identity(first); let b = identity(first); return first; }}"));
    }
}

#[test]
fn parameter_reuse_after_binding_reports_the_illegal_use_and_prior_move() {
    let body = "fn bad(ticket: Ticket) -> Ticket {\n    let next = ticket;\n    return ticket;\n}";
    let text = source(body);
    let diagnostic = moved(body);
    assert_eq!(diagnostic.message, "use of moved value ticket");
    assert_eq!(&text[diagnostic.span.start..diagnostic.span.end], "ticket");
    assert_eq!(diagnostic.span.line, 4);
    assert_eq!(diagnostic.known.len(), 1);
    assert!(diagnostic.known[0].contains("into local next at line 3, column 16"));
    let rendered = diagnostic.render("move.bow", &text);
    assert!(rendered.contains("move.bow:4:12"));
    assert!(rendered.contains("ownership checking stopped"));
    for internal in ["ParameterId", "LocalId", "Available", "Moved", "borrow"] {
        assert!(!rendered.contains(internal), "{rendered}");
    }
}

#[test]
fn double_binding_consumption_stops_at_the_second_use() {
    let body = "fn bad(ticket: Ticket) -> Ticket { let first = ticket; let second = ticket; let third = ticket; return ticket; }";
    let diagnostic = moved(body);
    assert_eq!(
        diagnostic.span.start,
        source(body).find("let second = ticket").unwrap() + "let second = ".len()
    );
    assert!(diagnostic.known[0].contains("into local first"));
}

#[test]
fn local_cannot_be_reused_after_transfer_to_another_local() {
    let diagnostic = moved("fn bad(ticket: Ticket) -> Ticket { let first = ticket; let second = first; return first; }");
    assert_eq!(diagnostic.message, "use of moved value first");
    assert!(diagnostic.known[0].contains("into local second"));
}

#[test]
fn record_arguments_are_consumed_even_when_the_result_is_copy() {
    let diagnostic = moved(&format!("{INSPECT} fn bad(ticket: Ticket) -> bool {{ let first = inspect(ticket); let second = inspect(ticket); return first; }}"));
    assert_eq!(diagnostic.message, "use of moved value ticket");
    assert!(diagnostic.known[0].contains("into by-value parameter ticket"));
    let diagnostic = moved(&format!("{INSPECT} fn bad(ticket: Ticket) -> Ticket {{ let first = ticket; let predecessor_result = inspect(first); return first; }}"));
    assert_eq!(diagnostic.message, "use of moved value first");
    compile(&format!("{INSPECT} fn once(ticket: Ticket) -> bool {{ let predecessor_result = inspect(ticket); return predecessor_result; }}"));
}

#[test]
fn call_result_can_be_bound_transferred_or_returned_directly() {
    compile(&format!("{IDENTITY} fn bound(ticket: Ticket) -> Ticket {{ let next = identity(ticket); return next; }} fn direct(ticket: Ticket) -> Ticket {{ return identity(ticket); }} fn chained(ticket: Ticket) -> Ticket {{ let first = identity(ticket); let second = first; return identity(second); }}"));
    assert_eq!(moved(&format!("{IDENTITY} fn bad(ticket: Ticket) -> Ticket {{ let next = identity(ticket); return ticket; }}")).message, "use of moved value ticket");
    assert_eq!(moved(&format!("{IDENTITY} fn bad(ticket: Ticket) -> Ticket {{ let first = identity(ticket); let second = identity(first); return first; }}")).message, "use of moved value first");
}

#[test]
fn nested_calls_transfer_temporary_results_without_extra_places() {
    compile(&format!("{IDENTITY} fn outer(ticket: Ticket) -> Ticket {{ return identity(identity(identity(ticket))); }}"));
    let diagnostic = moved(&format!("{IDENTITY} fn bad(ticket: Ticket) -> Ticket {{ let first = identity(identity(ticket)); return ticket; }}"));
    assert!(diagnostic.known[0].contains("into by-value parameter ticket"));
}

#[test]
fn duplicate_consuming_arguments_report_the_later_source_occurrence() {
    let choose = "fn choose(first: Ticket, second: Ticket) -> Ticket { return first; }";
    let body =
        format!("{choose} fn bad(ticket: Ticket) -> Ticket {{ return choose(ticket, ticket); }}");
    let diagnostic = moved(&body);
    assert_eq!(
        diagnostic.span.start,
        source(&body).rfind("ticket);").unwrap()
    );
    assert!(diagnostic.known[0].contains("into by-value parameter first"));
    compile(&format!("{choose} fn good(first: Ticket, second: Ticket) -> Ticket {{ return choose(first, second); }}"));
}

#[test]
fn nested_arguments_and_binary_call_children_are_checked_in_source_order() {
    let body = format!("{IDENTITY} fn choose(a: Ticket, b: Ticket) -> Ticket {{ return a; }} fn bad(ticket: Ticket) -> Ticket {{ return choose(identity(ticket), identity(ticket)); }}");
    assert_eq!(
        moved(&body).span.start,
        source(&body).rfind("ticket));").unwrap()
    );
    for expression in [
        "inspect(ticket) && inspect(ticket)",
        "inspect(ticket) || inspect(ticket)",
        "inspect(ticket) == inspect(ticket)",
        "!inspect(ticket) && inspect(ticket)",
    ] {
        let body = format!("{INSPECT} fn bad(ticket: Ticket) -> bool {{ return {expression}; }}");
        assert_eq!(
            moved(&body).span.start,
            source(&body).rfind("ticket)").unwrap()
        );
    }
}

#[test]
fn forward_direct_and_indirect_recursive_record_calls_remain_structurally_valid() {
    compile("fn first(ticket: Ticket) -> Ticket { return second(ticket); } fn second(ticket: Ticket) -> Ticket { return first(ticket); } fn recurse(ticket: Ticket) -> Ticket { return recurse(ticket); }");
    let error = moved("fn bad(ticket: Ticket) -> Ticket { let next = later(ticket); return ticket; } fn later(ticket: Ticket) -> Ticket { return ticket; }");
    assert_eq!(error.message, "use of moved value ticket");
}

#[test]
fn unused_owned_values_and_identical_names_in_separate_functions_are_valid() {
    compile("fn first(ticket: Ticket) -> Ticket { let next = ticket; return next; } fn second(ticket: Ticket) -> Ticket { let next = ticket; return next; } fn ignore(ticket: Ticket) -> bool { return true; } fn unused_local(ticket: Ticket) -> bool { let unused = ticket; return true; }");
}

#[test]
fn record_nominal_mismatches_and_record_operators_fail_during_typing() {
    for body in ["fn bad(voucher: Voucher) -> Ticket { return voucher; }", "fn identity(ticket: Ticket) -> Ticket { return ticket; } fn bad(voucher: Voucher) -> Ticket { return identity(voucher); }"] {
        let error = type_error(body);
        assert!(error.message.contains("distinct named records"));
        assert!(error.required.contains("Ticket") && error.required.contains("Voucher"));
    }
    for (expression, result) in [
        ("ticket == ticket", "bool"),
        ("ticket <= ticket", "bool"),
        ("ticket - ticket", "Ticket"),
        ("ticket && true", "bool"),
        ("ticket || true", "bool"),
        ("!ticket", "bool"),
    ] {
        let error = type_error(&format!(
            "fn bad(ticket: Ticket) -> {result} {{ return {expression}; }}"
        ));
        assert!(!error.message.contains("moved"));
    }
    for body in [
        "fn bad(ticket: Ticket) -> Percent { return ticket; }",
        "fn bad(value: Percent) -> Ticket { return value; }",
        "fn bad() -> Ticket { return 0; }",
    ] {
        assert!(type_error(body).message.contains("return type mismatch"));
    }
}

#[test]
fn name_and_type_errors_precede_ownership_errors() {
    let body = "fn bad(ticket: Ticket) -> Ticket { let next = ticket; return missing; }";
    assert!(matches!(
        compile_source(&source(body)),
        Err(FrontendError::Resolve(_))
    ));
    let body = "fn bad(ticket: Ticket, voucher: Voucher) -> Ticket { let first = ticket; let second = ticket; return voucher; }";
    assert!(type_error(body).message.contains("return type mismatch"));
    let body = "fn identity(ticket: Ticket) -> Ticket { return ticket; } fn bad(voucher: Voucher) -> Ticket { let next = voucher; return identity(voucher); }";
    assert!(type_error(body)
        .message
        .contains("call argument type mismatch"));
    let body = "fn bad(ticket: Ticket) -> Ticket { let next = ticket; return ticket; }";
    let typed = typed(body);
    assert_eq!(ownership::check(&typed).unwrap_err().len(), 1);
    assert!(compile_source(&source(body))
        .unwrap_err()
        .to_string()
        .contains("use of moved value ticket"));
}

#[test]
fn unsupported_record_features_and_existing_restrictions_are_not_broadened() {
    for body in [
        "return ticket.value;",
        "return Ticket { value: 101 };",
        "let mut next = ticket; next = ticket; return next;",
        "let mutable next = ticket; next = ticket; return next;",
        "let next = ticket; next = ticket; return next;",
        "return &ticket;",
        "return &mut ticket;",
        "ticket",
        "ticket;",
        "let five = 5; return ticket;",
        "return ticket + ticket;",
        "let next = ticket; next.value -= 1; return next;",
    ] {
        assert!(
            compile_source(&source(&format!(
                "fn bad(ticket: Ticket) -> Ticket {{ {body} }}"
            )))
            .is_err(),
            "{body}"
        );
    }
    let battery = include_str!("../../examples/battery_ok.bow");
    let ordinary = "fn bad(ticket: Battery) -> Battery { return consume(ticket); }";
    assert!(matches!(
        compile_source(&format!("{battery}\n{ordinary}")),
        Err(FrontendError::Resolve(_))
    ));
}

#[test]
fn ownership_checked_record_functions_are_not_verified_and_preserve_battery_behavior() {
    let ordinary = "fn identity(ticket: Battery) -> Battery { let next = ticket; return next; }";
    let program = compile_source(&format!(
        "{}\n{ordinary}",
        include_str!("../../examples/battery_ok.bow")
    ))
    .unwrap();
    let report = verify_report(&program);
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.functions_proven, 1);
    assert_eq!(report.calls_checked, 1);
    for (fixture, message) in [
        (
            include_str!("../../examples/battery_fail.bow"),
            "precondition cannot be established",
        ),
        (
            include_str!("../../examples/battery_sequence_fail.bow"),
            "precondition cannot be established",
        ),
        (
            include_str!("../../examples/battery_body_fail.bow"),
            "postcondition cannot be established",
        ),
    ] {
        let report = verify_report(&compile_source(&format!("{fixture}\n{ordinary}")).unwrap());
        assert!(report.diagnostics[0].message.contains(message));
    }
    let report = verify_report(&compile(IDENTITY));
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.functions_proven, 0);
    assert_eq!(report.calls_checked, 0);
    assert!(report.final_values.is_empty());
}

// Verify positive linear record custody across by-value returns, consuming
// calls, shared and mutable borrows, direct and reference Copy-field reads and
// mutations, balanced conditionals, IfValue expressions, Result construction,
// exhaustive match arms, post-consume or-return propagation, and loop-local
// iteration custody alongside unchanged affine Move records.
#[test]
fn linear_must_consume_positive_transfers_borrows_copy_fields_and_control_flow() {
    let program_source = r#"
// Bounded domain types for positive linear custody tests.
type Code = range 0..100;
type Step = range 0..10 of Code;

// Ordinary affine Move record remains implicitly droppable and replaceable.
record AffineTicket {
    code: Code
}

// Opt-in linear record requiring explicit consumption on every control-flow path.
linear record Lease {
    id: Code,
    uses: Step
}

// Materialize a Step value.
function mk_step(v: Step) -> Step {
    return v;
}

// Construct a fresh linear Lease.
function open_lease(id: Code) -> Lease {
    return Lease { id: id, uses: 0 };
}

// Read Copy fields through a shared reference without consuming the Lease.
function inspect_lease(lease_ref: &Lease) -> Code {
    return lease_ref.id + lease_ref.uses;
}

// Mutate a Copy field through an exclusive reference without consuming the Lease.
function bump_lease(lease_ref: &mutable Lease, delta: Step) {
    lease_ref.uses += delta;
}

// Transform a Lease by consuming it by value and returning an updated Lease.
function advance_lease(lease: Lease, bonus: Step) -> Lease {
    let mutable next = lease;
    next.id = next.id + bonus;
    next.uses += 1;
    return next;
}

// Opaque modular consumer boundary used for compile-time ownership tests of
// NoValue and value-returning terminal consumption paths before capsule FFI.
function sink_lease(lease: Lease) {
    sink_lease(lease);
}

// Extract final total and hand custody to sink_lease.
function close_lease(lease: Lease) -> Code {
    let total = lease.id + lease.uses;
    sink_lease(lease);
    return total;
}

// Fallible consumer that takes ownership of Lease before returning a Result.
function try_commit(lease: Lease, succeed: bool) -> Result<success: Code, failure: Code> {
    let snapshot = close_lease(lease);
    if succeed {
        return Ok(snapshot);
    }
    return Error(snapshot);
}

// Fallible producer returning a linear Lease inside Result.
function try_open(succeed: bool, id: Code) -> Result<success: Lease, failure: Code> {
    if succeed {
        return Ok(open_lease(id));
    }
    return Error(id);
}

// Pure terminating transformation pipeline returning the consumed/transformed Lease.
function terminating_relay(flag: bool) -> Result<success: Lease, failure: Code> {
    let _dropped_affine = AffineTicket { code: 10 };
    let mutable affine_slot = AffineTicket { code: 1 };
    affine_slot = AffineTicket { code: 2 };

    let mutable first = try_open(true, affine_slot.code + 8) or return;
    first.id = first.id + 5;
    bump_lease(&mutable first, 2);
    let _observed = inspect_lease(&first);

    let routed = if flag {
        advance_lease(first, 1)
    } else {
        advance_lease(first, 2)
    };
    return Ok(routed);
}

// Exercise balanced branches, match arms, and loop-local break, continue, and
// fallthrough linear consumption across modular consumer boundaries.
function full_lifecycle(flag: bool, alt: bool) -> Result<success: Code, failure: Code> {
    let first = terminating_relay(flag) or return;
    let observed = inspect_lease(&first);
    let committed = try_commit(first, true) or return;

    let maybe_second = try_open(alt, committed);
    let mutable acc = observed;
    match maybe_second {
        Ok(second) => {
            if flag {
                acc = acc + close_lease(second);
            } else {
                sink_lease(second);
            }
        }
        Error(err_code) => {
            acc = acc + err_code;
        }
    }

    // Loop-local linear values consumed on break, continue, and normal iteration end.
    let mutable rounds = mk_step(3);
    while !(rounds == 0) {
        let iter_lease = open_lease(10);
        if rounds == 2 {
            rounds = rounds - 1;
            acc = acc + close_lease(iter_lease);
            continue;
        }
        if rounds == 1 {
            acc = acc + close_lease(iter_lease);
            break;
        }
        sink_lease(iter_lease);
        rounds = rounds - 1;
    }

    // Outer linear value consumed via early return inside a loop AND on the
    // loop-skipped post-loop return path so every path consumes it exactly once.
    let final_lease = open_lease(acc);
    while false {
        return Ok(close_lease(final_lease));
    }
    return Ok(close_lease(final_lease));
}
"#;

    let program =
        compile_source(program_source).expect("valid linear custody program must compile");
    assert!(!program.records()[0].is_linear);
    assert!(program.records()[1].is_linear);
}

// Verify that every linear must-consume violation, structural-closure breach,
// top-level harness bypass, and misplaced linear qualifier is rejected with
// dual-span plain-English diagnostics containing zero Markdown formatting.
#[test]
fn linear_must_consume_rejects_all_unconsumed_divergent_loop_overwrite_and_wrapper_paths() {
    let header = r#"// Shared declarations for negative linear custody tests.
type Code = range 0..100;

// Affine control record.
record Plain {
    code: Code
}

// Opt-in must-consume linear record.
linear record Token {
    id: Code
}

// Materialize a Code value.
function mk_code(c: Code) -> Code {
    return c;
}

// Produce a linear Token.
function make_token(id: Code) -> Token {
    return Token { id: id };
}

// Borrow a Token shared without consuming it.
function peek_token(t: &Token) -> Code {
    return t.id;
}

// Mutate a Token Copy field through an exclusive reference without consuming it.
function touch_token(t: &mutable Token) {
    t.id = t.id + 1;
}

// Opaque modular consumer boundary for negative path tests.
function drop_token_explicitly(t: Token) {
    drop_token_explicitly(t);
}

// Consume a Token and return a Code.
function consume_token(t: Token) -> Code {
    let out = t.id;
    drop_token_explicitly(t);
    return out;
}

// Consume a Token and return bool for short-circuit tests.
function consume_pred(t: Token) -> bool {
    return consume_token(t) == 1;
}

// Fallible helper unrelated to Token.
function fallible_step(succeed: bool) -> Result<success: Code, failure: Code> {
    if succeed {
        return Ok(mk_code(1));
    }
    return Error(mk_code(2));
}

// Fallible producer returning a linear Token in Ok.
function fallible_token(succeed: bool) -> Result<success: Token, failure: Code> {
    if succeed {
        return Ok(make_token(5));
    }
    return Error(mk_code(9));
}
"#;

    let ownership_cases: &[(&str, &str, &str, &str)] = &[
        (
            "param_fallthrough_after_borrows_and_copy_field_access",
            "function bad(tok: Token) {
    let _v = peek_token(&tok);
    let _id = tok.id;
}",
            "unconsumed linear parameter tok of type Token at function fallthrough",
            "linear parameter tok of type Token was introduced at line",
        ),
        (
            "local_fallthrough_after_mut_borrow_and_field_write",
            "function bad() {
    let mutable tok = make_token(3);
    tok.id = 4;
    touch_token(&mutable tok);
}",
            "unconsumed linear binding tok of type Token at function fallthrough",
            "linear binding tok of type Token was introduced at line",
        ),
        (
            "early_bare_return_leaks_linear_local",
            "function bad(flag: bool) {
    let tok = make_token(1);
    if flag {
        return;
    }
    drop_token_explicitly(tok);
}",
            "unconsumed linear binding tok of type Token at early return",
            "linear binding tok of type Token was introduced at line",
        ),
        (
            "return_copy_field_read_does_not_consume_linear_owner",
            "function bad(tok: Token) -> Code {
    return tok.id;
}",
            "unconsumed linear parameter tok of type Token at return",
            "linear parameter tok of type Token was introduced at line",
        ),
        (
            "return_other_value_leaks_live_linear_local",
            "function bad() -> Code {
    let tok = make_token(7);
    return 0;
}",
            "unconsumed linear binding tok of type Token at return",
            "linear binding tok of type Token was introduced at line",
        ),
        (
            "or_return_propagates_past_live_linear_parameter",
            "function bad(tok: Token, succeed: bool) -> Result<success: Code, failure: Code> {
    let step = fallible_step(succeed) or return;
    return Ok(step + consume_token(tok));
}",
            "unconsumed linear parameter tok of type Token across or return error propagation",
            "linear parameter tok of type Token was introduced at line",
        ),
        (
            "or_return_propagates_past_live_linear_local",
            "function bad(succeed: bool) -> Result<success: Code, failure: Code> {
    let first = fallible_token(succeed) or return;
    let second = fallible_step(succeed) or return;
    return Ok(second + consume_token(first));
}",
            "unconsumed linear binding first of type Token across or return error propagation",
            "linear binding first of type Token was introduced at line",
        ),
        (
            "if_without_else_consumes_on_then_only",
            "function bad(tok: Token, flag: bool) {
    if flag {
        drop_token_explicitly(tok);
    }
}",
            "unconsumed linear parameter tok of type Token on conditional branch; sibling branch consumes it",
            "sibling branch consumed tok at line",
        ),
        (
            "if_else_consumes_on_else_only",
            "function bad(tok: Token, flag: bool) {
    if flag {
        let _x = peek_token(&tok);
    } else {
        drop_token_explicitly(tok);
    }
}",
            "unconsumed linear parameter tok of type Token on conditional branch; sibling branch consumes it",
            "sibling branch consumed tok at line",
        ),
        (
            "match_diverges_on_outer_linear_binding",
            "function bad(tok: Token, succeed: bool) {
    let r = fallible_step(succeed);
    match r {
        Ok(v) => {
            let _sum = v + consume_token(tok);
        }
        Error(e) => {
            let _keep = e;
        }
    }
}",
            "unconsumed linear parameter tok of type Token on conditional branch; sibling branch consumes it",
            "sibling branch consumed tok at line",
        ),
        (
            "match_arm_binding_unconsumed_at_arm_exit",
            "function bad(succeed: bool) {
    let r = fallible_token(succeed);
    match r {
        Ok(tok) => {
            let _id = tok.id;
        }
        Error(e) => {
            let _err = e;
        }
    }
}",
            "unconsumed linear binding tok of type Token at block exit",
            "linear binding tok of type Token was introduced at line",
        ),
        (
            "block_local_linear_let_dropped_at_if_block_exit",
            "function bad(flag: bool) {
    if flag {
        let local_tok = make_token(2);
        let _id = local_tok.id;
    }
}",
            "unconsumed linear binding local_tok of type Token at block exit",
            "linear binding local_tok of type Token was introduced at line",
        ),
        (
            "if_value_diverges_between_two_live_linear_bindings",
            "function bad(a: Token, b: Token, flag: bool) -> Code {
    let chosen = if flag { a } else { b };
    return consume_token(chosen);
}",
            "on conditional branch; sibling branch consumes it",
            "sibling branch consumed",
        ),
        (
            "short_circuit_and_consumes_on_rhs_only",
            "function bad(tok: Token, flag: bool) -> bool {
    return flag && consume_pred(tok);
}",
            "unconsumed linear parameter tok of type Token on short-circuit skip path; right-hand operand consumes it conditionally",
            "right-hand operand consumed tok at line",
        ),
        (
            "short_circuit_or_consumes_on_rhs_only",
            "function bad(tok: Token, flag: bool) -> bool {
    return flag || consume_pred(tok);
}",
            "unconsumed linear parameter tok of type Token on short-circuit skip path; right-hand operand consumes it conditionally",
            "right-hand operand consumed tok at line",
        ),
        (
            "while_loop_local_leaked_at_break",
            "function bad(flag: bool) {
    while flag {
        let iter_tok = make_token(1);
        if flag {
            break;
        }
        drop_token_explicitly(iter_tok);
    }
}",
            "unconsumed linear binding iter_tok of type Token at loop break",
            "linear binding iter_tok of type Token was introduced at line",
        ),
        (
            "while_loop_local_leaked_at_continue",
            "function bad(flag: bool) {
    while flag {
        let iter_tok = make_token(1);
        if flag {
            continue;
        }
        drop_token_explicitly(iter_tok);
    }
}",
            "continue backedge rejected: unconsumed linear binding iter_tok of type Token at loop continue",
            "linear binding iter_tok of type Token was introduced at line",
        ),
        (
            "while_loop_local_leaked_at_body_end",
            "function bad(flag: bool) {
    while flag {
        let iter_tok = make_token(1);
        let _v = iter_tok.id;
    }
}",
            "unconsumed linear binding iter_tok of type Token at while loop body end",
            "linear binding iter_tok of type Token was introduced at line",
        ),
        (
            "while_loop_consumes_outer_linear_binding_in_body",
            "function bad(tok: Token, flag: bool) {
    while flag {
        drop_token_explicitly(tok);
    }
}",
            "cannot consume outer linear parameter tok of type Token inside while loop body",
            "linear parameter tok of type Token was introduced outside the loop at line",
        ),
        (
            "while_loop_consumes_outer_linear_binding_in_condition",
            "function bad(tok: Token) {
    while consume_pred(tok) {
    }
}",
            "cannot consume outer linear parameter tok of type Token inside recurring while condition",
            "linear parameter tok of type Token was introduced outside the loop at line",
        ),
        (
            "while_loop_early_return_still_requires_post_loop_false_exit_consumption",
            "function bad(tok: Token, flag: bool) -> Code {
    while flag {
        return consume_token(tok);
    }
    return 0;
}",
            "unconsumed linear parameter tok of type Token at return",
            "linear parameter tok of type Token was introduced at line",
        ),
        (
            "reassignment_overwrites_live_linear_local",
            "function bad(first: Token, second: Token) -> Code {
    let mutable slot = first;
    slot = second;
    return consume_token(slot);
}",
            "cannot overwrite unconsumed linear binding slot of type Token by assignment",
            "linear binding slot of type Token was introduced at line",
        ),
    ];

    for &(label, snippet, expected_msg, expected_known) in ownership_cases {
        let full_source = format!(
            "{header}
// Negative test case.
{snippet}
"
        );
        let err = compile_source(&full_source).expect_err(label);
        let rendered = err.to_string();
        assert!(
            !rendered.contains('`') && !rendered.contains('*'),
            "{label}: diagnostic contains Markdown formatting: {rendered}"
        );
        let FrontendError::Ownership(diags) = err else {
            panic!("{label}: expected Ownership error, got {rendered}");
        };
        assert_eq!(diags.len(), 1, "{label}");
        let diag = &diags[0];
        assert!(
            diag.message.contains(expected_msg),
            "{label}: expected message containing '{expected_msg}', got '{}'",
            diag.message
        );
        assert!(
            diag.known.iter().any(|k| k.contains(expected_known)),
            "{label}: expected known entry containing '{expected_known}', got {:?}",
            diag.known
        );
    }

    // Structural closure: direct and transitive non-linear wrapper records,
    // top-level verification harness bindings, and misplaced linear keywords.
    let direct_wrapper = format!(
        "{header}
// Illegal non-linear wrapper.
record Wrapper {{ inner: Token }}
"
    );
    let FrontendError::Resolve(wrapper_diags) = compile_source(&direct_wrapper).unwrap_err() else {
        panic!("expected Resolve error for non-linear wrapper");
    };
    let wrapper_rendered = wrapper_diags[0].render("wrapper.bow", &direct_wrapper);
    assert!(!wrapper_rendered.contains('`') && !wrapper_rendered.contains('*'));
    assert!(
        wrapper_diags[0]
            .message
            .contains("non-linear record Wrapper cannot contain linear field inner of type Token"),
        "{wrapper_rendered}"
    );
    assert!(
        wrapper_diags[0]
            .required
            .contains("Bowfin source record fields currently support only named range types"),
        "{wrapper_rendered}"
    );

    let transitive_wrapper = format!(
        "{header}
// Transitive non-linear wrapper chain.
record Outer {{ mid: Middle }}
record Middle {{ inner: Token }}
"
    );
    let trans_err = compile_source(&transitive_wrapper).unwrap_err();
    let trans_text = trans_err.to_string();
    assert!(!trans_text.contains('`') && !trans_text.contains('*'));
    assert!(
        trans_text
            .contains("non-linear record Outer cannot contain linear field mid of type Middle"),
        "{trans_text}"
    );

    let harness_bypass = format!(
        "{header}
// Illegal top-level harness binding.
let leaked = Token {{ id: 5 }};
"
    );
    let harness_err = compile_source(&harness_bypass).unwrap_err();
    let harness_text = harness_err.to_string();
    assert!(!harness_text.contains('`') && !harness_text.contains('*'));
    assert!(
        harness_text.contains(
            "top-level verification harness binding leaked cannot instantiate linear record Token"
        ),
        "{harness_text}"
    );

    for bad_syntax in [
        "// Misplaced linear on function.
linear function demo() {}
",
        "// Misplaced linear on type.
type R = range 0..1;
linear type S = range 0..1;
",
    ] {
        let parse_err = compile_source(bad_syntax).unwrap_err();
        let parse_text = parse_err.to_string();
        assert!(!parse_text.contains('`') && !parse_text.contains('*'));
        assert!(
            parse_text.contains("linear qualifier is supported only on record declarations"),
            "{parse_text}"
        );
    }
}

// Regression test for [F-218-01]: verify that both non-linear and linear source
// record declarations attempting to embed a nested record field fail closed
// with accurate plain-English named-range guidance and zero Markdown backticks,
// while non-linear unknown-range diagnostics remain unchanged.
#[test]
fn linear_source_record_fields_reject_nested_records_with_accurate_plain_english_guidance() {
    let base = r#"// Shared domain and record declarations for [F-218-01] regressions.
type Code = range 0..100;

// Affine record declaration.
record Plain {
    code: Code
}

// Opt-in linear record declaration.
linear record Token {
    id: Code
}
"#;

    // 1. Non-linear record wrapping a linear record fails closed on structural
    // closure and accurately states that source record fields admit only named
    // range types rather than advising an invalid linear record wrapper.
    let non_linear_wrapper = format!(
        "{base}\n// Non-linear wrapper around linear Token.\nrecord Wrapper {{ inner: Token }}\n"
    );
    let FrontendError::Resolve(nl_diags) = compile_source(&non_linear_wrapper).unwrap_err() else {
        panic!("expected Resolve error on non-linear wrapper");
    };
    let rendered_nl = nl_diags[0].render("non_linear.bow", &non_linear_wrapper);
    assert!(!rendered_nl.contains('`') && !rendered_nl.contains('*'));
    assert_eq!(
        nl_diags[0].message,
        "non-linear record Wrapper cannot contain linear field inner of type Token"
    );
    assert_eq!(
        nl_diags[0].required,
        "non-linear records cannot wrap linear types, and Bowfin source record fields currently support only named range types because nested record fields are not yet supported in source"
    );
    assert!(!rendered_nl.contains("declare the enclosing record as linear record"));

    // 2. Linear record wrapping a linear record rejects the nested record field
    // directly in plain English instead of falling through to unknown range type.
    let linear_wrapper = format!(
        "{base}\n// Linear wrapper around linear Token.\nlinear record Wrapper {{ inner: Token }}\n"
    );
    let FrontendError::Resolve(lin_diags) = compile_source(&linear_wrapper).unwrap_err() else {
        panic!("expected Resolve error on linear wrapper");
    };
    let rendered_lin = lin_diags[0].render("linear.bow", &linear_wrapper);
    assert!(!rendered_lin.contains('`') && !rendered_lin.contains('*'));
    assert_eq!(
        lin_diags[0].message,
        "linear record Wrapper field inner cannot have nested record type Token"
    );
    assert_eq!(
        lin_diags[0].required,
        "Bowfin source record fields currently support only named range types; nested record fields are not yet supported in source"
    );
    assert!(!rendered_lin.contains("unknown range type"));

    // 3. Linear record wrapping an affine record or unknown non-range type also
    // emits plain-English diagnostics with zero backticks.
    let linear_affine_wrapper = format!(
        "{base}\n// Linear wrapper around affine Plain.\nlinear record Wrapper {{ inner: Plain }}\n"
    );
    let FrontendError::Resolve(aff_diags) = compile_source(&linear_affine_wrapper).unwrap_err()
    else {
        panic!("expected Resolve error on linear wrapper around affine record");
    };
    let rendered_aff = aff_diags[0].render("linear_affine.bow", &linear_affine_wrapper);
    assert!(!rendered_aff.contains('`') && !rendered_aff.contains('*'));
    assert_eq!(
        aff_diags[0].message,
        "linear record Wrapper field inner cannot have nested record type Plain"
    );

    let linear_unknown_field = format!(
        "{base}\n// Linear record with undeclared field type.\nlinear record Bad {{ field: MissingDomain }}\n"
    );
    let FrontendError::Resolve(unk_diags) = compile_source(&linear_unknown_field).unwrap_err()
    else {
        panic!("expected Resolve error on unknown linear field domain");
    };
    let rendered_unk = unk_diags[0].render("linear_unknown.bow", &linear_unknown_field);
    assert!(!rendered_unk.contains('`') && !rendered_unk.contains('*'));
    assert_eq!(unk_diags[0].message, "unknown range type MissingDomain");
}

// Shared Bowfin header for LSEC Part A static on error compensation tests.
const LSEC_TEST_HEADER: &str = "// Shared domain types and helpers for LSEC Part A (#186b) tests.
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

// Positive LSEC Part A (#186b) regression suite verifying:
// 1. Contextual on error statement parsing leaves on unreserved everywhere else
//    (variables, compound assignments, parameters, record fields, function names).
// 2. Multi-handle LIFO compensation execution order across all 5 failure cuts.
// 3. No premature loan freezing on &mutable bus between arming and consumption (L3).
// 4. Static de-arming on happy-path moves and before fallible consuming calls (L4),
//    with statically pruned per-site LIFO MIR error_target blocks and zero CleanupPlan metadata.
// 5. Loop inner-then-outer LIFO compensation on an inner or return exit edge,
//    conditional/match single-fallthrough arm survival, and named reference retention.
#[test]
fn lsec_on_error_positive_lifo_cuts_loop_scoping_and_identifier_noncollision() {
    use bowfin_compiler::execution::{
        execute, prepare_execution, AdmissionLimits, ExecutionLimits,
    };
    use bowfin_compiler::mir::{Statement, Terminator};

    let source = format!(
        "{LSEC_TEST_HEADER}
// Record with a field named on and functions/variables/parameters named on to
// prove contextual on error parsing introduces zero identifier collisions.
record Switch {{
    on: Step
}}

function on(delta: Step) {{
    let _d = delta;
}}

function check_on_identifiers(flag: bool) -> Step {{
    let mutable on = mk_step(1);
    on = mk_step(2);
    on += 3;
    let mutable sw = Switch {{ on: on }};
    sw.on += 1;
    if flag {{
        return sw.on;
    }}
    return on;
}}

function call_on_statement() -> Step {{
    on(mk_step(4));
    return check_on_identifiers(true);
}}

// Cut 0 (happy path): three armed linear handles, interleaved &mutable bus and
// &bus operations, middle handle committed early, and all remaining handles
// committed with zero compensations invoked.
function cut0_happy_path() -> Result<success: Code, failure: ErrCode> {{
    let mutable bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    let s1 = claim_slot(&mutable bus, true, 1, 1) or return;
    on error abort_checked(&mutable bus, s1, 3);
    ping_bus(&mutable bus);

    let s2 = claim_slot(&mutable bus, true, 2, 2) or return;
    on error abort_checked(&mutable bus, s2, 9);
    let snap = read_bus_pings(&bus);

    // Commit s2 early to de-arm its handler before claiming s3.
    commit_slot(&mutable bus, s2);

    let s3 = claim_slot(&mutable bus, true, 3, 3) or return;
    on error abort_checked(&mutable bus, s3, 0);
    let gate = step_gate(&mutable bus, true, 4) or return;

    commit_slot(&mutable bus, s3);
    commit_slot(&mutable bus, s1);
    if bus.aborted_count == 0 {{ check_lifo_guard(mk_lifo(1)); }} else {{ check_lifo_guard(mk_lifo(1) + mk_lifo(1)); }}
    return Ok(gate + snap + bus.committed_count);
}}

// Cut 1: failure before any linear handle is claimed runs zero compensations.
function cut1_fail_before_claim() -> Result<success: Code, failure: ErrCode> {{
    let mutable bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    let s1 = claim_slot(&mutable bus, false, 1, 1) or return;
    on error abort_checked(&mutable bus, s1, 0);
    commit_slot(&mutable bus, s1);
    return Ok(mk_code(1));
}}

"
    );
    let source_part_a2 = format!(
        "{LSEC_TEST_HEADER}
// Cut 2: two live handles abort in strict LIFO order (s2 first: 0 -> 2, then s1: 2 -> 1).
function cut2_two_handles_lifo() -> Result<success: Code, failure: ErrCode> {{
    let mutable bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    let s1 = claim_slot(&mutable bus, true, 1, 1) or return;
    on error abort_checked(&mutable bus, s1, 2);
    let s2 = claim_slot(&mutable bus, true, 2, 2) or return;
    on error abort_checked(&mutable bus, s2, 0);
    ping_bus(&mutable bus);
    let s3 = claim_slot(&mutable bus, false, 3, 2) or return;
    commit_slot(&mutable bus, s3);
    commit_slot(&mutable bus, s2);
    commit_slot(&mutable bus, s1);
    return Ok(mk_code(2));
}}

// Cut 3: three live handles abort in strict LIFO order (0 -> 3 -> 2 -> 1).
function cut3_three_handles_lifo() -> Result<success: Code, failure: ErrCode> {{
    let mutable bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    let s1 = claim_slot(&mutable bus, true, 1, 1) or return;
    on error abort_checked(&mutable bus, s1, 2);
    let s2 = claim_slot(&mutable bus, true, 2, 2) or return;
    on error abort_checked(&mutable bus, s2, 3);
    let s3 = claim_slot(&mutable bus, true, 3, 3) or return;
    on error abort_checked(&mutable bus, s3, 0);
    let ack = step_gate(&mutable bus, false, 3) or return;
    commit_slot(&mutable bus, s3);
    commit_slot(&mutable bus, s2);
    commit_slot(&mutable bus, s1);
    return Ok(ack);
}}

"
    );
    let source_part_b = format!(
        "{LSEC_TEST_HEADER}
// Cut 4: committing s2 statically de-arms its handler, so a later failure runs
// only s3 then s1 (0 -> 3 -> 1) and skips s2 completely.
function cut4_middle_dearmed_lifo() -> Result<success: Code, failure: ErrCode> {{
    let mutable bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    let s1 = claim_slot(&mutable bus, true, 1, 1) or return;
    on error abort_checked(&mutable bus, s1, 3);
    let s2 = claim_slot(&mutable bus, true, 2, 2) or return;
    on error abort_checked(&mutable bus, s2, 9);
    commit_slot(&mutable bus, s2);
    let s3 = claim_slot(&mutable bus, true, 3, 3) or return;
    on error abort_checked(&mutable bus, s3, 0);
    let ack = step_gate(&mutable bus, false, 4) or return;
    commit_slot(&mutable bus, s3);
    commit_slot(&mutable bus, s1);
    return Ok(ack);
}}

// Cut 5: fallible_commit_slot consumes s2 BEFORE or return evaluates (setting
// bus.last_aborted = 19 and returning Error(5)), so s2 is already de-armed on
// the propagation edge and only s1 aborts (checking expected_prev == 19 -> 1).
function cut5_fallible_consume_dearms_before_propagate() -> Result<success: Code, failure: ErrCode> {{
    let mutable bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    let s1 = claim_slot(&mutable bus, true, 1, 1) or return;
    on error abort_checked(&mutable bus, s1, 19);
    let s2 = claim_slot(&mutable bus, true, 2, 2) or return;
    on error abort_checked(&mutable bus, s2, 0);
    let ack = fallible_commit_slot(&mutable bus, s2, true) or return;
    commit_slot(&mutable bus, s1);
    return Ok(ack);
}}

"
    );
    let source_part_b2 = format!(
        "{LSEC_TEST_HEADER}
// Loop LIFO: outer linear handle armed outside while loop + iteration-local
// linear handle armed inside while loop. Iteration 1 commits its inner handle;
// iteration 2 hits an inner or return failure and runs inner (0 -> 8) then
// outer (8 -> 1) in strict LIFO order.
function loop_inner_then_outer_lifo() -> Result<success: Code, failure: ErrCode> {{
    let mutable bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    let outer = claim_slot(&mutable bus, true, 1, 1) or return;
    on error abort_checked(&mutable bus, outer, 8);
    let mutable iter = mk_step(1);
    while iter <= 2 {{
        let inner = claim_slot(&mutable bus, true, 8, 2) or return;
        on error abort_checked(&mutable bus, inner, 0);
        let allow_step = iter == 1;
        let _gate = step_gate(&mutable bus, allow_step, 6) or return;
        commit_slot(&mutable bus, inner);
        iter += 1;
    }}
    commit_slot(&mutable bus, outer);
    return Ok(mk_code(99));
}}

// Named reference local and moved companion after static de-arming: verify L3/L4
// precision when a named &Bus borrow is captured in on error and when a Plain
// companion is moved AFTER the target linear binding has already been consumed.
function named_ref_and_post_dearm_companion_move() -> Result<success: Code, failure: ErrCode> {{
    let mutable bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    let shared_bus = &bus;
    let s1 = TxSlot {{ id: 1 }};
    on error abort_with_shared_bus(shared_bus, s1);
    abort_plain(s1);

    // Once s1 is consumed and de-armed above, shared_bus loan expires so bus
    // can be mutably borrowed again, and companion can be moved after s2 commits.
    let helper = Plain {{ tag: 5 }};
    let s2 = claim_slot(&mutable bus, true, 2, 2) or return;
    on error abort_with_companion(helper, s2);
    commit_slot(&mutable bus, s2);
    take_plain(helper);
    let ack = step_gate(&mutable bus, true, 7) or return;
    return Ok(ack);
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
    for (src_chunk, cases) in [
        (
            &source,
            &[
                ("call_on_statement", "Step(6)"),
                ("cut0_happy_path", "Ok(Code(16))"),
                ("cut1_fail_before_claim", "Error(ErrCode(1))"),
            ][..],
        ),
        (
            &source_part_a2,
            &[
                ("cut2_two_handles_lifo", "Error(ErrCode(2))"),
                ("cut3_three_handles_lifo", "Error(ErrCode(3))"),
            ][..],
        ),
        (
            &source_part_b,
            &[
                ("cut4_middle_dearmed_lifo", "Error(ErrCode(4))"),
                (
                    "cut5_fallible_consume_dearms_before_propagate",
                    "Error(ErrCode(5))",
                ),
            ][..],
        ),
        (
            &source_part_b2,
            &[
                ("loop_inner_then_outer_lifo", "Error(ErrCode(6))"),
                ("named_ref_and_post_dearm_companion_move", "Ok(Code(10))"),
            ][..],
        ),
    ] {
        let chunk_exec = prepare_execution(src_chunk, limits).expect("prepare LSEC positive chunk");
        for &(entry_name, expected) in cases {
            let id = chunk_exec.entry(entry_name).expect(entry_name);
            let value = execute(&chunk_exec, id, ExecutionLimits::default()).expect(entry_name);
            let rendered = chunk_exec
                .render_result(&value, 4096)
                .expect("render result");
            assert_eq!(rendered, expected, "{entry_name}");
        }
    }

    let exec =
        prepare_execution(&source_part_b, limits).expect("prepare LSEC positive suite part B");
    let program = bowfin_compiler::compile_source(&source_part_b)
        .expect("compile LSEC positive suite part B");
    let mir = bowfin_compiler::mir::lower(&program);

    // Directly inspect lowered MIR for cut4_middle_dearmed_lifo to verify
    // statically pruned per-site LIFO error_target CallNoValue counts:
    // Propagate #0 (claim s1): 0 active compensations.
    // Propagate #1 (claim s2): 1 active compensation (s1).
    // Propagate #2 (claim s3, after s2 was committed & de-armed): 1 active compensation (s1).
    // Propagate #3 (step_gate, with s3 and s1 active): 2 active compensations (s3 then s1).
    let cut4_fn_id = exec.entry("cut4_middle_dearmed_lifo").unwrap();
    let cut4_mir = mir
        .functions()
        .iter()
        .find(|f| f.function() == cut4_fn_id)
        .unwrap();
    let error_block_call_counts: Vec<usize> = cut4_mir
        .blocks()
        .filter_map(|(_, block)| match block.terminator() {
            Terminator::Propagate { error_target, .. } => {
                let err_bb = cut4_mir.block(*error_target);
                assert!(err_bb
                    .statements()
                    .iter()
                    .all(|s| matches!(s, Statement::CallNoValue { .. })));
                Some(err_bb.statements().len())
            }
            _ => None,
        })
        .collect();
    assert_eq!(error_block_call_counts, vec![0, 1, 1, 2]);
}

// Negative LSEC Part A (#186b) regression suite covering L1 happy-path drops,
// syntax restrictions, L2 callable signature/linearity rules, and effect admission.
// Every rendered diagnostic must be plain English with zero Markdown formatting.
#[test]
fn lsec_on_error_rejects_happy_path_drops_l2_call_violations_and_effect_gaps() {
    use bowfin_compiler::{compile_source, FrontendError};

    // 1. Parse-level rejections for malformed on error syntax.
    let parse_cases: &[(&str, &str, &str)] = &[
        (
            "capitalized_error_token",
            "function bad(s: TxSlot) { on Error abort_plain(s); }",
            "on error compensation requires lowercase on error followed by a direct function call",
        ),
        (
            "non_call_expression_after_on_error",
            "function bad(s: TxSlot) { on error s; }",
            "on error compensation requires a direct function call statement",
        ),
        (
            "nested_or_return_on_compensation_call",
            "function bad(s: TxSlot) { on error abort_plain(s) or return; }",
            "on error compensation calls must be infallible no-value calls and cannot use or return",
        ),
        (
            "trailing_binary_operator_after_compensation_call",
            "function bad(s: TxSlot) { on error abort_plain(s) + 1; }",
            "on error compensation requires a standalone direct function call followed by a semicolon",
        ),
    ];

    for &(label, snippet, expected) in parse_cases {
        let src = format!("{LSEC_TEST_HEADER}\n{snippet}\n");
        let err = compile_source(&src).expect_err(label);
        let text = err.to_string();
        assert!(
            !text.contains('\x60') && !text.contains('*'),
            "{label}: unexpected Markdown formatting in {text}"
        );
        assert!(
            matches!(err, FrontendError::Parse(_)),
            "{label}: expected Parse error, got {text}"
        );
        assert!(
            text.contains(expected),
            "{label}: expected '{expected}' in '{text}'"
        );
    }

    // 2. L1 happy-path drops despite an armed on error handler: normal fallthrough,
    // explicit return, loop break, loop continue, and loop body end all still fail closed.
    let happy_drop_cases: &[(&str, &str, &str)] = &[
        (
            "armed_linear_dropped_on_fallthrough",
            "function bad() {
    let s = TxSlot { id: 1 };
    on error abort_plain(s);
}",
            "unconsumed linear binding s of type TxSlot at function fallthrough",
        ),
        (
            "armed_linear_dropped_on_explicit_ok_return",
            "function bad() -> Result<success: Code, failure: ErrCode> {
    let s = TxSlot { id: 1 };
    on error abort_plain(s);
    return Ok(mk_code(0));
}",
            "unconsumed linear binding s of type TxSlot at return",
        ),
        (
            "armed_linear_dropped_on_explicit_error_return",
            "function bad() -> Result<success: Code, failure: ErrCode> {
    let s = TxSlot { id: 1 };
    on error abort_plain(s);
    return Error(mk_err(1));
}",
            "unconsumed linear binding s of type TxSlot at return",
        ),
        (
            "armed_loop_local_dropped_on_break",
            "function bad(flag: bool) {
    while flag {
        let s = TxSlot { id: 1 };
        on error abort_plain(s);
        break;
    }
}",
            "unconsumed linear binding s of type TxSlot at loop break",
        ),
        (
            "armed_loop_local_dropped_on_continue",
            "function bad(flag: bool) {
    while flag {
        let s = TxSlot { id: 1 };
        on error abort_plain(s);
        continue;
    }
}",
            "continue backedge rejected: unconsumed linear binding s of type TxSlot at loop continue",
        ),
    ];

    for &(label, snippet, expected) in happy_drop_cases {
        let src = format!("{LSEC_TEST_HEADER}\n{snippet}\n");
        let err = compile_source(&src).expect_err(label);
        let text = err.to_string();
        assert!(
            !text.contains('\x60') && !text.contains('*'),
            "{label}: unexpected Markdown formatting in {text}"
        );
        assert!(
            text.contains(expected),
            "{label}: expected '{expected}' in '{text}'"
        );
    }

    // 3. L2 signature and linearity violations on the compensation call.
    let type_cases: &[(&str, &str, &str)] = &[
        (
            "fallible_result_returning_compensation",
            "function try_abort(s: TxSlot) -> Result<success: Code, failure: ErrCode> {
    let TxSlot { id: _id } = s;
    return Ok(mk_code(0));
}
function bad() -> Result<success: Code, failure: ErrCode> {
    let s = TxSlot { id: 1 };
    on error try_abort(s);
    abort_plain(s);
    return Ok(mk_code(1));
}",
            "on error compensation function try_abort must return no value",
        ),
        (
            "copy_value_returning_compensation",
            "function code_abort(s: TxSlot) -> Step {
    let TxSlot { id: out } = s;
    return out;
}
function bad() {
    let s = TxSlot { id: 1 };
    on error code_abort(s);
    abort_plain(s);
}",
            "on error compensation function code_abort must return no value",
        ),
        (
            "linear_returning_compensation",
            "function bounce(s: TxSlot) -> TxSlot {
    return s;
}
function bad() {
    let s = TxSlot { id: 1 };
    on error bounce(s);
    abort_plain(s);
}",
            "on error compensation function bounce must return no value",
        ),
        (
            "borrows_linear_instead_of_consuming_by_value",
            "function peek_only(s: &TxSlot) {
    let _id = s.id;
}
function bad() {
    let s = TxSlot { id: 1 };
    on error peek_only(&s);
    abort_plain(s);
}",
            "on error compensation call peek_only borrows linear binding s instead of consuming it by value",
        ),
        (
            "non_linear_target_binding",
            "function bad() {
    let p = Plain { tag: 1 };
    on error take_plain(p);
}",
            "cannot arm on error for non-linear binding p of type record Plain in call to take_plain",
        ),
        (
            "zero_linear_parameters",
            "function noop() {}
function bad() {
    let s = TxSlot { id: 1 };
    on error noop();
    abort_plain(s);
}",
            "on error compensation call noop must consume exactly one live linear binding by value, found zero linear parameters",
        ),
        (
            "two_linear_parameters_in_one_compensation",
            "function abort_two(a: TxSlot, b: TxSlot) {
    abort_plain(a);
    abort_plain(b);
}
function bad() {
    let a = TxSlot { id: 1 };
    let b = TxSlot { id: 2 };
    on error abort_two(a, b);
    abort_plain(b);
    abort_plain(a);
}",
            "on error compensation call abort_two must consume exactly one live linear binding by value, found 2",
        ),
        (
            "fresh_constructed_linear_target_instead_of_live_binding",
            "function bad() {
    on error abort_plain(TxSlot { id: 1 });
}",
            "on error compensation must pass an existing live linear local or parameter directly by name",
        ),
        (
            "companion_argument_secretly_consumes_second_linear_binding",
            "function consume_to_step(s: TxSlot) -> Step {
    let TxSlot { id } = s;
    return id;
}
function abort_with_step(extra: Step, target: TxSlot) {
    let TxSlot { id } = target;
    let _sum = extra + id;
}
function bad() {
    let s1 = TxSlot { id: 1 };
    let s2 = TxSlot { id: 2 };
    on error abort_with_step(consume_to_step(s1), s2);
    abort_plain(s2);
    abort_plain(s1);
}",
            "on error compensation companion arguments cannot construct or consume additional linear values",
        ),
        (
            "fallible_result_subexpression_inside_companion_argument",
            "function swallow(r: Result<success: Code, failure: ErrCode>, s: TxSlot) {
    match r {
        Ok(_c) => {}
        Error(_e) => {}
    }
    abort_plain(s);
}
function mk_res() -> Result<success: Code, failure: ErrCode> {
    return Ok(mk_code(1));
}
function bad() {
    let s = TxSlot { id: 1 };
    on error swallow(mk_res(), s);
    abort_plain(s);
}",
            "on error compensation arguments must be infallible and cannot produce Result values",
        ),
    ];

    for &(label, snippet, expected) in type_cases {
        let src = format!("{LSEC_TEST_HEADER}\n{snippet}\n");
        let err = compile_source(&src).expect_err(label);
        let text = err.to_string();
        assert!(
            !text.contains('\x60') && !text.contains('*'),
            "{label}: unexpected Markdown formatting in {text}"
        );
        assert!(
            matches!(err, FrontendError::Type(_)),
            "{label}: expected Types error, got {text}"
        );
        assert!(
            text.contains(expected),
            "{label}: expected '{expected}' in '{text}'"
        );
    }

    // 4. L2 declared effect checking: an on error callee declaring effects io
    // fails closed when the enclosing function omits effects io, and compiles
    // cleanly once the enclosing function declares effects io.
    let missing_effect_src = format!(
        "{LSEC_TEST_HEADER}
function abort_io(s: TxSlot) effects io {{
    abort_plain(s);
}}
function caller_without_io() -> Result<success: Code, failure: ErrCode> {{
    let mutable bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    on error abort_io(s);
    let ack = step_gate(&mutable bus, true, 2) or return;
    commit_slot(&mutable bus, s);
    return Ok(ack);
}}
"
    );
    let effect_err = compile_source(&missing_effect_src).expect_err("missing effects io");
    assert!(matches!(effect_err, FrontendError::Effects(_)));
    assert!(effect_err.to_string().contains("unadmitted effect"));

    let admitted_effect_src = missing_effect_src.replace(
        "function caller_without_io() -> Result<success: Code, failure: ErrCode>",
        "function caller_with_io() -> Result<success: Code, failure: ErrCode> effects io",
    );
    compile_source(&admitted_effect_src).expect("admitted effects io on enclosing caller");
}

// Negative LSEC Part A (#186b) ownership regression suite covering duplicate
// arming, already-moved target bindings, partially unarmed multi-handle or return,
// moved or borrowed companion arguments unavailable at an or return exit edge,
// conditional/match branch disagreement, block-local capture escape, and loop
// arming on pre-existing outer linear bindings.
#[test]
fn lsec_on_error_rejects_exit_edge_loan_and_move_conflicts_duplicates_and_branch_mismatches() {
    use bowfin_compiler::{compile_source, FrontendError};

    let ownership_cases: &[(&str, &str, &str, &str)] = &[
        (
            "arm_after_target_already_moved",
            "function bad() {
    let s = TxSlot { id: 1 };
    abort_plain(s);
    on error abort_plain(s);
}",
            "cannot arm on error compensation for linear binding s of type TxSlot: value has already been moved",
            "linear binding s was moved at line",
        ),
        (
            "duplicate_on_error_on_same_binding",
            "function bad() {
    let s = TxSlot { id: 1 };
    on error abort_plain(s);
    on error abort_plain(s);
    abort_plain(s);
}",
            "duplicate on error compensation for linear binding s of type TxSlot",
            "on error compensation for s was already armed at line",
        ),
        (
            "partially_unarmed_multi_handle_or_return",
            "function bad() -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s1 = claim_slot(&mutable bus, true, 1, 1) or return;
    on error abort_checked(&mutable bus, s1, 0);
    let s2 = claim_slot(&mutable bus, true, 2, 2) or return;
    let ack = step_gate(&mutable bus, true, 3) or return;
    commit_slot(&mutable bus, s2);
    commit_slot(&mutable bus, s1);
    return Ok(ack);
}",
            "unconsumed linear binding s2 of type TxSlot across or return error propagation",
            "linear binding s2 of type TxSlot was introduced at line",
        ),
        (
            "moved_companion_unavailable_at_or_return_exit_edge",
            "function bad() -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let helper = Plain { tag: 4 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    on error abort_with_companion(helper, s);
    take_plain(helper);
    let ack = step_gate(&mutable bus, true, 2) or return;
    commit_slot(&mutable bus, s);
    return Ok(ack);
}",
            "active on error compensation for s cannot execute across or return: use of moved value helper",
            "on error compensation for s was armed at line",
        ),
        (
            "shared_borrow_held_across_or_return_blocks_mutable_compensation",
            "function fallible_pure(allow: bool) -> Result<success: Code, failure: ErrCode> {
    if allow {
        return Ok(mk_code(1));
    }
    return Error(mk_err(2));
}
function bad() -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    on error abort_checked(&mutable bus, s, 0);
    let view = &bus;
    let ack = fallible_pure(true) or return;
    let seen = view.pings;
    commit_slot(&mutable bus, s);
    return Ok(ack + seen);
}",
            "active on error compensation for s cannot execute across or return: cannot create exclusive borrow of bus while shared borrow is active",
            "on error compensation for s was armed at line",
        ),
        (
            "conditional_arms_disagree_on_armed_compensation",
            "function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    if flag {
        on error abort_checked(&mutable bus, s, 0);
    } else {
        ping_bus(&mutable bus);
    }
    commit_slot(&mutable bus, s);
    return Ok(mk_code(1));
}",
            "conditional branches disagree on armed on error compensations at branch join",
            "leaves on error compensation armed for s at line",
        ),
        (
            "match_arms_disagree_on_armed_compensation",
            "function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    let probe = step_gate(&mutable bus, flag, 2);
    match probe {
        Ok(_c) => {
            on error abort_checked(&mutable bus, s, 0);
        }
        Error(_e) => {}
    }
    commit_slot(&mutable bus, s);
    return Ok(mk_code(1));
}",
            "conditional branches disagree on armed on error compensations at branch join",
            "leaves on error compensation armed for s at line",
        ),
        (
            "surviving_branch_compensation_captures_block_local_binding",
            "function abort_with_step_val(step_val: Step, s: TxSlot) {
    let TxSlot { id } = s;
    let _v = step_val + id;
}
function bad(flag: bool) -> Result<success: Code, failure: ErrCode> {
    let mutable bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s = claim_slot(&mutable bus, true, 1, 1) or return;
    if flag {
        abort_plain(s);
        return Error(mk_err(1));
    } else {
        let local_step = mk_step(7);
        on error abort_with_step_val(local_step, s);
    }
    let ack = step_gate(&mutable bus, true, 2) or return;
    commit_slot(&mutable bus, s);
    return Ok(ack);
}",
            "on error compensation for outer linear binding s captures block-local value local_step that goes out of scope at block exit",
            "on error compensation for s was armed at line",
        ),
        (
            "while_loop_arms_on_error_for_pre_existing_outer_linear_binding",
            "function bad(flag: bool) {
    let outer = TxSlot { id: 1 };
    while flag {
        on error abort_plain(outer);
        break;
    }
    abort_plain(outer);
}",
            "cannot arm on error inside a while loop for pre-existing outer linear binding outer of type TxSlot",
            "linear binding outer was introduced before the loop at line",
        ),
    ];

    for &(label, snippet, expected_msg, expected_known) in ownership_cases {
        let src = format!("{LSEC_TEST_HEADER}\n{snippet}\n");
        let err = compile_source(&src).expect_err(label);
        let rendered = err.to_string();
        assert!(
            !rendered.contains('\x60') && !rendered.contains('*'),
            "{label}: diagnostic contains Markdown formatting: {rendered}"
        );
        let FrontendError::Ownership(diags) = err else {
            panic!("{label}: expected Ownership error, got {rendered}");
        };
        assert_eq!(diags.len(), 1, "{label}");
        let diag = &diags[0];
        assert!(
            diag.message.contains(expected_msg),
            "{label}: expected '{expected_msg}', got '{}'",
            diag.message
        );
        if label != "borrowed_companion_conflicted_across_or_return_exit_edge" {
            assert!(
                diag.known.iter().any(|note| note.contains(expected_known)),
                "{label}: expected known note '{expected_known}', got {:?}",
                diag.known
            );
        }
    }
}

// Verify explicit record destructuring (both field: local and shorthand field
// bindings, with optional mutable field bindings and IfValue RHS expressions)
// discharges linear obligations, statically de-arms on error compensations, and
// rejects malformed, non-exhaustive, duplicate, borrowed, or already-moved patterns
// with plain-English zero-backtick diagnostics.
#[test]
fn explicit_record_destructuring_discharges_linear_custody_and_enforces_field_and_ownership_rules()
{
    use bowfin_compiler::execution::{
        execute, prepare_execution, AdmissionLimits, ExecutionLimits,
    };
    use bowfin_compiler::{compile_source, FrontendError};

    let positive_src = "// Positive record destructuring fixture for ordinary and linear records.
type Amount = range 0..500;
type Step = range 0..20 of Amount;
type ErrCode = range 1..9;

record PlainPair {
    left: Amount,
    right: Step
}

linear record LinearPair {
    amount: Amount,
    hops: Step
}

function abort_pair(pair: LinearPair) {
    let LinearPair { amount: _a, hops: _h } = pair;
}

function mk_amt(a: Amount) -> Amount { return a; }
function mk_err(e: ErrCode) -> ErrCode { return e; }
function fallible_gate(allow: bool) -> Result<success: Amount, failure: ErrCode> {
    if allow {
        return Ok(mk_amt(10));
    }
    return Error(mk_err(3));
}

function run_destructure_demo(choose_first: bool) -> Result<success: Amount, failure: ErrCode> {
    let plain = PlainPair { left: 20, right: 4 };
    let PlainPair { left, right: mutable r } = plain;
    r += 2;

    // Destructure a linear binding that had an armed on error handler; unpacking
    // statically discharges linear custody and de-arms abort_pair before fallible_gate.
    let first = LinearPair { amount: 30, hops: 5 };
    on error abort_pair(first);
    let LinearPair { mutable amount, hops } = first;
    amount = amount + hops;

    // Destructure an IfValue conditional record initializer directly.
    let LinearPair { amount: chosen_amt, hops: chosen_hops } = if choose_first {
        LinearPair { amount: 40, hops: 3 }
    } else {
        LinearPair { amount: 50, hops: 1 }
    };

    let gate = fallible_gate(true) or return;
    return Ok(left + r + amount + chosen_amt + chosen_hops + gate);
}

function entry_destructure() -> Result<success: Amount, failure: ErrCode> {
    return run_destructure_demo(true);
}
";
    let exec = prepare_execution(positive_src, AdmissionLimits::default())
        .expect("prepare record destructuring demo under default 128 MiB admission limits");
    let entry = exec.entry("entry_destructure").unwrap();
    let out = execute(&exec, entry, ExecutionLimits::default()).unwrap();
    assert_eq!(exec.render_result(&out, 1024).unwrap(), "Ok(Amount(114))");

    // Negative destructuring cases: zero backticks and zero asterisks across all phases.
    let negative_cases: &[(&str, &str, &str)] = &[
        (
            "outer_let_mutable_before_record_pattern",
            "type V = range 0..10; linear record S { x: V } function bad(s: S) { let mutable S { x } = s; }",
            "record destructuring places mutable on individual field bindings",
        ),
        (
            "empty_field_list",
            "type V = range 0..10; linear record S { x: V } function bad(s: S) { let S {} = s; }",
            "record destructuring requires at least one named field binding",
        ),
        (
            "destructuring_combined_with_or_return",
            "type V = range 0..10; linear record S { x: V } function bad(r: Result<success: S, failure: V>) -> Result<success: V, failure: V> { let S { x } = r or return; return Ok(x); }",
            "record destructuring cannot combine directly with or return",
        ),
        (
            "unknown_record_type",
            "type V = range 0..10; function bad(v: V) { let Ghost { x } = v; }",
            "unknown record type Ghost in record destructuring",
        ),
        (
            "unknown_field_name",
            "type V = range 0..10; linear record S { x: V } function bad(s: S) { let S { y } = s; }",
            "unknown field y for record S",
        ),
        (
            "duplicate_field_in_pattern",
            "type V = range 0..10; linear record S { x: V } function bad(s: S) { let S { x: a, x: b } = s; }",
            "duplicate destructured field x for record S",
        ),
        (
            "missing_declared_field",
            "type V = range 0..10; linear record S { x: V, y: V } function bad(s: S) { let S { x } = s; }",
            "missing fields in record destructuring of S: y",
        ),
        (
            "duplicate_bound_local_names",
            "type V = range 0..10; linear record S { x: V, y: V } function bad(s: S) { let S { x: same, y: same } = s; }",
            "duplicate declaration same",
        ),
        (
            "rhs_type_mismatch",
            "type V = range 0..10; linear record S { x: V } linear record Other { x: V } function bad(o: Other) { let S { x } = o; }",
            "record destructuring pattern for S cannot unpack expression of type record Other",
        ),
        (
            "use_after_destructure_move",
            "type V = range 0..10; linear record S { x: V } function bad(s: S) -> V { let S { x } = s; let S { x: y } = s; return x + y; }",
            "use of moved value",
        ),
        (
            "destructure_while_borrowed",
            "type V = range 0..10; linear record S { x: V } function bad(s: S) -> V { let r = &s; let S { x } = s; return x + r.x; }",
            "while it is shared-borrowed",
        ),
    ];

    for &(label, src, expected) in negative_cases {
        let err = compile_source(src).expect_err(label);
        let text = err.to_string();
        assert!(
            !text.contains('\x60') && !text.contains('*'),
            "{label}: unexpected Markdown formatting in {text}"
        );
        assert!(
            text.contains(expected),
            "{label}: expected '{expected}' in '{text}'"
        );
        if label == "use_after_destructure_move" {
            let FrontendError::Ownership(diags) = &err else {
                panic!("expected Ownership diagnostic for use_after_destructure_move");
            };
            assert!(
                diags[0]
                    .known
                    .iter()
                    .any(|k| k.contains("by record destructuring of S")),
                "expected destructuring provenance in {:?}",
                diags[0].known
            );
            assert!(!diags[0].known.iter().any(|k| k.contains("_destructure")));
        }
        let _ = matches!(
            err,
            FrontendError::Parse(_)
                | FrontendError::Resolve(_)
                | FrontendError::Type(_)
                | FrontendError::Ownership(_)
        );
    }
}

// Focused regression suite for [F-225-01] verifying that Checker::arm_on_error
// validates intrinsic mutability, unmoved companion availability, and intra-call
// argument ownership/borrowing on an isolated empty-loan fork at arming time
// (even when the target linear binding is immediately consumed and statically
// de-armed before any subsequent or return), while preserving L3 so unrelated
// transient straight-line &mutable borrows that expire before or return still
// compile and execute cleanly.
#[test]
fn lsec_on_error_validates_arming_time_mutability_moves_and_intra_call_aliasing_without_freezing_l3_borrows(
) {
    use bowfin_compiler::execution::{
        execute, prepare_execution, AdmissionLimits, ExecutionLimits,
    };
    use bowfin_compiler::{compile_source, FrontendError};

    let helper_defs = "
function abort_aliased_bus(a: &mutable Bus, b: &Bus, slot: TxSlot) {
    let TxSlot { id } = slot;
    a.last_aborted = id + b.last_aborted;
}

function abort_aliased_bus_rev(b: &Bus, a: &mutable Bus, slot: TxSlot) {
    let TxSlot { id } = slot;
    a.last_aborted = id + b.last_aborted;
}

function abort_double_mut_bus(a: &mutable Bus, b: &mutable Bus, slot: TxSlot) {
    let TxSlot { id } = slot;
    a.last_aborted = id;
    b.aborted_count += 1;
}

function abort_mut_and_step(a: &mutable Bus, extra: Step, slot: TxSlot) {
    let TxSlot { id } = slot;
    a.last_aborted = id + extra;
}

function abort_mut_and_owned_bus(a: &mutable Bus, owned: Bus, slot: TxSlot) {
    let TxSlot { id } = slot;
    let Bus { last_aborted, aborted_count: _ac, committed_count: _cc, pings: _p } = owned;
    a.last_aborted = id + last_aborted;
}

function abort_double_plain(p1: Plain, p2: Plain, slot: TxSlot) {
    take_plain(p1);
    take_plain(p2);
    abort_plain(slot);
}

function abort_borrowed_plain(p: &Plain, slot: TxSlot) {
    let TxSlot { id } = slot;
    let _sum = p.tag + id;
}
";

    let negative_cases: &[(&str, &str, &str)] = &[
        (
            "mutable_borrow_of_immutable_parameter_before_fallible_commit",
            "function bad(immutable_bus: Bus) -> Result<success: Code, failure: ErrCode> {
    let mutable work_bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s1 = TxSlot { id: 1 };
    on error abort_checked(&mutable immutable_bus, s1, 0);
    let c1 = fallible_commit_slot(&mutable work_bus, s1, false) or return;
    return Ok(c1);
}",
            "invalid on error compensation for s1: cannot mutably borrow immutable value immutable_bus",
        ),
        (
            "mutable_borrow_of_immutable_local_before_direct_consume",
            "function bad() {
    let immutable_local = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let mutable work_bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s1 = TxSlot { id: 1 };
    on error abort_checked(&mutable immutable_local, s1, 0);
    commit_slot(&mutable work_bus, s1);
}",
            "invalid on error compensation for s1: cannot mutably borrow immutable value immutable_local",
        ),
        (
            "already_moved_companion_local_before_fallible_commit",
            "function bad() -> Result<success: Code, failure: ErrCode> {
    let mutable work_bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let moved_helper = Plain { tag: 5 };
    take_plain(moved_helper);
    let s2 = TxSlot { id: 2 };
    on error abort_with_companion(moved_helper, s2);
    let c2 = fallible_commit_slot(&mutable work_bus, s2, false) or return;
    return Ok(c2);
}",
            "invalid on error compensation for s2: use of moved value moved_helper",
        ),
        (
            "already_moved_companion_parameter_borrowed_before_direct_consume",
            "function bad(moved_param: Plain) {
    take_plain(moved_param);
    let s2 = TxSlot { id: 2 };
    on error abort_borrowed_plain(&moved_param, s2);
    abort_plain(s2);
}",
            "invalid on error compensation for s2: use of moved value moved_param",
        ),
        (
            "intra_call_mut_and_shared_borrow_conflict_before_fallible_commit",
            "function bad() -> Result<success: Code, failure: ErrCode> {
    let mutable work_bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s3 = TxSlot { id: 3 };
    on error abort_aliased_bus(&mutable work_bus, &work_bus, s3);
    let c3 = fallible_commit_slot(&mutable work_bus, s3, false) or return;
    return Ok(c3);
}",
            "invalid on error compensation for s3: cannot create shared borrow of work_bus while exclusive borrow is active",
        ),
        (
            "intra_call_shared_then_mut_borrow_conflict_before_direct_consume",
            "function bad() {
    let mutable work_bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s3 = TxSlot { id: 3 };
    on error abort_aliased_bus_rev(&work_bus, &mutable work_bus, s3);
    commit_slot(&mutable work_bus, s3);
}",
            "invalid on error compensation for s3: cannot create exclusive borrow of work_bus while shared borrow is active",
        ),
        (
            "intra_call_named_shared_handle_and_mut_borrow_conflict",
            "function bad() -> Result<success: Code, failure: ErrCode> {
    let mutable work_bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let shared_view = &work_bus;
    let s3 = TxSlot { id: 3 };
    on error abort_aliased_bus(&mutable work_bus, shared_view, s3);
    let c3 = fallible_commit_slot(&mutable work_bus, s3, false) or return;
    return Ok(c3);
}",
            "invalid on error compensation for s3: cannot create exclusive borrow of work_bus while shared borrow is active",
        ),
        (
            "intra_call_double_mut_borrow_conflict_before_fallible_commit",
            "function bad() -> Result<success: Code, failure: ErrCode> {
    let mutable work_bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s3 = TxSlot { id: 3 };
    on error abort_double_mut_bus(&mutable work_bus, &mutable work_bus, s3);
    let c3 = fallible_commit_slot(&mutable work_bus, s3, false) or return;
    return Ok(c3);
}",
            "invalid on error compensation for s3: cannot create a second exclusive borrow of work_bus",
        ),
        (
            "intra_call_mut_borrow_and_copy_field_read_conflict",
            "function bad() -> Result<success: Code, failure: ErrCode> {
    let mutable work_bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s3 = TxSlot { id: 3 };
    on error abort_mut_and_step(&mutable work_bus, work_bus.pings, s3);
    let c3 = fallible_commit_slot(&mutable work_bus, s3, false) or return;
    return Ok(c3);
}",
            "invalid on error compensation for s3: cannot read field of work_bus while it is exclusively borrowed",
        ),
        (
            "intra_call_mut_borrow_and_whole_value_move_conflict",
            "function bad() {
    let mutable work_bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let s3 = TxSlot { id: 3 };
    on error abort_mut_and_owned_bus(&mutable work_bus, work_bus, s3);
    abort_plain(s3);
}",
            "invalid on error compensation for s3: cannot use work_bus while it is exclusively borrowed",
        ),
        (
            "intra_call_double_move_of_companion_before_fallible_commit",
            "function bad() -> Result<success: Code, failure: ErrCode> {
    let mutable work_bus = Bus { last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 };
    let p = Plain { tag: 4 };
    let s4 = TxSlot { id: 4 };
    on error abort_double_plain(p, p, s4);
    let c4 = fallible_commit_slot(&mutable work_bus, s4, false) or return;
    return Ok(c4);
}",
            "invalid on error compensation for s4: use of moved value p",
        ),
    ];

    for &(label, snippet, expected_msg) in negative_cases {
        let src = format!(
            "{LSEC_TEST_HEADER}
{helper_defs}
{snippet}
"
        );
        let err = compile_source(&src).expect_err(label);
        let rendered = err.to_string();
        assert!(
            !rendered.contains('\x60') && !rendered.contains('*'),
            "{label}: diagnostic contains Markdown formatting: {rendered}"
        );
        let FrontendError::Ownership(diags) = err else {
            panic!("{label}: expected Ownership error, got {rendered}");
        };
        assert_eq!(diags.len(), 1, "{label}");
        assert!(
            diags[0].message.contains(expected_msg),
            "{label}: expected '{expected_msg}', got '{}'",
            diags[0].message
        );
    }

    // Positive L3 control: a pre-existing transient straight-line &mutable borrow
    // live across the on error arming site, mutated through after on error, and
    // expired before any subsequent or return must still compile and execute
    // cleanly on both happy-path de-arming and error-path compensation edges.
    let positive_l3_src = format!(
        "{LSEC_TEST_HEADER}
function transient_mut_borrow_dearmed_happy() -> Result<success: Code, failure: ErrCode> {{
    let mutable work_bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    let transient = &mutable work_bus;
    let s = TxSlot {{ id: 1 }};
    on error abort_checked(&mutable work_bus, s, 0);
    transient.pings = 6;
    let post_arm_transient = &mutable work_bus;
    post_arm_transient.pings += 1;
    let c = fallible_commit_slot(&mutable work_bus, s, false) or return;
    return Ok(c + work_bus.pings);
}}

function transient_mut_borrow_expired_before_propagating_err() -> Result<success: Code, failure: ErrCode> {{
    let mutable work_bus = Bus {{ last_aborted: 0, aborted_count: 0, committed_count: 0, pings: 0 }};
    let transient = &mutable work_bus;
    let s = TxSlot {{ id: 2 }};
    on error abort_checked(&mutable work_bus, s, 4);
    transient.last_aborted = 4;
    let ack = step_gate(&mutable work_bus, false, 8) or return;
    commit_slot(&mutable work_bus, s);
    return Ok(ack);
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
    let exec = prepare_execution(&positive_l3_src, limits)
        .expect("prepare positive L3 transient mutable borrow fixture");
    for (entry_name, expected) in [
        ("transient_mut_borrow_dearmed_happy", "Ok(Code(49))"),
        (
            "transient_mut_borrow_expired_before_propagating_err",
            "Error(ErrCode(8))",
        ),
    ] {
        let id = exec.entry(entry_name).expect(entry_name);
        let value = execute(&exec, id, ExecutionLimits::default()).expect(entry_name);
        let rendered = exec.render_result(&value, 4096).expect("render result");
        assert_eq!(rendered, expected, "{entry_name}");
    }
}
