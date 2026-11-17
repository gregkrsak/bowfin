//! Source-shaped proposal for the trap continuation after the first Commit.
//!
//! Rows record predecessor Machine custody and logical cuts. They carry no
//! carrier generation, native evidence or replay authority.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{CalleeGate, CalleeState, CalleeValue};
use super::accounted_machine_commit::{CommitPhase, CommitRow};
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::accounted_machine_step_entry::StepFrame;
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanFunction, PlanOperation, PlanRole};
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FunctionId, LocalId, RangeTypeId, TypedExpr};
use crate::mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator};

const ROWS: usize = 56;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrapPhase {
    AdvanceStatement,
    QueueTask,
    PopTask,
    Fuel,
    ExpressionDepth,
    CallDepth,
    PublishValue,
    TakeValue,
    LookupFieldOwner,
    MutateField,
    ReserveParameterFrame,
    PushFrame,
    TransferParameter,
    TruncateArguments,
    CopyParameter,
    TakeRight,
    TakeLeft,
    RangeTrap {
        range: RangeTypeId,
        min: i64,
        max: i64,
        computed: i128,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TrapState {
    pub(super) machine: CalleeState,
    pub(super) local: LocalId,
    pub(super) record: CalleeValue,
    /// Callee parameter storage is separate from the root slot counters.
    pub(super) frame: Option<StepFrame>,
    /// The argument stack cell contains Completion after its transfer.
    pub(super) argument_completion: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TrapRow {
    pub(super) phase: TrapPhase,
    /// The operation which owns this row, including when it queues another
    /// task. Its ordinal alone cannot prove the row or the child was reached.
    pub(super) task: NextTask,
    pub(super) origin: Origin,
    pub(super) before: TrapState,
    pub(super) after: TrapState,
    pub(super) gate: Option<CalleeGate>,
}

pub(super) struct TrapTail {
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    executable: *const CheckedExecutable,
    pub(super) rows: Vec<TrapRow>,
}

impl TrapTail {
    pub(super) fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        if self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || !std::ptr::eq(self.executable, admitted.contract().executable)
        {
            return Err(ExecutionError::integrity("N1 foreign trap Machine tail"));
        }
        attempt.require_executable(admitted.contract().executable)
    }
}

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 trap Machine tail")
}

fn require(attempt: &Attempt<'_>, predicate: impl FnOnce() -> bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if predicate() {
        Ok(())
    } else {
        Err(mismatch())
    }
}

#[derive(Clone, Copy)]
struct Site {
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
    origin: Origin,
    frame: u32,
}

impl Site {
    fn task(
        self,
        producer: &Producer<'_, '_>,
        operations: &[PlanOperation],
        ordinal: u32,
        role: PlanRole,
        eval: Option<(&TypedExpr, u8)>,
    ) -> Result<NextTask, ExecutionError> {
        let span = eval.map_or(self.origin.span, |(value, _)| value.span);
        let mut index = None;
        for (i, operation) in operations.iter().enumerate() {
            producer.attempt.work(1)?;
            if (
                operation.function,
                operation.block,
                operation.statement,
                operation.role,
            ) == (self.function, self.block, self.statement, role)
                && (role == PlanRole::Entry || operation.origin == span)
            {
                require(producer.attempt, || index.replace(i).is_none())?;
            }
        }
        Ok(NextTask {
            request_id: producer.attempt.request_identity(),
            attempt_id: producer.attempt.identity(),
            root: producer.attempt.root(),
            kind: if eval.is_some() {
                NextTaskKind::Eval
            } else {
                NextTaskKind::Drive
            },
            frame: self.frame,
            operation: u32::try_from(index.ok_or_else(mismatch)?).map_err(|_| mismatch())?,
            nominal_ordinal: Some(ordinal),
            origin: self.origin.span,
            expression: eval.map(|(value, _)| value.span),
            depth: eval.map_or(0, |(_, depth)| depth),
            payload: NextPayload::None,
        })
    }
}

struct Producer<'a, 'r> {
    attempt: &'a Attempt<'r>,
    rows: Vec<TrapRow>,
    state: TrapState,
    fuel: u64,
    frame_bytes: u64,
    task_bytes: u64,
    value_bytes: u64,
    slot_bytes: u64,
}

impl Producer<'_, '_> {
    fn row(
        &mut self,
        phase: TrapPhase,
        task: NextTask,
        origin: Origin,
        after: TrapState,
        gate: Option<CalleeGate>,
    ) -> Result<(), ExecutionError> {
        require(self.attempt, || self.rows.len() < ROWS)?;
        self.rows.push(TrapRow {
            phase,
            task,
            origin,
            before: self.state,
            after,
            gate,
        });
        self.state = after;
        Ok(())
    }

    fn queue(
        &mut self,
        owner: NextTask,
        child: NextTask,
        origin: Origin,
    ) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.machine;
        let cell = machine
            .queue
            .get_mut(usize::from(machine.queue_len))
            .ok_or_else(mismatch)?;
        require(self.attempt, || cell.replace(child).is_none())?;
        let gate = if machine.queue_len == machine.queue_capacity {
            machine.queue_capacity = machine.queue_capacity.checked_add(1).ok_or_else(mismatch)?;
            machine.storage = machine
                .storage
                .checked_add(self.task_bytes)
                .ok_or_else(mismatch)?;
            Some(storage(machine.storage))
        } else {
            None
        };
        machine.queue_len = machine.queue_len.checked_add(1).ok_or_else(mismatch)?;
        self.row(TrapPhase::QueueTask, owner, origin, after, gate)
    }

    fn pop(&mut self, task: NextTask, origin: Origin) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.machine;
        machine.queue_len = machine.queue_len.checked_sub(1).ok_or_else(mismatch)?;
        let queued = machine
            .queue
            .get_mut(usize::from(machine.queue_len))
            .ok_or_else(mismatch)?;
        require(self.attempt, || queued.take() == Some(task))?;
        self.row(TrapPhase::PopTask, task, origin, after, None)
    }

    fn fuel(&mut self, task: NextTask, origin: Origin) -> Result<(), ExecutionError> {
        let mut after = self.state;
        after.machine.steps = after
            .machine
            .steps
            .checked_add(self.fuel)
            .ok_or_else(mismatch)?;
        self.row(
            TrapPhase::Fuel,
            task,
            origin,
            after,
            Some(CalleeGate {
                kind: NextGate::Fuel,
                prospective: after.machine.steps,
            }),
        )
    }

    fn eval(&mut self, task: NextTask, origin: Origin) -> Result<(), ExecutionError> {
        self.pop(task, origin)?;
        self.fuel(task, origin)?;
        self.row(
            TrapPhase::ExpressionDepth,
            task,
            origin,
            self.state,
            Some(CalleeGate {
                kind: NextGate::ExpressionDepth,
                prospective: u64::from(task.depth),
            }),
        )
    }

    fn publish(
        &mut self,
        task: NextTask,
        origin: Origin,
        value: CalleeValue,
    ) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.machine;
        require(self.attempt, || !matches!(value, CalleeValue::Record(..)))?;
        let cell = machine
            .values
            .get_mut(usize::from(machine.values_len))
            .ok_or_else(mismatch)?;
        require(self.attempt, || cell.replace(value).is_none())?;
        if machine.values_len == machine.values_capacity {
            machine.values_capacity = machine
                .values_capacity
                .checked_add(1)
                .ok_or_else(mismatch)?;
            machine.storage = machine
                .storage
                .checked_add(self.value_bytes)
                .ok_or_else(mismatch)?;
        }
        machine.values_len = machine.values_len.checked_add(1).ok_or_else(mismatch)?;
        let gate = storage(machine.storage);
        self.row(TrapPhase::PublishValue, task, origin, after, Some(gate))
    }

    fn take(
        &mut self,
        phase: TrapPhase,
        task: NextTask,
        origin: Origin,
    ) -> Result<CalleeValue, ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.machine;
        machine.values_len = machine.values_len.checked_sub(1).ok_or_else(mismatch)?;
        let value = machine
            .values
            .get_mut(usize::from(machine.values_len))
            .and_then(Option::take)
            .ok_or_else(mismatch)?;
        require(self.attempt, || !matches!(value, CalleeValue::Record(..)))?;
        let slot = if phase == TrapPhase::TakeLeft {
            &mut machine.left_operand
        } else {
            &mut machine.held
        };
        require(self.attempt, || slot.replace(value).is_none())?;
        self.row(phase, task, origin, after, None)?;
        Ok(value)
    }

    fn start_step(
        &mut self,
        invoke: NextTask,
        entry: NextTask,
        origin: Origin,
        frame: StepFrame,
    ) -> Result<(), ExecutionError> {
        self.pop(invoke, origin)?;
        self.fuel(entry, origin)?;
        let current = self.state.machine;
        require(self.attempt, || {
            current.values_len == 1 && self.state.frame.is_none()
        })?;
        let depth = current.frame_count.checked_add(1).ok_or_else(mismatch)?;
        self.row(
            TrapPhase::CallDepth,
            entry,
            origin,
            self.state,
            Some(CalleeGate {
                kind: NextGate::CallDepth,
                prospective: u64::from(depth),
            }),
        )?;
        let mut after = self.state;
        let machine = &mut after.machine;
        let frame_growth = if depth > current.frame_capacity {
            self.frame_bytes
        } else {
            0
        };
        machine.storage = current
            .storage
            .checked_add(frame_growth)
            .and_then(|n| n.checked_add(self.slot_bytes))
            .ok_or_else(mismatch)?;
        machine.frame_count = depth;
        machine.frame_capacity = current.frame_capacity.max(depth);
        after.frame = Some(frame);
        let gate = storage(machine.storage);
        self.row(
            TrapPhase::ReserveParameterFrame,
            entry,
            origin,
            self.state,
            Some(gate),
        )?;
        self.row(TrapPhase::PushFrame, entry, origin, after, None)?;
        let argument = after.machine.values[0].take().ok_or_else(mismatch)?;
        after.frame.as_mut().ok_or_else(mismatch)?.parameter_value = Some(argument);
        after.argument_completion = true;
        self.row(TrapPhase::TransferParameter, entry, origin, after, None)?;
        after.machine.values_len = 0;
        after.argument_completion = false;
        self.row(TrapPhase::TruncateArguments, entry, origin, after, None)?;
        self.queue(
            entry,
            NextTask {
                frame: frame.frame,
                kind: NextTaskKind::Drive,
                expression: None,
                payload: NextPayload::None,
                ..entry
            },
            origin,
        )
    }
}

fn storage(prospective: u64) -> CalleeGate {
    CalleeGate {
        kind: NextGate::Storage,
        prospective,
    }
}

fn block<'a>(
    attempt: &Attempt<'_>,
    functions: &'a [PlanFunction],
    function: FunctionId,
) -> Result<&'a super::plan::PlanBlock, ExecutionError> {
    let mut found = None;
    for candidate in functions {
        attempt.work(1)?;
        if candidate.id == function {
            let [block] = candidate.blocks.as_slice() else {
                return Err(mismatch());
            };
            require(attempt, || {
                block.id == candidate.entry && found.replace(block).is_none()
            })?;
        }
    }
    found.ok_or_else(mismatch)
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    endpoint: &CommitRow,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<TrapTail, ExecutionError> {
    let attempt = admitted.attempt();
    cleanup.require_attempt(attempt)?;
    if endpoint.task.request_id != attempt.request_identity()
        || endpoint.task.attempt_id != attempt.identity()
        || endpoint.task.root != attempt.root()
    {
        return Err(ExecutionError::integrity(
            "N1 foreign trap Machine endpoint",
        ));
    }
    build_inner(admitted, endpoint, functions, operations, cleanup)
        .map_err(|error| attempt.fail(error))
}

fn build_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    endpoint: &CommitRow,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<TrapTail, ExecutionError> {
    let attempt = admitted.attempt();
    let executable = admitted.contract().executable;
    let root = attempt.root();
    require(attempt, || {
        root == FunctionId(3) && endpoint.phase == CommitPhase::ContinuingFuel
    })?;
    let root_block = block(attempt, functions, root)?;
    let [Statement::Let { local, .. }, Statement::CopyFieldAssign {
        owner,
        record,
        field,
        value: rhs,
        span,
        ..
    }] = root_block.statements.as_slice()
    else {
        return Err(mismatch());
    };
    require(attempt, || {
        owner == local && endpoint.block == root_block.id
    })?;
    let (ExprKind::FormedRangeLiteral(rhs_value), ExprType::Range(range)) = (&rhs.kind, rhs.ty)
    else {
        return Err(mismatch());
    };
    let Terminator::Return { value: call } = &root_block.terminator else {
        return Err(mismatch());
    };
    let ExprKind::Call {
        function: step,
        arguments,
    } = &call.kind
    else {
        return Err(mismatch());
    };
    let [argument] = arguments.as_slice() else {
        return Err(mismatch());
    };
    let ExprKind::FormedRangeLiteral(input) = &argument.kind else {
        return Err(mismatch());
    };
    require(attempt, || {
        call.ty == ExprType::Range(range) && argument.ty == call.ty
    })?;
    let step_block = block(attempt, functions, *step)?;
    let Terminator::Return { value: binary } = &step_block.terminator else {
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
    let (ExprKind::Parameter(parameter), ExprKind::IntegerLiteral(raw)) = (&left.kind, &right.kind)
    else {
        return Err(mismatch());
    };
    require(attempt, || {
        binary.ty == ExprType::Range(range) && step_block.statements.is_empty()
    })?;
    require(attempt, || {
        left.ty == binary.ty && right.ty == ExprType::IntegerLiteral
    })?;
    attempt.work(1)?;
    let range_def = executable
        .program
        .ranges()
        .get(range.0)
        .filter(|definition| definition.id == range)
        .ok_or_else(mismatch)?;
    let record_value = endpoint.slot_value.ok_or_else(mismatch)?;
    let assignment_origin = Origin {
        kind: OriginKind::Statement,
        span: *span,
    };
    require(attempt, || {
        endpoint.origin == assignment_origin && endpoint.machine.queue_len == 0
    })?;
    let schedule = admitted.contract().schedule();
    let units = |index: usize| u64::try_from(schedule.machine[index]).map_err(|_| mismatch());
    let mut p = Producer {
        attempt,
        rows: Vec::new(),
        state: TrapState {
            machine: endpoint.machine,
            local: *local,
            record: record_value,
            frame: None,
            argument_completion: false,
        },
        fuel: admitted.contract().schema().fuel_unit(),
        frame_bytes: units(0)?,
        task_bytes: units(1)?,
        value_bytes: units(2)?,
        slot_bytes: units(3)?,
    };
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut p.rows, ROWS, cleanup)?;

    let rhs_site = Site {
        function: root,
        block: root_block.id,
        statement: 1,
        origin: assignment_origin,
        frame: 0,
    };
    let root_site = Site {
        origin: root_block.origin,
        statement: 2,
        ..rhs_site
    };
    let step_site = Site {
        function: *step,
        block: step_block.id,
        statement: 0,
        origin: step_block.origin,
        frame: 2,
    };
    let assignment = rhs_site.task(&p, operations, 8, PlanRole::Statement, None)?;
    let rhs_eval = rhs_site.task(&p, operations, 9, PlanRole::Expression, Some((rhs, 1)))?;
    let root_return = root_site.task(&p, operations, 10, PlanRole::Terminator, None)?;
    let call_eval = root_site.task(&p, operations, 11, PlanRole::Expression, Some((call, 1)))?;
    let argument_eval = root_site.task(
        &p,
        operations,
        12,
        PlanRole::Expression,
        Some((argument, 2)),
    )?;
    let step_return = step_site.task(&p, operations, 14, PlanRole::Terminator, None)?;
    let binary_eval =
        step_site.task(&p, operations, 15, PlanRole::Expression, Some((binary, 1)))?;
    let parameter_eval =
        step_site.task(&p, operations, 16, PlanRole::Expression, Some((left, 2)))?;
    let raw_eval = step_site.task(&p, operations, 17, PlanRole::Expression, Some((right, 2)))?;

    // Drive has already passed the assignment fuel cut in the Commit segment.
    let mut after = p.state;
    after.machine.statement_cursor = after
        .machine
        .statement_cursor
        .checked_add(1)
        .ok_or_else(mismatch)?;
    p.row(
        TrapPhase::AdvanceStatement,
        assignment,
        assignment_origin,
        after,
        None,
    )?;
    let assignment_commit = NextTask {
        kind: NextTaskKind::Commit,
        payload: NextPayload::CommitField {
            frame: 0,
            local: *local,
            record: *record,
            field: *field,
            block: root_block.id,
            statement: 1,
        },
        ..assignment
    };
    let continuing = NextTask {
        origin: assignment_origin.span,
        ..root_return
    };
    p.queue(assignment, continuing, assignment_origin)?;
    p.queue(assignment, assignment_commit, assignment_origin)?;
    p.queue(assignment, rhs_eval, assignment_origin)?;
    p.eval(rhs_eval, assignment_origin)?;
    p.publish(
        rhs_eval,
        assignment_origin,
        CalleeValue::Range(range, *rhs_value),
    )?;
    p.pop(assignment_commit, assignment_origin)?;
    let value = p.take(TrapPhase::TakeValue, assignment_commit, assignment_origin)?;
    p.row(
        TrapPhase::LookupFieldOwner,
        assignment_commit,
        assignment_origin,
        p.state,
        Some(storage(p.state.machine.storage)),
    )?;
    let mut after = p.state;
    let CalleeValue::Record(record_id, fields) = &mut after.record else {
        return Err(mismatch());
    };
    let CalleeValue::Range(ty, copied) = value else {
        return Err(mismatch());
    };
    require(attempt, || *record_id == *record)?;
    let mut selected = None;
    for (index, (field_id, _, _)) in fields.iter().enumerate() {
        attempt.work(1)?;
        if field_id == field {
            require(attempt, || selected.replace(index).is_none())?;
        }
    }
    let (_, old_ty, old_value) = &mut fields[selected.ok_or_else(mismatch)?];
    require(attempt, || *old_ty == ty)?;
    *old_value = copied;
    after.machine.held = None;
    p.row(
        TrapPhase::MutateField,
        assignment_commit,
        assignment_origin,
        after,
        None,
    )?;

    let root_origin = root_block.origin;
    p.pop(continuing, assignment_origin)?;
    p.fuel(root_return, root_origin)?;
    p.queue(
        root_return,
        NextTask {
            kind: NextTaskKind::Return,
            ..root_return
        },
        root_origin,
    )?;
    p.queue(root_return, call_eval, root_origin)?;
    p.eval(call_eval, root_origin)?;
    let invoke_payload = NextPayload::Invoke {
        function: *step,
        arguments: 1,
    };
    let invoke = NextTask {
        kind: NextTaskKind::Invoke,
        depth: 0,
        payload: invoke_payload,
        ..call_eval
    };
    p.queue(call_eval, invoke, root_origin)?;
    p.queue(call_eval, argument_eval, root_origin)?;
    p.eval(argument_eval, root_origin)?;
    p.publish(
        argument_eval,
        root_origin,
        CalleeValue::Range(range, *input),
    )?;
    let entry_site = Site {
        statement: usize::MAX,
        origin: root_origin,
        frame: 0,
        ..step_site
    };
    let mut entry = entry_site.task(&p, operations, 13, PlanRole::Entry, None)?;
    entry.kind = NextTaskKind::Invoke;
    entry.expression = Some(call.span);
    entry.payload = invoke_payload;
    let frame = StepFrame {
        frame: 2,
        function: *step,
        block: step_block.id,
        parameter: *parameter,
        parameter_capacity: 1,
        parameter_value: None,
    };
    p.start_step(invoke, entry, root_origin, frame)?;

    let step_origin = step_block.origin;
    let step_drive = NextTask {
        frame: frame.frame,
        expression: None,
        kind: NextTaskKind::Drive,
        payload: NextPayload::None,
        ..entry
    };
    p.pop(step_drive, root_origin)?;
    p.fuel(step_return, step_origin)?;
    p.queue(
        step_return,
        NextTask {
            kind: NextTaskKind::Return,
            ..step_return
        },
        step_origin,
    )?;
    p.queue(step_return, binary_eval, step_origin)?;
    p.eval(binary_eval, step_origin)?;
    let subtract = NextTask {
        kind: NextTaskKind::Binary,
        depth: 0,
        payload: NextPayload::Binary {
            op: BinaryOp::Subtract,
            ty: binary.ty,
        },
        ..binary_eval
    };
    p.queue(binary_eval, subtract, step_origin)?;
    p.queue(binary_eval, raw_eval, step_origin)?;
    p.queue(binary_eval, parameter_eval, step_origin)?;
    p.eval(parameter_eval, step_origin)?;
    let parameter_value = p
        .state
        .frame
        .and_then(|frame| frame.parameter_value)
        .ok_or_else(mismatch)?;
    p.row(
        TrapPhase::CopyParameter,
        parameter_eval,
        step_origin,
        p.state,
        None,
    )?;
    p.publish(parameter_eval, step_origin, parameter_value)?;
    p.eval(raw_eval, step_origin)?;
    p.publish(raw_eval, step_origin, CalleeValue::Raw(*raw))?;
    p.pop(subtract, step_origin)?;
    let CalleeValue::Raw(right_number) = p.take(TrapPhase::TakeRight, subtract, step_origin)?
    else {
        return Err(mismatch());
    };
    let CalleeValue::Range(left_range, left_number) =
        p.take(TrapPhase::TakeLeft, subtract, step_origin)?
    else {
        return Err(mismatch());
    };
    require(attempt, || left_range == range)?;
    let computed = i128::from(left_number) - i128::from(right_number);
    let (min, max) = (range_def.min, range_def.max);
    require(attempt, || {
        computed < i128::from(min) || computed > i128::from(max)
    })?;
    let mut terminal = p.state;
    terminal.machine.held = None;
    terminal.machine.left_operand = None;
    p.row(
        TrapPhase::RangeTrap {
            range,
            min,
            max,
            computed,
        },
        subtract,
        step_origin,
        terminal,
        None,
    )?;
    require(attempt, || p.rows.len() == ROWS)?;
    Ok(TrapTail {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        executable,
        rows: p.rows,
    })
}
