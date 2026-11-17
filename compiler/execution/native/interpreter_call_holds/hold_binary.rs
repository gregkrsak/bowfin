//! EV2 lifetimes for the eager subtraction inside a held activation.

use super::{Generation, Original, PhysicalImage as Image, PhysicalKind as Event, Task, Window};
use crate::ast::BinaryOp;
use crate::execution::machine::conformance::n1::{
    ObservedCutKind as Cut, ObservedTask, PhysicalValue,
};
use crate::execution::ExecutionError;
use crate::hir::{ExprKind, ExprType, RangeTypeId};
use crate::mir::Terminator;

pub(super) struct Input {
    pub(super) operands: [Generation; 2],
    pub(super) denied: Option<usize>,
    pub(super) trap: Option<i128>,
}

pub(super) enum Outcome {
    Available(Generation),
    PublicationDenied,
    Trapped { computed: i128, at: usize },
}

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 interpreter held Binary lifetime")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Output {
    Result(Generation),
    Trap {
        expression: usize,
        selected: usize,
        frame: u64,
        ty: RangeTypeId,
        computed: i128,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transition {
    Vacate(Generation, usize),
    Cut(usize, bool),
    Reserve(Output),
    Publish(Output),
}

#[derive(Clone, Copy)]
enum End {
    Result { cut: usize, output: Option<Output> },
    Trap(Output),
}

#[derive(Clone, Copy)]
struct Observed {
    left_pop: usize,
    right_pop: usize,
    end: End,
}

// The observer establishes exact raw operands, positions and publication
// anchors. The semantic checker consumes those anchors in EV2 order.
fn verify(
    original: &Original<'_, '_, '_>,
    [left, right]: [Generation; 2],
    observed: Observed,
    transitions: &[Transition],
) -> Result<(), ExecutionError> {
    original.work(transitions.len())?;
    let mut right_live = true;
    let mut left_live = true;
    let mut gate = false;
    let mut reserved = false;
    let mut published = false;
    for effect in transitions {
        match (*effect, observed.end) {
            (Transition::Vacate(generation, at), end) if left_live => {
                let (expected, pop) = if right_live {
                    (right, observed.right_pop)
                } else {
                    (left, observed.left_pop)
                };
                let correct_phase = match end {
                    End::Trap(_) => published,
                    End::Result { .. } => !gate,
                };
                if !correct_phase || (generation, at) != (expected, pop) {
                    return Err(invalid());
                }
                if right_live {
                    right_live = false;
                } else {
                    left_live = false;
                }
            }
            (Transition::Cut(at, accepted), End::Result { cut, output })
                if !left_live && !gate && at == cut && accepted == output.is_some() =>
            {
                gate = true;
            }
            (Transition::Reserve(generation), end) if !reserved => {
                let expected = match end {
                    End::Trap(output) if left_live && right_live => output,
                    End::Result {
                        output: Some(output),
                        ..
                    } if gate => output,
                    _ => return Err(invalid()),
                };
                if generation != expected {
                    return Err(invalid());
                }
                reserved = true;
            }
            (Transition::Publish(generation), end) if reserved && !published => {
                let expected = match end {
                    End::Trap(output) if left_live && right_live => output,
                    End::Result {
                        output: Some(output),
                        ..
                    } if gate => output,
                    _ => return Err(invalid()),
                };
                if generation != expected {
                    return Err(invalid());
                }
                published = true;
            }
            _ => return Err(invalid()),
        }
    }
    let expected = match observed.end {
        End::Trap(_) => !gate && reserved && published,
        End::Result { output, .. } => gate && reserved == output.is_some() && published == reserved,
    };
    if left_live || right_live || !expected {
        return Err(invalid());
    }
    Ok(())
}

fn emit_and_verify(
    original: &Original<'_, '_, '_>,
    operands: [Generation; 2],
    observed: Observed,
    controls: bool,
) -> Result<(), ExecutionError> {
    let [left, right] = operands;
    let left = Transition::Vacate(left, observed.left_pop);
    let right = Transition::Vacate(right, observed.right_pop);
    let mut tape = [right; 5];
    let prefix = match observed.end {
        End::Trap(output) => {
            tape[..4].copy_from_slice(&[
                Transition::Reserve(output),
                Transition::Publish(output),
                right,
                left,
            ]);
            &mut tape[..4]
        }
        End::Result { cut, output } => {
            tape[1] = left;
            tape[2] = Transition::Cut(cut, output.is_some());
            if let Some(output) = output {
                tape[3] = Transition::Reserve(output);
                tape[4] = Transition::Publish(output);
                &mut tape[..]
            } else {
                &mut tape[..3]
            }
        }
    };
    original.work(prefix.len())?;
    verify(original, operands, observed, prefix)?;
    if controls {
        let slot = if matches!(observed.end, End::Trap(_)) {
            2
        } else {
            0
        };
        let displaced = if slot == 2 { slot } else { 1 };
        prefix.swap(0, displaced);
        let reversed = verify(original, operands, observed, prefix);
        prefix.swap(0, displaced);
        if reversed != Err(invalid()) {
            return Err(invalid());
        }
        // Use the actual right Pop anchor with the wrong source generation.
        let saved = prefix[slot];
        prefix[slot] = Transition::Vacate(operands[0], observed.right_pop);
        let wrong_source = verify(original, operands, observed, prefix);
        prefix[slot] = saved;
        let last = prefix.len() - 1;
        let final_effect = prefix[last];
        prefix[last] = prefix[last - 1];
        let duplicate = verify(original, operands, observed, prefix);
        prefix[last] = final_effect;
        if wrong_source != Err(invalid())
            || duplicate != Err(invalid())
            || verify(original, operands, observed, &prefix[..last]) != Err(invalid())
        {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) const SCRATCH_BYTES: usize = std::mem::size_of::<[Transition; 5]>()
    + std::mem::size_of::<[Transition; 4]>()
    + 2 * std::mem::size_of::<Observed>()
    + std::mem::size_of::<[Generation; 2]>();

fn observe_result(
    original: &Original<'_, '_, '_>,
    task: &ObservedTask,
    owner_expression: usize,
    window: Window<'_>,
    denied: Option<usize>,
    value: PhysicalValue,
) -> Result<(usize, Option<Generation>), ExecutionError> {
    let [storage, transition] = window.cuts else {
        return Err(invalid());
    };
    let [publication] = window.publications else {
        return Err(invalid());
    };
    let [_, left, pending, result, tail @ ..] = window.events else {
        return Err(invalid());
    };
    original.work(2)?;
    let succeeded = denied.is_none();
    // Two prior operands establish retained capacity. Both Pops precede
    // publication of one scalar, so this is an exact zero-byte cut.
    if storage.kind != Cut::Storage(0)
        || transition.kind != Cut::Transition
        || storage.terminal
        || storage.value_count != 0
        || transition.terminal == succeeded
        || transition.value_count != usize::from(succeeded)
        || publication.frame != task.frame
        || publication.succeeded != succeeded
        || publication.pending_record != pending.index
        || publication.storage_cut_record != storage.record_index
        || publication.result_record != result.index
        || (!succeeded && denied != Some(storage.record_index))
        || pending.kind != Event::Pending(value)
        || pending.index.checked_add(1) != Some(storage.record_index)
        || result.kind != Event::ValueCut(succeeded)
        || !result.storage.is_some_and(|(cut, end)| {
            cut == storage.record_index && end.checked_add(1) == Some(result.index)
        })
        || left.index >= pending.index
        || storage.record_index >= result.index
    {
        return Err(invalid());
    }
    let output = match (succeeded, tail) {
        (true, [push])
            if push.kind == Event::Push(0)
                && push.before == Image::Absent
                && push.after == Image::Available(value)
                && result.index.checked_add(1) == Some(push.index)
                && push.index < transition.record_index =>
        {
            Some(Generation {
                expression: owner_expression,
                selected: task.record_index,
                frame: task.frame,
                birth: storage.record_index,
                publication: Some(push.index),
                value,
            })
        }
        (false, []) if result.index < transition.record_index => None,
        _ => return Err(invalid()),
    };
    Ok((storage.record_index, output))
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    owner: &ObservedTask,
    task: &ObservedTask,
    window: Window<'_>,
    input: Input,
    controls: bool,
) -> Result<Outcome, ExecutionError> {
    let Task::Eval { expression, .. } = owner.kind else {
        return Err(invalid());
    };
    let source = original.expression(expression)?;
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &source.kind
    else {
        return Err(invalid());
    };
    let ExprType::Range(ty) = source.ty else {
        return Err(invalid());
    };
    let (ExprKind::Parameter(_), ExprKind::IntegerLiteral(raw)) = (&left.kind, &right.kind) else {
        return Err(invalid());
    };
    let body = original.body(owner.function, owner.block)?;
    let [left_value, right_value] = input.operands;
    let (PhysicalValue::Range(actual_ty, lhs), PhysicalValue::Raw(rhs)) =
        (left_value.value, right_value.value)
    else {
        return Err(invalid());
    };
    original.work(1)?;
    if !matches!(body.terminator(), Terminator::Return { value } if std::ptr::eq(value, source))
        || task.kind
            != (Task::Binary {
                operation: BinaryOp::Subtract,
                ty: source.ty,
            })
        || task.enqueued_by_task_record != Some(owner.record_index)
        || (task.frame, task.function, task.block, task.statement)
            != (owner.frame, owner.function, owner.block, owner.statement)
        || owner.statement != body.statements().len()
        || owner.expression_span != Some(source.span)
        || task.expression_span != Some(source.span)
        || (task.origin_kind, task.origin_span, task.parent_frame)
            != (owner.origin_kind, owner.origin_span, owner.parent_frame)
        || !std::ptr::eq(original.expression(left_value.expression)?, &**left)
        || !std::ptr::eq(original.expression(right_value.expression)?, &**right)
        || left.ty != ExprType::Range(ty)
        || right.ty != ExprType::IntegerLiteral
        || actual_ty != ty
        || rhs != *raw
    {
        return Err(invalid());
    }

    let [right_pop, left_pop, ..] = window.events else {
        return Err(invalid());
    };
    let (Some(left_publication), Some(right_publication)) =
        (left_value.publication, right_value.publication)
    else {
        return Err(invalid());
    };
    if !(owner.record_index < left_value.selected
        && left_value.selected < left_publication
        && left_publication < right_value.selected
        && right_value.selected < right_publication
        && right_publication < task.record_index
        && task.record_index < right_pop.index
        && right_pop.index < left_pop.index)
        || left_value.birth > left_publication
        || right_value.birth > right_publication
        || left_value.frame != task.frame
        || right_value.frame != task.frame
        || task.operand_count != 2
    {
        return Err(invalid());
    }
    for (event, position, generation) in [(right_pop, 1, right_value), (left_pop, 0, left_value)] {
        original.work(1)?;
        if event.kind != Event::Pop(position)
            || event.before != Image::Available(generation.value)
            || event.after != Image::Absent
        {
            return Err(invalid());
        }
    }
    for event in window.events {
        original.work(1)?;
        if event.executing != Some(task.record_index)
            || event.frame != Some(task.frame)
            || event.index >= window.end
        {
            return Err(invalid());
        }
    }

    original.work(1)?;
    let range = original
        .admitted
        .contract()
        .executable
        .program
        .ranges()
        .get(ty.0)
        .ok_or_else(invalid)?;
    if range.id != ty || !(range.min..=range.max).contains(&lhs) {
        return Err(invalid());
    }
    let computed = i128::from(lhs) - i128::from(rhs);
    let (end, outcome) = if (i128::from(range.min)..=i128::from(range.max)).contains(&computed) {
        if input.trap.is_some() {
            return Err(invalid());
        }
        let value = PhysicalValue::Range(ty, i64::try_from(computed).map_err(|_| invalid())?);
        let (cut, generation) =
            observe_result(original, task, expression, window, input.denied, value)?;
        (
            End::Result {
                cut,
                output: generation.map(Output::Result),
            },
            generation.map_or(Outcome::PublicationDenied, Outcome::Available),
        )
    } else {
        let [transition] = window.cuts else {
            return Err(invalid());
        };
        if transition.kind != Cut::Transition
            || !transition.terminal
            || transition.record_index <= left_pop.index
            || transition.value_count != 0
            || input.denied.is_some()
            || input.trap != Some(computed)
            || !window.publications.is_empty()
            || window.events.len() != 2
        {
            return Err(invalid());
        }
        (
            End::Trap(Output::Trap {
                expression,
                selected: task.record_index,
                frame: task.frame,
                ty,
                computed,
            }),
            Outcome::Trapped {
                computed,
                at: transition.record_index,
            },
        )
    };
    emit_and_verify(
        original,
        input.operands,
        Observed {
            left_pop: left_pop.index,
            right_pop: right_pop.index,
            end,
        },
        controls,
    )?;
    Ok(outcome)
}
