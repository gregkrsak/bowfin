//! Accounted continuation of the admitted seed and wide-seed Task prefixes.

use super::super::contract::Role;
use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_commit_check::CommitDestination;
use super::accounted_machine_follow::{FollowPhase, FollowPrefix, FollowRow};
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::ast::BinaryOp;
use crate::hir::{
    ExprKind, ExprType, FieldId, FunctionId, RangeTypeId, RecordFieldInit, RecordId, TypedExpr,
    ValueType,
};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Terminator};

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity("N1 callee machine-task segment"))
}

fn require(attempt: &Attempt<'_>, check: impl FnOnce() -> bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if check() {
        Ok(())
    } else {
        Err(mismatch(attempt))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CalleeValue {
    Range(RangeTypeId, i64),
    Raw(i64),
    Record(RecordId, [(FieldId, RangeTypeId, i64); 2]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CalleePhase {
    PopTask,
    Fuel,
    Depth,
    QueueRecord,
    QueueOperand,
    PublishValue,
    ReserveRecord,
    BuildRecord,
    TakeReturn,
    RetireFrame,
    TakeBinaryRight,
    TakeBinaryLeft,
    WideTrap {
        ty: RangeTypeId,
        min: i64,
        max: i64,
        computed: i128,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CalleeGate {
    pub(super) kind: NextGate,
    pub(super) prospective: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CalleeState {
    pub(super) queue: [Option<NextTask>; 6],
    pub(super) queue_len: u8,
    pub(super) queue_capacity: u8,
    pub(super) frame_count: u8,
    pub(super) frame_capacity: u8,
    pub(super) slot_count: u8,
    pub(super) slot_capacity: u8,
    pub(super) statement_cursor: u8,
    pub(super) values: [Option<CalleeValue>; 2],
    pub(super) values_len: u8,
    pub(super) values_capacity: u8,
    /// Ordinary detached value between consumption and republishing, or the
    /// right operand during eager Binary work. It is not in Machine::storage.
    pub(super) held: Option<CalleeValue>,
    pub(super) left_operand: Option<CalleeValue>,
    pub(super) steps: u64,
    pub(super) storage: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CalleeRow {
    pub(super) phase: CalleePhase,
    pub(super) task: NextTask,
    pub(super) before: CalleeState,
    pub(super) after: CalleeState,
    pub(super) gate: Option<CalleeGate>,
}

pub(super) struct CalleePrefix {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) rows: Vec<CalleeRow>,
}

struct Builder<'a, 'b> {
    attempt: &'a Attempt<'b>,
    rows: Vec<CalleeRow>,
    state: CalleeState,
    task_bytes: u64,
    value_bytes: u64,
    field_bytes: u64,
    fuel: u64,
}

impl Builder<'_, '_> {
    fn emit(
        &mut self,
        phase: CalleePhase,
        task: NextTask,
        after: CalleeState,
        gate: Option<CalleeGate>,
    ) -> Result<(), ExecutionError> {
        require(self.attempt, || self.rows.len() < self.rows.capacity())?;
        self.rows.push(CalleeRow {
            phase,
            task,
            before: self.state,
            after,
            gate,
        });
        self.state = after;
        Ok(())
    }

    fn pop(&mut self, expected: NextTask) -> Result<(), ExecutionError> {
        let attempt = self.attempt;
        let mut after = self.state;
        after.queue_len = after
            .queue_len
            .checked_sub(1)
            .ok_or_else(|| mismatch(attempt))?;
        let queued = after
            .queue
            .get_mut(usize::from(after.queue_len))
            .ok_or_else(|| mismatch(attempt))?;
        require(attempt, || *queued == Some(expected))?;
        *queued = None;
        self.emit(CalleePhase::PopTask, expected, after, None)
    }

    fn eval(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        self.pop(task)?;
        let attempt = self.attempt;
        let mut after = self.state;
        after.steps = after
            .steps
            .checked_add(self.fuel)
            .ok_or_else(|| mismatch(attempt))?;
        self.emit(
            CalleePhase::Fuel,
            task,
            after,
            Some(CalleeGate {
                kind: NextGate::Fuel,
                prospective: after.steps,
            }),
        )?;
        self.emit(
            CalleePhase::Depth,
            task,
            self.state,
            Some(CalleeGate {
                kind: NextGate::ExpressionDepth,
                prospective: u64::from(task.depth),
            }),
        )
    }

    fn queue(
        &mut self,
        current: NextTask,
        child: NextTask,
        phase: CalleePhase,
    ) -> Result<(), ExecutionError> {
        let attempt = self.attempt;
        let mut after = self.state;
        let slot = after
            .queue
            .get_mut(usize::from(after.queue_len))
            .ok_or_else(|| mismatch(attempt))?;
        require(attempt, || slot.is_none())?;
        let gate = if after.queue_len == after.queue_capacity {
            after.queue_capacity = after
                .queue_capacity
                .checked_add(1)
                .ok_or_else(|| mismatch(attempt))?;
            after.storage = add(attempt, after.storage, self.task_bytes)?;
            Some(storage_gate(after.storage))
        } else {
            None
        };
        *slot = Some(child);
        after.queue_len = after
            .queue_len
            .checked_add(1)
            .ok_or_else(|| mismatch(attempt))?;
        self.emit(phase, current, after, gate)
    }

    fn record_bytes(&self) -> Result<u64, ExecutionError> {
        self.field_bytes
            .checked_mul(2)
            .ok_or_else(|| mismatch(self.attempt))
    }

    fn extra_bytes(&self, value: CalleeValue) -> Result<u64, ExecutionError> {
        match value {
            CalleeValue::Record(..) => self.record_bytes(),
            CalleeValue::Range(..) | CalleeValue::Raw(..) => Ok(0),
        }
    }

    fn publish(&mut self, task: NextTask, value: CalleeValue) -> Result<(), ExecutionError> {
        let attempt = self.attempt;
        let mut after = self.state;
        require(attempt, || after.held.map_or(true, |held| held == value))?;
        let slot = after
            .values
            .get_mut(usize::from(after.values_len))
            .ok_or_else(|| mismatch(attempt))?;
        require(attempt, || slot.is_none())?;
        if after.values_len == after.values_capacity {
            after.values_capacity = after
                .values_capacity
                .checked_add(1)
                .ok_or_else(|| mismatch(attempt))?;
            after.storage = add(attempt, after.storage, self.value_bytes)?;
        }
        after.storage = add(attempt, after.storage, self.extra_bytes(value)?)?;
        *slot = Some(value);
        after.values_len = after
            .values_len
            .checked_add(1)
            .ok_or_else(|| mismatch(attempt))?;
        after.held = None;
        self.emit(
            CalleePhase::PublishValue,
            task,
            after,
            Some(storage_gate(after.storage)),
        )
    }

    fn take_value(
        &mut self,
        task: NextTask,
        phase: CalleePhase,
        value: CalleeValue,
    ) -> Result<(), ExecutionError> {
        let attempt = self.attempt;
        let mut after = self.state;
        after.values_len = after
            .values_len
            .checked_sub(1)
            .ok_or_else(|| mismatch(attempt))?;
        let slot = after
            .values
            .get_mut(usize::from(after.values_len))
            .ok_or_else(|| mismatch(attempt))?;
        require(attempt, || *slot == Some(value))?;
        *slot = None;
        after.storage = after
            .storage
            .checked_sub(self.extra_bytes(value)?)
            .ok_or_else(|| mismatch(attempt))?;
        if phase == CalleePhase::TakeBinaryLeft {
            require(attempt, || after.left_operand.is_none())?;
            after.left_operand = Some(value);
        } else {
            require(attempt, || after.held.is_none())?;
            after.held = Some(value);
        }
        self.emit(phase, task, after, None)
    }

    fn finish_record(
        &mut self,
        task: NextTask,
        record: RecordId,
        fields: [(FieldId, RangeTypeId, i64); 2],
    ) -> Result<CalleeValue, ExecutionError> {
        let attempt = self.attempt;
        self.pop(task)?;
        require(attempt, || self.state.values_len == 2)?;
        let prospective = add(attempt, self.state.storage, self.record_bytes()?)?;
        self.emit(
            CalleePhase::ReserveRecord,
            task,
            self.state,
            Some(storage_gate(prospective)),
        )?;
        let mut after = self.state;
        for (slot, &(_, ty, value)) in after.values.iter_mut().zip(&fields) {
            require(attempt, || *slot == Some(CalleeValue::Range(ty, value)))?;
            *slot = None;
        }
        after.values_len = 0;
        let value = CalleeValue::Record(record, fields);
        after.held = Some(value);
        self.emit(CalleePhase::BuildRecord, task, after, None)?;
        self.publish(task, value)?;
        Ok(value)
    }

    fn finish_return(&mut self, task: NextTask, value: CalleeValue) -> Result<(), ExecutionError> {
        self.pop(task)?;
        self.take_value(task, CalleePhase::TakeReturn, value)?;
        self.publish(task, value)?;
        let mut after = self.state;
        require(self.attempt, || after.frame_count == 2 && task.frame == 1)?;
        // The zero-argument callee owns no slot capacity. Popping its frame
        // retains the global frame Vec capacity and all global Task/value buffers.
        after.frame_count = 1;
        self.emit(CalleePhase::RetireFrame, task, after, None)
    }
}

fn add(attempt: &Attempt<'_>, a: u64, b: u64) -> Result<u64, ExecutionError> {
    a.checked_add(b).ok_or_else(|| mismatch(attempt))
}

fn storage_gate(prospective: u64) -> CalleeGate {
    CalleeGate {
        kind: NextGate::Storage,
        prospective,
    }
}

fn from_follow(
    attempt: &Attempt<'_>,
    last: &FollowRow,
    destination: Option<CommitDestination>,
) -> Result<CalleeState, ExecutionError> {
    let mut queue = [None; 6];
    let mut queue_len = 0_u8;
    for (index, item) in last.queue.iter().enumerate() {
        attempt.work(1)?;
        if let Some(item) = item {
            require(attempt, || usize::from(queue_len) == index)?;
            queue[index] = Some(*item);
            queue_len = queue_len.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        }
    }
    require(attempt, || queue_len == last.queue_capacity)?;
    require(attempt, || {
        last.values_len == 0 && last.values_capacity == 0
    })?;
    require(attempt, || last.value.is_none() && last.frame_count == 2)?;
    if let Some(destination) = destination {
        let commit = queue[1].as_mut().ok_or_else(|| mismatch(attempt))?;
        require(attempt, || commit.kind == NextTaskKind::Commit)?;
        require(attempt, || commit.payload == NextPayload::None)?;
        commit.payload = NextPayload::Commit(destination);
    }
    Ok(CalleeState {
        queue,
        queue_len,
        queue_capacity: last.queue_capacity,
        frame_count: last.frame_count,
        frame_capacity: last.frame_capacity,
        slot_count: last.slot_count,
        slot_capacity: last.slot_capacity,
        statement_cursor: last.statement_cursor,
        values: [None; 2],
        values_len: 0,
        values_capacity: 0,
        held: None,
        left_operand: None,
        steps: last.steps,
        storage: last.storage,
    })
}

fn operation(
    admitted: &AdmittedAttempt<'_, '_>,
    function: FunctionId,
    block: BasicBlockId,
    origin: Span,
    expression: Option<&TypedExpr>,
) -> Result<u32, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let mut function_position = None;
    for (position, &candidate) in contract.functions().iter().enumerate() {
        attempt.work(1)?;
        if candidate == function {
            require(attempt, || function_position.replace(position).is_none())?;
        }
    }
    let position = function_position.ok_or_else(|| mismatch(attempt))?;
    let (role, pointer_ordinal) = if let Some(expression) = expression {
        let mut ordinal = None;
        for &(candidate, index) in contract.expressions() {
            attempt.work(1)?;
            if std::ptr::eq(candidate, expression) {
                require(attempt, || ordinal.replace(index).is_none())?;
            }
        }
        (
            Role::Expression,
            Some(ordinal.ok_or_else(|| mismatch(attempt))?),
        )
    } else {
        (Role::Terminator, None)
    };
    let mut site_ordinal = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function != function {
            continue;
        }
        attempt.work(1)?;
        if site.block != block {
            continue;
        }
        attempt.work(1)?;
        if site.statement != 0 {
            continue;
        }
        attempt.work(1)?;
        if site.role != role {
            continue;
        }
        attempt.work(1)?;
        if site.origin != origin {
            continue;
        }
        if let Some(ordinal) = pointer_ordinal {
            attempt.work(1)?;
            if site.ordinal != ordinal {
                continue;
            }
        }
        require(attempt, || site_ordinal.replace(site.ordinal).is_none())?;
    }
    let ordinal = site_ordinal.ok_or_else(|| mismatch(attempt))?;
    let index = position
        .checked_add(ordinal)
        .and_then(|index| index.checked_add(1))
        .ok_or_else(|| mismatch(attempt))?;
    u32::try_from(index).map_err(|_| mismatch(attempt))
}

struct ReturnOperand<'a> {
    function: FunctionId,
    block: BasicBlockId,
    origin: Span,
    expression: &'a TypedExpr,
    declaration: ValueType,
}

fn return_operand<'a>(
    admitted: &'a AdmittedAttempt<'_, '_>,
    function: FunctionId,
) -> Result<ReturnOperand<'a>, ExecutionError> {
    let attempt = admitted.attempt();
    let executable = admitted.contract().executable;
    let mir = executable.function_with_work(function, || attempt.work(1))?;
    require(attempt, || mir.cleanup.is_none())?;
    require(attempt, || mir.temporaries.is_none())?;
    let block = mir.entry();
    let body = mir.block(block);
    require(attempt, || body.statements().is_empty())?;
    attempt.work(1)?;
    let Terminator::Return { value } = body.terminator() else {
        return Err(mismatch(attempt));
    };
    let origin = executable
        .origin_with_work(function, block, || attempt.work(1))?
        .span;
    attempt.work(1)?;
    let declared = executable
        .program
        .functions()
        .get(function.0)
        .and_then(crate::hir::Function::as_ordinary)
        .ok_or_else(|| mismatch(attempt))?;
    require(attempt, || declared.id == function)?;
    require(attempt, || declared.parameters.is_empty())?;
    let declaration = declared.return_type.ok_or_else(|| mismatch(attempt))?;
    Ok(ReturnOperand {
        function,
        block,
        origin,
        expression: value,
        declaration,
    })
}

fn eval_task(
    admitted: &AdmittedAttempt<'_, '_>,
    owner: &ReturnOperand<'_>,
    expression: &TypedExpr,
    frame: u32,
    depth: u8,
) -> Result<NextTask, ExecutionError> {
    let attempt = admitted.attempt();
    let operation = operation(
        admitted,
        owner.function,
        owner.block,
        expression.span,
        Some(expression),
    )?;
    Ok(NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        kind: NextTaskKind::Eval,
        frame,
        operation,
        nominal_ordinal: None,
        origin: owner.origin,
        expression: Some(expression.span),
        depth,
        payload: NextPayload::None,
    })
}

fn return_task(
    admitted: &AdmittedAttempt<'_, '_>,
    owner: &ReturnOperand<'_>,
    nominal_ordinal: u32,
) -> Result<NextTask, ExecutionError> {
    let attempt = admitted.attempt();
    let operation = operation(admitted, owner.function, owner.block, owner.origin, None)?;
    Ok(NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        kind: NextTaskKind::Return,
        frame: 1,
        operation,
        nominal_ordinal: Some(nominal_ordinal),
        origin: owner.origin,
        expression: None,
        depth: 0,
        payload: NextPayload::None,
    })
}

fn formed_value(
    admitted: &AdmittedAttempt<'_, '_>,
    expression: &TypedExpr,
) -> Result<(RangeTypeId, i64, i64, i64), ExecutionError> {
    let attempt = admitted.attempt();
    attempt.work(1)?;
    let (ExprKind::FormedRangeLiteral(value), ExprType::Range(ty)) =
        (&expression.kind, expression.ty)
    else {
        return Err(mismatch(attempt));
    };
    let range = admitted
        .contract()
        .executable
        .program
        .ranges()
        .get(ty.0)
        .ok_or_else(|| mismatch(attempt))?;
    require(attempt, || range.id == ty)?;
    require(attempt, || range.min <= *value)?;
    require(attempt, || *value <= range.max)?;
    Ok((ty, *value, range.min, range.max))
}

fn written_fields<'a>(
    admitted: &AdmittedAttempt<'_, '_>,
    owner: &ReturnOperand<'a>,
) -> Result<(RecordId, [&'a RecordFieldInit; 2]), ExecutionError> {
    let attempt = admitted.attempt();
    let executable = admitted.contract().executable;
    attempt.work(1)?;
    let expression = owner.expression;
    let ExprKind::RecordConstruct { record, fields } = &expression.kind else {
        return Err(mismatch(attempt));
    };
    let [first, second] = fields.as_slice() else {
        return Err(mismatch(attempt));
    };
    require(attempt, || owner.declaration == ValueType::Record(*record))?;
    require(attempt, || expression.ty == ExprType::Record(*record))?;
    for leaf in &executable.program.resources.leaves {
        require(attempt, || leaf.record != *record)?;
    }
    require(attempt, || {
        executable
            .cleanup_plans
            .get(record.0)
            .map_or(true, Option::is_none)
    })?;
    let declaration = executable
        .program
        .records()
        .get(record.0)
        .ok_or_else(|| mismatch(attempt))?;
    require(attempt, || declaration.id == *record)?;
    require(attempt, || first.field != second.field)?;
    let [a, b] = declaration.fields.as_slice() else {
        return Err(mismatch(attempt));
    };
    require(attempt, || {
        (*a, *b) == (first.field, second.field) || (*b, *a) == (first.field, second.field)
    })?;
    Ok((*record, [first, second]))
}

fn seed(
    admitted: &AdmittedAttempt<'_, '_>,
    builder: &mut Builder<'_, '_>,
    callee: &ReturnOperand<'_>,
    operand: NextTask,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let (record, [first, second]) = written_fields(admitted, callee)?;
    let mut field_values = [(first.field, RangeTypeId(0), 0); 2];
    let mut field_tasks = [operand; 2];
    for (index, field) in [first, second].iter().enumerate() {
        let (ty, value, _, _) = formed_value(admitted, &field.value)?;
        let declaration = admitted
            .contract()
            .executable
            .program
            .fields()
            .get(field.field.0)
            .ok_or_else(|| mismatch(attempt))?;
        require(attempt, || declaration.id == field.field)?;
        require(attempt, || declaration.record == record)?;
        require(attempt, || declaration.ty == ValueType::Range(ty))?;
        field_values[index] = (field.field, ty, value);
        field_tasks[index] = eval_task(admitted, callee, &field.value, 1, 2)?;
    }
    let record_task = NextTask {
        kind: NextTaskKind::Record,
        depth: 0,
        payload: NextPayload::Record {
            record,
            fields: [first.field, second.field],
        },
        ..operand
    };
    builder.eval(operand)?;
    builder.queue(operand, record_task, CalleePhase::QueueRecord)?;
    for field_task in field_tasks.iter().rev() {
        builder.queue(operand, *field_task, CalleePhase::QueueOperand)?;
    }
    for (field_task, (_, ty, value)) in field_tasks.into_iter().zip(field_values) {
        builder.eval(field_task)?;
        builder.publish(field_task, CalleeValue::Range(ty, value))?;
    }
    let record = builder.finish_record(record_task, record, field_values)?;
    builder.finish_return(return_task(admitted, callee, 4)?, record)
}

fn wide(
    admitted: &AdmittedAttempt<'_, '_>,
    builder: &mut Builder<'_, '_>,
    callee: &ReturnOperand<'_>,
    operand: NextTask,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let (ty, value, min, max) = formed_value(admitted, callee.expression)?;
    require(attempt, || callee.declaration == ValueType::Range(ty))?;
    let root = return_operand(admitted, attempt.root())?;
    require(attempt, || root.declaration == ValueType::Range(ty))?;
    require(attempt, || root.expression.ty == ExprType::Range(ty))?;
    attempt.work(1)?;
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &root.expression.kind
    else {
        return Err(mismatch(attempt));
    };
    require(attempt, || {
        matches!(&left.kind, ExprKind::Call {function,arguments}
            if *function == callee.function && arguments.is_empty())
            && left.ty == ExprType::Range(ty)
    })?;
    attempt.work(1)?;
    let (ExprKind::IntegerLiteral(right_value), ExprType::IntegerLiteral) = (&right.kind, right.ty)
    else {
        return Err(mismatch(attempt));
    };
    let right_task = eval_task(admitted, &root, right, 0, 2)?;
    let binary = NextTask {
        kind: NextTaskKind::Binary,
        nominal_ordinal: Some(2),
        depth: 0,
        payload: NextPayload::Binary {
            op: BinaryOp::Subtract,
            ty: root.expression.ty,
        },
        ..eval_task(admitted, &root, root.expression, 0, 1)?
    };
    let formed = CalleeValue::Range(ty, value);
    builder.eval(operand)?;
    builder.publish(operand, formed)?;
    builder.finish_return(return_task(admitted, callee, 5)?, formed)?;
    builder.eval(right_task)?;
    let raw = CalleeValue::Raw(*right_value);
    builder.publish(right_task, raw)?;
    builder.pop(binary)?;
    builder.take_value(binary, CalleePhase::TakeBinaryRight, raw)?;
    builder.take_value(binary, CalleePhase::TakeBinaryLeft, formed)?;
    let computed = i128::from(value) - i128::from(*right_value);
    require(attempt, || {
        computed < i128::from(min) || computed > i128::from(max)
    })?;
    let mut after = builder.state;
    after.held = None;
    after.left_operand = None;
    builder.emit(
        CalleePhase::WideTrap {
            ty,
            min,
            max,
            computed,
        },
        binary,
        after,
        None,
    )
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    follow: &FollowPrefix,
    commit_destination: Option<CommitDestination>,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<CalleePrefix, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    if follow.request_id != attempt.request_identity()
        || follow.attempt_id != attempt.identity()
        || follow.root != attempt.root()
        || follow.executable != contract.executable as *const CheckedExecutable
        || contract.entry() != attempt.root()
    {
        return Err(ExecutionError::integrity(
            "N1 foreign callee machine-task segment",
        ));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(contract.executable)?;
    attempt.work(1)?;
    let (callee, rows) = match attempt.root().0 {
        2 | 3 if commit_destination.is_some() => (FunctionId(0), 22),
        6 if commit_destination.is_none() => (FunctionId(5), 16),
        _ => return Err(mismatch(attempt)),
    };
    let last = follow.rows.last().ok_or_else(|| mismatch(attempt))?;
    require(attempt, || last.phase == FollowPhase::QueueOperandEval)?;
    let state = from_follow(attempt, last, commit_destination)?;
    let schedule = contract.schedule();
    let amount = |bytes| u64::try_from(bytes).map_err(|_| mismatch(attempt));
    let mut builder = Builder {
        attempt,
        rows: Vec::new(),
        state,
        task_bytes: amount(schedule.machine[1])?,
        value_bytes: amount(schedule.machine[2])?,
        field_bytes: amount(schedule.machine[5])?,
        fuel: contract.schema().fuel_unit(),
    };
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut builder.rows, rows, cleanup)?;
    let body = return_operand(admitted, callee)?;
    let operand = eval_task(admitted, &body, body.expression, 1, 1)?;
    if attempt.root().0 == 6 {
        wide(admitted, &mut builder, &body, operand)?;
    } else {
        seed(admitted, &mut builder, &body, operand)?;
    }
    require(attempt, || builder.rows.len() == rows)?;
    Ok(CalleePrefix {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: contract.executable,
        rows: builder.rows,
    })
}
