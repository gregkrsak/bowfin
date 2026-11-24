use super::{
    fixture_view::OrderedCut, lower_accounted_with, request, CandidateFault, STORAGE, WORK,
};
use crate::{
    ast::BinaryOp,
    execution::{
        contract::{self, Contract, Role},
        machine::conformance::{
            n1::{
                ObservedCut, ObservedCutKind, ObservedOperand, ObservedPrimary, ObservedTaskKind,
                ObservedTerminal, SyntheticBoundCapture, SyntheticCaptureGuard,
            },
            ComparisonLimits, Limits, Session,
        },
        native::{
            accounted_machine_callee::{CalleePhase, CalleeValue},
            accounted_machine_next::{NextGate, NextTaskKind},
            accounted_wide_cut_ledger::{CutSite, WideCutLedger},
            admit::{self, AdmittedAttempt},
            carrier::NonceIssuer,
            fixture::Fixture,
            fixture_test::FixtureApproval,
            interpreter_capture_fit, interpreter_ordered_cuts,
        },
        ErrorKind, ExecutionError, ExecutionLimits, RangeValue, RuntimeValue,
    },
    hir::{ExprKind, ExprType, FunctionId, RangeTypeId, TypedExpr, ValueType},
    lexer::Span,
    mir::{BasicBlockId, Origin, OriginKind, Terminator},
};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum WideOutcome {
    Returned {
        ty: RangeTypeId,
        value: i64,
    },
    RangeTrap {
        ty: RangeTypeId,
        min: i64,
        max: i64,
        computed: i128,
    },
}

pub(super) struct WideObservation {
    pub(super) fuel: u64,
    pub(super) storage: usize,
    pub(super) peak_storage: usize,
    pub(super) selected_tasks: usize,
    pub(super) frames: usize,
    pub(super) pending_tasks: usize,
    pub(super) values: usize,
    pub(super) cuts: Vec<OrderedCut>,
    pub(super) outcome: WideOutcome,
}

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 fixture wide ordinary/source disagreement")
}

fn require(condition: bool) -> Result<(), ExecutionError> {
    condition.then_some(()).ok_or_else(mismatch)
}

struct Seed<'a> {
    id: FunctionId,
    entry: BasicBlockId,
    origin: Origin,
    literal: &'a TypedExpr,
    ty: RangeTypeId,
    min: i64,
    max: i64,
}

impl<'a> Seed<'a> {
    fn from_source(contract: &Contract<'a>) -> Result<Self, ExecutionError> {
        let executable = contract.executable;
        let id = executable.entry("wide_seed")?;
        let seed = executable.function(id)?;
        let entry = seed.entry();
        let block = seed.block(entry);
        let Terminator::Return { value: literal } = block.terminator() else {
            return Err(mismatch());
        };
        let ExprType::Range(ty) = literal.ty else {
            return Err(mismatch());
        };
        let definition = executable.program.ranges().get(ty.0).ok_or_else(mismatch)?;
        let declaration = executable
            .program
            .function(id)
            .as_ordinary()
            .ok_or_else(mismatch)?;
        require(
            seed.blocks().len() == 1
                && block.statements().is_empty()
                && declaration.parameters.is_empty()
                && declaration.return_type == Some(ValueType::Range(ty))
                && definition.id == ty
                && definition.min == i64::MIN
                && definition.max == i64::MAX
                && matches!(literal.kind, ExprKind::FormedRangeLiteral(v) if v == definition.min),
        )?;
        let origin = executable.origin(id, entry)?;
        unique_site(contract, id, entry, Role::Terminator, origin.span)?;
        expression_site(contract, id, entry, literal)?;
        Ok(Self {
            id,
            entry,
            origin,
            literal,
            ty,
            min: definition.min,
            max: definition.max,
        })
    }
}

fn unique_site(
    contract: &Contract<'_>,
    function: FunctionId,
    block: BasicBlockId,
    role: Role,
    span: Span,
) -> Result<usize, ExecutionError> {
    let mut matches = contract.sites().iter().filter(|site| {
        (
            site.function,
            site.block,
            site.statement,
            site.role,
            site.origin,
        ) == (function, block, 0, role, span)
    });
    let site = matches.next().ok_or_else(mismatch)?;
    require(matches.next().is_none())?;
    Ok(site.ordinal)
}

fn expression_site(
    contract: &Contract<'_>,
    function: FunctionId,
    block: BasicBlockId,
    expression: &TypedExpr,
) -> Result<usize, ExecutionError> {
    let ordinal = unique_site(contract, function, block, Role::Expression, expression.span)?;
    let mut matches = contract
        .expressions()
        .iter()
        .filter(|(source, _)| std::ptr::eq(*source, expression));
    require(matches.next().is_some_and(|(_, id)| *id == ordinal) && matches.next().is_none())?;
    Ok(ordinal)
}

fn observed_cut(row: &ObservedCut) -> Option<(NextGate, u64, u64)> {
    let (kind, before, increment) = match row.kind {
        ObservedCutKind::Fuel => (NextGate::Fuel, row.fuel_observed, 1),
        ObservedCutKind::Depth => (NextGate::CallDepth, u64::try_from(row.frame_count).ok()?, 1),
        ObservedCutKind::ExpressionDepth(depth) => (
            NextGate::ExpressionDepth,
            u64::try_from(depth.checked_sub(1)?).ok()?,
            1,
        ),
        ObservedCutKind::Storage(bytes) => (
            NextGate::Storage,
            u64::try_from(row.actual_storage).ok()?,
            u64::try_from(bytes).ok()?,
        ),
        _ => return None,
    };
    Some((kind, before, before.checked_add(increment)?))
}

fn compare_cuts(cuts: &[ObservedCut], expected: &[OrderedCut]) -> Result<(), ExecutionError> {
    let observed = cuts.iter().filter_map(observed_cut);
    require(
        observed.eq(expected
            .iter()
            .map(|row| (row.kind, row.before, row.prospective))),
    )
}

fn with_capture<T>(
    contract: &Contract<'_>,
    limits: ExecutionLimits,
    observation: Limits,
    comparison: ComparisonLimits,
    validate: impl FnOnce(&SyntheticBoundCapture<'_, '_, '_>) -> Result<T, ExecutionError>,
) -> Result<T, ExecutionError> {
    let issuer = NonceIssuer::new(1).map_err(|_| mismatch())?;
    let issued = issuer.issue_synthetic().map_err(|_| mismatch())?;
    let nonce = issued.value();
    let guard =
        SyntheticCaptureGuard::arm_synthetic(issued, comparison.work).map_err(|_| mismatch())?;
    let mut session = Session::new(contract, limits, observation)?;
    let _ = session.advance();
    session.completeness().map_err(|_| mismatch())?;
    let bound = guard
        .validate(&session, contract, nonce, comparison)
        .map_err(|_| mismatch())?;
    validate(&bound)
}

fn remaining(
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    allowance: ComparisonLimits,
) -> Result<(usize, usize), ExecutionError> {
    let (work, storage) = bound.resources();
    debit((allowance.work, allowance.storage), (work, storage))
}

fn debit(
    (work, storage): (usize, usize),
    (spent_work, spent_storage): (usize, usize),
) -> Result<(usize, usize), ExecutionError> {
    Ok((
        work.checked_sub(spent_work).ok_or_else(mismatch)?,
        storage.checked_sub(spent_storage).ok_or_else(mismatch)?,
    ))
}

#[derive(Clone, Copy)]
struct SeedLimits {
    fuel: u64,
    storage: usize,
}

fn run_seed(
    fixture: &Fixture,
    limits: SeedLimits,
) -> Result<Option<WideObservation>, ExecutionError> {
    let id = fixture.executable().entry("wide_seed")?;
    // FC6 §2.1 admits wide_seed as a callee only. Use the ordinary
    // Contract extractor, leaving the native admission rejection intact.
    require(admit::admit(fixture, id).is_err())?;
    let contract = Contract::extract(fixture.executable(), id, contract::Limits::default())?;
    let seed = Seed::from_source(&contract)?;
    require(contract.entry() == id && contract.functions() == [id] && contract.sites().len() == 2)?;
    let ret = unique_site(
        &contract,
        id,
        seed.entry,
        Role::Terminator,
        seed.origin.span,
    )?;
    let eval = expression_site(&contract, id, seed.entry, seed.literal)?;
    let ret_op = u32::try_from(ret + 1).map_err(|_| mismatch())?;
    let eval_op = u32::try_from(eval + 1).map_err(|_| mismatch())?;
    let fuel = contract.schema().fuel_unit();
    let [frame, task, value, ..] = contract.schedule().machine;
    let frame = u64::try_from(frame).map_err(|_| mismatch())?;
    let task = u64::try_from(task).map_err(|_| mismatch())?;
    let value = u64::try_from(value).map_err(|_| mismatch())?;
    let started = frame + task;
    let queued = started + task;
    let published = queued + value;
    let expected = [
        (0, 0, NextGate::Fuel, 0, fuel),
        (0, 0, NextGate::CallDepth, 0, 1),
        (0, 0, NextGate::Storage, 0, frame),
        (0, 0, NextGate::Storage, frame, started),
        (ret_op, 1, NextGate::Fuel, fuel, fuel * 2),
        (ret_op, 1, NextGate::Storage, started, queued),
        (eval_op, 2, NextGate::Fuel, fuel * 2, fuel * 3),
        (eval_op, 2, NextGate::ExpressionDepth, 0, 1),
        (eval_op, 2, NextGate::Storage, queued, published),
        (ret_op, 1, NextGate::Storage, published, published),
    ]
    .map(
        |(operation, ordinal, kind, before, prospective)| OrderedCut {
            operation,
            ordinal,
            kind,
            before,
            prospective,
        },
    );
    let comparison = ComparisonLimits::default();
    with_capture(
        &contract,
        ExecutionLimits {
            steps: limits.fuel,
            working_storage: limits.storage,
            call_depth: 1,
            expression_depth: 1,
            ..ExecutionLimits::default()
        },
        Limits::default(),
        comparison,
        |bound| {
            let (work, storage) = remaining(bound, comparison)?;
            let cuts = bound
                .project_cuts(32, work, storage)
                .map_err(|_| mismatch())?;
            let (work, storage) = debit((work, storage), cuts.resources())?;
            let tasks = bound
                .project_tasks(4, work, storage)
                .map_err(|_| mismatch())?;
            let (work, storage) = debit((work, storage), tasks.resources())?;
            let enqueues = bound
                .project_enqueues(4, work, storage)
                .map_err(|_| mismatch())?;
            let (work, storage) = debit((work, storage), enqueues.resources())?;
            let terminal = bound
                .project_terminal(32, work, storage)
                .map_err(|_| mismatch())?;
            let (work, storage) = debit((work, storage), (terminal.work, terminal.storage))?;
            let publications = bound
                .project_publications(4, work, storage)
                .map_err(|_| mismatch())?;

            let expected_tasks = [
                ObservedTaskKind::Drive,
                ObservedTaskKind::Eval {
                    expression: eval,
                    depth: 1,
                },
                ObservedTaskKind::Return,
            ];
            let denied_storage = limits.storage < published as usize;
            let denied_fuel = limits.fuel < fuel * 3;
            let amount = if denied_fuel || denied_storage { 2 } else { 3 };
            require(
                tasks
                    .rows()
                    .iter()
                    .map(|row| row.kind)
                    .eq(expected_tasks[..amount].iter().copied()),
            )?;
            require(tasks.rows().iter().all(|row| {
                (
                    row.frame,
                    row.function,
                    row.block,
                    row.statement,
                    row.parent_frame,
                ) == (0, id, seed.entry, 0, None)
            }))?;
            let entry_origin = contract.executable.program.function(id).span();
            require(
                tasks.rows()[0].origin_kind == OriginKind::FunctionBoundary
                    && tasks.rows()[0].origin_span == entry_origin
                    && tasks.rows()[0].expression_span.is_none()
                    && tasks.rows()[0].enqueued_by_task_record.is_none(),
            )?;
            let enqueue_origin = tasks.rows()[0].record_index;
            require(
                enqueues.rows().len() == 3
                    && enqueues.rows().iter().map(|row| row.kind).eq([
                        expected_tasks[0],
                        expected_tasks[2],
                        expected_tasks[1],
                    ])
                    && enqueues.rows()[1..].iter().all(|row| {
                        row.frame == 0 && row.enqueued_by_task_record == Some(enqueue_origin)
                    }),
            )?;
            require(tasks.rows()[1..].iter().all(|row| {
                row.origin_kind == seed.origin.kind
                    && row.origin_span == seed.origin.span
                    && row.enqueued_by_task_record == Some(enqueue_origin)
            }))?;
            require(
                tasks.rows()[1].expression_span == Some(seed.literal.span)
                    && tasks.rows()[1].top_operands == [None, None],
            )?;

            let end = terminal.final_cut;
            let expected_cuts = if denied_fuel {
                &expected[..7]
            } else if denied_storage {
                &expected[..9]
            } else {
                &expected[..]
            };
            compare_cuts(cuts.rows(), expected_cuts)?;
            for (observed, expected) in cuts
                .rows()
                .iter()
                .filter(|row| observed_cut(row).is_some())
                .zip(expected_cuts)
            {
                let identity = if expected.operation == 0 {
                    (entry_origin, None)
                } else if expected.operation == eval_op {
                    (seed.origin.span, Some(seed.literal.span))
                } else {
                    (seed.origin.span, None)
                };
                require((observed.origin, observed.expression) == identity)?;
            }
            if denied_fuel || denied_storage {
                let failed = terminal.failed_cut.ok_or_else(mismatch)?;
                require(
                    end.terminal
                        && end.frame_count == 1
                        && end.task_count == 1
                        && end.value_count == 0
                        && end.actual_storage == queued as usize
                        && end.expression == Some(seed.literal.span),
                )?;
                if denied_fuel {
                    require(
                        failed.kind == ObservedCutKind::Fuel
                            && terminal.primary_tag == 4
                            && end.fuel_observed == fuel * 2
                            && publications.rows().is_empty(),
                    )?;
                } else {
                    require(
                        failed.kind == ObservedCutKind::Storage(value as usize)
                            && terminal.primary_tag == 7
                            && end.fuel_observed == fuel * 3
                            && publications.rows().len() == 1
                            && !publications.rows()[0].succeeded,
                    )?;
                }
                return Ok(None);
            }

            require(
                tasks.rows()[2].expression_span.is_none()
                    && tasks.rows()[2].top_operands
                        == [None, Some(ObservedOperand::Range(seed.ty, seed.min))]
                    && publications.rows().len() == 2
                    && publications
                        .rows()
                        .iter()
                        .all(|row| row.succeeded && row.frame == 0),
            )?;
            let ObservedPrimary::Returned(RuntimeValue::Range(RangeValue { ty, value })) =
                bound.observed_primary().map_err(|_| mismatch())?
            else {
                return Err(mismatch());
            };
            require(
                *ty == seed.ty
                    && *value == seed.min
                    && terminal.failed_cut.is_none()
                    && terminal.primary_tag == 2
                    && terminal.final_frame.is_none()
                    && !end.terminal
                    && (end.frame_count, end.task_count, end.value_count) == (0, 0, 0)
                    && end.fuel_observed == fuel * 3
                    && end.actual_storage == published as usize
                    && terminal.attempted_storage_high == published as usize,
            )?;
            Ok(Some(WideObservation {
                fuel: end.fuel_observed,
                storage: end.actual_storage,
                peak_storage: terminal.attempted_storage_high,
                selected_tasks: tasks.rows().len(),
                frames: end.frame_count,
                pending_tasks: end.task_count,
                values: end.value_count,
                cuts: expected.to_vec(),
                outcome: WideOutcome::Returned {
                    ty: *ty,
                    value: *value,
                },
            }))
        },
    )
}

pub(super) fn check_wide_seed(fixture: &Fixture) -> Result<WideObservation, ExecutionError> {
    run_seed(
        fixture,
        SeedLimits {
            fuel: 3,
            storage: 408,
        },
    )?
    .ok_or_else(mismatch)
}

struct WideSource<'a> {
    seed: Seed<'a>,
    root: FunctionId,
    entry: BasicBlockId,
    origin: Origin,
    binary: &'a TypedExpr,
    left: &'a TypedExpr,
    right: &'a TypedExpr,
    raw: i64,
}

impl<'a> WideSource<'a> {
    fn from_source(contract: &Contract<'a>) -> Result<Self, ExecutionError> {
        let seed = Seed::from_source(contract)?;
        let executable = contract.executable;
        let root = executable.entry("wide_trap")?;
        let body = executable.function(root)?;
        let entry = body.entry();
        let block = body.block(entry);
        let Terminator::Return { value: binary } = block.terminator() else {
            return Err(mismatch());
        };
        let ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        } = &binary.kind
        else {
            return Err(mismatch());
        };
        let ExprKind::IntegerLiteral(raw) = right.kind else {
            return Err(mismatch());
        };
        let origin = executable.origin(root, entry)?;
        require(
            contract.entry() == root
                && contract.functions() == [root, seed.id]
                && body.blocks().len() == 1
                && block.statements().is_empty()
                && binary.ty == ExprType::Range(seed.ty)
                && left.ty == binary.ty
                && right.ty == ExprType::IntegerLiteral
                && raw == 1
                && matches!(&left.kind, ExprKind::Call { function, arguments }
                    if *function == seed.id && arguments.is_empty()),
        )?;
        unique_site(contract, root, entry, Role::Terminator, origin.span)?;
        for expression in [binary, left, right] {
            expression_site(contract, root, entry, expression)?;
        }
        Ok(Self {
            seed,
            root,
            entry,
            origin,
            binary,
            left,
            right,
            raw,
        })
    }
}

fn check_trap_terminal(
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    source: &WideSource<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    max_work: usize,
) -> Result<WideOutcome, ExecutionError> {
    let ObservedPrimary::RangeTrap(error) = bound.observed_primary().map_err(|_| mismatch())?
    else {
        return Err(mismatch());
    };
    let observed = bound.observed_trap(max_work).map_err(|_| mismatch())?;
    let computed = i128::from(source.seed.min) - i128::from(source.raw);
    let (ty, min, max) = (source.seed.ty, source.seed.min, source.seed.max);
    let final_frame = terminal.final_frame.ok_or_else(mismatch)?;
    require(
        error.kind
            == ErrorKind::RangeTrap {
                ty,
                min,
                max,
                computed,
            }
            && error.origin == source.origin.span
            && error.expression == Some(source.binary.span)
            && observed.actual() == Some((ty, min, max, computed))
            && terminal.primary_tag == 3
            && terminal.failed_cut.is_none()
            && terminal.final_cut.terminal
            && terminal.final_cut.origin == source.origin.span
            && terminal.final_cut.expression == Some(source.binary.span)
            && (
                final_frame.raw_frame,
                final_frame.function,
                final_frame.block,
                final_frame.statement,
                final_frame.parent_frame,
            ) == (0, source.root, source.entry, 0, None)
            && !error.trace_truncated
            && error.trace.len() == 1
            && error.trace[0].function == source.root,
    )?;
    Ok(WideOutcome::RangeTrap {
        ty,
        min,
        max,
        computed,
    })
}

fn run_wide_trap(
    admitted: &AdmittedAttempt<'_, '_>,
    ledger: &WideCutLedger,
    storage_neighbor: Option<usize>,
) -> Result<Option<WideObservation>, ExecutionError> {
    let contract = admitted.contract();
    let source = WideSource::from_source(contract)?;
    let cases = FixtureApproval::case_rows("wide_trap").ok_or_else(mismatch)?;
    let case = match storage_neighbor {
        None => cases
            .into_iter()
            .find(|case| case.dimension == "fuel" && case.controls.fuel == 8),
        Some(n) => cases
            .into_iter()
            .find(|case| case.dimension == "storage" && case.controls.logical_storage == n as u64),
    }
    .ok_or_else(mismatch)?;
    let fit = interpreter_capture_fit::advice(admitted, case)?;
    let comparison = fit.comparison();
    let execution = ExecutionLimits {
        steps: case.controls.fuel,
        call_depth: usize::try_from(case.controls.call_depth).map_err(|_| mismatch())?,
        expression_depth: usize::try_from(case.controls.expression_depth)
            .map_err(|_| mismatch())?,
        working_storage: usize::try_from(case.controls.logical_storage).map_err(|_| mismatch())?,
        ..ExecutionLimits::default()
    };
    let expected: Vec<_> = ledger
        .rows
        .iter()
        .map(|row| OrderedCut {
            operation: row.operation,
            ordinal: row.ordinal,
            kind: row.kind,
            before: row.before,
            prospective: row.prospective,
        })
        .collect();
    let right_eval = expression_site(contract, source.root, source.entry, source.right)?;
    let last = ledger.rows.last().ok_or_else(mismatch)?;
    require(
        ledger.rows.len() == 24
            && last.ordinal == 7
            && last.site == CutSite::ValuePublication
            && last.operation as usize == right_eval + 1
            && (last.before, last.prospective) == (904, 952),
    )?;
    with_capture(
        contract,
        execution,
        fit.observation(),
        comparison,
        |bound| {
            let (work, storage) = remaining(bound, comparison)?;
            let terminal = bound
                .project_terminal(fit.maximum_cuts(), work, storage)
                .map_err(|_| mismatch())?;
            let resources = debit((work, storage), (terminal.work, terminal.storage))?;
            // Check the original source's complete queue, observed operand custody,
            // and value publication relationships before selecting the reported slice.
            interpreter_ordered_cuts::check_short_wide_capture(
                admitted, bound, fit, &terminal, resources, false,
            )?;
            let cuts = bound
                .project_cuts(fit.maximum_cuts(), resources.0, resources.1)
                .map_err(|_| mismatch())?;
            let (work, storage) = debit(resources, cuts.resources())?;
            let tasks = bound
                .project_tasks(fit.maximum_tasks(), work, storage)
                .map_err(|_| mismatch())?;
            let (work, _) = debit((work, storage), tasks.resources())?;
            compare_cuts(cuts.rows(), &expected)?;
            let left_eval = expression_site(contract, source.root, source.entry, source.left)?;
            let whole = expression_site(contract, source.root, source.entry, source.binary)?;
            let minimum = expression_site(
                contract,
                source.seed.id,
                source.seed.entry,
                source.seed.literal,
            )?;
            let expected_tasks = [
                ObservedTaskKind::Drive,
                ObservedTaskKind::Eval {
                    expression: whole,
                    depth: 1,
                },
                ObservedTaskKind::Eval {
                    expression: left_eval,
                    depth: 2,
                },
                ObservedTaskKind::Invoke {
                    function: source.seed.id,
                    arguments: 0,
                    callsite: source.left.span,
                },
                ObservedTaskKind::Drive,
                ObservedTaskKind::Eval {
                    expression: minimum,
                    depth: 1,
                },
                ObservedTaskKind::Return,
                ObservedTaskKind::Eval {
                    expression: right_eval,
                    depth: 2,
                },
                ObservedTaskKind::Binary {
                    operation: BinaryOp::Subtract,
                    ty: ExprType::Range(source.seed.ty),
                },
            ];
            let denied = execution.working_storage < last.prospective as usize;
            let count = if denied { 8 } else { 9 };
            require(
                tasks
                    .rows()
                    .iter()
                    .map(|row| row.kind)
                    .eq(expected_tasks[..count].iter().copied()),
            )?;
            for (index, task) in tasks.rows().iter().enumerate() {
                let child = (4..=6).contains(&index);
                let (frame, function, block, parent) = if child {
                    (1, source.seed.id, source.seed.entry, Some(0))
                } else {
                    (0, source.root, source.entry, None)
                };
                require(
                    (
                        task.frame,
                        task.function,
                        task.block,
                        task.statement,
                        task.parent_frame,
                    ) == (frame, function, block, 0, parent),
                )?;
            }
            let left = Some(ObservedOperand::Range(source.seed.ty, source.seed.min));
            let right = Some(ObservedOperand::Raw(source.raw));
            require(
                tasks.rows()[6].top_operands == [None, left]
                    && tasks.rows()[7].top_operands == [None, left]
                    && tasks.rows()[7].expression_span == Some(source.right.span)
                    && terminal.final_cut.fuel_observed == 8
                    && terminal.attempted_storage_high == 952,
            )?;
            let end = terminal.final_cut;
            if denied {
                let failure = terminal.failed_cut.ok_or_else(mismatch)?;
                require(
                    terminal.primary_tag == 7
                        && failure.kind == ObservedCutKind::Storage(48)
                        && failure.expression == Some(source.right.span)
                        && failure.actual_storage == 904
                        && (
                            end.frame_count,
                            end.task_count,
                            end.value_count,
                            end.actual_storage,
                        ) == (1, 2, 1, 904),
                )?;
                return Ok(None);
            }
            require(
                tasks.rows()[8].top_operands == [left, right]
                    && tasks.rows()[8].expression_span == Some(source.binary.span)
                    && (
                        end.frame_count,
                        end.task_count,
                        end.value_count,
                        end.actual_storage,
                    ) == (1, 1, 0, 952),
            )?;
            let outcome = check_trap_terminal(bound, &source, &terminal, work)?;
            Ok(Some(WideObservation {
                fuel: end.fuel_observed,
                storage: end.actual_storage,
                peak_storage: terminal.attempted_storage_high,
                selected_tasks: tasks.rows().len(),
                frames: end.frame_count,
                pending_tasks: end.task_count,
                values: end.value_count,
                cuts: expected,
                outcome,
            }))
        },
    )
}

pub(super) fn check_nominal_wide_trap(
    admitted: &AdmittedAttempt<'_, '_>,
    ledger: &WideCutLedger,
) -> Result<WideObservation, ExecutionError> {
    run_wide_trap(admitted, ledger, None)?.ok_or_else(mismatch)
}

#[test]
fn fixture_roots_wide_seed_exact_ordinary_delivery_and_denied_publication() {
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let nominal = check_wide_seed(&fixture).unwrap();
    assert_eq!(
        (
            nominal.fuel,
            nominal.selected_tasks,
            nominal.cuts.len(),
            nominal.storage
        ),
        (3, 3, 10, 408)
    );
    assert_eq!(
        nominal.outcome,
        WideOutcome::Returned {
            ty: RangeTypeId(2),
            value: i64::MIN
        }
    );
    assert!(run_seed(
        &fixture,
        SeedLimits {
            fuel: 2,
            storage: 408
        }
    )
    .unwrap()
    .is_none());
    assert!(run_seed(
        &fixture,
        SeedLimits {
            fuel: 3,
            storage: 407
        }
    )
    .unwrap()
    .is_none());
    eprintln!("wide_seed ordinary-only: fuel 2 denies Eval, storage 407 denies publication, fuel 3/storage 408 delivers nominal Wide(i64::MIN)");
}

#[test]
fn fixture_roots_wide_trap_exact_publication_neighbors() {
    let retained = request(FunctionId(6));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit::admit_accounted(&attempt).unwrap();
    let mut checked = false;
    lower_accounted_with(&admitted, |fault| {
        if let CandidateFault::CheckedWideCuts(ledger) = fault {
            assert!(!checked);
            assert!(run_wide_trap(&admitted, ledger, Some(951))
                .unwrap()
                .is_none());
            let trapped = run_wide_trap(&admitted, ledger, Some(952))
                .unwrap()
                .unwrap();
            assert_eq!(
                (
                    trapped.fuel,
                    trapped.selected_tasks,
                    trapped.cuts.len(),
                    trapped.storage
                ),
                (8, 9, 24, 952)
            );
            assert_eq!(
                trapped.outcome,
                WideOutcome::RangeTrap {
                    ty: RangeTypeId(2),
                    min: i64::MIN,
                    max: i64::MAX,
                    computed: i128::from(i64::MIN) - 1,
                }
            );
            checked = true;
        }
    })
    .unwrap();
    assert!(checked);
    drop(admitted);
    attempt.finish_closed().unwrap();
    eprintln!("wide_trap ordinary: 951 denies the raw right publication after MIN returns at 904, 952 reaches subtraction with Wide(MIN) and Raw(1), then traps -9223372036854775809");
}

#[test]
fn fixture_roots_wide_trap_rejects_retyped_raw_operand_and_clipped_trap() {
    for retype in [true, false] {
        let retained = request(FunctionId(6));
        let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = admit::admit_accounted(&attempt).unwrap();
        let mut changed = false;
        let failure = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::Callee(mut rows) if retype => {
                let row = rows
                    .iter_mut()
                    .find(|row| row.phase == CalleePhase::TakeBinaryRight)
                    .unwrap();
                assert_eq!(row.task.kind, NextTaskKind::Binary);
                assert_eq!(row.after.held, Some(CalleeValue::Raw(1)));
                row.after.held = Some(CalleeValue::Range(RangeTypeId(2), 1));
                changed = true;
            }
            CandidateFault::Callee(mut rows) => {
                let row = rows.last_mut().unwrap();
                let CalleePhase::WideTrap {
                    ty,
                    min,
                    max,
                    computed,
                } = row.phase
                else {
                    unreachable!()
                };
                assert_eq!(computed, i128::from(min) - 1);
                row.phase = CalleePhase::WideTrap {
                    ty,
                    min,
                    max,
                    computed: i128::from(min),
                };
                changed = true;
            }
            CandidateFault::CheckedWideCuts(_) => {
                panic!("forged wide trap survived diagnostic checking")
            }
            _ => {}
        })
        .unwrap_err();
        assert!(changed);
        let remaining = attempt.remaining();
        assert_eq!(
            lower_accounted_with(&admitted, |_| panic!("reopened after bad wide trap"))
                .unwrap_err(),
            failure
        );
        assert_eq!(attempt.remaining(), remaining);
        drop(admitted);
        assert_eq!(attempt.finish_closed().unwrap_err(), failure);
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }
}
