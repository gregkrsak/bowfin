//! Compute `step` body through ordinary Return and callee retirement.
//!
//! The producer interprets the checked cloned core under the existing attempt.
//! The two pending caller tasks stay queued throughout this segment.

use std::cell::Cell;

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{CalleeGate, CalleeValue};
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::accounted_machine_step_body_check::{reused_guard, ReusedReturnGuard};
use super::accounted_machine_step_entry::{StepEntry, StepEntryPhase, StepEntryState};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanFunction, PlanOperation, PlanRole};
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FunctionId, TypedExpr, ValueType};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Origin, Terminator};

const ROWS: usize = 28;

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 first compute step body")
}

fn check(attempt: &Attempt<'_>, predicate: impl FnOnce() -> bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if predicate() {
        Ok(())
    } else {
        Err(mismatch())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepBodyPhase {
    PopTask,
    Fuel,
    ExpressionDepth,
    QueueTask,
    ReadParameter,
    PublishValue,
    TakeRight,
    TakeLeft,
    Calculate,
    TakeReturn,
    RetireFrame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StepBodyRow {
    pub(super) phase: StepBodyPhase,
    pub(super) task: NextTask,
    pub(super) origin: Origin,
    pub(super) before: StepEntryState,
    pub(super) after: StepEntryState,
    pub(super) gate: Option<CalleeGate>,
}

pub(super) struct StepBody {
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    executable: *const CheckedExecutable,
    occurrence: u8,
    scalar_consumed: Cell<bool>,
    pub(super) rows: Vec<StepBodyRow>,
}

impl StepBody {
    pub(super) fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        if self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || !std::ptr::eq(self.executable, admitted.contract().executable)
        {
            return Err(ExecutionError::integrity("N1 foreign compute step body"));
        }
        attempt.require_executable(admitted.contract().executable)
    }

    pub(super) fn occurrence(&self) -> u8 {
        self.occurrence
    }

    pub(super) fn claim_scalar(
        &self,
        admitted: &AdmittedAttempt<'_, '_>,
    ) -> Result<(), ExecutionError> {
        self.require(admitted)?;
        let attempt = admitted.attempt();
        attempt.work(1)?;
        if self.scalar_consumed.replace(true) {
            return Err(attempt.fail(ExecutionError::integrity(
                "N1 duplicate compute scalar Commit consumption",
            )));
        }
        Ok(())
    }
}

struct BodySite {
    function: FunctionId,
    block: BasicBlockId,
    origin: Origin,
}

impl BodySite {
    fn operation(
        &self,
        attempt: &Attempt<'_>,
        operations: &[PlanOperation],
        role: PlanRole,
        statement: usize,
        span: Span,
    ) -> Result<u32, ExecutionError> {
        let mut found = None;
        for (index, operation) in operations.iter().enumerate() {
            attempt.work(1)?;
            if operation.function != self.function {
                continue;
            }
            attempt.work(1)?;
            if operation.block != self.block {
                continue;
            }
            attempt.work(1)?;
            if operation.statement != statement {
                continue;
            }
            attempt.work(1)?;
            if operation.role != role {
                continue;
            }
            attempt.work(1)?;
            if operation.origin != span {
                continue;
            }
            check(attempt, || found.replace(index).is_none())?;
        }
        u32::try_from(found.ok_or_else(mismatch)?).map_err(|_| mismatch())
    }

    fn eval_task(
        &self,
        attempt: &Attempt<'_>,
        operations: &[PlanOperation],
        ret: NextTask,
        expression: &TypedExpr,
        depth: u8,
    ) -> Result<NextTask, ExecutionError> {
        Ok(NextTask {
            kind: NextTaskKind::Eval,
            operation: self.operation(
                attempt,
                operations,
                PlanRole::Expression,
                0,
                expression.span,
            )?,
            expression: Some(expression.span),
            depth,
            ..ret
        })
    }
}

struct Producer<'a, 'r> {
    attempt: &'a Attempt<'r>,
    origin: Origin,
    state: StepEntryState,
    rows: Vec<StepBodyRow>,
    fuel: u64,
    reused_guard: Option<ReusedReturnGuard>,
    checked_pops: usize,
}

impl Producer<'_, '_> {
    fn emit(
        &mut self,
        phase: StepBodyPhase,
        task: NextTask,
        after: StepEntryState,
        gate: Option<CalleeGate>,
    ) -> Result<(), ExecutionError> {
        check(self.attempt, || self.rows.len() < self.rows.capacity())?;
        self.rows.push(StepBodyRow {
            phase,
            task,
            origin: self.origin,
            before: self.state,
            after,
            gate,
        });
        self.state = after;
        Ok(())
    }

    fn pop(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        if let Some(guard) = &self.reused_guard {
            guard.check_pop(
                self.attempt,
                self.checked_pops,
                task,
                self.origin,
                &self.state,
            )?;
            self.checked_pops = self.checked_pops.checked_add(1).ok_or_else(mismatch)?;
        }
        let mut after = self.state;
        let machine = &mut after.next.machine.machine;
        machine.queue_len = machine.queue_len.checked_sub(1).ok_or_else(mismatch)?;
        let slot = machine
            .queue
            .get_mut(usize::from(machine.queue_len))
            .ok_or_else(mismatch)?;
        check(self.attempt, || *slot == Some(task))?;
        *slot = None;
        self.emit(StepBodyPhase::PopTask, task, after, None)
    }

    fn push(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.next.machine.machine;
        check(self.attempt, || machine.queue_len < machine.queue_capacity)?;
        let slot = machine
            .queue
            .get_mut(usize::from(machine.queue_len))
            .ok_or_else(mismatch)?;
        check(self.attempt, || slot.is_none())?;
        *slot = Some(task);
        machine.queue_len = machine.queue_len.checked_add(1).ok_or_else(mismatch)?;
        self.emit(StepBodyPhase::QueueTask, task, after, None)
    }

    fn charge(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let steps = after
            .next
            .machine
            .machine
            .steps
            .checked_add(self.fuel)
            .ok_or_else(mismatch)?;
        after.next.machine.machine.steps = steps;
        self.emit(
            StepBodyPhase::Fuel,
            task,
            after,
            Some(CalleeGate {
                kind: NextGate::Fuel,
                prospective: steps,
            }),
        )
    }

    fn eval(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        self.pop(task)?;
        self.charge(task)?;
        self.emit(
            StepBodyPhase::ExpressionDepth,
            task,
            self.state,
            Some(CalleeGate {
                kind: NextGate::ExpressionDepth,
                prospective: u64::from(task.depth),
            }),
        )
    }

    fn read_parameter(&mut self, task: NextTask, value: CalleeValue) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.next.machine.machine;
        check(self.attempt, || machine.held.is_none())?;
        machine.held = Some(value);
        self.emit(StepBodyPhase::ReadParameter, task, after, None)
    }

    fn publish(&mut self, task: NextTask, value: CalleeValue) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.next.machine.machine;
        // Both variants used here have zero extra payload bytes. The two
        // inherited stack entries already cover the eager operand peak.
        check(self.attempt, || {
            machine.values_len < machine.values_capacity
                && machine.held.map_or(true, |held| held == value)
        })?;
        let slot = machine
            .values
            .get_mut(usize::from(machine.values_len))
            .ok_or_else(mismatch)?;
        check(self.attempt, || slot.is_none())?;
        *slot = Some(value);
        machine.values_len = machine.values_len.checked_add(1).ok_or_else(mismatch)?;
        machine.held = None;
        let prospective = machine.storage;
        self.emit(
            StepBodyPhase::PublishValue,
            task,
            after,
            Some(CalleeGate {
                kind: NextGate::Storage,
                prospective,
            }),
        )
    }

    fn take(
        &mut self,
        task: NextTask,
        phase: StepBodyPhase,
        expected: CalleeValue,
    ) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.next.machine.machine;
        machine.values_len = machine.values_len.checked_sub(1).ok_or_else(mismatch)?;
        let slot = machine
            .values
            .get_mut(usize::from(machine.values_len))
            .ok_or_else(mismatch)?;
        let destination = if phase == StepBodyPhase::TakeLeft {
            &mut machine.left_operand
        } else {
            &mut machine.held
        };
        check(self.attempt, || *slot == Some(expected))?;
        check(self.attempt, || destination.is_none())?;
        *destination = slot.take();
        self.emit(phase, task, after, None)
    }
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    entry: &StepEntry,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<StepBody, ExecutionError> {
    build_for(admitted, entry, functions, operations, cleanup, false)
}

pub(super) fn build_reused(
    admitted: &AdmittedAttempt<'_, '_>,
    entry: &StepEntry,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<StepBody, ExecutionError> {
    build_for(admitted, entry, functions, operations, cleanup, true)
}

fn build_for(
    admitted: &AdmittedAttempt<'_, '_>,
    entry: &StepEntry,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
    reused: bool,
) -> Result<StepBody, ExecutionError> {
    let attempt = admitted.attempt();
    entry.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    let occurrence = entry.occurrence();
    check(attempt, || occurrence != 0 && (occurrence > 1) == reused)
        .map_err(|error| attempt.fail(error))?;
    attempt.start_compute_step_body(occurrence)?;
    build_inner(admitted, entry, functions, operations, cleanup)
        .map_err(|error| attempt.fail(error))
}

fn build_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    entry: &StepEntry,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<StepBody, ExecutionError> {
    let attempt = admitted.attempt();
    let root = attempt.root();
    check(attempt, || root == FunctionId(2))?;
    attempt.work(1)?;
    let endpoint = entry.rows.last().ok_or_else(mismatch)?;
    check(attempt, || endpoint.phase == StepEntryPhase::QueueDrive)?;
    let state = endpoint.after;
    let frame = state.frame.ok_or_else(mismatch)?;
    let machine = &state.next.machine.machine;
    check(attempt, || {
        !state.argument_completion
            && machine.frame_count == 2
            && machine.queue_len == 3
            && machine.values_len == 0
            && machine.values == [None; 2]
            && machine.left_operand.is_none()
            && machine.held.is_none()
    })?;
    let continuing = machine.queue[0].ok_or_else(mismatch)?;
    let commit = machine.queue[1].ok_or_else(mismatch)?;
    let drive = machine.queue[2].ok_or_else(mismatch)?;
    check(attempt, || {
        continuing.kind == NextTaskKind::Drive
            && commit.kind == NextTaskKind::Commit
            && continuing.frame == 0
            && commit.frame == 0
            && drive.kind == NextTaskKind::Drive
            && drive.frame == frame.frame
            && drive.origin == endpoint.origin.span
            && drive.expression.is_none()
            && drive.payload == NextPayload::None
    })?;
    for task in [continuing, commit, drive] {
        check(attempt, || {
            task.request_id == attempt.request_identity()
                && task.attempt_id == attempt.identity()
                && task.root == root
        })?;
    }

    let mut callee = None;
    for function in functions {
        attempt.work(1)?;
        if function.id == frame.function {
            check(attempt, || callee.replace(function).is_none())?;
        }
    }
    let callee = callee.ok_or_else(mismatch)?;
    attempt.work(1)?;
    let [block] = callee.blocks.as_slice() else {
        return Err(mismatch());
    };
    check(attempt, || {
        frame.block == block.id && block.id == callee.entry && block.statements.is_empty()
    })?;
    let site = BodySite {
        function: frame.function,
        block: frame.block,
        origin: block.origin,
    };
    attempt.work(1)?;
    let Terminator::Return { value } = &block.terminator else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let (
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        },
        ExprType::Range(ty),
    ) = (&value.kind, value.ty)
    else {
        return Err(mismatch());
    };
    check(attempt, || {
        matches!(&left.kind, ExprKind::Parameter(parameter) if *parameter == frame.parameter)
            && left.ty == value.ty
    })?;
    attempt.work(1)?;
    let (ExprKind::IntegerLiteral(literal), ExprType::IntegerLiteral) = (&right.kind, right.ty)
    else {
        return Err(mismatch());
    };
    let operand = frame.parameter_value.ok_or_else(mismatch)?;
    let CalleeValue::Range(parameter_ty, parameter_value) = operand else {
        return Err(mismatch());
    };
    check(attempt, || parameter_ty == ty)?;
    let executable = admitted.contract().executable;
    attempt.work(1)?;
    let definition = executable
        .program
        .functions()
        .get(frame.function.0)
        .and_then(crate::hir::Function::as_ordinary)
        .ok_or_else(mismatch)?;
    check(attempt, || {
        definition.id == frame.function
            && definition.return_type == Some(ValueType::Range(ty))
            && definition.parameters.as_slice() == [frame.parameter]
    })?;
    attempt.work(1)?;
    let range = executable.program.ranges().get(ty.0).ok_or_else(mismatch)?;
    check(attempt, || {
        range.id == ty && (range.min..=range.max).contains(&parameter_value)
    })?;

    let ret = NextTask {
        kind: NextTaskKind::Return,
        operation: site.operation(
            attempt,
            operations,
            PlanRole::Terminator,
            0,
            site.origin.span,
        )?,
        origin: site.origin.span,
        ..drive
    };
    let eval = site.eval_task(attempt, operations, ret, value, 1)?;
    let binary = NextTask {
        kind: NextTaskKind::Binary,
        depth: 0,
        payload: NextPayload::Binary {
            op: BinaryOp::Subtract,
            ty: value.ty,
        },
        ..eval
    };
    let left = site.eval_task(attempt, operations, ret, left, 2)?;
    let right = site.eval_task(attempt, operations, ret, right, 2)?;
    let raw = CalleeValue::Raw(*literal);
    let slot_bytes =
        u64::try_from(admitted.contract().schedule().machine[3]).map_err(|_| mismatch())?;
    let reused_guard = if entry.occurrence() > 1 {
        Some(reused_guard(admitted, state)?)
    } else {
        None
    };
    let mut producer = Producer {
        attempt,
        origin: endpoint.origin,
        state,
        rows: Vec::new(),
        fuel: admitted.contract().schema().fuel_unit(),
        reused_guard,
        checked_pops: 0,
    };
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut producer.rows, ROWS, cleanup)?;
    producer.pop(drive)?;
    producer.origin = site.origin;
    // Drive selects the Return site for fuel before either child is queued.
    producer.charge(ret)?;
    producer.push(ret)?;
    producer.push(eval)?;
    producer.eval(eval)?;
    producer.push(binary)?;
    producer.push(right)?;
    producer.push(left)?;
    producer.eval(left)?;
    producer.read_parameter(left, operand)?;
    producer.publish(left, operand)?;
    producer.eval(right)?;
    producer.publish(right, raw)?;

    producer.pop(binary)?;
    producer.take(binary, StepBodyPhase::TakeRight, raw)?;
    producer.take(binary, StepBodyPhase::TakeLeft, operand)?;
    let mut after = producer.state;
    let machine = &mut after.next.machine.machine;
    attempt.work(1)?;
    let (Some(CalleeValue::Range(left_ty, left_value)), Some(CalleeValue::Raw(right_value))) =
        (machine.left_operand, machine.held)
    else {
        return Err(mismatch());
    };
    check(attempt, || left_ty == ty)?;
    attempt.work(1)?;
    let widened = i128::from(left_value)
        .checked_sub(i128::from(right_value))
        .ok_or_else(mismatch)?;
    check(attempt, || {
        (i128::from(range.min)..=i128::from(range.max)).contains(&widened)
    })?;
    let result = CalleeValue::Range(ty, i64::try_from(widened).map_err(|_| mismatch())?);
    machine.left_operand = None;
    machine.held = Some(result);
    producer.emit(StepBodyPhase::Calculate, binary, after, None)?;
    producer.publish(binary, result)?;

    producer.pop(ret)?;
    producer.take(ret, StepBodyPhase::TakeReturn, result)?;
    producer.publish(ret, result)?;
    let mut after = producer.state;
    let machine = &mut after.next.machine.machine;
    check(attempt, || {
        after.frame == Some(frame)
            && machine.queue_len == 2
            && machine.queue == [Some(continuing), Some(commit), None, None, None, None]
            && machine.values_len == 1
            && machine.values == [Some(result), None]
    })?;
    // The frame Vec retains capacity. Only the callee-owned parameter slot
    // buffer is destroyed by ordinary Return.
    after.frame = None;
    machine.frame_count = machine.frame_count.checked_sub(1).ok_or_else(mismatch)?;
    machine.storage = machine
        .storage
        .checked_sub(
            slot_bytes
                .checked_mul(u64::from(frame.parameter_capacity))
                .ok_or_else(mismatch)?,
        )
        .ok_or_else(mismatch)?;
    producer.emit(StepBodyPhase::RetireFrame, ret, after, None)?;
    check(attempt, || producer.rows.len() == ROWS)?;
    Ok(StepBody {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        executable,
        occurrence: entry.occurrence(),
        scalar_consumed: Cell::new(false),
        rows: producer.rows,
    })
}
