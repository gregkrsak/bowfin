//! Nominal compute recurrence using ordinary selected tasks and their retained
//! enqueue and cut records. These witnesses carry no EV2 work or slot IDs.

use super::{
    tag, ObservedCut, ObservedCutKind, ObservedOperand as Value, ObservedTask,
    ObservedTaskKind as Task, Original, Projection, ROOT,
};
use crate::{
    ast::BinaryOp,
    execution::ExecutionError,
    hir::{
        ExprKind, ExprType, FieldId, FunctionId, LocalId, Place, RangeTypeId, RecordId, TypedExpr,
    },
    lexer::Span,
    mir::{BasicBlock, BasicBlockId, Origin, Statement, Terminator},
};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 compute ordinary loop recurrence")
}

fn require(condition: bool) -> Result<(), ExecutionError> {
    condition.then_some(()).ok_or_else(mismatch)
}

#[derive(Clone, Copy)]
struct Branch {
    block: BasicBlockId,
    yes: BasicBlockId,
    no: BasicBlockId,
    expression: Span,
}

impl Branch {
    fn new(block: BasicBlockId, body: &BasicBlock) -> Result<(Self, &TypedExpr), ExecutionError> {
        let Terminator::Branch {
            condition,
            then_target,
            else_target,
        } = body.terminator()
        else {
            return Err(mismatch());
        };
        Ok((
            Self {
                block,
                yes: *then_target,
                no: *else_target,
                expression: condition.span,
            },
            condition,
        ))
    }

    fn selects(self, task: &ObservedTask) -> bool {
        (task.frame, task.function, task.block, task.kind)
            == (
                0,
                ROOT,
                self.block,
                Task::Select {
                    yes: self.yes,
                    no: self.no,
                },
            )
    }

    fn check<'a>(
        self,
        preceding: Option<&ObservedTask>,
        selected: &ObservedTask,
        successor: &'a ObservedTask,
        operands: [Value; 2],
        outcome: bool,
    ) -> Result<&'a ObservedTask, ExecutionError> {
        require(self.selects(selected) && selected.top_operands[1] == Some(Value::Bool(outcome)))?;
        let compare = preceding.ok_or_else(mismatch)?;
        require(
            compare.frame == 0
                && compare.function == ROOT
                && compare.block == self.block
                && compare.expression_span == Some(self.expression)
                && compare.top_operands == operands.map(Some)
                && compare.kind
                    == Task::Binary {
                        operation: BinaryOp::LessEqual,
                        ty: ExprType::Bool,
                    },
        )?;
        drive(successor, if outcome { self.yes } else { self.no }, 0)?;
        follows(selected, successor)?;
        Ok(successor)
    }
}

struct Assignment<'a> {
    record: RecordId,
    field: FieldId,
    owner: Place,
    span: Span,
    value: &'a TypedExpr,
}

impl<'a> Assignment<'a> {
    fn new(block: &'a BasicBlock) -> Result<Self, ExecutionError> {
        let [Statement::CopyFieldAssign {
            owner,
            record,
            field,
            span,
            value,
            ..
        }] = block.statements()
        else {
            return Err(mismatch());
        };
        Ok(Self {
            record: *record,
            field: *field,
            owner: Place::Local(*owner),
            span: *span,
            value,
        })
    }

    fn is_commit(&self, task: &ObservedTask) -> bool {
        task.frame == 0
            && task.function == ROOT
            && task.origin_span == self.span
            && task.kind
                == Task::Commit {
                    frame: 0,
                    place: self.owner,
                    field: Some((self.record, self.field)),
                }
    }

    fn check(
        &self,
        start: &ObservedTask,
        task: &ObservedTask,
        value: Value,
    ) -> Result<(), ExecutionError> {
        require(self.is_commit(task) && task.top_operands[1] == Some(value))?;
        follows(start, task)
    }

    fn field_read(&self, operand: &TypedExpr) -> Result<RangeTypeId, ExecutionError> {
        let ExprType::Range(ty) = operand.ty else {
            return Err(mismatch());
        };
        require(
            matches!(operand.kind, ExprKind::CopyFieldRead { owner, record, field }
            if (owner, record, field) == (self.owner, self.record, self.field)),
        )?;
        Ok(ty)
    }
}

struct Shape<'a> {
    initial: [i64; 2],
    header: Branch,
    inner: Branch,
    minimum: i64,
    ceiling: i64,
    step: FunctionId,
    step_span: Span,
    step_block: BasicBlockId,
    step_binary: Span,
    step_operands: [usize; 2],
    step_subtrahend: i64,
    next: LocalId,
    next_span: Span,
    arms: [Assignment<'a>; 2],
    else_subtrahend: i64,
    join: BasicBlockId,
    joined: Assignment<'a>,
    left_subtrahend: i64,
    word: RangeTypeId,
    steps: RangeTypeId,
    backedge: Origin,
}

fn binary(
    expr: &TypedExpr,
    expected: BinaryOp,
) -> Result<(&TypedExpr, &TypedExpr), ExecutionError> {
    let ExprKind::Binary { op, left, right } = &expr.kind else {
        return Err(mismatch());
    };
    require(*op == expected)?;
    Ok((left, right))
}

fn raw(expr: &TypedExpr) -> Result<i64, ExecutionError> {
    match (expr.ty, &expr.kind) {
        (ExprType::IntegerLiteral, ExprKind::IntegerLiteral(value)) => Ok(*value),
        _ => Err(mismatch()),
    }
}

fn target(block: &BasicBlock) -> Result<BasicBlockId, ExecutionError> {
    match block.terminator() {
        Terminator::Goto { target } => Ok(*target),
        _ => Err(mismatch()),
    }
}

impl<'a> Shape<'a> {
    fn derive(original: &Original<'_, 'a, '_>) -> Result<Self, ExecutionError> {
        let executable = original.admitted.contract().executable;
        let root = executable.function_with_work(ROOT, || original.work(1))?;
        let entry = original.body(ROOT, root.entry())?;
        let [Statement::Let {
            local: state,
            initializer,
            ..
        }] = entry.statements()
        else {
            return Err(mismatch());
        };
        let ExprKind::Call {
            function: seed,
            arguments,
        } = &initializer.kind
        else {
            return Err(mismatch());
        };
        require(arguments.is_empty())?;
        let header_block = target(entry)?;
        let (header, loop_condition) =
            Branch::new(header_block, original.body(ROOT, header_block)?)?;
        let (minimum, remaining) = binary(loop_condition, BinaryOp::LessEqual)?;
        let body = original.body(ROOT, header.yes)?;
        let (inner, threshold) = Branch::new(header.yes, body)?;
        let (current, ceiling) = binary(threshold, BinaryOp::LessEqual)?;
        let [Statement::Let {
            local: next,
            initializer,
            span: next_span,
        }] = body.statements()
        else {
            return Err(mismatch());
        };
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
        let yes = original.body(ROOT, inner.yes)?;
        let no = original.body(ROOT, inner.no)?;
        let arms = [Assignment::new(yes)?, Assignment::new(no)?];
        let join = target(yes)?;
        require(target(no)? == join)?;
        let joined_body = original.body(ROOT, join)?;
        let joined = Assignment::new(joined_body)?;
        require(target(joined_body)? == header.block)?;
        let (else_next, else_decrement) = binary(arms[1].value, BinaryOp::Subtract)?;
        let (join_left, left_decrement) = binary(joined.value, BinaryOp::Subtract)?;
        let word = arms[0].field_read(argument)?;
        let steps = joined.field_read(remaining)?;
        require(
            joined.field_read(join_left)? == steps
                && joined.owner == Place::Local(*state)
                && arms.iter().all(|arm| {
                    (arm.owner, arm.record, arm.field, arm.value.ty)
                        == (
                            joined.owner,
                            joined.record,
                            arms[0].field,
                            ExprType::Range(word),
                        )
                })
                && arms[0].field != joined.field
                && current.kind == ExprKind::Local(*next)
                && else_next.kind == ExprKind::Local(*next)
                && arms[0].value.kind == ExprKind::Local(*next),
        )?;
        let seed_function = executable.function_with_work(*seed, || original.work(1))?;
        let Terminator::Return { value } =
            original.body(*seed, seed_function.entry())?.terminator()
        else {
            return Err(mismatch());
        };
        let ExprKind::RecordConstruct { record, fields } = &value.kind else {
            return Err(mismatch());
        };
        let [left_field, x_field] = fields.as_slice() else {
            return Err(mismatch());
        };
        let (ExprKind::FormedRangeLiteral(left), ExprKind::FormedRangeLiteral(x)) =
            (&left_field.value.kind, &x_field.value.kind)
        else {
            return Err(mismatch());
        };
        require(
            *record == joined.record
                && (left_field.field, left_field.value.ty)
                    == (joined.field, ExprType::Range(steps))
                && (x_field.field, x_field.value.ty) == (arms[0].field, ExprType::Range(word)),
        )?;
        let step_function = executable.function_with_work(*step, || original.work(1))?;
        let step_block = step_function.entry();
        let step_body = original.body(*step, step_block)?;
        let Terminator::Return { value } = step_body.terminator() else {
            return Err(mismatch());
        };
        let (parameter, subtrahend) = binary(value, BinaryOp::Subtract)?;
        require(
            matches!(parameter.kind, ExprKind::Parameter(_))
                && value.ty == ExprType::Range(word)
                && initializer.ty == ExprType::Range(word)
                && step_body.statements().is_empty(),
        )?;
        let exit = original.body(ROOT, header.no)?;
        require(
            exit.statements().is_empty()
                && matches!(exit.terminator(), Terminator::Return { value }
                    if value.kind == ExprKind::Local(*state)
                    && value.ty == ExprType::Record(joined.record)),
        )?;
        Ok(Self {
            initial: [*x, *left],
            header,
            inner,
            minimum: raw(minimum)?,
            ceiling: raw(ceiling)?,
            step: *step,
            step_span: initializer.span,
            step_block,
            step_binary: value.span,
            step_operands: [
                original.expression_ordinal(parameter)?,
                original.expression_ordinal(subtrahend)?,
            ],
            step_subtrahend: raw(subtrahend)?,
            next: *next,
            next_span: *next_span,
            arms,
            else_subtrahend: raw(else_decrement)?,
            join,
            joined,
            left_subtrahend: raw(left_decrement)?,
            word,
            steps,
            backedge: executable.origin_with_work(ROOT, join, || original.work(1))?,
        })
    }
}

fn drive(task: &ObservedTask, block: BasicBlockId, cursor: usize) -> Result<(), ExecutionError> {
    require(
        (
            task.kind,
            task.function,
            task.frame,
            task.block,
            task.statement,
        ) == (Task::Drive, ROOT, 0, block, cursor),
    )
}

fn follows(parent: &ObservedTask, child: &ObservedTask) -> Result<(), ExecutionError> {
    require(
        child.enqueued_by_task_record == Some(parent.record_index)
            && parent.record_index < child.enqueued_record
            && child.enqueued_record < child.record_index,
    )
}

fn single(
    tasks: &[ObservedTask],
    predicate: impl FnMut(&&ObservedTask) -> bool,
) -> Result<&ObservedTask, ExecutionError> {
    let mut matching = tasks.iter().filter(predicate);
    let found = matching.next().ok_or_else(mismatch)?;
    require(matching.next().is_none())?;
    Ok(found)
}

fn step_binary(shape: &Shape<'_>, task: &ObservedTask, x: i64) -> Result<(), ExecutionError> {
    require(
        task.expression_span == Some(shape.step_binary)
            && task.kind
                == Task::Binary {
                    operation: BinaryOp::Subtract,
                    ty: ExprType::Range(shape.word),
                }
            && task.operand_count == 2
            && task.top_operands
                == [
                    Some(Value::Range(shape.word, x)),
                    Some(Value::Raw(shape.step_subtrahend)),
                ],
    )
}

fn next_commit(
    shape: &Shape<'_>,
    body: &ObservedTask,
    returned: &ObservedTask,
    task: &ObservedTask,
    next: i64,
) -> Result<(), ExecutionError> {
    require(
        task.kind
            == Task::Commit {
                frame: 0,
                place: Place::Local(shape.next),
                field: None,
            }
            && (task.frame, task.function, task.block, task.statement)
                == (0, ROOT, shape.inner.block, 1)
            && task.origin_span == shape.next_span
            && task.operand_count == 1
            && task.top_operands == [None, Some(Value::Range(shape.word, next))]
            && returned.record_index < task.record_index,
    )?;
    follows(body, task)
}

fn backedge(
    shape: &Shape<'_>,
    selected: &ObservedTask,
    successor: &ObservedTask,
    cut: ObservedCut,
    transition: ObservedCut,
) -> Result<(), ExecutionError> {
    drive(selected, shape.join, 1)?;
    drive(successor, shape.header.block, 0)?;
    follows(selected, successor)?;
    require(
        cut.kind == ObservedCutKind::Fuel
            && cut.origin == shape.backedge.span
            && cut.origin_tag == tag(shape.backedge.kind)?
            && cut.expression.is_none()
            && cut.frame_count == 1
            && cut.task_count == 0
            && cut.value_count == 0
            && transition.kind == ObservedCutKind::Transition
            && cut.fuel_observed.checked_add(1) == Some(transition.fuel_observed)
            && transition.actual_storage == cut.actual_storage
            && !transition.terminal
            && selected.record_index < cut.record_index
            && cut.record_index < successor.enqueued_record
            && successor.enqueued_record < transition.record_index
            && transition.record_index < successor.record_index,
    )
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    projection: Projection<'_>,
    controls: bool,
) -> Result<(), ExecutionError> {
    let shape = Shape::derive(original)?;
    let tasks = projection.tasks;
    let cuts = projection.cuts;
    // Each iteration scans only its own interval. Endpoint and backedge
    // validation each use bounded lookups in the cut projection.
    original.work(10 * tasks.len() + 128 * (usize::BITS - cuts.len().leading_zeros()) as usize)?;
    let mut headers = tasks
        .iter()
        .enumerate()
        .filter(|(_, task)| shape.header.selects(task));
    let (mut header, mut selection) = headers.next().ok_or_else(mismatch)?;
    let [mut x, mut left] = shape.initial;
    let mut count = 0;
    let mut true_arms = 0;
    let mut prior_next = None;
    while left >= shape.minimum {
        let (next_header, next_selection) = headers.next().ok_or_else(mismatch)?;
        let between = tasks.get(header + 1..next_header).ok_or_else(mismatch)?;
        let body = shape.header.check(
            header.checked_sub(1).and_then(|i| tasks.get(i)),
            selection,
            between.first().ok_or_else(mismatch)?,
            [Value::Raw(shape.minimum), Value::Range(shape.steps, left)],
            true,
        )?;
        let call = single(between, |task| {
            task.frame == 0
                && task.block == shape.inner.block
                && task.kind
                    == Task::Invoke {
                        function: shape.step,
                        arguments: 1,
                        callsite: shape.step_span,
                    }
        })?;
        let next = x.checked_sub(shape.step_subtrahend).ok_or_else(mismatch)?;
        require(call.top_operands[1] == Some(Value::Range(shape.word, x)))?;
        let returned = single(between, |task| {
            task.function == shape.step && task.parent_frame == Some(0) && task.kind == Task::Return
        })?;
        let activation = u64::try_from(count).map_err(|_| mismatch())? + 2;
        let callee = |task: &ObservedTask| {
            (
                task.frame,
                task.function,
                task.block,
                task.statement,
                task.parent_frame,
            ) == (activation, shape.step, shape.step_block, 0, Some(0))
        };
        let operand = |expression| {
            single(between, |task| {
                callee(task)
                    && task.kind
                        == Task::Eval {
                            expression,
                            depth: 2,
                        }
            })
        };
        let parameter = operand(shape.step_operands[0])?;
        let literal = operand(shape.step_operands[1])?;
        let subtract = single(between, |task| {
            callee(task) && matches!(task.kind, Task::Binary { .. })
        })?;
        step_binary(&shape, subtract, x)?;
        require(
            callee(returned)
                && call.record_index < parameter.record_index
                && parameter.record_index < literal.record_index
                && literal.record_index < subtract.record_index
                && subtract.record_index < returned.record_index
                && returned.top_operands[1] == Some(Value::Range(shape.word, next)),
        )?;
        let commit = single(between, |task| {
            matches!(task.kind, Task::Commit {
            frame: 0, place: Place::Local(local), field: None,
        } if local == shape.next)
        })?;
        next_commit(&shape, body, returned, commit, next)?;
        if controls && count == 63 {
            let wrong_type = ObservedTask {
                top_operands: [
                    subtract.top_operands[0],
                    Some(Value::Range(shape.word, shape.step_subtrahend)),
                ],
                ..*subtract
            };
            assert_eq!(step_binary(&shape, &wrong_type, x), Err(mismatch()));
            let stale = ObservedTask {
                top_operands: [
                    None,
                    Some(Value::Range(shape.word, prior_next.ok_or_else(mismatch)?)),
                ],
                ..*commit
            };
            assert_eq!(
                next_commit(&shape, body, returned, &stale, next),
                Err(mismatch())
            );
        }
        prior_next = Some(next);
        let inner = between
            .iter()
            .position(|task| shape.inner.selects(task))
            .ok_or_else(mismatch)?;
        let selected = &between[inner];
        require(
            body.record_index < call.record_index && commit.record_index < selected.record_index,
        )?;
        let yes = next <= shape.ceiling;
        let arm = shape.inner.check(
            inner.checked_sub(1).and_then(|i| between.get(i)),
            selected,
            between.get(inner + 1).ok_or_else(mismatch)?,
            [Value::Range(shape.word, next), Value::Raw(shape.ceiling)],
            yes,
        )?;
        x = if yes {
            next
        } else {
            next.checked_sub(shape.else_subtrahend)
                .ok_or_else(mismatch)?
        };
        true_arms += usize::from(yes);
        let assignment = &shape.arms[usize::from(!yes)];
        let arm_commit = between
            .iter()
            .position(|task| assignment.is_commit(task))
            .ok_or_else(mismatch)?;
        let assigned = &between[arm_commit];
        assignment.check(arm, assigned, Value::Range(shape.word, x))?;
        if controls && count == 2 {
            let wrong_predicate = ObservedTask {
                top_operands: [None, Some(Value::Bool(!yes))],
                ..*selected
            };
            assert_eq!(
                shape.inner.check(
                    inner.checked_sub(1).and_then(|i| between.get(i)),
                    &wrong_predicate,
                    arm,
                    [Value::Range(shape.word, next), Value::Raw(shape.ceiling)],
                    yes,
                ),
                Err(mismatch()),
            );
            let wrong_arm = ObservedTask {
                block: if yes { shape.inner.no } else { shape.inner.yes },
                ..*arm
            };
            assert_eq!(
                shape.inner.check(
                    inner.checked_sub(1).and_then(|i| between.get(i)),
                    selected,
                    &wrong_arm,
                    [Value::Range(shape.word, next), Value::Raw(shape.ceiling)],
                    yes,
                ),
                Err(mismatch()),
            );
            let wrong_commit = ObservedTask {
                enqueued_by_task_record: Some(selected.record_index),
                ..*assigned
            };
            assert_eq!(
                assignment.check(arm, &wrong_commit, Value::Range(shape.word, x)),
                Err(mismatch()),
            );
        }
        let jump = between.get(arm_commit + 1).ok_or_else(mismatch)?;
        drive(jump, arm.block, 1)?;
        follows(arm, jump)?;
        let join = between.get(arm_commit + 2).ok_or_else(mismatch)?;
        drive(join, shape.join, 0)?;
        follows(jump, join)?;
        let joined_commit = between
            .iter()
            .position(|task| shape.joined.is_commit(task))
            .ok_or_else(mismatch)?;
        left = left
            .checked_sub(shape.left_subtrahend)
            .ok_or_else(mismatch)?;
        let commit = &between[joined_commit];
        shape
            .joined
            .check(join, commit, Value::Range(shape.steps, left))?;
        let edge = between.get(joined_commit + 1).ok_or_else(mismatch)?;
        let following = between.get(joined_commit + 2).ok_or_else(mismatch)?;
        follows(join, edge)?;
        let begin = cuts.partition_point(|cut| cut.record_index <= edge.record_index);
        let end = cuts.partition_point(|cut| cut.record_index < following.record_index);
        let [fuel, transition] = cuts.get(begin..end).ok_or_else(mismatch)? else {
            return Err(mismatch());
        };
        backedge(&shape, edge, following, *fuel, *transition)?;
        if controls && count == 2 {
            let wrong_parent = ObservedTask {
                enqueued_by_task_record: Some(commit.record_index),
                ..*following
            };
            assert_eq!(
                backedge(&shape, edge, &wrong_parent, *fuel, *transition),
                Err(mismatch())
            );
            let foreign_origin = original.admitted.contract().executable.origin_with_work(
                ROOT,
                arm.block,
                || original.work(1),
            )?;
            let wrong_cut = ObservedCut {
                origin: foreign_origin.span,
                ..*fuel
            };
            assert_eq!(
                backedge(&shape, edge, following, wrong_cut, *transition),
                Err(mismatch())
            );
        }
        count += 1;
        (header, selection) = (next_header, next_selection);
    }
    require(headers.next().is_none() && (count, true_arms, x, left) == (64, 2, 140, 0))?;
    let preceding = header.checked_sub(1).and_then(|i| tasks.get(i));
    let exit = tasks.get(header + 1).ok_or_else(mismatch)?;
    let operands = [Value::Raw(shape.minimum), Value::Range(shape.steps, left)];
    shape
        .header
        .check(preceding, selection, exit, operands, false)?;
    if controls {
        let wrong_exit = ObservedTask {
            enqueued_by_task_record: preceding.map(|task| task.record_index),
            ..*exit
        };
        assert_eq!(
            shape
                .header
                .check(preceding, selection, &wrong_exit, operands, false),
            Err(mismatch())
        );
    }
    Ok(())
}
