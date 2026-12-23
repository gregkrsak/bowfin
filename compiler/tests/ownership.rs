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
    assert_eq!(diagnostic.message, "use of moved value `ticket`");
    assert_eq!(&text[diagnostic.span.start..diagnostic.span.end], "ticket");
    assert_eq!(diagnostic.span.line, 4);
    assert_eq!(diagnostic.known.len(), 1);
    assert!(diagnostic.known[0].contains("into local `next` at line 3, column 16"));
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
    assert!(diagnostic.known[0].contains("into local `first`"));
}

#[test]
fn local_cannot_be_reused_after_transfer_to_another_local() {
    let diagnostic = moved("fn bad(ticket: Ticket) -> Ticket { let first = ticket; let second = first; return first; }");
    assert_eq!(diagnostic.message, "use of moved value `first`");
    assert!(diagnostic.known[0].contains("into local `second`"));
}

#[test]
fn record_arguments_are_consumed_even_when_the_result_is_copy() {
    let diagnostic = moved(&format!("{INSPECT} fn bad(ticket: Ticket) -> bool {{ let first = inspect(ticket); let second = inspect(ticket); return first; }}"));
    assert_eq!(diagnostic.message, "use of moved value `ticket`");
    assert!(diagnostic.known[0].contains("into by-value parameter `ticket`"));
    let diagnostic = moved(&format!("{INSPECT} fn bad(ticket: Ticket) -> Ticket {{ let first = ticket; let predecessor_result = inspect(first); return first; }}"));
    assert_eq!(diagnostic.message, "use of moved value `first`");
    compile(&format!("{INSPECT} fn once(ticket: Ticket) -> bool {{ let predecessor_result = inspect(ticket); return predecessor_result; }}"));
}

#[test]
fn call_result_can_be_bound_transferred_or_returned_directly() {
    compile(&format!("{IDENTITY} fn bound(ticket: Ticket) -> Ticket {{ let next = identity(ticket); return next; }} fn direct(ticket: Ticket) -> Ticket {{ return identity(ticket); }} fn chained(ticket: Ticket) -> Ticket {{ let first = identity(ticket); let second = first; return identity(second); }}"));
    assert_eq!(moved(&format!("{IDENTITY} fn bad(ticket: Ticket) -> Ticket {{ let next = identity(ticket); return ticket; }}")).message, "use of moved value `ticket`");
    assert_eq!(moved(&format!("{IDENTITY} fn bad(ticket: Ticket) -> Ticket {{ let first = identity(ticket); let second = identity(first); return first; }}")).message, "use of moved value `first`");
}

#[test]
fn nested_calls_transfer_temporary_results_without_extra_places() {
    compile(&format!("{IDENTITY} fn outer(ticket: Ticket) -> Ticket {{ return identity(identity(identity(ticket))); }}"));
    let diagnostic = moved(&format!("{IDENTITY} fn bad(ticket: Ticket) -> Ticket {{ let first = identity(identity(ticket)); return ticket; }}"));
    assert!(diagnostic.known[0].contains("into by-value parameter `ticket`"));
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
    assert!(diagnostic.known[0].contains("into by-value parameter `first`"));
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
    assert_eq!(error.message, "use of moved value `ticket`");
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
        .contains("use of moved value `ticket`"));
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
