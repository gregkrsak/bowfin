//! Independently checks compute step Return against retained source.
//!
//! The checked entry supplies machine custody before the callee's Drive. MIR
//! and Contract supply the actual caller, callee, continuations and operands.
//! Only fixed-size checker state is needed; there is no expected row buffer.

use super::super::contract::{Contract, Role};
use super::super::ExecutionError;
use super::accounted_machine_callee::{CalleeGate, CalleeValue};
use super::accounted_machine_commit_check::CommitDestination;
use super::accounted_machine_first_next::FirstNextSlot;
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::accounted_machine_reused_next::{ReusePhase, ReusedNext};
use super::accounted_machine_step_body::{StepBody, StepBodyPhase, StepBodyRow};
use super::accounted_machine_step_entry::{StepEntry, StepEntryPhase, StepEntryState, StepFrame};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FunctionId, ParameterType, Place, TypedExpr, ValueType};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original first step Return")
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
struct Site {
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
}

struct Source<'a, 'b, 'p> {
    attempt: &'a Attempt<'b>,
    contract: &'a Contract<'p>,
}

impl Source<'_, '_, '_> {
    fn position(&self, function: FunctionId) -> Result<usize, ExecutionError> {
        let mut found = None;
        for (index, &id) in self.contract.functions().iter().enumerate() {
            self.attempt.work(1)?;
            if id == function {
                equal(self.attempt, found.replace(index), None)?;
            }
        }
        found.ok_or_else(mismatch)
    }

    fn operation(
        &self,
        at: Site,
        role: Role,
        span: Span,
        expression: Option<&TypedExpr>,
    ) -> Result<u32, ExecutionError> {
        let mut occurrence = None;
        if let Some(expression) = expression {
            for &(candidate, ordinal) in self.contract.expressions() {
                self.attempt.work(1)?;
                if std::ptr::eq(candidate, expression) {
                    equal(self.attempt, occurrence.replace(ordinal), None)?;
                }
            }
            self.attempt.work(1)?;
            if occurrence.is_none() {
                return Err(mismatch());
            }
        }
        let mut ordinal = None;
        for row in self.contract.sites() {
            self.attempt.work(1)?;
            if (row.function, row.block, row.statement, row.role, row.origin)
                == (at.function, at.block, at.statement, role, span)
                && occurrence.map_or(true, |index| row.ordinal == index)
            {
                equal(self.attempt, ordinal.replace(row.ordinal), None)?;
            }
        }
        let position = self.position(at.function)?;
        ordinal
            .ok_or_else(mismatch)?
            .checked_add(position)
            .and_then(|sum| sum.checked_add(1))
            .and_then(|operation| u32::try_from(operation).ok())
            .ok_or_else(mismatch)
    }

    fn entry_operation(&self, function: FunctionId) -> Result<u32, ExecutionError> {
        let mut first = None;
        for row in self.contract.sites() {
            self.attempt.work(1)?;
            if row.function == function {
                first = Some(first.map_or(row.ordinal, |old: usize| old.min(row.ordinal)));
            }
        }
        let position = self.position(function)?;
        first
            .ok_or_else(mismatch)?
            .checked_add(position)
            .and_then(|operation| u32::try_from(operation).ok())
            .ok_or_else(mismatch)
    }

    fn expression(&self, at: Site, expression: &TypedExpr) -> Result<u32, ExecutionError> {
        self.operation(at, Role::Expression, expression.span, Some(expression))
    }
}

struct ReturnSource {
    statement_origin: Origin,
    return_origin: Origin,
    continuing: NextTask,
    commit: NextTask,
    drive: NextTask,
    invoke: NextTask,
    evaluate: NextTask,
    returned: NextTask,
    binary: NextTask,
    left: NextTask,
    right: NextTask,
    parameter_value: CalleeValue,
    raw_value: CalleeValue,
    result: CalleeValue,
    parameter_bytes: u64,
}

fn derive_return(
    source: &Source<'_, '_, '_>,
    state: StepEntryState,
    activation: u32,
) -> Result<ReturnSource, ExecutionError> {
    let attempt = source.attempt;
    let executable = source.contract.executable;
    let root = attempt.root();
    equal(attempt, root, FunctionId(2))?;
    equal(attempt, source.contract.entry(), root)?;
    let root_mir = executable.function_with_work(root, || attempt.work(1))?;
    attempt.work(1)?;
    let entry = root_mir.block(root_mir.entry());
    let [Statement::Let { local: owner, .. }] = entry.statements() else {
        return Err(mismatch());
    };
    let Terminator::Goto { target: header } = entry.terminator() else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let Terminator::Branch {
        then_target: body, ..
    } = root_mir.block(*header).terminator()
    else {
        return Err(mismatch());
    };
    let caller = Site {
        function: root,
        block: *body,
        statement: 0,
    };
    attempt.work(1)?;
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = root_mir.block(*body).statements()
    else {
        return Err(mismatch());
    };
    equal(
        attempt,
        (state.next.machine.block, state.next.local),
        (*body, *local),
    )?;
    equal(
        attempt,
        state.next.local_state,
        FirstNextSlot::Uninitialized,
    )?;
    attempt.work(1)?;
    let (
        ExprKind::Call {
            function,
            arguments,
        },
        ExprType::Range(ty),
    ) = (&initializer.kind, initializer.ty)
    else {
        return Err(mismatch());
    };
    let [argument] = arguments.as_slice() else {
        return Err(mismatch());
    };
    equal(attempt, argument.ty, ExprType::Range(ty))?;
    attempt.work(1)?;
    let ExprKind::CopyFieldRead {
        owner: argument_owner,
        record,
        field,
    } = &argument.kind
    else {
        return Err(mismatch());
    };
    let (record, field) = (*record, *field);
    equal(attempt, *argument_owner, Place::Local(*owner))?;
    attempt.work(1)?;
    let declaration = executable
        .program
        .fields()
        .get(field.0)
        .ok_or_else(mismatch)?;
    equal(
        attempt,
        (declaration.id, declaration.record, declaration.ty),
        (field, record, ValueType::Range(ty)),
    )?;
    let CalleeValue::Record(state_record, fields) = state.next.machine.slot_value else {
        return Err(mismatch());
    };
    equal(attempt, state_record, record)?;
    let mut parameter_number = None;
    for (id, nominal, number) in fields {
        attempt.work(1)?;
        if id == field {
            equal(attempt, nominal, ty)?;
            equal(attempt, parameter_number.replace(number), None)?;
        }
    }
    let parameter_number = parameter_number.ok_or_else(mismatch)?;
    let parameter_value = CalleeValue::Range(ty, parameter_number);

    attempt.work(1)?;
    let callee = executable
        .program
        .functions()
        .get(function.0)
        .and_then(crate::hir::Function::as_ordinary)
        .ok_or_else(mismatch)?;
    let [parameter] = callee.parameters.as_slice() else {
        return Err(mismatch());
    };
    equal(
        attempt,
        (callee.id, callee.return_type),
        (*function, Some(ValueType::Range(ty))),
    )?;
    attempt.work(1)?;
    let formal = executable
        .program
        .parameters()
        .get(parameter.0)
        .ok_or_else(mismatch)?;
    equal(
        attempt,
        (formal.id, formal.function, formal.ty),
        (
            *parameter,
            *function,
            ParameterType::Value(ValueType::Range(ty)),
        ),
    )?;
    let mir = executable.function_with_work(*function, || attempt.work(1))?;
    equal(
        attempt,
        (
            mir.blocks().len(),
            mir.cleanup.is_none(),
            mir.temporaries.is_none(),
        ),
        (1, true, true),
    )?;
    let block = mir.entry();
    attempt.work(1)?;
    let callee_body = mir.block(block);
    equal(attempt, callee_body.statements().is_empty(), true)?;
    attempt.work(1)?;
    let Terminator::Return { value } = callee_body.terminator() else {
        return Err(mismatch());
    };
    let (
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        },
        ExprType::Range(output),
    ) = (&value.kind, value.ty)
    else {
        return Err(mismatch());
    };
    equal(attempt, (output, left.ty), (ty, ExprType::Range(ty)))?;
    equal(attempt, &left.kind, &ExprKind::Parameter(*parameter))?;
    attempt.work(1)?;
    let (ExprKind::IntegerLiteral(raw), ExprType::IntegerLiteral) = (&right.kind, right.ty) else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let range = executable.program.ranges().get(ty.0).ok_or_else(mismatch)?;
    equal(attempt, range.id, ty)?;
    equal(
        attempt,
        (range.min..=range.max).contains(&parameter_number),
        true,
    )?;
    attempt.work(1)?;
    let computed = i128::from(parameter_number)
        .checked_sub(i128::from(*raw))
        .ok_or_else(mismatch)?;
    equal(
        attempt,
        (i128::from(range.min)..=i128::from(range.max)).contains(&computed),
        true,
    )?;
    let result = CalleeValue::Range(ty, i64::try_from(computed).map_err(|_| mismatch())?);
    // Frame 0 remains the caller. The independently checked entry supplies
    // this invocation's frame identity. The original formal and argument
    // determine its sole parameter; Return introduces no local/resource.
    equal(
        attempt,
        state.frame,
        Some(StepFrame {
            frame: activation,
            function: *function,
            block,
            parameter: *parameter,
            parameter_capacity: 1,
            parameter_value: Some(parameter_value),
        }),
    )?;

    let at = Site {
        function: *function,
        block,
        statement: 0,
    };
    let statement_origin = Origin {
        span: *span,
        kind: OriginKind::Statement,
    };
    let return_origin = executable.origin_with_work(*function, block, || attempt.work(1))?;
    let root_task = |kind, operation, expression, payload| NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        kind,
        frame: 0,
        operation,
        nominal_ordinal: None,
        origin: statement_origin.span,
        expression,
        depth: 0,
        payload,
    };
    let operation = source.operation(caller, Role::Statement, *span, None)?;
    let continuing = root_task(NextTaskKind::Drive, operation, None, NextPayload::None);
    let commit = root_task(
        NextTaskKind::Commit,
        operation,
        None,
        NextPayload::Commit(CommitDestination {
            function: root,
            block: *body,
            statement: 0,
            origin: statement_origin,
            frame: 0,
            local: *local,
            continuation_block: *body,
            continuation_statement: 1,
        }),
    );
    let invoke = root_task(
        NextTaskKind::Invoke,
        source.expression(caller, initializer)?,
        Some(initializer.span),
        NextPayload::Invoke {
            function: *function,
            arguments: 1,
        },
    );
    let drive = NextTask {
        frame: activation,
        operation: source.entry_operation(*function)?,
        ..continuing
    };
    let child_task = |kind, operation, expression, depth, payload| NextTask {
        kind,
        operation,
        origin: return_origin.span,
        expression,
        depth,
        payload,
        ..drive
    };
    let returned = child_task(
        NextTaskKind::Return,
        source.operation(at, Role::Terminator, return_origin.span, None)?,
        None,
        0,
        NextPayload::None,
    );
    let evaluate = child_task(
        NextTaskKind::Eval,
        source.expression(at, value)?,
        Some(value.span),
        1,
        NextPayload::None,
    );
    let binary = child_task(
        NextTaskKind::Binary,
        evaluate.operation,
        Some(value.span),
        0,
        NextPayload::Binary {
            op: BinaryOp::Subtract,
            ty: value.ty,
        },
    );
    let left = child_task(
        NextTaskKind::Eval,
        source.expression(at, left)?,
        Some(left.span),
        2,
        NextPayload::None,
    );
    let right = child_task(
        NextTaskKind::Eval,
        source.expression(at, right)?,
        Some(right.span),
        2,
        NextPayload::None,
    );
    let parameter_bytes =
        u64::try_from(source.contract.schedule().machine[3]).map_err(|_| mismatch())?;
    Ok(ReturnSource {
        statement_origin,
        return_origin,
        continuing,
        commit,
        drive,
        invoke,
        evaluate,
        returned,
        binary,
        left,
        right,
        parameter_value,
        raw_value: CalleeValue::Raw(*raw),
        result,
        parameter_bytes,
    })
}

/// A fixed-size guard owns the original-MIR work identities and independently
/// derives the live custody before each actual reused-body queue pop.
pub(super) struct ReusedReturnGuard {
    entry: StepEntryState,
    source: ReturnSource,
    fuel: u64,
}

impl ReusedReturnGuard {
    pub(super) fn check_pop(
        &self,
        attempt: &Attempt<'_>,
        pop: usize,
        task: NextTask,
        origin: Origin,
        actual: &StepEntryState,
    ) -> Result<(), ExecutionError> {
        let source = &self.source;
        let mut expected = self.entry;
        let machine = &mut expected.next.machine.machine;
        let (child, depth, charged, values) = match pop {
            0 => ([Some(source.drive), None, None, None], 1, 0, [None; 2]),
            1 => (
                [Some(source.returned), Some(source.evaluate), None, None],
                2,
                1,
                [None; 2],
            ),
            2 => (
                [
                    Some(source.returned),
                    Some(source.binary),
                    Some(source.right),
                    Some(source.left),
                ],
                4,
                2,
                [None; 2],
            ),
            3 => (
                [
                    Some(source.returned),
                    Some(source.binary),
                    Some(source.right),
                    None,
                ],
                3,
                3,
                [Some(source.parameter_value), None],
            ),
            4 => (
                [Some(source.returned), Some(source.binary), None, None],
                2,
                4,
                [Some(source.parameter_value), Some(source.raw_value)],
            ),
            5 => (
                [Some(source.returned), None, None, None],
                1,
                4,
                [Some(source.result), None],
            ),
            _ => return Err(mismatch()),
        };
        let work = child[depth - 1].ok_or_else(mismatch)?;
        let expected_origin = if pop == 0 {
            source.statement_origin
        } else {
            source.return_origin
        };
        equal(attempt, (task, origin), (work, expected_origin))?;
        machine.queue = [
            Some(source.continuing),
            Some(source.commit),
            child[0],
            child[1],
            child[2],
            child[3],
        ];
        machine.queue_len = u8::try_from(depth + 2).map_err(|_| mismatch())?;
        machine.steps = self
            .fuel
            .checked_mul(charged)
            .and_then(|elapsed| machine.steps.checked_add(elapsed))
            .ok_or_else(mismatch)?;
        machine.values = values;
        machine.values_len = match pop {
            3 | 5 => 1,
            4 => 2,
            _ => 0,
        };
        compare_state(attempt, actual, &expected)
    }
}

pub(super) fn reused_guard(
    admitted: &AdmittedAttempt<'_, '_>,
    entry: StepEntryState,
) -> Result<ReusedReturnGuard, ExecutionError> {
    let attempt = admitted.attempt();
    attempt.work(1)?;
    let frame = entry.frame.ok_or_else(mismatch)?;
    let source = Source {
        attempt,
        contract: admitted.contract(),
    };
    Ok(ReusedReturnGuard {
        entry,
        source: derive_return(&source, entry, frame.frame)?,
        fuel: source.contract.schema().fuel_unit(),
    })
}

/// Attempt-bound predecessor evidence through the first callee Return's
/// caller-custody boundary. The body owns these rows for this borrow.
/// Carrier generations, result-index holds, and caller execution are outside
/// the receipt.
pub(super) struct CheckedFirstStepReturn<'a> {
    body: &'a StepBody,
    invoke: NextTask,
    phases: [&'a StepBodyRow; 5],
}

impl<'a> CheckedFirstStepReturn<'a> {
    /// The invocation occurrence and selected Invoke, followed by the
    /// checked Binary publication, Return selection and source take,
    /// Return publication, and callee frame retirement.
    pub(super) fn evidence(
        &self,
        admitted: &AdmittedAttempt<'_, '_>,
    ) -> Result<(u8, NextTask, [&'a StepBodyRow; 5]), ExecutionError> {
        self.body.require(admitted)?;
        admitted.attempt().work(1)?;
        Ok((self.body.occurrence(), self.invoke, self.phases))
    }
}

pub(super) fn validate<'a>(
    admitted: &AdmittedAttempt<'_, '_>,
    entry: &StepEntry,
    proposal: &'a StepBody,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<CheckedFirstStepReturn<'a>, ExecutionError> {
    let attempt = admitted.attempt();
    entry.require(admitted)?;
    proposal.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    (|| {
        equal(attempt, (entry.occurrence(), proposal.occurrence()), (1, 1))?;
        let source = Source {
            attempt,
            contract: admitted.contract(),
        };
        let start_fuel = source
            .contract
            .schema()
            .fuel_unit()
            .checked_mul(17)
            .ok_or_else(mismatch)?;
        validate_inner(&source, entry, &proposal.rows, 2, start_fuel)?;
        attempt.work(1)?;
        // The body checker matched this exact entry task against the Invoke
        // independently derived from the caller's initializer in original MIR.
        let invoke = entry.rows.last().ok_or_else(mismatch)?.task;
        let [.., produced, selected, taken, published, retired] = proposal.rows.as_slice() else {
            return Err(mismatch());
        };
        let phases = [produced, selected, taken, published, retired];
        equal(
            attempt,
            phases.map(|row| (row.phase, row.task.kind)),
            [
                (StepBodyPhase::PublishValue, NextTaskKind::Binary),
                (StepBodyPhase::PopTask, NextTaskKind::Return),
                (StepBodyPhase::TakeReturn, NextTaskKind::Return),
                (StepBodyPhase::PublishValue, NextTaskKind::Return),
                (StepBodyPhase::RetireFrame, NextTaskKind::Return),
            ],
        )?;
        Ok(CheckedFirstStepReturn {
            body: proposal,
            invoke,
            phases,
        })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) fn validate_reused(
    admitted: &AdmittedAttempt<'_, '_>,
    reused: &ReusedNext,
    entry: &StepEntry,
    proposal: &StepBody,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    reused.require(admitted)?;
    entry.require(admitted)?;
    proposal.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    (|| {
        let source = Source {
            attempt,
            contract: admitted.contract(),
        };
        attempt.work(1)?;
        let reuse = reused.rows.last().ok_or_else(mismatch)?;
        let predecessor = reuse.after.vacancy.ok_or_else(mismatch)?;
        let occurrence = predecessor.occurrence.checked_add(1).ok_or_else(mismatch)?;
        let reuse_endpoint = reuse.after.backedge.commit.machine;
        equal(attempt, reuse.phase, ReusePhase::InitializerFuel)?;
        equal(attempt, reuse.before.vacancy, Some(predecessor))?;
        equal(attempt, entry.occurrence(), occurrence)?;
        equal(attempt, proposal.occurrence(), occurrence)?;
        equal(
            attempt,
            (
                predecessor.request_id,
                predecessor.attempt_id,
                predecessor.root,
            ),
            (
                attempt.request_identity(),
                attempt.identity(),
                attempt.root(),
            ),
        )?;
        equal(attempt, predecessor.local, reuse_endpoint.next.local)?;
        equal(
            attempt,
            reuse_endpoint.next.local_state,
            FirstNextSlot::Uninitialized,
        )?;
        equal(
            attempt,
            reuse.after.backedge.commit.publication,
            Some(predecessor),
        )?;
        attempt.work(1)?;
        let entry_start = entry.rows.first().ok_or_else(mismatch)?;
        compare_state(attempt, &entry_start.before, &reuse_endpoint)?;
        // The preceding independent entry check tied the activation to the
        // completed predecessor and the argument to the original field read.
        // Only the argument Eval and callee entry charge fuel beyond the
        // already reached call Eval.
        attempt.work(1)?;
        let frame = entry
            .rows
            .last()
            .and_then(|row| row.after.frame)
            .ok_or_else(mismatch)?;
        let unit = source.contract.schema().fuel_unit();
        let start_fuel = unit
            .checked_mul(2)
            .and_then(|fuel| reuse_endpoint.next.machine.machine.steps.checked_add(fuel))
            .ok_or_else(mismatch)?;
        validate_inner(&source, entry, &proposal.rows, frame.frame, start_fuel)
    })()
    .map_err(|error| attempt.fail(error))
}

struct ReadRows<'a, 'b, 'r> {
    attempt: &'a Attempt<'b>,
    rows: std::slice::Iter<'r, StepBodyRow>,
    origin: Origin,
    state: StepEntryState,
    fuel_unit: u64,
}

impl ReadRows<'_, '_, '_> {
    fn check(
        &mut self,
        phase: StepBodyPhase,
        task: NextTask,
        after: StepEntryState,
        gate: Option<CalleeGate>,
    ) -> Result<(), ExecutionError> {
        self.attempt.work(1)?;
        let row = self.rows.next().ok_or_else(mismatch)?;
        equal(self.attempt, row.phase, phase)?;
        equal(self.attempt, row.task, task)?;
        equal(self.attempt, row.origin, self.origin)?;
        equal(self.attempt, row.gate, gate)?;
        compare_state(self.attempt, &row.before, &self.state)?;
        compare_state(self.attempt, &row.after, &after)?;
        self.state = after;
        Ok(())
    }

    fn push(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.next.machine.machine;
        self.attempt.work(1)?;
        if machine.queue_len >= machine.queue_capacity {
            return Err(mismatch());
        }
        let slot = machine
            .queue
            .get_mut(usize::from(machine.queue_len))
            .ok_or_else(mismatch)?;
        equal(self.attempt, *slot, None)?;
        *slot = Some(task);
        machine.queue_len = machine.queue_len.checked_add(1).ok_or_else(mismatch)?;
        self.check(StepBodyPhase::QueueTask, task, after, None)
    }

    fn pop(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.next.machine.machine;
        machine.queue_len = machine.queue_len.checked_sub(1).ok_or_else(mismatch)?;
        self.attempt.work(1)?;
        // A body transition must never consume either of the caller's retained
        // tasks. Their identities are checked in all preceding/following cuts.
        if machine.queue_len < 2 {
            return Err(mismatch());
        }
        let slot = machine
            .queue
            .get_mut(usize::from(machine.queue_len))
            .ok_or_else(mismatch)?;
        equal(self.attempt, slot.take(), Some(task))?;
        self.check(StepBodyPhase::PopTask, task, after, None)
    }

    fn fuel(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let steps = after
            .next
            .machine
            .machine
            .steps
            .checked_add(self.fuel_unit)
            .ok_or_else(mismatch)?;
        after.next.machine.machine.steps = steps;
        self.check(
            StepBodyPhase::Fuel,
            task,
            after,
            Some(CalleeGate {
                kind: NextGate::Fuel,
                prospective: steps,
            }),
        )
    }

    fn visit_operand(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        self.pop(task)?;
        self.fuel(task)?;
        self.check(
            StepBodyPhase::ExpressionDepth,
            task,
            self.state,
            Some(CalleeGate {
                kind: NextGate::ExpressionDepth,
                prospective: u64::from(task.depth),
            }),
        )
    }

    fn publish(&mut self, task: NextTask, value: CalleeValue) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.next.machine.machine;
        self.attempt.work(1)?;
        if machine.values_len >= machine.values_capacity {
            return Err(mismatch());
        }
        let slot = machine
            .values
            .get_mut(usize::from(machine.values_len))
            .ok_or_else(mismatch)?;
        equal(self.attempt, *slot, None)?;
        *slot = Some(value);
        machine.values_len = machine.values_len.checked_add(1).ok_or_else(mismatch)?;
        machine.held = None;
        let storage = machine.storage;
        self.check(
            StepBodyPhase::PublishValue,
            task,
            after,
            Some(CalleeGate {
                kind: NextGate::Storage,
                prospective: storage,
            }),
        )
    }

    fn take(
        &mut self,
        phase: StepBodyPhase,
        task: NextTask,
        value: CalleeValue,
    ) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.next.machine.machine;
        machine.values_len = machine.values_len.checked_sub(1).ok_or_else(mismatch)?;
        let slot = machine
            .values
            .get_mut(usize::from(machine.values_len))
            .ok_or_else(mismatch)?;
        equal(self.attempt, slot.take(), Some(value))?;
        if phase == StepBodyPhase::TakeLeft {
            machine.left_operand = Some(value);
        } else {
            machine.held = Some(value);
        }
        self.check(phase, task, after, None)
    }
}

fn compare_state(
    attempt: &Attempt<'_>,
    actual: &StepEntryState,
    expected: &StepEntryState,
) -> Result<(), ExecutionError> {
    equal(attempt, actual.frame, expected.frame)?;
    equal(
        attempt,
        actual.argument_completion,
        expected.argument_completion,
    )?;
    equal(attempt, actual.next.local, expected.next.local)?;
    equal(attempt, actual.next.local_state, expected.next.local_state)?;
    equal(
        attempt,
        actual.next.machine.block,
        expected.next.machine.block,
    )?;
    equal(
        attempt,
        actual.next.machine.slot_value,
        expected.next.machine.slot_value,
    )?;
    equal(
        attempt,
        actual.next.machine.predicate,
        expected.next.machine.predicate,
    )?;
    equal(
        attempt,
        actual.next.machine.pending_predicate,
        expected.next.machine.pending_predicate,
    )?;
    let (a, e) = (&actual.next.machine.machine, &expected.next.machine.machine);
    for (actual, expected) in a.queue.iter().zip(&e.queue) {
        equal(attempt, actual, expected)?;
    }
    for (actual, expected) in a.values.iter().zip(&e.values) {
        equal(attempt, actual, expected)?;
    }
    equal(
        attempt,
        (
            a.queue_len,
            a.queue_capacity,
            a.frame_count,
            a.frame_capacity,
        ),
        (
            e.queue_len,
            e.queue_capacity,
            e.frame_count,
            e.frame_capacity,
        ),
    )?;
    equal(
        attempt,
        (a.slot_count, a.slot_capacity, a.statement_cursor),
        (e.slot_count, e.slot_capacity, e.statement_cursor),
    )?;
    equal(
        attempt,
        (a.values_len, a.values_capacity, a.held, a.left_operand),
        (e.values_len, e.values_capacity, e.held, e.left_operand),
    )?;
    equal(attempt, (a.steps, a.storage), (e.steps, e.storage))
}

fn validate_inner(
    source: &Source<'_, '_, '_>,
    entry: &StepEntry,
    rows: &[StepBodyRow],
    activation: u32,
    start_fuel: u64,
) -> Result<(), ExecutionError> {
    use StepBodyPhase::*;
    let attempt = source.attempt;
    attempt.work(1)?;
    let start = entry.rows.last().ok_or_else(mismatch)?;
    equal(attempt, start.phase, StepEntryPhase::QueueDrive)?;
    let original = derive_return(source, start.after, activation)?;
    equal(
        attempt,
        (start.task, start.origin, start.gate),
        (original.invoke, original.statement_origin, None),
    )?;

    let mut expected = start.after;
    let initial = &mut expected.next.machine.machine;
    initial.queue = [
        Some(original.continuing),
        Some(original.commit),
        Some(original.drive),
        None,
        None,
        None,
    ];
    initial.queue_len = 3;
    initial.queue_capacity = 6;
    initial.frame_count = 2;
    initial.frame_capacity = 2;
    initial.slot_count = 2;
    initial.slot_capacity = 2;
    initial.statement_cursor = 1;
    initial.values = [None; 2];
    initial.values_len = 0;
    initial.values_capacity = 2;
    initial.held = None;
    initial.left_operand = None;
    let fuel_unit = source.contract.schema().fuel_unit();
    initial.steps = start_fuel;
    let units = source.contract.schedule().machine;
    initial.storage = 0;
    for (index, count) in [(0, 2_u64), (1, 6), (2, 2), (3, 3), (5, 2)] {
        attempt.work(1)?;
        let unit = u64::try_from(units[index]).map_err(|_| mismatch())?;
        initial.storage = initial
            .storage
            .checked_add(unit.checked_mul(count).ok_or_else(mismatch)?)
            .ok_or_else(mismatch)?;
    }
    expected.argument_completion = false;
    expected.next.machine.predicate = None;
    expected.next.machine.pending_predicate = None;
    compare_state(attempt, &start.after, &expected)?;
    let mut before_drive = expected;
    before_drive.next.machine.machine.queue[2] = None;
    before_drive.next.machine.machine.queue_len = 2;
    compare_state(attempt, &start.before, &before_drive)?;

    let mut read = ReadRows {
        attempt,
        rows: rows.iter(),
        origin: original.statement_origin,
        state: expected,
        fuel_unit,
    };
    // Walk the checker-owned stack. The candidate cannot select the next
    // work or change when the caller's continuation becomes the top entry.
    for _ in 0..6 {
        attempt.work(1)?;
        let machine = &read.state.next.machine.machine;
        let index = machine.queue_len.checked_sub(1).ok_or_else(mismatch)?;
        let task = machine
            .queue
            .get(usize::from(index))
            .copied()
            .flatten()
            .ok_or_else(mismatch)?;
        attempt.work(1)?;
        match task.kind {
            NextTaskKind::Drive if task == original.drive => {
                read.pop(task)?;
                read.origin = original.return_origin;
                read.fuel(original.returned)?;
                read.push(original.returned)?;
                read.push(original.evaluate)?;
            }
            NextTaskKind::Eval if task == original.evaluate => {
                read.visit_operand(task)?;
                for pending in [original.binary, original.right, original.left] {
                    read.push(pending)?;
                }
            }
            NextTaskKind::Eval if task == original.left => {
                read.visit_operand(task)?;
                let mut after = read.state;
                after.next.machine.machine.held = Some(original.parameter_value);
                read.check(ReadParameter, task, after, None)?;
                read.publish(task, original.parameter_value)?;
            }
            NextTaskKind::Eval if task == original.right => {
                read.visit_operand(task)?;
                read.publish(task, original.raw_value)?;
            }
            NextTaskKind::Binary if task == original.binary => {
                read.pop(task)?;
                read.take(TakeRight, task, original.raw_value)?;
                read.take(TakeLeft, task, original.parameter_value)?;
                let mut after = read.state;
                after.next.machine.machine.left_operand = None;
                after.next.machine.machine.held = Some(original.result);
                read.check(Calculate, task, after, None)?;
                read.publish(task, original.result)?;
            }
            NextTaskKind::Return if task == original.returned => {
                read.pop(task)?;
                read.take(TakeReturn, task, original.result)?;
                read.publish(task, original.result)?;
                let mut after = read.state;
                after.frame = None;
                let machine = &mut after.next.machine.machine;
                machine.frame_count = machine.frame_count.checked_sub(1).ok_or_else(mismatch)?;
                machine.storage = machine
                    .storage
                    .checked_sub(original.parameter_bytes)
                    .ok_or_else(mismatch)?;
                read.check(RetireFrame, task, after, None)?;
            }
            _ => return Err(mismatch()),
        }
    }
    equal(attempt, read.state.frame, None)?;
    equal(attempt, read.state.next.machine.machine.queue_len, 2)?;
    equal(
        attempt,
        read.state.next.machine.machine.values,
        [Some(original.result), None],
    )?;
    equal(attempt, read.rows.next().is_none(), true)
}
