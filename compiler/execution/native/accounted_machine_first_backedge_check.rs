//! Independent original-MIR checks for compute's updates and backedges.

use super::super::contract::{Contract, Role};
use super::super::ExecutionError;
use super::accounted_machine_callee::{CalleeGate, CalleeValue};
use super::accounted_machine_first_backedge::{
    Backedge, BackedgePhase, BackedgeRow, BackedgeState, RootReturnState, COMPUTE_OCCURRENCES,
    THIRD_OCCURRENCE,
};
use super::accounted_machine_first_next::FirstNextSlot;
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::accounted_machine_scalar_commit::{
    CheckedFirstScalarCommit, LocalPublication, ScalarCommit, ScalarCommitPhase,
};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::ast::BinaryOp;
use crate::hir::{
    ExprKind, ExprType, FieldId, FunctionId, LocalId, Place, RangeTypeId, RecordId, TypedExpr,
    ValueType,
};
use crate::lexer::Span;
use crate::mir::{
    BasicBlock, BasicBlockId, MirFunction, Origin, OriginKind, Statement, Terminator,
};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original compute first backedge")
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
pub(super) enum FieldCommitStage {
    InnerThen,
    InnerElse,
    LoopJoin,
}

#[derive(Clone, Copy)]
struct Position {
    block: BasicBlockId,
    cursor: usize,
    origin: Origin,
    role: Role,
}

struct Source<'a, 's> {
    contract: &'s Contract<'a>,
    attempt: &'s Attempt<'a>,
    original: &'a MirFunction,
    header: BasicBlockId,
    body: BasicBlockId,
    exit: BasicBlockId,
    then: BasicBlockId,
    otherwise: BasicBlockId,
    let_origin: Origin,
    state_local: LocalId,
    next_local: LocalId,
    record: RecordId,
    x: FieldId,
    left: FieldId,
}

struct FieldAssignment<'a> {
    position: Position,
    destination: NextPayload,
    rhs: &'a TypedExpr,
    field: (FieldId, RangeTypeId),
}

fn block<'a>(
    attempt: &Attempt<'_>,
    original: &'a MirFunction,
    id: BasicBlockId,
) -> Result<&'a BasicBlock, ExecutionError> {
    for (actual, candidate) in original.blocks() {
        attempt.work(1)?;
        if id == actual {
            return Ok(candidate);
        }
    }
    Err(mismatch())
}

fn goto(attempt: &Attempt<'_>, block: &BasicBlock) -> Result<BasicBlockId, ExecutionError> {
    attempt.work(1)?;
    match block.terminator() {
        Terminator::Goto { target } => Ok(*target),
        _ => Err(mismatch()),
    }
}

fn origin(span: Span) -> Origin {
    Origin {
        span,
        kind: OriginKind::Statement,
    }
}

impl<'a, 's> Source<'a, 's> {
    fn new(admitted: &'s AdmittedAttempt<'a, '_>) -> Result<Self, ExecutionError> {
        let attempt = admitted.attempt();
        let contract = admitted.contract();
        let executable = contract.executable;
        let root = attempt.root();
        equal(attempt, root, FunctionId(2))?;
        equal(attempt, contract.entry(), root)?;
        equal(attempt, contract.functions().first().copied(), Some(root))?;
        let original = executable.function_with_work(root, || attempt.work(1))?;
        equal(attempt, original.function(), root)?;
        equal(
            attempt,
            (original.cleanup.is_none(), original.temporaries.is_none()),
            (true, true),
        )?;
        let entry = block(attempt, original, original.entry())?;
        attempt.work(1)?;
        let [Statement::Let {
            local: state_local,
            initializer,
            ..
        }] = entry.statements()
        else {
            return Err(mismatch());
        };
        let ExprType::Record(record) = initializer.ty else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let state_definition = executable
            .program
            .locals()
            .get(state_local.0)
            .ok_or_else(mismatch)?;
        equal(
            attempt,
            (
                state_definition.id,
                state_definition.function,
                state_definition.ty,
                state_definition.mutable,
            ),
            (*state_local, root, ValueType::Record(record), true),
        )?;

        let header = goto(attempt, entry)?;
        let header_block = block(attempt, original, header)?;
        equal(attempt, header_block.statements().len(), 0)?;
        attempt.work(1)?;
        let Terminator::Branch {
            condition,
            then_target: body,
            else_target,
        } = header_block.terminator()
        else {
            return Err(mismatch());
        };
        equal(attempt, *body != *else_target, true)?;
        let exit = *else_target;
        block(attempt, original, exit)?;
        attempt.work(1)?;
        let ExprKind::Binary {
            op: BinaryOp::LessEqual,
            right,
            ..
        } = &condition.kind
        else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let ExprKind::CopyFieldRead {
            owner: left_owner,
            record: left_record,
            field: left,
        } = &right.kind
        else {
            return Err(mismatch());
        };
        equal(
            attempt,
            (*left_owner, *left_record),
            (Place::Local(*state_local), record),
        )?;
        let body_block = block(attempt, original, *body)?;
        attempt.work(1)?;
        let [Statement::Let {
            local: next_local,
            initializer,
            span,
        }] = body_block.statements()
        else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let next_definition = executable
            .program
            .locals()
            .get(next_local.0)
            .ok_or_else(mismatch)?;
        equal(
            attempt,
            (
                next_definition.id,
                next_definition.function,
                ExprType::from(next_definition.ty),
            ),
            (*next_local, root, initializer.ty),
        )?;
        equal(attempt, *state_local != *next_local, true)?;
        attempt.work(1)?;
        let ExprKind::Call { arguments, .. } = &initializer.kind else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let [argument] = arguments.as_slice() else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let ExprKind::CopyFieldRead {
            owner: x_owner,
            record: x_record,
            field: x,
        } = &argument.kind
        else {
            return Err(mismatch());
        };
        equal(
            attempt,
            (*x_owner, *x_record),
            (Place::Local(*state_local), record),
        )?;
        equal(attempt, left != x, true)?;
        attempt.work(1)?;
        let Terminator::Branch {
            then_target: then,
            else_target,
            ..
        } = body_block.terminator()
        else {
            return Err(mismatch());
        };
        equal(attempt, then != else_target, true)?;
        block(attempt, original, *then)?;
        block(attempt, original, *else_target)?;
        Ok(Self {
            attempt,
            contract,
            original,
            header,
            body: *body,
            exit,
            then: *then,
            otherwise: *else_target,
            let_origin: origin(*span),
            state_local: *state_local,
            next_local: *next_local,
            record,
            x: *x,
            left: *left,
        })
    }

    fn join(&self) -> Result<BasicBlockId, ExecutionError> {
        let join = goto(self.attempt, block(self.attempt, self.original, self.then)?)?;
        let otherwise = block(self.attempt, self.original, self.otherwise)?;
        equal(self.attempt, goto(self.attempt, otherwise)?, join)?;
        block(self.attempt, self.original, join)?;
        Ok(join)
    }

    fn terminator(&self, id: BasicBlockId) -> Result<(Position, &'a Terminator), ExecutionError> {
        let block = block(self.attempt, self.original, id)?;
        let origin = self
            .contract
            .executable
            .origin_with_work(self.attempt.root(), id, || self.attempt.work(1))?;
        self.attempt.work(1)?;
        Ok((
            Position {
                block: id,
                cursor: block.statements().len(),
                origin,
                role: Role::Terminator,
            },
            block.terminator(),
        ))
    }

    fn assignment(&self, stage: FieldCommitStage) -> Result<FieldAssignment<'a>, ExecutionError> {
        let (id, expected_field) = match stage {
            FieldCommitStage::InnerThen => (self.then, self.x),
            FieldCommitStage::InnerElse => (self.otherwise, self.x),
            FieldCommitStage::LoopJoin => (self.join()?, self.left),
        };
        self.attempt.work(1)?;
        let [Statement::CopyFieldAssign {
            owner,
            record,
            field,
            value,
            span,
            ..
        }] = block(self.attempt, self.original, id)?.statements()
        else {
            return Err(mismatch());
        };
        equal(
            self.attempt,
            (*owner, *record, *field),
            (self.state_local, self.record, expected_field),
        )?;
        let ty = self.field_type(*field)?;
        equal(self.attempt, value.ty, ExprType::Range(ty))?;
        Ok(FieldAssignment {
            position: Position {
                block: id,
                cursor: 0,
                origin: origin(*span),
                role: Role::Statement,
            },
            destination: NextPayload::CommitField {
                frame: 0,
                local: *owner,
                record: *record,
                field: *field,
                block: id,
                statement: 0,
            },
            rhs: value,
            field: (*field, ty),
        })
    }

    fn field_type(&self, field: FieldId) -> Result<RangeTypeId, ExecutionError> {
        self.attempt.work(1)?;
        let program = &self.contract.executable.program;
        let definition = program.fields().get(field.0).ok_or_else(mismatch)?;
        equal(
            self.attempt,
            (definition.id, definition.record),
            (field, self.record),
        )?;
        self.attempt.work(1)?;
        definition.range_type().ok_or_else(mismatch)
    }

    fn range(&self, ty: RangeTypeId, value: i128) -> Result<CalleeValue, ExecutionError> {
        self.attempt.work(1)?;
        let definition = self
            .contract
            .executable
            .program
            .ranges()
            .get(ty.0)
            .ok_or_else(mismatch)?;
        equal(self.attempt, definition.id, ty)?;
        equal(
            self.attempt,
            (i128::from(definition.min)..=i128::from(definition.max)).contains(&value),
            true,
        )?;
        Ok(CalleeValue::Range(
            ty,
            i64::try_from(value).map_err(|_| mismatch())?,
        ))
    }

    fn task(
        &self,
        position: Position,
        kind: NextTaskKind,
        payload: NextPayload,
        expression: Option<(&TypedExpr, u8)>,
    ) -> Result<NextTask, ExecutionError> {
        let expression_ordinal = if let Some((expression, _)) = expression {
            let mut found = None;
            for &(source, ordinal) in self.contract.expressions() {
                self.attempt.work(1)?;
                if std::ptr::eq(source, expression) {
                    equal(self.attempt, found.replace(ordinal), None)?;
                }
            }
            Some(found.ok_or_else(mismatch)?)
        } else {
            None
        };
        let (role, span) = match expression {
            Some((expression, _)) => (Role::Expression, expression.span),
            None => (position.role, position.origin.span),
        };
        let mut found = None;
        for site in self.contract.sites() {
            self.attempt.work(1)?;
            if (
                site.function,
                site.block,
                site.statement,
                site.role,
                site.origin,
            ) == (
                self.attempt.root(),
                position.block,
                position.cursor,
                role,
                span,
            ) && expression_ordinal.map_or(true, |ordinal| ordinal == site.ordinal)
            {
                equal(self.attempt, found.replace(site.ordinal), None)?;
            }
        }
        let operation = found
            .ok_or_else(mismatch)?
            .checked_add(1)
            .ok_or_else(mismatch)?;
        let (expression, depth) = expression.map_or((None, 0), |(expression, depth)| {
            (Some(expression.span), depth)
        });
        Ok(NextTask {
            request_id: self.attempt.request_identity(),
            attempt_id: self.attempt.identity(),
            root: self.attempt.root(),
            kind,
            frame: 0,
            operation: u32::try_from(operation).map_err(|_| mismatch())?,
            nominal_ordinal: None,
            origin: position.origin.span,
            expression,
            depth,
            payload,
        })
    }
}

impl BackedgeState {
    fn original_loop(&self) -> &super::accounted_machine_loop_entry::LoopEntryState {
        &self.commit.machine.next.machine
    }

    fn original_loop_mut(&mut self) -> &mut super::accounted_machine_loop_entry::LoopEntryState {
        &mut self.commit.machine.next.machine
    }
}

impl Source<'_, '_> {
    fn next_value(&self, state: &BackedgeState) -> Result<CalleeValue, ExecutionError> {
        let next = &state.commit.machine.next;
        equal(self.attempt, next.local, self.next_local)?;
        self.attempt.work(1)?;
        let FirstNextSlot::Available(value @ CalleeValue::Range(ty, scalar)) = next.local_state
        else {
            return Err(mismatch());
        };
        equal(self.attempt, self.field_type(self.x)?, ty)?;
        self.range(ty, i128::from(scalar))?;
        Ok(value)
    }

    fn prior_publication(
        &self,
        state: &BackedgeState,
        occurrence: u8,
    ) -> Result<LocalPublication, ExecutionError> {
        let value = self.next_value(state)?;
        let previous = self.task(
            Position {
                block: self.body,
                cursor: 0,
                origin: self.let_origin,
                role: Role::Statement,
            },
            NextTaskKind::Drive,
            NextPayload::None,
            None,
        )?;
        let expected = LocalPublication {
            request_id: self.attempt.request_identity(),
            attempt_id: self.attempt.identity(),
            root: self.attempt.root(),
            frame: 0,
            local: self.next_local,
            block: self.body,
            operation: usize::try_from(previous.operation).map_err(|_| mismatch())?,
            origin: self.let_origin,
            occurrence,
            value,
        };
        equal(self.attempt, state.commit.publication, Some(expected))?;
        Ok(expected)
    }

    fn field_value(
        &self,
        state: &BackedgeState,
        owner: Place,
        record: RecordId,
        field: FieldId,
    ) -> Result<(usize, CalleeValue), ExecutionError> {
        equal(
            self.attempt,
            (owner, record),
            (Place::Local(self.state_local), self.record),
        )?;
        self.attempt.work(1)?;
        let CalleeValue::Record(actual_record, fields) = state.original_loop().slot_value else {
            return Err(mismatch());
        };
        equal(self.attempt, actual_record, record)?;
        let mut found = None;
        for (index, (candidate, ty, scalar)) in fields.into_iter().enumerate() {
            self.attempt.work(1)?;
            if candidate == field {
                equal(self.attempt, self.field_type(field)?, ty)?;
                let value = self.range(ty, i128::from(scalar))?;
                equal(self.attempt, found.replace((index, value)), None)?;
            }
        }
        found.ok_or_else(mismatch)
    }

    fn operand(
        &self,
        state: &BackedgeState,
        expression: &TypedExpr,
    ) -> Result<(CalleeValue, bool), ExecutionError> {
        self.attempt.work(1)?;
        match &expression.kind {
            ExprKind::IntegerLiteral(value) => {
                equal(self.attempt, expression.ty, ExprType::IntegerLiteral)?;
                Ok((CalleeValue::Raw(*value), false))
            }
            ExprKind::Local(local) => {
                equal(self.attempt, *local, self.next_local)?;
                let value = self.next_value(state)?;
                equal(
                    self.attempt,
                    expression.ty,
                    ExprType::Range(self.field_type(self.x)?),
                )?;
                Ok((value, true))
            }
            ExprKind::CopyFieldRead {
                owner,
                record,
                field,
            } => {
                equal(
                    self.attempt,
                    expression.ty,
                    ExprType::Range(self.field_type(*field)?),
                )?;
                let (_, value) = self.field_value(state, *owner, *record, *field)?;
                Ok((value, true))
            }
            _ => Err(mismatch()),
        }
    }

    fn assignment_value(
        &self,
        stage: FieldCommitStage,
        assignment: &FieldAssignment<'_>,
        state: &BackedgeState,
    ) -> Result<CalleeValue, ExecutionError> {
        self.attempt.work(1)?;
        match (stage, &assignment.rhs.kind) {
            (FieldCommitStage::InnerThen, ExprKind::Local(local)) => {
                equal(self.attempt, *local, self.next_local)?;
                self.next_value(state)
            }
            (
                FieldCommitStage::InnerElse | FieldCommitStage::LoopJoin,
                ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    left,
                    right,
                },
            ) => {
                self.attempt.work(1)?;
                match (stage, &left.kind) {
                    (FieldCommitStage::InnerElse, ExprKind::Local(local)) => {
                        equal(self.attempt, *local, self.next_local)?;
                    }
                    (FieldCommitStage::LoopJoin, ExprKind::CopyFieldRead { field, .. }) => {
                        equal(self.attempt, *field, self.left)?;
                    }
                    _ => return Err(mismatch()),
                }
                self.attempt.work(1)?;
                if !matches!(right.kind, ExprKind::IntegerLiteral(_)) {
                    return Err(mismatch());
                }
                let left = self.operand(state, left)?.0;
                let right = self.operand(state, right)?.0;
                self.range(
                    assignment.field.1,
                    number(left)?
                        .checked_sub(number(right)?)
                        .ok_or_else(mismatch)?,
                )
            }
            _ => Err(mismatch()),
        }
    }

    fn pending_field_task(
        &self,
        state: &BackedgeState,
        stage: FieldCommitStage,
        assignment: &FieldAssignment<'_>,
    ) -> Result<NextTask, ExecutionError> {
        let machine = &state.original_loop().machine;
        let position = assignment.position;
        if matches!(
            stage,
            FieldCommitStage::InnerThen | FieldCommitStage::InnerElse
        ) {
            let (_, terminator) = self.terminator(self.body)?;
            let Terminator::Branch {
                condition,
                then_target,
                else_target,
            } = terminator
            else {
                return Err(mismatch());
            };
            self.attempt.work(1)?;
            let ExprKind::Binary {
                op: BinaryOp::LessEqual,
                left,
                right,
            } = &condition.kind
            else {
                return Err(mismatch());
            };
            let left = number(self.operand(state, left)?.0)?;
            let right = number(self.operand(state, right)?.0)?;
            let selected = if left <= right {
                *then_target
            } else {
                *else_target
            };
            equal(self.attempt, position.block, selected)?;
        }
        let commit = self.task(position, NextTaskKind::Commit, assignment.destination, None)?;
        let drive = NextTask {
            kind: NextTaskKind::Drive,
            payload: NextPayload::None,
            ..commit
        };
        equal(self.attempt, state.original_loop().block, position.block)?;
        equal(
            self.attempt,
            usize::from(machine.statement_cursor),
            position.cursor.checked_add(1).ok_or_else(mismatch)?,
        )?;
        equal(
            self.attempt,
            (machine.frame_count, state.commit.machine.frame.is_none()),
            (1, true),
        )?;
        equal(
            self.attempt,
            (machine.slot_count, machine.queue_len, machine.values_len),
            (2, 2, 1),
        )?;
        for (actual, expected) in
            machine
                .queue
                .iter()
                .zip([Some(drive), Some(commit), None, None, None, None])
        {
            equal(self.attempt, *actual, expected)?;
        }
        Ok(commit)
    }

    fn verify_field_custody(
        &self,
        state: &BackedgeState,
        value: CalleeValue,
    ) -> Result<(), ExecutionError> {
        let context = state.original_loop();
        let machine = &context.machine;
        equal(self.attempt, machine.values, [Some(value), None])?;
        equal(
            self.attempt,
            (machine.held, machine.left_operand),
            (None, None),
        )?;
        equal(
            self.attempt,
            (context.predicate, context.pending_predicate),
            (None, None),
        )
    }

    fn verify_pending_field(
        &self,
        state: &BackedgeState,
        stage: FieldCommitStage,
        assignment: &FieldAssignment<'_>,
    ) -> Result<NextTask, ExecutionError> {
        let commit = self.pending_field_task(state, stage, assignment)?;
        let value = self.assignment_value(stage, assignment, state)?;
        self.verify_field_custody(state, value)?;
        self.field_value(
            state,
            Place::Local(self.state_local),
            self.record,
            assignment.field.0,
        )?;
        Ok(commit)
    }
}

/// The stage selects the statement from retained source. Queue metadata and
/// the proposed active block cannot redirect the checker to a different site.
pub(super) fn check_field_destination(
    admitted: &AdmittedAttempt<'_, '_>,
    state: &BackedgeState,
    stage: FieldCommitStage,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let result = (|| {
        attempt.require_executable(admitted.contract().executable)?;
        let source = Source::new(admitted)?;
        source.prior_publication(state, 1)?;
        let assignment = source.assignment(stage)?;
        source.verify_pending_field(state, stage, &assignment)?;
        Ok(())
    })();
    result.map_err(|error| attempt.fail(error))
}

/// Read the already-checked scalar publication by value. The staged
/// CopyFieldAssign proposal cannot substitute a different next occurrence.
pub(super) fn check_reused_field_destination(
    admitted: &AdmittedAttempt<'_, '_>,
    state: &BackedgeState,
    stage: FieldCommitStage,
    initial: LocalPublication,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let result = (|| {
        attempt.require_executable(admitted.contract().executable)?;
        let source = Source::new(admitted)?;
        equal(attempt, initial.occurrence > 1, true)?;
        let publication = source.prior_publication(state, initial.occurrence)?;
        equal(attempt, publication, initial)?;
        let assignment = source.assignment(stage)?;
        source.verify_pending_field(state, stage, &assignment)?;
        Ok(())
    })();
    result.map_err(|error| attempt.fail(error))
}

fn number(value: CalleeValue) -> Result<i128, ExecutionError> {
    match value {
        CalleeValue::Raw(value) | CalleeValue::Range(_, value) => Ok(i128::from(value)),
        CalleeValue::Record(_, _) => Err(mismatch()),
    }
}

fn compare_state(
    attempt: &Attempt<'_>,
    actual: &BackedgeState,
    expected: &BackedgeState,
) -> Result<(), ExecutionError> {
    let a = actual.original_loop();
    let e = expected.original_loop();
    equal(
        attempt,
        actual.commit.publication,
        expected.commit.publication,
    )?;
    equal(
        attempt,
        actual.commit.machine.frame,
        expected.commit.machine.frame,
    )?;
    equal(
        attempt,
        actual.commit.machine.argument_completion,
        expected.commit.machine.argument_completion,
    )?;
    equal(
        attempt,
        actual.commit.machine.next.local,
        expected.commit.machine.next.local,
    )?;
    equal(
        attempt,
        (actual.commit.machine.next.local_state, actual.root_return),
        (
            expected.commit.machine.next.local_state,
            expected.root_return,
        ),
    )?;
    equal(
        attempt,
        (a.block, a.predicate, a.pending_predicate),
        (e.block, e.predicate, e.pending_predicate),
    )?;
    equal(attempt, a.slot_value, e.slot_value)?;
    for (actual, expected) in a.machine.queue.iter().zip(e.machine.queue.iter()) {
        equal(attempt, actual, expected)?;
    }
    for (actual, expected) in a.machine.values.iter().zip(e.machine.values.iter()) {
        equal(attempt, actual, expected)?;
    }
    let a = &a.machine;
    let e = &e.machine;
    equal(
        attempt,
        (a.queue_len, a.queue_capacity),
        (e.queue_len, e.queue_capacity),
    )?;
    equal(
        attempt,
        (a.values_len, a.values_capacity),
        (e.values_len, e.values_capacity),
    )?;
    equal(
        attempt,
        (a.frame_count, a.frame_capacity),
        (e.frame_count, e.frame_capacity),
    )?;
    equal(
        attempt,
        (a.slot_count, a.slot_capacity),
        (e.slot_count, e.slot_capacity),
    )?;
    equal(attempt, a.statement_cursor, e.statement_cursor)?;
    equal(attempt, (a.held, a.left_operand), (e.held, e.left_operand))?;
    equal(attempt, (a.steps, a.storage), (e.steps, e.storage))
}

struct Checker<'a, 's, 'r> {
    source: Source<'a, 's>,
    rows: std::slice::Iter<'r, BackedgeRow>,
    state: BackedgeState,
    origin: Origin,
}

impl Checker<'_, '_, '_> {
    fn row(
        &mut self,
        phase: BackedgePhase,
        task: NextTask,
        after: BackedgeState,
        gate: Option<CalleeGate>,
    ) -> Result<(), ExecutionError> {
        let attempt = self.source.attempt;
        attempt.work(1)?;
        let actual = self.rows.next().ok_or_else(mismatch)?;
        equal(attempt, actual.phase, phase)?;
        equal(attempt, actual.task, task)?;
        equal(attempt, actual.origin, self.origin)?;
        equal(attempt, actual.gate, gate)?;
        compare_state(attempt, &actual.before, &self.state)?;
        compare_state(attempt, &actual.after, &after)?;
        self.state = after;
        Ok(())
    }

    fn pop(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.original_loop_mut().machine;
        let mut found = None;
        for (index, slot) in machine.queue.iter_mut().enumerate().rev() {
            self.source.attempt.work(1)?;
            if let Some(queued) = slot {
                equal(self.source.attempt, *queued, task)?;
                *slot = None;
                found = Some(index);
                break;
            }
        }
        let index = found.ok_or_else(mismatch)?;
        equal(
            self.source.attempt,
            usize::from(machine.queue_len),
            index.checked_add(1).ok_or_else(mismatch)?,
        )?;
        machine.queue_len = u8::try_from(index).map_err(|_| mismatch())?;
        self.row(BackedgePhase::PopTask, task, after, None)
    }

    fn push(
        &mut self,
        acting: NextTask,
        task: NextTask,
        phase: BackedgePhase,
    ) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.original_loop_mut().machine;
        let mut written = false;
        for (index, slot) in machine.queue.iter_mut().enumerate() {
            self.source.attempt.work(1)?;
            if slot.is_some() {
                continue;
            }
            equal(self.source.attempt, index, usize::from(machine.queue_len))?;
            equal(
                self.source.attempt,
                index < usize::from(machine.queue_capacity),
                true,
            )?;
            *slot = Some(task);
            machine.queue_len = machine.queue_len.checked_add(1).ok_or_else(mismatch)?;
            written = true;
            break;
        }
        equal(self.source.attempt, written, true)?;
        self.row(phase, acting, after, None)
    }

    fn fuel(&mut self, task: NextTask) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.original_loop_mut().machine;
        let steps = machine
            .steps
            .checked_add(self.source.contract.schema().fuel_unit())
            .ok_or_else(mismatch)?;
        machine.steps = steps;
        self.row(
            BackedgePhase::Fuel,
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

    fn storage(
        &mut self,
        phase: BackedgePhase,
        task: NextTask,
        after: BackedgeState,
    ) -> Result<(), ExecutionError> {
        self.row(
            phase,
            task,
            after,
            Some(CalleeGate {
                kind: NextGate::Storage,
                prospective: self.state.original_loop().machine.storage,
            }),
        )
    }

    fn publish(&mut self, task: NextTask, value: CalleeValue) -> Result<(), ExecutionError> {
        let mut after = self.state;
        let machine = &mut after.original_loop_mut().machine;
        let len = machine.values_len;
        equal(self.source.attempt, len < machine.values_capacity, true)?;
        let slot = machine
            .values
            .get_mut(usize::from(len))
            .ok_or_else(mismatch)?;
        equal(self.source.attempt, *slot, None)?;
        *slot = Some(value);
        machine.values_len = len.checked_add(1).ok_or_else(mismatch)?;
        machine.held = None;
        if let CalleeValue::Record(_, fields) = value {
            self.source.attempt.work(1)?;
            let payload = self.source.contract.schedule().machine[5]
                .checked_mul(fields.len())
                .and_then(|bytes| u64::try_from(bytes).ok())
                .ok_or_else(mismatch)?;
            let prospective = machine.storage.checked_add(payload).ok_or_else(mismatch)?;
            machine.storage = prospective;
            return self.row(
                BackedgePhase::PublishValue,
                task,
                after,
                Some(CalleeGate {
                    kind: NextGate::Storage,
                    prospective,
                }),
            );
        }
        self.storage(BackedgePhase::PublishValue, task, after)
    }

    fn leaf(
        &mut self,
        position: Position,
        expression: &TypedExpr,
        depth: u8,
    ) -> Result<CalleeValue, ExecutionError> {
        let task = self.source.task(
            position,
            NextTaskKind::Eval,
            NextPayload::None,
            Some((expression, depth)),
        )?;
        self.eval(task)?;
        let (value, copied) = self.source.operand(&self.state, expression)?;
        if copied {
            let mut after = self.state;
            after.original_loop_mut().machine.held = Some(value);
            self.row(BackedgePhase::CopyValue, task, after, None)?;
        }
        self.publish(task, value)?;
        Ok(value)
    }

    fn queue_eager<'expr>(
        &mut self,
        position: Position,
        expression: &'expr TypedExpr,
        operator: BinaryOp,
    ) -> Result<(NextTask, &'expr TypedExpr, &'expr TypedExpr), ExecutionError> {
        self.source.attempt.work(1)?;
        let ExprKind::Binary { op, left, right } = &expression.kind else {
            return Err(mismatch());
        };
        equal(self.source.attempt, *op, operator)?;
        let expr_task = self.source.task(
            position,
            NextTaskKind::Eval,
            NextPayload::None,
            Some((expression, 1)),
        )?;
        self.eval(expr_task)?;
        let continuation = NextTask {
            kind: NextTaskKind::Binary,
            depth: 0,
            payload: NextPayload::Binary {
                op: *op,
                ty: expression.ty,
            },
            ..expr_task
        };
        for task in [
            continuation,
            self.source.task(
                position,
                NextTaskKind::Eval,
                NextPayload::None,
                Some((right, 2)),
            )?,
            self.source.task(
                position,
                NextTaskKind::Eval,
                NextPayload::None,
                Some((left, 2)),
            )?,
        ] {
            self.push(expr_task, task, BackedgePhase::QueueTask)?;
        }
        Ok((continuation, left, right))
    }

    fn eager(
        &mut self,
        position: Position,
        expression: &TypedExpr,
        operator: BinaryOp,
    ) -> Result<(NextTask, i128, i128), ExecutionError> {
        let (continuation, left, right) = self.queue_eager(position, expression, operator)?;
        let left_value = self.leaf(position, left, 2)?;
        let right_value = self.leaf(position, right, 2)?;
        let (left, right) = self.take_eager(continuation, left_value, right_value)?;
        Ok((continuation, left, right))
    }

    fn take_eager(
        &mut self,
        continuation: NextTask,
        left_value: CalleeValue,
        right_value: CalleeValue,
    ) -> Result<(i128, i128), ExecutionError> {
        self.pop(continuation)?;
        let mut after = self.state;
        {
            let machine = &mut after.original_loop_mut().machine;
            equal(
                self.source.attempt,
                machine.values,
                [Some(left_value), Some(right_value)],
            )?;
            machine.values[1] = None;
            machine.values_len = 1;
            machine.held = Some(right_value);
        }
        self.row(BackedgePhase::TakeRight, continuation, after, None)?;
        {
            let machine = &mut after.original_loop_mut().machine;
            machine.values[0] = None;
            machine.values_len = 0;
            machine.left_operand = Some(left_value);
        }
        self.row(BackedgePhase::TakeLeft, continuation, after, None)?;
        Ok((number(left_value)?, number(right_value)?))
    }

    fn publish_subtraction(
        &mut self,
        binary: NextTask,
        ty: RangeTypeId,
        left: i128,
        right: i128,
    ) -> Result<CalleeValue, ExecutionError> {
        let computed = left.checked_sub(right).ok_or_else(mismatch)?;
        let value = self.source.range(ty, computed)?;
        let mut after = self.state;
        let machine = &mut after.original_loop_mut().machine;
        machine.held = Some(value);
        machine.left_operand = None;
        self.row(BackedgePhase::Subtract, binary, after, None)?;
        self.publish(binary, value)?;
        Ok(value)
    }

    fn branch(
        &mut self,
        block: BasicBlockId,
        incoming: NextTask,
    ) -> Result<NextTask, ExecutionError> {
        let (position, terminator) = self.source.terminator(block)?;
        let Terminator::Branch {
            condition,
            then_target,
            else_target,
        } = terminator
        else {
            return Err(mismatch());
        };
        equal(self.source.attempt, condition.ty, ExprType::Bool)?;
        equal(self.source.attempt, *then_target != *else_target, true)?;
        equal(self.source.attempt, self.state.original_loop().block, block)?;
        equal(
            self.source.attempt,
            usize::from(self.state.original_loop().machine.statement_cursor),
            position.cursor,
        )?;
        self.pop(incoming)?;
        self.origin = position.origin;
        self.fuel(incoming)?;
        let select = self.source.task(
            position,
            NextTaskKind::Select,
            NextPayload::Select {
                then_target: *then_target,
                else_target: *else_target,
            },
            None,
        )?;
        let condition_task = self.source.task(
            position,
            NextTaskKind::Eval,
            NextPayload::None,
            Some((condition, 1)),
        )?;
        self.push(incoming, select, BackedgePhase::QueueTask)?;
        self.push(incoming, condition_task, BackedgePhase::QueueTask)?;
        let (binary, left, right) = self.eager(position, condition, BinaryOp::LessEqual)?;
        let predicate = left <= right;
        let mut after = self.state;
        let context = after.original_loop_mut();
        context.pending_predicate = Some(predicate);
        context.machine.held = None;
        context.machine.left_operand = None;
        self.row(BackedgePhase::Compare, binary, after, None)?;
        let context = after.original_loop_mut();
        equal(
            self.source.attempt,
            context.machine.values_len < context.machine.values_capacity,
            true,
        )?;
        context.pending_predicate = None;
        context.predicate = Some(predicate);
        context.machine.values_len = 1;
        self.storage(BackedgePhase::PublishPredicate, binary, after)?;

        self.pop(select)?;
        after = self.state;
        let context = after.original_loop_mut();
        context.machine.values_len = 0;
        context.pending_predicate = context.predicate.take();
        self.row(BackedgePhase::TakePredicate, select, after, None)?;
        let context = after.original_loop_mut();
        context.block = if context.pending_predicate.take().ok_or_else(mismatch)? {
            *then_target
        } else {
            *else_target
        };
        context.machine.statement_cursor = 0;
        self.row(BackedgePhase::SelectBlock, select, after, None)?;
        let selected_drive = NextTask {
            kind: NextTaskKind::Drive,
            payload: NextPayload::None,
            ..select
        };
        self.push(select, selected_drive, BackedgePhase::QueueSelectedDrive)?;
        Ok(selected_drive)
    }

    fn return_root(
        &mut self,
        incoming: NextTask,
        publication: LocalPublication,
    ) -> Result<(), ExecutionError> {
        let attempt = self.source.attempt;
        let (position, terminator) = self.source.terminator(self.source.exit)?;
        let Terminator::Return { value: operand } = terminator else {
            return Err(mismatch());
        };
        equal(attempt, position.cursor, 0)?;
        equal(attempt, self.state.original_loop().block, self.source.exit)?;
        equal(
            attempt,
            self.state.original_loop().machine.statement_cursor,
            0,
        )?;
        self.pop(incoming)?;
        self.origin = position.origin;
        self.fuel(incoming)?;
        let ret = self
            .source
            .task(position, NextTaskKind::Return, NextPayload::None, None)?;
        let eval = self.source.task(
            position,
            NextTaskKind::Eval,
            NextPayload::None,
            Some((operand, 1)),
        )?;
        self.push(incoming, ret, BackedgePhase::QueueTask)?;
        self.push(incoming, eval, BackedgePhase::QueueTask)?;
        self.eval(eval)?;

        attempt.work(1)?;
        let ExprKind::Local(local) = operand.kind else {
            return Err(mismatch());
        };
        equal(attempt, local, self.source.state_local)?;
        equal(attempt, operand.ty, ExprType::Record(self.source.record))?;
        attempt.work(1)?;
        let function = self
            .source
            .contract
            .executable
            .program
            .functions()
            .get(attempt.root().0)
            .and_then(|function| function.as_ordinary())
            .ok_or_else(mismatch)?;
        equal(
            attempt,
            (function.id, function.return_type),
            (attempt.root(), Some(ValueType::Record(self.source.record))),
        )?;
        for field in [self.source.x, self.source.left] {
            self.source
                .field_value(&self.state, Place::Local(local), self.source.record, field)?;
        }
        equal(attempt, self.state.root_return, RootReturnState::Live)?;
        let value = self.state.original_loop().slot_value;
        let schedule = self.source.contract.schedule().machine;
        attempt.work(1)?;
        let field_unit = u64::try_from(schedule[5]).map_err(|_| mismatch())?;
        let payload = field_unit.checked_add(field_unit).ok_or_else(mismatch)?;

        let machine = &self.state.original_loop().machine;
        equal(attempt, (machine.held, machine.values_len), (None, 0))?;
        self.storage(BackedgePhase::LookupRootRecord(local), eval, self.state)?;

        let mut moved = self.state;
        moved.root_return = RootReturnState::Moved;
        let machine = &mut moved.original_loop_mut().machine;
        machine.storage = machine.storage.checked_sub(payload).ok_or_else(mismatch)?;
        machine.held = Some(value);
        self.row(BackedgePhase::MoveRootRecord, eval, moved, None)?;
        self.publish(eval, value)?;

        self.pop(ret)?;
        let mut detached = self.state;
        let machine = &mut detached.original_loop_mut().machine;
        equal(
            attempt,
            (machine.values_len, machine.values),
            (1, [Some(value), None]),
        )?;
        machine.values = [None, None];
        machine.values_len = 0;
        machine.held = Some(value);
        machine.storage = machine.storage.checked_sub(payload).ok_or_else(mismatch)?;
        self.row(BackedgePhase::TakeRootReturn, ret, detached, None)?;
        self.publish(ret, value)?;

        let mut retired = self.state;
        equal(attempt, retired.commit.publication, Some(publication))?;
        equal(attempt, retired.commit.machine.frame, None)?;
        equal(
            attempt,
            retired.commit.machine.next.local_state,
            FirstNextSlot::Available(publication.value),
        )?;
        retired.commit.machine.next.local_state = FirstNextSlot::Absent;
        retired.root_return = RootReturnState::Retired;
        let machine = &mut retired.original_loop_mut().machine;
        equal(
            attempt,
            (
                machine.frame_count,
                machine.slot_count,
                machine.slot_capacity,
            ),
            (1, 2, 2),
        )?;
        let slot_unit = u64::try_from(schedule[3]).map_err(|_| mismatch())?;
        let slots = slot_unit.checked_add(slot_unit).ok_or_else(mismatch)?;
        machine.storage = machine.storage.checked_sub(slots).ok_or_else(mismatch)?;
        machine.frame_count = 0;
        machine.slot_count = 0;
        machine.slot_capacity = 0;
        self.row(BackedgePhase::RetireRootFrame, ret, retired, None)?;

        let mut delivered = self.state;
        delivered.root_return = RootReturnState::Delivered;
        let machine = &mut delivered.original_loop_mut().machine;
        equal(attempt, machine.queue, [None; 6])?;
        equal(attempt, (machine.queue_len, machine.values_len), (0, 1))?;
        equal(attempt, machine.values, [Some(value), None])?;
        equal(attempt, machine.held, None)?;
        machine.values = [None, None];
        machine.values_len = 0;
        machine.held = Some(value);
        machine.storage = machine.storage.checked_sub(payload).ok_or_else(mismatch)?;
        self.row(BackedgePhase::DeliverRootReturn, ret, delivered, None)
    }

    fn queue_field_assignment(
        &mut self,
        assignment: &FieldAssignment<'_>,
        incoming: NextTask,
    ) -> Result<NextTask, ExecutionError> {
        let position = assignment.position;
        equal(
            self.source.attempt,
            self.state.original_loop().block,
            position.block,
        )?;
        equal(
            self.source.attempt,
            usize::from(self.state.original_loop().machine.statement_cursor),
            position.cursor,
        )?;
        self.pop(incoming)?;
        self.origin = position.origin;
        self.fuel(incoming)?;
        let mut after = self.state;
        after.original_loop_mut().machine.statement_cursor =
            u8::try_from(position.cursor.checked_add(1).ok_or_else(mismatch)?)
                .map_err(|_| mismatch())?;
        self.row(BackedgePhase::AdvanceCursor, incoming, after, None)?;
        let drive = self
            .source
            .task(position, NextTaskKind::Drive, NextPayload::None, None)?;
        let commit = NextTask {
            kind: NextTaskKind::Commit,
            payload: assignment.destination,
            ..drive
        };
        let rhs = self.source.task(
            position,
            NextTaskKind::Eval,
            NextPayload::None,
            Some((assignment.rhs, 1)),
        )?;
        for queued in [drive, commit, rhs] {
            self.push(incoming, queued, BackedgePhase::QueueTask)?;
        }
        Ok(drive)
    }

    fn assign(
        &mut self,
        stage: FieldCommitStage,
        incoming: NextTask,
    ) -> Result<NextTask, ExecutionError> {
        let assignment = self.source.assignment(stage)?;
        let position = assignment.position;
        let drive = self.queue_field_assignment(&assignment, incoming)?;
        let result = match stage {
            FieldCommitStage::InnerThen => self.leaf(position, assignment.rhs, 1)?,
            FieldCommitStage::InnerElse | FieldCommitStage::LoopJoin => {
                let (binary, left, right) =
                    self.eager(position, assignment.rhs, BinaryOp::Subtract)?;
                self.publish_subtraction(binary, assignment.field.1, left, right)?
            }
        };

        let expected_commit = self
            .source
            .verify_pending_field(&self.state, stage, &assignment)?;
        self.commit_field(&assignment, expected_commit, result)?;
        Ok(drive)
    }

    fn commit_field(
        &mut self,
        assignment: &FieldAssignment<'_>,
        expected_commit: NextTask,
        result: CalleeValue,
    ) -> Result<(), ExecutionError> {
        self.pop(expected_commit)?;
        let mut after = self.state;
        let machine = &mut after.original_loop_mut().machine;
        machine.held = machine.values[0].take();
        equal(self.source.attempt, machine.held, Some(result))?;
        machine.values_len = 0;
        self.row(BackedgePhase::TakeCommit, expected_commit, after, None)?;
        let CalleeValue::Range(ty, value) = result else {
            return Err(mismatch());
        };
        self.storage(BackedgePhase::ReserveCommit, expected_commit, after)?;
        let field_index = self
            .source
            .field_value(
                &after,
                Place::Local(self.source.state_local),
                self.source.record,
                assignment.field.0,
            )?
            .0;
        equal(self.source.attempt, ty, assignment.field.1)?;
        let context = after.original_loop_mut();
        let CalleeValue::Record(id, mut fields) = context.slot_value else {
            return Err(mismatch());
        };
        fields[field_index] = (assignment.field.0, ty, value);
        context.slot_value = CalleeValue::Record(id, fields);
        context.machine.held = None;
        self.row(BackedgePhase::PublishField, expected_commit, after, None)
    }

    fn follow_goto(
        &mut self,
        block: BasicBlockId,
        incoming: NextTask,
    ) -> Result<NextTask, ExecutionError> {
        let (position, terminator) = self.source.terminator(block)?;
        let Terminator::Goto { target } = terminator else {
            return Err(mismatch());
        };
        equal(self.source.attempt, self.state.original_loop().block, block)?;
        equal(
            self.source.attempt,
            usize::from(self.state.original_loop().machine.statement_cursor),
            position.cursor,
        )?;
        self.pop(incoming)?;
        self.origin = position.origin;
        self.fuel(incoming)?;
        let mut after = self.state;
        let context = after.original_loop_mut();
        context.block = *target;
        context.machine.statement_cursor = 0;
        self.row(BackedgePhase::FollowGoto, incoming, after, None)?;
        let drive = self
            .source
            .task(position, NextTaskKind::Drive, NextPayload::None, None)?;
        self.push(incoming, drive, BackedgePhase::QueueTask)?;
        Ok(drive)
    }
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    scalar: &ScalarCommit,
    proposal: &Backedge,
    cleanup: &mut CleanupScope<'_, '_>,
    occurrence: u8,
) -> Result<(), ExecutionError> {
    validate_with_endpoint(admitted, scalar, proposal, cleanup, occurrence, false)
}

pub(super) fn validate_to_header(
    admitted: &AdmittedAttempt<'_, '_>,
    scalar: &ScalarCommit,
    proposal: &Backedge,
    cleanup: &mut CleanupScope<'_, '_>,
    occurrence: u8,
) -> Result<(), ExecutionError> {
    validate_with_endpoint(admitted, scalar, proposal, cleanup, occurrence, true)
}

/// Verify the reviewed seam while the builder still holds the unselected
/// header Drive. The same original-source checker handles the bounded mode.
pub(super) fn validate_third_backedge_prefix(
    admitted: &AdmittedAttempt<'_, '_>,
    scalar: &ScalarCommit,
    rows: &[BackedgeRow],
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    scalar.require(admitted)?;
    attempt.require_executable(admitted.contract().executable)?;
    validate_inner(admitted, scalar, rows, THIRD_OCCURRENCE, true)
        .map_err(|error| attempt.fail(error))
}

fn validate_with_endpoint(
    admitted: &AdmittedAttempt<'_, '_>,
    scalar: &ScalarCommit,
    proposal: &Backedge,
    cleanup: &mut CleanupScope<'_, '_>,
    occurrence: u8,
    ends_at_header: bool,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    scalar.require(admitted)?;
    proposal.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    (|| {
        equal(attempt, proposal.ends_at_header(), ends_at_header)?;
        if ends_at_header {
            equal(attempt, occurrence, THIRD_OCCURRENCE)?;
        }
        validate_inner(admitted, scalar, &proposal.rows, occurrence, ends_at_header)
    })()
    .map_err(|error| attempt.fail(error))
}

fn start<'a, 's, 'r>(
    admitted: &'s AdmittedAttempt<'a, '_>,
    scalar: &ScalarCommit,
    rows: &'r [BackedgeRow],
    occurrence: u8,
) -> Result<(Checker<'a, 's, 'r>, NextTask, LocalPublication), ExecutionError> {
    let source = Source::new(admitted)?;
    let attempt = source.attempt;
    let body = source.body;
    // Scalar publication already passed independent validation. Bind its
    // surviving Drive to the original lexical Let and its advanced cursor.
    attempt.work(1)?;
    let endpoint = scalar.rows.last().ok_or_else(mismatch)?;
    equal(attempt, endpoint.phase, ScalarCommitPhase::PublishLocal)?;
    equal(attempt, endpoint.origin, source.let_origin)?;
    let state = BackedgeState {
        commit: endpoint.after,
        root_return: RootReturnState::Live,
    };
    let previous = source.task(
        Position {
            block: body,
            cursor: 0,
            origin: source.let_origin,
            role: Role::Statement,
        },
        NextTaskKind::Drive,
        NextPayload::None,
        None,
    )?;
    let context = state.original_loop();
    equal(
        attempt,
        (context.block, context.machine.statement_cursor),
        (body, 1),
    )?;
    equal(
        attempt,
        (context.machine.frame_count, context.machine.frame_capacity),
        (1, 2),
    )?;
    equal(
        attempt,
        (context.machine.slot_count, context.machine.slot_capacity),
        (2, 2),
    )?;
    equal(
        attempt,
        (context.machine.queue_len, context.machine.queue_capacity),
        (1, 6),
    )?;
    equal(
        attempt,
        (context.machine.values_len, context.machine.values_capacity),
        (0, 2),
    )?;
    equal(
        attempt,
        (context.predicate, context.pending_predicate),
        (None, None),
    )?;
    for (actual, expected) in
        context
            .machine
            .queue
            .iter()
            .zip([Some(previous), None, None, None, None, None])
    {
        equal(attempt, *actual, expected)?;
    }
    equal(
        attempt,
        (1..=COMPUTE_OCCURRENCES).contains(&occurrence),
        true,
    )?;
    let publication = source.prior_publication(&state, occurrence)?;
    let position = source.let_origin;
    Ok((
        Checker {
            source,
            rows: rows.iter(),
            state,
            origin: position,
        },
        previous,
        publication,
    ))
}

pub(super) struct CheckedFirstBranch {
    state: BackedgeState,
    drive: NextTask,
    publication: LocalPublication,
    origin: Origin,
}

pub(super) fn validate_first_branch(
    admitted: &AdmittedAttempt<'_, '_>,
    scalar: &ScalarCommit,
    checked_commit: &CheckedFirstScalarCommit,
    rows: &[BackedgeRow],
) -> Result<CheckedFirstBranch, ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        scalar.require(admitted)?;
        let (mut check, previous, publication) = start(admitted, scalar, rows, 1)?;
        equal(attempt, previous, checked_commit.drive)?;
        equal(attempt, publication, checked_commit.publication)?;
        let initial = *check.state.original_loop();
        let CalleeValue::Record(record, fields) = initial.slot_value else {
            return Err(mismatch());
        };
        equal(attempt, record, check.source.record)?;
        let machine = initial.machine;
        let schedule = check.source.contract.schedule().machine;
        let storage = [
            (0, usize::from(machine.frame_capacity)),
            (1, usize::from(machine.queue_capacity)),
            (2, usize::from(machine.values_capacity)),
            (3, usize::from(machine.slot_capacity)),
            (5, fields.len()),
        ]
        .into_iter()
        .try_fold(0_u64, |total, (component, count)| {
            attempt.work(1)?;
            let bytes = schedule[component]
                .checked_mul(count)
                .ok_or_else(mismatch)?;
            total
                .checked_add(u64::try_from(bytes).map_err(|_| mismatch())?)
                .ok_or_else(mismatch)
        })?;
        equal(
            attempt,
            (machine.storage, checked_commit.storage),
            (storage, storage),
        )?;
        equal(attempt, initial.machine.values, [None; 2])?;
        equal(
            attempt,
            (initial.machine.held, initial.machine.left_operand),
            (None, None),
        )?;

        let body = check.source.body;
        let (_, terminator) = check.source.terminator(body)?;
        let Terminator::Branch { condition, .. } = terminator else {
            return Err(mismatch());
        };
        let ExprKind::Binary {
            op: BinaryOp::LessEqual,
            left,
            right,
        } = &condition.kind
        else {
            return Err(mismatch());
        };
        equal(attempt, &left.kind, &ExprKind::Local(publication.local))?;
        equal(
            attempt,
            (&right.kind, right.ty),
            (&ExprKind::IntegerLiteral(16), ExprType::IntegerLiteral),
        )?;

        // The checked continuation walks only the condition. The checker
        // advances its own state and never takes a proposed row's successor.
        let drive = check.branch(body, previous)?;
        let end = check.state.original_loop();
        equal(
            attempt,
            (end.block, end.machine.statement_cursor),
            (check.source.then, 0),
        )?;
        equal(
            attempt,
            end.machine.queue,
            [Some(drive), None, None, None, None, None],
        )?;
        equal(attempt, end.machine.queue_len, 1)?;
        equal(
            attempt,
            (end.predicate, end.pending_predicate, end.machine.values_len),
            (None, None, 0),
        )?;
        equal(
            attempt,
            (
                end.machine.values,
                end.machine.held,
                end.machine.left_operand,
            ),
            ([None; 2], None, None),
        )?;
        equal(attempt, end.slot_value, initial.slot_value)?;
        equal(
            attempt,
            check.source.prior_publication(&check.state, 1)?,
            publication,
        )?;
        equal(attempt, end.machine.storage, initial.machine.storage)?;
        let spent = check
            .source
            .contract
            .schema()
            .fuel_unit()
            .checked_mul(4)
            .ok_or_else(mismatch)?;
        equal(
            attempt,
            end.machine.steps.checked_sub(initial.machine.steps),
            Some(spent),
        )?;
        equal(attempt, check.rows.len(), 0)?;
        Ok(CheckedFirstBranch {
            state: check.state,
            drive,
            publication,
            origin: check.origin,
        })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) struct CheckedFirstAssignment {
    state: BackedgeState,
    drive: NextTask,
}

pub(super) fn validate_first_assignment(
    admitted: &AdmittedAttempt<'_, '_>,
    checked: &CheckedFirstBranch,
    rows: &[BackedgeRow],
) -> Result<CheckedFirstAssignment, ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        let source = Source::new(admitted)?;
        let initial = checked.state;
        equal(
            attempt,
            source.prior_publication(&initial, 1)?,
            checked.publication,
        )?;
        let (branch, _) = source.terminator(source.body)?;
        let drive = source.task(branch, NextTaskKind::Drive, NextPayload::None, None)?;
        equal(attempt, checked.drive, drive)?;
        equal(attempt, checked.origin, branch.origin)?;
        let initial_context = initial.original_loop();
        let initial_machine = initial_context.machine;
        let mut check = Checker {
            source,
            rows: rows.iter(),
            state: initial,
            origin: branch.origin,
        };
        // Derive the true-arm statement, RHS and exact Commit from original
        // MIR. In particular no proposed row can choose the field or advance
        // the expected state, and no successor terminator is inspected here.
        let drive = check.assign(FieldCommitStage::InnerThen, checked.drive)?;
        let end = check.state.original_loop();
        let field = |state, id| {
            check
                .source
                .field_value(
                    state,
                    Place::Local(check.source.state_local),
                    check.source.record,
                    id,
                )
                .map(|(_, value)| value)
        };
        equal(
            attempt,
            field(&check.state, check.source.x)?,
            checked.publication.value,
        )?;
        equal(
            attempt,
            field(&check.state, check.source.left)?,
            field(&initial, check.source.left)?,
        )?;
        equal(
            attempt,
            check.source.prior_publication(&check.state, 1)?,
            checked.publication,
        )?;
        let fuel = check
            .source
            .contract
            .schema()
            .fuel_unit()
            .checked_mul(2)
            .ok_or_else(mismatch)?;
        let mut expected = initial_machine;
        expected.statement_cursor = 1;
        expected.steps = expected.steps.checked_add(fuel).ok_or_else(mismatch)?;
        expected.queue[0] = Some(drive);
        equal(attempt, end.machine, expected)?;
        equal(
            attempt,
            (end.block, end.predicate, end.pending_predicate),
            (initial_context.block, None, None),
        )?;
        equal(attempt, check.rows.len(), 0)?;
        Ok(CheckedFirstAssignment {
            state: check.state,
            drive,
        })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) struct CheckedFirstArmGoto {
    state: BackedgeState,
    drive: NextTask,
}

pub(super) fn validate_first_arm_goto(
    admitted: &AdmittedAttempt<'_, '_>,
    checked: CheckedFirstAssignment,
    rows: &[BackedgeRow],
) -> Result<CheckedFirstArmGoto, ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        let source = Source::new(admitted)?;
        let arm = source.then;
        let join = source.join()?;
        let assignment = source.assignment(FieldCommitStage::InnerThen)?;
        let incoming = source.task(
            assignment.position,
            NextTaskKind::Drive,
            NextPayload::None,
            None,
        )?;
        equal(attempt, checked.drive, incoming)?;
        let (terminator, _) = source.terminator(arm)?;
        let successor = source.task(terminator, NextTaskKind::Drive, NextPayload::None, None)?;
        let mut check = Checker {
            source,
            rows: rows.iter(),
            state: checked.state,
            origin: assignment.position.origin,
        };
        equal(attempt, check.follow_goto(arm, incoming)?, successor)?;

        // Compare the complete stopped image against the checked assignment.
        // Only the block/cursor, fuel and sole queued Drive may change here.
        let mut expected = checked.state;
        let end = expected.original_loop_mut();
        end.block = join;
        end.machine.statement_cursor = 0;
        end.machine.steps = end
            .machine
            .steps
            .checked_add(check.source.contract.schema().fuel_unit())
            .ok_or_else(mismatch)?;
        end.machine.queue[0] = Some(successor);
        compare_state(attempt, &check.state, &expected)?;
        equal(attempt, check.rows.len(), 0)?;
        Ok(CheckedFirstArmGoto {
            state: check.state,
            drive: successor,
        })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) struct CheckedFirstJoinDispatch {
    state: BackedgeState,
}

pub(super) fn validate_first_join_dispatch(
    admitted: &AdmittedAttempt<'_, '_>,
    checked: CheckedFirstArmGoto,
    rows: &[BackedgeRow],
) -> Result<CheckedFirstJoinDispatch, ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        let source = Source::new(admitted)?;
        let (terminator, _) = source.terminator(source.then)?;
        let incoming = source.task(terminator, NextTaskKind::Drive, NextPayload::None, None)?;
        equal(attempt, checked.drive, incoming)?;
        let assignment = source.assignment(FieldCommitStage::LoopJoin)?;
        attempt.work(1)?;
        if !matches!(
            assignment.rhs.kind,
            ExprKind::Binary {
                op: BinaryOp::Subtract,
                ..
            }
        ) {
            return Err(mismatch());
        }
        let mut check = Checker {
            source,
            rows: rows.iter(),
            state: checked.state,
            origin: terminator.origin,
        };
        // The complete modeled queue is the endpoint. Leave its RHS untouched.
        check.queue_field_assignment(&assignment, incoming)?;
        equal(attempt, check.rows.len(), 0)?;
        Ok(CheckedFirstJoinDispatch { state: check.state })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) struct CheckedFirstJoinBinary {
    state: BackedgeState,
}

pub(super) fn validate_first_join_binary(
    admitted: &AdmittedAttempt<'_, '_>,
    checked: CheckedFirstJoinDispatch,
    rows: &[BackedgeRow],
) -> Result<CheckedFirstJoinBinary, ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        let source = Source::new(admitted)?;
        let assignment = source.assignment(FieldCommitStage::LoopJoin)?;
        let position = assignment.position;
        let context = checked.state.original_loop();
        equal(attempt, context.block, position.block)?;
        equal(
            attempt,
            Some(usize::from(context.machine.statement_cursor)),
            position.cursor.checked_add(1),
        )?;
        let mut check = Checker {
            source,
            rows: rows.iter(),
            state: checked.state,
            origin: position.origin,
        };
        check.queue_eager(position, assignment.rhs, BinaryOp::Subtract)?;
        equal(attempt, check.rows.len(), 0)?;
        Ok(CheckedFirstJoinBinary { state: check.state })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) struct CheckedFirstJoinLeft {
    state: BackedgeState,
}

pub(super) fn validate_first_join_left(
    admitted: &AdmittedAttempt<'_, '_>,
    checked: CheckedFirstJoinBinary,
    rows: &[BackedgeRow],
) -> Result<CheckedFirstJoinLeft, ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        let source = Source::new(admitted)?;
        let assignment = source.assignment(FieldCommitStage::LoopJoin)?;
        attempt.work(1)?;
        let ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            ..
        } = &assignment.rhs.kind
        else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let ExprKind::CopyFieldRead {
            owner,
            record,
            field,
        } = left.kind
        else {
            return Err(mismatch());
        };
        equal(
            attempt,
            (owner, record, field, left.ty),
            (
                Place::Local(source.state_local),
                source.record,
                assignment.field.0,
                ExprType::Range(assignment.field.1),
            ),
        )?;
        let position = assignment.position;
        let mut check = Checker {
            source,
            rows: rows.iter(),
            state: checked.state,
            origin: position.origin,
        };
        check.leaf(position, left, 2)?;
        equal(attempt, check.rows.len(), 0)?;
        Ok(CheckedFirstJoinLeft { state: check.state })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) struct CheckedFirstJoinRight {
    state: BackedgeState,
}

pub(super) fn validate_first_join_right(
    admitted: &AdmittedAttempt<'_, '_>,
    checked: CheckedFirstJoinLeft,
    rows: &[BackedgeRow],
) -> Result<CheckedFirstJoinRight, ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        let source = Source::new(admitted)?;
        let assignment = source.assignment(FieldCommitStage::LoopJoin)?;
        attempt.work(1)?;
        let ExprKind::Binary {
            op: BinaryOp::Subtract,
            right,
            ..
        } = &assignment.rhs.kind
        else {
            return Err(mismatch());
        };
        equal(
            attempt,
            matches!(right.kind, ExprKind::IntegerLiteral(_)),
            true,
        )?;
        let position = assignment.position;
        let mut check = Checker {
            source,
            rows: rows.iter(),
            state: checked.state,
            origin: position.origin,
        };
        check.leaf(position, right, 2)?;
        equal(attempt, check.rows.len(), 0)?;
        Ok(CheckedFirstJoinRight { state: check.state })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) struct CheckedFirstJoinSubtraction {
    state: BackedgeState,
    result: CalleeValue,
}

pub(super) fn validate_first_join_subtraction(
    admitted: &AdmittedAttempt<'_, '_>,
    checked: CheckedFirstJoinRight,
    rows: &[BackedgeRow],
) -> Result<CheckedFirstJoinSubtraction, ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        let source = Source::new(admitted)?;
        let assignment = source.assignment(FieldCommitStage::LoopJoin)?;
        attempt.work(1)?;
        let ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        } = &assignment.rhs.kind
        else {
            return Err(mismatch());
        };
        let ExprType::Range(ty) = assignment.rhs.ty else {
            return Err(mismatch());
        };
        attempt.work(1)?;
        let ExprKind::IntegerLiteral(literal) = right.kind else {
            return Err(mismatch());
        };
        let [Some(left_value @ CalleeValue::Range(left_ty, _)), Some(right_value)] =
            checked.state.original_loop().machine.values
        else {
            return Err(mismatch());
        };
        equal(attempt, left.ty, ExprType::Range(left_ty))?;
        equal(attempt, right_value, CalleeValue::Raw(literal))?;
        let position = assignment.position;
        let binary = source.task(
            position,
            NextTaskKind::Binary,
            NextPayload::Binary {
                op: BinaryOp::Subtract,
                ty: assignment.rhs.ty,
            },
            Some((assignment.rhs, 0)),
        )?;
        let mut check = Checker {
            source,
            rows: rows.iter(),
            state: checked.state,
            origin: position.origin,
        };
        let (left, right) = check.take_eager(binary, left_value, right_value)?;
        let result = check.publish_subtraction(binary, ty, left, right)?;
        equal(attempt, check.rows.len(), 0)?;
        Ok(CheckedFirstJoinSubtraction {
            state: check.state,
            result,
        })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) struct CheckedFirstJoinCommit {
    state: BackedgeState,
}

pub(super) fn validate_first_join_commit(
    admitted: &AdmittedAttempt<'_, '_>,
    checked: CheckedFirstJoinSubtraction,
    rows: &[BackedgeRow],
) -> Result<CheckedFirstJoinCommit, ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        let source = Source::new(admitted)?;
        let stage = FieldCommitStage::LoopJoin;
        let assignment = source.assignment(stage)?;
        let task = source.pending_field_task(&checked.state, stage, &assignment)?;
        source.verify_field_custody(&checked.state, checked.result)?;
        let mut check = Checker {
            source,
            rows: rows.iter(),
            state: checked.state,
            origin: assignment.position.origin,
        };
        check.commit_field(&assignment, task, checked.result)?;
        equal(attempt, check.rows.len(), 0)?;
        Ok(CheckedFirstJoinCommit { state: check.state })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) fn validate_first_join_goto(
    admitted: &AdmittedAttempt<'_, '_>,
    checked: CheckedFirstJoinCommit,
    rows: &[BackedgeRow],
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        let source = Source::new(admitted)?;
        let assignment = source.assignment(FieldCommitStage::LoopJoin)?;
        let incoming = source.task(
            assignment.position,
            NextTaskKind::Drive,
            NextPayload::None,
            None,
        )?;
        let mut check = Checker {
            source,
            rows: rows.iter(),
            state: checked.state,
            origin: assignment.position.origin,
        };
        let successor = check.follow_goto(assignment.position.block, incoming)?;
        let end = check.state.original_loop();
        equal(
            attempt,
            (end.block, end.machine.statement_cursor),
            (check.source.header, 0),
        )?;
        equal(
            attempt,
            end.machine.queue,
            [Some(successor), None, None, None, None, None],
        )?;
        equal(attempt, end.machine.queue_len, 1)?;
        equal(attempt, check.rows.len(), 0)
    })()
    .map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    scalar: &ScalarCommit,
    rows: &[BackedgeRow],
    occurrence: u8,
    ends_at_header: bool,
) -> Result<(), ExecutionError> {
    let (mut check, previous, publication) = start(admitted, scalar, rows, occurrence)?;
    let attempt = check.source.attempt;
    let (body, then, otherwise, join, header) = (
        check.source.body,
        check.source.then,
        check.source.otherwise,
        check.source.join()?,
        check.source.header,
    );
    let initial_storage = check.state.original_loop().machine.storage;
    let initial_steps = check.state.original_loop().machine.steps;
    let inner_drive = check.branch(body, previous)?;
    let arm = check.state.original_loop().block;
    let (stage, fuel_steps) = if arm == then {
        (FieldCommitStage::InnerThen, 12)
    } else {
        equal(attempt, arm, otherwise)?;
        (FieldCommitStage::InnerElse, 14)
    };
    let after_x = check.assign(stage, inner_drive)?;
    let join_drive = check.follow_goto(arm, after_x)?;
    let after_left = check.assign(FieldCommitStage::LoopJoin, join_drive)?;
    let header_drive = check.follow_goto(join, after_left)?;
    let terminal = occurrence == COMPUTE_OCCURRENCES;
    let (selected, selected_drive, fuel_steps) = if ends_at_header {
        (header, header_drive, fuel_steps)
    } else {
        let selected_drive = check.branch(header, header_drive)?;
        let selected = if terminal { check.source.exit } else { body };
        (selected, selected_drive, fuel_steps + 4)
    };
    let final_loop = check.state.original_loop();
    equal(
        attempt,
        (final_loop.block, final_loop.machine.statement_cursor),
        (selected, 0),
    )?;
    equal(
        attempt,
        (final_loop.machine.queue_len, final_loop.machine.queue[0]),
        (1, Some(selected_drive)),
    )?;
    equal(attempt, final_loop.machine.storage, initial_storage)?;
    let spent = check
        .source
        .contract
        .schema()
        .fuel_unit()
        .checked_mul(fuel_steps)
        .ok_or_else(mismatch)?;
    equal(
        attempt,
        final_loop.machine.steps.checked_sub(initial_steps),
        Some(spent),
    )?;
    let retained = check.source.prior_publication(&check.state, occurrence)?;
    equal(attempt, retained, publication)?;
    if terminal && !ends_at_header {
        check.return_root(selected_drive, publication)?;
        equal(
            attempt,
            check
                .state
                .original_loop()
                .machine
                .steps
                .checked_sub(initial_steps),
            spent.checked_add(
                check
                    .source
                    .contract
                    .schema()
                    .fuel_unit()
                    .checked_mul(2)
                    .ok_or_else(mismatch)?,
            ),
        )?;
    }
    equal(attempt, check.rows.len(), 0)
}
