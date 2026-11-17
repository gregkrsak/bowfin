//! EV2 nonroot Return custody, projected from the source and checked capture.
//!
//! Several semantic boundaries can share a physical observation anchor. The
//! trace order keeps them distinct without manufacturing interpreter events.

use super::{Cut, Generation, Hold, ObservedTask, Original, Role, Task, Window};
use crate::execution::{
    machine::conformance::n1::{PhysicalImage, PhysicalKind, PhysicalValue},
    ExecutionError,
};
use crate::hir::{ExprKind, ExprType, ParameterId};
use crate::mir::Terminator;

pub(super) fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 EV2 nonroot Return lifetime")
}

pub(super) struct Input {
    pub(super) hold: Hold,
    pub(super) source: Generation,
    pub(super) parameter: Option<(ParameterId, usize)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ReturnIdentity {
    attempt: u64,
    call: usize,
    site: usize,
    invoke: usize,
    callee: u64,
    caller: u64,
    returned: usize,
    publication_cut: usize,
    continuation: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ResultGeneration {
    owner: ReturnIdentity,
    reserve_anchor: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transfer {
    Copy,
    Move,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Boundary {
    Reserve(ResultGeneration),
    Transfer(ResultGeneration, Generation, Transfer, usize),
    VacateSource(Generation, usize),
    VacateParameter(ParameterId, usize, usize),
    CallerCustody(ResultGeneration, usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Retained {
    source: Generation,
    parameter: Option<(ParameterId, usize)>,
    unconverted: ReturnIdentity,
}

struct Trace {
    rows: [Option<Boundary>; 5],
    retained: Option<Retained>,
}

pub(super) const SCRATCH_BYTES: usize = 2 * std::mem::size_of::<Trace>()
    + std::mem::size_of::<Input>()
    + std::mem::size_of::<ReturnIdentity>()
    + std::mem::size_of::<ResultGeneration>();

#[derive(Clone, Copy)]
struct Completion {
    reserve_anchor: usize,
    pushed: usize,
    retired: usize,
}

fn check_trace(
    original: &Original<'_, '_, '_>,
    trace: &Trace,
    input: &Input,
    identity: ReturnIdentity,
    transfer: Transfer,
    completed: Option<Completion>,
) -> Result<(), ExecutionError> {
    let mut rows = trace.rows.iter().copied();
    let mut next = |boundary| {
        original.work(1)?;
        if rows.next() == Some(Some(boundary)) {
            Ok(())
        } else {
            Err(invalid())
        }
    };
    if let Some(completed) = completed {
        if trace.retained.is_some() || completed.reserve_anchor >= completed.pushed {
            return Err(invalid());
        }
        let result = ResultGeneration {
            owner: identity,
            reserve_anchor: completed.reserve_anchor,
        };
        // The source is still AVAILABLE here. Reservation only converts the
        // hold. Transfer is the first transition that may change the source.
        next(Boundary::Reserve(result))?;
        next(Boundary::Transfer(
            result,
            input.source,
            transfer,
            completed.pushed,
        ))?;
        if transfer == Transfer::Copy {
            next(Boundary::VacateSource(input.source, completed.pushed))?;
        }
        if let Some((id, born)) = input.parameter {
            next(Boundary::VacateParameter(id, born, completed.retired))?;
        }
        next(Boundary::CallerCustody(result, completed.retired))?;
    } else {
        // A denied publication still owns the source and any parameter,
        // and leaves the hold to terminal abandonment.
        original.work(1)?;
        if trace.retained
            != Some(Retained {
                source: input.source,
                parameter: input.parameter,
                unconverted: identity,
            })
        {
            return Err(invalid());
        }
    }
    for row in rows {
        original.work(1)?;
        if row.is_some() {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    owner: &ObservedTask,
    task: &ObservedTask,
    window: Window<'_>,
    input: Input,
    denied: Option<usize>,
    controls: bool,
) -> Result<(), ExecutionError> {
    let Input {
        hold,
        source,
        parameter,
    } = input;
    let body = original.body(owner.function, owner.block)?;
    let Terminator::Return { value: operand } = body.terminator() else {
        return Err(invalid());
    };
    let call = original.expression(hold.site)?;
    let ExprKind::Call {
        function,
        arguments,
    } = &call.kind
    else {
        return Err(invalid());
    };
    let site = original.ordinal(source.expression)?;
    let from = original.expression(source.expression)?;
    let origin = original.admitted.contract().executable.origin_with_work(
        owner.function,
        owner.block,
        || original.work(1),
    )?;
    let source_published = source.publication.ok_or_else(invalid)?;
    if *function != task.function
        || call.ty != operand.ty
        || !std::ptr::eq(from, operand)
        || site.role != Role::Expression
        || (site.function, site.block, site.statement, site.origin)
            != (owner.function, owner.block, owner.statement, from.span)
        || task.parent_frame != Some(hold.caller)
        || source.frame != task.frame
        || source.frame == hold.caller
        || task.kind != Task::Return
        || owner.kind != Task::Drive
        || task.enqueued_by_task_record != Some(owner.record_index)
        || (owner.frame, owner.function, owner.block, owner.statement)
            != (task.frame, task.function, task.block, task.statement)
        || owner.statement != body.statements().len()
        || (task.origin_span, task.origin_kind, task.expression_span)
            != (origin.span, origin.kind, None)
        || !(hold.continuation < hold.call
            && hold.call < hold.invoke
            && hold.invoke < owner.record_index
            && owner.record_index < source.selected
            && source.selected < source.birth
            && source.birth <= source_published
            && source_published < task.record_index)
    {
        return Err(invalid());
    }

    original.work(1)?;
    let executable = original.admitted.contract().executable;
    let declaration = executable
        .program
        .functions()
        .get(task.function.0)
        .filter(|function| function.id() == task.function)
        .and_then(|function| function.as_ordinary())
        .ok_or_else(invalid)?;
    if declaration.parameters.len() != arguments.len() {
        return Err(invalid());
    }
    match (declaration.parameters.as_slice(), parameter) {
        ([], None) => {}
        ([declared], Some((id, bound)))
            if *declared == id && hold.invoke < bound && bound < owner.record_index => {}
        _ => return Err(invalid()),
    }
    let expected_transfer = match operand.ty {
        ExprType::Record(_) => Transfer::Move,
        ExprType::Range(_) | ExprType::Bool => Transfer::Copy,
        _ => return Err(invalid()),
    };
    // Check the actual operand's representation and exact nominal identity
    // before using its payload as the source of a transfer.
    match (operand.ty, source.value) {
        (ExprType::Record(expected), PhysicalValue::State(actual, ..)) if actual == expected => {}
        (ExprType::Range(expected), PhysicalValue::Range(actual, _)) if actual == expected => {}
        (ExprType::Bool, PhysicalValue::Bool(_)) => {}
        _ => return Err(invalid()),
    }

    let [publication] = window.publications else {
        return Err(invalid());
    };
    let [cut, transition] = window.cuts else {
        return Err(invalid());
    };
    let passes = denied != Some(cut.record_index);
    if !matches!(cut.kind, Cut::Storage(_))
        || transition.kind != Cut::Transition
        || publication.frame != task.frame
        || publication.succeeded != passes
        || publication.storage_cut_record != cut.record_index
        || publication.pending_record.checked_add(1) != Some(cut.record_index)
        || !(cut.record_index < publication.result_record
            && publication.result_record < transition.record_index
            && transition.record_index < window.end)
    {
        return Err(invalid());
    }
    let [popped, pending, accepted, rest @ ..] = window.events else {
        return Err(invalid());
    };
    let PhysicalKind::Pop(position) = popped.kind else {
        return Err(invalid());
    };
    let available = PhysicalImage::Available(source.value);
    if !(task.record_index < popped.index && popped.index < pending.index)
        || popped.before != available
        || popped.after != PhysicalImage::Absent
        || pending.kind != PhysicalKind::Pending(source.value)
        || pending.index != publication.pending_record
        || accepted.kind != PhysicalKind::ValueCut(passes)
        || accepted.index != publication.result_record
        || accepted.storage.map(|(cut, _)| cut) != Some(cut.record_index)
    {
        return Err(invalid());
    }
    for event in window.events {
        original.work(1)?;
        if event.executing != Some(task.record_index) || event.frame != Some(task.frame) {
            return Err(invalid());
        }
    }
    let completed = match (passes, rest) {
        (true, [pushed, retired])
            if pushed.kind == PhysicalKind::Push(position)
                && pushed.before == PhysicalImage::Absent
                && pushed.after == available
                && accepted.index.checked_add(1) == Some(pushed.index)
                && pushed.index.checked_add(3) == Some(retired.index)
                && retired.kind == PhysicalKind::Retire(task.function)
                && retired.index.checked_add(3) == Some(transition.record_index)
                && !transition.terminal =>
        {
            Some(Completion {
                reserve_anchor: accepted.index,
                pushed: pushed.index,
                retired: retired.index,
            })
        }
        (false, [])
            if accepted.index.checked_add(1) == Some(transition.record_index)
                && transition.terminal =>
        {
            None
        }
        _ => return Err(invalid()),
    };
    let identity = ReturnIdentity {
        attempt: original.admitted.attempt().identity(),
        call: hold.call,
        site: hold.site,
        invoke: hold.invoke,
        callee: task.frame,
        caller: hold.caller,
        returned: task.record_index,
        publication_cut: cut.record_index,
        continuation: hold.continuation,
    };
    // Projection uses the observed value representation. Checking the
    // semantic transfer below uses the original operand's declared type.
    let observed_transfer = if matches!(source.value, PhysicalValue::State(..)) {
        Transfer::Move
    } else {
        Transfer::Copy
    };
    // Charge the fixed-size projection separately from checking its rows.
    original.work(5)?;
    let trace = project(identity, &input, observed_transfer, completed);
    check_trace(
        original,
        &trace,
        &input,
        identity,
        expected_transfer,
        completed,
    )?;
    if controls {
        corruption_controls(
            original,
            trace,
            &input,
            identity,
            expected_transfer,
            completed,
            popped.index,
        )?;
        if completed.is_some() {
            // Check the modeled denial using this exact source identity.
            // The admitted fixture need not reach this counterfactual cut.
            original.work(5)?;
            let stopped = project(identity, &input, observed_transfer, None);
            check_trace(
                original,
                &stopped,
                &input,
                identity,
                expected_transfer,
                None,
            )?;
            corruption_controls(
                original,
                stopped,
                &input,
                identity,
                expected_transfer,
                None,
                popped.index,
            )?;
        }
    }
    Ok(())
}

fn project(
    identity: ReturnIdentity,
    input: &Input,
    transfer: Transfer,
    completed: Option<Completion>,
) -> Trace {
    let mut rows = [None; 5];
    let retained = if let Some(completed) = completed {
        let result = ResultGeneration {
            owner: identity,
            reserve_anchor: completed.reserve_anchor,
        };
        rows[0] = Some(Boundary::Reserve(result));
        rows[1] = Some(Boundary::Transfer(
            result,
            input.source,
            transfer,
            completed.pushed,
        ));
        let mut end = 2;
        if transfer == Transfer::Copy {
            rows[end] = Some(Boundary::VacateSource(input.source, completed.pushed));
            end += 1;
        }
        if let Some((id, born)) = input.parameter {
            rows[end] = Some(Boundary::VacateParameter(id, born, completed.retired));
            end += 1;
        }
        rows[end] = Some(Boundary::CallerCustody(result, completed.retired));
        None
    } else {
        Some(Retained {
            source: input.source,
            parameter: input.parameter,
            unconverted: identity,
        })
    };
    Trace { rows, retained }
}

fn corruption_controls(
    original: &Original<'_, '_, '_>,
    mut trace: Trace,
    input: &Input,
    identity: ReturnIdentity,
    expected_transfer: Transfer,
    completed: Option<Completion>,
    physical_pop: usize,
) -> Result<(), ExecutionError> {
    let rejected = |trace: &Trace| match check_trace(
        original,
        trace,
        input,
        identity,
        expected_transfer,
        completed,
    ) {
        Err(error) if error == invalid() => Ok(()),
        Err(error) => Err(error),
        Ok(()) => Err(invalid()),
    };
    if let Some(completed) = completed {
        // Vacating on physical Pop would destroy the still-live source
        // before the owned reservation and transfer.
        let reserve = trace.rows[0];
        let transfer = trace.rows[1];
        let result = ResultGeneration {
            owner: identity,
            reserve_anchor: completed.reserve_anchor,
        };
        trace.rows[0] = Some(Boundary::VacateSource(input.source, physical_pop));
        rejected(&trace)?;
        trace.rows[0] = reserve;
        trace.rows.swap(0, 1);
        rejected(&trace)?;
        trace.rows.swap(0, 1);
        trace.rows[0] = None;
        rejected(&trace)?;
        trace.rows[0] = Some(Boundary::Reserve(ResultGeneration {
            owner: ReturnIdentity {
                attempt: identity.attempt ^ 1,
                ..identity
            },
            ..result
        }));
        rejected(&trace)?;
        trace.rows[0] = reserve;
        trace.rows[1] = reserve;
        rejected(&trace)?;
        trace.rows[1] = Some(Boundary::Transfer(
            result,
            Generation {
                selected: input.source.selected.checked_sub(1).ok_or_else(invalid)?,
                ..input.source
            },
            expected_transfer,
            completed.pushed,
        ));
        rejected(&trace)?;
        trace.rows[1] = transfer;
        // Copy requires a separate source vacancy. Move makes that same
        // boundary illegal, even if all observed values are unchanged.
        trace.rows[2] = if expected_transfer == Transfer::Copy {
            None
        } else {
            Some(Boundary::VacateSource(input.source, completed.pushed))
        };
        rejected(&trace)?;
    } else {
        trace.rows[0] = Some(Boundary::Reserve(ResultGeneration {
            owner: identity,
            reserve_anchor: physical_pop,
        }));
        rejected(&trace)?;
        trace.rows[0] = None;
        trace.retained = None;
        rejected(&trace)?;
    }
    Ok(())
}
