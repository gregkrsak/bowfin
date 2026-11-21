//! Pre-pop validation and machine-level publication of compute's `next`.

use super::super::contract::{Contract, Role};
use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{CalleeGate, CalleeState, CalleeValue};
use super::accounted_machine_commit_check::CommitDestination;
use super::accounted_machine_first_next::{FirstNextSlot, FirstNextState};
use super::accounted_machine_loop_entry::LoopEntryState;
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::accounted_machine_reused_next::{ReusePhase, ReusedNext};
use super::accounted_machine_step_body::{StepBody, StepBodyPhase, StepBodyRow};
use super::accounted_machine_step_body_check::CheckedFirstStepReturn;
use super::accounted_machine_step_entry::{StepEntryState, StepFrame};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::ast::BinaryOp;
use crate::hir::{
    ExprKind, ExprType, FunctionId, LocalId, ParameterType, Place, TypedExpr, ValueType,
};
use crate::lexer::Span;
use crate::mir::{
    BasicBlock, BasicBlockId, MirFunction, Origin, OriginKind, Statement, Terminator,
};

const ROWS: usize = 4;

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 independent scalar Commit destination")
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
pub(super) enum ScalarCommitPhase {
    PopCommit,
    TakeValue,
    ReservePublication,
    PublishLocal,
}

/// Identifies one actual scalar publication in this private diagnostic. This
/// occurrence identity confers no generation, carrier, or allocation authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LocalPublication {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) frame: u32,
    pub(super) local: LocalId,
    pub(super) block: BasicBlockId,
    pub(super) operation: usize,
    pub(super) origin: Origin,
    pub(super) occurrence: u8,
    pub(super) value: CalleeValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ScalarCommitState {
    pub(super) machine: StepEntryState,
    pub(super) publication: Option<LocalPublication>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ScalarCommitRow {
    pub(super) phase: ScalarCommitPhase,
    pub(super) task: NextTask,
    pub(super) origin: Origin,
    pub(super) before: ScalarCommitState,
    pub(super) after: ScalarCommitState,
    pub(super) gate: Option<CalleeGate>,
}

pub(super) struct ScalarCommit {
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    executable: *const CheckedExecutable,
    pub(super) rows: Vec<ScalarCommitRow>,
}

impl ScalarCommit {
    pub(super) fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        if self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || !std::ptr::eq(self.executable, admitted.contract().executable)
        {
            return Err(ExecutionError::integrity("N1 foreign scalar Commit"));
        }
        attempt.require_executable(admitted.contract().executable)
    }
}

struct Original<'a, 'r, 'p> {
    attempt: &'a Attempt<'r>,
    contract: &'a Contract<'p>,
}

#[derive(Clone, Copy)]
struct SourceLocation {
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
}

impl Original<'_, '_, '_> {
    fn block<'a>(
        &self,
        function: &'a MirFunction,
        id: BasicBlockId,
    ) -> Result<&'a BasicBlock, ExecutionError> {
        for (key, block) in function.blocks() {
            self.attempt.work(1)?;
            if key == id {
                return Ok(block);
            }
        }
        Err(mismatch())
    }

    fn site(
        &self,
        location: SourceLocation,
        role: Role,
        span: Span,
        expr: Option<&TypedExpr>,
    ) -> Result<usize, ExecutionError> {
        let mut site_ordinal = None;
        for site in self.contract.sites() {
            self.attempt.work(1)?;
            if (
                site.function,
                site.block,
                site.statement,
                site.role,
                site.origin,
            ) == (
                location.function,
                location.block,
                location.statement,
                role,
                span,
            ) {
                check(self.attempt, || {
                    site_ordinal.replace(site.ordinal).is_none()
                })?;
            }
        }
        let ordinal = site_ordinal.ok_or_else(mismatch)?;
        if let Some(expr) = expr {
            let mut pointer = None;
            for &(candidate, site) in self.contract.expressions() {
                self.attempt.work(1)?;
                if std::ptr::eq(candidate, expr) {
                    check(self.attempt, || pointer.replace(site).is_none())?;
                }
            }
            check(self.attempt, || pointer == Some(ordinal))?;
        }
        Ok(ordinal)
    }

    fn operation(&self, function: FunctionId, ordinal: usize) -> Result<u32, ExecutionError> {
        let mut position = None;
        for (index, candidate) in self.contract.functions().iter().enumerate() {
            self.attempt.work(1)?;
            if *candidate == function {
                check(self.attempt, || position.replace(index).is_none())?;
            }
        }
        // The core has an Entry before the sites of each preceding function
        // and another Entry before this function's first site.
        ordinal
            .checked_add(position.ok_or_else(mismatch)?)
            .and_then(|index| index.checked_add(1))
            .and_then(|index| u32::try_from(index).ok())
            .ok_or_else(mismatch)
    }

    fn value_read(
        &self,
        argument: &TypedExpr,
        owner: LocalId,
        owner_value: CalleeValue,
    ) -> Result<CalleeValue, ExecutionError> {
        let attempt = self.attempt;
        attempt.work(1)?;
        let (
            ExprKind::CopyFieldRead {
                owner: source,
                record,
                field,
            },
            ExprType::Range(ty),
            CalleeValue::Record(runtime_record, fields),
        ) = (&argument.kind, argument.ty, owner_value)
        else {
            return Err(mismatch());
        };
        check(attempt, || {
            *source == Place::Local(owner) && *record == runtime_record
        })?;
        attempt.work(1)?;
        let definition = self
            .contract
            .executable
            .program
            .fields()
            .get(field.0)
            .ok_or_else(mismatch)?;
        check(attempt, || {
            (definition.id, definition.record, definition.ty)
                == (*field, *record, ValueType::Range(ty))
        })?;
        let mut value = None;
        for (id, nominal, number) in fields {
            attempt.work(1)?;
            if id == *field {
                check(attempt, || nominal == ty && value.replace(number).is_none())?;
            }
        }
        Ok(CalleeValue::Range(ty, value.ok_or_else(mismatch)?))
    }

    fn returned_value(
        &self,
        callee: FunctionId,
        frame_id: u32,
        argument: CalleeValue,
    ) -> Result<(StepFrame, Origin, u32, CalleeValue), ExecutionError> {
        let attempt = self.attempt;
        let executable = self.contract.executable;
        attempt.work(1)?;
        let CalleeValue::Range(ty, input) = argument else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let signature = executable
            .program
            .functions()
            .get(callee.0)
            .and_then(crate::hir::Function::as_ordinary)
            .ok_or_else(mismatch)?;
        check(attempt, || {
            signature.id == callee && signature.return_type == Some(ValueType::Range(ty))
        })?;
        attempt.work(1)?;
        let [parameter] = signature.parameters.as_slice() else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let definition = executable
            .program
            .parameters()
            .get(parameter.0)
            .ok_or_else(mismatch)?;
        check(attempt, || {
            (definition.id, definition.function, definition.ty)
                == (
                    *parameter,
                    callee,
                    ParameterType::Value(ValueType::Range(ty)),
                )
        })?;
        let mir = executable.function_with_work(callee, || attempt.work(1))?;
        check(attempt, || {
            mir.blocks().len() == 1 && mir.cleanup.is_none() && mir.temporaries.is_none()
        })?;
        let block_id = mir.entry();
        let block = self.block(mir, block_id)?;
        check(attempt, || block.statements().is_empty())?;
        attempt.work(1)?;
        let Terminator::Return { value } = block.terminator() else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        } = &value.kind
        else {
            return Err(mismatch());
        };
        check(attempt, || {
            value.ty == ExprType::Range(ty)
                && left.ty == value.ty
                && matches!(&left.kind, ExprKind::Parameter(id) if id == parameter)
        })?;
        attempt.work(1)?;
        let (ExprKind::IntegerLiteral(delta), ExprType::IntegerLiteral) = (&right.kind, right.ty)
        else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let range = executable.program.ranges().get(ty.0).ok_or_else(mismatch)?;
        let result = i128::from(input)
            .checked_sub(i128::from(*delta))
            .ok_or_else(mismatch)?;
        check(attempt, || {
            range.id == ty
                && (range.min..=range.max).contains(&input)
                && (i128::from(range.min)..=i128::from(range.max)).contains(&result)
        })?;
        let origin = executable.origin_with_work(callee, block_id, || attempt.work(1))?;
        let location = SourceLocation {
            function: callee,
            block: block_id,
            statement: 0,
        };
        let ordinal = self.site(location, Role::Terminator, origin.span, None)?;
        for expr in [value, left.as_ref(), right.as_ref()] {
            self.site(location, Role::Expression, expr.span, Some(expr))?;
        }
        let operation = self.operation(callee, ordinal)?;
        let frame = StepFrame {
            frame: frame_id,
            function: callee,
            block: block_id,
            parameter: *parameter,
            parameter_capacity: 1,
            parameter_value: Some(argument),
        };
        let result = CalleeValue::Range(ty, i64::try_from(result).map_err(|_| mismatch())?);
        Ok((frame, origin, operation, result))
    }
}

fn state_matches(
    attempt: &Attempt<'_>,
    actual: &StepEntryState,
    expected: &StepEntryState,
) -> Result<(), ExecutionError> {
    check(attempt, || actual.frame == expected.frame)?;
    check(attempt, || {
        actual.argument_completion == expected.argument_completion
    })?;
    check(attempt, || actual.next.local == expected.next.local)?;
    check(attempt, || {
        actual.next.local_state == expected.next.local_state
    })?;
    let (a, b) = (&actual.next.machine, &expected.next.machine);
    check(attempt, || a.block == b.block)?;
    check(attempt, || a.slot_value == b.slot_value)?;
    check(attempt, || a.predicate == b.predicate)?;
    check(attempt, || a.pending_predicate == b.pending_predicate)?;
    let (a, b) = (&a.machine, &b.machine);
    for (actual, expected) in a.queue.iter().zip(&b.queue) {
        check(attempt, || actual == expected)?;
    }
    for (actual, expected) in a.values.iter().zip(&b.values) {
        check(attempt, || actual == expected)?;
    }
    check(attempt, || a.queue_len == b.queue_len)?;
    check(attempt, || a.queue_capacity == b.queue_capacity)?;
    check(attempt, || a.frame_count == b.frame_count)?;
    check(attempt, || a.frame_capacity == b.frame_capacity)?;
    check(attempt, || a.slot_count == b.slot_count)?;
    check(attempt, || a.slot_capacity == b.slot_capacity)?;
    check(attempt, || a.statement_cursor == b.statement_cursor)?;
    check(attempt, || a.values_len == b.values_len)?;
    check(attempt, || a.values_capacity == b.values_capacity)?;
    check(attempt, || a.held == b.held)?;
    check(attempt, || a.left_operand == b.left_operand)?;
    check(attempt, || a.steps == b.steps)?;
    check(attempt, || a.storage == b.storage)
}

struct CheckedCommit {
    task: NextTask,
    destination: CommitDestination,
    occurrence: u8,
}

struct BeforeCall {
    occurrence: u8,
    frame: u32,
    record: CalleeValue,
    // This is the fuel after the argument and invocation gates, before the
    // callee's own Return terminator and its operand are reached.
    entry_fuel: u64,
}

fn reused_input(
    attempt: &Attempt<'_>,
    reused: &ReusedNext,
    commit: NextTask,
    call: NextTask,
    destination: CommitDestination,
    unit: u64,
) -> Result<BeforeCall, ExecutionError> {
    attempt.work(1)?;
    let endpoint = reused.rows.last().ok_or_else(mismatch)?;
    let vacancy = endpoint.after.vacancy.ok_or_else(mismatch)?;
    let carried = endpoint.after.backedge.commit.publication;
    check(attempt, || {
        carried == Some(vacancy)
            && endpoint.before.vacancy == Some(vacancy)
            && vacancy.request_id == attempt.request_identity()
            && vacancy.attempt_id == attempt.identity()
            && vacancy.root == attempt.root()
            && vacancy.frame == destination.frame
            && vacancy.local == destination.local
            && vacancy.block == destination.block
            && vacancy.origin == destination.origin
            && u32::try_from(vacancy.operation).ok() == Some(commit.operation)
            && vacancy.occurrence != 0
            && vacancy.occurrence == reused.predecessor()
    })?;
    let after_call_fuel = endpoint.after.backedge.commit.machine;
    let machine = after_call_fuel.next.machine.machine;
    check(attempt, || {
        endpoint.phase == ReusePhase::InitializerFuel
            && endpoint.origin == destination.origin
            && endpoint.task == call
            && endpoint.gate
                == Some(CalleeGate {
                    kind: NextGate::Fuel,
                    prospective: machine.steps,
                })
            && after_call_fuel.frame.is_none()
            && after_call_fuel.next.local == destination.local
            && after_call_fuel.next.local_state == FirstNextSlot::Uninitialized
            && after_call_fuel.next.machine.block == destination.block
            && machine.queue_len == 2
            && machine.queue
                == [
                    Some(NextTask {
                        kind: NextTaskKind::Drive,
                        payload: NextPayload::None,
                        ..commit
                    }),
                    Some(commit),
                    None,
                    None,
                    None,
                    None,
                ]
            && machine.values_len == 0
    })?;
    let mut before = after_call_fuel;
    before.next.machine.machine.steps = machine.steps.checked_sub(unit).ok_or_else(mismatch)?;
    state_matches(attempt, &endpoint.before.backedge.commit.machine, &before)?;
    attempt.work(1)?;
    let occurrence = vacancy.occurrence.checked_add(1).ok_or_else(mismatch)?;
    // The checked prefix entered root frame 0 and seed frame 1 before
    // the first step. The next step gets the next monotonically issued ID.
    let frame = u32::from(occurrence).checked_add(1).ok_or_else(mismatch)?;
    // One gate visits the argument and one gate enters the callee. The
    // initializer's own gate is already committed in this checked endpoint.
    let entry_fuel = machine
        .steps
        .checked_add(unit)
        .and_then(|steps| steps.checked_add(unit))
        .ok_or_else(mismatch)?;
    Ok(BeforeCall {
        occurrence,
        frame,
        record: after_call_fuel.next.machine.slot_value,
        entry_fuel,
    })
}

fn expected_commit(
    admitted: &AdmittedAttempt<'_, '_>,
    step: &StepBody,
    returned: &StepBodyRow,
    input: &StepEntryState,
    reused: Option<&ReusedNext>,
) -> Result<CheckedCommit, ExecutionError> {
    let attempt = admitted.attempt();
    let root = attempt.root();
    let source = Original {
        attempt,
        contract: admitted.contract(),
    };
    let contract = source.contract;
    let executable = contract.executable;
    check(attempt, || {
        root == FunctionId(2) && contract.entry() == root
    })?;
    let mir = executable.function_with_work(root, || attempt.work(1))?;
    check(attempt, || {
        mir.cleanup.is_none() && mir.temporaries.is_none()
    })?;
    let entry = source.block(mir, mir.entry())?;
    attempt.work(1)?;
    let [Statement::Let { local: owner, .. }] = entry.statements() else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let Terminator::Goto { target: header } = entry.terminator() else {
        return Err(mismatch());
    };
    let header = source.block(mir, *header)?;
    check(attempt, || header.statements().is_empty())?;
    attempt.work(1)?;
    let Terminator::Branch {
        then_target,
        else_target,
        ..
    } = header.terminator()
    else {
        return Err(mismatch());
    };
    check(attempt, || then_target != else_target)?;
    // The already checked original-MIR loop-entry projection supplies the
    // taken edge. Resolve its exact block, Let and continuation again here.
    let body = source.block(mir, *then_target)?;
    attempt.work(1)?;
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = body.statements()
    else {
        return Err(mismatch());
    };
    check(attempt, || {
        local != owner && matches!(body.terminator(), Terminator::Branch { .. })
    })?;
    attempt.work(1)?;
    let declaration = executable
        .program
        .locals()
        .get(local.0)
        .ok_or_else(mismatch)?;
    check(attempt, || {
        (
            declaration.id,
            declaration.function,
            ExprType::from(declaration.ty),
        ) == (*local, root, initializer.ty)
    })?;
    attempt.work(1)?;
    let (
        ExprKind::Call {
            function: callee,
            arguments,
        },
        ExprType::Range(ty),
    ) = (&initializer.kind, initializer.ty)
    else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let [argument] = arguments.as_slice() else {
        return Err(mismatch());
    };
    check(attempt, || *callee != root && argument.ty == initializer.ty)?;

    let location = SourceLocation {
        function: root,
        block: *then_target,
        statement: 0,
    };
    let origin = Origin {
        span: *span,
        kind: OriginKind::Statement,
    };
    let statement = source.site(location, Role::Statement, *span, None)?;
    let call = source.site(
        location,
        Role::Expression,
        initializer.span,
        Some(initializer),
    )?;
    let operand = source.site(location, Role::Expression, argument.span, Some(argument))?;
    let continuation = body.statements().len();
    let next_origin = executable.origin_with_work(root, *then_target, || attempt.work(1))?;
    let branch = source.site(
        SourceLocation {
            statement: continuation,
            ..location
        },
        Role::Terminator,
        next_origin.span,
        None,
    )?;
    check(attempt, || {
        statement.checked_add(1) == Some(call)
            && call.checked_add(1) == Some(operand)
            && operand.checked_add(1) == Some(branch)
    })?;
    let operation = source.operation(root, statement)?;

    let destination = CommitDestination {
        function: root,
        block: *then_target,
        statement: location.statement,
        origin,
        frame: 0,
        local: *local,
        continuation_block: *then_target,
        continuation_statement: continuation,
    };
    let drive = NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        kind: NextTaskKind::Drive,
        frame: destination.frame,
        operation,
        nominal_ordinal: None,
        origin: origin.span,
        expression: None,
        depth: 0,
        payload: NextPayload::None,
    };
    let commit = NextTask {
        kind: NextTaskKind::Commit,
        payload: NextPayload::Commit(destination),
        ..drive
    };
    // Bind this value to the source field of the already checked caller
    // record. Neither the queued destination nor the returned value selects
    // that field or the callee's return operand.
    let fuel = contract.schema().fuel_unit();
    let call_task = NextTask {
        kind: NextTaskKind::Eval,
        operation: source.operation(root, call)?,
        expression: Some(initializer.span),
        depth: 1,
        ..drive
    };
    let before = match reused {
        Some(boundary) => reused_input(attempt, boundary, commit, call_task, destination, fuel)?,
        None => BeforeCall {
            occurrence: 1,
            frame: 2,
            record: returned.before.next.machine.slot_value,
            entry_fuel: fuel.checked_mul(17).ok_or_else(mismatch)?,
        },
    };
    check(attempt, || before.occurrence == step.occurrence())?;
    let record = before.record;
    let argument = source.value_read(argument, *owner, record)?;
    let (frame, return_origin, return_operation, result) =
        source.returned_value(*callee, before.frame, argument)?;
    check(
        attempt,
        || matches!(result, CalleeValue::Range(actual, _) if actual == ty),
    )?;
    let return_task = NextTask {
        kind: NextTaskKind::Return,
        frame: frame.frame,
        operation: return_operation,
        origin: return_origin.span,
        ..drive
    };
    check(attempt, || {
        returned.phase == StepBodyPhase::RetireFrame
            && returned.task == return_task
            && returned.origin == return_origin
            && returned.gate.is_none()
    })?;

    let schedule = contract.schedule().machine;
    let storage = [(0, 2_u64), (1, 6), (2, 2), (3, 2), (5, 2)]
        .into_iter()
        .try_fold(0_u64, |sum, (index, capacity)| {
            attempt.work(1)?;
            let bytes = u64::try_from(schedule[index]).map_err(|_| mismatch())?;
            sum.checked_add(bytes.checked_mul(capacity).ok_or_else(mismatch)?)
                .ok_or_else(mismatch)
        })?;
    // This retained callee's Return terminator and the three checked
    // operand nodes each have one fuel gate after entry.
    let result_fuel = fuel.checked_mul(4).ok_or_else(mismatch)?;
    let steps = before
        .entry_fuel
        .checked_add(result_fuel)
        .ok_or_else(mismatch)?;
    let ready = StepEntryState {
        next: FirstNextState {
            machine: LoopEntryState {
                machine: CalleeState {
                    queue: [Some(drive), Some(commit), None, None, None, None],
                    queue_len: 2,
                    queue_capacity: 6,
                    frame_count: 1,
                    frame_capacity: 2,
                    slot_count: 2,
                    slot_capacity: 2,
                    statement_cursor: u8::try_from(continuation).map_err(|_| mismatch())?,
                    values: [Some(result), None],
                    values_len: 1,
                    values_capacity: 2,
                    held: None,
                    left_operand: None,
                    steps,
                    storage,
                },
                block: *then_target,
                slot_value: record,
                predicate: None,
                pending_predicate: None,
            },
            local: *local,
            local_state: FirstNextSlot::Uninitialized,
        },
        frame: None,
        argument_completion: false,
    };
    let mut before_retirement = ready;
    before_retirement.frame = Some(frame);
    before_retirement.next.machine.machine.frame_count = 2;
    let slot_bytes = u64::try_from(schedule[3]).map_err(|_| mismatch())?;
    before_retirement.next.machine.machine.storage =
        storage.checked_add(slot_bytes).ok_or_else(mismatch)?;
    state_matches(attempt, &returned.before, &before_retirement)?;
    state_matches(attempt, &returned.after, &ready)?;
    state_matches(attempt, input, &ready)?;
    Ok(CheckedCommit {
        task: commit,
        destination,
        occurrence: before.occurrence,
    })
}

pub(super) fn consume(
    admitted: &AdmittedAttempt<'_, '_>,
    step: &StepBody,
    input: &mut StepEntryState,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<ScalarCommit, ExecutionError> {
    consume_with_prefix(admitted, step, input, cleanup, None)
}

pub(super) fn consume_reused(
    admitted: &AdmittedAttempt<'_, '_>,
    reused: &ReusedNext,
    step: &StepBody,
    input: &mut StepEntryState,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<ScalarCommit, ExecutionError> {
    reused.require(admitted)?;
    consume_with_prefix(admitted, step, input, cleanup, Some(reused))
}

fn consume_with_prefix(
    admitted: &AdmittedAttempt<'_, '_>,
    step: &StepBody,
    input: &mut StepEntryState,
    cleanup: &mut CleanupScope<'_, '_>,
    reused: Option<&ReusedNext>,
) -> Result<ScalarCommit, ExecutionError> {
    let attempt = admitted.attempt();
    step.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    consume_inner(admitted, step, input, cleanup, reused).map_err(|error| attempt.fail(error))
}

/// Test probe: exercise the same guard without acquiring or consuming the
/// continuation. A rejected observation remains terminal after restoration.
pub(super) fn validate_destination(
    admitted: &AdmittedAttempt<'_, '_>,
    step: &StepBody,
    input: &StepEntryState,
) -> Result<(), ExecutionError> {
    step.require(admitted)?;
    guarded_destination(admitted, step, input, None).map(|_| ())
}

pub(super) fn validate_reused_destination(
    admitted: &AdmittedAttempt<'_, '_>,
    reused: &ReusedNext,
    step: &StepBody,
    input: &StepEntryState,
) -> Result<(), ExecutionError> {
    reused.require(admitted)?;
    step.require(admitted)?;
    guarded_destination(admitted, step, input, Some(reused)).map(|_| ())
}

fn guarded_destination(
    admitted: &AdmittedAttempt<'_, '_>,
    step: &StepBody,
    input: &StepEntryState,
    reused: Option<&ReusedNext>,
) -> Result<CheckedCommit, ExecutionError> {
    let attempt = admitted.attempt();
    attempt.work(1)?;
    let returned = step.rows.last().ok_or_else(|| attempt.fail(mismatch()))?;
    expected_commit(admitted, step, returned, input, reused).map_err(|error| attempt.fail(error))
}

fn consume_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    step: &StepBody,
    input: &mut StepEntryState,
    cleanup: &mut CleanupScope<'_, '_>,
    reused: Option<&ReusedNext>,
) -> Result<ScalarCommit, ExecutionError> {
    use ScalarCommitPhase::*;
    let attempt = admitted.attempt();
    // This guard precedes the candidate allocation, the one-shot claim, and
    // every queue or value change. All mismatches poison the same attempt.
    let CheckedCommit {
        task,
        destination,
        occurrence,
    } = guarded_destination(admitted, step, input, reused)?;
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, ROWS, cleanup)?;
    step.claim_scalar(admitted)?;

    let mut state = ScalarCommitState {
        machine: *input,
        publication: None,
    };
    let mut emit = |phase, after, gate| -> Result<(), ExecutionError> {
        check(attempt, || rows.len() < rows.capacity())?;
        rows.push(ScalarCommitRow {
            phase,
            task,
            origin: destination.origin,
            before: state,
            after,
            gate,
        });
        state = after;
        Ok(())
    };
    let mut after = ScalarCommitState {
        machine: *input,
        publication: None,
    };
    let machine = &mut after.machine.next.machine.machine;
    let top = machine.queue_len.checked_sub(1).ok_or_else(mismatch)?;
    let queued = machine
        .queue
        .get_mut(usize::from(top))
        .ok_or_else(mismatch)?;
    check(attempt, || *queued == Some(task))?;
    *queued = None;
    machine.queue_len = top;
    emit(PopCommit, after, None)?;

    let machine = &mut after.machine.next.machine.machine;
    let top = machine.values_len.checked_sub(1).ok_or_else(mismatch)?;
    let payload = machine
        .values
        .get_mut(usize::from(top))
        .ok_or_else(mismatch)?;
    attempt.work(1)?;
    machine.held = Some(payload.take().ok_or_else(mismatch)?);
    machine.values_len = top;
    emit(TakeValue, after, None)?;
    emit(
        ReservePublication,
        after,
        Some(CalleeGate {
            kind: NextGate::Storage,
            prospective: after.machine.next.machine.machine.storage,
        }),
    )?;

    let value = after
        .machine
        .next
        .machine
        .machine
        .held
        .take()
        .ok_or_else(mismatch)?;
    after.machine.next.local_state = FirstNextSlot::Available(value);
    after.publication = Some(LocalPublication {
        request_id: task.request_id,
        attempt_id: task.attempt_id,
        root: task.root,
        frame: destination.frame,
        local: destination.local,
        block: destination.block,
        operation: usize::try_from(task.operation).map_err(|_| mismatch())?,
        origin: destination.origin,
        occurrence,
        value,
    });
    emit(PublishLocal, after, None)?;
    *input = after.machine;
    Ok(ScalarCommit {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        rows,
    })
}

/// Check the retained post-guard transitions without allocating a peer table
/// or reusing the producer's queue/slot mutations.
pub(super) fn validate_publication(
    admitted: &AdmittedAttempt<'_, '_>,
    reused: &ReusedNext,
    step: &StepBody,
    proposal: &ScalarCommit,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    reused.require(admitted)?;
    step.require(admitted)?;
    proposal.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    publication_inner(admitted, Some(reused), step, &proposal.rows, None)
        .map(|_| ())
        .map_err(|error| attempt.fail(error))
}

pub(super) struct CheckedFirstScalarCommit {
    pub(super) receiver: NextTask,
    pub(super) drive: NextTask,
    pub(super) invoke: NextTask,
    pub(super) returned: NextTask,
    pub(super) publication: LocalPublication,
    pub(super) storage: u64,
}

pub(super) fn validate_first_publication(
    admitted: &AdmittedAttempt<'_, '_>,
    returned: &CheckedFirstStepReturn<'_>,
    step: &StepBody,
    proposal: &ScalarCommit,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<CheckedFirstScalarCommit, ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        step.require(admitted)?;
        proposal.require(admitted)?;
        cleanup.require_attempt(attempt)?;
        let (occurrence, invoke, [.., retire]) = returned.evidence(admitted)?;
        check(attempt, || {
            step.rows
                .last()
                .is_some_and(|row| std::ptr::eq(row, retire))
        })?;
        let start = &retire.after;
        let machine = start.next.machine.machine;
        let publication = publication_inner(admitted, None, step, &proposal.rows, Some(start))?;
        check(attempt, || occurrence == publication.occurrence)?;
        Ok(CheckedFirstScalarCommit {
            receiver: machine.queue[1].ok_or_else(mismatch)?,
            drive: machine.queue[0].ok_or_else(mismatch)?,
            invoke,
            returned: retire.task,
            publication,
            storage: machine.storage,
        })
    })()
    .map_err(|error| attempt.fail(error))
}

fn publication_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    reused: Option<&ReusedNext>,
    step: &StepBody,
    rows: &[ScalarCommitRow],
    checked_start: Option<&StepEntryState>,
) -> Result<LocalPublication, ExecutionError> {
    use ScalarCommitPhase::*;
    let attempt = admitted.attempt();
    attempt.work(1)?;
    let [pop, take, reserve, store] = rows else {
        return Err(mismatch());
    };
    let start = checked_start.copied().unwrap_or(pop.before.machine);
    let CheckedCommit {
        task,
        destination,
        occurrence,
    } = guarded_destination(admitted, step, &start, reused)?;

    if let Some(reused) = reused {
        attempt.work(1)?;
        let endpoint = reused.rows.last().ok_or_else(mismatch)?;
        let old = endpoint.after.vacancy.ok_or_else(mismatch)?;
        check(attempt, || {
            old.occurrence.checked_add(1) == Some(occurrence)
        })?;
    }
    let machine = start.next.machine.machine;
    let [Some(value), None] = machine.values else {
        return Err(mismatch());
    };
    let published = LocalPublication {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        frame: destination.frame,
        local: destination.local,
        block: destination.block,
        operation: usize::try_from(task.operation).map_err(|_| mismatch())?,
        origin: destination.origin,
        occurrence,
        value,
    };
    let mut popped = start;
    popped.next.machine.machine = CalleeState {
        queue: [machine.queue[0], None, None, None, None, None],
        queue_len: 1,
        ..machine
    };
    let mut detached = popped;
    detached.next.machine.machine = CalleeState {
        values: [None; 2],
        values_len: 0,
        held: Some(value),
        ..popped.next.machine.machine
    };
    let mut stored = detached;
    stored.next.machine.machine.held = None;
    stored.next.local_state = FirstNextSlot::Available(value);
    let gate = CalleeGate {
        kind: NextGate::Storage,
        prospective: machine.storage,
    };
    for (row, phase, prior, next, expected_gate, publication) in [
        (pop, PopCommit, &start, &popped, None, None),
        (take, TakeValue, &popped, &detached, None, None),
        (
            reserve,
            ReservePublication,
            &detached,
            &detached,
            Some(gate),
            None,
        ),
        (
            store,
            PublishLocal,
            &detached,
            &stored,
            None,
            Some(published),
        ),
    ] {
        check(attempt, || {
            row.phase == phase
                && row.task == task
                && row.origin == destination.origin
                && row.gate == expected_gate
                && row.before.publication.is_none()
                && row.after.publication == publication
        })?;
        state_matches(attempt, &row.before.machine, prior)?;
        state_matches(attempt, &row.after.machine, next)?;
    }
    Ok(published)
}
