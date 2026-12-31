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

    // Track concrete per-field values across top-level verification harness calls.
    let mut values = BTreeMap::<(BindingId, FieldId), i64>::new();
    for statement in &program.statements {
        let result = match statement {
            Statement::Binding(id) => {
                let binding = program.binding(*id);
                validate_binding(program, binding).map(|()| {
                    for init in &binding.fields {
                        values.insert((*id, init.field), init.value);
                    }
                    record_final_binding_values(program, binding, &values, &mut report);
                })
            }
            Statement::Call(call) => check_call(program, call, &mut values).map(|()| {
                report.calls_checked += 1;
                let binding = program.binding(call.binding);
                record_final_binding_values(program, binding, &values, &mut report);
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

// Publish final harness values after construction or verified calls: single-field
// records retain their bare binding key for compatibility with existing callers,
// while multi-field records publish deterministic binding.field keys in canonical
// field declaration order.
fn record_final_binding_values(
    program: &Program,
    binding: &RecordBinding,
    values: &BTreeMap<(BindingId, FieldId), i64>,
    report: &mut VerificationReport,
) {
    let record_fields = &program.record(binding.record_type).fields;
    if record_fields.len() == 1 {
        let field_id = record_fields[0];
        if let Some(&value) = values.get(&(binding.id, field_id)) {
            report.final_values.insert(binding.name.clone(), value);
        }
    } else {
        for &field_id in record_fields {
            if let Some(&value) = values.get(&(binding.id, field_id)) {
                let key = format!("{}.{}", binding.name, program.field(field_id).name);
                report.final_values.insert(key, value);
            }
        }
    }
}

fn semantic_error(
    span: Span,
    message: impl Into<String>,
    detail: impl Into<String>,
) -> Box<Diagnostic> {
    Diagnostic::semantic(span, message, detail).into()
}

// Format a subtrahend so negative integer values never render adjacent minus signs.
fn format_subtrahend(value: i128) -> String {
    if value < 0 {
        format!("({value})")
    } else {
        value.to_string()
    }
}

// Format a sum of concrete integer field values in the author's written field order.
fn format_field_sum_values(fields: &[usize], state_values: &[i128]) -> String {
    fields
        .iter()
        .map(|&idx| state_values[idx].to_string())
        .collect::<Vec<_>>()
        .join(" + ")
}

// Format a sum of qualified binding.field names in the author's written field order.
fn format_field_sum_names(
    program: &Program,
    owner_name: &str,
    record_fields: &[FieldId],
    fields: &[usize],
) -> String {
    fields
        .iter()
        .map(|&idx| format!("{owner_name}.{}", program.field(record_fields[idx]).name))
        .collect::<Vec<_>>()
        .join(" + ")
}

// Supported affine precondition conjuncts over one or more bounded record fields
// and the verified function's range-typed amount parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RequiresClause {
    // Per-field depletion bound: amount <= state.field.
    FieldAmountAtMost {
        field: usize,
    },
    // Per-field non-negative floor depletion bound: amount <= state.field - floor
    // or floor <= state.field - amount.
    FieldFloorDepletion {
        field: usize,
        floor: i64,
        amount_on_left: bool,
    },
    // Per-field replenishment ceiling bound: state.field + amount <= ceiling or
    // amount + state.field <= ceiling.
    FieldSumAtMost {
        field: usize,
        ceiling: i64,
        state_first: bool,
    },
    // Constant lower bound on a single field: floor <= state.field.
    FieldAtLeastLiteral {
        field: usize,
        floor: i64,
    },
    // Constant upper bound on a single field: state.field <= ceiling.
    FieldAtMostLiteral {
        field: usize,
        ceiling: i64,
    },
    // Constant lower bound on the amount parameter: floor <= amount.
    AmountAtLeastLiteral {
        floor: i64,
    },
    // Constant upper bound on the amount parameter: amount <= ceiling.
    AmountAtMostLiteral {
        ceiling: i64,
    },
    // Constant lower bound on a sum of distinct fields: floor <= state.a + state.b.
    GroupAtLeastLiteral {
        fields: Vec<usize>,
        floor: i64,
    },
    // Constant upper bound on a sum of distinct fields: state.a + state.b <= ceiling.
    GroupAtMostLiteral {
        fields: Vec<usize>,
        ceiling: i64,
    },
    // Coupled depletion bound against a sum of distinct fields: amount <= state.a + state.b.
    GroupAmountAtMost {
        fields: Vec<usize>,
    },
    // Coupled floor depletion bound against a sum of distinct fields:
    // amount <= state.a + state.b - floor or floor <= state.a + state.b - amount.
    GroupFloorDepletion {
        fields: Vec<usize>,
        floor: i64,
        amount_on_left: bool,
    },
    // Coupled replenishment ceiling bound against a sum of distinct fields:
    // state.a + state.b + amount <= ceiling or amount + state.a + state.b <= ceiling.
    GroupSumAtMost {
        fields: Vec<usize>,
        ceiling: i64,
        state_first: bool,
    },
}

impl RequiresClause {
    // Render the concrete satisfied precondition witness line for counterexamples,
    // preserving the author's written operand order.
    fn satisfied_fact(&self, state: &[i128], amount: i128) -> String {
        match self {
            Self::FieldAmountAtMost { field } => {
                format!("{amount} <= {} is true", state[*field])
            }
            Self::FieldFloorDepletion {
                field,
                floor,
                amount_on_left: true,
            } => format!(
                "{amount} <= {} - {} is true",
                state[*field],
                format_subtrahend(i128::from(*floor))
            ),
            Self::FieldFloorDepletion {
                field,
                floor,
                amount_on_left: false,
            } => format!(
                "{floor} <= {} - {} is true",
                state[*field],
                format_subtrahend(amount)
            ),
            Self::FieldSumAtMost {
                field,
                ceiling,
                state_first: true,
            } => format!("{} + {amount} <= {ceiling} is true", state[*field]),
            Self::FieldSumAtMost {
                field,
                ceiling,
                state_first: false,
            } => format!("{amount} + {} <= {ceiling} is true", state[*field]),
            Self::FieldAtLeastLiteral { field, floor } => {
                format!("{floor} <= {} is true", state[*field])
            }
            Self::FieldAtMostLiteral { field, ceiling } => {
                format!("{} <= {ceiling} is true", state[*field])
            }
            Self::AmountAtLeastLiteral { floor } => format!("{floor} <= {amount} is true"),
            Self::AmountAtMostLiteral { ceiling } => format!("{amount} <= {ceiling} is true"),
            Self::GroupAtLeastLiteral { fields, floor } => {
                format!(
                    "{floor} <= {} is true",
                    format_field_sum_values(fields, state)
                )
            }
            Self::GroupAtMostLiteral { fields, ceiling } => {
                format!(
                    "{} <= {ceiling} is true",
                    format_field_sum_values(fields, state)
                )
            }
            Self::GroupAmountAtMost { fields } => {
                format!(
                    "{amount} <= {} is true",
                    format_field_sum_values(fields, state)
                )
            }
            Self::GroupFloorDepletion {
                fields,
                floor,
                amount_on_left: true,
            } => format!(
                "{amount} <= {} - {} is true",
                format_field_sum_values(fields, state),
                format_subtrahend(i128::from(*floor))
            ),
            Self::GroupFloorDepletion {
                fields,
                floor,
                amount_on_left: false,
            } => format!(
                "{floor} <= {} - {} is true",
                format_field_sum_values(fields, state),
                format_subtrahend(amount)
            ),
            Self::GroupSumAtMost {
                fields,
                ceiling,
                state_first: true,
            } => format!(
                "{} + {amount} <= {ceiling} is true",
                format_field_sum_values(fields, state)
            ),
            Self::GroupSumAtMost {
                fields,
                ceiling,
                state_first: false,
            } => format!(
                "{amount} + {} <= {ceiling} is true",
                format_field_sum_values(fields, state)
            ),
        }
    }

    // Check whether a concrete state vector and amount satisfy this precondition clause.
    fn holds(&self, state: &[i128], amount: i128) -> bool {
        match self {
            Self::FieldAmountAtMost { field } => amount <= state[*field],
            Self::FieldFloorDepletion { field, floor, .. } => {
                state[*field] - amount >= i128::from(*floor)
            }
            Self::FieldSumAtMost { field, ceiling, .. } => {
                state[*field] + amount <= i128::from(*ceiling)
            }
            Self::FieldAtLeastLiteral { field, floor } => state[*field] >= i128::from(*floor),
            Self::FieldAtMostLiteral { field, ceiling } => state[*field] <= i128::from(*ceiling),
            Self::AmountAtLeastLiteral { floor } => amount >= i128::from(*floor),
            Self::AmountAtMostLiteral { ceiling } => amount <= i128::from(*ceiling),
            Self::GroupAtLeastLiteral { fields, floor } => {
                fields.iter().map(|&i| state[i]).sum::<i128>() >= i128::from(*floor)
            }
            Self::GroupAtMostLiteral { fields, ceiling } => {
                fields.iter().map(|&i| state[i]).sum::<i128>() <= i128::from(*ceiling)
            }
            Self::GroupAmountAtMost { fields } => {
                amount <= fields.iter().map(|&i| state[i]).sum::<i128>()
            }
            Self::GroupFloorDepletion { fields, floor, .. } => {
                fields.iter().map(|&i| state[i]).sum::<i128>() - amount >= i128::from(*floor)
            }
            Self::GroupSumAtMost {
                fields, ceiling, ..
            } => fields.iter().map(|&i| state[i]).sum::<i128>() + amount <= i128::from(*ceiling),
        }
    }
}

// Supported affine postcondition conjuncts relating exit fields to entry fields,
// constants, and the amount parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SpannedEnsuresClause {
    kind: EnsuresClause,
    span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EnsuresClause {
    // Explicit frame preservation: state.field == old(state.field).
    FieldEqualOld { field: usize },
    // Per-field depletion postcondition: state.field == old(state.field) - amount.
    FieldSubAmount { field: usize },
    // Per-field replenishment postcondition: state.field == old(state.field) + amount
    // or state.field == amount + old(state.field).
    FieldAddAmount { field: usize },
    // Per-field constant subtraction postcondition: state.field == old(state.field) - delta.
    FieldSubLiteral { field: usize, delta: i64 },
    // Per-field constant addition postcondition: state.field == old(state.field) + delta
    // or state.field == delta + old(state.field).
    FieldAddLiteral { field: usize, delta: i64 },
    // Per-field exit lower bound: floor <= state.field.
    FieldAtLeastLiteral { field: usize, floor: i64 },
    // Per-field exit upper bound: state.field <= ceiling.
    FieldAtMostLiteral { field: usize, ceiling: i64 },
    // Coupled exit sum lower bound: floor <= state.a + state.b.
    GroupAtLeastLiteral { fields: Vec<usize>, floor: i64 },
    // Coupled exit sum upper bound: state.a + state.b <= ceiling.
    GroupAtMostLiteral { fields: Vec<usize>, ceiling: i64 },
    // Coupled sum conservation postcondition: state.a + state.b == old(state.a) + old(state.b).
    GroupEqualOld { fields: Vec<usize> },
    // Coupled sum depletion postcondition:
    // state.a + state.b == old(state.a) + old(state.b) - amount.
    GroupSubAmount { fields: Vec<usize> },
    // Coupled sum replenishment postcondition:
    // state.a + state.b == old(state.a) + old(state.b) + amount.
    GroupAddAmount { fields: Vec<usize> },
    // Coupled sum constant subtraction postcondition:
    // state.a + state.b == old(state.a) + old(state.b) - delta.
    GroupSubLiteral { fields: Vec<usize>, delta: i64 },
    // Coupled sum constant addition postcondition:
    // state.a + state.b == old(state.a) + old(state.b) + delta.
    GroupAddLiteral { fields: Vec<usize>, delta: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operand {
    Parameter,
    Literal(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MultiProofStep {
    field: usize,
    op: VerifiedAssignOp,
    operand: Operand,
    span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProofSpec {
    requires: Vec<RequiresClause>,
    ensures: Vec<SpannedEnsuresClause>,
    body: Vec<MultiProofStep>,
}

// Construct a semantic diagnostic for well-typed expressions outside the
// specialized affine verifier subset, keeping single-spaced prose in the
// rendered required detail.
fn unsupported(expression: &TypedExpr, role: &str) -> Box<Diagnostic> {
    semantic_error(
        expression.span,
        "well-typed expression is not yet supported by the prototype verifier",
        format!(
            "unsupported {role}; this verifier requires top-level && conjunctions of \
             amount <= state.field, amount <= state.field - F or F <= state.field - amount \
             (for non-negative integer literal F >= 0), state.field + amount <= C \
             (or amount + state.field <= C), constant field or amount bounds, or disjoint \
             multi-field sum bounds in requires; state.field == old(state.field), \
             state.field == old(state.field) +/- amount (or +/- K), constant exit bounds, or \
             coupled multi-field sum bounds and equalities in ensures; and += or -= body \
             operands that are the amount parameter or an integer literal"
        ),
    )
}

fn is_amount(expression: &TypedExpr, function: &VerifiedFunction) -> bool {
    matches!(expression.kind, ExprKind::Parameter(id) if id == function.amount_param.parameter)
}

fn state_field_index(
    expression: &TypedExpr,
    function: &VerifiedFunction,
    record_fields: &[FieldId],
    old: bool,
) -> Option<usize> {
    let access = match (&expression.kind, old) {
        (ExprKind::FieldAccess(access), false) | (ExprKind::OldField(access), true) => access,
        _ => return None,
    };
    if access.parameter != function.state_param {
        return None;
    }
    record_fields.iter().position(|&id| id == access.field)
}

// Flatten top-level && trees in written left-to-right order.
fn flatten_conjuncts<'a>(expression: &'a TypedExpr, out: &mut Vec<&'a TypedExpr>) {
    if let ExprKind::Binary {
        op: BinaryOp::And,
        left,
        right,
    } = &expression.kind
    {
        flatten_conjuncts(left, out);
        flatten_conjuncts(right, out);
    } else {
        out.push(expression);
    }
}

// Flatten an addition tree in written left-to-right leaf order.
fn flatten_add_terms<'a>(expression: &'a TypedExpr, out: &mut Vec<&'a TypedExpr>) {
    if let ExprKind::Binary {
        op: BinaryOp::Add,
        left,
        right,
    } = &expression.kind
    {
        flatten_add_terms(left, out);
        flatten_add_terms(right, out);
    } else {
        out.push(expression);
    }
}

// Parse a pure sum of 1 or more distinct state fields (either current or old),
// rejecting duplicate occurrences of the same field such as state.a + state.a.
fn parse_distinct_field_sum(
    expression: &TypedExpr,
    function: &VerifiedFunction,
    record_fields: &[FieldId],
    old: bool,
) -> Option<Vec<usize>> {
    let mut terms = Vec::new();
    flatten_add_terms(expression, &mut terms);
    let mut indices = Vec::with_capacity(terms.len());
    for term in terms {
        let idx = state_field_index(term, function, record_fields, old)?;
        if indices.contains(&idx) {
            return None;
        }
        indices.push(idx);
    }
    if indices.is_empty() {
        None
    } else {
        Some(indices)
    }
}

// Parse an addition tree consisting of 1 or more distinct state fields (current or
// old) plus one extra non-field term positioned either before all fields or after
// all fields, returning (field_indices, extra_term, fields_came_first).
fn parse_field_sum_plus_term<'a>(
    expression: &'a TypedExpr,
    function: &VerifiedFunction,
    record_fields: &[FieldId],
    old: bool,
) -> Option<(Vec<usize>, &'a TypedExpr, bool)> {
    let mut terms = Vec::new();
    flatten_add_terms(expression, &mut terms);
    if terms.len() < 2 {
        return None;
    }
    // Case 1: fields first, extra term last (state.a + state.b + extra).
    if state_field_index(terms.last()?, function, record_fields, old).is_none() {
        let mut indices = Vec::with_capacity(terms.len() - 1);
        let mut all_valid = true;
        for term in &terms[..terms.len() - 1] {
            if let Some(idx) = state_field_index(term, function, record_fields, old) {
                if indices.contains(&idx) {
                    all_valid = false;
                    break;
                }
                indices.push(idx);
            } else {
                all_valid = false;
                break;
            }
        }
        if all_valid && !indices.is_empty() {
            return Some((indices, terms[terms.len() - 1], true));
        }
    }
    // Case 2: extra term first, fields after (extra + state.a + state.b).
    if state_field_index(terms[0], function, record_fields, old).is_none() {
        let mut indices = Vec::with_capacity(terms.len() - 1);
        let mut all_valid = true;
        for term in &terms[1..] {
            if let Some(idx) = state_field_index(term, function, record_fields, old) {
                if indices.contains(&idx) {
                    all_valid = false;
                    break;
                }
                indices.push(idx);
            } else {
                all_valid = false;
                break;
            }
        }
        if all_valid && !indices.is_empty() {
            return Some((indices, terms[0], false));
        }
    }
    None
}

// Parse a single requires conjunct without algebraic rewriting.
fn parse_requires_clause(
    clause: &TypedExpr,
    function: &VerifiedFunction,
    record_fields: &[FieldId],
) -> Option<RequiresClause> {
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left,
        right,
    } = &clause.kind
    else {
        return None;
    };

    // 1. amount <= state.f or amount <= state.a + state.b
    if is_amount(left, function) {
        if let Some(fields) = parse_distinct_field_sum(right, function, record_fields, false) {
            return if fields.len() == 1 {
                Some(RequiresClause::FieldAmountAtMost { field: fields[0] })
            } else {
                Some(RequiresClause::GroupAmountAtMost { fields })
            };
        }
        if let ExprKind::IntegerLiteral(ceiling) = right.kind {
            return Some(RequiresClause::AmountAtMostLiteral { ceiling });
        }
    }

    // 2. floor <= amount, floor <= state.f, or floor <= state.a + state.b
    if let ExprKind::IntegerLiteral(floor) = left.kind {
        if is_amount(right, function) {
            return Some(RequiresClause::AmountAtLeastLiteral { floor });
        }
        if let Some(fields) = parse_distinct_field_sum(right, function, record_fields, false) {
            return if fields.len() == 1 {
                Some(RequiresClause::FieldAtLeastLiteral {
                    field: fields[0],
                    floor,
                })
            } else {
                Some(RequiresClause::GroupAtLeastLiteral { fields, floor })
            };
        }
    }

    // 3. state.f <= ceiling or state.a + state.b <= ceiling
    if let ExprKind::IntegerLiteral(ceiling) = right.kind {
        if let Some(fields) = parse_distinct_field_sum(left, function, record_fields, false) {
            return if fields.len() == 1 {
                Some(RequiresClause::FieldAtMostLiteral {
                    field: fields[0],
                    ceiling,
                })
            } else {
                Some(RequiresClause::GroupAtMostLiteral { fields, ceiling })
            };
        }
    }

    // 4. Floor depletion forms (non-negative literal floor F >= 0):
    //    amount <= (sum state.f) - F or F <= (sum state.f) - amount
    if let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left: diff_left,
        right: diff_right,
    } = &right.kind
    {
        if is_amount(left, function) {
            if let ExprKind::IntegerLiteral(floor) = diff_right.kind {
                if floor >= 0 {
                    if let Some(fields) =
                        parse_distinct_field_sum(diff_left, function, record_fields, false)
                    {
                        return if fields.len() == 1 {
                            Some(RequiresClause::FieldFloorDepletion {
                                field: fields[0],
                                floor,
                                amount_on_left: true,
                            })
                        } else {
                            Some(RequiresClause::GroupFloorDepletion {
                                fields,
                                floor,
                                amount_on_left: true,
                            })
                        };
                    }
                }
            }
        }
        if let ExprKind::IntegerLiteral(floor) = left.kind {
            if floor >= 0 && is_amount(diff_right, function) {
                if let Some(fields) =
                    parse_distinct_field_sum(diff_left, function, record_fields, false)
                {
                    return if fields.len() == 1 {
                        Some(RequiresClause::FieldFloorDepletion {
                            field: fields[0],
                            floor,
                            amount_on_left: false,
                        })
                    } else {
                        Some(RequiresClause::GroupFloorDepletion {
                            fields,
                            floor,
                            amount_on_left: false,
                        })
                    };
                }
            }
        }
    }

    // 5. Replenishment ceiling forms:
    //    (sum state.f) + amount <= ceiling or amount + (sum state.f) <= ceiling
    if let ExprKind::IntegerLiteral(ceiling) = right.kind {
        if let Some((fields, extra, state_first)) =
            parse_field_sum_plus_term(left, function, record_fields, false)
        {
            if is_amount(extra, function) {
                return if fields.len() == 1 {
                    Some(RequiresClause::FieldSumAtMost {
                        field: fields[0],
                        ceiling,
                        state_first,
                    })
                } else {
                    Some(RequiresClause::GroupSumAtMost {
                        fields,
                        ceiling,
                        state_first,
                    })
                };
            }
        }
    }

    None
}

// Check whether two field-index slices denote the exact same unordered set of fields.
fn same_field_set(a: &[usize], b: &[usize]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut left = a.to_vec();
    let mut right = b.to_vec();
    left.sort_unstable();
    right.sort_unstable();
    left == right
}

// Parse a single ensures conjunct without algebraic rewriting.
fn parse_ensures_clause(
    clause: &TypedExpr,
    function: &VerifiedFunction,
    record_fields: &[FieldId],
) -> Option<SpannedEnsuresClause> {
    let kind = match &clause.kind {
        ExprKind::Binary {
            op: BinaryOp::LessEqual,
            left,
            right,
        } => {
            if let ExprKind::IntegerLiteral(floor) = left.kind {
                let fields = parse_distinct_field_sum(right, function, record_fields, false)?;
                if fields.len() == 1 {
                    EnsuresClause::FieldAtLeastLiteral {
                        field: fields[0],
                        floor,
                    }
                } else {
                    EnsuresClause::GroupAtLeastLiteral { fields, floor }
                }
            } else if let ExprKind::IntegerLiteral(ceiling) = right.kind {
                let fields = parse_distinct_field_sum(left, function, record_fields, false)?;
                if fields.len() == 1 {
                    EnsuresClause::FieldAtMostLiteral {
                        field: fields[0],
                        ceiling,
                    }
                } else {
                    EnsuresClause::GroupAtMostLiteral { fields, ceiling }
                }
            } else {
                return None;
            }
        }
        ExprKind::Binary {
            op: BinaryOp::Equal,
            left,
            right,
        } => {
            // Left-hand side of == must be a single exit field or a sum of distinct exit fields.
            let lhs_fields = parse_distinct_field_sum(left, function, record_fields, false)?;

            // Case A: pure old-field or old-field-sum conservation equality.
            if let Some(rhs_old_fields) =
                parse_distinct_field_sum(right, function, record_fields, true)
            {
                if !same_field_set(&lhs_fields, &rhs_old_fields) {
                    return None;
                }
                if lhs_fields.len() == 1 {
                    EnsuresClause::FieldEqualOld {
                        field: lhs_fields[0],
                    }
                } else {
                    EnsuresClause::GroupEqualOld { fields: lhs_fields }
                }
            } else if let ExprKind::Binary {
                op: BinaryOp::Subtract,
                left: rhs_left,
                right: rhs_right,
            } = &right.kind
            {
                // Case B: subtraction delta from matching old field or old field sum.
                let rhs_old_fields =
                    parse_distinct_field_sum(rhs_left, function, record_fields, true)?;
                if !same_field_set(&lhs_fields, &rhs_old_fields) {
                    return None;
                }
                if is_amount(rhs_right, function) {
                    if lhs_fields.len() == 1 {
                        EnsuresClause::FieldSubAmount {
                            field: lhs_fields[0],
                        }
                    } else {
                        EnsuresClause::GroupSubAmount { fields: lhs_fields }
                    }
                } else if let ExprKind::IntegerLiteral(delta) = rhs_right.kind {
                    if lhs_fields.len() == 1 {
                        EnsuresClause::FieldSubLiteral {
                            field: lhs_fields[0],
                            delta,
                        }
                    } else {
                        EnsuresClause::GroupSubLiteral {
                            fields: lhs_fields,
                            delta,
                        }
                    }
                } else {
                    return None;
                }
            } else if let Some((rhs_old_fields, extra, _)) =
                parse_field_sum_plus_term(right, function, record_fields, true)
            {
                // Case C: addition delta on matching old field or old field sum.
                if !same_field_set(&lhs_fields, &rhs_old_fields) {
                    return None;
                }
                if is_amount(extra, function) {
                    if lhs_fields.len() == 1 {
                        EnsuresClause::FieldAddAmount {
                            field: lhs_fields[0],
                        }
                    } else {
                        EnsuresClause::GroupAddAmount { fields: lhs_fields }
                    }
                } else if let ExprKind::IntegerLiteral(delta) = extra.kind {
                    if lhs_fields.len() == 1 {
                        EnsuresClause::FieldAddLiteral {
                            field: lhs_fields[0],
                            delta,
                        }
                    } else {
                        EnsuresClause::GroupAddLiteral {
                            fields: lhs_fields,
                            delta,
                        }
                    }
                } else {
                    return None;
                }
            } else {
                return None;
            }
        }
        _ => return None,
    };

    Some(SpannedEnsuresClause {
        kind,
        span: clause.span,
    })
}

// Validate that all declared fields of a verified state record are canonical named
// ranges before running contract parsing or scalar selection.
fn validate_record_range_fields(
    program: &Program,
    record_id: crate::hir::RecordId,
    span: Span,
    context: &str,
) -> VerificationResult<Vec<RangeType>> {
    let Some(record) = program
        .records
        .get(record_id.0)
        .filter(|r| r.id == record_id)
    else {
        return Err(semantic_error(
            span,
            format!("invalid record state in {context}"),
            "verified state must reference a canonical record declaration",
        ));
    };
    if record.fields.is_empty() {
        return Err(semantic_error(
            span,
            format!("unsupported empty record state in {context}"),
            "verified state records require at least one canonical named-range field",
        ));
    };
    let mut ranges = Vec::with_capacity(record.fields.len());
    for &field_id in &record.fields {
        let Some(field) = program
            .fields
            .get(field_id.0)
            .filter(|f| f.id == field_id && f.record == record_id)
        else {
            return Err(semantic_error(
                span,
                format!("invalid record field identity in {context}"),
                "every record field must belong to the target record declaration",
            ));
        };
        let Some(range_id) = field.range_type() else {
            return Err(semantic_error(
                span,
                format!("unsupported non-range field in {context}"),
                "every field of a verified state record must have a canonical named-range type",
            ));
        };
        let Some(range) = program.ranges.get(range_id.0).filter(|r| r.id == range_id) else {
            return Err(semantic_error(
                span,
                format!("invalid field range identity in {context}"),
                "every verified state field must reference a canonical named-range declaration",
            ));
        };
        ranges.push(range.clone());
    }
    Ok(ranges)
}

// Verify that coupled multi-field sum clauses in requires are pairwise disjoint
// (identical field sets merge into one group; partially overlapping non-identical
// field sets fail closed by returning the 0-based index of the first overlapping
// conjunct so integer feasibility has zero LP gap and multi-line diagnostics
// anchor directly at the offending conjunct span).
fn coupled_groups_are_disjoint(requires: &[RequiresClause]) -> Result<(), usize> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, clause) in requires.iter().enumerate() {
        let fields = match clause {
            RequiresClause::GroupAtLeastLiteral { fields, .. }
            | RequiresClause::GroupAtMostLiteral { fields, .. }
            | RequiresClause::GroupAmountAtMost { fields }
            | RequiresClause::GroupFloorDepletion { fields, .. }
            | RequiresClause::GroupSumAtMost { fields, .. } => fields,
            _ => continue,
        };
        let mut sorted = fields.clone();
        sorted.sort_unstable();
        if groups.iter().any(|existing| *existing == sorted) {
            continue;
        }
        if groups
            .iter()
            .any(|existing| existing.iter().any(|idx| sorted.contains(idx)))
        {
            return Err(index);
        }
        groups.push(sorted);
    }
    Ok(())
}

// Recognize the authorized single-field and multi-field depletion, replenishment,
// frame-preservation, and coupled-sum proof shapes directly on resolved IDs.
fn proof_spec(program: &Program, function: &VerifiedFunction) -> VerificationResult<ProofSpec> {
    let _ = validate_record_range_fields(
        program,
        function.state_type,
        function.span,
        "prototype verifier",
    )?;
    let record_fields = &program.record(function.state_type).fields;

    let mut req_terms = Vec::new();
    flatten_conjuncts(&function.requires, &mut req_terms);
    let mut requires = Vec::with_capacity(req_terms.len());
    for &term in &req_terms {
        let clause = parse_requires_clause(term, function, record_fields)
            .ok_or_else(|| unsupported(term, "requires expression"))?;
        requires.push(clause);
    }
    if let Err(offending_index) = coupled_groups_are_disjoint(&requires) {
        return Err(unsupported(
            req_terms[offending_index],
            "requires expression",
        ));
    }

    let mut ens_terms = Vec::new();
    flatten_conjuncts(&function.ensures, &mut ens_terms);
    let mut ensures = Vec::with_capacity(ens_terms.len());
    for term in ens_terms {
        let clause = parse_ensures_clause(term, function, record_fields)
            .ok_or_else(|| unsupported(term, "ensures expression"))?;
        ensures.push(clause);
    }

    let mut body = Vec::with_capacity(function.body.len());
    for statement in &function.body {
        let op_name = statement.op.diagnostic_name();
        let Some(field) = (statement.target.parameter == function.state_param)
            .then(|| {
                record_fields
                    .iter()
                    .position(|&id| id == statement.target.field)
            })
            .flatten()
        else {
            return Err(semantic_error(
                statement.target.span,
                "well-typed expression is not yet supported by the prototype verifier",
                format!(
                    "the {op_name} target must be a declared field of this function's resolved mutable state record"
                ),
            ));
        };
        let operand = match statement.operand.kind {
            ExprKind::Parameter(id) if id == function.amount_param.parameter => Operand::Parameter,
            ExprKind::IntegerLiteral(value) => Operand::Literal(value),
            _ => {
                let role = format!("{op_name} operand");
                return Err(unsupported(&statement.operand, &role));
            }
        };
        body.push(MultiProofStep {
            field,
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

// Compiled per-field affine bounds derived from field ranges and requires clauses:
// ell_i(y) = max(const_lo, y + amount_floor) and u_i(y) = min(const_hi, amount_ceil - y).
#[derive(Debug, Clone)]
struct FieldConstraint {
    const_lo: i128,
    const_hi: i128,
    amount_floor: Option<i128>,
    amount_ceil: Option<i128>,
}

impl FieldConstraint {
    fn lower(&self, y: i128) -> i128 {
        match self.amount_floor {
            Some(f) => self.const_lo.max(y + f),
            None => self.const_lo,
        }
    }

    fn upper(&self, y: i128) -> i128 {
        match self.amount_ceil {
            Some(c) => self.const_hi.min(c - y),
            None => self.const_hi,
        }
    }
}

// Compiled disjoint multi-field sum constraint over S_g (with |S_g| >= 2):
// kappa_g(y) <= sum_{i in S_g} x_i <= mu_g(y).
#[derive(Debug, Clone)]
struct CoupledGroup {
    fields: Vec<usize>,
    const_lo: Option<i128>,
    const_hi: Option<i128>,
    amount_floor: Option<i128>,
    amount_ceil: Option<i128>,
}

impl CoupledGroup {
    fn raw_lower(&self, y: i128) -> Option<i128> {
        match (self.const_lo, self.amount_floor) {
            (Some(k), Some(f)) => Some(k.max(y + f)),
            (Some(k), None) => Some(k),
            (None, Some(f)) => Some(y + f),
            (None, None) => None,
        }
    }

    fn raw_upper(&self, y: i128) -> Option<i128> {
        match (self.const_hi, self.amount_ceil) {
            (Some(c), Some(d)) => Some(c.min(d - y)),
            (Some(c), None) => Some(c),
            (None, Some(d)) => Some(d - y),
            (None, None) => None,
        }
    }

    fn effective_lower(&self, fields: &[FieldConstraint], y: i128) -> i128 {
        let sum_lo: i128 = self.fields.iter().map(|&i| fields[i].lower(y)).sum();
        match self.raw_lower(y) {
            Some(k) => sum_lo.max(k),
            None => sum_lo,
        }
    }

    fn effective_upper(&self, fields: &[FieldConstraint], y: i128) -> i128 {
        let sum_hi: i128 = self.fields.iter().map(|&i| fields[i].upper(y)).sum();
        match self.raw_upper(y) {
            Some(c) => sum_hi.min(c),
            None => sum_hi,
        }
    }
}

// Exact integer constraint domain over (x_0..x_{k-1}, y) with feasible y interval [y_lo, y_max].
#[derive(Debug, Clone)]
struct CompiledDomain {
    fields: Vec<FieldConstraint>,
    groups: Vec<CoupledGroup>,
    field_group: Vec<Option<usize>>,
    y_lo: i128,
    y_max: i128,
}

// Compute exact mathematical floor(num / den) and ceil(num / den) for non-zero den.
fn floor_and_ceil_ratio(num: i128, den: i128) -> (i128, i128) {
    debug_assert!(den != 0);
    let (n, d) = if den < 0 { (-num, -den) } else { (num, den) };
    let fl = n.div_euclid(d);
    let rem = n.rem_euclid(d);
    let ce = if rem == 0 { fl } else { fl + 1 };
    (fl, ce)
}

// Record interior integer crossover candidates where two functions that are affine
// on [u, v] intersect, keeping piecewise-linear segments affine over integers.
fn push_affine_crossover(
    u: i128,
    v: i128,
    a_u: i128,
    a_u1: i128,
    b_u: i128,
    b_u1: i128,
    out: &mut Vec<i128>,
) {
    let slope_a = a_u1 - a_u;
    let slope_b = b_u1 - b_u;
    let ds = slope_a - slope_b;
    if ds == 0 {
        return;
    }
    let diff0 = b_u - a_u;
    let (t_fl, t_ce) = floor_and_ceil_ratio(diff0, ds);
    for cand in [u + t_fl, u + t_ce] {
        if cand > u && cand < v {
            out.push(cand);
        }
    }
}

// Greedily raise integer field coordinates from their lower bounds up to a target sum
// known to lie inside [sum(lower), sum(upper)].
fn distribute_sum(
    indices: &[usize],
    fields: &[FieldConstraint],
    y: i128,
    target_sum: i128,
    out: &mut [i128],
) {
    let mut current_sum = 0i128;
    for &idx in indices {
        let lo = fields[idx].lower(y);
        out[idx] = lo;
        current_sum += lo;
    }
    let mut remaining = target_sum - current_sum;
    debug_assert!(remaining >= 0);
    for &idx in indices {
        if remaining == 0 {
            break;
        }
        let capacity = fields[idx].upper(y) - out[idx];
        let add = remaining.min(capacity);
        out[idx] += add;
        remaining -= add;
    }
    debug_assert_eq!(remaining, 0);
}

impl CompiledDomain {
    // Compile field ranges, amount bounds, and requires conjuncts into an exact
    // integer domain, returning None when no admissible integer input exists.
    fn build(
        field_ranges: &[RangeType],
        amount_range: &RangeType,
        requires: &[RequiresClause],
    ) -> Option<Self> {
        let k = field_ranges.len();
        let mut fields: Vec<FieldConstraint> = field_ranges
            .iter()
            .map(|r| FieldConstraint {
                const_lo: i128::from(r.min),
                const_hi: i128::from(r.max),
                amount_floor: None,
                amount_ceil: None,
            })
            .collect();
        let mut y_lo = i128::from(amount_range.min);
        let mut y_hi = i128::from(amount_range.max);
        let mut groups: Vec<CoupledGroup> = Vec::new();

        let find_or_insert_group =
            |groups: &mut Vec<CoupledGroup>, raw_fields: &[usize]| -> usize {
                let mut sorted = raw_fields.to_vec();
                sorted.sort_unstable();
                if let Some(pos) = groups.iter().position(|g| g.fields == sorted) {
                    pos
                } else {
                    groups.push(CoupledGroup {
                        fields: sorted,
                        const_lo: None,
                        const_hi: None,
                        amount_floor: None,
                        amount_ceil: None,
                    });
                    groups.len() - 1
                }
            };

        for clause in requires {
            match clause {
                RequiresClause::FieldAmountAtMost { field } => {
                    fields[*field].amount_floor =
                        Some(fields[*field].amount_floor.map_or(0, |old| old.max(0)));
                }
                RequiresClause::FieldFloorDepletion { field, floor, .. } => {
                    let f = i128::from(*floor);
                    fields[*field].amount_floor =
                        Some(fields[*field].amount_floor.map_or(f, |old| old.max(f)));
                }
                RequiresClause::FieldSumAtMost { field, ceiling, .. } => {
                    let c = i128::from(*ceiling);
                    fields[*field].amount_ceil =
                        Some(fields[*field].amount_ceil.map_or(c, |old| old.min(c)));
                }
                RequiresClause::FieldAtLeastLiteral { field, floor } => {
                    fields[*field].const_lo = fields[*field].const_lo.max(i128::from(*floor));
                }
                RequiresClause::FieldAtMostLiteral { field, ceiling } => {
                    fields[*field].const_hi = fields[*field].const_hi.min(i128::from(*ceiling));
                }
                RequiresClause::AmountAtLeastLiteral { floor } => {
                    y_lo = y_lo.max(i128::from(*floor));
                }
                RequiresClause::AmountAtMostLiteral { ceiling } => {
                    y_hi = y_hi.min(i128::from(*ceiling));
                }
                RequiresClause::GroupAtLeastLiteral {
                    fields: g_fields,
                    floor,
                } => {
                    let gid = find_or_insert_group(&mut groups, g_fields);
                    let f = i128::from(*floor);
                    groups[gid].const_lo = Some(groups[gid].const_lo.map_or(f, |old| old.max(f)));
                }
                RequiresClause::GroupAtMostLiteral {
                    fields: g_fields,
                    ceiling,
                } => {
                    let gid = find_or_insert_group(&mut groups, g_fields);
                    let c = i128::from(*ceiling);
                    groups[gid].const_hi = Some(groups[gid].const_hi.map_or(c, |old| old.min(c)));
                }
                RequiresClause::GroupAmountAtMost { fields: g_fields } => {
                    let gid = find_or_insert_group(&mut groups, g_fields);
                    groups[gid].amount_floor =
                        Some(groups[gid].amount_floor.map_or(0, |old| old.max(0)));
                }
                RequiresClause::GroupFloorDepletion {
                    fields: g_fields,
                    floor,
                    ..
                } => {
                    let gid = find_or_insert_group(&mut groups, g_fields);
                    let f = i128::from(*floor);
                    groups[gid].amount_floor =
                        Some(groups[gid].amount_floor.map_or(f, |old| old.max(f)));
                }
                RequiresClause::GroupSumAtMost {
                    fields: g_fields,
                    ceiling,
                    ..
                } => {
                    let gid = find_or_insert_group(&mut groups, g_fields);
                    let c = i128::from(*ceiling);
                    groups[gid].amount_ceil =
                        Some(groups[gid].amount_ceil.map_or(c, |old| old.min(c)));
                }
            }
        }

        if y_lo > y_hi {
            return None;
        }

        let is_feasible = |y: i128| -> bool {
            for field in &fields {
                if field.lower(y) > field.upper(y) {
                    return false;
                }
            }
            for group in &groups {
                if group.effective_lower(&fields, y) > group.effective_upper(&fields, y) {
                    return false;
                }
            }
            true
        };

        // Because every lower bound has y-slope >= 0 and every upper bound has
        // y-slope <= 0, integer feasibility is downward-closed on [y_lo, y_hi].
        if !is_feasible(y_lo) {
            return None;
        }

        let mut lo = y_lo;
        let mut hi = y_hi;
        while lo < hi {
            let mid = lo + (hi - lo + 1) / 2;
            if is_feasible(mid) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let y_max = lo;

        let mut field_group = vec![None; k];
        for (gid, group) in groups.iter().enumerate() {
            for &idx in &group.fields {
                field_group[idx] = Some(gid);
            }
        }

        Some(Self {
            fields,
            groups,
            field_group,
            y_lo,
            y_max,
        })
    }

    // Evaluate the exact minimum (when maximize == false) or maximum (when
    // maximize == true) of sum_{i in target_fields} x_i + a * y + b at a fixed
    // feasible integer y.
    fn eval_at_y(
        &self,
        target_fields: &[usize],
        a: i128,
        b: i128,
        y: i128,
        maximize: bool,
    ) -> i128 {
        let mut total = a * y + b;
        for &idx in target_fields {
            if self.field_group[idx].is_none() {
                total += if maximize {
                    self.fields[idx].upper(y)
                } else {
                    self.fields[idx].lower(y)
                };
            }
        }
        for group in &self.groups {
            let mut p_lo = 0i128;
            let mut p_hi = 0i128;
            let mut q_lo = 0i128;
            let mut q_hi = 0i128;
            let mut has_p = false;
            for &idx in &group.fields {
                if target_fields.contains(&idx) {
                    has_p = true;
                    p_lo += self.fields[idx].lower(y);
                    p_hi += self.fields[idx].upper(y);
                } else {
                    q_lo += self.fields[idx].lower(y);
                    q_hi += self.fields[idx].upper(y);
                }
            }
            if !has_p {
                continue;
            }
            if maximize {
                let eff_hi = group.effective_upper(&self.fields, y);
                total += p_hi.min(eff_hi - q_lo);
            } else {
                let eff_lo = group.effective_lower(&self.fields, y);
                total += p_lo.max(eff_lo - q_hi);
            }
        }
        total
    }

    // Reconstruct a concrete admissible integer state vector x in Z^k achieving
    // eval_at_y(target_fields, a, b, y, maximize) at a feasible integer y.
    fn reconstruct_witness(&self, target_fields: &[usize], y: i128, maximize: bool) -> Vec<i128> {
        let mut x = vec![0i128; self.fields.len()];
        for (idx, field) in self.fields.iter().enumerate() {
            if self.field_group[idx].is_none() {
                x[idx] = if maximize && target_fields.contains(&idx) {
                    field.upper(y)
                } else {
                    field.lower(y)
                };
            }
        }
        for group in &self.groups {
            let mut p_indices = Vec::new();
            let mut q_indices = Vec::new();
            let mut p_lo = 0i128;
            let mut p_hi = 0i128;
            let mut q_lo = 0i128;
            let mut q_hi = 0i128;
            for &idx in &group.fields {
                if target_fields.contains(&idx) {
                    p_indices.push(idx);
                    p_lo += self.fields[idx].lower(y);
                    p_hi += self.fields[idx].upper(y);
                } else {
                    q_indices.push(idx);
                    q_lo += self.fields[idx].lower(y);
                    q_hi += self.fields[idx].upper(y);
                }
            }
            let eff_lo = group.effective_lower(&self.fields, y);
            let eff_hi = group.effective_upper(&self.fields, y);
            let target_p = if maximize {
                p_hi.min(eff_hi - q_lo)
            } else {
                p_lo.max(eff_lo - q_hi)
            };
            distribute_sum(&p_indices, &self.fields, y, target_p, &mut x);
            let target_q = q_lo.max(eff_lo - target_p);
            distribute_sum(&q_indices, &self.fields, y, target_q, &mut x);
        }
        x
    }

    // Enumerate all integer kink points in [y_lo, y_max] where the piecewise-linear
    // objective sum_{i in target_fields} x_i + a * y + b can change slope, then
    // return the exact integer optimum value together with a concrete witness (x, y).
    fn optimize(
        &self,
        target_fields: &[usize],
        a: i128,
        b: i128,
        maximize: bool,
    ) -> (i128, Vec<i128>, i128) {
        let mut pts = vec![self.y_lo, self.y_max];
        let push_clamped = |cand: i128, pts: &mut Vec<i128>| {
            if cand > self.y_lo && cand < self.y_max {
                pts.push(cand);
            }
        };

        // Level 1 kinks: per-field and raw group min/max branch transitions.
        for field in &self.fields {
            if let Some(f) = field.amount_floor {
                push_clamped(field.const_lo - f, &mut pts);
            }
            if let Some(c) = field.amount_ceil {
                push_clamped(c - field.const_hi, &mut pts);
            }
        }
        for group in &self.groups {
            if let (Some(k), Some(f)) = (group.const_lo, group.amount_floor) {
                push_clamped(k - f, &mut pts);
            }
            if let (Some(c), Some(d)) = (group.const_hi, group.amount_ceil) {
                push_clamped(d - c, &mut pts);
            }
        }
        pts.sort_unstable();
        pts.dedup();

        // Level 2 kinks: effective_lower and effective_upper transitions per group.
        if !self.groups.is_empty() {
            let mut level2 = Vec::new();
            for window in pts.windows(2) {
                let (u, v) = (window[0], window[1]);
                if v - u < 2 {
                    continue;
                }
                for group in &self.groups {
                    if let (Some(raw_u), Some(raw_u1)) =
                        (group.raw_lower(u), group.raw_lower(u + 1))
                    {
                        let sum_u: i128 =
                            group.fields.iter().map(|&i| self.fields[i].lower(u)).sum();
                        let sum_u1: i128 = group
                            .fields
                            .iter()
                            .map(|&i| self.fields[i].lower(u + 1))
                            .sum();
                        push_affine_crossover(u, v, raw_u, raw_u1, sum_u, sum_u1, &mut level2);
                    }
                    if let (Some(raw_u), Some(raw_u1)) =
                        (group.raw_upper(u), group.raw_upper(u + 1))
                    {
                        let sum_u: i128 =
                            group.fields.iter().map(|&i| self.fields[i].upper(u)).sum();
                        let sum_u1: i128 = group
                            .fields
                            .iter()
                            .map(|&i| self.fields[i].upper(u + 1))
                            .sum();
                        push_affine_crossover(u, v, raw_u, raw_u1, sum_u, sum_u1, &mut level2);
                    }
                }
            }
            pts.extend(level2);
            pts.sort_unstable();
            pts.dedup();

            // Level 3 kinks: subset sum m_g(y) and M_g(y) transitions per group.
            let mut level3 = Vec::new();
            for window in pts.windows(2) {
                let (u, v) = (window[0], window[1]);
                if v - u < 2 {
                    continue;
                }
                for group in &self.groups {
                    let p: Vec<usize> = group
                        .fields
                        .iter()
                        .copied()
                        .filter(|idx| target_fields.contains(idx))
                        .collect();
                    if p.is_empty() {
                        continue;
                    }
                    let q: Vec<usize> = group
                        .fields
                        .iter()
                        .copied()
                        .filter(|idx| !target_fields.contains(idx))
                        .collect();
                    if maximize {
                        let p_u: i128 = p.iter().map(|&i| self.fields[i].upper(u)).sum();
                        let p_u1: i128 = p.iter().map(|&i| self.fields[i].upper(u + 1)).sum();
                        let rhs_u = group.effective_upper(&self.fields, u)
                            - q.iter().map(|&j| self.fields[j].lower(u)).sum::<i128>();
                        let rhs_u1 = group.effective_upper(&self.fields, u + 1)
                            - q.iter().map(|&j| self.fields[j].lower(u + 1)).sum::<i128>();
                        push_affine_crossover(u, v, p_u, p_u1, rhs_u, rhs_u1, &mut level3);
                    } else {
                        let p_u: i128 = p.iter().map(|&i| self.fields[i].lower(u)).sum();
                        let p_u1: i128 = p.iter().map(|&i| self.fields[i].lower(u + 1)).sum();
                        let rhs_u = group.effective_lower(&self.fields, u)
                            - q.iter().map(|&j| self.fields[j].upper(u)).sum::<i128>();
                        let rhs_u1 = group.effective_lower(&self.fields, u + 1)
                            - q.iter().map(|&j| self.fields[j].upper(u + 1)).sum::<i128>();
                        push_affine_crossover(u, v, p_u, p_u1, rhs_u, rhs_u1, &mut level3);
                    }
                }
            }
            pts.extend(level3);
            pts.sort_unstable();
            pts.dedup();
        }

        let mut best_y = pts[0];
        let mut best_val = self.eval_at_y(target_fields, a, b, best_y, maximize);
        for &y in &pts[1..] {
            let val = self.eval_at_y(target_fields, a, b, y, maximize);
            if (maximize && val > best_val) || (!maximize && val < best_val) {
                best_val = val;
                best_y = y;
            }
        }
        let witness_x = self.reconstruct_witness(target_fields, best_y, maximize);
        let check_val = witness_x
            .iter()
            .enumerate()
            .filter(|(idx, _)| target_fields.contains(idx))
            .map(|(_, &v)| v)
            .sum::<i128>()
            + a * best_y
            + b;
        debug_assert_eq!(check_val, best_val);
        (best_val, witness_x, best_y)
    }
}

fn prove_function(program: &Program, function: &VerifiedFunction) -> VerificationResult {
    let field_ranges = validate_record_range_fields(
        program,
        function.state_type,
        function.span,
        "prototype verifier",
    )?;
    let spec = proof_spec(program, function)?;
    let amount = program.range(function.amount_param.ty);
    prove_multifield_spec(
        program,
        function,
        &field_ranges,
        amount,
        &spec.requires,
        &spec.ensures,
        &spec.body,
    )
}

// Unified exact i128 integer prover for single-field and multi-field straight-line
// verified contracts. Every intermediate assignment checks signed i64 overflow and
// declared field range preservation, unmodified fields preserve their initial value
// automatically, and every postcondition conjunct is verified over all admissible
// integer inputs without half-integer LP false positives.
fn prove_multifield_spec(
    program: &Program,
    function: &VerifiedFunction,
    field_ranges: &[RangeType],
    amount: &RangeType,
    requires: &[RequiresClause],
    ensures: &[SpannedEnsuresClause],
    body: &[MultiProofStep],
) -> VerificationResult {
    let Some(domain) = CompiledDomain::build(field_ranges, amount, requires) else {
        return Err(semantic_error(
            function.requires.span,
            "precondition has no admissible inputs",
            "this prototype requires a nonempty input domain rather than reporting a vacuous proof",
        ));
    };

    let k = field_ranges.len();
    // Track exact symbolic field values after t statements: exit_i(x, y) = x_i + alpha[i] * y + beta[i].
    let mut alpha = vec![0i128; k];
    let mut beta = vec![0i128; k];

    for step in body {
        let sign = match step.op {
            VerifiedAssignOp::Add => 1i128,
            VerifiedAssignOp::Subtract => -1i128,
        };
        match step.operand {
            Operand::Parameter => alpha[step.field] += sign,
            Operand::Literal(lit) => beta[step.field] += sign * i128::from(lit),
        }
        let overflow_message = match step.op {
            VerifiedAssignOp::Add => "addition overflow cannot be excluded",
            VerifiedAssignOp::Subtract => "subtraction overflow cannot be excluded",
        };
        let target = [step.field];
        let (min_val, min_x, min_y) =
            domain.optimize(&target, alpha[step.field], beta[step.field], false);
        if min_val < i128::from(i64::MIN) {
            return Err(multifield_proof_failure(
                program,
                function,
                requires,
                step.span,
                overflow_message,
                &min_x,
                min_y,
                ComputedSummary::SingleField {
                    field: step.field,
                    actual: min_val,
                },
            ));
        }
        let (max_val, max_x, max_y) =
            domain.optimize(&target, alpha[step.field], beta[step.field], true);
        if max_val > i128::from(i64::MAX) {
            return Err(multifield_proof_failure(
                program,
                function,
                requires,
                step.span,
                overflow_message,
                &max_x,
                max_y,
                ComputedSummary::SingleField {
                    field: step.field,
                    actual: max_val,
                },
            ));
        }
        let range = &field_ranges[step.field];
        if min_val < i128::from(range.min) {
            return Err(multifield_proof_failure(
                program,
                function,
                requires,
                step.span,
                "field range preservation cannot be established",
                &min_x,
                min_y,
                ComputedSummary::SingleField {
                    field: step.field,
                    actual: min_val,
                },
            ));
        }
        if max_val > i128::from(range.max) {
            return Err(multifield_proof_failure(
                program,
                function,
                requires,
                step.span,
                "field range preservation cannot be established",
                &max_x,
                max_y,
                ComputedSummary::SingleField {
                    field: step.field,
                    actual: max_val,
                },
            ));
        }
    }

    for clause in ensures {
        match &clause.kind {
            EnsuresClause::FieldEqualOld { field }
            | EnsuresClause::FieldSubAmount { field }
            | EnsuresClause::FieldAddAmount { field }
            | EnsuresClause::FieldSubLiteral { field, .. }
            | EnsuresClause::FieldAddLiteral { field, .. } => {
                let (expected_a, expected_b) = match &clause.kind {
                    EnsuresClause::FieldEqualOld { .. } => (0i128, 0i128),
                    EnsuresClause::FieldSubAmount { .. } => (-1i128, 0i128),
                    EnsuresClause::FieldAddAmount { .. } => (1i128, 0i128),
                    EnsuresClause::FieldSubLiteral { delta, .. } => (0i128, -i128::from(*delta)),
                    EnsuresClause::FieldAddLiteral { delta, .. } => (0i128, i128::from(*delta)),
                    _ => unreachable!(),
                };
                let diff_a = alpha[*field] - expected_a;
                let diff_b = beta[*field] - expected_b;
                let (min_diff, min_x, min_y) = domain.optimize(&[], diff_a, diff_b, false);
                let (max_diff, max_x, max_y) = domain.optimize(&[], diff_a, diff_b, true);
                let failure = if min_diff != 0 {
                    Some((min_x, min_y))
                } else if max_diff != 0 {
                    Some((max_x, max_y))
                } else {
                    None
                };
                if let Some((wx, wy)) = failure {
                    let actual = wx[*field] + alpha[*field] * wy + beta[*field];
                    return Err(multifield_proof_failure(
                        program,
                        function,
                        requires,
                        clause.span,
                        "postcondition cannot be established",
                        &wx,
                        wy,
                        ComputedSummary::SingleField {
                            field: *field,
                            actual,
                        },
                    ));
                }
            }
            EnsuresClause::FieldAtLeastLiteral { field, floor } => {
                let target = [*field];
                let (min_val, min_x, min_y) =
                    domain.optimize(&target, alpha[*field], beta[*field], false);
                if min_val < i128::from(*floor) {
                    return Err(multifield_proof_failure(
                        program,
                        function,
                        requires,
                        clause.span,
                        "postcondition cannot be established",
                        &min_x,
                        min_y,
                        ComputedSummary::SingleField {
                            field: *field,
                            actual: min_val,
                        },
                    ));
                }
            }
            EnsuresClause::FieldAtMostLiteral { field, ceiling } => {
                let target = [*field];
                let (max_val, max_x, max_y) =
                    domain.optimize(&target, alpha[*field], beta[*field], true);
                if max_val > i128::from(*ceiling) {
                    return Err(multifield_proof_failure(
                        program,
                        function,
                        requires,
                        clause.span,
                        "postcondition cannot be established",
                        &max_x,
                        max_y,
                        ComputedSummary::SingleField {
                            field: *field,
                            actual: max_val,
                        },
                    ));
                }
            }
            EnsuresClause::GroupAtLeastLiteral { fields, floor } => {
                let sum_a: i128 = fields.iter().map(|&i| alpha[i]).sum();
                let sum_b: i128 = fields.iter().map(|&i| beta[i]).sum();
                let (min_val, min_x, min_y) = domain.optimize(fields, sum_a, sum_b, false);
                if min_val < i128::from(*floor) {
                    let exit_values: Vec<i128> = (0..k)
                        .map(|i| min_x[i] + alpha[i] * min_y + beta[i])
                        .collect();
                    return Err(multifield_proof_failure(
                        program,
                        function,
                        requires,
                        clause.span,
                        "postcondition cannot be established",
                        &min_x,
                        min_y,
                        ComputedSummary::FieldSum {
                            fields: fields.clone(),
                            exit_values,
                            sum_actual: min_val,
                        },
                    ));
                }
            }
            EnsuresClause::GroupAtMostLiteral { fields, ceiling } => {
                let sum_a: i128 = fields.iter().map(|&i| alpha[i]).sum();
                let sum_b: i128 = fields.iter().map(|&i| beta[i]).sum();
                let (max_val, max_x, max_y) = domain.optimize(fields, sum_a, sum_b, true);
                if max_val > i128::from(*ceiling) {
                    let exit_values: Vec<i128> = (0..k)
                        .map(|i| max_x[i] + alpha[i] * max_y + beta[i])
                        .collect();
                    return Err(multifield_proof_failure(
                        program,
                        function,
                        requires,
                        clause.span,
                        "postcondition cannot be established",
                        &max_x,
                        max_y,
                        ComputedSummary::FieldSum {
                            fields: fields.clone(),
                            exit_values,
                            sum_actual: max_val,
                        },
                    ));
                }
            }
            EnsuresClause::GroupEqualOld { fields }
            | EnsuresClause::GroupSubAmount { fields }
            | EnsuresClause::GroupAddAmount { fields }
            | EnsuresClause::GroupSubLiteral { fields, .. }
            | EnsuresClause::GroupAddLiteral { fields, .. } => {
                let (expected_a, expected_b) = match &clause.kind {
                    EnsuresClause::GroupEqualOld { .. } => (0i128, 0i128),
                    EnsuresClause::GroupSubAmount { .. } => (-1i128, 0i128),
                    EnsuresClause::GroupAddAmount { .. } => (1i128, 0i128),
                    EnsuresClause::GroupSubLiteral { delta, .. } => (0i128, -i128::from(*delta)),
                    EnsuresClause::GroupAddLiteral { delta, .. } => (0i128, i128::from(*delta)),
                    _ => unreachable!(),
                };
                let sum_a: i128 = fields.iter().map(|&i| alpha[i]).sum();
                let sum_b: i128 = fields.iter().map(|&i| beta[i]).sum();
                let diff_a = sum_a - expected_a;
                let diff_b = sum_b - expected_b;
                let (min_diff, min_x, min_y) = domain.optimize(&[], diff_a, diff_b, false);
                let (max_diff, max_x, max_y) = domain.optimize(&[], diff_a, diff_b, true);
                let failure = if min_diff != 0 {
                    Some((min_x, min_y))
                } else if max_diff != 0 {
                    Some((max_x, max_y))
                } else {
                    None
                };
                if let Some((wx, wy)) = failure {
                    let exit_values: Vec<i128> =
                        (0..k).map(|i| wx[i] + alpha[i] * wy + beta[i]).collect();
                    let sum_actual: i128 = fields.iter().map(|&i| exit_values[i]).sum();
                    return Err(multifield_proof_failure(
                        program,
                        function,
                        requires,
                        clause.span,
                        "postcondition cannot be established",
                        &wx,
                        wy,
                        ComputedSummary::FieldSum {
                            fields: fields.clone(),
                            exit_values,
                            sum_actual,
                        },
                    ));
                }
            }
        }
    }

    Ok(())
}

enum ComputedSummary {
    SingleField {
        field: usize,
        actual: i128,
    },
    FieldSum {
        fields: Vec<usize>,
        exit_values: Vec<i128>,
        sum_actual: i128,
    },
}

#[allow(clippy::too_many_arguments)]
fn multifield_proof_failure(
    program: &Program,
    function: &VerifiedFunction,
    requires: &[RequiresClause],
    span: Span,
    message: &str,
    initial_state: &[i128],
    amount: i128,
    computed: ComputedSummary,
) -> Box<Diagnostic> {
    debug_assert!(requires
        .iter()
        .all(|clause| clause.holds(initial_state, amount)));
    let state_param_name = &program.parameter(function.state_param).name;
    let record_fields = &program.record(function.state_type).fields;
    let mut known = Vec::new();
    for (idx, &field_id) in record_fields.iter().enumerate() {
        known.push(format!(
            "old({state_param_name}.{}) == {}",
            program.field(field_id).name,
            initial_state[idx]
        ));
    }
    known.push(format!(
        "{} == {amount}",
        program.parameter(function.amount_param.parameter).name
    ));
    for clause in requires {
        known.push(clause.satisfied_fact(initial_state, amount));
    }
    match computed {
        ComputedSummary::SingleField { field, actual } => {
            if record_fields.len() == 1 {
                known.push(format!("computed field value == {actual}"));
            } else {
                known.push(format!(
                    "computed {state_param_name}.{} == {actual}",
                    program.field(record_fields[field]).name
                ));
            }
        }
        ComputedSummary::FieldSum {
            fields,
            exit_values,
            sum_actual,
        } => {
            for &idx in &fields {
                known.push(format!(
                    "computed {state_param_name}.{} == {}",
                    program.field(record_fields[idx]).name,
                    exit_values[idx]
                ));
            }
            let sum_expr =
                format_field_sum_names(program, state_param_name, record_fields, &fields);
            known.push(format!("computed {sum_expr} == {sum_actual}"));
        }
    }

    Diagnostic {
        message: message.into(),
        span,
        required: format!(
            "{} must preserve its field range and establish its postcondition for every input satisfying requires",
            function.name
        ),
        known,
        conclusion: "admissible counterexample; this function has not been verified".into(),
    }
    .into()
}

fn validate_binding(program: &Program, binding: &RecordBinding) -> VerificationResult {
    let field_ranges = validate_record_range_fields(
        program,
        binding.record_type,
        binding.span,
        "prototype harness",
    )?;
    let record_fields = &program.record(binding.record_type).fields;
    if binding.fields.len() != record_fields.len() {
        return Err(semantic_error(
            binding.span,
            "incomplete or duplicate field initializers in prototype harness",
            "harness bindings must initialize every canonical named-range field of the record exactly once",
        ));
    }
    let mut seen = vec![false; record_fields.len()];
    for init in &binding.fields {
        let Some(pos) = record_fields.iter().position(|&id| id == init.field) else {
            return Err(semantic_error(
                init.span,
                "unknown initializer field in prototype harness",
                "every harness field initializer must belong to the target record",
            ));
        };
        if seen[pos] {
            return Err(semantic_error(
                init.span,
                "duplicate initializer field in prototype harness",
                "each declared record field may be initialized at most once",
            ));
        }
        seen[pos] = true;
    }

    for init in &binding.fields {
        let pos = record_fields
            .iter()
            .position(|&id| id == init.field)
            .expect("verified above");
        let field_name = &program.field(init.field).name;
        let range = &field_ranges[pos];
        if init.value < range.min || init.value > range.max {
            let diag_span = if record_fields.len() == 1 {
                binding.span
            } else {
                init.span
            };
            return Err(Diagnostic {
                message: "range constraint cannot be established".into(),
                span: diag_span,
                required: format!(
                    "{} <= {}.{} <= {}",
                    range.min, binding.name, field_name, range.max
                ),
                known: vec![format!("{}.{} == {}", binding.name, field_name, init.value)],
                conclusion: format!("{} is outside {}..{}", init.value, range.min, range.max),
            }
            .into());
        }
    }
    Ok(())
}

// Render a violated precondition diagnostic for a concrete top-level harness call,
// preserving the author's exact written clause syntax and operand ordering.
fn call_precondition_failure(
    program: &Program,
    binding: &RecordBinding,
    amount_name: &str,
    amount: i64,
    current_state: &[i64],
    clause: &RequiresClause,
    span: Span,
) -> Box<Diagnostic> {
    let record_fields = &program.record(binding.record_type).fields;
    let state_i128: Vec<i128> = current_state.iter().map(|&v| i128::from(v)).collect();
    let field_label = |idx: usize| {
        format!(
            "{}.{}",
            binding.name,
            program.field(record_fields[idx]).name
        )
    };
    let field_known = |idx: usize| format!("{} == {}", field_label(idx), current_state[idx]);
    let group_known =
        |fields: &[usize]| -> Vec<String> { fields.iter().map(|&idx| field_known(idx)).collect() };

    let (required, known, conclusion) = match clause {
        RequiresClause::FieldAmountAtMost { field } => (
            format!("{amount_name} <= {}", field_label(*field)),
            vec![format!("{amount_name} == {amount}"), field_known(*field)],
            format!("{amount} <= {} is false", current_state[*field]),
        ),
        RequiresClause::FieldFloorDepletion {
            field,
            floor,
            amount_on_left: true,
        } => (
            format!("{amount_name} <= {} - {floor}", field_label(*field)),
            vec![format!("{amount_name} == {amount}"), field_known(*field)],
            format!(
                "{amount} <= {} - {} is false",
                current_state[*field],
                format_subtrahend(i128::from(*floor))
            ),
        ),
        RequiresClause::FieldFloorDepletion {
            field,
            floor,
            amount_on_left: false,
        } => (
            format!("{floor} <= {} - {amount_name}", field_label(*field)),
            vec![field_known(*field), format!("{amount_name} == {amount}")],
            format!(
                "{floor} <= {} - {} is false",
                current_state[*field],
                format_subtrahend(i128::from(amount))
            ),
        ),
        RequiresClause::FieldSumAtMost {
            field,
            ceiling,
            state_first: true,
        } => (
            format!("{} + {amount_name} <= {ceiling}", field_label(*field)),
            vec![field_known(*field), format!("{amount_name} == {amount}")],
            format!("{} + {amount} <= {ceiling} is false", current_state[*field]),
        ),
        RequiresClause::FieldSumAtMost {
            field,
            ceiling,
            state_first: false,
        } => (
            format!("{amount_name} + {} <= {ceiling}", field_label(*field)),
            vec![format!("{amount_name} == {amount}"), field_known(*field)],
            format!("{amount} + {} <= {ceiling} is false", current_state[*field]),
        ),
        RequiresClause::FieldAtLeastLiteral { field, floor } => (
            format!("{floor} <= {}", field_label(*field)),
            vec![field_known(*field)],
            format!("{floor} <= {} is false", current_state[*field]),
        ),
        RequiresClause::FieldAtMostLiteral { field, ceiling } => (
            format!("{} <= {ceiling}", field_label(*field)),
            vec![field_known(*field)],
            format!("{} <= {ceiling} is false", current_state[*field]),
        ),
        RequiresClause::AmountAtLeastLiteral { floor } => (
            format!("{floor} <= {amount_name}"),
            vec![format!("{amount_name} == {amount}")],
            format!("{floor} <= {amount} is false"),
        ),
        RequiresClause::AmountAtMostLiteral { ceiling } => (
            format!("{amount_name} <= {ceiling}"),
            vec![format!("{amount_name} == {amount}")],
            format!("{amount} <= {ceiling} is false"),
        ),
        RequiresClause::GroupAtLeastLiteral { fields, floor } => (
            format!(
                "{floor} <= {}",
                format_field_sum_names(program, &binding.name, record_fields, fields)
            ),
            group_known(fields),
            format!(
                "{floor} <= {} is false",
                format_field_sum_values(fields, &state_i128)
            ),
        ),
        RequiresClause::GroupAtMostLiteral { fields, ceiling } => (
            format!(
                "{} <= {ceiling}",
                format_field_sum_names(program, &binding.name, record_fields, fields)
            ),
            group_known(fields),
            format!(
                "{} <= {ceiling} is false",
                format_field_sum_values(fields, &state_i128)
            ),
        ),
        RequiresClause::GroupAmountAtMost { fields } => {
            let mut known = vec![format!("{amount_name} == {amount}")];
            known.extend(group_known(fields));
            (
                format!(
                    "{amount_name} <= {}",
                    format_field_sum_names(program, &binding.name, record_fields, fields)
                ),
                known,
                format!(
                    "{amount} <= {} is false",
                    format_field_sum_values(fields, &state_i128)
                ),
            )
        }
        RequiresClause::GroupFloorDepletion {
            fields,
            floor,
            amount_on_left: true,
        } => {
            let mut known = vec![format!("{amount_name} == {amount}")];
            known.extend(group_known(fields));
            (
                format!(
                    "{amount_name} <= {} - {floor}",
                    format_field_sum_names(program, &binding.name, record_fields, fields)
                ),
                known,
                format!(
                    "{amount} <= {} - {} is false",
                    format_field_sum_values(fields, &state_i128),
                    format_subtrahend(i128::from(*floor))
                ),
            )
        }
        RequiresClause::GroupFloorDepletion {
            fields,
            floor,
            amount_on_left: false,
        } => {
            let mut known = group_known(fields);
            known.push(format!("{amount_name} == {amount}"));
            (
                format!(
                    "{floor} <= {} - {amount_name}",
                    format_field_sum_names(program, &binding.name, record_fields, fields)
                ),
                known,
                format!(
                    "{floor} <= {} - {} is false",
                    format_field_sum_values(fields, &state_i128),
                    format_subtrahend(i128::from(amount))
                ),
            )
        }
        RequiresClause::GroupSumAtMost {
            fields,
            ceiling,
            state_first: true,
        } => {
            let mut known = group_known(fields);
            known.push(format!("{amount_name} == {amount}"));
            (
                format!(
                    "{} + {amount_name} <= {ceiling}",
                    format_field_sum_names(program, &binding.name, record_fields, fields)
                ),
                known,
                format!(
                    "{} + {amount} <= {ceiling} is false",
                    format_field_sum_values(fields, &state_i128)
                ),
            )
        }
        RequiresClause::GroupSumAtMost {
            fields,
            ceiling,
            state_first: false,
        } => {
            let mut known = vec![format!("{amount_name} == {amount}")];
            known.extend(group_known(fields));
            (
                format!(
                    "{amount_name} + {} <= {ceiling}",
                    format_field_sum_names(program, &binding.name, record_fields, fields)
                ),
                known,
                format!(
                    "{amount} + {} <= {ceiling} is false",
                    format_field_sum_values(fields, &state_i128)
                ),
            )
        }
    };

    Diagnostic {
        message: "precondition cannot be established".into(),
        span,
        required,
        known,
        conclusion,
    }
    .into()
}

fn check_call(
    program: &Program,
    call: &crate::hir::Call,
    values: &mut BTreeMap<(BindingId, FieldId), i64>,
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
                "expected {}, found {}; record types are distinct",
                program.record(function.state_type).name,
                program.record(binding.record_type).name
            ),
        ));
    }
    if !binding.mutable {
        return Err(semantic_error(
            call.span,
            "cannot mutably borrow immutable binding",
            format!("declare {} with let mut or let mutable", binding.name),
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
    let record_fields = &program.record(function.state_type).fields;
    let mut current_state = Vec::with_capacity(record_fields.len());
    for &field_id in record_fields {
        let Some(&val) = values.get(&(call.binding, field_id)) else {
            return Err(semantic_error(
                call.span,
                "uninitialized record field in prototype harness",
                "every canonical record field must be initialized before calling a verified function",
            ));
        };
        current_state.push(val);
    }

    let amount_name = &program.parameter(function.amount_param.parameter).name;
    let current_i128: Vec<i128> = current_state.iter().map(|&v| i128::from(v)).collect();
    for clause in &spec.requires {
        if !clause.holds(&current_i128, i128::from(call.amount)) {
            return Err(call_precondition_failure(
                program,
                binding,
                amount_name,
                call.amount,
                &current_state,
                clause,
                call.span,
            ));
        }
    }

    // Modular reasoning updates harness state strictly from functional ensures
    // equalities plus automatic frame preservation for fields untouched in the
    // callee body. If a callee mutates a field without publishing a functional
    // postcondition equality for that field, modular call tracking fails closed.
    let mut touched_in_body = vec![false; record_fields.len()];
    for step in &spec.body {
        touched_in_body[step.field] = true;
    }
    let mut next_fields: Vec<Option<i64>> = vec![None; record_fields.len()];
    for clause in &spec.ensures {
        let update = match &clause.kind {
            EnsuresClause::FieldEqualOld { field } => Some((*field, current_state[*field])),
            EnsuresClause::FieldSubAmount { field } => {
                let next = current_state[*field]
                    .checked_sub(call.amount)
                    .ok_or_else(|| {
                        semantic_error(
                            call.span,
                            "subtraction overflow",
                            "the checked subtraction must fit signed i64",
                        )
                    })?;
                Some((*field, next))
            }
            EnsuresClause::FieldAddAmount { field } => {
                let next = current_state[*field]
                    .checked_add(call.amount)
                    .ok_or_else(|| {
                        semantic_error(
                            call.span,
                            "addition overflow",
                            "the checked addition must fit signed i64",
                        )
                    })?;
                Some((*field, next))
            }
            EnsuresClause::FieldSubLiteral { field, delta } => {
                let next = current_state[*field].checked_sub(*delta).ok_or_else(|| {
                    semantic_error(
                        call.span,
                        "subtraction overflow",
                        "the checked subtraction must fit signed i64",
                    )
                })?;
                Some((*field, next))
            }
            EnsuresClause::FieldAddLiteral { field, delta } => {
                let next = current_state[*field].checked_add(*delta).ok_or_else(|| {
                    semantic_error(
                        call.span,
                        "addition overflow",
                        "the checked addition must fit signed i64",
                    )
                })?;
                Some((*field, next))
            }
            _ => None,
        };
        if let Some((field, next)) = update {
            if let Some(prev) = next_fields[field] {
                if prev != next {
                    return Err(semantic_error(
                        call.span,
                        "inconsistent postcondition equalities for harness state update",
                        "all functional postcondition equalities on a field must agree",
                    ));
                }
            } else {
                next_fields[field] = Some(next);
            }
        }
    }

    let mut committed = Vec::with_capacity(record_fields.len());
    for (idx, &field_id) in record_fields.iter().enumerate() {
        let val = if let Some(explicit) = next_fields[idx] {
            explicit
        } else if !touched_in_body[idx] {
            current_state[idx]
        } else {
            return Err(semantic_error(
                call.span,
                "modular harness call requires a functional postcondition for every mutated field",
                format!(
                    "add an ensures equality for {}.{} so modular callers have an exact post-call value",
                    program.parameter(function.state_param).name,
                    program.field(field_id).name
                ),
            ));
        };
        committed.push((field_id, val));
    }

    for (field_id, val) in committed {
        values.insert((call.binding, field_id), val);
    }
    Ok(())
}

// Single-field compatibility wrappers retained for exhaustive unit-test kernels,
// delegating directly to the unified exact integer multi-field prover.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProofRequires {
    AmountAtMostState,
    FloorDepletion { floor: i64, amount_on_left: bool },
    SumAtMostLiteral { ceiling: i64, state_first: bool },
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProofEnsures {
    SubtractAmount,
    AddAmount,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProofStep {
    op: VerifiedAssignOp,
    operand: Operand,
    span: Span,
}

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

#[cfg(test)]
fn prove_affine_spec(
    program: &Program,
    function: &VerifiedFunction,
    state: &RangeType,
    amount: &RangeType,
    requires: ProofRequires,
    ensures: ProofEnsures,
    body: &[ProofStep],
) -> VerificationResult {
    let req_clause = match requires {
        ProofRequires::AmountAtMostState => RequiresClause::FieldAmountAtMost { field: 0 },
        ProofRequires::FloorDepletion {
            floor,
            amount_on_left,
        } => RequiresClause::FieldFloorDepletion {
            field: 0,
            floor,
            amount_on_left,
        },
        ProofRequires::SumAtMostLiteral {
            ceiling,
            state_first,
        } => RequiresClause::FieldSumAtMost {
            field: 0,
            ceiling,
            state_first,
        },
    };
    let ens_clause = SpannedEnsuresClause {
        kind: match ensures {
            ProofEnsures::SubtractAmount => EnsuresClause::FieldSubAmount { field: 0 },
            ProofEnsures::AddAmount => EnsuresClause::FieldAddAmount { field: 0 },
        },
        span: function.ensures.span,
    };
    let multi_body: Vec<MultiProofStep> = body
        .iter()
        .map(|s| MultiProofStep {
            field: 0,
            op: s.op,
            operand: s.operand,
            span: s.span,
        })
        .collect();
    prove_multifield_spec(
        program,
        function,
        std::slice::from_ref(state),
        amount,
        &[req_clause],
        &[ens_clause],
        &multi_body,
    )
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
        let body: Vec<ProofStep> = proof_spec(&program, function)
            .unwrap()
            .body
            .into_iter()
            .map(|s| ProofStep {
                op: s.op,
                operand: s.operand,
                span: s.span,
            })
            .collect();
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

    // Verify that malformed multi-field verified and harness states (such as a
    // forged non-range record field or a harness binding omitting a declared range
    // field) remain gated before scalar selection while valid multi-field range
    // records prove cleanly with automatic frame preservation on untouched fields.
    #[test]
    fn unsupported_multi_field_verified_and_harness_state_is_gated_before_scalar_selection() {
        let p = crate::compile_source(include_str!("../../examples/battery_ok.bow")).unwrap();
        let original = verify_report(&p);
        assert_eq!((original.functions_proven, original.calls_checked), (1, 1));

        // 1. Valid second range field proves the verified body (preserving the untouched
        //    second field), while the unmodified 1-field RecordBinding is rejected by
        //    validate_binding for omitting the second field initializer.
        let mut incomplete_binding = p.clone();
        let mut second = incomplete_binding.fields[0].clone();
        second.id = crate::hir::FieldId(incomplete_binding.fields.len());
        second.name = "second".into();
        incomplete_binding.records[0].fields.push(second.id);
        incomplete_binding.fields.push(second);
        let incomplete_report = verify_report(&incomplete_binding);
        assert_eq!(
            (
                incomplete_report.functions_proven,
                incomplete_report.calls_checked
            ),
            (1, 0)
        );
        assert!(incomplete_report.diagnostics[0]
            .message
            .contains("incomplete or duplicate field initializers"));
        assert!(
            validate_binding(&incomplete_binding, &incomplete_binding.bindings[0])
                .unwrap_err()
                .message
                .contains("incomplete or duplicate field initializers")
        );

        // 2. Forged non-range field on a multi-field state record is gated before
        //    contract proving or harness execution.
        let mut non_range = incomplete_binding.clone();
        non_range.fields[1].ty = crate::hir::ValueType::Bool;
        let non_range_report = verify_report(&non_range);
        assert_eq!(
            (
                non_range_report.functions_proven,
                non_range_report.calls_checked
            ),
            (0, 0)
        );
        assert!(non_range_report.diagnostics[0]
            .message
            .contains("unsupported non-range field"));
        assert!(validate_binding(&non_range, &non_range.bindings[0])
            .unwrap_err()
            .message
            .contains("unsupported non-range field"));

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

    // Cross-check the exact integer multi-field prover against brute-force
    // concrete execution across coupled two-field domains, including polytopes
    // whose real LP relaxation has half-integer vertices such as
    // amount <= a && amount <= b && 1 <= a + b, coupled sum floors, transfers,
    // and frame-preservation postconditions.
    #[test]
    fn multifield_coupled_proofs_match_exhaustive_execution_on_small_domains() {
        let source = r#"
type Spare = range 0..2;
record Array {
    mirror_a: Spare,
    mirror_b: Spare
}
verified function pull_a(array: &mut Array, amount: Spare)
    requires amount <= array.mirror_a
    ensures array.mirror_a == old(array.mirror_a) - amount
{
    array.mirror_a -= amount;
}
"#;
        let prototype = crate::compile_source(source).unwrap();
        let template = prototype.functions[0].as_verified().unwrap();
        let span = template.body[0].span;
        let range_id = prototype
            .field(prototype.record(template.state_type).fields[0])
            .range_type()
            .unwrap();

        let bodies: &[&[(usize, VerifiedAssignOp, Option<i64>)]] = &[
            &[(0, VerifiedAssignOp::Subtract, None)],
            &[
                (0, VerifiedAssignOp::Subtract, None),
                (1, VerifiedAssignOp::Add, None),
            ],
            &[
                (0, VerifiedAssignOp::Subtract, None),
                (1, VerifiedAssignOp::Subtract, Some(1)),
            ],
            &[
                (0, VerifiedAssignOp::Subtract, None),
                (0, VerifiedAssignOp::Add, Some(1)),
                (0, VerifiedAssignOp::Subtract, Some(1)),
            ],
        ];

        let mut checked_cases = 0usize;
        for (a_lo, a_hi) in [(-1, 2), (0, 2), (1, 2)] {
            for (b_lo, b_hi) in [(-1, 2), (0, 2), (1, 2)] {
                for (y_lo, y_hi) in [(0, 1), (0, 2), (-1, 2)] {
                    for sum_floor in 0..=3 {
                        for exit_sum_floor in 0..=2 {
                            for couple_both_fields in [false, true] {
                                for body in bodies {
                                    let mut req = vec![
                                        RequiresClause::FieldAmountAtMost { field: 0 },
                                        RequiresClause::GroupFloorDepletion {
                                            fields: vec![0, 1],
                                            floor: sum_floor,
                                            amount_on_left: false,
                                        },
                                    ];
                                    if couple_both_fields {
                                        // Forces real LP half-integer vertices like (0.5, 0.5, 0.5)
                                        // when combined with sum_floor >= 1 on integer domains.
                                        req.push(RequiresClause::FieldAmountAtMost { field: 1 });
                                    }

                                    let ens = vec![
                                        SpannedEnsuresClause {
                                            kind: EnsuresClause::FieldSubAmount { field: 0 },
                                            span: template.ensures.span,
                                        },
                                        SpannedEnsuresClause {
                                            kind: EnsuresClause::FieldEqualOld { field: 1 },
                                            span: template.ensures.span,
                                        },
                                        SpannedEnsuresClause {
                                            kind: EnsuresClause::GroupAtLeastLiteral {
                                                fields: vec![0, 1],
                                                floor: exit_sum_floor,
                                            },
                                            span: template.ensures.span,
                                        },
                                    ];

                                    let mut has_inputs = false;
                                    let mut valid = true;
                                    for x0 in a_lo..=a_hi {
                                        for x1 in b_lo..=b_hi {
                                            for y in y_lo..=y_hi {
                                                let state = [i128::from(x0), i128::from(x1)];
                                                if !req
                                                    .iter()
                                                    .all(|c| c.holds(&state, i128::from(y)))
                                                {
                                                    continue;
                                                }
                                                has_inputs = true;
                                                let mut cur = [x0, x1];
                                                for &(f_idx, op, rhs_opt) in *body {
                                                    let rhs = rhs_opt.unwrap_or(y);
                                                    match op {
                                                        VerifiedAssignOp::Add => cur[f_idx] += rhs,
                                                        VerifiedAssignOp::Subtract => {
                                                            cur[f_idx] -= rhs
                                                        }
                                                    }
                                                    let (lo, hi) = if f_idx == 0 {
                                                        (a_lo, a_hi)
                                                    } else {
                                                        (b_lo, b_hi)
                                                    };
                                                    valid &= cur[f_idx] >= lo && cur[f_idx] <= hi;
                                                }
                                                valid &= cur[0] == x0 - y;
                                                valid &= cur[1] == x1;
                                                valid &= cur[0] + cur[1] >= exit_sum_floor;
                                            }
                                        }
                                    }

                                    let field_ranges = [
                                        RangeType {
                                            id: range_id,
                                            name: "MirrorA".into(),
                                            min: a_lo,
                                            max: a_hi,
                                            parent: None,
                                            origin: crate::hir::DeclarationOrigin::Source(
                                                template.span,
                                            ),
                                        },
                                        RangeType {
                                            id: range_id,
                                            name: "MirrorB".into(),
                                            min: b_lo,
                                            max: b_hi,
                                            parent: None,
                                            origin: crate::hir::DeclarationOrigin::Source(
                                                template.span,
                                            ),
                                        },
                                    ];
                                    let amount_range = RangeType {
                                        id: template.amount_param.ty,
                                        name: "Pull".into(),
                                        min: y_lo,
                                        max: y_hi,
                                        parent: None,
                                        origin: crate::hir::DeclarationOrigin::Source(
                                            template.span,
                                        ),
                                    };
                                    let proof_body: Vec<MultiProofStep> = body
                                        .iter()
                                        .map(|&(field, op, rhs_opt)| MultiProofStep {
                                            field,
                                            op,
                                            operand: match rhs_opt {
                                                Some(v) => Operand::Literal(v),
                                                None => Operand::Parameter,
                                            },
                                            span,
                                        })
                                        .collect();

                                    let outcome = prove_multifield_spec(
                                        &prototype,
                                        template,
                                        &field_ranges,
                                        &amount_range,
                                        &req,
                                        &ens,
                                        &proof_body,
                                    );
                                    assert_eq!(
                                        outcome.is_ok(),
                                        has_inputs && valid,
                                        "a={a_lo}..{a_hi}, b={b_lo}..{b_hi}, y={y_lo}..{y_hi}, sum_floor={sum_floor}, exit_sum_floor={exit_sum_floor}, couple={couple_both_fields}, body={body:?}"
                                    );
                                    checked_cases += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(checked_cases, 2_592);
    }
}

#[cfg(test)]
mod issue_226_coverage_tests {
    use super::*;
    use crate::hir::{FieldId, FunctionId, ParameterId, RangeTypeId, RecordId};

    // Verify fail-closed HIR integrity guards in compiler/verify/mod across
    // invalid/empty state records, invalid field/range IDs, foreign state
    // parameters, duplicate/unknown harness binding initializers, ordinary
    // function calls in top-level prototype harness, uninitialized field maps,
    // and conflicting functional postcondition equalities.
    #[test]
    fn issue_226_verifier_hir_integrity_and_harness_overflow_guards_fail_closed() {
        let base_src = "
type Charge = range 0..100;
record Battery {
    a: Charge,
    b: Charge
}
function ordinary_helper(b: &mut Battery, amount: Charge) {
    b.a += 0;
}
verified function drain(battery: &mut Battery, amount: Charge)
    requires amount <= battery.a
    ensures battery.a == old(battery.a) - amount
{
    battery.a -= amount;
}
let mut cell = Battery { a: 50, b: 50 };
drain(&mut cell, 10);
";
        let base = crate::compile_source(base_src).expect("compile verifier guard fixture");
        assert!(verify(&base).is_empty());

        // 1. Invalid RecordId on verified state fails closed.
        let mut bad_rec = base.clone();
        if let crate::hir::Function::Verified(vf) = &mut bad_rec.functions[1] {
            vf.state_type = RecordId(999);
        }
        assert!(verify(&bad_rec)[0]
            .message
            .contains("invalid record state in prototype verifier"));

        // 2. Empty record fields on verified state fails closed.
        let mut empty_rec = base.clone();
        empty_rec.records[0].fields.clear();
        assert!(verify(&empty_rec)[0]
            .message
            .contains("unsupported empty record state in prototype verifier"));

        // 3. Out-of-bounds FieldId on state record fails closed.
        let mut bad_field = base.clone();
        bad_field.records[0].fields[1] = FieldId(999);
        assert!(verify(&bad_field)[0]
            .message
            .contains("invalid record field identity in prototype verifier"));

        // 4. Out-of-bounds RangeTypeId on a state field fails closed.
        let mut bad_range = base.clone();
        bad_range.fields[0].ty = crate::hir::ValueType::Range(RangeTypeId(999));
        assert!(verify(&bad_range)[0]
            .message
            .contains("invalid field range identity in prototype verifier"));

        // 5. Statement mutating a foreign parameter (not function.state_param) fails closed.
        let mut foreign_param = base.clone();
        if let crate::hir::Function::Verified(vf) = &mut foreign_param.functions[1] {
            vf.body[0].target.parameter = ParameterId(999);
        }
        assert!(verify(&foreign_param)[0]
            .message
            .contains("not yet supported by the prototype verifier"));

        // 6. Unknown and duplicate field initializers in RecordBinding fail closed.
        let mut unknown_init = base.clone();
        unknown_init.bindings[0].fields[1].field = FieldId(999);
        assert!(validate_binding(&unknown_init, &unknown_init.bindings[0])
            .unwrap_err()
            .message
            .contains("unknown initializer field in prototype harness"));

        let mut dup_init = base.clone();
        dup_init.bindings[0].fields[1].field = dup_init.bindings[0].fields[0].field;
        assert!(validate_binding(&dup_init, &dup_init.bindings[0])
            .unwrap_err()
            .message
            .contains("duplicate initializer field in prototype harness"));

        // 7. Calling an ordinary (non-verified) function from a top-level prototype
        // harness call fails closed.
        let mut call_ord = base.clone();
        let ord_id: FunctionId = call_ord.functions[0].id();
        for stmt in &mut call_ord.statements {
            if let crate::hir::Statement::Call(call) = stmt {
                call.function = ord_id;
            }
        }
        let ord_rep = verify_report(&call_ord);
        assert!(ord_rep.diagnostics[0]
            .message
            .contains("top-level prototype calls require a verified function"));

        // 8. Missing field value in check_call state map fails closed with
        // uninitialized record field diagnostic.
        let base_call = base
            .statements
            .iter()
            .find_map(|s| match s {
                crate::hir::Statement::Call(c) => Some(c),
                _ => None,
            })
            .expect("base Call statement");
        let mut partial_values = std::collections::BTreeMap::new();
        partial_values.insert((base.bindings[0].id, base.records[0].fields[0]), 50);
        let uninit_err =
            check_call(&base, base_call, &mut partial_values).expect_err("missing field b");
        assert!(uninit_err
            .message
            .contains("uninitialized record field in prototype harness"));

        // 9. Signed i64 overflow in harness functional postcondition evaluation and
        // inconsistent postcondition equalities fail closed.
        let overflow_sub_src = "
type Wide = range -9223372036854775808..9223372036854775807;
record Cell { a: Wide, b: Wide }
verified function sub_step(c: &mut Cell, amount: Wide)
    requires -9223372036854775808 <= c.a
    ensures c.a == old(c.a) - amount
{
    c.a -= amount;
}
let mut cell = Cell { a: -9223372036854775807, b: 0 };
sub_step(&mut cell, 5);
";
        let ov_prog = crate::compile_source(overflow_sub_src).expect("compile overflow fixture");
        let ov_call = ov_prog
            .statements
            .iter()
            .find_map(|s| match s {
                crate::hir::Statement::Call(c) => Some(c),
                _ => None,
            })
            .expect("overflow Call statement");
        let mut ov_values = std::collections::BTreeMap::new();
        ov_values.insert(
            (ov_prog.bindings[0].id, ov_prog.records[0].fields[0]),
            i64::MIN + 1,
        );
        ov_values.insert((ov_prog.bindings[0].id, ov_prog.records[0].fields[1]), 0);
        let ov_err = check_call(&ov_prog, ov_call, &mut ov_values).expect_err("i64 sub overflow");
        assert_eq!(ov_err.message, "subtraction overflow");

        // Conflicting functional postconditions on the same field fail closed in
        // check_call when computing the post-call harness state update.
        let conflict_post_src = "
type Wide = range 0..20;
record Cell { a: Wide, b: Wide }
verified function dual_eq(c: &mut Cell, amount: Wide)
    requires c.a <= 10 && amount <= 5
    ensures c.a == old(c.a) + 1 && c.a == old(c.a) + 2
{
    c.a += 1;
}
let mut cell = Cell { a: 5, b: 5 };
dual_eq(&mut cell, 1);
";
        let conflict_prog =
            crate::compile_source(conflict_post_src).expect("compile dual_eq fixture");
        let conflict_call = conflict_prog
            .statements
            .iter()
            .find_map(|s| match s {
                crate::hir::Statement::Call(c) => Some(c),
                _ => None,
            })
            .expect("conflict Call statement");
        let mut conflict_vals = std::collections::BTreeMap::new();
        conflict_vals.insert(
            (
                conflict_prog.bindings[0].id,
                conflict_prog.records[0].fields[0],
            ),
            5,
        );
        conflict_vals.insert(
            (
                conflict_prog.bindings[0].id,
                conflict_prog.records[0].fields[1],
            ),
            5,
        );
        let conflict_err = check_call(&conflict_prog, conflict_call, &mut conflict_vals)
            .expect_err("conflicting functional postconditions must fail closed");
        assert!(conflict_err
            .message
            .contains("inconsistent postcondition equalities for harness state update"));
    }

    // Verify Issue #282 ([F-273-6]): unsupported-conjunct diagnostics in
    // multi-clause requires and ensures contracts (including partially
    // overlapping coupled multi-field groups rejected by
    // coupled_groups_are_disjoint) anchor directly at the offending conjunct
    // term.span rather than the outer conjunction root span, while single-clause
    // contracts preserve exact outer-clause span equality.
    #[test]
    fn f273_6_multiline_requires_and_ensures_anchor_at_offending_conjunct_span() {
        // 1. Multi-line ensures: conjunct 1 on line 6 is valid, conjunct 2 on line 7 is unsupported.
        let multiline_ensures_src = "\
// Conjunct 1 on line 6 is valid; conjunct 2 on line 7 is unsupported.
type Pct = range 0..100;
record Pair { a: Pct, b: Pct }
verified function bad_ensures(p: &mutable Pair, amount: Pct)
    requires amount <= p.a
    ensures p.a == old(p.a) - amount
         && p.b == old(p.a)
{
    p.a -= amount;
}
";
        let ens_prog = crate::compile_source(multiline_ensures_src).unwrap();
        let ens_diags = verify(&ens_prog);
        assert_eq!(ens_diags.len(), 1);
        assert_eq!(ens_diags[0].span.line, 7);
        assert_eq!(ens_diags[0].span.column, 13);
        let ens_rendered = ens_diags[0].render("multiline_ensures.bow", multiline_ensures_src);
        assert!(
            ens_rendered.contains("--> multiline_ensures.bow:7:13"),
            "{ens_rendered}"
        );
        assert!(
            ens_rendered.contains("7 |          && p.b == old(p.a)"),
            "{ens_rendered}"
        );
        assert!(
            !ens_rendered.contains("6 |     ensures p.a == old(p.a) - amount"),
            "{ens_rendered}"
        );

        // 2. Multi-line requires: conjunct 1 on line 5 is valid, conjunct 2 on line 6 is unsupported.
        let multiline_requires_src = "\
// Conjunct 1 on line 5 is valid; conjunct 2 on line 6 is unsupported.
type Pct = range 0..100;
record Pair { a: Pct, b: Pct }
verified function bad_requires(p: &mutable Pair, amount: Pct)
    requires amount <= p.a
          && p.a == p.b
    ensures p.a == old(p.a) - amount
{
    p.a -= amount;
}
";
        let req_prog = crate::compile_source(multiline_requires_src).unwrap();
        let req_diags = verify(&req_prog);
        assert_eq!(req_diags.len(), 1);
        assert_eq!(req_diags[0].span.line, 6);
        assert_eq!(req_diags[0].span.column, 14);
        let req_rendered = req_diags[0].render("multiline_requires.bow", multiline_requires_src);
        assert!(
            req_rendered.contains("--> multiline_requires.bow:6:14"),
            "{req_rendered}"
        );
        assert!(
            req_rendered.contains("6 |           && p.a == p.b"),
            "{req_rendered}"
        );
        assert!(
            !req_rendered.contains("5 |     requires amount <= p.a"),
            "{req_rendered}"
        );

        // 3. Multi-line requires with non-disjoint coupled groups: conjunct 1 on line 5
        //    couples {a, b}, conjunct 2 on line 6 bounds a, and conjunct 3 on line 7
        //    partially overlaps via {b, c}; diagnostic must anchor at line 7.
        let overlapping_groups_src = "\
// Coupled group {a, b} on line 5 is overlapped by {b, c} on line 7.
type Pct = range 0..100;
record Triple { a: Pct, b: Pct, c: Pct }
verified function bad_overlap(t: &mutable Triple, amount: Pct)
    requires 1 <= t.a + t.b
          && amount <= t.a
          && 1 <= t.b + t.c
    ensures t.a == old(t.a) - amount
{
    t.a -= amount;
}
";
        let ov_prog = crate::compile_source(overlapping_groups_src).unwrap();
        let ov_diags = verify(&ov_prog);
        assert_eq!(ov_diags.len(), 1);
        assert_eq!(ov_diags[0].span.line, 7);
        assert_eq!(ov_diags[0].span.column, 14);
        let ov_rendered = ov_diags[0].render("overlapping_groups.bow", overlapping_groups_src);
        assert!(
            ov_rendered.contains("--> overlapping_groups.bow:7:14"),
            "{ov_rendered}"
        );
        assert!(
            ov_rendered.contains("7 |           && 1 <= t.b + t.c"),
            "{ov_rendered}"
        );

        // 4. Single-conjunct contracts preserve exact function.requires.span /
        //    function.ensures.span equality.
        let single_req_src = "\
type Pct = range 0..100;
record Pair { a: Pct, b: Pct }
verified function single_bad_req(p: &mutable Pair, amount: Pct)
    requires p.a == p.b
    ensures p.a == old(p.a) - amount
{
    p.a -= amount;
}
";
        let single_req_prog = crate::compile_source(single_req_src).unwrap();
        let single_req_fn = single_req_prog.functions[0].as_verified().unwrap();
        assert_eq!(
            verify(&single_req_prog)[0].span,
            single_req_fn.requires.span
        );

        let single_ens_src = "\
type Pct = range 0..100;
record Pair { a: Pct, b: Pct }
verified function single_bad_ens(p: &mutable Pair, amount: Pct)
    requires amount <= p.a
    ensures p.b == old(p.a)
{
    p.a -= amount;
}
";
        let single_ens_prog = crate::compile_source(single_ens_src).unwrap();
        let single_ens_fn = single_ens_prog.functions[0].as_verified().unwrap();
        assert_eq!(verify(&single_ens_prog)[0].span, single_ens_fn.ensures.span);
    }
}
