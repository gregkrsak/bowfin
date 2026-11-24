//! The diagnostic compute path after scalar publication, through the requested
//! backedge, following header selection or root Return.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{CalleeGate, CalleeState, CalleeValue};
use super::accounted_machine_first_backedge_check::{
    check_field_destination, check_reused_field_destination, FieldCommitStage,
};
use super::accounted_machine_first_next::FirstNextSlot;
use super::accounted_machine_loop_entry::LoopEntryState;
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::accounted_machine_scalar_commit::{LocalPublication, ScalarCommit, ScalarCommitState};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanBlock, PlanFunction, PlanOperation, PlanRole};
use crate::ast::BinaryOp;
use crate::hir::{
    ExprKind, ExprType, FieldId, FunctionId, LocalId, Place, RecordId, TypedExpr, ValueType,
};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator};

const THEN_ROWS: usize = 109;
// The eager subtraction contributes 20 rows where a local read has five.
const ELSE_ROWS: usize = THEN_ROWS + 15;
pub(super) const COMPUTE_OCCURRENCES: u8 = 64;
pub(super) const THIRD_OCCURRENCE: u8 = 3;
// The loop-header Branch has one field-read leaf and one raw literal.
const HEADER_BRANCH_ROWS: usize = 28;
const ROOT_RETURN_ROWS: usize = 15;

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 first compute backedge")
}

fn require(attempt: &Attempt<'_>, check: impl FnOnce() -> bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if check() {
        Ok(())
    } else {
        Err(mismatch())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackedgePhase {
    PopTask,
    Fuel,
    Depth,
    QueueTask,
    AdvanceCursor,
    CopyValue,
    PublishValue,
    TakeRight,
    TakeLeft,
    Compare,
    Subtract,
    PublishPredicate,
    TakePredicate,
    SelectBlock,
    QueueSelectedDrive,
    TakeCommit,
    ReserveCommit,
    PublishField,
    FollowGoto,
    LookupRootRecord(LocalId),
    MoveRootRecord,
    TakeRootReturn,
    RetireRootFrame,
    DeliverRootReturn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RootReturnState {
    Live,
    Moved,
    Retired,
    Delivered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BackedgeState {
    pub(super) commit: ScalarCommitState,
    pub(super) root_return: RootReturnState,
}

impl BackedgeState {
    fn loop_state(&self) -> &LoopEntryState {
        &self.commit.machine.next.machine
    }

    fn machine(&self) -> &CalleeState {
        &self.loop_state().machine
    }

    fn loop_state_mut(&mut self) -> &mut LoopEntryState {
        &mut self.commit.machine.next.machine
    }

    fn machine_mut(&mut self) -> &mut CalleeState {
        &mut self.loop_state_mut().machine
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BackedgeRow {
    pub(super) phase: BackedgePhase,
    pub(super) task: NextTask,
    pub(super) origin: Origin,
    pub(super) before: BackedgeState,
    pub(super) after: BackedgeState,
    pub(super) gate: Option<CalleeGate>,
}

pub(super) struct Backedge {
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    executable: *const CheckedExecutable,
    ends_at_header: bool,
    pub(super) rows: Vec<BackedgeRow>,
}

impl Backedge {
    pub(super) fn ends_at_header(&self) -> bool {
        self.ends_at_header
    }

    pub(super) fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        if self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || !std::ptr::eq(self.executable, admitted.contract().executable)
        {
            return Err(ExecutionError::integrity(
                "N1 foreign first compute backedge",
            ));
        }
        attempt.work(1)
    }
}

fn block<'a>(
    attempt: &Attempt<'_>,
    function: &'a PlanFunction,
    id: BasicBlockId,
) -> Result<&'a PlanBlock, ExecutionError> {
    let mut found = None;
    for block in &function.blocks {
        attempt.work(1)?;
        if block.id == id {
            require(attempt, || found.replace(block).is_none())?;
        }
    }
    found.ok_or_else(mismatch)
}

struct Producer<'a, 'r, 's> {
    admitted: &'a AdmittedAttempt<'s, 'r>,
    operations: &'a [PlanOperation],
    owner: LocalId,
    reused: Option<LocalPublication>,
    state: BackedgeState,
    origin: Origin,
    block: BasicBlockId,
    statement: usize,
    rows: Vec<BackedgeRow>,
}

impl<'a, 'r, 's> Producer<'a, 'r, 's> {
    fn attempt(&self) -> &'r Attempt<'s> {
        self.admitted.attempt()
    }

    fn row(
        &mut self,
        phase: BackedgePhase,
        task: NextTask,
        after: BackedgeState,
        gate: Option<CalleeGate>,
    ) -> Result<(), ExecutionError> {
        require(self.attempt(), || self.rows.len() < self.rows.capacity())?;
        self.rows.push(BackedgeRow {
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

    fn source_operation(&self, role: PlanRole, span: Span) -> Result<u32, ExecutionError> {
        let attempt = self.attempt();
        let mut found = None;
        for (index, operation) in self.operations.iter().enumerate() {
            attempt.work(1)?;
            if operation.function != attempt.root() {
                continue;
            }
            attempt.work(1)?;
            if operation.block != self.block {
                continue;
            }
            attempt.work(1)?;
            if operation.statement != self.statement {
                continue;
            }
            attempt.work(1)?;
            if operation.role != role {
                continue;
            }
            attempt.work(1)?;
            if operation.origin == span {
                require(attempt, || found.replace(index).is_none())?;
            }
        }
        u32::try_from(found.ok_or_else(mismatch)?).map_err(|_| mismatch())
    }

    fn task(
        &self,
        kind: NextTaskKind,
        role: PlanRole,
        expr: Option<&TypedExpr>,
        depth: u8,
        payload: NextPayload,
    ) -> Result<NextTask, ExecutionError> {
        let expression = expr.map(|expr| expr.span);
        let attempt = self.attempt();
        Ok(NextTask {
            request_id: attempt.request_identity(),
            attempt_id: attempt.identity(),
            root: attempt.root(),
            kind,
            frame: 0,
            operation: self.source_operation(role, expression.unwrap_or(self.origin.span))?,
            nominal_ordinal: None,
            origin: self.origin.span,
            expression,
            depth,
            payload,
        })
    }

    fn pop(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        self.attempt().work(1)?;
        let mut after = self.state;
        let machine = after.machine_mut();
        machine.queue_len = machine.queue_len.checked_sub(1).ok_or_else(mismatch)?;
        let slot = machine
            .queue
            .get_mut(usize::from(machine.queue_len))
            .ok_or_else(mismatch)?;
        require(self.attempt(), || {
            *slot == Some(task) && task.origin == self.origin.span
        })?;
        *slot = None;
        self.row(BackedgePhase::PopTask, task, after, None)
    }

    fn top(&self) -> Result<NextTask, ExecutionError> {
        self.attempt().work(1)?;
        let machine = self.state.machine();
        let top = machine.queue_len.checked_sub(1).ok_or_else(mismatch)?;
        machine
            .queue
            .get(usize::from(top))
            .copied()
            .flatten()
            .ok_or_else(mismatch)
    }

    fn queue(
        &mut self,
        phase: BackedgePhase,
        task: NextTask,
        child: NextTask,
    ) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = after.machine_mut();
        require(self.attempt(), || {
            machine.queue_len < machine.queue_capacity
        })?;
        let slot = machine
            .queue
            .get_mut(usize::from(machine.queue_len))
            .ok_or_else(mismatch)?;
        require(self.attempt(), || slot.is_none())?;
        *slot = Some(child);
        machine.queue_len = machine.queue_len.checked_add(1).ok_or_else(mismatch)?;
        self.row(phase, task, after, None)
    }

    fn fuel(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        self.attempt().work(1)?;
        let mut after = self.state;
        let machine = after.machine_mut();
        machine.steps = machine
            .steps
            .checked_add(self.admitted.contract().schema().fuel_unit())
            .ok_or_else(mismatch)?;
        let prospective = machine.steps;
        self.row(
            BackedgePhase::Fuel,
            task,
            after,
            Some(CalleeGate {
                kind: NextGate::Fuel,
                prospective,
            }),
        )
    }

    fn drive(
        &mut self,
        source: &PlanBlock,
        statement: usize,
        origin: Origin,
    ) -> Result<NextTask, ExecutionError> {
        let task = self.top()?;
        require(self.attempt(), || {
            let state = self.state.loop_state();
            state.block == source.id
                && usize::from(state.machine.statement_cursor) == statement
                && state.machine.queue_len == 1
                && task.kind == NextTaskKind::Drive
                && task.request_id == self.attempt().request_identity()
                && task.attempt_id == self.attempt().identity()
                && task.root == self.attempt().root()
                && task.frame == 0
        })?;
        self.pop(task)?;
        self.block = source.id;
        self.statement = statement;
        self.origin = origin;
        self.fuel(task)?;
        Ok(task)
    }

    fn begin_eval(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        self.pop(task)?;
        self.fuel(task)?;
        self.row(
            BackedgePhase::Depth,
            task,
            self.state,
            Some(CalleeGate {
                kind: NextGate::ExpressionDepth,
                prospective: u64::from(task.depth),
            }),
        )
    }

    fn eval_task(&self, expr: &TypedExpr, depth: u8) -> Result<NextTask, ExecutionError> {
        self.task(
            NextTaskKind::Eval,
            PlanRole::Expression,
            Some(expr),
            depth,
            NextPayload::None,
        )
    }

    fn record_storage(&self, value: CalleeValue) -> Result<u64, ExecutionError> {
        let CalleeValue::Record(_, fields) = value else {
            return Ok(0);
        };
        self.attempt().work(1)?;
        let unit = self.admitted.contract().schedule().machine[5];
        let bytes = unit.checked_mul(fields.len()).ok_or_else(mismatch)?;
        u64::try_from(bytes).map_err(|_| mismatch())
    }

    fn publish_value(&mut self, task: NextTask, value: CalleeValue) -> Result<(), ExecutionError> {
        self.attempt().work(1)?;
        let mut after = self.state;
        let machine = after.machine_mut();
        require(self.attempt(), || {
            machine.values_len < machine.values_capacity
                && (machine.held.is_none() || machine.held == Some(value))
        })?;
        let slot = machine
            .values
            .get_mut(usize::from(machine.values_len))
            .ok_or_else(mismatch)?;
        require(self.attempt(), || slot.is_none())?;
        *slot = Some(value);
        machine.values_len = machine.values_len.checked_add(1).ok_or_else(mismatch)?;
        machine.held = None;
        machine.storage = machine
            .storage
            .checked_add(self.record_storage(value)?)
            .ok_or_else(mismatch)?;
        let prospective = machine.storage;
        self.row(
            BackedgePhase::PublishValue,
            task,
            after,
            Some(CalleeGate {
                kind: NextGate::Storage,
                prospective,
            }),
        )
    }

    fn leaf(&mut self, task: NextTask, expr: &TypedExpr) -> Result<(), ExecutionError> {
        self.begin_eval(task)?;
        self.attempt().work(1)?;
        let value = match expr.kind {
            ExprKind::Local(local) => {
                let publication = self.state.commit.publication.ok_or_else(mismatch)?;
                require(self.attempt(), || {
                    local == publication.local
                        && self.state.commit.machine.next.local_state
                            == FirstNextSlot::Available(publication.value)
                })?;
                publication.value
            }
            ExprKind::CopyFieldRead {
                owner,
                record,
                field,
            } => {
                require(self.attempt(), || owner == Place::Local(self.owner))?;
                let CalleeValue::Record(record_id, fields) = self.state.loop_state().slot_value
                else {
                    return Err(mismatch());
                };
                require(self.attempt(), || record == record_id)?;
                let mut found = None;
                for (id, ty, number) in fields {
                    self.attempt().work(1)?;
                    if id == field {
                        require(self.attempt(), || {
                            found.replace(CalleeValue::Range(ty, number)).is_none()
                        })?;
                    }
                }
                found.ok_or_else(mismatch)?
            }
            ExprKind::IntegerLiteral(number) => {
                require(self.attempt(), || expr.ty == ExprType::IntegerLiteral)?;
                return self.publish_value(task, CalleeValue::Raw(number));
            }
            _ => return Err(mismatch()),
        };
        let CalleeValue::Range(ty, _) = value else {
            return Err(mismatch());
        };
        require(self.attempt(), || expr.ty == ExprType::Range(ty))?;
        let mut after = self.state;
        require(self.attempt(), || after.machine().held.is_none())?;
        after.machine_mut().held = Some(value);
        self.row(BackedgePhase::CopyValue, task, after, None)?;
        self.publish_value(task, value)
    }

    fn take_value(
        &mut self,
        phase: BackedgePhase,
        task: NextTask,
    ) -> Result<CalleeValue, ExecutionError> {
        self.attempt().work(1)?;
        let mut after = self.state;
        let machine = after.machine_mut();
        machine.values_len = machine.values_len.checked_sub(1).ok_or_else(mismatch)?;
        let value = machine
            .values
            .get_mut(usize::from(machine.values_len))
            .and_then(Option::take)
            .ok_or_else(mismatch)?;
        machine.storage = machine
            .storage
            .checked_sub(self.record_storage(value)?)
            .ok_or_else(mismatch)?;
        let destination = if phase == BackedgePhase::TakeLeft {
            &mut machine.left_operand
        } else {
            &mut machine.held
        };
        require(self.attempt(), || destination.replace(value).is_none())?;
        self.row(phase, task, after, None)?;
        Ok(value)
    }

    fn evaluate_binary_operands(
        &mut self,
        eval: NextTask,
        expr: &TypedExpr,
        expected: BinaryOp,
        mut check: impl FnMut(CheckedBoundary<'_>) -> Result<(), ExecutionError>,
    ) -> Result<NextTask, ExecutionError> {
        let dispatch_start = self.rows.len();
        self.begin_eval(eval)?;
        self.attempt().work(1)?;
        let ExprKind::Binary {
            op,
            ref left,
            ref right,
        } = expr.kind
        else {
            return Err(mismatch());
        };
        require(self.attempt(), || op == expected)?;
        let binary = NextTask {
            kind: NextTaskKind::Binary,
            depth: 0,
            payload: NextPayload::Binary { op, ty: expr.ty },
            ..eval
        };
        let depth = eval.depth.checked_add(1).ok_or_else(mismatch)?;
        let lhs = self.eval_task(left, depth)?;
        let rhs = self.eval_task(right, depth)?;
        self.queue(BackedgePhase::QueueTask, eval, binary)?;
        self.queue(BackedgePhase::QueueTask, eval, rhs)?;
        self.queue(BackedgePhase::QueueTask, eval, lhs)?;
        check(CheckedBoundary::BinaryDispatch(
            &mut self.rows[dispatch_start..],
        ))?;
        let left_start = self.rows.len();
        self.leaf(lhs, left)?;
        check(CheckedBoundary::LeftPublished(&mut self.rows[left_start..]))?;
        let right_start = self.rows.len();
        self.leaf(rhs, right)?;
        check(CheckedBoundary::RightPublished(
            &mut self.rows[right_start..],
        ))?;
        Ok(binary)
    }

    fn take_binary_operands(&mut self, binary: NextTask) -> Result<(i64, i64), ExecutionError> {
        self.pop(binary)?;
        let rhs = self.take_value(BackedgePhase::TakeRight, binary)?;
        let lhs = self.take_value(BackedgePhase::TakeLeft, binary)?;
        fn number(value: CalleeValue) -> Result<i64, ExecutionError> {
            match value {
                CalleeValue::Range(_, scalar) | CalleeValue::Raw(scalar) => Ok(scalar),
                CalleeValue::Record(_, _) => Err(mismatch()),
            }
        }
        self.attempt().work(1)?;
        Ok((number(lhs)?, number(rhs)?))
    }

    fn branch(&mut self, source: &PlanBlock) -> Result<BasicBlockId, ExecutionError> {
        let statement = source.statements.len();
        self.attempt().work(1)?;
        let Terminator::Branch {
            condition,
            then_target,
            else_target,
        } = &source.terminator
        else {
            return Err(mismatch());
        };
        require(self.attempt(), || {
            then_target != else_target && condition.ty == ExprType::Bool
        })?;
        let drive = self.drive(source, statement, source.origin)?;
        let select = self.task(
            NextTaskKind::Select,
            PlanRole::Terminator,
            None,
            0,
            NextPayload::Select {
                then_target: *then_target,
                else_target: *else_target,
            },
        )?;
        let eval = self.eval_task(condition, 1)?;
        self.queue(BackedgePhase::QueueTask, drive, select)?;
        self.queue(BackedgePhase::QueueTask, drive, eval)?;
        let binary =
            self.evaluate_binary_operands(eval, condition, BinaryOp::LessEqual, |_| Ok(()))?;
        let (left, right) = self.take_binary_operands(binary)?;
        self.attempt().work(1)?;
        let predicate = left <= right;
        let mut after = self.state;
        let ls = after.loop_state_mut();
        require(self.attempt(), || {
            ls.pending_predicate.is_none() && ls.predicate.is_none()
        })?;
        ls.machine.held = None;
        ls.machine.left_operand = None;
        ls.pending_predicate = Some(predicate);
        self.row(BackedgePhase::Compare, binary, after, None)?;
        let ls = after.loop_state_mut();
        require(self.attempt(), || {
            ls.machine.values_len == 0 && ls.machine.values_capacity > 0
        })?;
        ls.predicate = ls.pending_predicate.take();
        ls.machine.values_len = 1;
        let prospective = ls.machine.storage;
        self.row(
            BackedgePhase::PublishPredicate,
            binary,
            after,
            Some(CalleeGate {
                kind: NextGate::Storage,
                prospective,
            }),
        )?;
        self.pop(select)?;
        self.attempt().work(1)?;
        let mut after = self.state;
        let ls = after.loop_state_mut();
        let selected = ls.predicate.take().ok_or_else(mismatch)?;
        ls.machine.values_len = ls.machine.values_len.checked_sub(1).ok_or_else(mismatch)?;
        ls.pending_predicate = Some(selected);
        self.row(BackedgePhase::TakePredicate, select, after, None)?;
        let ls = after.loop_state_mut();
        self.attempt().work(1)?;
        let selected = ls.pending_predicate.take().ok_or_else(mismatch)?;
        let target = if selected { *then_target } else { *else_target };
        ls.block = target;
        ls.machine.statement_cursor = 0;
        self.row(BackedgePhase::SelectBlock, select, after, None)?;
        let next = NextTask {
            kind: NextTaskKind::Drive,
            payload: NextPayload::None,
            ..select
        };
        self.queue(BackedgePhase::QueueSelectedDrive, select, next)?;
        Ok(target)
    }

    fn subtract(
        &mut self,
        eval: NextTask,
        expr: &TypedExpr,
        mut check: impl FnMut(CheckedBoundary<'_>) -> Result<(), ExecutionError>,
    ) -> Result<(), ExecutionError> {
        let binary = self.evaluate_binary_operands(eval, expr, BinaryOp::Subtract, &mut check)?;
        let binary_start = self.rows.len();
        let (left, right) = self.take_binary_operands(binary)?;
        self.attempt().work(1)?;
        let ExprType::Range(ty) = expr.ty else {
            return Err(mismatch());
        };
        let range = self
            .admitted
            .contract()
            .executable
            .program
            .ranges()
            .get(ty.0)
            .ok_or_else(mismatch)?;
        self.attempt().work(1)?;
        let number = i128::from(left) - i128::from(right);
        require(self.attempt(), || {
            range.id == ty && number >= i128::from(range.min) && number <= i128::from(range.max)
        })?;
        let value = CalleeValue::Range(ty, i64::try_from(number).map_err(|_| mismatch())?);
        let mut after = self.state;
        let machine = after.machine_mut();
        machine.left_operand = None;
        machine.held = Some(value);
        self.row(BackedgePhase::Subtract, binary, after, None)?;
        self.publish_value(binary, value)?;
        check(CheckedBoundary::SubtractionPublished(
            &mut self.rows[binary_start..],
        ))
    }

    fn field_assignment(
        &mut self,
        source: &PlanBlock,
        stage: FieldCommitStage,
        mut check: impl FnMut(CheckedBoundary<'_>) -> Result<(), ExecutionError>,
    ) -> Result<(), ExecutionError> {
        let dispatch_start = self.rows.len();
        self.attempt().work(1)?;
        let [Statement::CopyFieldAssign {
            owner,
            record,
            field,
            value,
            span,
            ..
        }] = source.statements.as_slice()
        else {
            return Err(mismatch());
        };
        require(self.attempt(), || *owner == self.owner)?;
        let drive = self.drive(
            source,
            0,
            Origin {
                span: *span,
                kind: OriginKind::Statement,
            },
        )?;
        self.attempt().work(1)?;
        let mut after = self.state;
        let machine = after.machine_mut();
        machine.statement_cursor = machine
            .statement_cursor
            .checked_add(1)
            .ok_or_else(mismatch)?;
        self.row(BackedgePhase::AdvanceCursor, drive, after, None)?;
        let continuing = self.task(
            NextTaskKind::Drive,
            PlanRole::Statement,
            None,
            0,
            NextPayload::None,
        )?;
        let commit = NextTask {
            kind: NextTaskKind::Commit,
            payload: NextPayload::CommitField {
                frame: 0,
                local: *owner,
                record: *record,
                field: *field,
                block: source.id,
                statement: 0,
            },
            ..continuing
        };
        let eval = self.eval_task(value, 1)?;
        self.queue(BackedgePhase::QueueTask, drive, continuing)?;
        self.queue(BackedgePhase::QueueTask, drive, commit)?;
        self.queue(BackedgePhase::QueueTask, drive, eval)?;
        if matches!(stage, FieldCommitStage::LoopJoin) {
            check(CheckedBoundary::JoinDispatch(
                &mut self.rows[dispatch_start..],
            ))?;
        }
        match stage {
            FieldCommitStage::InnerThen => self.leaf(eval, value)?,
            FieldCommitStage::InnerElse => self.subtract(eval, value, |_| Ok(()))?,
            FieldCommitStage::LoopJoin => self.subtract(eval, value, &mut check)?,
        }
        if let Some(publication) = self.reused {
            check_reused_field_destination(self.admitted, &self.state, stage, publication)?;
        } else {
            check_field_destination(self.admitted, &self.state, stage)?;
        }
        let commit_start = self.rows.len();
        self.pop(commit)?;
        let value = self.take_value(BackedgePhase::TakeCommit, commit)?;
        self.publish_field(commit, *record, *field, value)?;
        if matches!(stage, FieldCommitStage::LoopJoin) {
            check(CheckedBoundary::CommitPublished(
                &mut self.rows[commit_start..],
            ))?;
        }
        Ok(())
    }

    fn publish_field(
        &mut self,
        task: NextTask,
        record: RecordId,
        field: FieldId,
        value: CalleeValue,
    ) -> Result<(), ExecutionError> {
        let CalleeValue::Range(ty, value) = value else {
            return Err(mismatch());
        };
        let prospective = self.state.machine().storage;
        self.row(
            BackedgePhase::ReserveCommit,
            task,
            self.state,
            Some(CalleeGate {
                kind: NextGate::Storage,
                prospective,
            }),
        )?;
        self.attempt().work(1)?;
        let mut after = self.state;
        let ls = after.loop_state_mut();
        let CalleeValue::Record(record_id, mut fields) = ls.slot_value else {
            return Err(mismatch());
        };
        require(self.attempt(), || record_id == record)?;
        let mut replaced = false;
        for (id, field_ty, number) in &mut fields {
            self.attempt().work(1)?;
            if *id == field {
                require(self.attempt(), || *field_ty == ty && !replaced)?;
                *number = value;
                replaced = true;
            }
        }
        require(self.attempt(), || replaced)?;
        ls.slot_value = CalleeValue::Record(record_id, fields);
        ls.machine.held = None;
        self.row(BackedgePhase::PublishField, task, after, None)
    }

    fn goto(&mut self, source: &PlanBlock) -> Result<BasicBlockId, ExecutionError> {
        self.attempt().work(1)?;
        let Terminator::Goto { target } = source.terminator else {
            return Err(mismatch());
        };
        let drive = self.drive(source, source.statements.len(), source.origin)?;
        let continuing = self.task(
            NextTaskKind::Drive,
            PlanRole::Terminator,
            None,
            0,
            NextPayload::None,
        )?;
        self.attempt().work(1)?;
        let mut after = self.state;
        let ls = after.loop_state_mut();
        ls.block = target;
        ls.machine.statement_cursor = 0;
        self.row(BackedgePhase::FollowGoto, drive, after, None)?;
        self.queue(BackedgePhase::QueueTask, drive, continuing)?;
        Ok(target)
    }

    fn return_root(&mut self, source: &PlanBlock) -> Result<(), ExecutionError> {
        self.attempt().work(1)?;
        let Terminator::Return { value: operand } = &source.terminator else {
            return Err(mismatch());
        };
        require(self.attempt(), || source.statements.is_empty())?;
        let drive = self.drive(source, 0, source.origin)?;
        let ret = self.task(
            NextTaskKind::Return,
            PlanRole::Terminator,
            None,
            0,
            NextPayload::None,
        )?;
        let eval = self.eval_task(operand, 1)?;
        self.queue(BackedgePhase::QueueTask, drive, ret)?;
        self.queue(BackedgePhase::QueueTask, drive, eval)?;
        self.begin_eval(eval)?;

        let ExprKind::Local(local) = operand.kind else {
            return Err(mismatch());
        };
        let value = self.state.loop_state().slot_value;
        let CalleeValue::Record(record, _) = value else {
            return Err(mismatch());
        };
        let root = self.attempt().root();
        self.attempt().work(1)?;
        let program = &self.admitted.contract().executable.program;
        let declared = program
            .functions()
            .get(root.0)
            .and_then(|function| function.as_ordinary())
            .ok_or_else(mismatch)?;
        require(self.attempt(), || {
            local == self.owner
                && operand.ty == ExprType::Record(record)
                && declared.return_type == Some(ValueType::Record(record))
                && self.state.root_return == RootReturnState::Live
        })?;
        let machine = self.state.machine();
        require(self.attempt(), || {
            machine.held.is_none() && machine.values_len == 0
        })?;
        // Looking up the live source reserves zero bytes before the Move.
        self.row(
            BackedgePhase::LookupRootRecord(local),
            eval,
            self.state,
            Some(CalleeGate {
                kind: NextGate::Storage,
                prospective: machine.storage,
            }),
        )?;
        let mut after = self.state;
        after.root_return = RootReturnState::Moved;
        let machine = after.machine_mut();
        machine.held = Some(value);
        // The inline slot image is historical after the Move. The record is
        // detached until publication and its fields stop charging the slot.
        machine.storage = machine
            .storage
            .checked_sub(self.record_storage(value)?)
            .ok_or_else(mismatch)?;
        self.row(BackedgePhase::MoveRootRecord, eval, after, None)?;
        self.publish_value(eval, value)?;

        self.pop(ret)?;
        let result = self.take_value(BackedgePhase::TakeRootReturn, ret)?;
        require(self.attempt(), || result == value)?;
        self.publish_value(ret, result)?;
        let mut after = self.state;
        let publication = after.commit.publication.ok_or_else(mismatch)?;
        require(self.attempt(), || {
            after.commit.machine.next.local_state == FirstNextSlot::Available(publication.value)
                && after.commit.machine.frame.is_none()
        })?;
        after.commit.machine.next.local_state = FirstNextSlot::Absent;
        after.root_return = RootReturnState::Retired;
        let machine = after.machine_mut();
        require(self.attempt(), || {
            machine.frame_count == 1 && machine.slot_count == 2 && machine.slot_capacity == 2
        })?;
        self.attempt().work(1)?;
        let slot_unit = self.admitted.contract().schedule().machine[3];
        let released = slot_unit
            .checked_mul(usize::from(machine.slot_capacity))
            .ok_or_else(mismatch)?;
        machine.storage = machine
            .storage
            .checked_sub(u64::try_from(released).map_err(|_| mismatch())?)
            .ok_or_else(mismatch)?;
        machine.frame_count = 0;
        machine.slot_count = 0;
        machine.slot_capacity = 0;
        self.row(BackedgePhase::RetireRootFrame, ret, after, None)?;

        let mut after = self.state;
        after.root_return = RootReturnState::Delivered;
        let machine = after.machine_mut();
        require(self.attempt(), || {
            machine.queue_len == 0
                && machine.values_len == 1
                && machine.values == [Some(result), None]
                && machine.held.is_none()
        })?;
        machine.values[0] = None;
        machine.values_len = 0;
        machine.held = Some(result);
        machine.storage = machine
            .storage
            .checked_sub(self.record_storage(result)?)
            .ok_or_else(mismatch)?;
        self.row(BackedgePhase::DeliverRootReturn, ret, after, None)
    }
}

pub(super) enum CheckedBoundary<'a> {
    Branch(&'a mut Vec<BackedgeRow>),
    Assignment(&'a mut [BackedgeRow]),
    ArmGoto(&'a mut [BackedgeRow]),
    JoinDispatch(&'a mut [BackedgeRow]),
    BinaryDispatch(&'a mut [BackedgeRow]),
    LeftPublished(&'a mut [BackedgeRow]),
    RightPublished(&'a mut [BackedgeRow]),
    SubtractionPublished(&'a mut [BackedgeRow]),
    CommitPublished(&'a mut [BackedgeRow]),
    JoinedGoto {
        prefix: &'a mut [BackedgeRow],
        start: usize,
    },
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    scalar: &ScalarCommit,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
    occurrence: u8,
    check: impl FnMut(CheckedBoundary<'_>) -> Result<(), ExecutionError>,
) -> Result<Backedge, ExecutionError> {
    build_with_endpoint(
        admitted, scalar, functions, operations, cleanup, occurrence, false, check,
    )
}

pub(super) fn build_to_header(
    admitted: &AdmittedAttempt<'_, '_>,
    scalar: &ScalarCommit,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
    occurrence: u8,
    check: impl FnMut(CheckedBoundary<'_>) -> Result<(), ExecutionError>,
) -> Result<Backedge, ExecutionError> {
    build_with_endpoint(
        admitted, scalar, functions, operations, cleanup, occurrence, true, check,
    )
}

fn build_with_endpoint(
    admitted: &AdmittedAttempt<'_, '_>,
    scalar: &ScalarCommit,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
    occurrence: u8,
    ends_at_header: bool,
    check: impl FnMut(CheckedBoundary<'_>) -> Result<(), ExecutionError>,
) -> Result<Backedge, ExecutionError> {
    scalar.require(admitted)?;
    cleanup.require_attempt(admitted.attempt())?;
    build_inner(
        admitted,
        scalar,
        functions,
        operations,
        cleanup,
        occurrence,
        ends_at_header,
        check,
    )
    .map_err(|error| admitted.attempt().fail(error))
}

fn build_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    scalar: &ScalarCommit,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
    occurrence: u8,
    ends_at_header: bool,
    mut check: impl FnMut(CheckedBoundary<'_>) -> Result<(), ExecutionError>,
) -> Result<Backedge, ExecutionError> {
    let attempt = admitted.attempt();
    let root = attempt.root();
    let mut function = None;
    for candidate in functions {
        attempt.work(1)?;
        if candidate.id == root {
            require(attempt, || function.replace(candidate).is_none())?;
        }
    }
    let function = function.ok_or_else(mismatch)?;
    let entry = block(attempt, function, function.entry)?;
    attempt.work(1)?;
    let [Statement::Let { local: owner, .. }] = entry.statements.as_slice() else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let Terminator::Goto { target: header } = entry.terminator else {
        return Err(mismatch());
    };
    let header = block(attempt, function, header)?;
    attempt.work(1)?;
    let Terminator::Branch {
        then_target: body,
        else_target: exit,
        ..
    } = header.terminator
    else {
        return Err(mismatch());
    };
    let body = block(attempt, function, body)?;
    attempt.work(1)?;
    let Terminator::Branch {
        condition,
        then_target,
        else_target,
    } = &body.terminator
    else {
        return Err(mismatch());
    };
    let state = BackedgeState {
        commit: scalar.rows.last().ok_or_else(mismatch)?.after,
        root_return: RootReturnState::Live,
    };
    let publication = state.commit.publication.ok_or_else(mismatch)?;
    require(attempt, || {
        (1..=COMPUTE_OCCURRENCES).contains(&occurrence)
            && (!ends_at_header || occurrence == THIRD_OCCURRENCE)
            && publication.occurrence == occurrence
    })?;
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
    require(
        attempt,
        || matches!(left.kind, ExprKind::Local(local) if local == publication.local),
    )?;
    attempt.work(1)?;
    let (ExprKind::IntegerLiteral(bound), CalleeValue::Range(_, value)) =
        (&right.kind, publication.value)
    else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let (expected_arm, row_count) = if value <= *bound {
        (*then_target, THEN_ROWS)
    } else {
        (*else_target, ELSE_ROWS)
    };
    let terminal = occurrence == COMPUTE_OCCURRENCES;
    let row_count = if ends_at_header {
        row_count
            .checked_sub(HEADER_BRANCH_ROWS)
            .ok_or_else(mismatch)?
    } else if terminal {
        row_count
            .checked_add(ROOT_RETURN_ROWS)
            .ok_or_else(mismatch)?
    } else {
        row_count
    };
    let mut producer = Producer {
        admitted,
        operations,
        owner: *owner,
        reused: (occurrence > 1).then_some(publication),
        state,
        origin: publication.origin,
        block: body.id,
        statement: body.statements.len(),
        rows: Vec::new(),
    };
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut producer.rows, row_count, cleanup)?;
    let selected = producer.branch(body)?;
    require(attempt, || selected == expected_arm)?;
    check(CheckedBoundary::Branch(&mut producer.rows))?;
    let branch_end = producer.rows.len();
    let arm = block(attempt, function, selected)?;
    let stage = if selected == *then_target {
        FieldCommitStage::InnerThen
    } else {
        FieldCommitStage::InnerElse
    };
    producer.field_assignment(arm, stage, |_| Ok(()))?;
    // The bounded first assignment is checked before even inspecting its
    // successor terminator. The same buffer remains under the cleanup scope.
    check(CheckedBoundary::Assignment(
        &mut producer.rows[branch_end..],
    ))?;
    let assignment_end = producer.rows.len();
    let join_target = producer.goto(arm)?;
    // Check the enqueue before looking up or selecting any work at the join.
    check(CheckedBoundary::ArmGoto(
        &mut producer.rows[assignment_end..],
    ))?;
    let join = block(attempt, function, join_target)?;
    // A Drive dispatch ends with the original RHS queued but unselected.
    producer.field_assignment(join, FieldCommitStage::LoopJoin, &mut check)?;
    let joined_goto_start = producer.rows.len();
    let backedge = producer.goto(join)?;
    require(attempt, || backedge == header.id)?;
    check(CheckedBoundary::JoinedGoto {
        prefix: &mut producer.rows,
        start: joined_goto_start,
    })?;
    if !ends_at_header {
        let selected = producer.branch(header)?;
        if terminal {
            require(attempt, || selected == exit)?;
            producer.return_root(block(attempt, function, selected)?)?;
        } else {
            require(attempt, || selected == body.id)?;
        }
    }
    require(attempt, || producer.rows.len() == row_count)?;
    Ok(Backedge {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        executable: admitted.contract().executable,
        ends_at_header,
        rows: producer.rows,
    })
}
