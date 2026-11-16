//! Compute step invocation through publication of its callee Drive.
//!
//! The producer follows the checked cloned core and retained next-local state.
//! Parameter custody is separate from the two caller locals.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{CalleeGate, CalleeValue};
use super::accounted_machine_first_next::{
    FirstNext, FirstNextPhase, FirstNextSlot, FirstNextState,
};
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::accounted_machine_reused_next::{ReusePhase, ReusedNext};
use super::accounted_machine_step_entry_check::reused_guard;
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanFunction, PlanOperation, PlanRole};
use crate::hir::{
    ExprKind, ExprType, FunctionId, ParameterId, ParameterType, Place, TypedExpr, ValueType,
};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 first compute step entry")
}

fn equal<T: PartialEq>(
    attempt: &Attempt<'_>,
    actual: T,
    expected: T,
) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if actual == expected {
        Ok(())
    } else {
        Err(mismatch())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepEntryPhase {
    PopTask,
    Fuel,
    ExpressionDepth,
    QueueInvoke,
    QueueArgument,
    ReadArgument,
    PublishArgument,
    CallDepth,
    ReserveParameter,
    PushFrame,
    TransferParameter,
    TruncateArguments,
    QueueDrive,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReusedEntryPop {
    Argument,
    Invoke,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StepFrame {
    pub(super) frame: u32,
    pub(super) function: FunctionId,
    pub(super) block: BasicBlockId,
    pub(super) parameter: ParameterId,
    pub(super) parameter_capacity: u8,
    pub(super) parameter_value: Option<CalleeValue>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StepEntryState {
    pub(super) next: FirstNextState,
    pub(super) frame: Option<StepFrame>,
    /// The consumed argument entry holds Completion until the Machine truncates
    /// the value stack. No ordinary value remains in that entry after transfer.
    pub(super) argument_completion: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StepEntryRow {
    pub(super) phase: StepEntryPhase,
    pub(super) task: NextTask,
    pub(super) origin: Origin,
    pub(super) before: StepEntryState,
    pub(super) after: StepEntryState,
    pub(super) gate: Option<CalleeGate>,
}

pub(super) struct StepEntry {
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    executable: *const CheckedExecutable,
    occurrence: u8,
    pub(super) rows: Vec<StepEntryRow>,
}

impl StepEntry {
    pub(super) fn occurrence(&self) -> u8 {
        self.occurrence
    }

    pub(super) fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        if self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || self.executable != admitted.contract().executable
        {
            return Err(ExecutionError::integrity("N1 foreign compute step entry"));
        }
        attempt.require_executable(admitted.contract().executable)
    }
}

fn function<'a>(
    attempt: &Attempt<'_>,
    functions: &'a [PlanFunction],
    id: FunctionId,
) -> Result<&'a PlanFunction, ExecutionError> {
    let mut result = None;
    for function in functions {
        attempt.work(1)?;
        if function.id == id {
            equal(attempt, result.replace(function).is_none(), true)?;
        }
    }
    result.ok_or_else(mismatch)
}

fn operation(
    attempt: &Attempt<'_>,
    operations: &[PlanOperation],
    function: FunctionId,
    block: BasicBlockId,
    role: PlanRole,
    span: Option<Span>,
) -> Result<u32, ExecutionError> {
    let statement = if role == PlanRole::Entry {
        usize::MAX
    } else {
        0
    };
    let mut found = None;
    for (index, operation) in operations.iter().enumerate() {
        attempt.work(1)?;
        if operation.function != function {
            continue;
        }
        attempt.work(1)?;
        if operation.block != block {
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
        if let Some(span) = span {
            attempt.work(1)?;
            if operation.origin != span {
                continue;
            }
        }
        equal(attempt, found.replace(index).is_none(), true)?;
    }
    u32::try_from(found.ok_or_else(mismatch)?).map_err(|_| mismatch())
}

struct Producer<'a, 'r> {
    attempt: &'a Attempt<'r>,
    origin: Origin,
    state: StepEntryState,
    rows: Vec<StepEntryRow>,
    fuel: u64,
}

impl Producer<'_, '_> {
    fn row(
        &mut self,
        phase: StepEntryPhase,
        task: NextTask,
        after: StepEntryState,
        gate: Option<CalleeGate>,
    ) -> Result<(), ExecutionError> {
        equal(self.attempt, self.rows.len() < self.rows.capacity(), true)?;
        self.rows.push(StepEntryRow {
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
        let mut after = self.state;
        let machine = &mut after.next.machine.machine;
        machine.queue_len = machine.queue_len.checked_sub(1).ok_or_else(mismatch)?;
        let slot = machine
            .queue
            .get_mut(usize::from(machine.queue_len))
            .ok_or_else(mismatch)?;
        equal(self.attempt, *slot, Some(task))?;
        *slot = None;
        self.row(StepEntryPhase::PopTask, task, after, None)
    }

    fn queue(
        &mut self,
        phase: StepEntryPhase,
        task: NextTask,
        child: NextTask,
    ) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.next.machine.machine;
        equal(
            self.attempt,
            machine.queue_len < machine.queue_capacity,
            true,
        )?;
        let slot = machine
            .queue
            .get_mut(usize::from(machine.queue_len))
            .ok_or_else(mismatch)?;
        equal(self.attempt, *slot, None)?;
        *slot = Some(child);
        machine.queue_len = machine.queue_len.checked_add(1).ok_or_else(mismatch)?;
        self.row(phase, task, after, None)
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
        self.row(
            StepEntryPhase::Fuel,
            task,
            after,
            Some(gate(NextGate::Fuel, steps)),
        )
    }

    fn eval(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        self.pop(task)?;
        self.charge(task)?;
        self.expression_depth(task)
    }

    fn expression_depth(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        self.row(
            StepEntryPhase::ExpressionDepth,
            task,
            self.state,
            Some(gate(NextGate::ExpressionDepth, u64::from(task.depth))),
        )
    }

    fn publish_argument(
        &mut self,
        task: NextTask,
        value: CalleeValue,
    ) -> Result<(), ExecutionError> {
        let mut after = self.state;
        after.next.machine.machine.held = Some(value);
        self.row(StepEntryPhase::ReadArgument, task, after, None)?;
        let machine = &mut after.next.machine.machine;
        equal(self.attempt, machine.values_capacity > 0, true)?;
        equal(self.attempt, machine.values_len, 0)?;
        equal(self.attempt, machine.values, [None; 2])?;
        machine.values[0] = machine.held.take();
        machine.values_len = 1;
        let storage = machine.storage;
        self.row(
            StepEntryPhase::PublishArgument,
            task,
            after,
            Some(gate(NextGate::Storage, storage)),
        )
    }

    fn enter(
        &mut self,
        task: NextTask,
        drive: NextTask,
        mut frame: StepFrame,
        slot_bytes: u64,
    ) -> Result<(), ExecutionError> {
        self.pop(task)?;
        self.charge(task)?;
        let mut after = self.state;
        let depth = after
            .next
            .machine
            .machine
            .frame_count
            .checked_add(1)
            .ok_or_else(mismatch)?;
        self.row(
            StepEntryPhase::CallDepth,
            task,
            after,
            Some(gate(NextGate::CallDepth, u64::from(depth))),
        )?;
        let machine = &mut after.next.machine.machine;
        equal(self.attempt, depth <= machine.frame_capacity, true)?;
        equal(self.attempt, after.frame, None)?;
        let storage = machine
            .storage
            .checked_add(slot_bytes)
            .ok_or_else(mismatch)?;
        self.row(
            StepEntryPhase::ReserveParameter,
            task,
            after,
            Some(gate(NextGate::Storage, storage)),
        )?;
        after.next.machine.machine.storage = storage;
        after.next.machine.machine.frame_count = depth;
        after.frame = Some(frame);
        self.row(StepEntryPhase::PushFrame, task, after, None)?;
        equal(self.attempt, after.next.machine.machine.values_len, 1)?;
        let argument = after.next.machine.machine.values[0]
            .take()
            .ok_or_else(mismatch)?;
        frame.parameter_value = Some(argument);
        after.frame = Some(frame);
        after.argument_completion = true;
        self.row(StepEntryPhase::TransferParameter, task, after, None)?;
        after.next.machine.machine.values_len = 0;
        after.argument_completion = false;
        self.row(StepEntryPhase::TruncateArguments, task, after, None)?;
        self.queue(StepEntryPhase::QueueDrive, task, drive)
    }
}

fn gate(kind: NextGate, prospective: u64) -> CalleeGate {
    CalleeGate { kind, prospective }
}

struct EntryStart {
    next: FirstNextState,
    callee_frame: u32,
    occurrence: u8,
    fueled_call: Option<NextTask>,
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    first: &FirstNext,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<StepEntry, ExecutionError> {
    let attempt = admitted.attempt();
    first.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    (|| {
        attempt.work(1)?;
        let endpoint = first.rows.last().ok_or_else(mismatch)?;
        equal(attempt, endpoint.phase, FirstNextPhase::QueueInitializer)?;
        let start = EntryStart {
            next: endpoint.after,
            callee_frame: 2,
            occurrence: 1,
            fueled_call: None,
        };
        build_inner(admitted, start, functions, operations, cleanup, |_, _| {
            Ok(())
        })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) fn build_reused(
    admitted: &AdmittedAttempt<'_, '_>,
    reused: &ReusedNext,
    previous: &StepEntry,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
    mut fault: impl FnMut(ReusedEntryPop, &mut [Option<NextTask>; 6]),
) -> Result<StepEntry, ExecutionError> {
    let attempt = admitted.attempt();
    reused.require(admitted)?;
    previous.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    (|| {
        attempt.work(1)?;
        let endpoint = reused.rows.last().ok_or_else(mismatch)?;
        equal(attempt, endpoint.phase, ReusePhase::InitializerFuel)?;
        let prior = endpoint.after.vacancy.ok_or_else(mismatch)?;
        equal(
            attempt,
            endpoint.after.backedge.commit.publication,
            Some(prior),
        )?;
        equal(attempt, prior.occurrence, reused.predecessor())?;
        equal(attempt, prior.occurrence, previous.occurrence())?;
        attempt.work(1)?;
        let prior_entry = previous.rows.last().ok_or_else(mismatch)?;
        equal(attempt, prior_entry.phase, StepEntryPhase::QueueDrive)?;
        let prior_frame = prior_entry.after.frame.ok_or_else(mismatch)?;
        let start = EntryStart {
            next: endpoint.after.backedge.commit.machine.next,
            callee_frame: prior_frame.frame.checked_add(1).ok_or_else(mismatch)?,
            occurrence: prior.occurrence.checked_add(1).ok_or_else(mismatch)?,
            fueled_call: Some(endpoint.task),
        };
        let guard = reused_guard(admitted, start.next, start.callee_frame, endpoint.task)?;
        build_inner(
            admitted,
            start,
            functions,
            operations,
            cleanup,
            |pop, state| {
                fault(pop, &mut state.next.machine.machine.queue);
                guard.check(attempt, pop, state)
            },
        )
    })()
    .map_err(|error| attempt.fail(error))
}

fn build_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    start: EntryStart,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
    mut before_pop: impl FnMut(ReusedEntryPop, &mut StepEntryState) -> Result<(), ExecutionError>,
) -> Result<StepEntry, ExecutionError> {
    let attempt = admitted.attempt();
    let root = attempt.root();
    equal(attempt, root, FunctionId(2))?;
    let state = start.next;
    equal(attempt, state.local_state, FirstNextSlot::Uninitialized)?;
    let queued = if start.fueled_call.is_some() { 2 } else { 3 };
    equal(attempt, state.machine.machine.queue_len, queued)?;
    equal(attempt, state.machine.machine.statement_cursor, 1)?;
    equal(attempt, state.machine.machine.frame_count, 1)?;

    let caller = function(attempt, functions, root)?;
    let mut entry = None;
    let mut selected = None;
    for block in &caller.blocks {
        attempt.work(1)?;
        if block.id == caller.entry {
            equal(attempt, entry.replace(block).is_none(), true)?;
        }
        attempt.work(1)?;
        if block.id == state.machine.block {
            equal(attempt, selected.replace(block).is_none(), true)?;
        }
    }
    let entry = entry.ok_or_else(mismatch)?;
    let body = selected.ok_or_else(mismatch)?;
    attempt.work(1)?;
    let [Statement::Let {
        local: root_local, ..
    }] = entry.statements.as_slice()
    else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = body.statements.as_slice()
    else {
        return Err(mismatch());
    };
    equal(attempt, state.local, *local)?;
    let origin = Origin {
        span: *span,
        kind: OriginKind::Statement,
    };
    attempt.work(1)?;
    let ExprKind::Call {
        function: step,
        arguments,
    } = &initializer.kind
    else {
        return Err(mismatch());
    };
    let [argument] = arguments.as_slice() else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let ExprKind::CopyFieldRead {
        owner,
        record,
        field,
    } = &argument.kind
    else {
        return Err(mismatch());
    };
    equal(attempt, *owner, Place::Local(*root_local))?;
    let CalleeValue::Record(record_id, fields) = state.machine.slot_value else {
        return Err(mismatch());
    };
    equal(attempt, record_id, *record)?;
    let mut scalar = None;
    for (id, ty, value) in fields {
        attempt.work(1)?;
        if id == *field {
            equal(attempt, scalar.replace((ty, value)).is_none(), true)?;
        }
    }
    let (ty, number) = scalar.ok_or_else(mismatch)?;
    equal(attempt, argument.ty, ExprType::Range(ty))?;
    equal(attempt, initializer.ty, ExprType::Range(ty))?;

    let executable = admitted.contract().executable;
    attempt.work(1)?;
    let callee = executable
        .program
        .functions()
        .get(step.0)
        .and_then(|definition| definition.as_ordinary())
        .ok_or_else(mismatch)?;
    equal(attempt, callee.id, *step)?;
    equal(attempt, callee.return_type, Some(ValueType::Range(ty)))?;
    attempt.work(1)?;
    let [parameter] = callee.parameters.as_slice() else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let parameter_def = executable
        .program
        .parameters()
        .get(parameter.0)
        .ok_or_else(mismatch)?;
    equal(attempt, parameter_def.id, *parameter)?;
    equal(attempt, parameter_def.function, *step)?;
    equal(
        attempt,
        parameter_def.ty,
        ParameterType::Value(ValueType::Range(ty)),
    )?;
    for resource in &executable.program.resources.operations {
        equal(attempt, resource.function != *step, true)?;
    }
    let original_step = executable.function_with_work(*step, || attempt.work(1))?;
    equal(attempt, original_step.cleanup.is_none(), true)?;
    equal(attempt, original_step.temporaries.is_none(), true)?;
    let step_mir = function(attempt, functions, *step)?;
    equal(attempt, step_mir.entry, original_step.entry())?;
    equal(attempt, step_mir.blocks.len(), 1)?;
    attempt.work(1)?;
    let step_block = step_mir.blocks.first().ok_or_else(mismatch)?;
    equal(attempt, step_block.id, step_mir.entry)?;
    equal(attempt, step_block.statements.is_empty(), true)?;
    equal(
        attempt,
        matches!(&step_block.terminator, Terminator::Return { .. }),
        true,
    )?;

    let make_eval = |value: &TypedExpr, depth| -> Result<NextTask, ExecutionError> {
        Ok(NextTask {
            request_id: attempt.request_identity(),
            attempt_id: attempt.identity(),
            root,
            kind: NextTaskKind::Eval,
            frame: 0,
            operation: operation(
                attempt,
                operations,
                root,
                body.id,
                PlanRole::Expression,
                Some(value.span),
            )?,
            nominal_ordinal: None,
            origin: *span,
            expression: Some(value.span),
            depth,
            payload: NextPayload::None,
        })
    };
    let call = make_eval(initializer, 1)?;
    let arg = make_eval(argument, 2)?;
    let invoke = NextTask {
        kind: NextTaskKind::Invoke,
        depth: 0,
        payload: NextPayload::Invoke {
            function: *step,
            arguments: 1,
        },
        ..call
    };
    let frame = StepFrame {
        frame: start.callee_frame,
        function: *step,
        block: step_mir.entry,
        parameter: *parameter,
        parameter_capacity: 1,
        parameter_value: None,
    };
    let drive = NextTask {
        kind: NextTaskKind::Drive,
        frame: frame.frame,
        operation: operation(
            attempt,
            operations,
            *step,
            step_mir.entry,
            PlanRole::Entry,
            None,
        )?,
        expression: None,
        depth: 0,
        payload: NextPayload::None,
        ..call
    };
    let slot_bytes =
        u64::try_from(admitted.contract().schedule().machine[3]).map_err(|_| mismatch())?;
    let mut producer = Producer {
        attempt,
        origin,
        state: StepEntryState {
            next: state,
            frame: None,
            argument_completion: false,
        },
        rows: Vec::new(),
        fuel: admitted.contract().schema().fuel_unit(),
    };
    cleanup.reserve_allocation(1)?;
    let rows = if start.fueled_call.is_some() { 16 } else { 18 };
    attempt.reserve_vec(&mut producer.rows, rows, cleanup)?;
    if let Some(fueled_call) = start.fueled_call {
        equal(attempt, fueled_call, call)?;
        producer.expression_depth(call)?;
    } else {
        producer.eval(call)?;
    }
    producer.queue(StepEntryPhase::QueueInvoke, call, invoke)?;
    producer.queue(StepEntryPhase::QueueArgument, call, arg)?;
    before_pop(ReusedEntryPop::Argument, &mut producer.state)?;
    producer.eval(arg)?;
    producer.publish_argument(arg, CalleeValue::Range(ty, number))?;
    before_pop(ReusedEntryPop::Invoke, &mut producer.state)?;
    producer.enter(invoke, drive, frame, slot_bytes)?;
    equal(attempt, producer.rows.len(), rows)?;
    Ok(StepEntry {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        executable,
        occurrence: start.occurrence,
        rows: producer.rows,
    })
}
