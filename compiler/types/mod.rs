//! Expression and value-flow type legality. All semantic references are resolved IDs.
use crate::{
    diagnostics::Diagnostic,
    hir::{
        self, BinaryOp, ExprKind, ExprType, ParameterType, Program, TypedExpr, ValueType,
        VerifiedAssign, VerifiedFunction,
    },
    resolve::{
        ResolvedExpr, ResolvedExprKind, ResolvedFunction, ResolvedParameterType, ResolvedProgram,
        ResolvedValueStatement, ResolvedValueType,
    },
};
type TypeResult<T> = Result<T, Box<Diagnostic>>;

/// Type-check declarations, expressions and structured acyclic value flow; publish canonical HIR.
pub fn check(resolved: ResolvedProgram) -> Result<Program, Vec<Diagnostic>> {
    let mut program = resolved.declarations;
    for parameter in resolved.parameters {
        let ty = match parameter.ty {
            ResolvedParameterType::MutableRecord(id) => ParameterType::MutableRecord(id),
            ResolvedParameterType::Range(id) => ParameterType::Range(id),
            ResolvedParameterType::Value(ty) => {
                ParameterType::Value(value_type(ty, parameter.type_span).map_err(|e| vec![*e])?)
            }
        };
        program.parameters.push(hir::Parameter {
            id: parameter.id,
            function: parameter.function,
            name: parameter.name,
            ty,
            span: parameter.span,
        });
    }
    // Signature legality is checked before any body or ownership analysis, including
    // forward calls. No ordinary call can produce an escaping reference result.
    for function in &resolved.functions {
        if let ResolvedFunction::Ordinary(f) = function {
            let return_span = f.return_type_span.unwrap_or(f.span);
            let ty = f
                .return_type
                .map(|ty| value_type(ty, return_span))
                .transpose()
                .map_err(|e| vec![*e])?;
            if matches!(ty, Some(ValueType::SharedRef(_) | ValueType::MutableRef(_))) {
                return Err(vec![Diagnostic::semantic(
                    return_span,
                    "reference return types are not supported",
                    "escaping references and lifetime relationships remain unresolved",
                )]);
            }
        }
    }
    let mut diagnostics = Vec::new();
    for function in &resolved.functions {
        let result = match function {
            ResolvedFunction::Verified(f) => {
                verified_function(&program, &resolved.functions, f).map(hir::Function::Verified)
            }
            ResolvedFunction::Ordinary(f) => {
                value_function(&mut program, &resolved.functions, f).map(hir::Function::Ordinary)
            }
        };
        match result {
            Ok(function) => program.functions.push(function),
            Err(error) => {
                diagnostics.push(*error);
                // Failed local typing leaves no publishable local table; do not inspect it.
                if matches!(function, ResolvedFunction::Ordinary(_)) {
                    return Err(diagnostics);
                }
            }
        }
    }
    if diagnostics.is_empty() {
        program
            .validate_record_expressions()
            .map_err(|e| vec![*e])?;
        Ok(program)
    } else {
        Err(diagnostics)
    }
}
fn verified_function(
    program: &Program,
    functions: &[ResolvedFunction],
    f: &crate::resolve::ResolvedVerifiedFunction,
) -> TypeResult<VerifiedFunction> {
    let requires = expression(program, functions, &f.requires)?;
    contract(&requires, "requires")?;
    let ensures = expression(program, functions, &f.ensures)?;
    contract(&ensures, "ensures")?;
    let mut body = Vec::new();
    for statement in &f.body {
        let operand = expression(program, functions, &statement.operand)?;
        let target = ExprType::Range(statement.target.ty);
        // Verified compound assignments admit the target field's nominal range,
        // any declared nominal subrange of that target range, or an integer literal.
        let compatible_range = matches!(
            operand.ty,
            ExprType::Range(op_ty) if program.is_subrange_or_equal(op_ty, statement.target.ty)
        );
        if !compatible_range && operand.ty != ExprType::IntegerLiteral {
            return Err(incompatible(
                program,
                statement.span,
                statement.op.diagnostic_name(),
                target,
                operand.ty,
            ));
        }
        body.push(VerifiedAssign {
            op: statement.op,
            target: statement.target.clone(),
            operand,
            span: statement.span,
        });
    }
    Ok(VerifiedFunction {
        id: f.id,
        name: f.name.clone(),
        span: f.span,
        state_param: f.state_param,
        state_type: f.state_type,
        amount_param: f.amount_param,
        requires,
        ensures,
        body,
    })
}
// Targeted transfers terminate a lexical block but while always retains its
// false exit. Resolver has already rejected block suffixes after terminal flow.
fn ordinary_callee(
    functions: &[ResolvedFunction],
    function: hir::FunctionId,
    span: crate::lexer::Span,
) -> TypeResult<&crate::resolve::ResolvedValueFunction> {
    let ResolvedFunction::Ordinary(callee) = &functions[function.0] else {
        return Err(Diagnostic::semantic(
            span,
            "ordinary call requires an ordinary function",
            "mixed-assurance calls are not supported",
        )
        .into());
    };
    Ok(callee)
}
fn call_arguments(
    program: &Program,
    functions: &[ResolvedFunction],
    callee: &crate::resolve::ResolvedValueFunction,
    arguments: &[ResolvedExpr],
    span: crate::lexer::Span,
) -> TypeResult<Vec<TypedExpr>> {
    value_arguments(
        program,
        functions,
        arguments,
        callee.parameters.len(),
        &callee.name,
        span,
        |index| {
            let ParameterType::Value(expected) = program.parameter(callee.parameters[index]).ty
            else {
                return Err(Diagnostic::semantic(
                    span,
                    "invalid ordinary parameter type",
                    "ordinary signatures require bool, named ranges, or records",
                )
                .into());
            };
            Ok(expected)
        },
    )
}
fn value_arguments(
    program: &Program,
    functions: &[ResolvedFunction],
    arguments: &[ResolvedExpr],
    arity: usize,
    name: &str,
    span: crate::lexer::Span,
    mut expected: impl FnMut(usize) -> TypeResult<ValueType>,
) -> TypeResult<Vec<TypedExpr>> {
    if arguments.len() != arity {
        return Err(Diagnostic::semantic(
            span,
            format!("wrong argument count for {name}"),
            format!("expected {} arguments, found {}", arity, arguments.len()),
        )
        .into());
    }
    let mut typed = Vec::new();
    for (index, argument) in arguments.iter().enumerate() {
        let expected = expected(index)?;
        let argument = check_value(program, functions, argument, expected, "call argument")?;
        typed.push(argument);
    }
    Ok(typed)
}
fn falls_through(body: &[ResolvedValueStatement]) -> bool {
    match body.last() {
        Some(ResolvedValueStatement::Match { arms, .. }) => {
            arms.iter().any(|arm| falls_through(&arm.body))
        }
        Some(
            ResolvedValueStatement::Return { .. }
            | ResolvedValueStatement::ReturnNoValue { .. }
            | ResolvedValueStatement::Break { .. }
            | ResolvedValueStatement::Continue { .. },
        ) => false,
        Some(ResolvedValueStatement::If {
            then_body,
            else_body,
            ..
        }) => falls_through(then_body) || falls_through(else_body),
        _ => true,
    }
}
fn value_function(
    program: &mut Program,
    functions: &[ResolvedFunction],
    f: &crate::resolve::ResolvedValueFunction,
) -> TypeResult<hir::ValueFunction> {
    let return_type = f.return_type.map(|ty| value_type(ty, f.span)).transpose()?;
    if return_type.is_some() && falls_through(&f.body) {
        return Err(Diagnostic::semantic(
            f.span,
            "function may reach its closing brace without returning; value-returning Bowfin functions require 'return expression;'",
            "every structural function-completing path requires an explicit correctly typed return; while retains its false exit even for constant conditions; implicit block-tail returns are not supported",
        )
        .into());
    }
    let body = value_statements(program, functions, &f.body, return_type)?;
    Ok(hir::ValueFunction {
        id: f.id,
        name: f.name.clone(),
        parameters: f.parameters.clone(),
        return_type,
        effects: f.effects.clone(),
        body,
        span: f.span,
    })
}
fn value_statements(
    program: &mut Program,
    functions: &[ResolvedFunction],
    statements: &[ResolvedValueStatement],
    return_type: Option<ValueType>,
) -> TypeResult<Vec<hir::ValueStatement>> {
    let mut body = Vec::new();
    for statement in statements {
        let statement = match statement {
            ResolvedValueStatement::Match {
                scrutinee,
                arms,
                span,
            } => {
                let scrutinee = expression(program, functions, scrutinee)?;
                let ExprType::Result(result) = scrutinee.ty else {
                    return Err(Diagnostic::semantic(
                        scrutinee.span,
                        "match requires a Result value",
                        "only exhaustive two-variant statement Result matching is admitted",
                    )
                    .into());
                };
                let mut typed_arms = Vec::new();
                for arm in arms {
                    let ty = program.result_payload(result, arm.tag).ok_or_else(|| {
                        Box::new(Diagnostic::semantic(
                            arm.pattern_span,
                            "invalid Result payload identity",
                            "canonical Result type required",
                        ))
                    })?;
                    if arm.binding.0 != program.locals.len() {
                        return Err(Diagnostic::semantic(
                            arm.pattern_span,
                            "invalid Result arm binding identity",
                            "fresh lexical LocalIds must follow source order",
                        )
                        .into());
                    }
                    program.locals.push(hir::Local {
                        id: arm.binding,
                        function: arm.function,
                        name: arm.name.clone(),
                        mutable: false,
                        ty,
                        span: arm.pattern_span,
                    });
                    let body = value_statements(program, functions, &arm.body, return_type)?;
                    typed_arms.push(hir::MatchArm {
                        tag: arm.tag,
                        binding: arm.binding,
                        pattern_span: arm.pattern_span,
                        body,
                        span: arm.span,
                    });
                }
                hir::ValueStatement::Match {
                    scrutinee,
                    arms: typed_arms,
                    span: *span,
                }
            }
            ResolvedValueStatement::Break { span } => hir::ValueStatement::Break { span: *span },
            ResolvedValueStatement::Continue { span } => {
                hir::ValueStatement::Continue { span: *span }
            }
            ResolvedValueStatement::While {
                condition,
                body,
                span,
            } => {
                let condition = expression(program, functions, condition)?;
                if condition.ty != ExprType::Bool {
                    return Err(Diagnostic::semantic(
                        condition.span,
                        "while condition must have type Bool",
                        format!(
                            "found {}; there is no truthiness conversion",
                            display_type(program, condition.ty)
                        ),
                    )
                    .into());
                }
                let body = value_statements(program, functions, body, return_type)?;
                hir::ValueStatement::While {
                    condition,
                    body,
                    span: *span,
                }
            }
            ResolvedValueStatement::If {
                condition,
                then_body,
                else_body,
                span,
            } => {
                let condition = expression(program, functions, condition)?;
                if condition.ty != ExprType::Bool {
                    return Err(Diagnostic::semantic(
                        condition.span,
                        "if condition must have type Bool",
                        format!(
                            "found {}; there is no truthiness conversion",
                            display_type(program, condition.ty)
                        ),
                    )
                    .into());
                }
                let then_body = value_statements(program, functions, then_body, return_type)?;
                let else_body = value_statements(program, functions, else_body, return_type)?;
                hir::ValueStatement::If {
                    condition,
                    then_body,
                    else_body,
                    span: *span,
                }
            }
            ResolvedValueStatement::Let {
                id,
                function,
                name,
                mutable,
                initializer,
                propagation,
                span,
            } => {
                let initializer = expression(program, functions, initializer)?;
                let propagation = if let Some(syntax) = propagation {
                    let ExprType::Result(inner) = initializer.ty else {
                        return Err(Diagnostic::semantic(
                            initializer.span,
                            "or return requires an independently typed Result initializer",
                            "propagation supplies no constructor context",
                        )
                        .into());
                    };
                    let Some(ValueType::Result(outer)) = return_type else {
                        return Err(Diagnostic::semantic(
                            syntax.phrase,
                            "or return requires an ordinary Result-returning Value function",
                            "NoValue and other return types cannot propagate",
                        )
                        .into());
                    };
                    let failure = program
                        .result_payload(inner, hir::ResultTag::Error)
                        .expect("resolved Result");
                    if Some(failure) != program.result_payload(outer, hir::ResultTag::Error) {
                        // Render both Result signatures through their resolved
                        // success and failure payload types rather than exposing
                        // zero-based ResultTypeId arena indices.
                        let inner_display = display_type(program, ExprType::Result(inner));
                        let outer_display = display_type(program, ExprType::Result(outer));
                        let inner_failure = display_type(program, ExprType::from(failure));
                        let outer_failure = program
                            .result_payload(outer, hir::ResultTag::Error)
                            .map(|ty| display_type(program, ExprType::from(ty)))
                            .unwrap_or_else(|| "invalid canonical failure identity".into());
                        return Err(Diagnostic::semantic(
                            syntax.phrase,
                            "or return failure payload type mismatch",
                            format!(
                                "propagated {inner_display} and enclosing return type {outer_display} require exact failure identity: {inner_failure} versus {outer_failure}"
                            ),
                        )
                        .into());
                    }
                    Some(hir::Propagation {
                        span: *span,
                        inner,
                        outer,
                        failure,
                        syntax: *syntax,
                    })
                } else {
                    None
                };
                let ty = if let Some(propagation) = propagation {
                    program
                        .result_payload(propagation.inner, hir::ResultTag::Ok)
                        .expect("resolved Result")
                } else {
                    match initializer.ty {
                        ExprType::Result(id) => ValueType::Result(id),
                        ExprType::Bool => ValueType::Bool,
                        ExprType::Range(id) => ValueType::Range(id),
                        ExprType::Record(id) => ValueType::Record(id),
                        ExprType::Resource(id) => ValueType::Resource(id),
                        ExprType::SharedRef(ty) => ValueType::SharedRef(ty),
                        ExprType::MutableRef(ty) => ValueType::MutableRef(ty),
                        ExprType::IntegerLiteral => {
                            return Err(Diagnostic::semantic(
                            initializer.span,
                            "integer literal cannot materialize as a local value",
                            "general integer/literal materialization is unresolved; use a concrete bool, named range, or record expression",
                        ).into());
                        }
                    }
                };
                if *mutable && matches!(ty, ValueType::SharedRef(_) | ValueType::MutableRef(_)) {
                    return Err(Diagnostic::semantic(*span, "mutable local bindings require an owned non-reference value", "let mut marks owned locals as eligible for exclusive borrowing; reference bindings remain immutable").into());
                }
                program.locals.push(hir::Local {
                    mutable: *mutable,
                    id: *id,
                    function: *function,
                    name: name.clone(),
                    ty,
                    span: *span,
                });
                hir::ValueStatement::Let {
                    local: *id,
                    initializer,
                    propagation,
                    span: *span,
                }
            }
            ResolvedValueStatement::RecordDestructure {
                record,
                record_span,
                scrutinee_local,
                function,
                fields,
                initializer,
                span,
            } => {
                if program
                    .resources
                    .leaves
                    .iter()
                    .any(|leaf| leaf.record == *record)
                {
                    return Err(Diagnostic::semantic(
                        *record_span,
                        "primitive resource leaf records cannot be destructured directly",
                        "release opaque resource leaves through their declared release operation",
                    )
                    .into());
                }
                let initializer = expression(program, functions, initializer)?;
                if initializer.ty != ExprType::Record(*record) {
                    return Err(Diagnostic::semantic(
                        initializer.span,
                        format!(
                            "record destructuring pattern for {} cannot unpack expression of type {}",
                            program.record(*record).name,
                            display_type(program, initializer.ty)
                        ),
                        "destructure an expression whose type is the exact named record or linear record",
                    )
                    .into());
                }
                // Label the compiler-internal scrutinee carrier slot with the
                // validated record type name so it respects identifier-length
                // admission limits and never introduces a synthetic _destructure
                // local identifier. Ownership diagnostics report destructuring
                // transfers via Transfer::RecordDestructure(*record).
                let carrier_name = program.record(*record).name.clone();
                program.locals.push(hir::Local {
                    mutable: false,
                    id: *scrutinee_local,
                    function: *function,
                    name: carrier_name,
                    ty: ValueType::Record(*record),
                    span: *span,
                });
                let mut typed_fields = Vec::with_capacity(fields.len());
                for entry in fields {
                    let field_ty = program.field(entry.field).ty;
                    if !matches!(field_ty, ValueType::Range(_)) {
                        return Err(Diagnostic::semantic(
                            entry.field_span,
                            "record destructuring supports only declared named-range fields",
                            "source record fields must have named range types",
                        )
                        .into());
                    }
                    program.locals.push(hir::Local {
                        mutable: entry.mutable,
                        id: entry.local,
                        function: *function,
                        name: entry.name.clone(),
                        ty: field_ty,
                        span: entry.binding_span,
                    });
                    typed_fields.push(hir::DestructureField {
                        field: entry.field,
                        local: entry.local,
                        ty: field_ty,
                        span: entry.binding_span,
                    });
                }
                hir::ValueStatement::RecordDestructure {
                    record: *record,
                    scrutinee_local: *scrutinee_local,
                    initializer,
                    fields: typed_fields,
                    span: *span,
                }
            }
            ResolvedValueStatement::FieldAssign {
                owner,
                field_name,
                owner_span,
                field_span,
                value,
                span,
            } => {
                let ty = match owner {
                    hir::Place::Parameter(id) => match program.parameter(*id).ty {
                        ParameterType::Value(ty) => ty,
                        _ => unreachable!("resolved ordinary field target"),
                    },
                    hir::Place::Local(id) => program.local(*id).ty,
                };
                let (record, owned) = match ty {
                    ValueType::MutableRef(hir::ReferentType::Record(id)) => (id, None),
                    ValueType::SharedRef(hir::ReferentType::Record(_)) => return Err(Diagnostic::semantic(*owner_span,
                        "field assignment through a reference requires exact &mut Record authority",
                        "shared record references cannot write; no implicit reborrow or capability conversion is supported").into()),
                    ValueType::SharedRef(_) | ValueType::MutableRef(_) => return Err(Diagnostic::semantic(*owner_span,
                        "reference field assignment requires a record referent",
                        format!("found {}; only exact &mut Record references may assign a declared Copy field", display_type(program, ty.into()))).into()),
                    _ => {
                        let local = match owner {
                            hir::Place::Local(id) => *id,
                            hir::Place::Parameter(id) => return Err(Diagnostic::semantic(*owner_span, format!("cannot assign field of parameter {}", program.parameter(*id).name), "field assignment requires a directly named mutable owned record local; mutable owned parameters are unsupported").into()),
                        };
                        let ValueType::Record(record) = ty else {
                            return Err(Diagnostic::semantic(*owner_span, "field assignment requires an owned record local", format!("found {}", display_type(program, ty.into()))).into());
                        };
                        let target = program.local(local);
                        if !target.mutable {
                            return Err(Diagnostic::semantic(*owner_span,
                                format!("cannot assign field of immutable local {}", target.name),
                                "field assignment requires a let mut / let mutable owned record local").into());
                        }
                        (record, Some(local))
                    }
                };
                let field = program
                    .record(record)
                    .fields
                    .iter()
                    .copied()
                    .find(|id| program.field(*id).name == *field_name)
                    .ok_or_else(|| {
                        Box::new(Diagnostic::semantic(
                            *field_span,
                            format!(
                                "unknown field {field_name} for record {}",
                                program.record(record).name
                            ),
                            "assign a declared Copy field of the actual root record",
                        ))
                    })?;
                let value = check_value(
                    program,
                    functions,
                    value,
                    program.field(field).ty,
                    "field assignment RHS",
                )?;
                if let Some(local) = owned {
                    hir::ValueStatement::CopyFieldAssign {
                        owner: local,
                        record,
                        field,
                        owner_span: *owner_span,
                        field_span: *field_span,
                        value,
                        span: *span,
                    }
                } else {
                    hir::ValueStatement::CopyReferenceFieldAssign {
                        reference: *owner,
                        record,
                        field,
                        reference_span: *owner_span,
                        field_span: *field_span,
                        value,
                        span: *span,
                    }
                }
            }
            ResolvedValueStatement::Assign {
                target,
                value,
                span,
            } => {
                let local = match target {
                    hir::Place::Local(local) => *local,
                    hir::Place::Parameter(parameter) => {
                        return Err(Diagnostic::semantic(*span, format!("cannot assign parameter {}", program.parameter(*parameter).name), "direct reassignment requires an ordinary local; mutable owned parameters are unsupported").into());
                    }
                };
                let target = program.local(local);
                if matches!(target.ty, ValueType::Result(_)) {
                    return Err(Diagnostic::semantic(*span, "Result replacement is not admitted", "match, return, or transfer the complete Result; no outcome may be overwritten").into());
                }
                if matches!(
                    target.ty,
                    ValueType::SharedRef(_) | ValueType::MutableRef(_)
                ) {
                    return Err(Diagnostic::semantic(*span, format!("cannot reassign reference local {}", target.name), "reference provenance replacement is unresolved; direct reassignment requires a mutable owned Copy local").into());
                }
                if !target.mutable {
                    return Err(Diagnostic::semantic(
                        *span,
                        format!("cannot assign immutable local {}", target.name),
                        "direct reassignment requires a let mut / let mutable local",
                    )
                    .into());
                }
                let value = check_value(program, functions, value, target.ty, "assignment RHS")?;
                hir::ValueStatement::Assign {
                    local,
                    value,
                    span: *span,
                }
            }
            ResolvedValueStatement::DerefAssign {
                reference,
                value,
                span,
            } => {
                let (kind, referent) = reference_type(program, *reference, *span)?;
                if kind != hir::BorrowKind::Mutable {
                    return Err(Diagnostic::semantic(*span, "write-through requires an exclusive mutable reference", "shared references cannot write; no implicit capability conversion is supported").into());
                }
                let value = check_value(
                    program,
                    functions,
                    value,
                    referent.value_type(),
                    "write-through RHS",
                )?;
                hir::ValueStatement::DerefAssign {
                    reference: *reference,
                    value,
                    span: *span,
                }
            }
            ResolvedValueStatement::ReturnNoValue { span } => {
                if return_type.is_some() {
                    return Err(Diagnostic::semantic(*span, "bare return is permitted only in a no-value function", "value-returning functions require return expression; with the exact declared type").into());
                }
                hir::ValueStatement::ReturnNoValue { span: *span }
            }
            ResolvedValueStatement::CallNoValue {
                function,
                arguments,
                span,
            } => {
                let callee = ordinary_callee(functions, *function, *span)?;
                if callee.return_type.is_some() {
                    return Err(Diagnostic::semantic(*span, format!("value-returning function {} cannot be called as a statement", callee.name), "values cannot be silently discarded; no-value ordinary calls alone are statements").into());
                }
                let arguments = call_arguments(program, functions, callee, arguments, *span)?;
                hir::ValueStatement::CallNoValue {
                    function: *function,
                    arguments,
                    span: *span,
                }
            }
            ResolvedValueStatement::OnError {
                function,
                arguments,
                span,
            } => check_on_error_statement(program, functions, *function, arguments, *span)?,
            ResolvedValueStatement::Return { value, span } => {
                let Some(return_type) = return_type else {
                    return Err(Diagnostic::semantic(*span, "value return is not permitted in a no-value function", "an omitted result declaration means NoValue, not inference; use return; or normal function completion").into());
                };
                let value = check_value(program, functions, value, return_type, "return")?;
                hir::ValueStatement::Return { value, span: *span }
            }
        };
        body.push(statement);
    }
    Ok(body)
}

// Check LSEC Part A L2 semantic rules on an on error compensation call:
// 1. The callee must be an ordinary no-value function (returning no value and
//    introducing no fallible Result or new linear return value).
// 2. Arguments must be infallible (no Result values or trusted operations).
// 3. Exactly one parameter must have a linear value type, and that argument
//    must be a direct live local or parameter binding of the enclosing function,
//    with zero linear values constructed or moved in companion arguments.
fn check_on_error_statement(
    program: &hir::Program,
    functions: &[ResolvedFunction],
    function: hir::FunctionId,
    arguments: &[ResolvedExpr],
    span: crate::lexer::Span,
) -> TypeResult<hir::ValueStatement> {
    let callee = ordinary_callee(functions, function, span)?;
    if let Some(resolved_return_ty) = callee.return_type {
        let return_ty = value_type(resolved_return_ty, callee.span)?;
        let detail = if matches!(return_ty, ValueType::Result(_)) {
            "on error compensation calls must be infallible no-value functions; handle fallible cleanup explicitly with match"
        } else {
            "on error compensation calls must return no value so no return payload or new linear obligation is discarded on an error path"
        };
        return Err(Diagnostic::semantic(
            span,
            format!(
                "on error compensation function {} must return no value, found {}",
                callee.name,
                display_type(program, ExprType::from(return_ty))
            ),
            detail,
        )
        .into());
    }
    let typed_arguments = call_arguments(program, functions, callee, arguments, span)?;

    fn find_fallible_subexpr(expr: &hir::TypedExpr) -> Option<crate::lexer::Span> {
        if matches!(expr.ty, ExprType::Result(_))
            || matches!(expr.kind, hir::ExprKind::TrustedCall { .. })
        {
            return Some(expr.span);
        }
        match &expr.kind {
            hir::ExprKind::ResultConstruct { payload, .. }
            | hir::ExprKind::Unary {
                operand: payload, ..
            } => find_fallible_subexpr(payload),
            hir::ExprKind::RecordConstruct { fields, .. } => fields
                .iter()
                .find_map(|entry| find_fallible_subexpr(&entry.value)),
            hir::ExprKind::IfValue {
                condition,
                then_value,
                else_value,
            } => find_fallible_subexpr(condition)
                .or_else(|| find_fallible_subexpr(then_value))
                .or_else(|| find_fallible_subexpr(else_value)),
            hir::ExprKind::Call { arguments, .. }
            | hir::ExprKind::TrustedCall { arguments, .. } => {
                arguments.iter().find_map(find_fallible_subexpr)
            }
            hir::ExprKind::Binary { left, right, .. } => {
                find_fallible_subexpr(left).or_else(|| find_fallible_subexpr(right))
            }
            _ => None,
        }
    }

    fn find_linear_subexpr(
        program: &hir::Program,
        expr: &hir::TypedExpr,
    ) -> Option<crate::lexer::Span> {
        let is_linear = match expr.ty {
            ExprType::Record(id) => program.is_linear_record(id),
            ExprType::Resource(id) => program.is_linear_type(ValueType::Resource(id)),
            _ => false,
        };
        if is_linear {
            return Some(expr.span);
        }
        match &expr.kind {
            hir::ExprKind::ResultConstruct { payload, .. }
            | hir::ExprKind::Unary {
                operand: payload, ..
            } => find_linear_subexpr(program, payload),
            hir::ExprKind::RecordConstruct { fields, .. } => fields
                .iter()
                .find_map(|entry| find_linear_subexpr(program, &entry.value)),
            hir::ExprKind::IfValue {
                condition,
                then_value,
                else_value,
            } => find_linear_subexpr(program, condition)
                .or_else(|| find_linear_subexpr(program, then_value))
                .or_else(|| find_linear_subexpr(program, else_value)),
            hir::ExprKind::Call { arguments, .. }
            | hir::ExprKind::TrustedCall { arguments, .. } => arguments
                .iter()
                .find_map(|argument| find_linear_subexpr(program, argument)),
            hir::ExprKind::Binary { left, right, .. } => {
                find_linear_subexpr(program, left).or_else(|| find_linear_subexpr(program, right))
            }
            _ => None,
        }
    }

    for argument in &typed_arguments {
        if let Some(fallible_span) = find_fallible_subexpr(argument) {
            return Err(Diagnostic::semantic(
                fallible_span,
                "on error compensation arguments must be infallible and cannot produce Result values",
                "evaluate fallible Result operations before arming on error so error-path compensation itself cannot fail",
            )
            .into());
        }
    }

    let mut linear_indices = Vec::new();
    for (index, param_id) in callee.parameters.iter().enumerate() {
        let ParameterType::Value(param_ty) = program.parameter(*param_id).ty else {
            unreachable!("ordinary compensation parameters carry value types")
        };
        if program.is_linear_type(param_ty) {
            linear_indices.push(index);
        }
    }

    if linear_indices.is_empty() {
        // Distinguish borrowing a linear value vs passing a non-linear binding
        // so the programmer gets an exact, human-legible repair hint.
        for argument in &typed_arguments {
            if let hir::ExprKind::Borrow { place, .. } = argument.kind {
                let place_ty = match place {
                    hir::Place::Local(id) => program.local(id).ty,
                    hir::Place::Parameter(id) => match program.parameter(id).ty {
                        ParameterType::Value(ty) => ty,
                        _ => unreachable!("ordinary place"),
                    },
                };
                if program.is_linear_type(place_ty) {
                    let place_name = match place {
                        hir::Place::Local(id) => &program.local(id).name,
                        hir::Place::Parameter(id) => &program.parameter(id).name,
                    };
                    return Err(Diagnostic::semantic(
                        argument.span,
                        format!(
                            "on error compensation call {} borrows linear binding {} instead of consuming it by value",
                            callee.name, place_name
                        ),
                        "pass the linear binding by value to a consuming no-value function so error propagation discharges its must-consume obligation",
                    )
                    .into());
                }
            }
        }
        for argument in &typed_arguments {
            let direct_non_linear = match argument.kind {
                hir::ExprKind::Local(id) => Some((&program.local(id).name, program.local(id).ty)),
                hir::ExprKind::Parameter(id) => match program.parameter(id).ty {
                    ParameterType::Value(ty) => Some((&program.parameter(id).name, ty)),
                    _ => None,
                },
                _ => None,
            };
            if let Some((binding_name, binding_ty)) = direct_non_linear {
                if !matches!(
                    binding_ty,
                    ValueType::SharedRef(_) | ValueType::MutableRef(_)
                ) {
                    return Err(Diagnostic::semantic(
                        argument.span,
                        format!(
                            "cannot arm on error for non-linear binding {} of type {} in call to {}",
                            binding_name,
                            display_type(program, ExprType::from(binding_ty)),
                            callee.name
                        ),
                        "on error compensation applies only to linear bindings declared from a linear record type",
                    )
                    .into());
                }
            }
        }
        return Err(Diagnostic::semantic(
            span,
            format!(
                "on error compensation call {} must consume exactly one live linear binding by value, found zero linear parameters",
                callee.name
            ),
            "pass one live linear local or parameter by value to an infallible no-value consuming function",
        )
        .into());
    }

    if linear_indices.len() > 1 {
        return Err(Diagnostic::semantic(
            span,
            format!(
                "on error compensation call {} must consume exactly one live linear binding by value, found {}",
                callee.name,
                linear_indices.len()
            ),
            "arm one separate on error compensation statement per linear binding so compensations run and de-arm independently in reverse order",
        )
        .into());
    }

    let target_index = linear_indices[0];
    let target_argument = &typed_arguments[target_index];
    let target = match target_argument.kind {
        hir::ExprKind::Local(id) => hir::Place::Local(id),
        hir::ExprKind::Parameter(id) => hir::Place::Parameter(id),
        _ => {
            return Err(Diagnostic::semantic(
                target_argument.span,
                "on error compensation must pass an existing live linear local or parameter directly by name",
                "bind the linear value before arming on error and do not construct or return a fresh linear value inside the compensation call",
            )
            .into());
        }
    };

    for (index, argument) in typed_arguments.iter().enumerate() {
        if index != target_index {
            if let Some(linear_span) = find_linear_subexpr(program, argument) {
                return Err(Diagnostic::semantic(
                    linear_span,
                    "on error compensation companion arguments cannot construct or consume additional linear values",
                    "each on error statement may discharge only its single target linear binding without introducing or moving other linear values",
                )
                .into());
            }
        }
    }

    Ok(hir::ValueStatement::OnError {
        target,
        function,
        arguments: typed_arguments,
        span,
    })
}
fn value_type(ty: ResolvedValueType, span: crate::lexer::Span) -> TypeResult<ValueType> {
    Ok(match ty {
        ResolvedValueType::Result(id) => ValueType::Result(id),
        ResolvedValueType::Bool => ValueType::Bool,
        ResolvedValueType::Range(id) => ValueType::Range(id),
        ResolvedValueType::Record(id) => ValueType::Record(id),
        ResolvedValueType::Resource(id) => ValueType::Resource(id),
        ResolvedValueType::SharedRef(ty) => ValueType::SharedRef(ty),
        ResolvedValueType::MutableRef(ty) => ValueType::MutableRef(ty),
        ResolvedValueType::NestedReference => return Err(Diagnostic::semantic(span, "nested reference types are not supported", "reference referents must be bool, a named range, or a record; reborrowing remains unsupported").into()),
    })
}
// A bounded value check, deliberately not recursive expected-type synthesis.
fn check_value(
    program: &Program,
    functions: &[ResolvedFunction],
    expression: &ResolvedExpr,
    expected: ValueType,
    boundary: &str,
) -> TypeResult<TypedExpr> {
    if let ResolvedExprKind::ResultConstruct {
        tag,
        payload,
        variant_span,
    } = &expression.kind
    {
        let ValueType::Result(id) = expected else {
            return Err(Diagnostic::semantic(expression.span, "cannot infer complete Result type", "the constructor requires an independently established complete Result type, including both payload types; intrinsic recognition never falls back to ordinary lookup").into());
        };
        let payload_type = program.result_payload(id, *tag).ok_or_else(|| {
            Box::new(Diagnostic::semantic(
                expression.span,
                "invalid Result type",
                "canonical Result identity required",
            ))
        })?;
        let boundary = match tag {
            hir::ResultTag::Ok => "Result success payload",
            hir::ResultTag::Error => "Result error payload",
        };
        let payload = if matches!(payload.kind, ResolvedExprKind::ResultConstruct { .. }) {
            check_value(program, functions, payload, payload_type, boundary)?
        } else {
            // BD-037 does not form a named-range literal at a Result boundary.
            let value = self::expression(program, functions, payload)?;
            exact_value(program, &value, payload_type, boundary)?;
            value
        };
        return Ok(TypedExpr {
            kind: ExprKind::ResultConstruct {
                result: id,
                tag: *tag,
                payload: Box::new(payload),
                variant_span: *variant_span,
            },
            ty: ExprType::Result(id),
            span: expression.span,
        });
    }
    if let (ValueType::Range(id), ResolvedExprKind::IntegerLiteral(value)) =
        (expected, &expression.kind)
    {
        let range = program.range(id);
        if *value < range.min || *value > range.max {
            return Err(Diagnostic::semantic(
                expression.span,
                format!("{boundary} literal outside named range {}", range.name),
                format!(
                    "value {value} is outside inclusive bounds {}..{} of range {}",
                    range.min, range.max, range.name
                ),
            )
            .into());
        }
        return Ok(TypedExpr {
            kind: ExprKind::FormedRangeLiteral(*value),
            ty: ExprType::Range(id),
            span: expression.span,
        });
    }
    let expression = self::expression(program, functions, expression)?;
    exact_value(program, &expression, expected, boundary)?;
    Ok(expression)
}
fn exact_value(
    program: &Program,
    expression: &TypedExpr,
    expected: ValueType,
    boundary: &str,
) -> TypeResult<()> {
    let expected = ExprType::from(expected);
    if expression.ty == expected {
        return Ok(());
    }
    let nominal =
        matches!((expected, expression.ty), (ExprType::Range(a), ExprType::Range(b)) if a != b);
    let message = if nominal {
        format!("{boundary} type mismatch between distinct named ranges")
    } else if matches!((expected, expression.ty), (ExprType::Record(a), ExprType::Record(b)) if a != b)
    {
        format!("{boundary} type mismatch between distinct named records")
    } else {
        format!("{boundary} type mismatch")
    };
    Err(Diagnostic::semantic(
        expression.span,
        message,
        format!(
            "expected {}, found {}; value boundaries require exact concrete types; \
             only direct literals at independently established named-range boundaries may form range values",
            display_type(program, expected),
            display_type(program, expression.ty),
        ),
    )
    .into())
}
fn contract(expression: &TypedExpr, name: &str) -> TypeResult<()> {
    if expression.ty != ExprType::Bool {
        return Err(Diagnostic::semantic(
            expression.span,
            format!("{name} expression must have type Bool"),
            "contracts must be Boolean expressions",
        )
        .into());
    }
    Ok(())
}
fn display_type(program: &Program, ty: ExprType) -> String {
    // Bound recursion depth defensively against malformed synthetic Result
    // tables while formatting canonical Result<success: ..., failure: ...>
    // payloads up to and beyond MAX_RESULT_DEPTH.
    fn render(program: &Program, ty: ExprType, depth: usize) -> String {
        match ty {
            ExprType::Result(id) => {
                if depth > 64 {
                    return "Result<...>".into();
                }
                let success = program
                    .result_payload(id, hir::ResultTag::Ok)
                    .map(|payload| render(program, ExprType::from(payload), depth + 1))
                    .unwrap_or_else(|| "unknown".into());
                let failure = program
                    .result_payload(id, hir::ResultTag::Error)
                    .map(|payload| render(program, ExprType::from(payload), depth + 1))
                    .unwrap_or_else(|| "unknown".into());
                format!("Result<success: {success}, failure: {failure}>")
            }
            ExprType::Bool => "Bool".into(),
            ExprType::IntegerLiteral => "IntegerLiteral".into(),
            ExprType::Range(id) => format!("range {}", program.range(id).name),
            ExprType::Record(id) => format!("record {}", program.record(id).name),
            ExprType::Resource(_) => "resource Sensor".into(),
            ExprType::SharedRef(ty) => format!("&{}", display_referent(program, ty)),
            ExprType::MutableRef(ty) => format!("&mut {}", display_referent(program, ty)),
        }
    }
    render(program, ty, 0)
}
fn display_referent(program: &Program, ty: hir::ReferentType) -> String {
    match ty {
        hir::ReferentType::Bool => "bool".into(),
        hir::ReferentType::Range(id) => program.range(id).name.clone(),
        hir::ReferentType::Record(id) => program.record(id).name.clone(),
        hir::ReferentType::Resource(_) => "Sensor".into(),
    }
}
fn incompatible(
    program: &Program,
    span: crate::lexer::Span,
    operator: &str,
    left: ExprType,
    right: ExprType,
) -> Box<Diagnostic> {
    let message = match (left, right) {
        (ExprType::Range(a), ExprType::Range(b)) if a != b => format!(
            "incompatible named range types for {operator}: {} and {}",
            program.range(a).name,
            program.range(b).name
        ),
        _ => format!("incompatible operand types for {operator}"),
    };
    let rule = match operator {
        "&&" | "||" => "both operands must be Bool",
        "==" => "use two Bool operands, named ranges in the same domain family, or compatible range/literal operands",
        "<=" => "use named ranges in the same domain family or range/literal operands",
        "addition" => "at least one operand must be a named range, and the other must be that range, a nominal subrange or ancestor range, or an integer literal",
        "subtraction" => "the left operand must be a named range; the right must be that range, a nominal subrange of it, or an integer literal",
        "add-assignment" | "subtract-assignment" => "the right operand must be the target's named range, a nominal subrange of it, or an integer literal",
        _ => "operands must satisfy the documented operator type rule",
    };
    let nominal = matches!((left, right), (ExprType::Range(a), ExprType::Range(b)) if a != b);
    let restriction = if nominal {
        " This prototype does not permit implicit arithmetic or comparison between distinct named range types outside a compatible nominal subrange hierarchy."
    } else {
        ""
    };
    Diagnostic::semantic(
        span,
        message,
        format!(
            "found {} and {}; {rule}.{restriction}",
            display_type(program, left),
            display_type(program, right)
        ),
    )
    .into()
}
fn binary_type(
    program: &Program,
    span: crate::lexer::Span,
    op: BinaryOp,
    left: ExprType,
    right: ExprType,
) -> TypeResult<ExprType> {
    use ExprType::*;
    match (op, left, right) {
        (BinaryOp::And | BinaryOp::Or, Bool, Bool) | (BinaryOp::Equal, Bool, Bool) => Ok(Bool),
        // Comparisons admit any two nominal ranges sharing a common root domain
        // family while rejecting unrelated nominal domains even with equal bounds.
        (BinaryOp::Equal | BinaryOp::LessEqual, Range(a), Range(b))
            if program.same_range_domain(a, b) =>
        {
            Ok(Bool)
        }
        (BinaryOp::Equal | BinaryOp::LessEqual, Range(_), IntegerLiteral)
        | (BinaryOp::Equal | BinaryOp::LessEqual, IntegerLiteral, Range(_))
        | (BinaryOp::Equal | BinaryOp::LessEqual, IntegerLiteral, IntegerLiteral) => Ok(Bool),
        // Addition admits ancestor/subrange pairs in either order (returning the
        // ancestor range) or one named range with an integer literal; sibling
        // subranges and unrelated domains remain rejected without hidden widening.
        (BinaryOp::Add, Range(a), Range(b)) if program.is_subrange_or_equal(b, a) => Ok(Range(a)),
        (BinaryOp::Add, Range(a), Range(b)) if program.is_subrange_or_equal(a, b) => Ok(Range(b)),
        (BinaryOp::Add, Range(a), IntegerLiteral) | (BinaryOp::Add, IntegerLiteral, Range(a)) => {
            Ok(Range(a))
        }
        // Subtraction requires the right range operand to be equal to or a
        // declared subrange of the left range operand, returning the left range.
        (BinaryOp::Subtract, Range(a), Range(b)) if program.is_subrange_or_equal(b, a) => {
            Ok(Range(a))
        }
        (BinaryOp::Subtract, Range(a), IntegerLiteral) => Ok(Range(a)),
        _ => Err(incompatible(
            program,
            span,
            match op {
                BinaryOp::Add => "addition",
                BinaryOp::Subtract => "subtraction",
                _ => op.spelling(),
            },
            left,
            right,
        )),
    }
}
fn reference_type(
    program: &Program,
    reference: hir::Place,
    span: crate::lexer::Span,
) -> TypeResult<(hir::BorrowKind, hir::ReferentType)> {
    let ty = match reference {
        hir::Place::Parameter(id) => match program.parameter(id).ty {
            ParameterType::Value(ty) => ty,
            _ => unreachable!("resolver excludes verified dereference"),
        },
        hir::Place::Local(id) => program.local(id).ty,
    };
    match ty {
        ValueType::SharedRef(ty) => Ok((hir::BorrowKind::Shared, ty)),
        ValueType::MutableRef(ty) => Ok((hir::BorrowKind::Mutable, ty)),
        _ => Err(Diagnostic::semantic(
            span,
            "dereference requires a reference value",
            format!(
                "found {}; explicit dereference requires &T or &mut T",
                display_type(program, ty.into())
            ),
        )
        .into()),
    }
}
fn expression(
    program: &Program,
    functions: &[ResolvedFunction],
    input: &ResolvedExpr,
) -> TypeResult<TypedExpr> {
    let span = input.span;
    let (kind, ty) = match &input.kind {
        ResolvedExprKind::ResultConstruct { .. } => return Err(Diagnostic::semantic(span, "cannot infer complete Result type", "including both success and failure types: use an exact ordinary Result return or parameter boundary").into()),
        ResolvedExprKind::IfValue {
            condition,
            then_value,
            else_value,
        } => {
            let condition = expression(program, functions, condition)?;
            if condition.ty != ExprType::Bool {
                return Err(Diagnostic::semantic(
                    condition.span,
                    "if condition must have type Bool",
                    format!("found {}", display_type(program, condition.ty)),
                )
                .into());
            }
            let then_value = expression(program, functions, then_value)?;
            let else_value = expression(program, functions, else_value)?;
            for value in [&then_value, &else_value] {
                match value.ty {
                    ExprType::Resource(_) => return Err(Diagnostic::semantic(value.span, "conditional initializer cannot produce an opaque Resource", "Sensor conditional initialization is excluded").into()),
                    ExprType::Result(_) => return Err(Diagnostic::semantic(value.span, "conditional initializer cannot produce a Result value", "BD-025 permits only bool, named-range, and record conditional results").into()),
                    ExprType::SharedRef(_) | ExprType::MutableRef(_) => {
                        return Err(Diagnostic::semantic(
                            value.span,
                            "conditional initializer cannot produce a reference value",
                            "reference-valued conditional results remain unsupported",
                        )
                        .into())
                    }
                    ExprType::IntegerLiteral => {
                        return Err(Diagnostic::semantic(
                            value.span,
                            "conditional branch must have a concrete owned type",
                            "integer literals do not materialize a range type implicitly",
                        )
                        .into())
                    }
                    ExprType::Bool | ExprType::Range(_) | ExprType::Record(_) => {}
                }
            }
            if then_value.ty != else_value.ty {
                return Err(Diagnostic::semantic(
                    span,
                    "conditional branches must have the same type",
                    format!(
                        "found {} and {}; nominal identities must match exactly",
                        display_type(program, then_value.ty),
                        display_type(program, else_value.ty)
                    ),
                )
                .into());
            }
            let ty = then_value.ty;
            (
                ExprKind::IfValue {
                    condition: Box::new(condition),
                    then_value: Box::new(then_value),
                    else_value: Box::new(else_value),
                },
                ty,
            )
        }
        ResolvedExprKind::RecordConstruct { record, fields } => {
            let mut typed = Vec::new();
            for entry in fields {
                let value = check_value(
                    program,
                    functions,
                    &entry.value,
                    program.field(entry.field).ty,
                    "record field initializer",
                )?;
                typed.push(hir::RecordFieldInit {
                    field: entry.field,
                    value,
                    span: entry.span,
                });
            }
            (
                ExprKind::RecordConstruct {
                    record: *record,
                    fields: typed,
                },
                ExprType::Record(*record),
            )
        }
        ResolvedExprKind::CopyFieldRead {
            owner,
            field_name,
            field_span,
        } => {
            let ty = match owner {
                hir::Place::Parameter(id) => match program.parameter(*id).ty {
                    ParameterType::Value(ty) => ty,
                    _ => unreachable!("ordinary field owner"),
                },
                hir::Place::Local(id) => program.local(*id).ty,
            };
            let record = match ty {
                ValueType::Record(id) => id,
                ValueType::SharedRef(hir::ReferentType::Record(id)) | ValueType::MutableRef(hir::ReferentType::Record(id)) => id,
                ValueType::SharedRef(_) | ValueType::MutableRef(_) => return Err(Diagnostic::semantic(*field_span, "reference field read requires a record referent", format!("the reference has type {}; its referent is not a record with field {field_name}", display_type(program, ty.into()))).into()),
                _ => return Err(Diagnostic::semantic(span, "field read requires an owned record parameter or local", format!("found {}", display_type(program, ty.into()))).into()),
            };
            let field = program
                .record(record)
                .fields
                .iter()
                .copied()
                .find(|id| program.field(*id).name == *field_name)
                .ok_or_else(|| {
                    Box::new(Diagnostic::semantic(
                        *field_span,
                        format!(
                            "unknown field {field_name} for record {}",
                            program.record(record).name
                        ),
                        "read a declared field of the named record",
                    ))
                })?;
            let declaration = program.field(field);
            (
                if matches!(ty, ValueType::Record(_)) {
                    ExprKind::CopyFieldRead {
                        owner: *owner,
                        record,
                        field,
                    }
                } else {
                    ExprKind::CopyReferenceFieldRead {
                        reference: *owner,
                        record,
                        field,
                    }
                },
                ExprType::from(declaration.ty),
            )
        }
        ResolvedExprKind::BoolLiteral(value) => (ExprKind::BoolLiteral(*value), ExprType::Bool),
        ResolvedExprKind::IntegerLiteral(value) => {
            (ExprKind::IntegerLiteral(*value), ExprType::IntegerLiteral)
        }
        ResolvedExprKind::Parameter(id) => {
            let parameter = program.parameter(*id);
            let ty = match parameter.ty {
                ParameterType::Range(id) => ExprType::Range(id),
                ParameterType::Value(ty) => ty.into(),
                ParameterType::MutableRecord(_) => {
                    return Err(Diagnostic::semantic(
                        span,
                        format!(
                            "record parameter {} is not a numeric expression",
                            parameter.name
                        ),
                        "use its declared constrained field",
                    )
                    .into())
                }
            };
            (ExprKind::Parameter(*id), ty)
        }
        ResolvedExprKind::Local(id) => (ExprKind::Local(*id), program.local(*id).ty.into()),
        ResolvedExprKind::Deref { reference } => {
            let (_, referent) = reference_type(program, *reference, span)?;
            if matches!(referent, hir::ReferentType::Resource(_)) {
                return Err(Diagnostic::semantic(span, "opaque resources cannot be read through dereference", "shared observation cannot copy or move the Sensor owner").into());
            }
            (
                ExprKind::Deref {
                    reference: *reference,
                },
                referent.value_type().into(),
            )
        }
        ResolvedExprKind::Borrow { kind, place } => {
            let ty = match place {
                hir::Place::Parameter(id) => match program.parameter(*id).ty {
                    ParameterType::Value(ty) => ty,
                    _ => {
                        return Err(Diagnostic::semantic(
                            span,
                            "ordinary borrowing requires an ordinary owned place",
                            "verified state references use the existing restricted prototype",
                        )
                        .into())
                    }
                },
                hir::Place::Local(id) => program.local(*id).ty,
            };
            let referent = match ty {
                    ValueType::Result(_) => return Err(Diagnostic::semantic(span, "borrowing a Result is excluded in this phase", "match, return, or transfer the owned Result; Result is not a reference referent").into()),
                    ValueType::Bool => hir::ReferentType::Bool,
                ValueType::Range(id) => hir::ReferentType::Range(id),
                ValueType::Record(id) => hir::ReferentType::Record(id),
                ValueType::Resource(id) => {
                    if *kind == hir::BorrowKind::Mutable {
                        return Err(Diagnostic::semantic(span, "mutable Sensor references are excluded", "opaque resources permit shared observation only").into());
                    }
                    hir::ReferentType::Resource(id)
                }
                ValueType::SharedRef(_) | ValueType::MutableRef(_) => return Err(Diagnostic::semantic(span, "cannot borrow an existing reference value", "nested references and reborrowing are not supported; borrow an owned non-reference parameter or local").into()),
            };
            let ty = match kind {
                hir::BorrowKind::Shared => ExprType::SharedRef(referent),
                hir::BorrowKind::Mutable => ExprType::MutableRef(referent),
            };
            (
                ExprKind::Borrow {
                    kind: *kind,
                    place: *place,
                },
                ty,
            )
        }
        ResolvedExprKind::Call {
            function,
            arguments,
        } => {
            let callee = ordinary_callee(functions, *function, span)?;
            let Some(return_type) = callee.return_type else {
                return Err(Diagnostic::semantic(span, format!("no-value function {} cannot be used as an expression", callee.name), "NoValue calls produce no expression value; invoke them only as standalone call statements").into());
            };
            let typed = call_arguments(program, functions, callee, arguments, span)?;
            let ty = value_type(return_type, callee.span)?.into();
            (
                ExprKind::Call {
                    function: *function,
                    arguments: typed,
                },
                ty,
            )
        }
        ResolvedExprKind::TrustedCall { operation, arguments } => {
            let catalog = program.trusted.as_ref().expect("resolved selected catalog");
            let op = catalog.operation(*operation).expect("resolved trusted operation");
            let name = op.source_name.expect("resolved source-callable operation");
            let typed = value_arguments(program, functions, arguments, usize::from(op.parameter.is_some()), name, span, |_| Ok(op.parameter.expect("checked trusted arity").value_type()))?;
            (ExprKind::TrustedCall { operation: *operation, arguments: typed }, ExprType::Result(op.result.expect("source-callable trusted Result")))
        }
        ResolvedExprKind::FieldAccess(access) => {
            let ty = ExprType::Range(access.ty);
            (ExprKind::FieldAccess(access.clone()), ty)
        }
        ResolvedExprKind::OldField(access) => {
            let ty = ExprType::Range(access.ty);
            (ExprKind::OldField(access.clone()), ty)
        }
        ResolvedExprKind::Unary { op, operand } => {
            let operand = expression(program, functions, operand)?;
            if operand.ty != ExprType::Bool {
                return Err(Diagnostic::semantic(
                    span,
                    "Boolean negation requires Bool",
                    format!("found {}", display_type(program, operand.ty)),
                )
                .into());
            }
            (
                ExprKind::Unary {
                    op: *op,
                    operand: Box::new(operand),
                },
                ExprType::Bool,
            )
        }
        ResolvedExprKind::Binary { op, left, right } => {
            let left = expression(program, functions, left)?;
            let right = expression(program, functions, right)?;
            let ty = binary_type(program, span, *op, left.ty, right.ty)?;
            (
                ExprKind::Binary {
                    op: *op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                ty,
            )
        }
    };
    Ok(TypedExpr { kind, ty, span })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_source, resolve, verify::verify_report};

    #[test]
    fn conditional_nominal_types_remain_distinct_when_display_names_collide() {
        for declarations in [
            "type First = range 0..100; type Second = range 0..100;",
            "type Percent = range 0..100; record First { value: Percent } record Second { value: Percent }",
        ] {
            let source = format!("{declarations} fn f(flag: bool, a: First, b: Second) -> First {{ let chosen = if flag {{ a }} else {{ b }}; return chosen; }}");
            let ast = crate::parse_source(&source).unwrap();
            let mut resolved = crate::resolve::resolve(&ast).unwrap();
            for range in &mut resolved.declarations.ranges { range.name = "display".into(); }
            for record in &mut resolved.declarations.records { record.name = "display".into(); }
            let errors = check(resolved).unwrap_err();
            assert_eq!(errors[0].message, "conditional branches must have the same type");
            assert!(errors[0].required.contains("nominal identities must match exactly"));
        }
    }

    #[test]
    fn expression_typing_uses_ids_when_diagnostic_names_change() {
        let ast = parse_source(include_str!("../../examples/battery_ok.bow")).unwrap();
        let mut resolved = resolve::resolve(&ast).unwrap();
        let range = resolved.declarations.ranges[0].id;
        for declaration in &mut resolved.declarations.ranges {
            declaration.name = "display".into();
        }
        for parameter in &mut resolved.parameters {
            parameter.name = "display".into();
        }
        for field in &mut resolved.declarations.fields {
            field.name = "display".into();
        }
        let program = check(resolved).unwrap();
        assert_eq!(
            program.functions()[0].as_verified().unwrap().body[0]
                .operand
                .ty,
            ExprType::Range(range)
        );
        assert!(verify_report(&program).diagnostics.is_empty());

        for expression in [
            "amount <= battery.charge",
            "battery.charge == amount",
            "(battery.charge - amount) == 0",
        ] {
            let text = format!(
                "type Other = range 0..100;\n{}",
                include_str!("../../examples/battery.bow")
            )
            .replace("amount: Percent", "amount: Other")
            .replace(
                "requires amount <= battery.charge",
                &format!("requires {expression}"),
            );
            let mut resolved = resolve::resolve(&parse_source(&text).unwrap()).unwrap();
            assert_ne!(
                resolved.declarations.ranges[0].id,
                resolved.declarations.ranges[1].id
            );
            for range in &mut resolved.declarations.ranges {
                range.name = "display".into();
            }
            let errors = check(resolved).unwrap_err();
            assert!(errors[0].message.contains("incompatible named range types"));
            assert!(errors[0].message.contains("display and display"));
        }
    }
    #[test]
    fn value_flow_typing_uses_function_parameter_and_local_ids_after_metadata_renaming() {
        let source = "type Percent = range 0..100; type Other = range 0..100; fn identity(value: Percent) -> Percent { let predecessor_result = value; return predecessor_result; } fn wrapped(value: Percent) -> Percent { let first = identity(value); let second = first - 0; return second; }";
        fn rename(resolved: &mut ResolvedProgram) {
            for range in &mut resolved.declarations.ranges {
                range.name = "display".into();
            }
            for parameter in &mut resolved.parameters {
                parameter.name = "display".into();
            }
            for f in &mut resolved.functions {
                if let ResolvedFunction::Ordinary(f) = f {
                    f.name = "display".into();
                    for statement in &mut f.body {
                        if let ResolvedValueStatement::Let { name, .. } = statement {
                            *name = "display".into();
                        }
                    }
                }
            }
        }
        let mut resolved = resolve::resolve(&parse_source(source).unwrap()).unwrap();
        rename(&mut resolved);
        let program = check(resolved).unwrap();
        let identity = program.functions()[0].as_ordinary().unwrap();
        let wrapped = program.functions()[1].as_ordinary().unwrap();
        let hir::ValueStatement::Let { initializer, .. } = &wrapped.body[0] else {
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
        assert_eq!(
            arguments[0].kind,
            ExprKind::Parameter(wrapped.parameters[0])
        );
        assert_eq!(initializer.ty, ExprType::Range(program.ranges()[0].id));
        let hir::ValueStatement::Return { value, .. } = wrapped.body.last().unwrap() else {
            panic!("return")
        };
        assert_eq!(value.kind, ExprKind::Local(program.locals()[2].id));
        assert_eq!(program.local(program.locals()[2].id).function, wrapped.id);
        assert_eq!(program.functions()[0].name(), program.functions()[1].name());
        let bad = source.replace("fn wrapped(value: Percent)", "fn wrapped(value: Other)");
        let mut resolved = resolve::resolve(&parse_source(&bad).unwrap()).unwrap();
        rename(&mut resolved);
        let errors = check(resolved).unwrap_err();
        assert!(errors[0].message.contains("distinct named ranges"));
        assert!(errors[0].required.contains("display"));
    }
    #[test]
    fn reference_referent_identity_survives_colliding_diagnostic_names() {
        for (first, second, declarations) in [
            ("First", "Second", "type First = range 0..100; type Second = range 0..100;"),
            ("First", "Second", "type Percent = range 0..100; record First { value: Percent } record Second { value: Percent }"),
        ] {
            for prefix in ["&", "&mut "] {
                let source = format!("{declarations} fn sink(value: {prefix}{first}) -> bool {{ return true; }} fn bad(value: {prefix}{second}) -> bool {{ return sink(value); }}");
                let mut resolved = resolve::resolve(&parse_source(&source).unwrap()).unwrap();
                for range in &mut resolved.declarations.ranges { range.name = "display".into(); }
                for record in &mut resolved.declarations.records { record.name = "display".into(); }
                for parameter in &mut resolved.parameters { parameter.name = "display".into(); }
                let errors = check(resolved).unwrap_err();
                assert_eq!(errors.len(), 1);
                assert!(errors[0].message.contains("call argument type mismatch"));
                assert!(errors[0].required.contains("display"));
            }
        }
    }
    #[test]
    fn dereference_and_write_typing_use_canonical_referents_after_renaming() {
        fn rename(resolved: &mut ResolvedProgram) {
            for range in &mut resolved.declarations.ranges {
                range.name = "display".into();
            }
            for record in &mut resolved.declarations.records {
                record.name = "display".into();
            }
            for parameter in &mut resolved.parameters {
                parameter.name = "display".into();
            }
        }
        let prefix = "type First = range 0..100; type Second = range 0..100;";
        let source = format!("{prefix} fn set(value: &mut First, replacement: First) -> First {{ *value = replacement; return *value; }}");
        let mut resolved = resolve::resolve(&parse_source(&source).unwrap()).unwrap();
        rename(&mut resolved);
        let program = check(resolved).unwrap();
        let f = program.functions()[0].as_ordinary().unwrap();
        let hir::ValueStatement::DerefAssign {
            reference, value, ..
        } = &f.body[0]
        else {
            panic!("write")
        };
        assert_eq!(*reference, hir::Place::Parameter(f.parameters[0]));
        assert_eq!(value.ty, ExprType::Range(program.ranges()[0].id));
        let hir::ValueStatement::Return { value, .. } = &f.body[1] else {
            panic!("return")
        };
        assert_eq!(
            value.kind,
            ExprKind::Deref {
                reference: *reference
            }
        );
        assert_eq!(value.ty, ExprType::Range(program.ranges()[0].id));
        let source = source.replace("replacement: First", "replacement: Second");
        let mut resolved = resolve::resolve(&parse_source(&source).unwrap()).unwrap();
        rename(&mut resolved);
        let errors = check(resolved).unwrap_err();
        assert!(errors[0].message.contains("distinct named ranges"));
        assert!(errors[0].required.contains("display"));
    }
    #[test]
    fn literal_formation_selects_canonical_ids_despite_colliding_display_names() {
        let source="type P = range 0..100; type Q = range 0..100; fn p() -> P {return 80;} fn q() -> Q {return 80;}";
        let mut resolved = resolve::resolve(&parse_source(source).unwrap()).unwrap();
        for range in &mut resolved.declarations.ranges {
            range.name = "display".into();
        }
        let p = check(resolved).unwrap();
        for (index, function) in p.functions().iter().enumerate() {
            let hir::ValueStatement::Return { value, .. } =
                &function.as_ordinary().unwrap().body[0]
            else {
                panic!()
            };
            assert_eq!(value.kind, ExprKind::FormedRangeLiteral(80));
            assert_eq!(value.ty, ExprType::Range(p.ranges()[index].id));
        }
        assert_ne!(p.ranges()[0].id, p.ranges()[1].id);
    }

    // Focused unit regression for Issue #289 ([F-274-6]): verify that
    // display_type and or return failure-mismatch diagnostics format Result
    // types through their resolved success and failure payload types (including
    // nested Result payloads) rather than leaking zero-based ResultTypeId indices.
    #[test]
    fn issue_289_display_type_and_or_return_render_resolved_result_payloads() {
        let header = "
type Val = range 0..10;
type InnerErr = range 1..5;
type OuterErr = range 10..20;
record Packet { code: Val }
function mk_val(v: Val) -> Val { return v; }
function mk_outer_err(e: OuterErr) -> OuterErr { return e; }
function make_inner() -> Result<success: Val, failure: InnerErr> {
    return Ok(mk_val(1));
}
function make_nested() -> Result<success: Result<success: Packet, failure: InnerErr>, failure: OuterErr> {
    return Error(mk_outer_err(10));
}
";
        let cases: &[(&str, &str, &str, &str)] = &[
            (
                "return_type_mismatch",
                "function bad() -> bool { return make_inner(); }",
                "return type mismatch",
                "expected Bool, found Result<success: range Val, failure: range InnerErr>",
            ),
            (
                "if_condition_mismatch",
                "function bad() -> Val { if make_inner() { return 1; } return 0; }",
                "if condition must have type Bool",
                "found Result<success: range Val, failure: range InnerErr>",
            ),
            (
                "while_condition_mismatch",
                "function bad() -> Val { while make_inner() { return 1; } return 0; }",
                "while condition must have type Bool",
                "found Result<success: range Val, failure: range InnerErr>",
            ),
            (
                "nested_result_return_mismatch",
                "function bad() -> bool { return make_nested(); }",
                "return type mismatch",
                "expected Bool, found Result<success: Result<success: record Packet, failure: range InnerErr>, failure: range OuterErr>",
            ),
            (
                "or_return_failure_payload_mismatch",
                "function bad() -> Result<success: Val, failure: OuterErr> {
    let v = make_inner() or return;
    return Ok(v);
}",
                "or return failure payload type mismatch",
                "propagated Result<success: range Val, failure: range InnerErr> and enclosing return type Result<success: range Val, failure: range OuterErr> require exact failure identity: range InnerErr versus range OuterErr",
            ),
        ];

        for &(label, body, expected_msg, expected_req) in cases {
            let src = format!(
                "{header}
{body}
"
            );
            let resolved = resolve::resolve(&parse_source(&src).unwrap()).unwrap();
            let errors = check(resolved).expect_err(label);
            let rendered = errors
                .iter()
                .map(|d| format!("{} | {}", d.message, d.required))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                !rendered.contains('\x60'),
                "{label}: backtick in {rendered}"
            );
            assert!(
                !rendered.contains("Result type #") && !rendered.contains("Result #"),
                "{label}: leaked raw ResultTypeId arena index in {rendered}"
            );
            assert_eq!(errors[0].message, expected_msg, "{label}");
            assert!(
                errors[0].required.starts_with(expected_req),
                "{label}: got {}",
                errors[0].required
            );
        }
    }
}
