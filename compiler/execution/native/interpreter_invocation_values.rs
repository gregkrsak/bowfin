//! Value lifetimes from original operation ownership and checked interpreter
//! capture. A physical removal is only a witness of custody; the semantic
//! event template determines when the source generation ends.

use super::{
    interference_graph::{Change, Generation, Key},
    interference_sites::key,
    invocation::{push, retain, TimedChange},
    invocation_locals::converted,
    operand_custody::CallResult,
    ObservedTask, ObservedTaskKind as Task, ObservedTerminal, Original, PhysicalEvidence,
    ProjectionBudget,
};
use crate::{
    execution::{
        machine::conformance::n1::{
            PhysicalEvent, PhysicalImage as Image, PhysicalKind as Event, PhysicalValue as Value,
        },
        ExecutionError,
    },
    hir::{ExprKind, TypedExpr},
    mir::{Statement, Terminator},
};

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 invocation value lifetimes")
}

fn require(valid: bool) -> Result<(), ExecutionError> {
    if valid {
        Ok(())
    } else {
        Err(invalid())
    }
}

#[derive(Clone, Copy)]
struct Live {
    generation: Generation,
    expression: Option<usize>,
    enqueuer: Option<usize>,
    value: Value,
}

impl Live {
    fn child(
        self,
        original: &Original<'_, '_, '_>,
        owner: &ObservedTask,
        expected: &TypedExpr,
    ) -> Result<(), ExecutionError> {
        let expression = self.expression.ok_or_else(invalid)?;
        require(
            self.generation.frame == owner.frame
                && self.enqueuer == Some(owner.record_index)
                && self.generation.selected > owner.record_index
                && std::ptr::eq(original.expression(expression)?, expected),
        )
    }
}

struct Values {
    stack: [Option<Live>; 2],
    // A denied transfer preserves its popped source. A constructor denied
    // after its field copies preserves the partially published builder.
    retained: Option<Generation>,
    widened: Option<Generation>,
}

impl Values {
    fn put(&mut self, index: usize, value: Live) -> Result<(), ExecutionError> {
        let slot = self.stack.get_mut(index).ok_or_else(invalid)?;
        require(slot.is_none())?;
        *slot = Some(value);
        Ok(())
    }

    fn take(&mut self, row: PhysicalEvent, index: usize) -> Result<Live, ExecutionError> {
        let source = self
            .stack
            .get_mut(index)
            .and_then(Option::take)
            .ok_or_else(invalid)?;
        require(row.before == Image::Available(source.value) && row.after == Image::Absent)?;
        Ok(source)
    }
}

struct Window<'a> {
    task: &'a ObservedTask,
    owner: &'a ObservedTask,
    events: &'a [PhysicalEvent],
    denied: bool,
    trap: bool,
}

impl Window<'_> {
    fn one(
        &self,
        original: &Original<'_, '_, '_>,
        predicate: impl Fn(Event) -> bool,
    ) -> Result<Option<PhysicalEvent>, ExecutionError> {
        let mut found = None;
        for event in self.events.iter().copied() {
            original.work(1)?;
            if predicate(event.kind) {
                require(found.replace(event).is_none())?;
            }
        }
        Ok(found)
    }

    fn expression(&self) -> Result<usize, ExecutionError> {
        let Task::Eval { expression, .. } = self.owner.kind else {
            return Err(invalid());
        };
        Ok(expression)
    }

    fn push(
        &self,
        original: &Original<'_, '_, '_>,
    ) -> Result<Option<PhysicalEvent>, ExecutionError> {
        self.one(original, |kind| matches!(kind, Event::Push(_)))
    }

    fn pop(
        &self,
        original: &Original<'_, '_, '_>,
        values: &mut Values,
        index: usize,
    ) -> Result<(PhysicalEvent, Live), ExecutionError> {
        let row = self
            .one(original, |kind| kind == Event::Pop(index))?
            .ok_or_else(invalid)?;
        let value = values.take(row, index)?;
        Ok((row, value))
    }
}

fn expression_key(
    original: &Original<'_, '_, '_>,
    expression: usize,
) -> Result<Key, ExecutionError> {
    Ok(key(original.site(original.ordinal(expression)?, 0)?, 0))
}

fn generation(task: &ObservedTask, site: Key) -> Generation {
    Generation {
        site,
        frame: task.frame,
        selected: task.record_index,
        incarnation: 1,
    }
}

fn publish_operand(
    values: &mut Values,
    published: PhysicalEvent,
    generation: Generation,
    owner: &ObservedTask,
    expression: Option<usize>,
) -> Result<(), ExecutionError> {
    let (Event::Push(index), Image::Available(value)) = (published.kind, published.after) else {
        return Err(invalid());
    };
    require(published.before == Image::Absent)?;
    values.put(
        index,
        Live {
            generation,
            expression,
            enqueuer: owner.enqueued_by_task_record,
            value,
        },
    )
}

fn eval(
    original: &Original<'_, '_, '_>,
    context: &Window<'_>,
    values: &mut Values,
    changes: &mut Vec<TimedChange>,
) -> Result<(), ExecutionError> {
    let expression = context.expression()?;
    let source = original.expression(expression)?;
    let publication = context.push(original)?;
    match &source.kind {
        ExprKind::Call { .. } | ExprKind::Binary { .. } | ExprKind::RecordConstruct { .. } => {
            require(publication.is_none())
        }
        ExprKind::BoolLiteral(_)
        | ExprKind::IntegerLiteral(_)
        | ExprKind::FormedRangeLiteral(_)
        | ExprKind::Parameter(_)
        | ExprKind::Local(_)
        | ExprKind::CopyFieldRead { .. } => {
            require(publication.is_some() != context.denied)?;
            if let Some(event) = publication {
                let minted = generation(context.task, expression_key(original, expression)?);
                push(changes, event.index, 10, Change::Begin(minted))?;
                publish_operand(values, event, minted, context.owner, Some(expression))?;
            }
            Ok(())
        }
        _ => Err(invalid()),
    }
}

fn invoke(
    original: &Original<'_, '_, '_>,
    context: &Window<'_>,
    values: &mut Values,
    changes: &mut Vec<TimedChange>,
) -> Result<(), ExecutionError> {
    let ExprKind::Call { arguments, .. } = &original.expression(context.expression()?)?.kind else {
        return Err(invalid());
    };
    let binding = context.one(original, |kind| matches!(kind, Event::BindParameter(..)))?;
    match (arguments.as_slice(), binding) {
        ([], None) | ([_], None) if context.denied || arguments.is_empty() => Ok(()),
        ([argument], Some(bound)) => {
            let Event::BindParameter(_, index) = bound.kind else {
                return Err(invalid());
            };
            let source = values
                .stack
                .get_mut(index)
                .and_then(Option::take)
                .ok_or_else(invalid)?;
            source.child(original, context.owner, argument)?;
            require(
                bound.before == Image::Absent && bound.after == Image::Available(source.value),
            )?;
            // Entry's parameter reservation/transfer precedes the argument's
            // separate vacancy. Locals and parameters share this anchor.
            push(changes, bound.index, 20, Change::End(source.generation))
        }
        _ => Err(invalid()),
    }
}

fn construct(
    original: &Original<'_, '_, '_>,
    context: &Window<'_>,
    values: &mut Values,
    changes: &mut Vec<TimedChange>,
) -> Result<(), ExecutionError> {
    let expression = context.expression()?;
    let ExprKind::RecordConstruct { record, fields } = &original.expression(expression)?.kind
    else {
        return Err(invalid());
    };
    let [first, second] = fields.as_slice() else {
        return Err(invalid());
    };
    let Some(first_drain) =
        context.one(original, |kind| kind == Event::DrainField(0, first.field))?
    else {
        // Failure of the field-vector cut leaves the children live and the
        // builder absent. The authenticated capture already checks this cut.
        return require(context.denied && context.push(original)?.is_none());
    };
    let reserve = first_drain.storage.ok_or_else(invalid)?.0;
    let builder = generation(context.task, expression_key(original, expression)?);
    push(changes, reserve, 10, Change::Begin(builder))?;
    for (ordinal, child) in [first, second].into_iter().enumerate() {
        let drain = context
            .one(original, |kind| {
                kind == Event::DrainField(ordinal, child.field)
            })?
            .ok_or_else(invalid)?;
        let copy = context.one(original, |kind| {
            matches!(kind, Event::BuildField { record: actual_record, field, ordinal: actual_ordinal, .. }
                if actual_record == *record && field == child.field && actual_ordinal == ordinal + 1)
        })?.ok_or_else(invalid)?;
        require(drain.index < copy.index && copy.storage == drain.storage)?;
        let source = values.take(drain, ordinal)?;
        source.child(original, context.owner, &child.value)?;
        // FA6 orders the semantic vacancy after the matching PARTIAL copy.
        push(changes, copy.index, 20, Change::End(source.generation))?;
    }
    let publication = context.push(original)?;
    require(publication.is_some() != context.denied)?;
    if let Some(event) = publication {
        publish_operand(values, event, builder, context.owner, Some(expression))
    } else {
        values.retained = Some(builder);
        Ok(())
    }
}

fn binary(
    original: &Original<'_, '_, '_>,
    context: &Window<'_>,
    values: &mut Values,
    changes: &mut Vec<TimedChange>,
) -> Result<(), ExecutionError> {
    let expression = context.expression()?;
    let ExprKind::Binary { left, right, .. } = &original.expression(expression)?.kind else {
        return Err(invalid());
    };
    let (rhs, right_source) = context.pop(original, values, 1)?;
    let (lhs, left_source) = context.pop(original, values, 0)?;
    left_source.child(original, context.owner, left)?;
    right_source.child(original, context.owner, right)?;
    require(rhs.index < lhs.index)?;
    let site = expression_key(original, expression)?;
    let publication = context.push(original)?;
    require(publication.is_some() != (context.denied || context.trap))?;
    if context.trap {
        // The range-trapping Binary reserves its mathematical operand while
        // both sources are still live. Ordinary Binary ends sources first.
        let widened = generation(context.task, Key { subsite: 1, ..site });
        push(changes, rhs.index, 10, Change::Begin(widened))?;
        values.widened = Some(widened);
    }
    push(changes, rhs.index, 20, Change::End(right_source.generation))?;
    push(changes, lhs.index, 20, Change::End(left_source.generation))?;
    if let Some(event) = publication {
        require(lhs.index < event.index)?;
        let output = generation(context.task, site);
        push(changes, event.index, 10, Change::Begin(output))?;
        publish_operand(values, event, output, context.owner, Some(expression))?;
    }
    Ok(())
}

fn returned(
    original: &Original<'_, '_, '_>,
    context: &Window<'_>,
    values: &mut Values,
    tasks: &[ObservedTask],
    results: &mut &[CallResult],
    changes: &mut Vec<TimedChange>,
) -> Result<(), ExecutionError> {
    let Terminator::Return { value } = original
        .body(context.owner.function, context.owner.block)?
        .terminator()
    else {
        return Err(invalid());
    };
    let (pop, source) = context.pop(original, values, 0)?;
    source.child(original, context.owner, value)?;
    let publication = context.push(original)?;
    require(publication.is_some() != context.denied)?;
    let Some(published) = publication else {
        values.retained = Some(source.generation);
        return Ok(());
    };
    require(published.index > pop.index && published.after == Image::Available(source.value))?;
    if context.task.function == original.admitted.contract().entry() {
        let delivery = generation(context.task, key(original.drive(context.owner, 0)?, 0));
        push(changes, published.index, 10, Change::Begin(delivery))?;
        publish_operand(values, published, delivery, context.owner, None)?;
    } else {
        let (result, remaining) = results.split_first().ok_or_else(invalid)?;
        require(
            result.callee == context.task.frame
                && result.returned == context.task.record_index
                && result.published == published.index
                && result.value == source.value
                && published.kind == Event::Push(result.index),
        )?;
        let call = selected(original, tasks, result.call)?;
        let Task::Eval { expression, .. } = call.kind else {
            return Err(invalid());
        };
        let output = converted(original, tasks, result)?;
        publish_operand(values, published, output, call, Some(expression))?;
        *results = remaining;
    }
    // The destination (or the converted hold) exists before the source
    // retires. On Move this End is the transfer effect, never a vacancy.
    push(changes, published.index, 20, Change::End(source.generation))
}

fn committed(
    original: &Original<'_, '_, '_>,
    context: &Window<'_>,
    values: &mut Values,
    changes: &mut Vec<TimedChange>,
) -> Result<(), ExecutionError> {
    let body = original.body(context.owner.function, context.owner.block)?;
    let statement = body
        .statements()
        .get(context.owner.statement)
        .ok_or_else(invalid)?;
    let (expression, write) = match statement {
        Statement::Let {
            initializer, local, ..
        } => {
            let write = context.one(original, |kind| {
                kind == Event::PublishSlot(crate::hir::Place::Local(*local))
            })?;
            (initializer, write)
        }
        Statement::CopyFieldAssign {
            owner,
            value,
            field,
            ..
        } => {
            let write = context.one(original, |kind| {
                kind == Event::WriteField(crate::hir::Place::Local(*owner), *field)
            })?;
            (value, write)
        }
        _ => return Err(invalid()),
    };
    let (pop, value) = context.pop(original, values, 0)?;
    value.child(original, context.owner, expression)?;
    require(write.is_some() != context.denied)?;
    if let Some(write) = write {
        require(pop.index < write.index)?;
        push(changes, write.index, 20, Change::End(value.generation))
    } else {
        values.retained = Some(value.generation);
        Ok(())
    }
}

fn selected<'a>(
    original: &Original<'_, '_, '_>,
    tasks: &'a [ObservedTask],
    record: usize,
) -> Result<&'a ObservedTask, ExecutionError> {
    original.work(1 + (usize::BITS - tasks.len().leading_zeros()) as usize)?;
    let index = tasks
        .binary_search_by_key(&record, |task| task.record_index)
        .map_err(|_| invalid())?;
    tasks.get(index).ok_or_else(invalid)
}

pub(super) fn project(
    original: &Original<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    mut results: &[CallResult],
    budget: &mut ProjectionBudget,
    (changes, retained): (&mut Vec<TimedChange>, &mut Vec<Generation>),
) -> Result<(), ExecutionError> {
    budget.charge((
        0,
        std::mem::size_of::<Values>()
            + std::mem::size_of::<Window<'_>>()
            + 2 * std::mem::size_of::<Live>()
            + 3 * std::mem::size_of::<PhysicalEvent>(),
    ))?;
    let tasks = evidence.projection.tasks;
    let mut values = Values {
        stack: [None; 2],
        retained: None,
        widened: None,
    };
    let mut remaining = evidence.physical;
    for (index, task) in tasks.iter().enumerate() {
        original.work(4)?;
        require(values.retained.is_none() && values.widened.is_none())?;
        require(task.operand_count == values.stack.iter().flatten().count())?;
        let until = tasks
            .get(index + 1)
            .map_or(terminal.final_cut.record_index, |next| next.record_index);
        let mut count = 0;
        for event in remaining.iter().take_while(|event| event.index < until) {
            original.work(1)?;
            if event.executing.is_none() {
                break;
            }
            require(event.index > task.record_index && event.executing == Some(task.record_index))?;
            count += 1;
        }
        let (events, rest) = remaining.split_at(count);
        remaining = rest;
        let owner = match task.kind {
            Task::Drive => continue,
            Task::Eval { .. } => task,
            _ => selected(
                original,
                &tasks[..index],
                task.enqueued_by_task_record.ok_or_else(invalid)?,
            )?,
        };
        let denied = terminal
            .failed_cut
            .is_some_and(|cut| task.record_index < cut.record_index && cut.record_index < until);
        let trap = terminal.primary_tag == 3 && index + 1 == tasks.len();
        let context = Window {
            task,
            owner,
            events,
            denied,
            trap,
        };
        match task.kind {
            Task::Eval { .. } => eval(original, &context, &mut values, changes)?,
            Task::Invoke { .. } => invoke(original, &context, &mut values, changes)?,
            Task::Record { .. } => construct(original, &context, &mut values, changes)?,
            Task::Binary { .. } => binary(original, &context, &mut values, changes)?,
            Task::Return => returned(
                original,
                &context,
                &mut values,
                tasks,
                &mut results,
                changes,
            )?,
            Task::Commit { .. } => committed(original, &context, &mut values, changes)?,
            Task::Select { .. } => {
                let Terminator::Branch { condition, .. } =
                    original.body(owner.function, owner.block)?.terminator()
                else {
                    return Err(invalid());
                };
                let (event, control) = context.pop(original, &mut values, 0)?;
                control.child(original, owner, condition)?;
                push(changes, event.index, 20, Change::End(control.generation))?;
            }
            Task::Drive | Task::ShortCircuit { .. } => return Err(invalid()),
        }
    }
    require(results.is_empty() && (terminal.primary_tag == 3) == values.widened.is_some())?;
    if terminal.primary_tag == 2 {
        let [delivery] = remaining else {
            return Err(invalid());
        };
        // The host pop delivers the result. The carrier's delivery generation
        // stays AVAILABLE at the checked terminal boundary.
        let value = values.stack[0].ok_or_else(invalid)?;
        require(
            delivery.kind == Event::Pop(0)
                && delivery.executing.is_none()
                && delivery.before == Image::Available(value.value)
                && delivery.after == Image::Absent
                && values.stack[1].is_none()
                && value.expression.is_none(),
        )?;
    } else {
        require(
            remaining.is_empty()
                && terminal.final_cut.value_count == values.stack.iter().flatten().count(),
        )?;
    }
    for present in values
        .stack
        .into_iter()
        .flatten()
        .map(|value| value.generation)
        .chain(values.retained)
        .chain(values.widened)
    {
        original.work(1)?;
        retain(retained, present)?;
    }
    Ok(())
}
