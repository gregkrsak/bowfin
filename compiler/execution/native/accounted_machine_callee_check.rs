//! Independent checks for the first callee's operand, publication, and exit.

use super::super::contract::{Contract, Role};
use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{
    CalleeGate, CalleePhase, CalleePrefix, CalleeRow, CalleeState, CalleeValue,
};
use super::accounted_machine_commit_check::{self, CommitDestination};
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FieldId, FunctionId, RangeTypeId, TypedExpr, ValueType};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, MirFunction, Statement, Terminator};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original callee machine-task segment")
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

#[derive(Clone, Copy)]
struct SourceLocation {
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
}

struct Source<'a, 's> {
    contract: &'s Contract<'a>,
    attempt: &'s Attempt<'a>,
}

impl<'a> Source<'a, '_> {
    fn mir(&self, id: FunctionId) -> Result<&'a MirFunction, ExecutionError> {
        let executable = self.contract.executable;
        let function = executable.function_with_work(id, || self.attempt.work(1))?;
        equal(self.attempt, function.cleanup.is_none(), true)?;
        equal(self.attempt, function.temporaries.is_none(), true)?;
        for operation in &executable.program.resources.operations {
            self.attempt.work(1)?;
            if operation.function == id {
                return Err(mismatch());
            }
        }
        Ok(function)
    }

    fn declared(&self, id: FunctionId) -> Result<Option<ValueType>, ExecutionError> {
        self.attempt.work(1)?;
        let function = self
            .contract
            .executable
            .program
            .functions()
            .get(id.0)
            .ok_or_else(mismatch)?;
        equal(self.attempt, function.id(), id)?;
        self.attempt.work(1)?;
        let ordinary = function.as_ordinary().ok_or_else(mismatch)?;
        equal(self.attempt, ordinary.parameters.is_empty(), true)?;
        Ok(ordinary.return_type)
    }

    fn operation(&self, ordinal: usize, function: FunctionId) -> Result<u32, ExecutionError> {
        let mut position = None;
        for (i, candidate) in self.contract.functions().iter().enumerate() {
            self.attempt.work(1)?;
            if *candidate == function {
                equal(self.attempt, position.replace(i), None)?;
            }
        }
        ordinal
            .checked_add(position.ok_or_else(mismatch)?)
            .and_then(|index| index.checked_add(1))
            .and_then(|index| u32::try_from(index).ok())
            .ok_or_else(mismatch)
    }

    fn site(
        &self,
        location: SourceLocation,
        role: Role,
        origin: Span,
    ) -> Result<u32, ExecutionError> {
        let mut ordinal = None;
        for site in self.contract.sites() {
            self.attempt.work(1)?;
            if (site.function, site.block, site.statement, site.role)
                == (location.function, location.block, location.statement, role)
            {
                equal(self.attempt, site.origin, origin)?;
                equal(self.attempt, ordinal.replace(site.ordinal), None)?;
            }
        }
        self.operation(ordinal.ok_or_else(mismatch)?, location.function)
    }

    fn expression(
        &self,
        location: SourceLocation,
        expression: &TypedExpr,
    ) -> Result<u32, ExecutionError> {
        let mut found = None;
        for (candidate, ordinal) in self.contract.expressions() {
            self.attempt.work(1)?;
            if std::ptr::eq(*candidate, expression) {
                equal(self.attempt, found.replace(*ordinal), None)?;
            }
        }
        let ordinal = found.ok_or_else(mismatch)?;
        self.attempt.work(1)?;
        let site = self.contract.sites().get(ordinal).ok_or_else(mismatch)?;
        equal(
            self.attempt,
            (
                site.ordinal,
                site.function,
                site.block,
                site.statement,
                site.role,
                site.origin,
            ),
            (
                ordinal,
                location.function,
                location.block,
                location.statement,
                Role::Expression,
                expression.span,
            ),
        )?;
        self.operation(ordinal, location.function)
    }

    fn bounds(&self, id: RangeTypeId) -> Result<(i64, i64), ExecutionError> {
        self.attempt.work(1)?;
        let range = self
            .contract
            .executable
            .program
            .ranges()
            .get(id.0)
            .ok_or_else(mismatch)?;
        equal(self.attempt, range.id, id)?;
        Ok((range.min, range.max))
    }

    fn formed(&self, expression: &TypedExpr) -> Result<(RangeTypeId, i64), ExecutionError> {
        self.attempt.work(1)?;
        let (ExprKind::FormedRangeLiteral(value), ExprType::Range(ty)) =
            (&expression.kind, expression.ty)
        else {
            return Err(mismatch());
        };
        let (min, max) = self.bounds(ty)?;
        equal(self.attempt, (min..=max).contains(value), true)?;
        Ok((ty, *value))
    }

    fn task(
        &self,
        (kind, frame): (NextTaskKind, u32),
        (operation, nominal_ordinal): (u32, Option<u32>),
        origin: Span,
        (expression, depth): (Option<Span>, u8),
        payload: NextPayload,
    ) -> NextTask {
        NextTask {
            request_id: self.attempt.request_identity(),
            attempt_id: self.attempt.identity(),
            root: self.attempt.root(),
            kind,
            frame,
            operation,
            nominal_ordinal,
            origin,
            expression,
            depth,
            payload,
        }
    }

    fn operand(
        &self,
        location: SourceLocation,
        frame: u32,
        origin: Span,
        value: &TypedExpr,
        depth: u8,
    ) -> Result<NextTask, ExecutionError> {
        Ok(self.task(
            (NextTaskKind::Eval, frame),
            (self.expression(location, value)?, None),
            origin,
            (Some(value.span), depth),
            NextPayload::None,
        ))
    }
}

struct Expected<'a, 's> {
    source: Source<'a, 's>,
    rows: &'s [CalleeRow],
    cursor: usize,
    state: CalleeState,
    /// The five charged machine units in the order used by `storage`.
    units: [u64; 5],
}

impl Expected<'_, '_> {
    fn record_bytes(&self) -> Result<u64, ExecutionError> {
        self.units[4].checked_mul(2).ok_or_else(mismatch)
    }

    fn storage(&self, state: &CalleeState) -> Result<u64, ExecutionError> {
        let mut bytes = 0_u64;
        for (capacity, unit) in [
            state.frame_capacity,
            state.queue_capacity,
            state.values_capacity,
            state.slot_capacity,
        ]
        .into_iter()
        .zip(self.units)
        {
            self.source.attempt.work(1)?;
            bytes = bytes
                .checked_add(u64::from(capacity).checked_mul(unit).ok_or_else(mismatch)?)
                .ok_or_else(mismatch)?;
        }
        for value in state.values {
            self.source.attempt.work(1)?;
            if matches!(value, Some(CalleeValue::Record(..))) {
                bytes = bytes
                    .checked_add(self.record_bytes()?)
                    .ok_or_else(mismatch)?;
            }
        }
        Ok(bytes)
    }

    fn compare_state(
        &self,
        actual: &CalleeState,
        expected: &CalleeState,
    ) -> Result<(), ExecutionError> {
        let attempt = self.source.attempt;
        for (actual, expected) in actual.queue.iter().zip(expected.queue.iter()) {
            equal(attempt, actual, expected)?;
        }
        for (actual, expected) in actual.values.iter().zip(expected.values.iter()) {
            equal(attempt, actual, expected)?;
        }
        equal(attempt, actual.queue_len, expected.queue_len)?;
        equal(attempt, actual.queue_capacity, expected.queue_capacity)?;
        equal(attempt, actual.frame_count, expected.frame_count)?;
        equal(attempt, actual.frame_capacity, expected.frame_capacity)?;
        equal(attempt, actual.slot_count, expected.slot_count)?;
        equal(attempt, actual.slot_capacity, expected.slot_capacity)?;
        equal(attempt, actual.statement_cursor, expected.statement_cursor)?;
        equal(attempt, actual.values_len, expected.values_len)?;
        equal(attempt, actual.values_capacity, expected.values_capacity)?;
        equal(attempt, actual.held, expected.held)?;
        equal(attempt, actual.left_operand, expected.left_operand)?;
        equal(attempt, actual.steps, expected.steps)?;
        equal(attempt, actual.storage, expected.storage)
    }

    fn compare(
        &mut self,
        task: NextTask,
        phase: CalleePhase,
        mut next: CalleeState,
        gate: Option<CalleeGate>,
    ) -> Result<(), ExecutionError> {
        let attempt = self.source.attempt;
        attempt.work(1)?;
        let row = self.rows.get(self.cursor).ok_or_else(mismatch)?;
        next.storage = self.storage(&next)?;
        equal(attempt, row.task, task)?;
        equal(attempt, row.phase, phase)?;
        equal(attempt, row.gate, gate)?;
        self.compare_state(&row.before, &self.state)?;
        self.compare_state(&row.after, &next)?;
        self.state = next;
        self.cursor = self.cursor.checked_add(1).ok_or_else(mismatch)?;
        Ok(())
    }

    fn pop(&mut self) -> Result<NextTask, ExecutionError> {
        let mut next = self.state;
        next.queue_len = next.queue_len.checked_sub(1).ok_or_else(mismatch)?;
        let task = next
            .queue
            .get_mut(usize::from(next.queue_len))
            .and_then(Option::take)
            .ok_or_else(mismatch)?;
        self.compare(task, CalleePhase::PopTask, next, None)?;
        Ok(task)
    }

    fn eval(&mut self) -> Result<NextTask, ExecutionError> {
        let task = self.pop()?;
        equal(self.source.attempt, task.kind, NextTaskKind::Eval)?;
        let mut next = self.state;
        next.steps = next
            .steps
            .checked_add(self.source.contract.schema().fuel_unit())
            .ok_or_else(mismatch)?;
        let fuel = CalleeGate {
            kind: NextGate::Fuel,
            prospective: next.steps,
        };
        self.compare(task, CalleePhase::Fuel, next, Some(fuel))?;
        let depth = CalleeGate {
            kind: NextGate::ExpressionDepth,
            prospective: u64::from(task.depth),
        };
        self.compare(task, CalleePhase::Depth, next, Some(depth))?;
        Ok(task)
    }

    fn enqueue(
        &mut self,
        current: NextTask,
        task: NextTask,
        phase: CalleePhase,
    ) -> Result<(), ExecutionError> {
        let mut next = self.state;
        let slot = next
            .queue
            .get_mut(usize::from(next.queue_len))
            .ok_or_else(mismatch)?;
        equal(self.source.attempt, slot.replace(task), None)?;
        next.queue_len = next.queue_len.checked_add(1).ok_or_else(mismatch)?;
        next.queue_capacity = next.queue_capacity.max(next.queue_len);
        let gate = if next.queue_capacity == self.state.queue_capacity {
            None
        } else {
            Some(CalleeGate {
                kind: NextGate::Storage,
                prospective: self.storage(&next)?,
            })
        };
        self.compare(current, phase, next, gate)
    }

    fn publish(&mut self, task: NextTask, value: CalleeValue) -> Result<(), ExecutionError> {
        let mut next = self.state;
        if let Some(held) = next.held.take() {
            equal(self.source.attempt, held, value)?;
        }
        let slot = next
            .values
            .get_mut(usize::from(next.values_len))
            .ok_or_else(mismatch)?;
        equal(self.source.attempt, slot.replace(value), None)?;
        next.values_len = next.values_len.checked_add(1).ok_or_else(mismatch)?;
        next.values_capacity = next.values_capacity.max(next.values_len);
        let gate = CalleeGate {
            kind: NextGate::Storage,
            prospective: self.storage(&next)?,
        };
        self.compare(task, CalleePhase::PublishValue, next, Some(gate))
    }

    fn take(
        &mut self,
        task: NextTask,
        phase: CalleePhase,
        second: bool,
    ) -> Result<CalleeValue, ExecutionError> {
        let mut next = self.state;
        next.values_len = next.values_len.checked_sub(1).ok_or_else(mismatch)?;
        let value = next
            .values
            .get_mut(usize::from(next.values_len))
            .and_then(Option::take)
            .ok_or_else(mismatch)?;
        let target = if second {
            &mut next.left_operand
        } else {
            &mut next.held
        };
        equal(self.source.attempt, target.replace(value), None)?;
        self.compare(task, phase, next, None)?;
        Ok(value)
    }

    fn return_to_caller(&mut self, value: CalleeValue) -> Result<(), ExecutionError> {
        let task = self.pop()?;
        equal(
            self.source.attempt,
            (task.kind, task.frame),
            (NextTaskKind::Return, 1),
        )?;
        let actual = self.take(task, CalleePhase::TakeReturn, false)?;
        equal(self.source.attempt, actual, value)?;
        self.publish(task, value)?;
        let mut next = self.state;
        next.frame_count = next.frame_count.checked_sub(1).ok_or_else(mismatch)?;
        self.compare(task, CalleePhase::RetireFrame, next, None)
    }
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &CalleePrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    if proposal.request_id != attempt.request_identity()
        || proposal.attempt_id != attempt.identity()
        || proposal.root != attempt.root()
        || proposal.executable != contract.executable as *const CheckedExecutable
        || contract.entry() != attempt.root()
    {
        return Err(ExecutionError::integrity(
            "N1 foreign callee machine-task segment",
        ));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(contract.executable)?;
    validate_inner(admitted, &proposal.rows).map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    rows: &[CalleeRow],
) -> Result<(), ExecutionError> {
    let source = Source {
        contract: admitted.contract(),
        attempt: admitted.attempt(),
    };
    let attempt = source.attempt;
    let root = attempt.root();
    let root_mir = source.mir(root)?;
    let root_block = root_mir.entry();
    let root_entry = root_mir.block(root_block);
    let root_location = SourceLocation {
        function: root,
        block: root_block,
        statement: 0,
    };
    attempt.work(1)?;
    let (call, branch) = match root.0 {
        2 | 3 => {
            let Some(Statement::Let { initializer, .. }) = root_entry.statements().first() else {
                return Err(mismatch());
            };
            let destination = accounted_machine_commit_check::derive(admitted)?;
            (initializer, Caller::Seed(destination))
        }
        6 => {
            equal(attempt, root_entry.statements().is_empty(), true)?;
            let Terminator::Return { value } = root_entry.terminator() else {
                return Err(mismatch());
            };
            let ExprKind::Binary {
                op: BinaryOp::Subtract,
                left,
                right,
            } = &value.kind
            else {
                return Err(mismatch());
            };
            let origin = source
                .contract
                .executable
                .origin_with_work(root, root_block, || attempt.work(1))?
                .span;
            (
                left.as_ref(),
                Caller::Wide {
                    value,
                    right,
                    origin,
                },
            )
        }
        _ => return Err(mismatch()),
    };
    attempt.work(1)?;
    let ExprKind::Call {
        function: callee,
        arguments,
    } = &call.kind
    else {
        return Err(mismatch());
    };
    equal(attempt, arguments.is_empty(), true)?;
    let callee_mir = source.mir(*callee)?;
    equal(attempt, callee_mir.blocks().len(), 1)?;
    let block = callee_mir.entry();
    let body = callee_mir.block(block);
    equal(attempt, body.statements().is_empty(), true)?;
    attempt.work(1)?;
    let Terminator::Return { value } = body.terminator() else {
        return Err(mismatch());
    };
    equal(attempt, call.ty, value.ty)?;
    let origin = source
        .contract
        .executable
        .origin_with_work(*callee, block, || attempt.work(1))?
        .span;
    let location = SourceLocation {
        function: *callee,
        block,
        statement: 0,
    };
    let ret = source.site(location, Role::Terminator, origin)?;
    let operand = source.operand(location, 1, origin, value, 1)?;
    let (mut state, ordinal, initial_steps) = match branch {
        Caller::Seed(destination) => {
            let origin = destination.origin.span;
            let operation = source.site(root_location, Role::Statement, origin)?;
            let mut state = initial_state(4, 1);
            state.queue[0] = Some(source.task(
                (NextTaskKind::Drive, 0),
                (operation, Some(1)),
                origin,
                (None, 0),
                NextPayload::None,
            ));
            state.queue[1] = Some(source.task(
                (NextTaskKind::Commit, 0),
                (operation, Some(1)),
                origin,
                (None, 0),
                NextPayload::Commit(destination),
            ));
            (state, 4, 5)
        }
        Caller::Wide {
            value,
            right,
            origin,
        } => {
            let root_return = source.site(root_location, Role::Terminator, origin)?;
            let binary = source.expression(root_location, value)?;
            let mut state = initial_state(5, 0);
            state.queue[0] = Some(source.task(
                (NextTaskKind::Return, 0),
                (root_return, Some(1)),
                origin,
                (None, 0),
                NextPayload::None,
            ));
            state.queue[1] = Some(source.task(
                (NextTaskKind::Binary, 0),
                (binary, Some(2)),
                origin,
                (Some(value.span), 0),
                NextPayload::Binary {
                    op: BinaryOp::Subtract,
                    ty: value.ty,
                },
            ));
            state.queue[2] = Some(source.operand(root_location, 0, origin, right, 2)?);
            (state, 5, 6)
        }
    };
    let len = usize::from(state.queue_len);
    state.queue[len - 2] = Some(source.task(
        (NextTaskKind::Return, 1),
        (ret, Some(ordinal)),
        origin,
        (None, 0),
        NextPayload::None,
    ));
    state.queue[len - 1] = Some(operand);
    state.steps = source
        .contract
        .schema()
        .fuel_unit()
        .checked_mul(initial_steps)
        .ok_or_else(mismatch)?;
    let mut units = [0_u64; 5];
    let machine = source.contract.schedule().machine;
    for (unit, index) in units.iter_mut().zip([0, 1, 2, 3, 5]) {
        attempt.work(1)?;
        *unit = u64::try_from(machine[index]).map_err(|_| mismatch())?;
        equal(attempt, *unit > 0, true)?;
    }
    let mut check = Expected {
        source,
        rows,
        cursor: 0,
        state,
        units,
    };
    check.state.storage = check.storage(&state)?;
    match branch {
        Caller::Seed(_) => validate_seed(&mut check, location, origin, value)?,
        Caller::Wide {
            value: binary,
            right,
            ..
        } => validate_wide(&mut check, *callee, value, binary, right)?,
    }
    equal(attempt, check.cursor, rows.len())
}

#[derive(Clone, Copy)]
enum Caller<'a> {
    Seed(CommitDestination),
    Wide {
        value: &'a TypedExpr,
        right: &'a TypedExpr,
        origin: Span,
    },
}

fn initial_state(queue_capacity: u8, slot_capacity: u8) -> CalleeState {
    CalleeState {
        queue: [None; 6],
        queue_len: queue_capacity,
        queue_capacity,
        frame_count: 2,
        frame_capacity: 2,
        slot_count: slot_capacity,
        slot_capacity,
        statement_cursor: slot_capacity,
        values: [None; 2],
        values_len: 0,
        values_capacity: 0,
        held: None,
        left_operand: None,
        steps: 0,
        storage: 0,
    }
}

fn validate_seed(
    check: &mut Expected<'_, '_>,
    location: SourceLocation,
    origin: Span,
    value: &TypedExpr,
) -> Result<(), ExecutionError> {
    let source = &check.source;
    let attempt = source.attempt;
    attempt.work(1)?;
    let ExprKind::RecordConstruct { record, fields } = &value.kind else {
        return Err(mismatch());
    };
    equal(attempt, value.ty, ExprType::Record(*record))?;
    equal(
        attempt,
        source.declared(location.function)?,
        Some(ValueType::Record(*record)),
    )?;
    let executable = source.contract.executable;
    attempt.work(1)?;
    let declaration = executable
        .program
        .records()
        .get(record.0)
        .ok_or_else(mismatch)?;
    equal(attempt, declaration.id, *record)?;
    equal(attempt, (declaration.fields.len(), fields.len()), (2, 2))?;
    for leaf in &executable.program.resources.leaves {
        attempt.work(1)?;
        if leaf.record == *record {
            return Err(mismatch());
        }
    }
    equal(
        attempt,
        executable
            .cleanup_plans
            .get(record.0)
            .is_some_and(Option::is_some),
        false,
    )?;
    let mut built = [(FieldId(0), RangeTypeId(0), 0); 2];
    let mut operands = [None; 2];
    for (index, field) in fields.iter().enumerate() {
        attempt.work(1)?;
        let declared = executable
            .program
            .fields()
            .get(field.field.0)
            .ok_or_else(mismatch)?;
        let (ty, number) = source.formed(&field.value)?;
        equal(
            attempt,
            (declared.id, declared.record, declared.ty),
            (field.field, *record, ValueType::Range(ty)),
        )?;
        let mut found = false;
        for declared in &declaration.fields {
            attempt.work(1)?;
            if *declared == field.field {
                equal(attempt, found, false)?;
                found = true;
            }
        }
        equal(attempt, found, true)?;
        built[index] = (field.field, ty, number);
        operands[index] = Some(source.operand(location, 1, origin, &field.value, 2)?);
    }
    equal(attempt, built[0].0 != built[1].0, true)?;
    let body_op = source.expression(location, value)?;
    let record_task = source.task(
        (NextTaskKind::Record, 1),
        (body_op, None),
        origin,
        (Some(value.span), 0),
        NextPayload::Record {
            record: *record,
            fields: [built[0].0, built[1].0],
        },
    );
    let task = check.eval()?;
    check.enqueue(task, record_task, CalleePhase::QueueRecord)?;
    for child in operands.into_iter().rev() {
        check.enqueue(task, child.ok_or_else(mismatch)?, CalleePhase::QueueOperand)?;
    }
    for (_, ty, number) in built {
        let field = check.eval()?;
        check.publish(field, CalleeValue::Range(ty, number))?;
    }
    let task = check.pop()?;
    equal(attempt, task, record_task)?;
    let gate = CalleeGate {
        kind: NextGate::Storage,
        prospective: check
            .state
            .storage
            .checked_add(check.record_bytes()?)
            .ok_or_else(mismatch)?,
    };
    check.compare(task, CalleePhase::ReserveRecord, check.state, Some(gate))?;
    let record_value = CalleeValue::Record(*record, built);
    let mut next = check.state;
    next.values = [None; 2];
    next.values_len = 0;
    next.held = Some(record_value);
    check.compare(task, CalleePhase::BuildRecord, next, None)?;
    check.publish(task, record_value)?;
    check.return_to_caller(record_value)
}

fn validate_wide(
    check: &mut Expected<'_, '_>,
    callee: FunctionId,
    left: &TypedExpr,
    binary: &TypedExpr,
    right: &TypedExpr,
) -> Result<(), ExecutionError> {
    let source = &check.source;
    let attempt = source.attempt;
    let (ty, left) = source.formed(left)?;
    equal(
        attempt,
        source.declared(callee)?,
        Some(ValueType::Range(ty)),
    )?;
    equal(attempt, binary.ty, ExprType::Range(ty))?;
    equal(
        attempt,
        source.declared(attempt.root())?,
        Some(ValueType::Range(ty)),
    )?;
    attempt.work(1)?;
    let (ExprKind::IntegerLiteral(right), ExprType::IntegerLiteral) = (&right.kind, right.ty)
    else {
        return Err(mismatch());
    };
    let (min, max) = source.bounds(ty)?;
    let computed = i128::from(left)
        .checked_sub(i128::from(*right))
        .ok_or_else(mismatch)?;
    equal(
        attempt,
        (i128::from(min)..=i128::from(max)).contains(&computed),
        false,
    )?;
    let left = CalleeValue::Range(ty, left);
    let right = CalleeValue::Raw(*right);
    let task = check.eval()?;
    check.publish(task, left)?;
    check.return_to_caller(left)?;
    let task = check.eval()?;
    check.publish(task, right)?;
    let task = check.pop()?;
    equal(attempt, task.kind, NextTaskKind::Binary)?;
    let actual_right = check.take(task, CalleePhase::TakeBinaryRight, false)?;
    let actual_left = check.take(task, CalleePhase::TakeBinaryLeft, true)?;
    equal(attempt, (actual_left, actual_right), (left, right))?;
    let mut next = check.state;
    next.held = None;
    next.left_operand = None;
    check.compare(
        task,
        CalleePhase::WideTrap {
            ty,
            min,
            max,
            computed,
        },
        next,
        None,
    )
}
