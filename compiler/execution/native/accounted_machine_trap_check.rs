//! Validate the trap Machine continuation against original MIR and Contract.
//!
//! The checker reconstructs operation identities from the original expression
//! sites and verifies each incoming row against its own queue and custody state.

use super::super::contract::Role;
use super::super::ExecutionError;
use super::accounted_machine_callee::{CalleeGate, CalleeValue};
use super::accounted_machine_commit::{CommitPhase, CommitRow};
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::accounted_machine_step_entry::StepFrame;
use super::accounted_machine_trap::{TrapPhase, TrapRow, TrapState, TrapTail};
use super::admit::AdmittedAttempt;
use super::fixture::Attempt;
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FunctionId, ParameterType, TypedExpr, ValueType};
use crate::mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original trap Machine tail")
}

fn require(attempt: &Attempt<'_>, predicate: bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if predicate {
        Ok(())
    } else {
        Err(mismatch())
    }
}

#[derive(Clone, Copy)]
struct Owner {
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
    origin: Origin,
    frame: u32,
}

impl Owner {
    fn task(
        self,
        admitted: &AdmittedAttempt<'_, '_>,
        ordinal: u32,
        role: Option<Role>,
        operand: Option<(&TypedExpr, u8)>,
    ) -> Result<NextTask, ExecutionError> {
        let attempt = admitted.attempt();
        let contract = admitted.contract();
        let mut position = None;
        for (index, &function) in contract.functions().iter().enumerate() {
            attempt.work(1)?;
            if function == self.function {
                require(attempt, position.replace(index).is_none())?;
            }
        }

        let mut expression_site = None;
        if let Some((expression, _)) = operand {
            for &(candidate, index) in contract.expressions() {
                attempt.work(1)?;
                if std::ptr::eq(candidate, expression) {
                    require(attempt, expression_site.replace(index).is_none())?;
                }
            }
            require(attempt, expression_site.is_some())?;
        }
        let span = operand.map_or(self.origin.span, |(expression, _)| expression.span);
        let mut site = None;
        for row in contract.sites() {
            attempt.work(1)?;
            if row.function != self.function {
                continue;
            }
            match role {
                None => {
                    if site.is_none() {
                        site = Some(row.ordinal);
                    }
                }
                Some(role)
                    if row.block == self.block
                        && row.statement == self.statement
                        && row.role == role
                        && row.origin == span
                        && expression_site.map_or(true, |index| row.ordinal == index) =>
                {
                    require(attempt, site.replace(row.ordinal).is_none())?;
                }
                _ => {}
            }
        }
        let entry_bias = usize::from(role.is_some());
        let operation = site
            .ok_or_else(mismatch)?
            .checked_add(position.ok_or_else(mismatch)?)
            .and_then(|id| id.checked_add(entry_bias))
            .and_then(|id| u32::try_from(id).ok())
            .ok_or_else(mismatch)?;
        Ok(NextTask {
            request_id: attempt.request_identity(),
            attempt_id: attempt.identity(),
            root: attempt.root(),
            frame: self.frame,
            kind: if operand.is_some() {
                NextTaskKind::Eval
            } else {
                NextTaskKind::Drive
            },
            operation,
            nominal_ordinal: Some(ordinal),
            origin: self.origin.span,
            expression: operand.map(|(expression, _)| expression.span),
            depth: operand.map_or(0, |(_, depth)| depth),
            payload: NextPayload::None,
        })
    }
}

struct Check<'a, 'r> {
    attempt: &'a Attempt<'r>,
    rows: std::slice::Iter<'a, TrapRow>,
    state: TrapState,
    origin: Origin,
    fuel: u64,
}

impl Check<'_, '_> {
    fn row(
        &mut self,
        phase: TrapPhase,
        task: NextTask,
        after: TrapState,
        gate: Option<CalleeGate>,
    ) -> Result<(), ExecutionError> {
        self.attempt.work(1)?;
        let row = self.rows.next().ok_or_else(mismatch)?;
        require(
            self.attempt,
            row.phase == phase
                && row.task == task
                && row.origin == self.origin
                && row.before == self.state
                && row.after == after
                && row.gate == gate,
        )?;
        self.state = after;
        Ok(())
    }

    fn push(&mut self, owner: NextTask, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let queue_index = usize::from(after.machine.queue_len);
        // The six cells required by the seed prefix are retained. This
        // continuation must fit them without creating a queue-growth cut.
        require(
            self.attempt,
            after.machine.queue_len < after.machine.queue_capacity
                && after.machine.queue.get(queue_index) == Some(&None),
        )?;
        after.machine.queue[queue_index] = Some(task);
        after.machine.queue_len += 1;
        self.row(TrapPhase::QueueTask, owner, after, None)
    }

    fn pop(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let top = after
            .machine
            .queue_len
            .checked_sub(1)
            .ok_or_else(mismatch)?;
        let queued = after
            .machine
            .queue
            .get_mut(usize::from(top))
            .ok_or_else(mismatch)?;
        require(self.attempt, queued.take() == Some(task))?;
        after.machine.queue_len = top;
        self.row(TrapPhase::PopTask, task, after, None)
    }

    fn cut(
        &mut self,
        phase: TrapPhase,
        task: NextTask,
        kind: NextGate,
        prospective: u64,
        after: TrapState,
    ) -> Result<(), ExecutionError> {
        self.row(phase, task, after, Some(CalleeGate { kind, prospective }))
    }

    fn fuel(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        require(
            self.attempt,
            task.nominal_ordinal.map(u64::from) == Some(after.machine.steps),
        )?;
        after.machine.steps = after
            .machine
            .steps
            .checked_add(self.fuel)
            .ok_or_else(mismatch)?;
        self.cut(
            TrapPhase::Fuel,
            task,
            NextGate::Fuel,
            after.machine.steps,
            after,
        )
    }

    fn eval(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        self.pop(task)?;
        self.fuel(task)?;
        self.cut(
            TrapPhase::ExpressionDepth,
            task,
            NextGate::ExpressionDepth,
            u64::from(task.depth),
            self.state,
        )
    }

    fn publication(&mut self, eval: NextTask, value: CalleeValue) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.machine;
        let position = usize::from(machine.values_len);
        require(
            self.attempt,
            machine.values_len < machine.values_capacity
                && machine.values.get(position) == Some(&None),
        )?;
        machine.values[position] = Some(value);
        machine.values_len += 1;
        self.cut(
            TrapPhase::PublishValue,
            eval,
            NextGate::Storage,
            machine.storage,
            after,
        )
    }

    fn take(
        &mut self,
        phase: TrapPhase,
        task: NextTask,
        expected: CalleeValue,
    ) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.machine;
        let top = machine.values_len.checked_sub(1).ok_or_else(mismatch)?;
        let value = machine
            .values
            .get_mut(usize::from(top))
            .ok_or_else(mismatch)?;
        require(self.attempt, value.take() == Some(expected))?;
        machine.values_len = top;
        let detached = match phase {
            TrapPhase::TakeValue | TrapPhase::TakeRight => &mut machine.held,
            TrapPhase::TakeLeft => &mut machine.left_operand,
            _ => return Err(mismatch()),
        };
        require(self.attempt, detached.replace(expected).is_none())?;
        self.row(phase, task, after, None)
    }
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    endpoint: &CommitRow,
    tail: &TrapTail,
) -> Result<(), ExecutionError> {
    tail.require(admitted)?;
    let attempt = admitted.attempt();
    if endpoint.task.request_id != attempt.request_identity()
        || endpoint.task.attempt_id != attempt.identity()
        || endpoint.task.root != attempt.root()
    {
        return Err(ExecutionError::integrity(
            "N1 foreign trap Machine endpoint",
        ));
    }
    validate_inner(admitted, endpoint, &tail.rows).map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    endpoint: &CommitRow,
    rows: &[TrapRow],
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let executable = contract.executable;
    let program = &executable.program;
    let root = attempt.root();
    require(attempt, root == FunctionId(3))?;
    let visit = || attempt.work(1);
    let root_mir = executable.function_with_work(root, visit)?;
    attempt.work(1)?;
    let root_block = root_mir.block(root_mir.entry());
    let [Statement::Let {
        local, initializer, ..
    }, Statement::CopyFieldAssign {
        owner,
        record,
        field,
        value: rhs,
        span,
        ..
    }] = root_block.statements()
    else {
        return Err(mismatch());
    };
    require(attempt, local == owner)?;
    let assignment_origin = Origin {
        kind: OriginKind::Statement,
        span: *span,
    };
    let root_origin = executable.origin_with_work(root, root_mir.entry(), visit)?;

    let Terminator::Return { value: call } = root_block.terminator() else {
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
    let ExprType::Range(range) = call.ty else {
        return Err(mismatch());
    };
    let (ExprKind::FormedRangeLiteral(copied), ExprKind::FormedRangeLiteral(argument_value)) =
        (&rhs.kind, &argument.kind)
    else {
        return Err(mismatch());
    };
    require(attempt, rhs.ty == call.ty && argument.ty == call.ty)?;
    attempt.work(1)?;
    let step_def = program
        .functions()
        .get(step.0)
        .and_then(|f| f.as_ordinary())
        .ok_or_else(mismatch)?;
    let [parameter] = step_def.parameters.as_slice() else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let param_def = program.parameters().get(parameter.0).ok_or_else(mismatch)?;
    require(
        attempt,
        step_def.id == *step
            && step_def.return_type == Some(ValueType::Range(range))
            && param_def.id == *parameter
            && param_def.function == *step
            && param_def.ty == ParameterType::Value(ValueType::Range(range)),
    )?;
    let step_mir = executable.function_with_work(*step, visit)?;
    let step_origin = executable.origin_with_work(*step, step_mir.entry(), visit)?;
    attempt.work(1)?;
    let step_block = step_mir.block(step_mir.entry());
    require(attempt, step_block.statements().is_empty())?;
    let Terminator::Return { value: binary } = step_block.terminator() else {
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
    let ExprKind::IntegerLiteral(raw_value) = &right.kind else {
        return Err(mismatch());
    };
    require(
        attempt,
        binary.ty == call.ty
            && left.ty == call.ty
            && right.ty == ExprType::IntegerLiteral
            && matches!(&left.kind, ExprKind::Parameter(id) if id == parameter),
    )?;
    attempt.work(1)?;
    let bounds = program
        .ranges()
        .get(range.0)
        .filter(|ty| ty.id == range)
        .ok_or_else(mismatch)?;
    require(
        attempt,
        (bounds.min..=bounds.max).contains(argument_value)
            && (bounds.min..=bounds.max).contains(copied),
    )?;
    attempt.work(1)?;
    let field_def = program.fields().get(field.0).ok_or_else(mismatch)?;
    require(
        attempt,
        field_def.id == *field
            && field_def.record == *record
            && field_def.ty == ValueType::Range(range),
    )?;

    // Discover the exact initial field order and values from the original seed
    // Return. The assignment mutates just one cell of that available record.
    let ExprKind::Call {
        function: seed,
        arguments,
    } = &initializer.kind
    else {
        return Err(mismatch());
    };
    require(attempt, arguments.is_empty())?;
    let seed_mir = executable.function_with_work(*seed, visit)?;
    attempt.work(1)?;
    let Terminator::Return { value: returned } = seed_mir.block(seed_mir.entry()).terminator()
    else {
        return Err(mismatch());
    };
    let ExprKind::RecordConstruct {
        record: returned_record,
        fields,
    } = &returned.kind
    else {
        return Err(mismatch());
    };
    require(attempt, returned_record == record)?;
    let [first, second] = fields.as_slice() else {
        return Err(mismatch());
    };
    let field_value = |init: &crate::hir::RecordFieldInit| {
        attempt.work(1)?;
        let (ExprKind::FormedRangeLiteral(value), ExprType::Range(ty)) =
            (&init.value.kind, init.value.ty)
        else {
            return Err(mismatch());
        };
        Ok((init.field, ty, *value))
    };
    let original = [field_value(first)?, field_value(second)?];
    let changed = match (original[0].0 == *field, original[1].0 == *field) {
        (true, false) => [(*field, range, *copied), original[1]],
        (false, true) => [original[0], (*field, range, *copied)],
        _ => return Err(mismatch()),
    };

    let machine = endpoint.machine;
    let record_value = CalleeValue::Record(*record, original);
    require(
        attempt,
        endpoint.phase == CommitPhase::ContinuingFuel
            && endpoint.block == root_mir.entry()
            && endpoint.origin == assignment_origin
            && endpoint.slot_value == Some(record_value)
            && machine.steps == 9
            && machine.frame_count == 1
            && machine.frame_capacity == 2
            && machine.statement_cursor == 1
            && machine.slot_count == 1
            && machine.slot_capacity == 1
            && machine.queue == [None; 6]
            && machine.queue_len == 0
            && machine.queue_capacity == 6
            && machine.values == [None; 2]
            && machine.values_len == 0
            && machine.values_capacity == 2
            && machine.held.is_none()
            && machine.left_operand.is_none(),
    )?;
    let units = contract.schedule().machine;
    let slot_bytes = u64::try_from(units[3]).map_err(|_| mismatch())?;
    let expected_storage = [
        2usize.checked_mul(units[0]),
        6usize.checked_mul(units[1]),
        2usize.checked_mul(units[2]),
        Some(units[3]),
        2usize.checked_mul(units[5]),
    ]
    .into_iter()
    .try_fold(0usize, |total, bytes| total.checked_add(bytes?))
    .and_then(|total| u64::try_from(total).ok())
    .ok_or_else(mismatch)?;
    require(attempt, machine.storage == expected_storage)?;

    let assignment = Owner {
        function: root,
        block: root_mir.entry(),
        statement: 1,
        origin: assignment_origin,
        frame: 0,
    };
    let root_ret = Owner {
        origin: root_origin,
        statement: 2,
        ..assignment
    };
    let step_ret = Owner {
        function: *step,
        block: step_mir.entry(),
        statement: 0,
        origin: step_origin,
        frame: 2,
    };
    let assign = assignment.task(admitted, 8, Some(Role::Statement), None)?;
    let rhs_eval = assignment.task(admitted, 9, Some(Role::Expression), Some((rhs, 1)))?;
    let ret = root_ret.task(admitted, 10, Some(Role::Terminator), None)?;
    let call_eval = root_ret.task(admitted, 11, Some(Role::Expression), Some((call, 1)))?;
    let arg_eval = root_ret.task(admitted, 12, Some(Role::Expression), Some((argument, 2)))?;
    let entry_owner = Owner {
        origin: root_origin,
        frame: 0,
        ..step_ret
    };
    let invoke_payload = NextPayload::Invoke {
        function: *step,
        arguments: 1,
    };
    let entry = NextTask {
        kind: NextTaskKind::Invoke,
        expression: Some(call.span),
        payload: invoke_payload,
        ..entry_owner.task(admitted, 13, None, None)?
    };
    let callee = step_ret.task(admitted, 14, Some(Role::Terminator), None)?;
    let bin = step_ret.task(admitted, 15, Some(Role::Expression), Some((binary, 1)))?;
    let left_eval = step_ret.task(admitted, 16, Some(Role::Expression), Some((left, 2)))?;
    let right_eval = step_ret.task(admitted, 17, Some(Role::Expression), Some((right, 2)))?;
    let assign_commit = NextTask {
        kind: NextTaskKind::Commit,
        payload: NextPayload::CommitField {
            frame: 0,
            local: *local,
            record: *record,
            field: *field,
            block: root_mir.entry(),
            statement: 1,
        },
        ..assign
    };
    let continuing = NextTask {
        origin: assignment_origin.span,
        ..ret
    };
    let mut c = Check {
        attempt,
        rows: rows.iter(),
        state: TrapState {
            machine,
            local: *local,
            record: record_value,
            frame: None,
            argument_completion: false,
        },
        origin: assignment_origin,
        fuel: contract.schema().fuel_unit(),
    };
    let mut after = c.state;
    after.machine.statement_cursor = 2;
    c.row(TrapPhase::AdvanceStatement, assign, after, None)?;
    c.push(assign, continuing)?;
    c.push(assign, assign_commit)?;
    c.push(assign, rhs_eval)?;
    c.eval(rhs_eval)?;
    let rhs_value = CalleeValue::Range(range, *copied);
    c.publication(rhs_eval, rhs_value)?;
    c.pop(assign_commit)?;
    c.take(TrapPhase::TakeValue, assign_commit, rhs_value)?;
    c.cut(
        TrapPhase::LookupFieldOwner,
        assign_commit,
        NextGate::Storage,
        expected_storage,
        c.state,
    )?;
    let mut after = c.state;
    after.record = CalleeValue::Record(*record, changed);
    after.machine.held = None;
    c.row(TrapPhase::MutateField, assign_commit, after, None)?;
    c.pop(continuing)?;
    c.origin = root_origin;
    c.fuel(ret)?;
    c.push(
        ret,
        NextTask {
            kind: NextTaskKind::Return,
            ..ret
        },
    )?;
    c.push(ret, call_eval)?;
    c.eval(call_eval)?;
    let invoke = NextTask {
        kind: NextTaskKind::Invoke,
        depth: 0,
        payload: invoke_payload,
        ..call_eval
    };
    c.push(call_eval, invoke)?;
    c.push(call_eval, arg_eval)?;
    c.eval(arg_eval)?;
    let parameter_value = CalleeValue::Range(range, *argument_value);
    c.publication(arg_eval, parameter_value)?;
    c.pop(invoke)?;
    c.fuel(entry)?;
    c.cut(TrapPhase::CallDepth, entry, NextGate::CallDepth, 2, c.state)?;

    // The global frame buffer retains room after seed retirement. The
    // parameter's slot capacity is new, charged while the argument remains live.
    let entry_storage = expected_storage
        .checked_add(slot_bytes)
        .ok_or_else(mismatch)?;
    c.cut(
        TrapPhase::ReserveParameterFrame,
        entry,
        NextGate::Storage,
        entry_storage,
        c.state,
    )?;
    let mut after = c.state;
    after.machine.frame_count = 2;
    after.machine.storage = entry_storage;
    let frame = StepFrame {
        frame: 2,
        function: *step,
        block: step_mir.entry(),
        parameter: *parameter,
        parameter_capacity: 1,
        parameter_value: None,
    };
    after.frame = Some(frame);
    c.row(TrapPhase::PushFrame, entry, after, None)?;
    after.frame = Some(StepFrame {
        parameter_value: Some(parameter_value),
        ..frame
    });
    after.machine.values[0] = None;
    after.argument_completion = true;
    c.row(TrapPhase::TransferParameter, entry, after, None)?;
    after.machine.values_len = 0;
    after.argument_completion = false;
    c.row(TrapPhase::TruncateArguments, entry, after, None)?;
    let drive = NextTask {
        frame: 2,
        kind: NextTaskKind::Drive,
        expression: None,
        payload: NextPayload::None,
        ..entry
    };
    c.push(entry, drive)?;
    c.pop(drive)?;
    c.origin = step_origin;
    c.fuel(callee)?;
    c.push(
        callee,
        NextTask {
            kind: NextTaskKind::Return,
            ..callee
        },
    )?;
    c.push(callee, bin)?;
    c.eval(bin)?;
    let subtract = NextTask {
        kind: NextTaskKind::Binary,
        depth: 0,
        payload: NextPayload::Binary {
            op: BinaryOp::Subtract,
            ty: binary.ty,
        },
        ..bin
    };
    c.push(bin, subtract)?;
    c.push(bin, right_eval)?;
    c.push(bin, left_eval)?;
    c.eval(left_eval)?;
    c.row(TrapPhase::CopyParameter, left_eval, c.state, None)?;
    c.publication(left_eval, parameter_value)?;
    c.eval(right_eval)?;
    let raw = CalleeValue::Raw(*raw_value);
    c.publication(right_eval, raw)?;
    c.pop(subtract)?;
    c.take(TrapPhase::TakeRight, subtract, raw)?;
    c.take(TrapPhase::TakeLeft, subtract, parameter_value)?;
    let computed = i128::from(*argument_value) - i128::from(*raw_value);
    require(
        attempt,
        computed < i128::from(bounds.min) || computed > i128::from(bounds.max),
    )?;
    let mut terminal = c.state;
    terminal.machine.held = None;
    terminal.machine.left_operand = None;
    c.row(
        TrapPhase::RangeTrap {
            range,
            min: bounds.min,
            max: bounds.max,
            computed,
        },
        subtract,
        terminal,
        None,
    )?;
    require(attempt, c.rows.next().is_none())
}
