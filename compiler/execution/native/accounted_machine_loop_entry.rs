//! Compute's first loop header, through the selected body Drive.
//!
//! The producer follows the cloned core and the checked first Commit. The
//! checker resolves the initial record and both header edges from original
//! MIR and Contract. The chosen body is queued here. Its Let is not reached.

use super::super::contract::{Contract, Role};
use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{CalleeGate, CalleeState, CalleeValue};
use super::accounted_machine_commit::{CommitPhase, CommitRow};
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanBlock, PlanFunction, PlanOperation, PlanRole};
use crate::ast::BinaryOp;
use crate::hir::{
    ExprKind, ExprType, FieldId, FunctionId, Place, RangeTypeId, TypedExpr, ValueType,
};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Origin, Statement, Terminator};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original compute loop entry")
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
pub(super) enum LoopEntryPhase {
    PopTask,
    Fuel,
    Depth,
    QueueTask,
    ReadField,
    PublishValue,
    TakeRight,
    TakeLeft,
    Compare,
    PublishPredicate,
    TakePredicate,
    SelectBlock,
    QueueSelectedDrive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LoopEntryState {
    pub(super) machine: CalleeState,
    pub(super) block: BasicBlockId,
    pub(super) slot_value: CalleeValue,
    /// Bool when the comparison result occupies the machine's value stack.
    pub(super) predicate: Option<bool>,
    /// Detached Bool during publication or Select, outside machine storage.
    pub(super) pending_predicate: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LoopEntryRow {
    pub(super) phase: LoopEntryPhase,
    pub(super) task: NextTask,
    pub(super) origin: Origin,
    pub(super) before: LoopEntryState,
    pub(super) after: LoopEntryState,
    pub(super) gate: Option<CalleeGate>,
}

pub(super) struct LoopEntry {
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    executable: *const CheckedExecutable,
    pub(super) rows: Vec<LoopEntryRow>,
}

impl LoopEntry {
    pub(super) fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        if self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || !std::ptr::eq(self.executable, admitted.contract().executable)
        {
            return Err(ExecutionError::integrity("N1 foreign compute loop entry"));
        }
        Ok(())
    }
}

fn operation(
    attempt: &Attempt<'_>,
    operations: &[PlanOperation],
    block: BasicBlockId,
    role: PlanRole,
    span: Span,
) -> Result<u32, ExecutionError> {
    let mut found = None;
    for (index, operation) in operations.iter().enumerate() {
        attempt.work(1)?;
        if (
            operation.function,
            operation.block,
            operation.statement,
            operation.role,
            operation.origin,
        ) == (attempt.root(), block, 0, role, span)
        {
            equal(attempt, found.replace(index), None)?;
        }
    }
    u32::try_from(found.ok_or_else(mismatch)?).map_err(|_| mismatch())
}

fn plan_block<'a>(
    attempt: &Attempt<'_>,
    function: &'a PlanFunction,
    id: BasicBlockId,
) -> Result<&'a PlanBlock, ExecutionError> {
    let mut found = None;
    for block in &function.blocks {
        attempt.work(1)?;
        if block.id == id {
            equal(attempt, found.replace(block).is_none(), true)?;
        }
    }
    found.ok_or_else(mismatch)
}

struct Producer<'a, 'b> {
    attempt: &'a Attempt<'b>,
    state: LoopEntryState,
    rows: Vec<LoopEntryRow>,
    origin: Origin,
    fuel: u64,
}

impl Producer<'_, '_> {
    fn emit(
        &mut self,
        phase: LoopEntryPhase,
        task: NextTask,
        after: LoopEntryState,
        gate: Option<CalleeGate>,
    ) -> Result<(), ExecutionError> {
        self.attempt.work(1)?;
        if self.rows.len() == self.rows.capacity() {
            return Err(mismatch());
        }
        self.rows.push(LoopEntryRow {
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

    fn pop(&mut self, expected: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let index = after
            .machine
            .queue_len
            .checked_sub(1)
            .ok_or_else(mismatch)?;
        let queued = after
            .machine
            .queue
            .get_mut(usize::from(index))
            .ok_or_else(mismatch)?;
        equal(self.attempt, *queued, Some(expected))?;
        *queued = None;
        after.machine.queue_len = index;
        self.emit(LoopEntryPhase::PopTask, expected, after, None)
    }

    fn push(
        &mut self,
        task: NextTask,
        queued: NextTask,
        phase: LoopEntryPhase,
    ) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let len = after.machine.queue_len;
        equal(self.attempt, len < after.machine.queue_capacity, true)?;
        let slot = after
            .machine
            .queue
            .get_mut(usize::from(len))
            .ok_or_else(mismatch)?;
        equal(self.attempt, *slot, None)?;
        *slot = Some(queued);
        after.machine.queue_len = len.checked_add(1).ok_or_else(mismatch)?;
        self.emit(phase, task, after, None)
    }

    fn charge(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let steps = after
            .machine
            .steps
            .checked_add(self.fuel)
            .ok_or_else(mismatch)?;
        after.machine.steps = steps;
        self.emit(
            LoopEntryPhase::Fuel,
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
            LoopEntryPhase::Depth,
            task,
            self.state,
            Some(CalleeGate {
                kind: NextGate::ExpressionDepth,
                prospective: u64::from(task.depth),
            }),
        )
    }

    fn value(&mut self, task: NextTask, value: CalleeValue) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let len = after.machine.values_len;
        equal(self.attempt, len < after.machine.values_capacity, true)?;
        let slot = after
            .machine
            .values
            .get_mut(usize::from(len))
            .ok_or_else(mismatch)?;
        equal(self.attempt, *slot, None)?;
        *slot = Some(value);
        after.machine.values_len = len.checked_add(1).ok_or_else(mismatch)?;
        after.machine.held = None;
        self.emit(
            LoopEntryPhase::PublishValue,
            task,
            after,
            Some(CalleeGate {
                kind: NextGate::Storage,
                prospective: after.machine.storage,
            }),
        )
    }
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    commit: &CommitRow,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<LoopEntry, ExecutionError> {
    cleanup.require_attempt(admitted.attempt())?;
    admitted
        .attempt()
        .require_executable(admitted.contract().executable)?;
    build_inner(admitted, commit, functions, operations, cleanup)
        .map_err(|error| admitted.attempt().fail(error))
}

/// Select an original Contract site using its full static identity. Only the
/// root's operations are in this segment, so the implicit entry contributes
/// exactly one operation to its Contract ordinals.
fn source_site(
    attempt: &Attempt<'_>,
    contract: &Contract<'_>,
    block: BasicBlockId,
    statement: usize,
    role: Role,
    span: Span,
    expression: Option<&TypedExpr>,
) -> Result<u32, ExecutionError> {
    attempt.work(1)?;
    if contract.functions().first() != Some(&attempt.root()) {
        return Err(mismatch());
    }
    let mut found = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if (
            site.function,
            site.block,
            site.statement,
            site.role,
            site.origin,
        ) == (attempt.root(), block, statement, role, span)
        {
            equal(attempt, found.replace(site.ordinal), None)?;
        }
    }
    let ordinal = found.ok_or_else(mismatch)?;
    if let Some(expression) = expression {
        let mut found = false;
        for &(actual, index) in contract.expressions() {
            attempt.work(1)?;
            if std::ptr::eq(actual, expression) {
                equal(attempt, found, false)?;
                equal(attempt, index, ordinal)?;
                found = true;
            }
        }
        equal(attempt, found, true)?;
    }
    u32::try_from(ordinal.checked_add(1).ok_or_else(mismatch)?).map_err(|_| mismatch())
}

#[derive(Clone, Copy)]
struct Original {
    enter_header: NextTask,
    condition: NextTask,
    left: NextTask,
    right: NextTask,
    binary: NextTask,
    select: NextTask,
    entry_origin: Origin,
    origin: Origin,
    header: BasicBlockId,
    then_target: BasicBlockId,
    else_target: BasicBlockId,
    minimum: i64,
    field_value: (RangeTypeId, i64),
    record: CalleeValue,
    fuel: u64,
    storage: u64,
}

fn original(admitted: &AdmittedAttempt<'_, '_>) -> Result<Original, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let executable = contract.executable;
    let root = attempt.root();
    equal(attempt, root, FunctionId(2))?;
    let mir = executable.function_with_work(root, || attempt.work(1))?;
    equal(attempt, mir.cleanup.is_none(), true)?;
    equal(attempt, mir.temporaries.is_none(), true)?;
    let entry_id = mir.entry();
    let mut entry = None;
    for (id, block) in mir.blocks() {
        attempt.work(1)?;
        if id == entry_id {
            equal(attempt, entry.replace(block).is_none(), true)?;
        }
    }
    let entry = entry.ok_or_else(mismatch)?;
    attempt.work(1)?;
    let [Statement::Let {
        local, initializer, ..
    }] = entry.statements()
    else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let Terminator::Goto { target: header } = entry.terminator() else {
        return Err(mismatch());
    };
    let entry_origin = executable.origin_with_work(root, entry_id, || attempt.work(1))?;
    let goto = source_site(
        attempt,
        contract,
        entry_id,
        1,
        Role::Terminator,
        entry_origin.span,
        None,
    )?;
    attempt.work(1)?;
    let ExprKind::Call {
        function: callee,
        arguments,
    } = &initializer.kind
    else {
        return Err(mismatch());
    };
    equal(attempt, arguments.is_empty(), true)?;
    let seed = executable.function_with_work(*callee, || attempt.work(1))?;
    equal(attempt, seed.cleanup.is_none(), true)?;
    equal(attempt, seed.temporaries.is_none(), true)?;
    let mut seed_return = None;
    for (id, block) in seed.blocks() {
        attempt.work(1)?;
        equal(attempt, id, seed.entry())?;
        equal(attempt, block.statements().is_empty(), true)?;
        attempt.work(1)?;
        let Terminator::Return { value } = block.terminator() else {
            return Err(mismatch());
        };
        equal(attempt, seed_return.replace(value).is_none(), true)?;
    }
    let seed_value = seed_return.ok_or_else(mismatch)?;
    attempt.work(1)?;
    let ExprKind::RecordConstruct { record, fields } = &seed_value.kind else {
        return Err(mismatch());
    };
    equal(attempt, fields.len(), 2)?;
    equal(attempt, initializer.ty, ExprType::Record(*record))?;
    equal(attempt, seed_value.ty, initializer.ty)?;
    attempt.work(1)?;
    let local_definition = executable
        .program
        .locals()
        .get(local.0)
        .ok_or_else(mismatch)?;
    equal(
        attempt,
        (
            local_definition.id,
            local_definition.function,
            local_definition.ty,
        ),
        (*local, root, ValueType::Record(*record)),
    )?;
    let mut built = [(FieldId(0), RangeTypeId(0), 0); 2];
    for (result, field) in built.iter_mut().zip(fields) {
        attempt.work(1)?;
        let (ExprKind::FormedRangeLiteral(value), ExprType::Range(ty)) =
            (&field.value.kind, field.value.ty)
        else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let field_definition = executable
            .program
            .fields()
            .get(field.field.0)
            .ok_or_else(mismatch)?;
        equal(
            attempt,
            (
                field_definition.id,
                field_definition.record,
                field_definition.ty,
            ),
            (field.field, *record, ValueType::Range(ty)),
        )?;
        attempt.work(1)?;
        let range = executable.program.ranges().get(ty.0).ok_or_else(mismatch)?;
        equal(attempt, range.id, ty)?;
        equal(attempt, (range.min..=range.max).contains(value), true)?;
        *result = (field.field, ty, *value);
    }
    equal(attempt, built[0].0 != built[1].0, true)?;

    let mut branch = None;
    for (id, block) in mir.blocks() {
        attempt.work(1)?;
        if id == *header {
            equal(attempt, branch.replace(block).is_none(), true)?;
        }
    }
    let branch = branch.ok_or_else(mismatch)?;
    equal(attempt, branch.statements().is_empty(), true)?;
    attempt.work(1)?;
    let Terminator::Branch {
        condition,
        then_target,
        else_target,
    } = branch.terminator()
    else {
        return Err(mismatch());
    };
    equal(attempt, *then_target != *else_target, true)?;
    let mut targets = [false; 2];
    for (id, _) in mir.blocks() {
        attempt.work(1)?;
        if id == *then_target {
            targets[0] = true;
        } else if id == *else_target {
            targets[1] = true;
        }
    }
    equal(attempt, targets, [true; 2])?;
    equal(attempt, condition.ty, ExprType::Bool)?;
    attempt.work(1)?;
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left,
        right,
    } = &condition.kind
    else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let ExprKind::IntegerLiteral(minimum) = &left.kind else {
        return Err(mismatch());
    };
    equal(attempt, left.ty, ExprType::IntegerLiteral)?;
    attempt.work(1)?;
    let ExprKind::CopyFieldRead {
        owner,
        record: owner_record,
        field,
    } = &right.kind
    else {
        return Err(mismatch());
    };
    equal(
        attempt,
        (*owner, *owner_record),
        (Place::Local(*local), *record),
    )?;
    let mut field_value = None;
    for (id, ty, value) in built {
        attempt.work(1)?;
        if id == *field {
            equal(attempt, field_value.replace((ty, value)), None)?;
        }
    }
    let (field_ty, field_number) = field_value.ok_or_else(mismatch)?;
    equal(attempt, right.ty, ExprType::Range(field_ty))?;

    let origin = executable.origin_with_work(root, *header, || attempt.work(1))?;
    let terminator = source_site(
        attempt,
        contract,
        *header,
        0,
        Role::Terminator,
        origin.span,
        None,
    )?;
    let make_task = |kind, operation, origin, expression, depth, payload| NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        kind,
        frame: 0,
        operation,
        nominal_ordinal: None,
        origin,
        expression,
        depth,
        payload,
    };
    let operand = |expression: &TypedExpr, depth| -> Result<NextTask, ExecutionError> {
        let id = source_site(
            attempt,
            contract,
            *header,
            0,
            Role::Expression,
            expression.span,
            Some(expression),
        )?;
        Ok(make_task(
            NextTaskKind::Eval,
            id,
            origin.span,
            Some(expression.span),
            depth,
            NextPayload::None,
        ))
    };
    let condition_task = operand(condition, 1)?;
    let binary = make_task(
        NextTaskKind::Binary,
        condition_task.operation,
        origin.span,
        Some(condition.span),
        0,
        NextPayload::Binary {
            op: BinaryOp::LessEqual,
            ty: ExprType::Bool,
        },
    );
    let schedule = contract.schedule().machine;
    let mut storage = 0_u64;
    for (index, capacity) in [(0, 2), (1, 6), (2, 2), (3, 1), (5, 2)] {
        attempt.work(1)?;
        let unit = u64::try_from(schedule[index]).map_err(|_| mismatch())?;
        storage = storage
            .checked_add(unit.checked_mul(capacity).ok_or_else(mismatch)?)
            .ok_or_else(mismatch)?;
    }
    Ok(Original {
        enter_header: make_task(
            NextTaskKind::Drive,
            goto,
            entry_origin.span,
            None,
            0,
            NextPayload::None,
        ),
        condition: condition_task,
        left: operand(left, 2)?,
        right: operand(right, 2)?,
        binary,
        select: make_task(
            NextTaskKind::Select,
            terminator,
            origin.span,
            None,
            0,
            NextPayload::Select {
                then_target: *then_target,
                else_target: *else_target,
            },
        ),
        entry_origin,
        origin,
        header: *header,
        then_target: *then_target,
        else_target: *else_target,
        minimum: *minimum,
        field_value: (field_ty, field_number),
        record: CalleeValue::Record(*record, built),
        fuel: contract.schema().fuel_unit(),
        storage,
    })
}

struct Checker<'a, 'b> {
    attempt: &'a Attempt<'b>,
    source: Original,
    rows: &'a [LoopEntryRow],
    cursor: usize,
    state: LoopEntryState,
}

fn compare_state(
    attempt: &Attempt<'_>,
    actual: LoopEntryState,
    expected: LoopEntryState,
) -> Result<(), ExecutionError> {
    equal(attempt, actual.block, expected.block)?;
    equal(attempt, actual.slot_value, expected.slot_value)?;
    equal(attempt, actual.predicate, expected.predicate)?;
    equal(
        attempt,
        actual.pending_predicate,
        expected.pending_predicate,
    )?;
    let a = actual.machine;
    let e = expected.machine;
    for (actual, expected) in a.queue.into_iter().zip(e.queue) {
        equal(attempt, actual, expected)?;
    }
    for (actual, expected) in a.values.into_iter().zip(e.values) {
        equal(attempt, actual, expected)?;
    }
    equal(attempt, a.queue_len, e.queue_len)?;
    equal(attempt, a.queue_capacity, e.queue_capacity)?;
    equal(attempt, a.frame_count, e.frame_count)?;
    equal(attempt, a.frame_capacity, e.frame_capacity)?;
    equal(attempt, a.slot_count, e.slot_count)?;
    equal(attempt, a.slot_capacity, e.slot_capacity)?;
    equal(attempt, a.statement_cursor, e.statement_cursor)?;
    equal(attempt, a.values_len, e.values_len)?;
    equal(attempt, a.values_capacity, e.values_capacity)?;
    equal(attempt, a.held, e.held)?;
    equal(attempt, a.left_operand, e.left_operand)?;
    equal(attempt, a.steps, e.steps)?;
    equal(attempt, a.storage, e.storage)
}

impl Checker<'_, '_> {
    fn next(
        &mut self,
        phase: LoopEntryPhase,
        task: NextTask,
        after: LoopEntryState,
        gate: Option<CalleeGate>,
    ) -> Result<(), ExecutionError> {
        self.attempt.work(1)?;
        let row = self.rows.get(self.cursor).ok_or_else(mismatch)?;
        equal(self.attempt, row.phase, phase)?;
        equal(self.attempt, row.task, task)?;
        let origin = if self.cursor == 0 {
            self.source.entry_origin
        } else {
            self.source.origin
        };
        equal(self.attempt, row.origin, origin)?;
        equal(self.attempt, row.gate, gate)?;
        compare_state(self.attempt, row.before, self.state)?;
        compare_state(self.attempt, row.after, after)?;
        self.cursor = self.cursor.checked_add(1).ok_or_else(mismatch)?;
        self.state = after;
        Ok(())
    }

    fn pop(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let mut found = None;
        for (index, queued) in after.machine.queue.iter_mut().enumerate().rev() {
            self.attempt.work(1)?;
            if let Some(queued) = queued.take() {
                equal(self.attempt, queued, task)?;
                found = Some(index);
                break;
            }
        }
        let index = found.ok_or_else(mismatch)?;
        after.machine.queue_len = u8::try_from(index).map_err(|_| mismatch())?;
        self.next(LoopEntryPhase::PopTask, task, after, None)
    }

    fn enqueue(
        &mut self,
        task: NextTask,
        queued: NextTask,
        phase: LoopEntryPhase,
    ) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let mut length = None;
        for (index, entry) in after.machine.queue.iter_mut().enumerate() {
            self.attempt.work(1)?;
            if entry.is_none() {
                equal(
                    self.attempt,
                    index < usize::from(after.machine.queue_capacity),
                    true,
                )?;
                *entry = Some(queued);
                length = Some(index + 1);
                break;
            }
        }
        after.machine.queue_len =
            u8::try_from(length.ok_or_else(mismatch)?).map_err(|_| mismatch())?;
        self.next(phase, task, after, None)
    }

    fn fuel(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        after.machine.steps = after
            .machine
            .steps
            .checked_add(self.source.fuel)
            .ok_or_else(mismatch)?;
        self.next(
            LoopEntryPhase::Fuel,
            task,
            after,
            Some(CalleeGate {
                kind: NextGate::Fuel,
                prospective: after.machine.steps,
            }),
        )
    }

    fn depth(&mut self, task: NextTask, depth: u64) -> Result<(), ExecutionError> {
        self.next(
            LoopEntryPhase::Depth,
            task,
            self.state,
            Some(CalleeGate {
                kind: NextGate::ExpressionDepth,
                prospective: depth,
            }),
        )
    }

    fn publish(
        &mut self,
        task: NextTask,
        phase: LoopEntryPhase,
        after: LoopEntryState,
    ) -> Result<(), ExecutionError> {
        self.next(
            phase,
            task,
            after,
            Some(CalleeGate {
                kind: NextGate::Storage,
                prospective: self.source.storage,
            }),
        )
    }
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &LoopEntry,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    proposal.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    validate_inner(admitted, &proposal.rows).map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    rows: &[LoopEntryRow],
) -> Result<(), ExecutionError> {
    use LoopEntryPhase::*;
    let attempt = admitted.attempt();
    let source = original(admitted)?;
    // Nine successful source fuel charges precede this header: root Entry,
    // Let, Call, seed Entry and Return, record expression and its two
    // operands, and the root entry Goto. The seed frame retired and the
    // record moved into the sole root slot during that checked prefix.
    let mut queue = [None; 6];
    queue[0] = Some(source.enter_header);
    let state = LoopEntryState {
        machine: CalleeState {
            queue,
            queue_len: 1,
            queue_capacity: 6,
            frame_count: 1,
            frame_capacity: 2,
            slot_count: 1,
            slot_capacity: 1,
            statement_cursor: 0,
            values: [None; 2],
            values_len: 0,
            values_capacity: 2,
            held: None,
            left_operand: None,
            steps: source.fuel.checked_mul(9).ok_or_else(mismatch)?,
            storage: source.storage,
        },
        block: source.header,
        slot_value: source.record,
        predicate: None,
        pending_predicate: None,
    };
    let Original {
        enter_header,
        condition,
        left,
        right,
        binary,
        select,
        minimum,
        field_value,
        then_target,
        else_target,
        ..
    } = source;
    let mut check = Checker {
        attempt,
        source,
        rows,
        cursor: 0,
        state,
    };
    check.pop(enter_header)?;
    check.fuel(enter_header)?;
    check.enqueue(enter_header, select, QueueTask)?;
    check.enqueue(enter_header, condition, QueueTask)?;

    check.pop(condition)?;
    check.fuel(condition)?;
    check.depth(condition, 1)?;
    for task in [binary, right, left] {
        check.enqueue(condition, task, QueueTask)?;
    }
    check.pop(left)?;
    check.fuel(left)?;
    check.depth(left, 2)?;
    let raw = CalleeValue::Raw(minimum);
    let range = CalleeValue::Range(field_value.0, field_value.1);
    let mut after = check.state;
    after.machine.values = [Some(raw), None];
    after.machine.values_len = 1;
    check.publish(left, PublishValue, after)?;

    check.pop(right)?;
    check.fuel(right)?;
    check.depth(right, 2)?;
    after = check.state;
    after.machine.held = Some(range);
    check.next(ReadField, right, after, None)?;
    after.machine.held = None;
    after.machine.values = [Some(raw), Some(range)];
    after.machine.values_len = 2;
    check.publish(right, PublishValue, after)?;

    check.pop(binary)?;
    after = check.state;
    after.machine.values = [Some(raw), None];
    after.machine.values_len = 1;
    after.machine.held = Some(range);
    check.next(TakeRight, binary, after, None)?;
    after.machine.values = [None; 2];
    after.machine.values_len = 0;
    after.machine.left_operand = Some(raw);
    check.next(TakeLeft, binary, after, None)?;
    after.machine.held = None;
    after.machine.left_operand = None;
    let predicate = i128::from(minimum) <= i128::from(field_value.1);
    after.pending_predicate = Some(predicate);
    check.next(Compare, binary, after, None)?;
    after.pending_predicate = None;
    after.predicate = Some(predicate);
    after.machine.values_len = 1;
    check.publish(binary, PublishPredicate, after)?;

    check.pop(select)?;
    after = check.state;
    after.machine.values_len = 0;
    after.predicate = None;
    after.pending_predicate = Some(predicate);
    check.next(TakePredicate, select, after, None)?;
    after.pending_predicate = None;
    after.block = match predicate {
        true => then_target,
        false => else_target,
    };
    check.next(SelectBlock, select, after, None)?;
    check.enqueue(
        select,
        NextTask {
            kind: NextTaskKind::Drive,
            payload: NextPayload::None,
            ..select
        },
        QueueSelectedDrive,
    )?;
    equal(attempt, check.cursor, rows.len())
}

fn build_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    commit: &CommitRow,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<LoopEntry, ExecutionError> {
    let attempt = admitted.attempt();
    equal(attempt, attempt.root(), FunctionId(2))?;
    equal(attempt, commit.phase, CommitPhase::QueueGotoDrive)?;
    let mut found = None;
    for function in functions {
        attempt.work(1)?;
        if function.id == attempt.root() {
            equal(attempt, found.replace(function).is_none(), true)?;
        }
    }
    let function = found.ok_or_else(mismatch)?;
    let header = plan_block(attempt, function, commit.block)?;
    equal(attempt, header.statements.is_empty(), true)?;
    attempt.work(1)?;
    let Terminator::Branch {
        condition,
        then_target,
        else_target,
    } = &header.terminator
    else {
        return Err(mismatch());
    };
    let then = plan_block(attempt, function, *then_target)?;
    let otherwise = plan_block(attempt, function, *else_target)?;
    equal(attempt, then.id != otherwise.id, true)?;
    attempt.work(1)?;
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left,
        right,
    } = &condition.kind
    else {
        return Err(mismatch());
    };
    equal(attempt, condition.ty, ExprType::Bool)?;
    attempt.work(1)?;
    let ExprKind::IntegerLiteral(minimum) = &left.kind else {
        return Err(mismatch());
    };
    let minimum = *minimum;
    attempt.work(1)?;
    let ExprKind::CopyFieldRead {
        owner,
        record,
        field,
    } = &right.kind
    else {
        return Err(mismatch());
    };
    let entry = plan_block(attempt, function, function.entry)?;
    attempt.work(1)?;
    let Some(Statement::Let { local, .. }) = entry.statements.first() else {
        return Err(mismatch());
    };
    equal(attempt, *owner, Place::Local(*local))?;
    attempt.work(1)?;
    let value @ CalleeValue::Record(record_id, fields) = commit.slot_value.ok_or_else(mismatch)?
    else {
        return Err(mismatch());
    };
    equal(attempt, record_id, *record)?;
    let mut field_value = None;
    for (id, ty, scalar) in fields {
        attempt.work(1)?;
        if id == *field {
            equal(attempt, field_value.replace((ty, scalar)), None)?;
        }
    }
    let (field_ty, field_scalar) = field_value.ok_or_else(mismatch)?;
    equal(attempt, right.ty, ExprType::Range(field_ty))?;

    let machine = commit.machine;
    let header_drive = machine.queue[0].ok_or_else(mismatch)?;
    equal(attempt, machine.queue_len, 1)?;
    equal(attempt, machine.statement_cursor, 0)?;
    equal(attempt, machine.frame_count, 1)?;
    equal(attempt, machine.slot_count, 1)?;
    equal(attempt, machine.values_len, 0)?;
    equal(attempt, header_drive.kind, NextTaskKind::Drive)?;
    equal(attempt, header_drive.frame, 0)?;
    equal(attempt, header_drive.request_id, attempt.request_identity())?;
    equal(attempt, header_drive.attempt_id, attempt.identity())?;
    equal(attempt, header_drive.root, attempt.root())?;
    let branch_id = operation(
        attempt,
        operations,
        header.id,
        PlanRole::Terminator,
        header.origin.span,
    )?;
    let expr_task = |expr: &TypedExpr, depth| -> Result<NextTask, ExecutionError> {
        Ok(NextTask {
            kind: NextTaskKind::Eval,
            operation: operation(
                attempt,
                operations,
                header.id,
                PlanRole::Expression,
                expr.span,
            )?,
            origin: header.origin.span,
            expression: Some(expr.span),
            depth,
            nominal_ordinal: None,
            payload: NextPayload::None,
            ..header_drive
        })
    };
    let condition_task = expr_task(condition, 1)?;
    let left_task = expr_task(left, 2)?;
    let right_task = expr_task(right, 2)?;
    let select = NextTask {
        kind: NextTaskKind::Select,
        operation: branch_id,
        origin: header.origin.span,
        expression: None,
        nominal_ordinal: None,
        payload: NextPayload::Select {
            then_target: then.id,
            else_target: otherwise.id,
        },
        ..header_drive
    };
    let binary = NextTask {
        kind: NextTaskKind::Binary,
        depth: 0,
        payload: NextPayload::Binary {
            op: BinaryOp::LessEqual,
            ty: condition.ty,
        },
        ..condition_task
    };
    let mut builder = Producer {
        attempt,
        state: LoopEntryState {
            machine,
            block: header.id,
            slot_value: value,
            predicate: None,
            pending_predicate: None,
        },
        rows: Vec::new(),
        origin: commit.origin,
        fuel: admitted.contract().schema().fuel_unit(),
    };
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut builder.rows, 28, cleanup)?;
    builder.pop(header_drive)?;
    builder.origin = header.origin;
    builder.charge(header_drive)?;
    builder.push(header_drive, select, LoopEntryPhase::QueueTask)?;
    builder.push(header_drive, condition_task, LoopEntryPhase::QueueTask)?;
    builder.eval(condition_task)?;
    builder.push(condition_task, binary, LoopEntryPhase::QueueTask)?;
    builder.push(condition_task, right_task, LoopEntryPhase::QueueTask)?;
    builder.push(condition_task, left_task, LoopEntryPhase::QueueTask)?;
    builder.eval(left_task)?;
    builder.value(left_task, CalleeValue::Raw(minimum))?;
    builder.eval(right_task)?;
    let field_value = CalleeValue::Range(field_ty, field_scalar);
    let mut after = builder.state;
    after.machine.held = Some(field_value);
    builder.emit(LoopEntryPhase::ReadField, right_task, after, None)?;
    builder.value(right_task, field_value)?;
    builder.pop(binary)?;
    let mut after = builder.state;
    after.machine.held = after.machine.values[1].take();
    after.machine.values_len = 1;
    builder.emit(LoopEntryPhase::TakeRight, binary, after, None)?;
    after.machine.left_operand = after.machine.values[0].take();
    after.machine.values_len = 0;
    builder.emit(LoopEntryPhase::TakeLeft, binary, after, None)?;
    equal(attempt, after.machine.held, Some(field_value))?;
    equal(
        attempt,
        after.machine.left_operand,
        Some(CalleeValue::Raw(minimum)),
    )?;
    after.machine.held = None;
    after.machine.left_operand = None;
    let predicate = minimum <= field_scalar;
    after.pending_predicate = Some(predicate);
    builder.emit(LoopEntryPhase::Compare, binary, after, None)?;
    after.predicate = after.pending_predicate.take();
    after.machine.values_len = 1;
    builder.emit(
        LoopEntryPhase::PublishPredicate,
        binary,
        after,
        Some(CalleeGate {
            kind: NextGate::Storage,
            prospective: after.machine.storage,
        }),
    )?;
    builder.pop(select)?;
    after = builder.state;
    after.pending_predicate = after.predicate.take();
    after.machine.values_len = 0;
    builder.emit(LoopEntryPhase::TakePredicate, select, after, None)?;
    after.block = if after.pending_predicate.take().ok_or_else(mismatch)? {
        then.id
    } else {
        otherwise.id
    };
    after.machine.statement_cursor = 0;
    builder.emit(LoopEntryPhase::SelectBlock, select, after, None)?;
    builder.push(
        select,
        NextTask {
            kind: NextTaskKind::Drive,
            payload: NextPayload::None,
            ..select
        },
        LoopEntryPhase::QueueSelectedDrive,
    )?;
    equal(attempt, builder.rows.len(), 28)?;
    Ok(LoopEntry {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        rows: builder.rows,
    })
}
