//! FA6's source-owned builder transitions inside the seed result hold.

use super::{
    Cut, Generation, ObservedTask, Original, PhysicalEvent, PhysicalImage, PhysicalKind, Task,
    Window,
};
use crate::execution::{
    machine::conformance::n1::{ObservedOperand, PhysicalValue},
    ExecutionError,
};
use crate::hir::{ExprKind, ExprType, RecordFieldInit, RecordId};
use crate::mir::Terminator;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 interpreter held record lifetime")
}

fn require(condition: bool) -> Result<(), ExecutionError> {
    if condition {
        Ok(())
    } else {
        Err(invalid())
    }
}

pub(super) enum RecordState {
    Unchanged,
    Built(Generation),
}

#[derive(Clone, Copy)]
enum Transition {
    Reserve(usize),
    Partial {
        child: Generation,
        observed: PhysicalEvent,
    },
    Vacate {
        child: Generation,
        observed: PhysicalEvent,
    },
    Available(PhysicalEvent),
}

struct Record<'a> {
    task: &'a ObservedTask,
    record: RecordId,
    fields: &'a [RecordFieldInit; 2],
    children: [Generation; 2],
    reserve: usize,
    publication: Option<usize>,
    value: PhysicalValue,
}

pub(super) const SCRATCH_BYTES: usize =
    2 * std::mem::size_of::<[Transition; 6]>() + std::mem::size_of::<Record<'_>>();

// The raw Drain and Build witnesses retain their physical order. Project
// the semantic copy before vacancy using the exact pre-drain generation.
fn project(
    original: &Original<'_, '_, '_>,
    record: &Record<'_>,
    events: &[PhysicalEvent],
    push: Option<PhysicalEvent>,
) -> Result<[Transition; 6], ExecutionError> {
    let [first_drain, first_build, second_drain, second_build] = events else {
        return Err(invalid());
    };
    let mut steps = [Transition::Reserve(record.reserve); 6];
    for (position, (drain, build)) in [(first_drain, first_build), (second_drain, second_build)]
        .into_iter()
        .enumerate()
    {
        original.work(2)?;
        let PhysicalKind::DrainField(index, _) = drain.kind else {
            return Err(invalid());
        };
        let child = *record.children.get(index).ok_or_else(invalid)?;
        steps[1 + 2 * position] = Transition::Partial {
            child,
            observed: *build,
        };
        steps[2 + 2 * position] = Transition::Vacate {
            child,
            observed: *drain,
        };
    }
    if let Some(push) = push {
        original.work(1)?;
        steps[5] = Transition::Available(push);
    }
    Ok(steps)
}

fn belongs(event: PhysicalEvent, task: &ObservedTask) -> bool {
    event.executing == Some(task.record_index) && event.frame == Some(task.frame)
}

fn check_source_order(
    original: &Original<'_, '_, '_>,
    record: &Record<'_>,
    steps: &[Transition],
) -> Result<(), ExecutionError> {
    original.work(1)?;
    let Some((Transition::Reserve(reserve), mut remaining)) = steps.split_first() else {
        return Err(invalid());
    };
    require(*reserve == record.reserve)?;
    let mut live = record.children.map(Some);
    let mut values = [0; 2];
    let mut mask = 0u64;
    let mut previous_build: Option<usize> = None;
    for (ordinal, initializer) in record.fields.iter().enumerate() {
        original.work(2)?;
        let [Transition::Partial { child, observed }, Transition::Vacate {
            child: ending,
            observed: drain,
        }, tail @ ..] = remaining
        else {
            return Err(invalid());
        };
        let source = live[ordinal].ok_or_else(invalid)?;
        let source_expr = original.expression(source.expression)?;
        let PhysicalValue::Range(ty, value) = source.value else {
            return Err(invalid());
        };
        require(
            *child == source
                && std::ptr::eq(source_expr, &initializer.value)
                && source_expr.ty == ExprType::Range(ty)
                && source.frame == record.task.frame
                && source.selected < source.birth
                && source
                    .publication
                    .is_some_and(|at| source.birth <= at && at < *reserve)
                && record.task.top_operands[ordinal] == Some(ObservedOperand::Range(ty, value)),
        )?;
        let bit = 1u64
            .checked_shl(u32::try_from(initializer.field.0).map_err(|_| invalid())?)
            .ok_or_else(invalid)?;
        require(mask & bit == 0)?;
        mask |= bit;
        *values.get_mut(initializer.field.0).ok_or_else(invalid)? = value;
        require(
            belongs(*observed, record.task)
                && observed.kind
                    == (PhysicalKind::BuildField {
                        record: record.record,
                        field: initializer.field,
                        ty,
                        value,
                        ordinal: ordinal + 1,
                        mask,
                    }),
        )?;
        let (drain_cut, snapshot_end) = drain.storage.ok_or_else(invalid)?;
        // Keep the child live through the copy. The next semantic
        // transition may consume only that exact pre-drain generation.
        require(
            *ending == live[ordinal].take().ok_or_else(invalid)?
                && belongs(*drain, record.task)
                && drain.kind == PhysicalKind::DrainField(ordinal, initializer.field)
                && drain.before == PhysicalImage::Available(source.value)
                && drain.after == PhysicalImage::Absent
                && drain_cut == *reserve
                && observed.storage == drain.storage
                && previous_build.unwrap_or(snapshot_end).checked_add(1) == Some(drain.index)
                && drain.index.checked_add(3) == Some(observed.index),
        )?;
        previous_build = Some(observed.index);
        remaining = tail;
    }
    require(
        mask == 3 && record.value == PhysicalValue::State(record.record, values[0], values[1]),
    )?;
    original.work(1)?;
    match (record.publication, remaining) {
        (Some(index), [Transition::Available(event)]) => require(
            event.index == index
                && previous_build.is_some_and(|build| event.index > build)
                && belongs(*event, record.task)
                && event.kind == PhysicalKind::Push(0)
                && event.before == PhysicalImage::Absent
                && event.after == PhysicalImage::Available(record.value),
        ),
        (None, []) => Ok(()),
        _ => Err(invalid()),
    }
}

fn control(
    original: &Original<'_, '_, '_>,
    record: &Record<'_>,
    steps: &[Transition; 6],
    count: usize,
) -> Result<(), ExecutionError> {
    let reject = |probe: &[Transition]| match check_source_order(original, record, probe) {
        Err(error) if error == invalid() => Ok(()),
        Err(error) => Err(error),
        Ok(()) => Err(invalid()),
    };
    // The completed value alone cannot supply either pre-drain witness.
    original.work(2)?;
    reject(&steps[5..count])?;
    reject(&steps[..count - 1])?;

    for (left, right) in [(1, 2), (3, 4), (2, 3)] {
        original.work(steps.len())?;
        let mut changed = *steps;
        changed.swap(left, right);
        reject(&changed[..count])?;
    }
    original.work(steps.len())?;
    let mut changed = *steps;
    changed[4] = changed[2];
    reject(&changed[..count])?;
    original.work(steps.len())?;
    let mut changed = *steps;
    changed[2..count].rotate_left(1);
    reject(&changed[..count - 1])?;

    original.work(steps.len())?;
    let mut changed = *steps;
    let (Transition::Partial { observed, .. }, Transition::Partial { child, .. }) =
        (changed[1], changed[3])
    else {
        return Err(invalid());
    };
    changed[1] = Transition::Partial { child, observed };
    reject(&changed[..count])?;

    original.work(steps.len())?;
    let mut changed = *steps;
    let Transition::Partial {
        mut child,
        observed,
    } = changed[1]
    else {
        return Err(invalid());
    };
    child.birth = child.selected;
    changed[1] = Transition::Partial { child, observed };
    reject(&changed[..count])?;

    original.work(steps.len())?;
    let mut changed = *steps;
    let Transition::Partial {
        child,
        mut observed,
    } = changed[3]
    else {
        return Err(invalid());
    };
    observed.executing = Some(child.selected);
    changed[3] = Transition::Partial { child, observed };
    reject(&changed[..count])?;

    original.work(steps.len())?;
    let mut changed = *steps;
    let Transition::Partial {
        child,
        mut observed,
    } = changed[3]
    else {
        return Err(invalid());
    };
    let PhysicalKind::BuildField { value, .. } = &mut observed.kind else {
        return Err(invalid());
    };
    *value ^= 1;
    changed[3] = Transition::Partial { child, observed };
    reject(&changed[..count])
}

pub(super) fn apply(
    original: &Original<'_, '_, '_>,
    owner: &ObservedTask,
    task: &ObservedTask,
    window: Window<'_>,
    children: [Generation; 2],
    denied: Option<usize>,
    controls: bool,
) -> Result<RecordState, ExecutionError> {
    original.work(1)?;
    let Task::Eval { expression, .. } = owner.kind else {
        return Err(invalid());
    };
    let source = original.expression(expression)?;
    let ExprKind::RecordConstruct { record, fields } = &source.kind else {
        return Err(invalid());
    };
    let fields: &[RecordFieldInit; 2] = fields.as_slice().try_into().map_err(|_| invalid())?;
    let Task::Record {
        record: actual,
        fields: descriptors,
    } = task.kind
    else {
        return Err(invalid());
    };
    let body = original.body(task.function, task.block)?;
    let origin = original.admitted.contract().executable.origin_with_work(
        task.function,
        task.block,
        || original.work(1),
    )?;
    require(
        matches!(body.terminator(), Terminator::Return { value } if std::ptr::eq(value, source))
            && actual == *record
            && task.frame == owner.frame
            && (task.origin_span, task.origin_kind) == (origin.span, origin.kind)
            && (owner.origin_span, owner.origin_kind) == (origin.span, origin.kind)
            && task.function == owner.function
            && task.block == owner.block
            && task.enqueued_by_task_record == Some(owner.record_index)
            && owner.record_index < task.enqueued_record
            && task.enqueued_record < task.record_index
            && owner.record_index < children[0].selected
            && children[0].selected < children[1].selected
            && children[1].selected < task.record_index
            && task.operand_count == children.len()
            && task.expression_span == Some(source.span),
    )?;
    for (position, ((field, expression), (initializer, child))) in descriptors
        .into_iter()
        .zip(fields.iter().zip(children))
        .enumerate()
    {
        original.work(1)?;
        let PhysicalValue::Range(ty, value) = child.value else {
            return Err(invalid());
        };
        require(
            field == initializer.field
                && child.expression == expression
                && child.frame == task.frame
                && child
                    .publication
                    .is_some_and(|at| child.selected < at && at < task.record_index)
                && std::ptr::eq(original.expression(expression)?, &initializer.value)
                && task.top_operands[position] == Some(ObservedOperand::Range(ty, value)),
        )?;
    }

    let field_bytes = original.admitted.contract().schedule().machine[5]
        .checked_mul(fields.len())
        .ok_or_else(invalid)?;
    let [reserve, after_reserve @ ..] = window.cuts else {
        return Err(invalid());
    };
    require(
        reserve.kind == Cut::Storage(field_bytes)
            && reserve.record_index > task.record_index
            && reserve.value_count == children.len(),
    )?;
    if denied == Some(reserve.record_index) {
        let [transition] = after_reserve else {
            return Err(invalid());
        };
        require(
            window.events.is_empty()
                && window.publications.is_empty()
                && transition.kind == Cut::Transition
                && transition.record_index > reserve.record_index
                && transition.value_count == children.len()
                && transition.terminal,
        )?;
        return Ok(RecordState::Unchanged);
    }
    let [complete, transition] = after_reserve else {
        return Err(invalid());
    };
    let [published] = window.publications else {
        return Err(invalid());
    };
    require(
        complete.kind == Cut::Storage(field_bytes)
            && complete.value_count == 0
            && reserve.record_index < complete.record_index
            && published.storage_cut_record == complete.record_index
            && published.frame == task.frame
            && published.succeeded == (denied != Some(complete.record_index))
            && published.pending_record.checked_add(1) == Some(complete.record_index)
            && complete.record_index < published.result_record
            && published.result_record < transition.record_index
            && transition.kind == Cut::Transition
            && transition.terminal != published.succeeded
            && transition.value_count == usize::from(published.succeeded),
    )?;

    let (field_events, pending, outcome, push) = match (published.succeeded, window.events) {
        (true, [fields @ .., pending, outcome, push]) => (fields, pending, outcome, Some(*push)),
        (false, [fields @ .., pending, outcome]) => (fields, pending, outcome, None),
        _ => return Err(invalid()),
    };
    let PhysicalKind::Pending(value) = pending.kind else {
        return Err(invalid());
    };
    let (publication_cut, snapshot_end) = outcome.storage.ok_or_else(invalid)?;
    original.work(3)?;
    require(
        publication_cut == complete.record_index
            && snapshot_end.checked_add(1) == Some(outcome.index)
            && belongs(*pending, task)
            && belongs(*outcome, task)
            && pending.index == published.pending_record
            && field_events
                .last()
                .is_some_and(|event| event.index.checked_add(1) == Some(pending.index))
            && outcome.index == published.result_record
            && outcome.kind == PhysicalKind::ValueCut(published.succeeded)
            && push.map_or(true, |event| {
                outcome.index.checked_add(1) == Some(event.index)
            }),
    )?;
    let mut record = Record {
        task,
        record: *record,
        fields,
        children,
        reserve: reserve.record_index,
        publication: push.map(|event| event.index),
        value,
    };
    let steps = project(original, &record, field_events, push)?;
    let count = 5 + usize::from(published.succeeded);
    check_source_order(original, &record, &steps[..count])?;
    if controls {
        control(original, &record, &steps, count)?;
        if let Some(anchor) = record.publication.take() {
            // Model denial after both copies. The partial generation
            // survives, with neither an AVAILABLE write nor a live child.
            check_source_order(original, &record, &steps[..5])?;
            match check_source_order(original, &record, &steps[..count]) {
                Err(error) if error == invalid() => (),
                Err(error) => return Err(error),
                Ok(()) => return Err(invalid()),
            }
            record.publication = Some(anchor);
        }
    }
    Ok(RecordState::Built(Generation {
        expression,
        selected: task.record_index,
        frame: task.frame,
        birth: record.reserve,
        publication: record.publication,
        value: record.value,
    }))
}
