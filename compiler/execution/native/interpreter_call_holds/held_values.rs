//! Source lifetimes of the admitted callees during active result holds.

use super::{
    hold_binary, hold_record, hold_return, Generation, Hold, LiveFrame, ObservedTask,
    ObservedTerminal, Original, PhysicalEvent, PhysicalImage, PhysicalKind, PhysicalValue, Task,
    Window,
};
use crate::execution::ExecutionError;
use crate::hir::{ExprKind, ExprType, ParameterId, TypedExpr};
use crate::mir::Terminator;

pub(super) fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 interpreter held value lifetimes")
}

#[derive(Clone, Copy)]
enum Shape {
    Leaf,
    Record,
    Binary,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Drive,
    Operand,
    First,
    Second,
    Finish,
    Return,
}

#[derive(Clone, Copy)]
struct Parameter {
    id: ParameterId,
    argument: Generation,
    bind: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Active<'a> {
    request: u64,
    attempt: u64,
    frame: LiveFrame,
    source: &'a TypedExpr,
    shape: Shape,
    stage: Stage,
    drive: Option<ObservedTask>,
    operand: Option<ObservedTask>,
    children: [Option<Generation>; 2],
    output: Option<Generation>,
    parameter: Option<Parameter>,
    // Interpreter removal can leave the corresponding EV2 generation live.
    physical: usize,
    denied: Option<usize>,
    trapped: Option<(i128, usize)>,
}

impl<'a> Active<'a> {
    pub(super) fn enter(
        original: &Original<'_, 'a, '_>,
        frame: LiveFrame,
        window: Window<'_>,
        previous: Option<&ObservedTask>,
        physical: &[PhysicalEvent],
    ) -> Result<Self, ExecutionError> {
        let hold = frame.hold.ok_or_else(mismatch)?;
        let contract = original.admitted.contract();
        let function = contract
            .executable
            .function_with_work(frame.observed.function, || original.work(1))?;
        let body = original.body(frame.observed.function, function.entry())?;
        let Terminator::Return { value: source } = body.terminator() else {
            return Err(mismatch());
        };
        if !body.statements().is_empty() {
            return Err(mismatch());
        }
        let shape = match &source.kind {
            ExprKind::RecordConstruct { fields, .. } if fields.len() == 2 => Shape::Record,
            ExprKind::Binary { .. } => Shape::Binary,
            ExprKind::FormedRangeLiteral(_) => Shape::Leaf,
            _ => return Err(mismatch()),
        };
        let call = original.expression(hold.site)?;
        let ExprKind::Call {
            function,
            arguments,
        } = &call.kind
        else {
            return Err(mismatch());
        };
        if *function != frame.observed.function || call.ty != source.ty {
            return Err(mismatch());
        }
        let parameter = match (shape, arguments.as_slice(), &source.kind) {
            (Shape::Record | Shape::Leaf, [], _) if window.events.is_empty() => None,
            (Shape::Binary, [argument], ExprKind::Binary { left, .. }) => {
                let ExprKind::Parameter(id) = left.kind else {
                    return Err(mismatch());
                };
                let definition = contract.executable.program.parameter(id);
                original.work(1)?;
                if definition.id != id || definition.function != frame.observed.function {
                    return Err(mismatch());
                }
                Some(parameter_transfer(
                    original,
                    frame,
                    (hold, argument, id),
                    previous,
                    physical,
                    window,
                )?)
            }
            _ => return Err(mismatch()),
        };
        let attempt = original.admitted.attempt();
        Ok(Self {
            request: attempt.request_identity(),
            attempt: attempt.identity(),
            frame,
            source,
            shape,
            stage: Stage::Drive,
            drive: None,
            operand: None,
            children: [None; 2],
            output: None,
            parameter,
            physical: 0,
            denied: None,
            trapped: None,
        })
    }

    fn require_attempt(&self, original: &Original<'_, '_, '_>) -> Result<(), ExecutionError> {
        let attempt = original.admitted.attempt();
        if self.request != attempt.request_identity() || self.attempt != attempt.identity() {
            return Err(mismatch());
        }
        Ok(())
    }

    pub(super) fn advance(
        &mut self,
        original: &Original<'_, '_, '_>,
        task: &ObservedTask,
        window: Window<'_>,
        terminal: &ObservedTerminal<'_, '_, '_, '_>,
        trap: Option<i128>,
        (controls, reject): (bool, bool),
    ) -> Result<bool, ExecutionError> {
        original.work(1)?;
        self.require_attempt(original)?;
        if self.denied.is_some()
            || self.trapped.is_some()
            || task.frame != self.frame.observed.raw_frame
            || task.function != self.frame.observed.function
            || task.parent_frame != self.frame.observed.parent_frame
            || task.record_index <= self.frame.entry
            || task.operand_count != self.physical
        {
            return Err(mismatch());
        }
        let denied = terminal
            .failed_cut
            .map(|cut| cut.record_index)
            .filter(|at| task.record_index < *at && *at < window.end);
        self.denied = denied;
        match self.stage {
            Stage::Drive => {
                if task.kind != Task::Drive
                    || task.enqueued_by_task_record != self.frame.hold.map(|hold| hold.invoke)
                    || !window.events.is_empty()
                    || !window.publications.is_empty()
                {
                    return Err(mismatch());
                }
                self.drive = Some(*task);
                self.stage = Stage::Operand;
            }
            Stage::Operand => {
                let drive = self.drive.ok_or_else(mismatch)?;
                verify_eval(original, self.source, task, drive.record_index, 1)?;
                self.operand = Some(*task);
                if matches!(self.shape, Shape::Leaf) {
                    self.output = leaf(original, self.source, task, window, denied, None)?;
                    self.physical = usize::from(self.output.is_some());
                    self.stage = Stage::Return;
                } else {
                    if !window.events.is_empty() || !window.publications.is_empty() {
                        return Err(mismatch());
                    }
                    self.stage = Stage::First;
                }
            }
            Stage::First | Stage::Second => {
                let index = usize::from(self.stage == Stage::Second);
                let parent = self.operand.ok_or_else(mismatch)?;
                let source = match &self.source.kind {
                    ExprKind::RecordConstruct { fields, .. } => &fields[index].value,
                    ExprKind::Binary { left, right, .. } => [left.as_ref(), right.as_ref()][index],
                    _ => return Err(mismatch()),
                };
                verify_eval(original, source, task, parent.record_index, 2)?;
                let parameter = self.parameter.map(|p| (p.id, p.argument.value));
                self.children[index] = leaf(original, source, task, window, denied, parameter)?;
                self.physical += usize::from(self.children[index].is_some());
                self.stage = if index == 0 {
                    Stage::Second
                } else {
                    Stage::Finish
                };
            }
            Stage::Finish => {
                self.finish_value(original, task, window, trap, controls)?;
                self.stage = Stage::Return;
            }
            Stage::Return => {
                let (Some(owner), Some(hold), Some(source)) =
                    (self.drive, self.frame.hold, self.output)
                else {
                    return Err(mismatch());
                };
                let source = if reject {
                    // Keep the payload, but substitute the consuming Return
                    // for its already-live source generation.
                    Generation {
                        selected: task.record_index,
                        ..source
                    }
                } else {
                    source
                };
                hold_return::check(
                    original,
                    &owner,
                    task,
                    window,
                    hold_return::Input {
                        hold,
                        source,
                        parameter: self.parameter.map(|p| (p.id, p.bind)),
                    },
                    denied,
                    controls,
                )?;
                self.physical = 0;
                return Ok(denied.is_none());
            }
        }
        Ok(false)
    }

    fn finish_value(
        &mut self,
        original: &Original<'_, '_, '_>,
        task: &ObservedTask,
        window: Window<'_>,
        trap: Option<i128>,
        controls: bool,
    ) -> Result<(), ExecutionError> {
        let (Some(owner), [Some(first), Some(second)]) = (self.operand, self.children) else {
            return Err(mismatch());
        };
        match self.shape {
            Shape::Record => {
                let state = hold_record::apply(
                    original,
                    &owner,
                    task,
                    window,
                    [first, second],
                    self.denied,
                    controls,
                )?;
                if let hold_record::RecordState::Built(builder) = state {
                    self.children = [None; 2];
                    self.physical = usize::from(builder.publication.is_some());
                    self.output = Some(builder);
                }
            }
            Shape::Binary => {
                let trapped =
                    window.cuts.last().is_some_and(|cut| cut.terminal) && self.denied.is_none();
                let state = hold_binary::check(
                    original,
                    &owner,
                    task,
                    window,
                    hold_binary::Input {
                        operands: [first, second],
                        denied: self.denied,
                        trap: if trapped {
                            Some(trap.ok_or_else(mismatch)?)
                        } else {
                            None
                        },
                    },
                    controls,
                )?;
                self.children = [None; 2];
                self.physical = 0;
                match state {
                    hold_binary::Outcome::Available(value) => {
                        self.output = Some(value);
                        self.physical = 1;
                    }
                    hold_binary::Outcome::PublicationDenied => (),
                    hold_binary::Outcome::Trapped { computed, at } => {
                        self.trapped = Some((computed, at))
                    }
                }
            }
            Shape::Leaf => return Err(mismatch()),
        }
        Ok(())
    }

    pub(super) fn stop(
        &self,
        original: &Original<'_, '_, '_>,
        terminal: &ObservedTerminal<'_, '_, '_, '_>,
        controls: bool,
    ) -> Result<(), ExecutionError> {
        original.work(1)?;
        self.require_attempt(original)?;
        if controls {
            original.work(1)?;
            let foreign = Self {
                attempt: !self.attempt,
                ..*self
            };
            if foreign.require_attempt(original).is_ok() {
                return Err(mismatch());
            }
        }
        let boundary = match (self.denied, self.trapped) {
            (Some(denied), None)
                if terminal.failed_cut.map(|cut| cut.record_index) == Some(denied) =>
            {
                denied
            }
            (None, Some((_, at))) if terminal.primary_tag == 3 => at,
            _ => return Err(mismatch()),
        };
        if !terminal.final_cut.terminal
            || boundary <= self.frame.entry
            || boundary >= terminal.final_cut.record_index
            || self.physical != terminal.final_cut.value_count
            || terminal.final_frame.map(|frame| frame.raw_frame)
                != Some(self.frame.observed.raw_frame)
        {
            return Err(mismatch());
        }
        for generation in self.children.iter().flatten().chain(self.output.iter()) {
            original.work(1)?;
            if generation.frame != self.frame.observed.raw_frame
                || generation.birth >= boundary
                || generation.publication.is_some_and(|at| at >= boundary)
            {
                return Err(mismatch());
            }
        }
        if self
            .parameter
            .is_some_and(|parameter| parameter.bind >= boundary)
        {
            return Err(mismatch());
        }
        Ok(())
    }
}

fn verify_eval(
    original: &Original<'_, '_, '_>,
    source: &TypedExpr,
    task: &ObservedTask,
    parent: usize,
    depth: u64,
) -> Result<(), ExecutionError> {
    let Task::Eval {
        expression,
        depth: actual_depth,
    } = task.kind
    else {
        return Err(mismatch());
    };
    if actual_depth != depth
        || task.enqueued_by_task_record != Some(parent)
        || !std::ptr::eq(original.expression(expression)?, source)
        || task.expression_span != Some(source.span)
    {
        return Err(mismatch());
    }
    Ok(())
}

fn leaf(
    original: &Original<'_, '_, '_>,
    source: &TypedExpr,
    task: &ObservedTask,
    window: Window<'_>,
    denied: Option<usize>,
    parameter: Option<(ParameterId, PhysicalValue)>,
) -> Result<Option<Generation>, ExecutionError> {
    let Task::Eval { expression, .. } = task.kind else {
        return Err(mismatch());
    };
    let expected = match (&source.kind, source.ty) {
        (ExprKind::Parameter(id), ExprType::Range(ty)) => {
            let Some((actual, PhysicalValue::Range(nominal, value))) = parameter else {
                return Err(mismatch());
            };
            if (actual, nominal) != (*id, ty) {
                return Err(mismatch());
            }
            PhysicalValue::Range(ty, value)
        }
        (ExprKind::IntegerLiteral(value), ExprType::IntegerLiteral) => PhysicalValue::Raw(*value),
        (ExprKind::FormedRangeLiteral(value), ExprType::Range(ty)) => {
            PhysicalValue::Range(ty, *value)
        }
        _ => return Err(mismatch()),
    };
    let mut push = None;
    for event in window.events {
        original.work(1)?;
        if matches!(event.kind, PhysicalKind::Push(_)) && push.replace(event).is_some() {
            return Err(mismatch());
        }
    }
    if denied.is_some() {
        if push.is_some() {
            return Err(mismatch());
        }
        return Ok(None);
    }
    let [publication] = window.publications else {
        return Err(mismatch());
    };
    let event = push.ok_or_else(mismatch)?;
    if !publication.succeeded
        || publication.frame != task.frame
        || publication.result_record.checked_add(1) != Some(event.index)
        || event.kind != PhysicalKind::Push(task.operand_count)
        || event.executing != Some(task.record_index)
        || event.frame != Some(task.frame)
        || event.before != PhysicalImage::Absent
        || event.after != PhysicalImage::Available(expected)
        || !(task.record_index < publication.storage_cut_record
            && publication.storage_cut_record < event.index)
    {
        return Err(mismatch());
    }
    Ok(Some(Generation {
        expression,
        selected: task.record_index,
        frame: task.frame,
        birth: publication.storage_cut_record,
        publication: Some(event.index),
        value: expected,
    }))
}

fn parameter_transfer(
    original: &Original<'_, '_, '_>,
    frame: LiveFrame,
    (hold, argument, id): (Hold, &TypedExpr, ParameterId),
    previous: Option<&ObservedTask>,
    physical: &[PhysicalEvent],
    window: Window<'_>,
) -> Result<Parameter, ExecutionError> {
    let previous = previous.ok_or_else(mismatch)?;
    verify_eval(original, argument, previous, hold.call, 2)?;
    let Task::Eval { expression, .. } = previous.kind else {
        return Err(mismatch());
    };
    let [bind, remove] = window.events else {
        return Err(mismatch());
    };
    let PhysicalKind::BindParameter(actual, position) = bind.kind else {
        return Err(mismatch());
    };
    let PhysicalImage::Available(value @ PhysicalValue::Range(ty, _)) = bind.after else {
        return Err(mismatch());
    };
    if actual != id
        || argument.ty != ExprType::Range(ty)
        || previous.frame != hold.caller
        || bind.executing != Some(hold.invoke)
        || remove.executing != Some(hold.invoke)
        || bind.frame != Some(frame.observed.raw_frame)
        || bind.before != PhysicalImage::Absent
        || bind.index <= frame.entry
        || remove.kind
            != (PhysicalKind::TruncateArguments {
                start: position,
                count: 1,
            })
        || bind.index.checked_add(3) != Some(remove.index)
    {
        return Err(mismatch());
    }
    original.work(2 + (usize::BITS - physical.len().leading_zeros()) as usize)?;
    let start = physical.partition_point(|event| event.index <= previous.record_index);
    for event in &physical[start..] {
        original.work(1)?;
        if event.index >= hold.invoke {
            break;
        }
        if event.kind == PhysicalKind::Push(position)
            && event.executing == Some(previous.record_index)
            && event.frame == Some(hold.caller)
            && event.after == PhysicalImage::Available(value)
        {
            let (birth, _) = event.storage.ok_or_else(mismatch)?;
            if birth <= previous.record_index || birth >= event.index {
                return Err(mismatch());
            }
            // Copy preserves the argument during parameter initialization.
            // Only the following caller-generation vacancy ends it.
            return Ok(Parameter {
                id,
                bind: bind.index,
                argument: Generation {
                    expression,
                    selected: previous.record_index,
                    frame: hold.caller,
                    birth,
                    publication: Some(event.index),
                    value,
                },
            });
        }
    }
    Err(mismatch())
}
