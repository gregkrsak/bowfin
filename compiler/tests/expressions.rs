use bowfin_compiler::{
    ast, compile_source, hir, parse_source, verify::verify_report, FrontendError,
};

const REQUIRES: &str = "amount <= battery.charge";
const ENSURES: &str = "battery.charge == old(battery.charge) - amount";
fn source(requires: &str, ensures: &str, body: &str) -> String {
    format!("type Percent = range 0..100;\nrecord Battery {{ charge: Percent }}\nverified fn consume(battery: &mut Battery, amount: Percent)\nrequires {requires}\nensures {ensures}\n{{ {body} }}")
}
fn ast_binary(expression: &ast::Expr, expected: ast::BinaryOp) -> (&ast::Expr, &ast::Expr) {
    let ast::ExprKind::Binary { op, left, right } = &expression.kind else {
        panic!("expected binary expression")
    };
    assert_eq!(*op, expected);
    (left, right)
}
fn type_error(source: &str, fragment: &str) {
    let Err(FrontendError::Type(errors)) = compile_source(source) else {
        panic!("expected type error: {source}")
    };
    assert!(
        errors.iter().any(|error| error.message.contains(fragment)),
        "{errors:?}"
    );
    for error in errors {
        let rendered = error.render("expression.bow", source);
        assert!(rendered.contains("expression.bow:"));
        assert!(!rendered.contains("RangeTypeId"));
        assert!(!rendered.contains("ParameterId"));
        assert!(error.span.end > error.span.start);
    }
}

#[test]
fn expression_precedence_and_source_structure_are_explicit() {
    use ast::BinaryOp::*;
    let text = source(
        "!false || true && amount - 1 - 2 <= battery.charge == true",
        ENSURES,
        "",
    );
    let ast = parse_source(&text).unwrap();
    let expression = &ast.functions[0].as_verified().unwrap().requires;
    let (not, and) = ast_binary(expression, Or);
    assert!(matches!(
        not.kind,
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Not,
            ..
        }
    ));
    let (boolean, equality) = ast_binary(and, And);
    assert_eq!(boolean.kind, ast::ExprKind::BoolLiteral(true));
    let (comparison, truth) = ast_binary(equality, Equal);
    assert_eq!(truth.kind, ast::ExprKind::BoolLiteral(true));
    let (subtraction, field) = ast_binary(comparison, LessEqual);
    assert!(matches!(&field.kind, ast::ExprKind::FieldAccess(access) if access.field == "charge"));
    let (first, two) = ast_binary(subtraction, Subtract);
    assert_eq!(two.kind, ast::ExprKind::IntegerLiteral(2));
    let (amount, one) = ast_binary(first, Subtract);
    assert_eq!(amount.kind, ast::ExprKind::Name("amount".into()));
    assert_eq!(one.kind, ast::ExprKind::IntegerLiteral(1));
    assert_eq!(
        &text[expression.span.start..expression.span.end],
        "!false || true && amount - 1 - 2 <= battery.charge == true"
    );
    assert_eq!(
        compile_source(&text).unwrap().functions()[0]
            .as_verified()
            .unwrap()
            .requires
            .ty,
        hir::ExprType::Bool
    );
}

#[test]
fn parentheses_and_boolean_associativity_preserve_grouping() {
    for (text, op) in [
        ("true || false || true", ast::BinaryOp::Or),
        ("true && false && true", ast::BinaryOp::And),
    ] {
        let ast = parse_source(&source(text, ENSURES, "")).unwrap();
        let (left, _) = ast_binary(&ast.functions[0].as_verified().unwrap().requires, op);
        ast_binary(left, op);
    }
    let ast = parse_source(&source("(true || false) && true", ENSURES, "")).unwrap();
    let (left, _) = ast_binary(
        &ast.functions[0].as_verified().unwrap().requires,
        ast::BinaryOp::And,
    );
    ast_binary(left, ast::BinaryOp::Or);
    let program = compile_source(&source(
        "(((amount))) <= ((battery.charge))",
        "((battery.charge)) == ((old((battery.charge))) - (amount))",
        "battery.charge -= ((amount));",
    ))
    .unwrap();
    assert!(verify_report(&program).diagnostics.is_empty());
}

#[test]
fn comparisons_are_non_associative_without_parentheses() {
    for requires in [
        "amount <= battery.charge <= amount",
        "true == false == true",
    ] {
        let Err(FrontendError::Parse(error)) = parse_source(&source(requires, ENSURES, "")) else {
            panic!("expected chained comparison error")
        };
        assert!(error.message.contains("non-associative"));
    }
    assert!(compile_source(&source("(1 <= 2) == true", ENSURES, "")).is_ok());
    type_error(
        &source("1 <= (2 <= 3)", ENSURES, ""),
        "incompatible operand types",
    );
}

#[test]
fn signed_literals_remain_i64_constants_not_unary_numeric_expressions() {
    let program = compile_source(&source(
        "-9223372036854775808 <= 9223372036854775807",
        ENSURES,
        "battery.charge -= -5;",
    ))
    .unwrap();
    let hir::ExprKind::Binary { left, right, .. } =
        &program.functions()[0].as_verified().unwrap().requires.kind
    else {
        panic!("expected comparison")
    };
    assert_eq!(left.kind, hir::ExprKind::IntegerLiteral(i64::MIN));
    assert_eq!(right.kind, hir::ExprKind::IntegerLiteral(i64::MAX));
    assert_eq!(left.ty, hir::ExprType::IntegerLiteral);
    for expression in [
        "-amount <= 0",
        "9223372036854775808 <= 0",
        "-9223372036854775809 <= 0",
    ] {
        assert!(matches!(
            parse_source(&source(expression, ENSURES, "")),
            Err(FrontendError::Parse(_))
        ));
    }
}

#[test]
fn expression_references_resolve_before_type_checking() {
    for (requires, ensures, body) in [
        ("missing <= amount", ENSURES, ""),
        (REQUIRES, "battery.charge == old(other.charge) - amount", ""),
        (REQUIRES, ENSURES, "battery.charge -= missing;"),
    ] {
        assert!(matches!(
            compile_source(&source(requires, ensures, body)),
            Err(FrontendError::Resolve(_))
        ));
    }
    let program = compile_source(&source(REQUIRES, ENSURES, "battery.charge -= amount;")).unwrap();
    let function = &program.functions()[0].as_verified().unwrap();
    let hir::ExprKind::Binary { right, .. } = &function.ensures.kind else {
        panic!("expected equality")
    };
    let hir::ExprKind::Binary { left, right, .. } = &right.kind else {
        panic!("expected subtraction")
    };
    let hir::ExprKind::OldField(access) = &left.kind else {
        panic!("expected old field")
    };
    assert_eq!(access.field, program.records()[0].fields[0]);
    assert_eq!(access.parameter, function.state_param);
    assert_eq!(left.ty, hir::ExprType::Range(access.ty));
    assert_eq!(
        right.kind,
        hir::ExprKind::Parameter(function.amount_param.parameter)
    );
    assert_eq!(right.ty, left.ty);
}

#[test]
fn boolean_operators_require_boolean_operands() {
    for expression in [
        "true",
        "false",
        "!false",
        "!!true",
        "true && false",
        "false || true",
        "true == false",
        "!(amount <= battery.charge)",
    ] {
        let program = compile_source(&source(expression, "true", "")).unwrap();
        assert_eq!(
            program.functions()[0].as_verified().unwrap().requires.ty,
            hir::ExprType::Bool
        );
    }
    for expression in [
        "amount && true",
        "true && amount",
        "false || 1",
        "1 || false",
        "!amount",
        "!1",
        "amount == true",
        "true == amount",
        "true <= false",
    ] {
        type_error(
            &source(expression, ENSURES, ""),
            if expression.starts_with('!') {
                "negation requires Bool"
            } else {
                "incompatible operand types"
            },
        );
    }
}

#[test]
fn contracts_and_subtract_assignment_have_separate_type_obligations() {
    type_error(
        &source("amount", ENSURES, ""),
        "requires expression must have type Bool",
    );
    type_error(
        &source(REQUIRES, "old(battery.charge) - amount", ""),
        "ensures expression must have type Bool",
    );
    type_error(
        &source(REQUIRES, ENSURES, "battery.charge -= true;"),
        "subtract-assignment",
    );
    type_error(
        &source("battery == battery", ENSURES, ""),
        "record parameter `battery` is not a numeric expression",
    );
}

#[test]
fn same_range_and_literal_operators_compute_canonical_types() {
    for expression in [
        "amount <= battery.charge",
        "battery.charge == amount",
        "amount <= 5",
        "5 <= amount",
        "amount == 5",
        "5 == amount",
        "1 <= 2",
        "1 == 2",
        "(battery.charge - amount) <= 0",
        "(battery.charge - 5) == amount",
    ] {
        assert_eq!(
            compile_source(&source(expression, ENSURES, ""))
                .unwrap()
                .functions()[0]
                .as_verified()
                .unwrap()
                .requires
                .ty,
            hir::ExprType::Bool
        );
    }
    for rhs in ["amount", "5", "amount - 0", "battery.charge - amount"] {
        let program = compile_source(&source(
            REQUIRES,
            ENSURES,
            &format!("battery.charge -= {rhs};"),
        ))
        .unwrap();
        let operand = &program.functions()[0].as_verified().unwrap().body[0].operand;
        assert_eq!(
            operand.ty,
            if rhs == "5" {
                hir::ExprType::IntegerLiteral
            } else {
                hir::ExprType::Range(program.ranges()[0].id)
            }
        );
    }
    for expression in [
        "(5 - amount) == 0",
        "(5 - 1) == 0",
        "(amount - true) == 0",
        "(true - amount) == 0",
    ] {
        type_error(
            &source(expression, ENSURES, ""),
            "incompatible operand types",
        );
    }
}

#[test]
fn distinct_nominal_types_are_rejected_for_each_operator_and_assignment() {
    for bounds in ["0..100", "0..50"] {
        for (requires, ensures, body, operation) in [
            ("battery.charge <= amount", "true", "", "<="),
            ("battery.charge == amount", "true", "", "=="),
            ("true", "(battery.charge - amount) == 0", "", "subtraction"),
            (
                "true",
                "true",
                "battery.charge -= amount;",
                "subtract-assignment",
            ),
        ] {
            let text = source(requires, ensures, body)
                .replace(
                    "record Battery",
                    &format!("type Other = range {bounds}; record Battery"),
                )
                .replace("amount: Percent", "amount: Other");
            type_error(
                &text,
                &format!("incompatible named range types for {operation}: `Percent` and `Other`"),
            );
        }
    }
}

#[test]
fn old_is_restricted_to_the_state_field_in_ensures() {
    for (requires, body) in [
        ("old(battery.charge) <= amount", ""),
        (REQUIRES, "battery.charge -= old(battery.charge);"),
    ] {
        let Err(FrontendError::Resolve(errors)) = compile_source(&source(requires, ENSURES, body))
        else {
            panic!("expected old context restriction")
        };
        assert!(errors[0].message.contains("only in ensures"));
    }
    for old in ["old(amount - 1)", "old(true)", "old(amount)"] {
        assert!(matches!(
            parse_source(&source(REQUIRES, &format!("battery.charge == {old}"), "")),
            Err(FrontendError::Parse(_))
        ));
    }
    assert!(matches!(
        compile_source(&source(REQUIRES, "battery.charge == old(other.charge)", "")),
        Err(FrontendError::Resolve(_))
    ));
}

#[test]
fn well_typed_richer_expressions_reach_only_the_verifier_support_boundary() {
    for (requires, ensures, body, role) in [
        (
            "(amount <= battery.charge) && true",
            ENSURES,
            "battery.charge -= amount;",
            "requires expression",
        ),
        (
            "true || false",
            ENSURES,
            "battery.charge -= amount;",
            "requires expression",
        ),
        (
            REQUIRES,
            "(battery.charge == old(battery.charge) - amount) && true",
            "battery.charge -= amount;",
            "ensures expression",
        ),
        (
            REQUIRES,
            ENSURES,
            "battery.charge -= amount - 0;",
            "subtract-assignment operand",
        ),
        (
            "battery.charge <= amount",
            ENSURES,
            "battery.charge -= amount;",
            "requires expression",
        ),
        (
            REQUIRES,
            "old(battery.charge) - amount == battery.charge",
            "battery.charge -= amount;",
            "ensures expression",
        ),
    ] {
        let text = source(requires, ensures, body);
        let program = compile_source(&text).expect("well-typed source must compile to HIR");
        let report = verify_report(&program);
        assert_eq!(report.functions_proven, 0);
        assert_eq!(report.diagnostics.len(), 1);
        let error = &report.diagnostics[0];
        assert_eq!(
            error.message,
            "well-typed expression is not yet supported by the prototype verifier"
        );
        assert!(error.required.contains(role));
        // Regression guard for BOW183-m01: ensure the unsupported verifier detail
        // contains no accidental multi-space indentation runs in raw or rendered output.
        assert!(
            !error.required.contains("  "),
            "unexpected consecutive spaces in unsupported diagnostic detail: {:?}",
            error.required
        );
        let rendered_diag = error.render("unsupported.bow", &text);
        let required_line = rendered_diag
            .lines()
            .skip_while(|line| *line != "required:")
            .nth(1)
            .and_then(|line| line.strip_prefix("    "))
            .expect("rendered diagnostic must include an indented required detail line");
        assert!(
            !required_line.contains("  "),
            "unexpected consecutive spaces in rendered required line: {:?}",
            required_line
        );
        let expr_span = if role == "requires expression" {
            program.functions()[0].as_verified().unwrap().requires.span
        } else if role == "ensures expression" {
            program.functions()[0].as_verified().unwrap().ensures.span
        } else {
            program.functions()[0].as_verified().unwrap().body[0]
                .operand
                .span
        };
        assert_eq!(error.span, expr_span);
        assert!(error
            .render("unsupported.bow", &text)
            .contains("unsupported.bow:"));
    }
}

#[test]
fn typed_subtraction_does_not_establish_range_or_overflow_safety() {
    let text = source(REQUIRES, ENSURES, "battery.charge -= amount;").replace("0..100", "10..100");
    let program = compile_source(&text).unwrap();
    let report = verify_report(&program);
    assert!(report.diagnostics[0]
        .message
        .contains("field range preservation"));
    let text = source(REQUIRES, ENSURES, "battery.charge -= amount;")
        .replace("0..100", "-9223372036854775808..9223372036854775807");
    let report = verify_report(&compile_source(&text).unwrap());
    assert!(report.diagnostics[0]
        .message
        .contains("subtraction overflow"));
}

#[test]
fn prohibited_operators_and_verified_expression_calls_remain_rejected() {
    for expression in [
        "amount * 1",
        "amount / 1",
        "amount % 1",
        "amount < 1",
        "amount > 1",
        "amount >= 1",
        "amount != 1",
        "amount +% 1",
        "amount +? 1",
        "amount +^ 1",
    ] {
        assert!(
            parse_source(&source(expression, ENSURES, "")).is_err(),
            "{expression}"
        );
    }
    let Err(FrontendError::Resolve(errors)) =
        compile_source(&source("consume(amount)", ENSURES, ""))
    else {
        panic!("verified expression calls must remain rejected")
    };
    assert!(errors[0]
        .message
        .contains("only between ordinary value functions"));
}

// Verify that unimplemented comparison, arithmetic, unary plus, and compound
// addition operators across contracts, verified bodies, and ordinary functions
// emit explicit prototype-boundary parse diagnostics with exact one-character
// or two-character operator spans and actionable guidance toward supported forms.
#[test]
fn unsupported_operators_emit_explicit_not_yet_supported_diagnostics_with_exact_spans() {
    let contract_cases: &[(&str, &str, &str, &str, Option<&str>)] = &[
        (
            "amount < battery.charge",
            ENSURES,
            "battery.charge -= amount;",
            "<",
            Some("<="),
        ),
        (
            "battery.charge > amount",
            ENSURES,
            "battery.charge -= amount;",
            ">",
            Some("<="),
        ),
        (
            "battery.charge >= amount",
            ENSURES,
            "battery.charge -= amount;",
            ">=",
            Some("<="),
        ),
        (
            "battery.charge != amount",
            ENSURES,
            "battery.charge -= amount;",
            "!=",
            Some("=="),
        ),
        (
            "amount * 2 <= battery.charge",
            ENSURES,
            "battery.charge -= amount;",
            "*",
            Some("addition (`+`) and subtraction (`-`)"),
        ),
        (
            "+amount <= battery.charge",
            ENSURES,
            "battery.charge -= amount;",
            "+",
            None,
        ),
        (
            REQUIRES,
            "battery.charge != old(battery.charge)",
            "battery.charge -= amount;",
            "!=",
            Some("=="),
        ),
        (
            REQUIRES,
            "old(battery.charge) >= battery.charge",
            "battery.charge -= amount;",
            ">=",
            Some("<="),
        ),
        (
            REQUIRES,
            "battery.charge == old(battery.charge) - amount * 1",
            "battery.charge -= amount;",
            "*",
            Some("addition (`+`) and subtraction (`-`)"),
        ),
    ];

    for &(requires, ensures, body, expected_slice, expected_hint) in contract_cases {
        let text = source(requires, ensures, body);
        let Err(FrontendError::Parse(error)) = parse_source(&text) else {
            panic!(
                "expected ParseError for unsupported operator `{expected_slice}` in:
{text}"
            );
        };
        assert!(
            error
                .message
                .contains("not yet supported in this prototype"),
            "missing prototype boundary message for `{expected_slice}`: {}",
            error.message
        );
        assert!(
            !error.message.contains("expected Ensures"),
            "leaked raw parser fallback for `{expected_slice}`: {}",
            error.message
        );
        assert!(
            !error.message.contains("unexpected character"),
            "leaked raw lexer fallback for `{expected_slice}`: {}",
            error.message
        );
        if let Some(hint) = expected_hint {
            assert!(
                error.message.contains(hint),
                "expected guidance mentioning `{hint}` for `{expected_slice}`, got: {}",
                error.message
            );
        }
        assert_eq!(
            &text[error.span.start..error.span.end],
            expected_slice,
            "span must cover exact operator token `{expected_slice}`"
        );
        assert_eq!(error.span.end - error.span.start, expected_slice.len());
    }

    let ordinary_cases: &[(&str, &str)] = &[
        (
            "type P = range 0..100; record R { v: P } fn f(a: P, b: P) -> bool { return a < b; }",
            "<",
        ),
        (
            "type P = range 0..100; record R { v: P } fn f(a: P, b: P) -> bool { return a > b; }",
            ">",
        ),
        (
            "type P = range 0..100; record R { v: P } fn f(a: P, b: P) -> bool { return a >= b; }",
            ">=",
        ),
        (
            "type P = range 0..100; record R { v: P } fn f(a: P, b: P) -> bool { return a != b; }",
            "!=",
        ),
        (
            "type P = range 0..100; record R { v: P } fn f(a: P, b: P) -> P { return a * b; }",
            "*",
        ),
        (
            "type P = range 0..100; record R { v: P } fn f() -> P { return +1; }",
            "+",
        ),
        ("type P = range +0..100;", "+"),
    ];

    for &(program_source, expected_slice) in ordinary_cases {
        let Err(FrontendError::Parse(error)) = compile_source(program_source) else {
            panic!("expected ParseError for `{expected_slice}` in `{program_source}`");
        };
        assert!(
            error
                .message
                .contains("not yet supported in this prototype"),
            "unexpected message for `{program_source}`: {}",
            error.message
        );
        assert_eq!(
            &program_source[error.span.start..error.span.end],
            expected_slice,
            "span mismatch in `{program_source}`"
        );
        assert_eq!(error.span.end - error.span.start, expected_slice.len());
    }
}

// Verify that nested Result type annotations ending with adjacent closing angle
// brackets, unary pointer dereference reads and writes, unary logical negation,
// negative integer literals, subtraction, compound subtraction in verified
// bodies, supported comparisons, logical connectives, and arrow delimiters all
// continue to compile and verify without regression.
#[test]
fn valid_angle_brackets_dereference_negation_and_subtraction_remain_intact() {
    let valid_program = r#"
// Non-negative domain for sound verified subtraction and signed domain for negative literals.
type Percent = range 0..100;
type Signed = range -10..100;

// Record holding a mutable Percent value for verified contract proof.
record Meter {
    reading: Percent
}

// Verified function exercising <=, ==, -, and -= without regression.
verified function adjust(
    meter: &mut Meter,
    delta: Percent
)
    requires delta <= meter.reading
    ensures meter.reading == old(meter.reading) - delta
{
    meter.reading -= delta;
}

// Ordinary function exercising nested Result angle brackets ending in >>,
// match fat arrows =>, return arrows ->, unary dereference *ref, dereference
// write *out = ..., logical negation !flag, negative literal -1, <=, ==, &&, ||.
function inspect(
    nested: Result<success: Signed, failure: Result<success: Signed, failure: bool>>,
    shared_ref: &Signed,
    out: &mut Signed,
    flag: bool
) -> Result<success: bool, failure: Signed> {
    match nested {
        Ok(val) => {
            *out = val - *shared_ref;
            let within = (*out <= -1 || *out == val) && !flag;
            return Ok(within);
        }
        Error(inner) => {
            match inner {
                Ok(fallback) => {
                    *out = fallback;
                    return Error(fallback);
                }
                Error(failed_flag) => {
                    return Ok(!failed_flag);
                }
            }
        }
    }
}
"#;

    let compiled = compile_source(valid_program)
        .expect("valid nested Result, dereference, negation, and subtraction syntax must compile");
    let report = verify_report(&compiled);
    assert!(
        report.diagnostics.is_empty(),
        "unexpected verifier diagnostics: {:?}",
        report.diagnostics
    );
    assert_eq!(report.functions_proven, 1);
}

// Verify binary addition precedence, left-associativity with subtraction,
// symmetric range-and-literal typing, strict nominal range separation, and
// ordinary compound addition lowering across mutable locals, owned record
// fields, exclusive record references, and dereferenced mutable references.
#[test]
fn addition_and_compound_addition_type_ownership_and_precedence_rules() {
    use ast::BinaryOp::*;

    // Verify left-associativity across mixed addition and subtraction at additive precedence.
    let mixed = source(
        "amount + 1 - 2 + battery.charge <= 100",
        ENSURES,
        "battery.charge -= amount;",
    );
    let parsed = parse_source(&mixed).unwrap();
    let (lhs_sum, hundred) = ast_binary(
        &parsed.functions[0].as_verified().unwrap().requires,
        LessEqual,
    );
    assert_eq!(hundred.kind, ast::ExprKind::IntegerLiteral(100));
    let (sub_node, field_node) = ast_binary(lhs_sum, Add);
    assert!(matches!(&field_node.kind, ast::ExprKind::FieldAccess(a) if a.field == "charge"));
    let (add_node, two) = ast_binary(sub_node, Subtract);
    assert_eq!(two.kind, ast::ExprKind::IntegerLiteral(2));
    let (amt, one) = ast_binary(add_node, Add);
    assert_eq!(amt.kind, ast::ExprKind::Name("amount".into()));
    assert_eq!(one.kind, ast::ExprKind::IntegerLiteral(1));

    // Verify symmetric range-and-literal addition typing in both operand orders.
    let ordinary_ok = r#"
// Percentage domain and single-field counter record for ordinary addition checks.
type Percent = range 0..100;
record Counter {
    value: Percent
}

// Helper advancing an exclusive range reference and an exclusive record reference.
function bump_refs(slot: &mut Percent, counter_ref: &mut Counter, step: Percent) {
    *slot += step;
    *slot += 1;
    counter_ref.value += step;
    counter_ref.value += 2;
}

// Exercise binary addition and all four ordinary compound addition targets.
function run_demo(seed: Percent, delta: Percent) -> Percent {
    let left_lit = 5 + seed;
    let right_lit = seed + 5;
    let combined = left_lit + right_lit - delta;
    let mut local_val = combined;
    local_val += delta;
    local_val += 3;
    let mut counter = Counter { value: local_val };
    counter.value += delta;
    counter.value += 1;
    bump_refs(&mut local_val, &mut counter, delta);
    return local_val + counter.value;
}
"#;
    let compiled = compile_source(ordinary_ok).expect("ordinary + and += forms must compile");
    assert_eq!(compiled.functions().len(), 2);

    // Reject bare literal-plus-literal, Boolean operands, and distinct nominal ranges.
    for bad_expr in [
        "(5 + 1) == 6",
        "(amount + true) == 0",
        "(true + amount) == 0",
        "(true + false) == true",
    ] {
        type_error(&source(bad_expr, ENSURES, ""), "incompatible operand types");
    }

    for (requires, ensures, body, expected_msg) in [
        (
            "true",
            "(battery.charge + amount) == 0",
            "",
            "incompatible named range types for addition: `Percent` and `Other`",
        ),
        (
            "true",
            "(amount + battery.charge) == 0",
            "",
            "incompatible named range types for addition: `Other` and `Percent`",
        ),
        (
            "true",
            "true",
            "battery.charge += amount;",
            "incompatible named range types for add-assignment: `Percent` and `Other`",
        ),
    ] {
        let distinct = source(requires, ensures, body)
            .replace(
                "record Battery",
                "type Other = range 0..100; record Battery",
            )
            .replace("amount: Percent", "amount: Other");
        type_error(&distinct, expected_msg);
    }

    // Reject compound addition used inside an expression position.
    for expr_stmt in [
        "type P = range 0..100; fn f(a: P) -> P { let mut x = a; return (x += 1); }",
        "type P = range 0..100; fn f(a: P) -> P { let mut x = a; return x += 1; }",
    ] {
        let Err(FrontendError::Parse(err)) = compile_source(expr_stmt) else {
            panic!("compound addition inside an expression must fail parsing: {expr_stmt}");
        };
        assert!(err.message.contains("cannot be used inside an expression"));
    }

    // Verify mutability, shared-reference, and active-borrow rejections on desugared +=.
    type_error(
        "type P = range 0..100; fn f(a: P) -> P { let x = a; x += 1; return x; }",
        "cannot assign immutable local `x`",
    );
    type_error(
        "type P = range 0..100; record R { v: P } fn f(a: P) -> R { let rec = R { v: a }; rec.v += 1; return rec; }",
        "cannot assign field of immutable local `rec`",
    );
    type_error(
        "type P = range 0..100; fn f(r: &P) { *r += 1; }",
        "write-through requires an exclusive mutable reference",
    );
    type_error(
        "type P = range 0..100; record R { v: P } fn f(r: &R) { r.v += 1; }",
        "field assignment through a reference requires exact &mut Record authority",
    );
    let Err(FrontendError::Ownership(own_err)) = compile_source(
        "type P = range 0..100; fn keep(r: &P) -> P { return *r; } fn f(a: P) -> P { let mut x = a; let view = &x; x += 1; return keep(view); }",
    ) else {
        panic!("expected ownership borrow conflict on local += while shared loan is live");
    };
    assert!(own_err[0].message.contains("while it is borrowed"));
}

// Verify exact convex-polygon vertex proofs and counterexample diagnostics for
// verified replenishment contracts, mixed += and -= verified bodies, signed i64
// addition overflow boundaries, empty precondition domains, and harness calls.
#[test]
fn verified_replenishment_proves_sound_contracts_and_rejects_counterexamples() {
    // Both commuted precondition and postcondition operand orders must verify.
    for (req, ens, body) in [
        (
            "battery.charge + amount <= 100",
            "battery.charge == old(battery.charge) + amount",
            "battery.charge += amount;",
        ),
        (
            "amount + battery.charge <= 100",
            "battery.charge == amount + old(battery.charge)",
            "battery.charge += amount;",
        ),
        (
            "battery.charge + amount <= 85",
            "battery.charge == old(battery.charge) + amount",
            "battery.charge += 5; battery.charge += amount; battery.charge -= 5;",
        ),
    ] {
        let program = compile_source(&source(req, ens, body)).expect("compile replenishment");
        let report = verify_report(&program);
        assert!(
            report.diagnostics.is_empty(),
            "expected valid replenishment proof for `{req}` / `{ens}`, got: {:?}",
            report.diagnostics
        );
        assert_eq!(report.functions_proven, 1);
    }

    // Off-by-one ceiling (101 on 0..100) must produce a field-range counterexample.
    let over_ceiling = compile_source(&source(
        "battery.charge + amount <= 101",
        "battery.charge == old(battery.charge) + amount",
        "battery.charge += amount;",
    ))
    .unwrap();
    let over_report = verify_report(&over_ceiling);
    assert_eq!(over_report.functions_proven, 0);
    assert_eq!(
        over_report.diagnostics[0].message,
        "field range preservation cannot be established"
    );
    assert!(
        over_report.diagnostics[0]
            .known
            .iter()
            .any(|line| line.ends_with("<= 101 is true")),
        "{:?}",
        over_report.diagnostics[0].known
    );

    // Commuted precondition counterexample preserves the author's amount + state order.
    let commuted_bad = compile_source(&source(
        "amount + battery.charge <= 101",
        "battery.charge == amount + old(battery.charge)",
        "battery.charge += amount;",
    ))
    .unwrap();
    let commuted_report = verify_report(&commuted_bad);
    assert!(commuted_report.diagnostics[0]
        .known
        .iter()
        .any(|line| line == "100 + 1 <= 101 is true" || line == "1 + 100 <= 101 is true"));

    // Postcondition mismatch when body adds literal 0 instead of amount.
    let bad_post = compile_source(&source(
        "battery.charge + amount <= 100",
        "battery.charge == old(battery.charge) + amount",
        "battery.charge += 0;",
    ))
    .unwrap();
    let post_report = verify_report(&bad_post);
    assert_eq!(
        post_report.diagnostics[0].message,
        "postcondition cannot be established"
    );

    // Empty admissible domain (minimum sum 10 + 10 = 20 > 15) must fail closed.
    let empty_domain = compile_source(
        &source(
            "battery.charge + amount <= 15",
            "battery.charge == old(battery.charge) + amount",
            "battery.charge += amount;",
        )
        .replace("0..100", "10..100"),
    )
    .unwrap();
    let empty_report = verify_report(&empty_domain);
    assert_eq!(
        empty_report.diagnostics[0].message,
        "precondition has no admissible inputs"
    );

    // Signed i64 addition overflow/underflow when Full64 permits negative values:
    // at (i64::MIN, i64::MIN), x + y <= i64::MAX holds in mathematics, so +=
    // underflows signed i64 and must fail with addition overflow cannot be excluded.
    let i64_underflow = compile_source(
        &source(
            "battery.charge + amount <= 9223372036854775807",
            "battery.charge == old(battery.charge) + amount",
            "battery.charge += amount;",
        )
        .replace("0..100", "-9223372036854775808..9223372036854775807"),
    )
    .unwrap();
    let underflow_report = verify_report(&i64_underflow);
    assert_eq!(
        underflow_report.diagnostics[0].message,
        "addition overflow cannot be excluded"
    );

    // Positive i64 addition overflow on an intermediate += step over 0..i64::MAX.
    let i64_pos_overflow = compile_source(
        &source(
            "battery.charge + amount <= 9223372036854775807",
            "battery.charge == old(battery.charge) + amount",
            "battery.charge += 1; battery.charge += amount; battery.charge -= 1;",
        )
        .replace("0..100", "0..9223372036854775807"),
    )
    .unwrap();
    let pos_overflow_report = verify_report(&i64_pos_overflow);
    assert_eq!(
        pos_overflow_report.diagnostics[0].message,
        "addition overflow cannot be excluded"
    );

    // Unsupported compound add-assignment operand reaches the verifier boundary cleanly.
    let unsupported_rhs = compile_source(&source(
        "battery.charge + amount <= 100",
        "battery.charge == old(battery.charge) + amount",
        "battery.charge += amount + 0;",
    ))
    .unwrap();
    let unsupported_report = verify_report(&unsupported_rhs);
    assert_eq!(
        unsupported_report.diagnostics[0].message,
        "well-typed expression is not yet supported by the prototype verifier"
    );
    assert!(unsupported_report.diagnostics[0]
        .required
        .contains("add-assignment operand"));
    assert!(
        !unsupported_report.diagnostics[0].required.contains("  "),
        "unexpected consecutive spaces in add-assignment unsupported detail: {:?}",
        unsupported_report.diagnostics[0].required
    );

    // Modular top-level call harness chaining consume and recharge, then rejecting overflow call.
    let harness_ok = r#"
// Percentage domain and single-field battery record for modular call verification.
type Percent = range 0..100;
record Battery {
    charge: Percent
}

// Verified depletion contract.
verified function consume(battery: &mut Battery, amount: Percent)
    requires amount <= battery.charge
    ensures battery.charge == old(battery.charge) - amount
{
    battery.charge -= amount;
}

// Verified replenishment contract.
verified function recharge(battery: &mut Battery, amount: Percent)
    requires battery.charge + amount <= 100
    ensures battery.charge == old(battery.charge) + amount
{
    battery.charge += amount;
}

let mut cell = Battery { charge: 80 };
consume(&mut cell, 50);
recharge(&mut cell, 65);
"#;
    let harness_prog = compile_source(harness_ok).unwrap();
    let harness_rep = verify_report(&harness_prog);
    assert!(
        harness_rep.diagnostics.is_empty(),
        "{:?}",
        harness_rep.diagnostics
    );
    assert_eq!(harness_rep.functions_proven, 2);
    assert_eq!(harness_rep.calls_checked, 2);
    assert_eq!(harness_rep.final_values.get("cell"), Some(&95));

    let harness_fail = format!(
        "{harness_ok}
recharge(&mut cell, 10);
"
    );
    let fail_rep = verify_report(&compile_source(&harness_fail).unwrap());
    assert_eq!(fail_rep.diagnostics.len(), 1);
    assert_eq!(
        fail_rep.diagnostics[0].message,
        "precondition cannot be established"
    );
    assert_eq!(
        fail_rep.diagnostics[0].conclusion,
        "95 + 10 <= 100 is false"
    );
}

// Verify nominal subrange declarations, contextual of-parent parsing, forward and
// chained range hierarchies, domain-family comparisons, ancestor/subrange + and -
// typing, strict nominal assignment/call/return boundaries, and fail-closed
// diagnostics for unknown parents, non-range parents, cycles, and invalid bounds.
#[test]
fn nominal_subrange_declarations_domain_typing_and_fail_closed_boundaries() {
    // Contextual word of remains usable as an ordinary identifier for types,
    // fields, parameters, locals, and functions outside range declaration headers.
    let contextual_ok = r#"
// Root range named of and a subrange refining of using the contextual clause.
type of = range 0..10;
type Step = range 0..2 of of;

// Record with a field named of.
record Holder {
    of: of
}

// Function named of with parameter and local usage exercising contextual parsing.
function of(x: of, delta: Step) -> of {
    let holder = Holder { of: x + delta };
    return holder.of - delta;
}
"#;
    let contextual_prog = compile_source(contextual_ok).expect("contextual of must compile");
    assert_eq!(contextual_prog.ranges()[0].name, "of");
    assert_eq!(contextual_prog.ranges()[0].parent, None);
    assert_eq!(
        contextual_prog.ranges()[1].parent,
        Some(contextual_prog.ranges()[0].id)
    );

    // Out-of-order chained subranges resolve cleanly and compute exact ExprTypes.
    let chained_ok = r#"
// Grandchild declared before child, and child declared before root domain.
type Tiny = range 0..1 of Step;
type Step = range 0..3 of Slots;
type OtherStep = range 1..4 of Slots;
type Slots = range 0..8;

function exercise(slots: Slots, step: Step, tiny: Tiny, other: OtherStep) -> Slots {
    let cmp_ok = (tiny <= step) && (step <= slots) && (step <= other) && (tiny == slots);
    if cmp_ok {
        let a = slots + step;
        let b = step + slots;
        let c = a - tiny;
        let d = step - tiny;
        return (b + d) - step;
    }
    return slots;
}
"#;
    let chained_prog = compile_source(chained_ok).expect("chained subranges must compile");
    let tiny_id = chained_prog.ranges()[0].id;
    let step_id = chained_prog.ranges()[1].id;
    let other_id = chained_prog.ranges()[2].id;
    let slots_id = chained_prog.ranges()[3].id;
    assert_eq!(chained_prog.root_range(tiny_id), slots_id);
    assert_eq!(chained_prog.root_range(step_id), slots_id);
    assert_eq!(chained_prog.root_range(other_id), slots_id);
    assert!(chained_prog.same_range_domain(tiny_id, other_id));
    assert!(chained_prog.is_subrange_or_equal(tiny_id, step_id));
    assert!(chained_prog.is_subrange_or_equal(tiny_id, slots_id));
    assert!(!chained_prog.is_subrange_or_equal(slots_id, step_id));
    assert!(!chained_prog.is_subrange_or_equal(step_id, other_id));

    // Declaration-time rejections: unknown parent, non-range parents, cycles, and out-of-bounds subsets.
    for (bad_decl, expected_msg) in [
        (
            "type Step = range 0..1 of Missing;",
            "unknown range type `Missing`",
        ),
        (
            "type Step = range 0..1 of bool;",
            "subrange parent `bool` is not a range type",
        ),
        (
            "type Step = range 0..1 of Result;",
            "subrange parent `Result` is not a range type",
        ),
        (
            "type Slots = range 0..8; record Boxed { v: Slots } type Bad = range 0..1 of Boxed;",
            "subrange parent `Boxed` is not a range type",
        ),
        (
            "type SelfLoop = range 0..1 of SelfLoop;",
            "cyclic subrange parent `SelfLoop`",
        ),
        (
            "type A = range 0..1 of B; type B = range 0..1 of A;",
            "cyclic subrange parent `A`",
        ),
        (
            "type A = range 0..1 of B; type B = range 0..1 of C; type C = range 0..1 of A;",
            "cyclic subrange parent `A`",
        ),
        (
            "type Slots = range 0..8; type BadLow = range -1..2 of Slots;",
            "subrange bounds exceed parent range",
        ),
        (
            "type Slots = range 0..8; type BadHigh = range 0..9 of Slots;",
            "subrange bounds exceed parent range",
        ),
    ] {
        let err = compile_source(bad_decl).expect_err(bad_decl);
        let FrontendError::Resolve(diags) = err else {
            panic!("expected Resolve error for {bad_decl}, got {err:?}");
        };
        assert_eq!(diags[0].message, expected_msg, "for {bad_decl}");
    }

    // Verify subset diagnostic names both child and parent bounds clearly.
    let FrontendError::Resolve(bounds_diags) =
        compile_source("type Slots = range 0..8; type Wide = range 0..12 of Slots;").unwrap_err()
    else {
        panic!("expected Resolve error");
    };
    assert!(
        bounds_diags[0]
            .required
            .contains("`Wide` declares 0..12, which must lie within parent `Slots` (0..8)"),
        "{}",
        bounds_diags[0].required
    );

    // Operator and assignment scope boundaries:
    // - Sub - Parent rejected
    // - Sibling + Sibling and Sibling - Sibling rejected (no hidden widening)
    // - Unrelated domains rejected across ==, <=, +, -
    // - Plain variable/field/call/return/if-branch assignments remain strictly nominal
    let preamble = r#"
type Slots = range 0..8;
type Step = range 0..1 of Slots;
type PairStep = range 1..2 of Slots;
type Percent = range 0..8;
record Holder { v: Slots }
function take_slots(x: Slots) -> Slots { return x; }
function take_step(x: Step) -> Step { return x; }
"#;
    for (snippet, expected_sub) in [
        (
            "function f(a: Slots, b: Step) -> Step { return b - a; }",
            "incompatible named range types for subtraction: `Step` and `Slots`",
        ),
        (
            "function f(a: Step, b: PairStep) -> Slots { return a + b; }",
            "incompatible named range types for addition: `Step` and `PairStep`",
        ),
        (
            "function f(a: Step, b: PairStep) -> Step { return a - b; }",
            "incompatible named range types for subtraction: `Step` and `PairStep`",
        ),
        (
            "function f(a: Step, p: Percent) -> bool { return a <= p; }",
            "incompatible named range types for <=: `Step` and `Percent`",
        ),
        (
            "function f(a: Slots, p: Percent) -> bool { return a == p; }",
            "incompatible named range types for ==: `Slots` and `Percent`",
        ),
        (
            "function f(b: Step) -> Slots { return b; }",
            "return type mismatch between distinct named ranges",
        ),
        (
            "function f(a: Slots) -> Step { return a; }",
            "return type mismatch between distinct named ranges",
        ),
        (
            "function f(b: Step) -> Slots { return take_slots(b); }",
            "call argument type mismatch between distinct named ranges",
        ),
        (
            "function f(a: Slots) -> Step { return take_step(a); }",
            "call argument type mismatch between distinct named ranges",
        ),
        (
            "function f(b: Step) -> Holder { return Holder { v: b }; }",
            "type mismatch between distinct named ranges",
        ),
        (
            "function f(flag: bool, a: Slots, b: Step) -> Slots { let x = if flag { a } else { b }; return x; }",
            "conditional branches must have the same type",
        ),
    ] {
        let full = format!("{preamble}
{snippet}");
        let err = compile_source(&full).expect_err(snippet);
        let FrontendError::Type(diags) = err else {
            panic!("expected Type error for {snippet}, got {err:?}");
        };
        assert!(
            diags[0].message.contains(expected_sub),
            "for {snippet}: got {:?}",
            diags[0].message
        );
    }
}

// Verify non-zero floor preconditions (amount <= state.field - F and
// F <= state.field - amount) and distinct subrange amount parameters in
// verified contracts and top-level modular call harnesses.
#[test]
fn verified_nonzero_floors_and_subrange_amounts_prove_sound_contracts_and_report_counterexamples() {
    // 1. Non-zero lower-bound range (1..2 backup copies) verifies under both
    //    written floor orientations without rewriting the domain into extra copies.
    for req in ["n <= b.copies - 1", "1 <= b.copies - n"] {
        let backup_src = format!(
            r#"
type Copies = range 1..2;
record Backup {{ copies: Copies }}

verified function drop_copy(b: &mut Backup, n: Copies)
    requires {req}
    ensures b.copies == old(b.copies) - n
{{
    b.copies -= n;
}}
"#
        );
        let prog = compile_source(&backup_src).expect("compile backup copy contract");
        let rep = verify_report(&prog);
        assert!(rep.diagnostics.is_empty(), "{req}: {:?}", rep.diagnostics);
        assert_eq!(rep.functions_proven, 1);
    }

    // 2. Distinct subrange amount type (Step = range 0..1 of Slots) works with
    //    zero casts across standard depletion, non-zero floor depletion (both
    //    orientations), and replenishment, including chained subranges.
    let subrange_contracts = r#"
type Slots = range 0..8;
type Step = range 0..2 of Slots;
type SingleStep = range 0..1 of Step;
record Pool { free: Slots }

verified function take_any(p: &mut Pool, n: Step)
    requires n <= p.free
    ensures p.free == old(p.free) - n
{
    p.free -= n;
}

verified function take_keeping_reserve_lhs(p: &mut Pool, n: Step)
    requires n <= p.free - 2
    ensures p.free == old(p.free) - n
{
    p.free -= n;
}

verified function take_keeping_reserve_rhs(p: &mut Pool, n: SingleStep)
    requires 1 <= p.free - n
    ensures p.free == old(p.free) - n
{
    p.free -= n;
}

verified function give_back(p: &mut Pool, n: Step)
    requires p.free + n <= 8
    ensures p.free == old(p.free) + n
{
    p.free += n;
}

let mut pool = Pool { free: 4 };
take_keeping_reserve_lhs(&mut pool, 2);
take_keeping_reserve_rhs(&mut pool, 1);
give_back(&mut pool, 2);
take_any(&mut pool, 1);
"#;
    let sub_prog = compile_source(subrange_contracts).expect("compile subrange verified suite");
    let sub_rep = verify_report(&sub_prog);
    assert!(sub_rep.diagnostics.is_empty(), "{:?}", sub_rep.diagnostics);
    assert_eq!(sub_rep.functions_proven, 4);
    assert_eq!(sub_rep.calls_checked, 4);
    assert_eq!(sub_rep.final_values.get("pool"), Some(&2));

    // 3. Insufficient floor on range 1..2 fails verification and preserves the
    //    author's exact written precondition orientation in known counterexamples.
    for (req, expected_fact) in [
        ("n <= b.copies - 0", "1 <= 1 - 0 is true"),
        ("0 <= b.copies - n", "0 <= 1 - 1 is true"),
    ] {
        let bad_floor = format!(
            r#"
type Copies = range 1..2;
record Backup {{ copies: Copies }}

verified function unsafe_drop(b: &mut Backup, n: Copies)
    requires {req}
    ensures b.copies == old(b.copies) - n
{{
    b.copies -= n;
}}
"#
        );
        let rep = verify_report(&compile_source(&bad_floor).unwrap());
        assert_eq!(rep.functions_proven, 0);
        assert_eq!(rep.diagnostics.len(), 1);
        assert_eq!(
            rep.diagnostics[0].message,
            "field range preservation cannot be established"
        );
        assert!(
            rep.diagnostics[0].known.iter().any(|k| k == expected_fact),
            "expected {expected_fact} in {:?}",
            rep.diagnostics[0].known
        );
    }

    // 4. Unsatisfiable floor fails closed rather than claiming a vacuous proof.
    let empty_floor = r#"
type Copies = range 1..2;
record Backup { copies: Copies }

verified function vacuous_drop(b: &mut Backup, n: Copies)
    requires 2 <= b.copies - n
    ensures b.copies == old(b.copies) - n
{
    b.copies -= n;
}
"#;
    let empty_rep = verify_report(&compile_source(empty_floor).unwrap());
    assert_eq!(
        empty_rep.diagnostics[0].message,
        "precondition has no admissible inputs"
    );

    // 5. Top-level modular call harness preserves written floor orientation on failure.
    for (req, expected_req, expected_conclusion) in [
        (
            "n <= b.copies - 1",
            "n <= vault.copies - 1",
            "1 <= 1 - 1 is false",
        ),
        (
            "1 <= b.copies - n",
            "1 <= vault.copies - n",
            "1 <= 1 - 1 is false",
        ),
    ] {
        let call_fail = format!(
            r#"
type Copies = range 1..3;
type DropStep = range 1..1 of Copies;
record Backup {{ copies: Copies }}

verified function drop_one(b: &mut Backup, n: DropStep)
    requires {req}
    ensures b.copies == old(b.copies) - n
{{
    b.copies -= n;
}}

let mut vault = Backup {{ copies: 2 }};
drop_one(&mut vault, 1);
drop_one(&mut vault, 1);
"#
        );
        let rep = verify_report(&compile_source(&call_fail).unwrap());
        assert_eq!(rep.functions_proven, 1);
        assert_eq!(rep.calls_checked, 1);
        assert_eq!(rep.diagnostics.len(), 1);
        assert_eq!(
            rep.diagnostics[0].message,
            "precondition cannot be established"
        );
        assert_eq!(rep.diagnostics[0].required, expected_req);
        assert_eq!(rep.diagnostics[0].conclusion, expected_conclusion);
        assert!(!rep.diagnostics[0].required.contains("  "));
    }

    // 6. Verified body rejects subtracting a wider parent parameter from a subrange field.
    let parent_into_child = r#"
type Slots = range 0..8;
type Step = range 0..1 of Slots;
record TinyState { v: Step }

verified function bad_narrow(s: &mut TinyState, n: Slots)
    requires n <= s.v
    ensures s.v == 0
{
    s.v -= n;
}
"#;
    let FrontendError::Type(diags) = compile_source(parent_into_child).unwrap_err() else {
        panic!("expected Type error");
    };
    assert_eq!(
        diags[0].message,
        "incompatible named range types for subtract-assignment: `Step` and `Slots`"
    );

    // 7. Regression guard for BOW185-M01: negative integer literal floors in both
    //    written orientations must fail closed at the unsupported verifier boundary
    //    with single-spaced required detail text rather than admitting F < 0.
    for neg_req in ["n <= b.copies - -1", "-1 <= b.copies - n"] {
        let neg_floor_src = format!(
            r#"
type Copies = range 1..2;
record Backup {{ copies: Copies }}

verified function negative_floor(b: &mut Backup, n: Copies)
    requires {neg_req}
    ensures b.copies == old(b.copies) - n
{{
    b.copies -= n;
}}
"#
        );
        let prog = compile_source(&neg_floor_src)
            .expect("negative floor contract remains well-typed before verifier admission");
        let rep = verify_report(&prog);
        assert_eq!(rep.functions_proven, 0, "for {neg_req}");
        assert_eq!(rep.diagnostics.len(), 1, "for {neg_req}");
        let diag = &rep.diagnostics[0];
        assert_eq!(
            diag.message, "well-typed expression is not yet supported by the prototype verifier",
            "for {neg_req}"
        );
        assert!(
            diag.required.contains("requires expression"),
            "for {neg_req}: {}",
            diag.required
        );
        assert!(
            diag.required.contains("F >= 0"),
            "for {neg_req}: {}",
            diag.required
        );
        assert!(
            !diag.required.contains("  "),
            "unexpected consecutive spaces in raw required detail for {neg_req}: {:?}",
            diag.required
        );
        let rendered = diag.render("negative_floor.bow", &neg_floor_src);
        let rendered_required = rendered
            .lines()
            .skip_while(|line| *line != "required:")
            .nth(1)
            .and_then(|line| line.strip_prefix("    "))
            .expect("rendered diagnostic must include an indented required detail line");
        assert!(
            !rendered_required.contains("  "),
            "unexpected consecutive spaces in rendered required line for {neg_req}: {:?}",
            rendered_required
        );
        assert_eq!(
            diag.span,
            prog.functions()[0].as_verified().unwrap().requires.span,
            "for {neg_req}"
        );
    }
}
