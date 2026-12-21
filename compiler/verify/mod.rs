use std::collections::BTreeMap;

use crate::diagnostics::Diagnostic;
use crate::hir::{
    BinaryOp, BindingId, ExprKind, FieldId, Program, RangeType, RecordBinding, Statement,
    TypedExpr, VerifiedAssignOp, VerifiedFunction,
};
use crate::lexer::Span;

#[derive(Debug, Default)]
pub struct VerificationReport {
    pub diagnostics: Vec<Diagnostic>,
    pub functions_proven: usize,
    pub calls_checked: usize,
    pub final_values: BTreeMap<String, i64>,
}

type VerificationResult<T = ()> = Result<T, Box<Diagnostic>>;

/// Convenience API for callers that only need diagnostics.
pub fn verify(program: &Program) -> Vec<Diagnostic> {
    verify_report(program).diagnostics
}

/// Establish only the documented straight-line integer prototype obligations.
/// Input must be canonical typed HIR produced by the resolver.
pub fn verify_report(program: &Program) -> VerificationReport {
    let mut report = VerificationReport::default();
    // Prove each verified body, even when uncalled. Ordinary functions are frontend-only.
    for function in program.functions().iter().filter_map(|f| f.as_verified()) {
        match prove_function(program, function) {
            Ok(()) => report.functions_proven += 1,
            Err(error) => report.diagnostics.push(*error),
        }
    }
    if !report.diagnostics.is_empty() {
        return report;
    }

    let mut values = BTreeMap::<BindingId, i64>::new();
    for statement in &program.statements {
        let result = match statement {
            Statement::Binding(id) => {
                let binding = program.binding(*id);
                validate_binding(program, binding).map(|()| {
                    values.insert(*id, binding.value);
                    report
                        .final_values
                        .insert(binding.name.clone(), binding.value);
                })
            }
            Statement::Call(call) => check_call(program, call, &mut values).map(|()| {
                report.calls_checked += 1;
                report.final_values.insert(
                    program.binding(call.binding).name.clone(),
                    values[&call.binding],
                );
            }),
        };
        if let Err(error) = result {
            report.diagnostics.push(*error);
            // Do not reason about later calls with stale state after a failure.
            break;
        }
    }
    report
}

fn semantic_error(
    span: Span,
    message: impl Into<String>,
    detail: impl Into<String>,
) -> Box<Diagnostic> {
    Diagnostic::semantic(span, message, detail).into()
}

// Supported affine precondition shapes clipping the state-by-amount input box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProofRequires {
    // Depletion bound: amount <= state.field (half-plane y <= x).
    AmountAtMostState,
    // Floor depletion bound: amount <= state.field - floor or
    // floor <= state.field - amount (half-plane x - y >= floor), gated to
    // non-negative floor literals at source contract admission and retaining
    // the written inequality orientation for counterexamples and call checks.
    FloorDepletion { floor: i64, amount_on_left: bool },
    // Replenishment bound: state.field + amount <= ceiling or
    // amount + state.field <= ceiling (half-plane x + y <= ceiling), retaining
    // written operand order for counterexample and call-harness diagnostics.
    SumAtMostLiteral { ceiling: i64, state_first: bool },
}

impl ProofRequires {
    // Format the satisfied precondition witness line for counterexample output.
    fn satisfied_fact(self, state: i128, amount: i128) -> String {
        match self {
            Self::AmountAtMostState => format!("{amount} <= {state} is true"),
            Self::FloorDepletion {
                floor,
                amount_on_left: true,
            } => format!("{amount} <= {state} - {floor} is true"),
            Self::FloorDepletion {
                floor,
                amount_on_left: false,
            } => format!("{floor} <= {state} - {amount} is true"),
            Self::SumAtMostLiteral {
                ceiling,
                state_first: true,
            } => format!("{state} + {amount} <= {ceiling} is true"),
            Self::SumAtMostLiteral {
                ceiling,
                state_first: false,
            } => format!("{amount} + {state} <= {ceiling} is true"),
        }
    }
}

// Supported affine postcondition shapes relating exit state to entry state and amount.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProofEnsures {
    // Depletion postcondition: state.field == old(state.field) - amount.
    SubtractAmount,
    // Replenishment postcondition: state.field == old(state.field) + amount
    // or state.field == amount + old(state.field).
    AddAmount,
}

// Compute the exact integral vertices of the state-by-amount rectangle clipped
// by the affine precondition half-plane. Because every supported intermediate
// assignment and postcondition is affine and every intersection of y == x or
// x + y == C with integer rectangle edges is integral, an affine bound or
// equality holds over all admissible integer inputs if and only if it holds at
// every vertex of this convex polygon.
fn input_vertices(
    state: &RangeType,
    amount: &RangeType,
    requires: ProofRequires,
) -> Vec<(i128, i128)> {
    let x_min = i128::from(state.min);
    let x_max = i128::from(state.max);
    let y_min = i128::from(amount.min);
    let y_max = i128::from(amount.max);
    let mut points = Vec::new();

    match requires {
        ProofRequires::AmountAtMostState => {
            for x in [x_min, x_max] {
                for y in [y_min, y_max] {
                    if y <= x {
                        points.push((x, y));
                    }
                }
            }
            for value in [x_min, x_max, y_min, y_max] {
                if value >= x_min && value <= x_max && value >= y_min && value <= y_max {
                    points.push((value, value));
                }
            }
        }
        ProofRequires::FloorDepletion { floor, .. } => {
            let f = i128::from(floor);
            // Collect all rectangle corners inside the half-plane x - y >= f.
            for x in [x_min, x_max] {
                for y in [y_min, y_max] {
                    if x - y >= f {
                        points.push((x, y));
                    }
                }
            }
            // Intersect x - y == f with vertical rectangle edges x == x_min and x == x_max.
            for x in [x_min, x_max] {
                let y = x - f;
                if y >= y_min && y <= y_max {
                    points.push((x, y));
                }
            }
            // Intersect x - y == f with horizontal rectangle edges y == y_min and y == y_max.
            for y in [y_min, y_max] {
                let x = y + f;
                if x >= x_min && x <= x_max {
                    points.push((x, y));
                }
            }
        }
        ProofRequires::SumAtMostLiteral { ceiling, .. } => {
            let c = i128::from(ceiling);
            // Collect all rectangle corners inside the half-plane x + y <= c.
            for x in [x_min, x_max] {
                for y in [y_min, y_max] {
                    if x + y <= c {
                        points.push((x, y));
                    }
                }
            }
            // Intersect x + y == c with vertical rectangle edges x == x_min and x == x_max.
            for x in [x_min, x_max] {
                let y = c - x;
                if y >= y_min && y <= y_max {
                    points.push((x, y));
                }
            }
            // Intersect x + y == c with horizontal rectangle edges y == y_min and y == y_max.
            for y in [y_min, y_max] {
                let x = c - y;
                if x >= x_min && x <= x_max {
                    points.push((x, y));
                }
            }
        }
    }

    points.sort_unstable();
    points.dedup();
    points
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operand {
    Parameter,
    Literal(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProofStep {
    op: VerifiedAssignOp,
    operand: Operand,
    span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProofSpec {
    requires: ProofRequires,
    ensures: ProofEnsures,
    body: Vec<ProofStep>,
}

// Construct a semantic diagnostic for well-typed expressions outside the
// specialized affine depletion and replenishment verifier subset, keeping
// single-spaced prose in the rendered required detail.
fn unsupported(expression: &TypedExpr, role: &str) -> Box<Diagnostic> {
    semantic_error(
        expression.span,
        "well-typed expression is not yet supported by the prototype verifier",
        format!(
            "unsupported {role}; this verifier requires amount <= state.field, \
             amount <= state.field - F or F <= state.field - amount (for non-negative integer literal F >= 0), or \
             state.field + amount <= C (or amount + state.field <= C), \
             state.field == old(state.field) - amount or \
             state.field == old(state.field) + amount (or amount + old(state.field)), \
             and += or -= body operands that are the amount parameter or an integer literal"
        ),
    )
}
fn is_amount(expression: &TypedExpr, function: &VerifiedFunction) -> bool {
    matches!(expression.kind, ExprKind::Parameter(id) if id == function.amount_param.parameter)
}
fn is_state(
    expression: &TypedExpr,
    function: &VerifiedFunction,
    field: FieldId,
    old: bool,
) -> bool {
    let access = match (&expression.kind, old) {
        (ExprKind::FieldAccess(access), false) | (ExprKind::OldField(access), true) => access,
        _ => return false,
    };
    access.parameter == function.state_param && access.field == field
}
// Recognize the authorized depletion and replenishment proof shapes directly on
// resolved IDs without algebraic rewriting or general solver normalization.
fn proof_spec(program: &Program, function: &VerifiedFunction) -> VerificationResult<ProofSpec> {
    let fields = &program.record(function.state_type).fields;
    if fields.len() != 1 {
        return Err(semantic_error(
            function.span,
            "unsupported multi-field state in prototype verifier",
            "the specialized proof requires exactly one named-range state field",
        ));
    }
    let field = fields[0];
    let requires = match &function.requires.kind {
        ExprKind::Binary {
            op: BinaryOp::LessEqual,
            left,
            right,
        } if is_amount(left, function) && is_state(right, function, field, false) => {
            Some(ProofRequires::AmountAtMostState)
        }
        ExprKind::Binary {
            op: BinaryOp::LessEqual,
            left,
            right,
        } => match (&left.kind, &right.kind) {
            // Floor depletion form: amount <= state.field - F for non-negative F (F >= 0).
            // Negative integer literal floors fall through to None and fail closed via unsupported.
            (
                _,
                ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    left: diff_left,
                    right: diff_right,
                },
            ) if is_amount(left, function) && is_state(diff_left, function, field, false) => {
                match &diff_right.kind {
                    ExprKind::IntegerLiteral(floor) if *floor >= 0 => {
                        Some(ProofRequires::FloorDepletion {
                            floor: *floor,
                            amount_on_left: true,
                        })
                    }
                    _ => None,
                }
            }
            // Floor depletion form: F <= state.field - amount for non-negative F (F >= 0).
            // Negative integer literal floors fall through to None and fail closed via unsupported.
            (
                ExprKind::IntegerLiteral(floor),
                ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    left: diff_left,
                    right: diff_right,
                },
            ) if *floor >= 0
                && is_state(diff_left, function, field, false)
                && is_amount(diff_right, function) =>
            {
                Some(ProofRequires::FloorDepletion {
                    floor: *floor,
                    amount_on_left: false,
                })
            }
            (
                ExprKind::Binary {
                    op: BinaryOp::Add,
                    left: sum_left,
                    right: sum_right,
                },
                ExprKind::IntegerLiteral(ceiling),
            ) => {
                if is_state(sum_left, function, field, false) && is_amount(sum_right, function) {
                    Some(ProofRequires::SumAtMostLiteral {
                        ceiling: *ceiling,
                        state_first: true,
                    })
                } else if is_amount(sum_left, function)
                    && is_state(sum_right, function, field, false)
                {
                    Some(ProofRequires::SumAtMostLiteral {
                        ceiling: *ceiling,
                        state_first: false,
                    })
                } else {
                    None
                }
            }
            _ => None,
        },
        _ => None,
    }
    .ok_or_else(|| unsupported(&function.requires, "requires expression"))?;

    let ensures = match &function.ensures.kind {
        ExprKind::Binary {
            op: BinaryOp::Equal,
            left,
            right,
        } if is_state(left, function, field, false) => match &right.kind {
            ExprKind::Binary {
                op: BinaryOp::Subtract,
                left: rhs_left,
                right: rhs_right,
            } if is_state(rhs_left, function, field, true) && is_amount(rhs_right, function) => {
                Some(ProofEnsures::SubtractAmount)
            }
            ExprKind::Binary {
                op: BinaryOp::Add,
                left: rhs_left,
                right: rhs_right,
            } if (is_state(rhs_left, function, field, true) && is_amount(rhs_right, function))
                || (is_amount(rhs_left, function)
                    && is_state(rhs_right, function, field, true)) =>
            {
                Some(ProofEnsures::AddAmount)
            }
            _ => None,
        },
        _ => None,
    }
    .ok_or_else(|| unsupported(&function.ensures, "ensures expression"))?;

    let mut body = Vec::new();
    for statement in &function.body {
        let op_name = statement.op.diagnostic_name();
        if statement.target.parameter != function.state_param || statement.target.field != field {
            return Err(semantic_error(
                statement.target.span,
                "well-typed expression is not yet supported by the prototype verifier",
                format!(
                    "the {op_name} target must be this function's resolved mutable state field"
                ),
            ));
        }
        let operand = match statement.operand.kind {
            ExprKind::Parameter(id) if id == function.amount_param.parameter => Operand::Parameter,
            ExprKind::IntegerLiteral(value) => Operand::Literal(value),
            _ => {
                let role = format!("{op_name} operand");
                return Err(unsupported(&statement.operand, &role));
            }
        };
        body.push(ProofStep {
            op: statement.op,
            operand,
            span: statement.span,
        });
    }
    Ok(ProofSpec {
        requires,
        ensures,
        body,
    })
}
fn prove_function(program: &Program, function: &VerifiedFunction) -> VerificationResult {
    let spec = proof_spec(program, function)?;
    let state = program.range(
        program
            .field(program.record(function.state_type).fields[0])
            .range_type()
            .expect("verified field is range"),
    );
    let amount = program.range(function.amount_param.ty);
    prove_affine_spec(
        program,
        function,
        state,
        amount,
        spec.requires,
        spec.ensures,
        &spec.body,
    )
}

// Private numerical kernel retained for direct depletion unit tests while
// delegating to the unified affine polygon-vertex prover.
#[cfg(test)]
fn prove_affine_function(
    program: &Program,
    function: &VerifiedFunction,
    state: &RangeType,
    amount: &RangeType,
    body: &[ProofStep],
) -> VerificationResult {
    prove_affine_spec(
        program,
        function,
        state,
        amount,
        ProofRequires::AmountAtMostState,
        ProofEnsures::SubtractAmount,
        body,
    )
}

// Unified exact i128 polygon-vertex prover for affine depletion and replenishment
// contracts. Source-language nominal compatibility is checked before this kernel
// is reached; unit tests can vary numeric domains and contract bounds directly.
fn prove_affine_spec(
    program: &Program,
    function: &VerifiedFunction,
    state: &RangeType,
    amount: &RangeType,
    requires: ProofRequires,
    ensures: ProofEnsures,
    body: &[ProofStep],
) -> VerificationResult {
    let vertices = input_vertices(state, amount, requires);
    if vertices.is_empty() {
        return Err(semantic_error(
            function.requires.span,
            "precondition has no admissible inputs",
            "this prototype requires a nonempty input domain rather than reporting a vacuous proof",
        ));
    }
    let mut current: Vec<i128> = vertices.iter().map(|(x, _)| *x).collect();
    for statement in body {
        for (index, &(initial, input_amount)) in vertices.iter().enumerate() {
            let operand = match &statement.operand {
                Operand::Parameter => input_amount,
                Operand::Literal(value) => i128::from(*value),
            };
            // Current state and operand both fit signed i64 prior to this step,
            // so exact i128 arithmetic never overflows on the host.
            let (next, overflow_message) = match statement.op {
                VerifiedAssignOp::Add => (
                    current[index] + operand,
                    "addition overflow cannot be excluded",
                ),
                VerifiedAssignOp::Subtract => (
                    current[index] - operand,
                    "subtraction overflow cannot be excluded",
                ),
            };
            if next < i128::from(i64::MIN) || next > i128::from(i64::MAX) {
                return Err(proof_failure(
                    program,
                    function,
                    requires,
                    statement.span,
                    overflow_message,
                    initial,
                    input_amount,
                    next,
                ));
            }
            if next < i128::from(state.min) || next > i128::from(state.max) {
                return Err(proof_failure(
                    program,
                    function,
                    requires,
                    statement.span,
                    "field range preservation cannot be established",
                    initial,
                    input_amount,
                    next,
                ));
            }
            current[index] = next;
        }
    }
    for (index, &(initial, input_amount)) in vertices.iter().enumerate() {
        let expected = match ensures {
            ProofEnsures::SubtractAmount => initial - input_amount,
            ProofEnsures::AddAmount => initial + input_amount,
        };
        if current[index] != expected {
            return Err(proof_failure(
                program,
                function,
                requires,
                function.ensures.span,
                "postcondition cannot be established",
                initial,
                input_amount,
                current[index],
            ));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn proof_failure(
    program: &Program,
    function: &VerifiedFunction,
    requires: ProofRequires,
    span: Span,
    message: &str,
    state: i128,
    amount: i128,
    actual: i128,
) -> Box<Diagnostic> {
    Diagnostic {
        message: message.into(),
        span,
        required: format!(
            "`{}` must preserve its field range and establish its postcondition for every input satisfying requires",
            function.name
        ),
        known: vec![
            format!(
                "old({}.{}) == {state}",
                program.parameter(function.state_param).name,
                program.field(program.record(function.state_type).fields[0]).name
            ),
            format!(
                "{} == {amount}",
                program.parameter(function.amount_param.parameter).name
            ),
            requires.satisfied_fact(state, amount),
            format!("computed field value == {actual}"),
        ],
        conclusion: "admissible counterexample; this function has not been verified".into(),
    }
    .into()
}

fn validate_binding(program: &Program, binding: &RecordBinding) -> VerificationResult {
    let fields = &program.record(binding.record_type).fields;
    if fields.len() != 1 || fields[0] != binding.field {
        return Err(semantic_error(
            binding.span,
            "unsupported multi-field state in prototype harness",
            "harness bindings require exactly one canonical named-range state field",
        ));
    }
    let field = &program.field(binding.field).name;
    let range = program.range(
        program
            .field(binding.field)
            .range_type()
            .expect("verified field is range"),
    );
    if binding.value < range.min || binding.value > range.max {
        return Err(Diagnostic {
            message: "range constraint cannot be established".into(),
            span: binding.span,
            required: format!(
                "{} <= {}.{} <= {}",
                range.min, binding.name, field, range.max
            ),
            known: vec![format!("{}.{} == {}", binding.name, field, binding.value)],
            conclusion: format!("{} is outside {}..{}", binding.value, range.min, range.max),
        }
        .into());
    }
    Ok(())
}

fn check_call(
    program: &Program,
    call: &crate::hir::Call,
    values: &mut BTreeMap<BindingId, i64>,
) -> VerificationResult {
    let Some(function) = program.function(call.function).as_verified() else {
        return Err(semantic_error(
            call.span,
            "top-level prototype calls require a verified function",
            "ordinary functions are frontend-only",
        ));
    };
    let binding = program.binding(call.binding);
    if binding.record_type != function.state_type {
        return Err(semantic_error(
            call.span,
            "record argument type mismatch",
            format!(
                "expected `{}`, found `{}`; record types are distinct",
                program.record(function.state_type).name,
                program.record(binding.record_type).name
            ),
        ));
    }
    if !binding.mutable {
        return Err(semantic_error(
            call.span,
            "cannot mutably borrow immutable binding",
            format!("declare `{}` with `let mut` or `let mutable`", binding.name),
        ));
    }
    let amount_range = program.range(function.amount_param.ty);
    if call.amount < amount_range.min || call.amount > amount_range.max {
        return Err(Diagnostic {
            message: "argument violates range constraint".into(),
            span: call.span,
            required: format!(
                "{} <= {} <= {}",
                amount_range.min,
                program.parameter(function.amount_param.parameter).name,
                amount_range.max
            ),
            known: vec![format!(
                "{} == {}",
                program.parameter(function.amount_param.parameter).name,
                call.amount
            )],
            conclusion: format!(
                "{} is outside {}..{}",
                call.amount, amount_range.min, amount_range.max
            ),
        }
        .into());
    }
    let spec = proof_spec(program, function)?;
    let initial = values[&call.binding];
    let amount_name = &program.parameter(function.amount_param.parameter).name;
    let field_name = &program
        .field(program.record(function.state_type).fields[0])
        .name;

    match spec.requires {
        ProofRequires::AmountAtMostState => {
            if call.amount > initial {
                return Err(Diagnostic {
                    message: "precondition cannot be established".into(),
                    span: call.span,
                    required: format!("{amount_name} <= {}.{}", binding.name, field_name),
                    known: vec![
                        format!("{amount_name} == {}", call.amount),
                        format!("{}.{} == {initial}", binding.name, field_name),
                    ],
                    conclusion: format!("{} <= {initial} is false", call.amount),
                }
                .into());
            }
        }
        ProofRequires::FloorDepletion {
            floor,
            amount_on_left,
        } => {
            if i128::from(initial) - i128::from(call.amount) < i128::from(floor) {
                let (required, known, conclusion) = if amount_on_left {
                    (
                        format!("{amount_name} <= {}.{} - {floor}", binding.name, field_name),
                        vec![
                            format!("{amount_name} == {}", call.amount),
                            format!("{}.{} == {initial}", binding.name, field_name),
                        ],
                        format!("{} <= {initial} - {floor} is false", call.amount),
                    )
                } else {
                    (
                        format!("{floor} <= {}.{} - {amount_name}", binding.name, field_name),
                        vec![
                            format!("{}.{} == {initial}", binding.name, field_name),
                            format!("{amount_name} == {}", call.amount),
                        ],
                        format!("{floor} <= {initial} - {} is false", call.amount),
                    )
                };
                return Err(Diagnostic {
                    message: "precondition cannot be established".into(),
                    span: call.span,
                    required,
                    known,
                    conclusion,
                }
                .into());
            }
        }
        ProofRequires::SumAtMostLiteral {
            ceiling,
            state_first,
        } => {
            if i128::from(initial) + i128::from(call.amount) > i128::from(ceiling) {
                let (required, known, conclusion) = if state_first {
                    (
                        format!(
                            "{}.{} + {amount_name} <= {ceiling}",
                            binding.name, field_name
                        ),
                        vec![
                            format!("{}.{} == {initial}", binding.name, field_name),
                            format!("{amount_name} == {}", call.amount),
                        ],
                        format!("{initial} + {} <= {ceiling} is false", call.amount),
                    )
                } else {
                    (
                        format!(
                            "{amount_name} + {}.{} <= {ceiling}",
                            binding.name, field_name
                        ),
                        vec![
                            format!("{amount_name} == {}", call.amount),
                            format!("{}.{} == {initial}", binding.name, field_name),
                        ],
                        format!("{} + {initial} <= {ceiling} is false", call.amount),
                    )
                };
                return Err(Diagnostic {
                    message: "precondition cannot be established".into(),
                    span: call.span,
                    required,
                    known,
                    conclusion,
                }
                .into());
            }
        }
    }

    // Modular reasoning updates harness state strictly from the proven callee postcondition.
    let next = match spec.ensures {
        ProofEnsures::SubtractAmount => initial.checked_sub(call.amount).ok_or_else(|| {
            semantic_error(
                call.span,
                "subtraction overflow",
                "the checked subtraction must fit signed i64",
            )
        })?,
        ProofEnsures::AddAmount => initial.checked_add(call.amount).ok_or_else(|| {
            semantic_error(
                call.span,
                "addition overflow",
                "the checked addition must fit signed i64",
            )
        })?,
    };
    values.insert(call.binding, next);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Independent finite model checks the universal proof over many small domains.
    /// It enumerates every admissible input and every intermediate assignment,
    /// rather than reconstructing the verifier's polygon/vertex implementation.
    #[test]
    fn affine_proofs_match_exhaustive_execution_on_small_domains() {
        let prototype =
            crate::compile_source(include_str!("../../examples/battery_ok.bow")).unwrap();
        let template = prototype.functions[0].as_verified().unwrap();
        let mut combinations = 0;
        let bodies: &[&[Option<i64>]] = &[
            &[],
            &[None],
            &[Some(0)],
            &[Some(1)],
            &[Some(-1)],
            &[None, None],
            &[Some(1), Some(-1), None],
            &[None, Some(1), Some(-1)],
        ];
        for low in -2..=2 {
            for high in low..=2 {
                for amount_low in -2..=2 {
                    for amount_high in amount_low..=2 {
                        for body in bodies {
                            let mut has_inputs = false;
                            let mut valid = true;
                            for initial in low..=high {
                                for amount in amount_low..=amount_high {
                                    if amount > initial {
                                        continue;
                                    }
                                    has_inputs = true;
                                    let mut current = initial;
                                    for operand in *body {
                                        current -= operand.unwrap_or(amount);
                                        valid &= current >= low && current <= high;
                                    }
                                    valid &= current == initial - amount;
                                }
                            }
                            let state = RangeType {
                                id: prototype
                                    .field(prototype.record(template.state_type).fields[0])
                                    .range_type()
                                    .unwrap(),
                                name: "State".into(),
                                min: low,
                                max: high,
                                parent: None,
                                origin: crate::hir::DeclarationOrigin::Source(template.span),
                            };
                            let amount = RangeType {
                                id: template.amount_param.ty,
                                name: "Amount".into(),
                                min: amount_low,
                                max: amount_high,
                                parent: None,
                                origin: crate::hir::DeclarationOrigin::Source(template.span),
                            };
                            let proof_body: Vec<ProofStep> = body
                                .iter()
                                .map(|operand| ProofStep {
                                    op: VerifiedAssignOp::Subtract,
                                    operand: match operand {
                                        Some(value) => Operand::Literal(*value),
                                        None => Operand::Parameter,
                                    },
                                    span: template.body[0].span,
                                })
                                .collect();
                            let case = format!("state={low}..{high}, amount={amount_low}..{amount_high}, body={body:?}");
                            assert_eq!(
                                prove_affine_function(
                                    &prototype,
                                    template,
                                    &state,
                                    &amount,
                                    &proof_body
                                )
                                .is_ok(),
                                has_inputs && valid,
                                "{case}"
                            );
                            combinations += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(combinations, 1_800);
    }

    #[test]
    fn numerical_kernel_preserves_extreme_and_empty_domain_coverage() {
        let program = crate::compile_source(include_str!("../../examples/battery_ok.bow")).unwrap();
        let function = program.functions[0].as_verified().unwrap();
        let body = proof_spec(&program, function).unwrap().body;
        let full = RangeType {
            id: function.amount_param.ty,
            name: "Full".into(),
            min: i64::MIN,
            max: i64::MAX,
            parent: None,
            origin: crate::hir::DeclarationOrigin::Source(function.span),
        };
        let zero = RangeType {
            id: function.amount_param.ty,
            name: "Zero".into(),
            min: 0,
            max: 0,
            parent: None,
            origin: crate::hir::DeclarationOrigin::Source(function.span),
        };
        assert!(prove_affine_function(&program, function, &full, &zero, &body).is_ok());
        let small = RangeType {
            id: function.amount_param.ty,
            name: "Small".into(),
            min: 0,
            max: 100,
            parent: None,
            origin: crate::hir::DeclarationOrigin::Source(function.span),
        };
        let too_much = RangeType {
            id: function.amount_param.ty,
            name: "TooMuch".into(),
            min: 101,
            max: 200,
            parent: None,
            origin: crate::hir::DeclarationOrigin::Source(function.span),
        };
        let error =
            prove_affine_function(&program, function, &small, &too_much, &body).unwrap_err();
        assert_eq!(error.message, "precondition has no admissible inputs");
    }
    #[test]
    fn unsupported_multi_field_verified_and_harness_state_is_gated_before_scalar_selection() {
        let p = crate::compile_source(include_str!("../../examples/battery_ok.bow")).unwrap();
        let original = verify_report(&p);
        assert_eq!((original.functions_proven, original.calls_checked), (1, 1));
        let mut multiple = p.clone();
        let mut second = multiple.fields[0].clone();
        second.id = crate::hir::FieldId(multiple.fields.len());
        second.name = "second".into();
        multiple.records[0].fields.push(second.id);
        multiple.fields.push(second);
        let report = verify_report(&multiple);
        assert_eq!((report.functions_proven, report.calls_checked), (0, 0));
        assert!(report.diagnostics[0]
            .message
            .contains("unsupported multi-field state"));
        assert!(validate_binding(&multiple, &multiple.bindings[0])
            .unwrap_err()
            .message
            .contains("unsupported multi-field state"));
        assert_eq!(
            (
                verify_report(&p).functions_proven,
                verify_report(&p).calls_checked
            ),
            (1, 1)
        );
    }

    // Cross-check the exact polygon-vertex replenishment prover against brute-force
    // enumeration of every integer pair in small signed domains across ceilings
    // and mixed += and -= straight-line statement sequences.
    #[test]
    fn replenishment_proofs_match_exhaustive_execution_on_small_domains() {
        let prototype =
            crate::compile_source(include_str!("../../examples/battery_ok.bow")).unwrap();
        let template = prototype.functions[0].as_verified().unwrap();
        let bodies: &[&[(VerifiedAssignOp, Option<i64>)]] = &[
            &[],
            &[(VerifiedAssignOp::Add, None)],
            &[(VerifiedAssignOp::Add, Some(0))],
            &[(VerifiedAssignOp::Add, Some(1))],
            &[(VerifiedAssignOp::Subtract, Some(-1))],
            &[
                (VerifiedAssignOp::Add, Some(1)),
                (VerifiedAssignOp::Add, None),
                (VerifiedAssignOp::Subtract, Some(1)),
            ],
            &[
                (VerifiedAssignOp::Add, None),
                (VerifiedAssignOp::Subtract, Some(1)),
                (VerifiedAssignOp::Add, Some(1)),
            ],
        ];
        let mut checked_cases = 0usize;
        for low in -2..=2 {
            for high in low..=2 {
                for amount_low in -2..=2 {
                    for amount_high in amount_low..=2 {
                        for ceiling in -3..=3 {
                            for body in bodies {
                                let mut has_inputs = false;
                                let mut valid = true;
                                for initial in low..=high {
                                    for amount in amount_low..=amount_high {
                                        if initial + amount > ceiling {
                                            continue;
                                        }
                                        has_inputs = true;
                                        let mut current = initial;
                                        for &(op, operand) in *body {
                                            let rhs = operand.unwrap_or(amount);
                                            match op {
                                                VerifiedAssignOp::Add => current += rhs,
                                                VerifiedAssignOp::Subtract => current -= rhs,
                                            }
                                            valid &= current >= low && current <= high;
                                        }
                                        valid &= current == initial + amount;
                                    }
                                }
                                let state = RangeType {
                                    id: prototype
                                        .field(prototype.record(template.state_type).fields[0])
                                        .range_type()
                                        .unwrap(),
                                    name: "State".into(),
                                    min: low,
                                    max: high,
                                    parent: None,
                                    origin: crate::hir::DeclarationOrigin::Source(template.span),
                                };
                                let amount = RangeType {
                                    id: template.amount_param.ty,
                                    name: "Amount".into(),
                                    min: amount_low,
                                    max: amount_high,
                                    parent: None,
                                    origin: crate::hir::DeclarationOrigin::Source(template.span),
                                };
                                let proof_body: Vec<ProofStep> = body
                                    .iter()
                                    .map(|&(op, operand)| ProofStep {
                                        op,
                                        operand: match operand {
                                            Some(value) => Operand::Literal(value),
                                            None => Operand::Parameter,
                                        },
                                        span: template.body[0].span,
                                    })
                                    .collect();
                                for state_first in [true, false] {
                                    let requires = ProofRequires::SumAtMostLiteral {
                                        ceiling,
                                        state_first,
                                    };
                                    let outcome = prove_affine_spec(
                                        &prototype,
                                        template,
                                        &state,
                                        &amount,
                                        requires,
                                        ProofEnsures::AddAmount,
                                        &proof_body,
                                    );
                                    assert_eq!(
                                        outcome.is_ok(),
                                        has_inputs && valid,
                                        "state={low}..{high}, amount={amount_low}..{amount_high}, ceiling={ceiling}, state_first={state_first}, body={body:?}"
                                    );
                                    checked_cases += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(checked_cases, 22_050);
    }

    // Cross-check the exact polygon-vertex floor-depletion prover against brute-force
    // enumeration of every integer pair in small signed domains across signed floors,
    // both written precondition orientations, and mixed += and -= body sequences.
    #[test]
    fn floor_depletion_proofs_match_exhaustive_execution_on_small_domains() {
        let prototype =
            crate::compile_source(include_str!("../../examples/battery_ok.bow")).unwrap();
        let template = prototype.functions[0].as_verified().unwrap();
        let bodies: &[&[(VerifiedAssignOp, Option<i64>)]] = &[
            &[],
            &[(VerifiedAssignOp::Subtract, None)],
            &[(VerifiedAssignOp::Subtract, Some(0))],
            &[(VerifiedAssignOp::Subtract, Some(1))],
            &[(VerifiedAssignOp::Add, Some(-1))],
            &[
                (VerifiedAssignOp::Subtract, Some(1)),
                (VerifiedAssignOp::Subtract, None),
                (VerifiedAssignOp::Add, Some(1)),
            ],
            &[
                (VerifiedAssignOp::Subtract, None),
                (VerifiedAssignOp::Add, Some(1)),
                (VerifiedAssignOp::Subtract, Some(1)),
            ],
        ];
        let mut checked_cases = 0usize;
        for low in -2..=2 {
            for high in low..=2 {
                for amount_low in -2..=2 {
                    for amount_high in amount_low..=2 {
                        for floor in -3..=3 {
                            for body in bodies {
                                let mut has_inputs = false;
                                let mut valid = true;
                                for initial in low..=high {
                                    for amount in amount_low..=amount_high {
                                        if initial - amount < floor {
                                            continue;
                                        }
                                        has_inputs = true;
                                        let mut current = initial;
                                        for &(op, operand) in *body {
                                            let rhs = operand.unwrap_or(amount);
                                            match op {
                                                VerifiedAssignOp::Add => current += rhs,
                                                VerifiedAssignOp::Subtract => current -= rhs,
                                            }
                                            valid &= current >= low && current <= high;
                                        }
                                        valid &= current == initial - amount;
                                    }
                                }
                                let state = RangeType {
                                    id: prototype
                                        .field(prototype.record(template.state_type).fields[0])
                                        .range_type()
                                        .unwrap(),
                                    name: "State".into(),
                                    min: low,
                                    max: high,
                                    parent: None,
                                    origin: crate::hir::DeclarationOrigin::Source(template.span),
                                };
                                let amount = RangeType {
                                    id: template.amount_param.ty,
                                    name: "Amount".into(),
                                    min: amount_low,
                                    max: amount_high,
                                    parent: None,
                                    origin: crate::hir::DeclarationOrigin::Source(template.span),
                                };
                                let proof_body: Vec<ProofStep> = body
                                    .iter()
                                    .map(|&(op, operand)| ProofStep {
                                        op,
                                        operand: match operand {
                                            Some(value) => Operand::Literal(value),
                                            None => Operand::Parameter,
                                        },
                                        span: template.body[0].span,
                                    })
                                    .collect();
                                for amount_on_left in [true, false] {
                                    let requires = ProofRequires::FloorDepletion {
                                        floor,
                                        amount_on_left,
                                    };
                                    let outcome = prove_affine_spec(
                                        &prototype,
                                        template,
                                        &state,
                                        &amount,
                                        requires,
                                        ProofEnsures::SubtractAmount,
                                        &proof_body,
                                    );
                                    assert_eq!(
                                        outcome.is_ok(),
                                        has_inputs && valid,
                                        "state={low}..{high}, amount={amount_low}..{amount_high}, floor={floor}, amount_on_left={amount_on_left}, body={body:?}"
                                    );
                                    checked_cases += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(checked_cases, 22_050);
    }
}
