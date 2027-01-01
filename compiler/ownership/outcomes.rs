//! Unresolved outcome facts inside the existing ownership checker. Neither Move
//! availability nor cleanup custody is evidence that an outcome was handled.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Outcome {
    pub(super) result: hir::ResultTypeId,
    pub(super) origin: Span,
    pub(super) conditional: Option<Span>,
}

// Domain-proportional bounds governing Result outcome storage reservation and
// immutable witness-count ceilings across ownership analysis and validation:
// - max_function_holders: peak Result-typed parameters and locals in any
//   ordinary function, bounding live Checker.outcomes map entries per snapshot.
// - total_holders: total Result-typed parameters and locals across the program.
// - result_types: count of canonical ResultTypeId entries in the program.
// - witness_bound: deterministic upper bound on immutable Witness entries
//   emitted across one syntax-directed ownership pass over all ordinary functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutcomeBounds {
    pub(crate) max_function_holders: usize,
    pub(crate) total_holders: usize,
    pub(crate) result_types: usize,
    pub(crate) witness_bound: usize,
}

pub(crate) fn reservation_bounds(program: &Program) -> OutcomeBounds {
    let is_result_param = |id: ParameterId| {
        program
            .parameters()
            .get(id.0)
            .is_some_and(|p| matches!(p.ty, ParameterType::Value(ValueType::Result(_))))
    };
    let is_result_local = |id: LocalId| {
        program
            .locals()
            .get(id.0)
            .is_some_and(|l| matches!(l.ty, ValueType::Result(_)))
    };

    fn expr_witness_bound(program: &Program, expr: &TypedExpr) -> usize {
        match &expr.kind {
            ExprKind::ResultConstruct { payload, .. } => {
                1usize.saturating_add(expr_witness_bound(program, payload))
            }
            ExprKind::Local(id) => usize::from(
                program
                    .locals()
                    .get(id.0)
                    .is_some_and(|l| matches!(l.ty, ValueType::Result(_))),
            ),
            ExprKind::Parameter(id) => usize::from(
                program
                    .parameters()
                    .get(id.0)
                    .is_some_and(|p| matches!(p.ty, ParameterType::Value(ValueType::Result(_)))),
            ),
            ExprKind::RecordConstruct { fields, .. } => fields
                .iter()
                .map(|entry| expr_witness_bound(program, &entry.value))
                .fold(0usize, usize::saturating_add),
            ExprKind::IfValue {
                condition,
                then_value,
                else_value,
            } => expr_witness_bound(program, condition)
                .saturating_add(expr_witness_bound(program, then_value))
                .saturating_add(expr_witness_bound(program, else_value)),
            ExprKind::Call { arguments, .. } | ExprKind::TrustedCall { arguments, .. } => arguments
                .iter()
                .map(|arg| expr_witness_bound(program, arg))
                .fold(0usize, usize::saturating_add),
            ExprKind::Unary { operand, .. } => expr_witness_bound(program, operand),
            ExprKind::Binary { left, right, .. } => {
                expr_witness_bound(program, left).saturating_add(expr_witness_bound(program, right))
            }
            _ => 0,
        }
    }

    fn stmt_witness_bound(program: &Program, stmts: &[ValueStatement]) -> usize {
        let mut count = 0usize;
        for stmt in stmts {
            match stmt {
                ValueStatement::Let {
                    initializer,
                    propagation,
                    ..
                } => {
                    // Propagating locals emit one Action::Propagate plus one
                    // simulated error-edge Action::Exit; Result-typed Let
                    // bindings emit Action::Initialize counted in total_holders.
                    if propagation.is_some() {
                        count = count.saturating_add(2);
                    }
                    count = count.saturating_add(expr_witness_bound(program, initializer));
                }
                ValueStatement::Match {
                    scrutinee, arms, ..
                } => {
                    // Emits one Action::Match plus up to two arm-fallthrough
                    // Action::Exit witnesses; nested Result arm bindings are
                    // counted in total_holders.
                    count = count
                        .saturating_add(3)
                        .saturating_add(expr_witness_bound(program, scrutinee));
                    for arm in arms {
                        count = count.saturating_add(stmt_witness_bound(program, &arm.body));
                    }
                }
                ValueStatement::If {
                    condition,
                    then_body,
                    else_body,
                    ..
                } => {
                    count = count
                        .saturating_add(2)
                        .saturating_add(expr_witness_bound(program, condition))
                        .saturating_add(stmt_witness_bound(program, then_body))
                        .saturating_add(stmt_witness_bound(program, else_body));
                }
                ValueStatement::While {
                    condition, body, ..
                } => {
                    count = count
                        .saturating_add(1)
                        .saturating_add(expr_witness_bound(program, condition))
                        .saturating_add(stmt_witness_bound(program, body));
                }
                ValueStatement::Return { value, .. } => {
                    count = count
                        .saturating_add(1)
                        .saturating_add(expr_witness_bound(program, value));
                }
                ValueStatement::ReturnNoValue { .. }
                | ValueStatement::Break { .. }
                | ValueStatement::Continue { .. } => {
                    count = count.saturating_add(1);
                }
                ValueStatement::RecordDestructure { initializer, .. } => {
                    count = count.saturating_add(expr_witness_bound(program, initializer));
                }
                ValueStatement::Assign { value, .. }
                | ValueStatement::CopyFieldAssign { value, .. }
                | ValueStatement::CopyReferenceFieldAssign { value, .. }
                | ValueStatement::DerefAssign { value, .. } => {
                    count = count.saturating_add(expr_witness_bound(program, value));
                }
                ValueStatement::CallNoValue { arguments, .. }
                | ValueStatement::OnError { arguments, .. } => {
                    for arg in arguments {
                        count = count.saturating_add(expr_witness_bound(program, arg));
                    }
                }
            }
        }
        count
    }

    let mut max_function_holders = 0usize;
    let mut total_holders = 0usize;
    let mut ops = 0usize;
    for function in program.functions().iter().filter_map(|f| f.as_ordinary()) {
        let param_holders = function
            .parameters
            .iter()
            .filter(|&&id| is_result_param(id))
            .count();
        let local_holders = program
            .locals()
            .iter()
            .filter(|l| l.function == function.id && is_result_local(l.id))
            .count();
        let fn_holders = param_holders.saturating_add(local_holders);
        max_function_holders = max_function_holders.max(fn_holders);
        total_holders = total_holders.saturating_add(fn_holders);
        // Include one function-fallthrough Action::Exit check plus all body witnesses.
        ops = ops
            .saturating_add(1)
            .saturating_add(stmt_witness_bound(program, &function.body));
    }
    OutcomeBounds {
        max_function_holders,
        total_holders,
        result_types: program.result_types().len(),
        witness_bound: total_holders.saturating_add(ops).max(1),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Witness {
    function: FunctionId,
    origin: Span,
    action: Action,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Action {
    Initialize(Place, hir::ResultTypeId),
    Transfer {
        place: Place,
        result: hir::ResultTypeId,
        destination: Transfer,
    },
    Construct {
        result: hir::ResultTypeId,
        tag: hir::ResultTag,
        payload: Span,
    },
    Match {
        result: hir::ResultTypeId,
        bindings: [(hir::ResultTag, LocalId, Span); 2],
    },
    Propagate {
        local: LocalId,
        operation: hir::Propagation,
    },
    Exit,
}
#[cfg(test)]
thread_local! {
    pub(crate) static FAIL_ALLOCATION: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
pub(crate) fn allocation_fails() -> bool {
    FAIL_ALLOCATION.with(|c| match c.get() {
        Some(0) => true,
        Some(n) => {
            c.set(Some(n - 1));
            false
        }
        None => false,
    })
}
impl Checker<'_> {
    pub(super) fn witness(&self, origin: Span, action: Action) -> OwnershipResult {
        if let Some(trail) = &self.outcome_trail {
            let mut trail = trail.borrow_mut();
            let limit = self
                .context
                .map_or(4096usize * 4096, |c| c.outcome_limit.get());
            if trail.len() >= limit {
                if let Some(c) = self.context {
                    c.fail(crate::bounded::ResourceFailure::limit(
                        "Result outcome witness count",
                        origin,
                    ));
                }
                return Err(self.diagnostic(
                    origin,
                    "Result outcome witness count exhausted".into(),
                    "bounded immutable outcome evidence is required",
                    None,
                ));
            }
            #[cfg(test)]
            if trail.len() == trail.capacity() && allocation_fails() {
                if let Some(c) = self.context {
                    c.fail(crate::bounded::ResourceFailure::host(
                        "Result outcome witness allocation",
                        origin,
                    ));
                }
                return Err(self.diagnostic(
                    origin,
                    "Result outcome witness allocation failed".into(),
                    "no partial approval is published",
                    None,
                ));
            }
            trail.try_reserve_exact(1).map_err(|_| {
                if let Some(c) = self.context {
                    c.fail(crate::bounded::ResourceFailure::host(
                        "Result outcome witness allocation",
                        origin,
                    ));
                }
                self.diagnostic(
                    origin,
                    "Result outcome witness allocation failed".into(),
                    "no partial approval is published",
                    None,
                )
            })?;
            trail.push(Witness {
                function: self.function,
                origin,
                action,
            });
        }
        Ok(())
    }

    pub(super) fn initialize_outcome(&mut self, place: Place, ty: ValueType, origin: Span) {
        if let ValueType::Result(result) = ty {
            self.outcomes.insert(
                place,
                Outcome {
                    result,
                    origin,
                    conditional: None,
                },
            );
        }
    }

    pub(super) fn check_outcome_exit(
        &self,
        exits: impl Fn(Place) -> bool,
        span: Span,
    ) -> OwnershipResult {
        if let Some((place, outcome)) = self.outcomes.iter().find(|(p, _)| exits(**p)) {
            // Report the unresolved Result binding's actual introduction span
            // and any branch or short-circuit conditional handling divergence
            // directly, rather than routing outcome.origin through
            // Checker::diagnostic's borrow-conflict note formatter.
            let (name, _) = self.metadata(*place);
            let mut known = vec![format!(
                "Result outcome {name} was introduced at line {}, column {}",
                outcome.origin.line, outcome.origin.column
            )];
            if let Some(conditional) = outcome.conditional {
                known.push(format!(
                    "conditional handling diverged at line {}, column {}",
                    conditional.line, conditional.column
                ));
            }
            return Err(Diagnostic {
                message: format!(
                    "{}unresolved Result outcome {name} at structured exit",
                    if outcome.conditional.is_some() {
                        "conditionally "
                    } else {
                        ""
                    }
                ),
                span,
                required: "on every successful path, exhaustively match the Result, return it as the complete exact Result, or transfer it to an exact Result receiver; cleanup and conditional Move unavailability do not acknowledge an outcome".into(),
                known,
                conclusion:
                    "ownership checking stopped; this program has not been established valid"
                        .into(),
            }
            .into());
        }
        self.witness(span, Action::Exit)
    }

    pub(super) fn propagating_local(
        &mut self,
        local: LocalId,
        initializer: &TypedExpr,
        operation: hir::Propagation,
    ) -> OwnershipResult {
        // Initializer has ordinary permissions. The Error edge cannot grant
        // terminal-return permission to pre-existing loop Move owners.
        self.expression(initializer, Transfer::Propagate(local))?;
        self.expire();
        self.witness(
            operation.syntax.phrase,
            Action::Propagate { local, operation },
        )?;
        let mut failure = self.clone();
        // Simulate active LIFO on error compensations before checking that every
        // live linear obligation and Result outcome is discharged on the error edge.
        failure.simulate_exit_compensations(operation.syntax.phrase)?;
        failure.remaining = FutureUses::new();
        failure.expire();
        failure.check_outcome_exit(|_| true, operation.syntax.phrase)?;
        failure.check_linear_exit(
            |_| true,
            operation.syntax.phrase,
            "across or return error propagation",
        )?;
        if failure.loans.values().any(|loan| loan.held != 0) {
            return Err(failure.diagnostic(
                operation.syntax.phrase,
                "propagated return has active reference holds".into(),
                "ordinary return requires completed operation holds",
                None,
            ));
        }
        if let Some(custody) = &mut failure.cleanup_custody {
            custody.retire(
                |_| true,
                operation.syntax.phrase,
                crate::effects::custody::Kind::Return,
            );
        }
        if let (Some(success), Some(failed)) = (&mut self.cleanup_custody, &failure.cleanup_custody)
        {
            success.merge_sites(failed);
        }
        Ok(())
    }

    pub(super) fn match_result(
        &mut self,
        scrutinee: &TypedExpr,
        arms: &[hir::MatchArm],
        span: Span,
        function: FunctionId,
        after: &FutureUses,
    ) -> OwnershipResult<Flow> {
        if arms.len() != 2 || arms[0].tag == arms[1].tag {
            return Err(self.diagnostic(
                span,
                "invalid Result arm coverage".into(),
                "one canonical Ok and one Error arm are required",
                None,
            ));
        }
        let ExprType::Result(result) = scrutinee.ty else {
            return Err(self.diagnostic(
                span,
                "match requires a Result".into(),
                "only the fixed two-variant Result match is admitted",
                None,
            ));
        };
        self.witness(
            span,
            Action::Match {
                result,
                bindings: [
                    (arms[0].tag, arms[0].binding, arms[0].pattern_span),
                    (arms[1].tag, arms[1].binding, arms[1].pattern_span),
                ],
            },
        )?;
        self.expression(scrutinee, Transfer::Match)?;
        self.expire();
        self.assert_no_holds();
        let mut yes = self.clone();
        let mut no = self.clone();
        for (state, arm) in [(&mut yes, &arms[0]), (&mut no, &arms[1])] {
            let declaration = self.program.locals().get(arm.binding.0).ok_or_else(|| {
                self.diagnostic(
                    span,
                    "invalid Result binding".into(),
                    "canonical arm-local binding required",
                    None,
                )
            })?;
            if declaration.function != function
                || Some(declaration.ty) != self.program.result_payload(result, arm.tag)
            {
                return Err(self.diagnostic(
                    span,
                    "invalid Result binding type".into(),
                    "the selected binding has the exact active payload type",
                    None,
                ));
            }
            let place = Place::Local(arm.binding);
            state.in_scope_places.insert(place);
            if ownership_kind(declaration.ty) == OwnershipKind::Move {
                state.states.insert(place, State::Available);
            }
            // An inner Result or linear payload bound by an exhaustive match
            // arm introduces a fresh path-local obligation for that arm.
            state.initialize_outcome(place, declaration.ty, arm.pattern_span);
            state.initialize_linear(place, declaration.ty, arm.pattern_span);
            if let ValueType::Result(ty) = declaration.ty {
                state.witness(arm.pattern_span, Action::Initialize(place, ty))?;
            }
            if let Some(custody) = &mut state.cleanup_custody {
                custody.initialize(place, declaration.ty);
            }
        }
        let yes_flow = yes.statements_with(&arms[0].body, function, after)?;
        let no_flow = no.statements_with(&arms[1].body, function, after)?;
        self.finish_branches(
            yes,
            no,
            yes_flow,
            no_flow,
            &arms[0].body,
            &arms[1].body,
            after,
            span,
        )
    }
}

#[cfg(test)]
mod issue_226_coverage_tests {
    use super::*;
    use crate::{parse_source, resolve, types};

    // Verify fail-closed ownership unit guards across bounded Result outcome
    // witness exhaustion, malformed Result match HIR structures, missing Result
    // outcome authority, direct linear replace_owned rejection, and malformed
    // on error HIR arming invariants.
    #[test]
    fn issue_226_outcome_witness_limits_and_malformed_hir_guards_fail_closed() {
        let src = "
type Code = range 0..10;
linear record Token { id: Code }
record Boxed { id: Code }
function retire_token(t: Token) {
    let Token { id } = t;
    let _u = id;
}
function ret_val(t: Token) -> Code {
    let Token { id } = t;
    return id;
}
function with_ref(r: &Boxed, t: Token) {
    let Token { id } = t;
    let _u = r.id + id;
}
function pair_tokens(a: Token, b: Token) {
    let Token { id: ia } = a;
    let Token { id: ib } = b;
    let _u = ia + ib;
}
function plain_only(b: Boxed) {
    let _u = b.id;
}
function mk_token() -> Token {
    return Token { id: 1 };
}
function mk_code(c: Code) -> Code {
    return c;
}
function mk_res() -> Result<success: Code, failure: Code> {
    return Ok(mk_code(1));
}
function driver(flag: bool) -> Result<success: Code, failure: Code> {
    let r = mk_res();
    match r {
        Ok(v) => { return Ok(v); }
        Error(e) => { return Error(e); }
    }
}
";
        let ast = parse_source(src).expect("parse fixture");
        let program = types::check(resolve::resolve(&ast).expect("resolve")).expect("typecheck");
        let driver_fn = program
            .functions()
            .iter()
            .filter_map(|f| f.as_ordinary())
            .find(|f| f.name == "driver")
            .expect("driver fn");
        let span = driver_fn.span;

        // 1. Bounded Result outcome witness count exhaustion records a Limit
        // failure on bounded::Context and fails closed cleanly.
        let ctx = crate::bounded::Context::new(crate::bounded::AdmissionLimits::default());
        ctx.outcome_limit.set(1);
        let mut limited_checker = Checker::new(&program, driver_fn);
        limited_checker.context = Some(&ctx);
        limited_checker.outcome_trail = Some(Rc::new(std::cell::RefCell::new(Vec::new())));
        let limit_err = limited_checker.body(driver_fn).expect_err("exhaust limit");
        assert_eq!(limit_err.message, "Result outcome witness count exhausted");
        assert_eq!(
            ctx.failure.get().map(|f| (f.kind, f.resource)),
            Some((
                crate::bounded::ResourceKind::Limit,
                "Result outcome witness count"
            ))
        );

        // 2. Malformed Result match HIR guards in match_result: single arm,
        // duplicate arm tags, non-Result scrutinee, out-of-bounds LocalId, and
        // wrong arm binding payload type.
        let ValueStatement::Match {
            scrutinee, arms, ..
        } = &driver_fn.body[1]
        else {
            panic!("expected Match statement");
        };
        let empty_future = FutureUses::new();

        let mut c_one_arm = Checker::new(&program, driver_fn);
        c_one_arm
            .statements(&driver_fn.body[..1], driver_fn.id)
            .unwrap();
        let err_one = c_one_arm
            .match_result(scrutinee, &arms[..1], span, driver_fn.id, &empty_future)
            .expect_err("1-arm match must fail");
        assert_eq!(err_one.message, "invalid Result arm coverage");

        let mut dup_arms = arms.clone();
        dup_arms[1].tag = dup_arms[0].tag;
        let mut c_dup = Checker::new(&program, driver_fn);
        c_dup
            .statements(&driver_fn.body[..1], driver_fn.id)
            .unwrap();
        let err_dup = c_dup
            .match_result(scrutinee, &dup_arms, span, driver_fn.id, &empty_future)
            .expect_err("duplicate arm tag must fail");
        assert_eq!(err_dup.message, "invalid Result arm coverage");

        let non_res_scrutinee = TypedExpr {
            kind: ExprKind::BoolLiteral(true),
            ty: ExprType::Bool,
            span,
        };
        let mut c_non_res = Checker::new(&program, driver_fn);
        let err_non_res = c_non_res
            .match_result(&non_res_scrutinee, arms, span, driver_fn.id, &empty_future)
            .expect_err("non-Result scrutinee must fail");
        assert_eq!(err_non_res.message, "match requires a Result");

        let mut oob_arms = arms.clone();
        oob_arms[0].binding = LocalId(9999);
        let mut c_oob = Checker::new(&program, driver_fn);
        c_oob
            .statements(&driver_fn.body[..1], driver_fn.id)
            .unwrap();
        let err_oob = c_oob
            .match_result(scrutinee, &oob_arms, span, driver_fn.id, &empty_future)
            .expect_err("OOB binding must fail");
        assert_eq!(err_oob.message, "invalid Result binding");

        // Point the arm binding at the bool parameter of driver to trigger
        // payload type mismatch.
        let bad_ty_arms = arms.clone();
        let mut prog_bad_ty = program.clone();
        let ok_binding_id = bad_ty_arms[0].binding;
        prog_bad_ty.locals[ok_binding_id.0].ty = ValueType::Bool;
        let driver_bad_ty = prog_bad_ty
            .functions()
            .iter()
            .filter_map(|f| f.as_ordinary())
            .find(|f| f.name == "driver")
            .unwrap();
        let mut c_bad_ty = Checker::new(&prog_bad_ty, driver_bad_ty);
        c_bad_ty
            .statements(&driver_bad_ty.body[..1], driver_bad_ty.id)
            .unwrap();
        let err_bad_ty = c_bad_ty
            .match_result(
                scrutinee,
                &bad_ty_arms,
                span,
                driver_bad_ty.id,
                &empty_future,
            )
            .expect_err("mismatched binding type must fail");
        assert_eq!(err_bad_ty.message, "invalid Result binding type");

        // 3. Consuming a Result local after clearing its outcome entry triggers
        // the missing Result outcome authority invariant guard.
        let mut c_no_auth = Checker::new(&program, driver_fn);
        c_no_auth
            .statements(&driver_fn.body[..1], driver_fn.id)
            .unwrap();
        let ValueStatement::Let { local: r_local, .. } = driver_fn.body[0] else {
            panic!("expected Let");
        };
        c_no_auth.outcomes.clear();
        let err_no_auth = c_no_auth
            .consume(Place::Local(r_local), span, Transfer::Return(driver_fn.id))
            .expect_err("missing Result outcome authority must fail");
        assert_eq!(err_no_auth.message, "missing Result outcome authority");

        // 4. Direct replace_owned on a linear local and malformed arm_on_error
        // calls fail closed without panicking.
        let linear_src = "
type Code = range 0..10;
linear record Token { id: Code }
record Boxed { id: Code }
function retire_token(t: Token) {
    let Token { id } = t;
    let _u = id;
}
function ret_val(t: Token) -> Code {
    let Token { id } = t;
    return id;
}
function pair_tokens(a: Token, b: Token) {
    let Token { id: ia } = a;
    let Token { id: ib } = b;
    let _u = ia + ib;
}
function plain_only(b: Boxed) {
    let _u = b.id;
}
function mk_token() -> Token {
    return Token { id: 1 };
}
function holder() {
    let mutable t1 = Token { id: 1 };
    let t2 = Token { id: 2 };
    let b = Boxed { id: 3 };
    retire_token(t1);
    retire_token(t2);
    plain_only(b);
}
";
        let lin_prog =
            types::check(resolve::resolve(&parse_source(linear_src).unwrap()).unwrap()).unwrap();
        let find_fn = |name: &str| {
            lin_prog
                .functions()
                .iter()
                .filter_map(|f| f.as_ordinary())
                .find(|f| f.name == name)
                .unwrap()
        };
        let holder_fn = find_fn("holder");
        let retire_id = find_fn("retire_token").id;
        let ret_val_id = find_fn("ret_val").id;
        let pair_id = find_fn("pair_tokens").id;
        let plain_id = find_fn("plain_only").id;
        let mk_tok_id = find_fn("mk_token").id;

        let mut c_lin = Checker::new(&lin_prog, holder_fn);
        c_lin
            .statements(&holder_fn.body[..3], holder_fn.id)
            .unwrap();
        let ValueStatement::Let { local: t1_id, .. } = holder_fn.body[0] else {
            panic!("t1");
        };
        let ValueStatement::Let { local: t2_id, .. } = holder_fn.body[1] else {
            panic!("t2");
        };
        let ValueStatement::Let { local: b_id, .. } = holder_fn.body[2] else {
            panic!("b");
        };
        let tok_rec_id = lin_prog
            .records()
            .iter()
            .find(|r| r.name == "Token")
            .unwrap()
            .id;
        let box_rec_id = lin_prog
            .records()
            .iter()
            .find(|r| r.name == "Boxed")
            .unwrap()
            .id;

        let tok_expr_1 = TypedExpr {
            kind: ExprKind::Local(t1_id),
            ty: ExprType::Record(tok_rec_id),
            span,
        };
        let tok_expr_2 = TypedExpr {
            kind: ExprKind::Local(t2_id),
            ty: ExprType::Record(tok_rec_id),
            span,
        };
        let box_expr = TypedExpr {
            kind: ExprKind::Local(b_id),
            ty: ExprType::Record(box_rec_id),
            span,
        };

        // Direct replace_owned on an immutable local hits provenance_error, while
        // replace_owned on a mutable linear local hits linear_overwrite_diagnostic.
        let mut c_immut = c_lin.clone();
        assert!(c_immut.replace_owned(t2_id, &tok_expr_1, span).is_err());
        let mut c_overwrite = c_lin.clone();
        c_overwrite.linear.remove(&Place::Local(t1_id));
        let ov_err = c_overwrite
            .replace_owned(t1_id, &tok_expr_2, span)
            .expect_err("linear replace_owned must fail closed");
        assert!(ov_err.message.contains("cannot overwrite unconsumed"));

        // Unknown FunctionId, value-returning callee, wrong argument count,
        // non-direct linear call argument, zero linear arguments, and two linear
        // arguments all fail closed in arm_on_error.
        for (bad_callee, bad_args, bad_target) in [
            (
                FunctionId(999),
                vec![tok_expr_1.clone()],
                Place::Local(t1_id),
            ),
            (ret_val_id, vec![tok_expr_1.clone()], Place::Local(t1_id)),
            (retire_id, Vec::new(), Place::Local(t1_id)),
            (
                retire_id,
                vec![TypedExpr {
                    kind: ExprKind::Call {
                        function: mk_tok_id,
                        arguments: Vec::new(),
                    },
                    ty: ExprType::Record(tok_rec_id),
                    span,
                }],
                Place::Local(t1_id),
            ),
            (plain_id, vec![box_expr], Place::Local(t1_id)),
            (
                pair_id,
                vec![tok_expr_1.clone(), tok_expr_2],
                Place::Local(t1_id),
            ),
        ] {
            let mut probe = c_lin.clone();
            assert!(probe
                .arm_on_error(bad_target, bad_callee, &bad_args, span)
                .is_err());
        }
    }

    // Focused unit regression for Issues #286 ([F-274-3]) and #287 ([F-274-4]):
    // 1. Unresolved Result outcome diagnostics at structured exits emit accurate
    //    Result introduction and conditional divergence provenance notes with
    //    zero borrow-conflict wording.
    // 2. Branch and short-circuit outcome joins merge Outcome.conditional
    //    commutatively so swapping equivalent if/else, match, or IfValue arms
    //    never drops conditional divergence provenance.
    #[test]
    fn issue_286_287_outcome_exit_provenance_and_commutative_branch_joins() {
        use crate::{compile_source, FrontendError};

        // Issue #286: unconditional unresolved Result outcome with zero borrows.
        let uncond_src = "
type Val = range 0..10;
type ErrCode = range 1..5;
function mk_val(v: Val) -> Val { return v; }
function fallible() -> Result<success: Val, failure: ErrCode> {
    return Ok(mk_val(1));
}
function drop_unresolved() {
    let r = fallible();
}
";
        let uncond_err = compile_source(uncond_src).expect_err("unresolved Result must fail");
        let uncond_text = uncond_err.to_string();
        assert!(!uncond_text.contains('\x60'));
        assert!(
            !uncond_text.contains("conflicting borrow"),
            "false borrow note in: {uncond_text}"
        );
        let FrontendError::Ownership(uncond_diags) = uncond_err else {
            panic!("expected ownership diagnostic, got {uncond_text}");
        };
        assert_eq!(uncond_diags.len(), 1);
        assert_eq!(
            uncond_diags[0].message,
            "unresolved Result outcome r at structured exit"
        );
        assert_eq!(
            uncond_diags[0].known,
            vec!["Result outcome r was introduced at line 9, column 13".to_owned()]
        );

        // Issue #287: swapped arm orderings across if/else, match, and IfValue
        // when one arm conditionally consumes r via short-circuit (f2 && sink(r))
        // and the sibling arm leaves r untouched.
        let common_defs = "
type Val = range 0..10;
type ErrCode = range 1..5;
function mk_val(v: Val) -> Val { return v; }
function fallible() -> Result<success: Val, failure: ErrCode> {
    return Ok(mk_val(1));
}
function sink(res: Result<success: Val, failure: ErrCode>) -> bool {
    match res {
        Ok(_v) => { return true; }
        Error(_e) => { return false; }
    }
}
";
        let symmetric_pairs: &[(&str, &str, &str)] = &[
            (
                "if_else_arm_order",
                "function probe(f1: bool, f2: bool) {
    let r = fallible();
    if f1 {
        let _used = f2 && sink(r);
    } else {
    }
}",
                "function probe(f1: bool, f2: bool) {
    let r = fallible();
    if f1 {
    } else {
        let _used = f2 && sink(r);
    }
}",
            ),
            (
                "match_arm_order",
                "function probe(gate: Result<success: Val, failure: ErrCode>, f2: bool) {
    let r = fallible();
    match gate {
        Ok(_v) => { let _used = f2 && sink(r); }
        Error(_e) => {}
    }
}",
                "function probe(gate: Result<success: Val, failure: ErrCode>, f2: bool) {
    let r = fallible();
    match gate {
        Ok(_v) => {}
        Error(_e) => { let _used = f2 && sink(r); }
    }
}",
            ),
            (
                "if_value_arm_order",
                "function probe(f1: bool, f2: bool) {
    let r = fallible();
    let _picked = if f1 { f2 && sink(r) } else { false };
}",
                "function probe(f1: bool, f2: bool) {
    let r = fallible();
    let _picked = if f1 { false } else { f2 && sink(r) };
}",
            ),
        ];

        for &(label, first_order, swapped_order) in symmetric_pairs {
            for (variant, snippet) in [("then_first", first_order), ("else_first", swapped_order)] {
                let src = format!(
                    "{common_defs}
{snippet}
"
                );
                let err = compile_source(&src).expect_err(label);
                let text = err.to_string();
                assert!(!text.contains('\x60'));
                assert!(
                    !text.contains("conflicting borrow"),
                    "{label}/{variant}: false borrow note in {text}"
                );
                let FrontendError::Ownership(diags) = err else {
                    panic!("{label}/{variant}: expected ownership error, got {text}");
                };
                assert_eq!(diags.len(), 1, "{label}/{variant}");
                assert_eq!(
                    diags[0].message,
                    "conditionally unresolved Result outcome r at structured exit",
                    "{label}/{variant}: arm order changed conditional classification"
                );
                assert_eq!(diags[0].known.len(), 2, "{label}/{variant}");
                assert!(
                    diags[0].known[0].starts_with("Result outcome r was introduced at line "),
                    "{label}/{variant}: {:?}",
                    diags[0].known
                );
                assert!(
                    diags[0].known[1].starts_with("conditional handling diverged at line "),
                    "{label}/{variant}: {:?}",
                    diags[0].known
                );
            }
        }
    }
}
