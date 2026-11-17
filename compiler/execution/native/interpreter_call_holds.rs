//! Logical call-result hold custody in the checked interpreter prefix.
//!
//! Frame entry protects a still-pending caller continuation. Return can
//! convert only that activation's hold. Neither an interpreter frame nor
//! a pending value supplies a canonical carrier row or its reuse history.

use super::operand_custody::CallResult;
use super::{
    ObservedCut, ObservedCutKind as Cut, ObservedEnqueue, ObservedPrimary, ObservedPublication,
    ObservedTask, ObservedTaskKind as Task, ObservedTerminal, Original, PhysicalEvidence,
    ProjectionBudget, Role, Source, SyntheticBoundCapture,
};
use crate::execution::machine::conformance::n1::{
    ObservedActivation, PhysicalEvent, PhysicalImage, PhysicalKind, PhysicalValue,
};
use crate::execution::{ErrorKind, ExecutionError};
use crate::hir::{ExprKind, FunctionId, ParameterId, Place};
use crate::mir::{Statement, Terminator};

#[path = "interpreter_call_holds/held_values.rs"]
mod held_values;
#[path = "interpreter_call_holds/hold_binary.rs"]
mod hold_binary;
#[path = "interpreter_call_holds/hold_record.rs"]
mod hold_record;
#[path = "interpreter_call_holds/hold_return.rs"]
mod hold_return;

// The publication is an observation anchor. Birth is a separate source
// reservation boundary, including a builder that has yet to publish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Generation {
    expression: usize,
    selected: usize,
    frame: u64,
    birth: usize,
    publication: Option<usize>,
    value: PhysicalValue,
}

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 interpreter call-result hold custody")
}

#[derive(Clone, Copy)]
struct Hold {
    call: usize,
    site: usize,
    invoke: usize,
    caller: u64,
    continuation: usize,
}

#[derive(Clone, Copy)]
struct LiveFrame {
    observed: ObservedActivation,
    hold: Option<Hold>,
    entry: usize,
}

#[derive(Clone, Copy)]
struct Timeline<'a> {
    births: &'a [ObservedActivation],
    next_frame: u64,
    // FC6's admitted paths have at most two simultaneous frames.
    live: [Option<LiveFrame>; 2],
    depth: usize,
    capacity: usize,
}

#[derive(Clone, Copy)]
struct Window<'a> {
    cuts: &'a [ObservedCut],
    events: &'a [PhysicalEvent],
    publications: &'a [ObservedPublication],
    end: usize,
}

#[derive(Default)]
struct ReturnControls {
    tested: bool,
    crossed: bool,
    prior: Option<(FunctionId, u64)>,
}

#[derive(Clone, Copy)]
struct PendingResult {
    row: CallResult,
    hold: Hold,
}

struct ResultCustody<'a> {
    remaining: &'a [CallResult],
    // These interpreter positions locate observations only.
    live: [Option<PendingResult>; 2],
    prior: Option<(usize, CallResult)>,
}

// Return establishes the generation here. Its later disposition is checked
// against the caller continuation or the exact stopped prefix.
fn associate(actual: CallResult, expected: CallResult) -> Result<(), ExecutionError> {
    if actual
        == (CallResult {
            consumed: actual.consumed,
            ..expected
        })
    {
        Ok(())
    } else {
        Err(mismatch())
    }
}

fn disposition(actual: CallResult, consumed: Option<(usize, usize)>) -> Result<(), ExecutionError> {
    if actual.consumed == consumed {
        Ok(())
    } else {
        Err(mismatch())
    }
}

impl ResultCustody<'_> {
    fn convert(
        &mut self,
        original: &Original<'_, '_, '_>,
        hold: Hold,
        expected: CallResult,
        controls: bool,
    ) -> Result<(), ExecutionError> {
        original.work(1)?;
        let (actual, tail) = self.remaining.split_first().ok_or_else(mismatch)?;
        associate(*actual, expected)?;
        let live = self.live.get_mut(expected.index).ok_or_else(mismatch)?;
        if live.is_some() {
            return Err(mismatch());
        }
        if controls {
            original.work(2)?;
            let competing = CallResult {
                index: 1 - expected.index,
                ..*actual
            };
            if associate(competing, expected).is_ok() {
                return Err(mismatch());
            }
            if let Some((site, older)) = self.prior {
                if site == hold.site {
                    // Preserve the current value and stack position.
                    let crossed = CallResult {
                        call: older.call,
                        callee: older.callee,
                        returned: older.returned,
                        published: older.published,
                        ..*actual
                    };
                    if associate(crossed, expected).is_ok() {
                        return Err(mismatch());
                    }
                }
            }
            self.prior = Some((hold.site, *actual));
        }
        *live = Some(PendingResult { row: *actual, hold });
        self.remaining = tail;
        Ok(())
    }

    fn observe(
        &mut self,
        original: &Original<'_, '_, '_>,
        window: Window<'_>,
        task: &ObservedTask,
        controls: bool,
    ) -> Result<(), ExecutionError> {
        original.work(1)?;
        if self.live.iter().all(Option::is_none) {
            return Ok(());
        }
        for event in window.events {
            original.work(1)?;
            let index = match event.kind {
                PhysicalKind::Push(index) | PhysicalKind::Pop(index) => index,
                _ => continue,
            };
            let slot = self.live.get_mut(index).ok_or_else(mismatch)?;
            let Some(live) = *slot else {
                continue;
            };
            if !matches!(event.kind, PhysicalKind::Pop(_))
                || event.index <= live.row.published
                || event.index <= task.record_index
                || event.executing != Some(task.record_index)
                || event.frame != Some(live.hold.caller)
                || task.frame != live.hold.caller
                || task.enqueued_record != live.hold.continuation
                || event.before != PhysicalImage::Available(live.row.value)
                || event.after != PhysicalImage::Absent
            {
                return Err(mismatch());
            }
            disposition(live.row, Some((task.record_index, event.index)))?;
            if controls {
                original.work(2)?;
                if disposition(live.row, None).is_ok()
                    || disposition(live.row, Some((live.row.returned, event.index))).is_ok()
                {
                    return Err(mismatch());
                }
            }
            *slot = None;
        }
        Ok(())
    }

    fn finish(
        self,
        original: &Original<'_, '_, '_>,
        terminal: &ObservedTerminal<'_, '_, '_, '_>,
        controls: bool,
    ) -> Result<(), ExecutionError> {
        original.work(1)?;
        if !self.remaining.is_empty() {
            // A failed entry or abandoned callee has no result row.
            return Err(mismatch());
        }
        for pending in self.live.into_iter().flatten() {
            original.work(1)?;
            if !terminal.final_cut.terminal
                || pending.row.published >= terminal.final_cut.record_index
            {
                return Err(mismatch());
            }
            disposition(pending.row, None)?;
            if controls {
                original.work(1)?;
                if disposition(
                    pending.row,
                    Some((pending.row.returned, pending.row.published)),
                )
                .is_ok()
                {
                    return Err(mismatch());
                }
            }
        }
        Ok(())
    }
}

impl Window<'_> {
    fn verify_depth(
        self,
        original: &Original<'_, '_, '_>,
        before: usize,
        after: usize,
        boundary: Option<usize>,
    ) -> Result<(), ExecutionError> {
        for cut in self.cuts {
            original.work(1)?;
            let expected = if boundary.is_some_and(|index| index < cut.record_index) {
                after
            } else {
                before
            };
            if cut.frame_count != expected {
                return Err(mismatch());
            }
        }
        Ok(())
    }

    fn no_frame_events(self, original: &Original<'_, '_, '_>) -> Result<(), ExecutionError> {
        for event in self.events {
            original.work(1)?;
            if matches!(
                event.kind,
                PhysicalKind::BindParameter(..)
                    | PhysicalKind::TruncateArguments { .. }
                    | PhysicalKind::Retire(_)
            ) {
                return Err(mismatch());
            }
        }
        Ok(())
    }
}

fn take_window<'a, T>(
    original: &Original<'_, '_, '_>,
    rows: &mut &'a [T],
    end: usize,
    index: impl Fn(&T) -> usize,
) -> Result<&'a [T], ExecutionError> {
    let mut count = 0;
    for row in *rows {
        original.work(1)?;
        if index(row) >= end {
            break;
        }
        count += 1;
    }
    let (prefix, tail) = rows.split_at(count);
    *rows = tail;
    Ok(prefix)
}

fn selected<'a>(
    original: &Original<'_, '_, '_>,
    tasks: &'a [ObservedTask],
    index: Option<usize>,
) -> Result<&'a ObservedTask, ExecutionError> {
    let index = index.ok_or_else(mismatch)?;
    original.work(2 + (usize::BITS - tasks.len().leading_zeros()) as usize)?;
    let position = tasks
        .binary_search_by_key(&index, |task| task.record_index)
        .map_err(|_| mismatch())?;
    Ok(&tasks[position])
}

fn expected_hold(
    original: &Original<'_, '_, '_>,
    tasks: &[ObservedTask],
    enqueues: &[ObservedEnqueue],
    task: &ObservedTask,
) -> Result<Hold, ExecutionError> {
    let Task::Invoke {
        function,
        arguments,
        callsite,
    } = task.kind
    else {
        return Err(mismatch());
    };
    let call = selected(original, tasks, task.enqueued_by_task_record)?;
    let Task::Eval { expression, .. } = call.kind else {
        return Err(mismatch());
    };
    let source = original.expression(expression)?;
    let site = original.ordinal(expression)?;
    if !matches!(&source.kind, ExprKind::Call { function: target, arguments: args }
        if *target == function && u64::try_from(args.len()).ok() == Some(arguments))
        || site.role != Role::Expression
        || site.origin != callsite
        || source.span != callsite
        || call.frame != task.frame
        || call.function != site.function
        || call.block != site.block
        || call.record_index >= task.enqueued_record
    {
        return Err(mismatch());
    }
    let issuer = selected(original, tasks, call.enqueued_by_task_record)?;
    if issuer.frame != call.frame
        || issuer.function != call.function
        || issuer.block != call.block
        || issuer.record_index >= call.enqueued_record
    {
        return Err(mismatch());
    }
    let expected = match issuer.kind {
        Task::Drive => {
            let Source::Site(drive) = original.drive(issuer, 0)?.source else {
                return Err(mismatch());
            };
            let block = original.body(drive.function, drive.block)?;
            if drive.statement != site.statement {
                return Err(mismatch());
            }
            match drive.role {
                Role::Statement => match block.statements().get(drive.statement) {
                    Some(Statement::Let {
                        local, initializer, ..
                    }) if std::ptr::eq(initializer, source) => Task::Commit {
                        frame: task.frame,
                        place: Place::Local(*local),
                        field: None,
                    },
                    _ => return Err(mismatch()),
                },
                Role::Terminator => match block.terminator() {
                    Terminator::Return { value } if std::ptr::eq(value, source) => Task::Return,
                    _ => return Err(mismatch()),
                },
                _ => return Err(mismatch()),
            }
        }
        Task::Eval { expression, .. } => {
            let parent = original.expression(expression)?;
            match &parent.kind {
                ExprKind::Binary { left, right, op }
                    if !matches!(op, crate::ast::BinaryOp::And | crate::ast::BinaryOp::Or)
                        && (std::ptr::eq(&**left, source) || std::ptr::eq(&**right, source)) =>
                {
                    Task::Binary {
                        operation: *op,
                        ty: parent.ty,
                    }
                }
                _ => return Err(mismatch()),
            }
        }
        _ => return Err(mismatch()),
    };
    // In the checked LIFO order this sibling lies below the selected Call.
    // The callee may run other work without changing the sibling's identity.
    original.work(2 + (usize::BITS - enqueues.len().leading_zeros()) as usize)?;
    let start = enqueues.partition_point(|row| row.record_index <= issuer.record_index);
    let mut continuation = None;
    for row in &enqueues[start..] {
        original.work(1)?;
        if row.record_index >= call.enqueued_record {
            break;
        }
        if row.enqueued_by_task_record == Some(issuer.record_index)
            && row.frame == task.frame
            && row.kind == expected
            && continuation.replace(row.record_index).is_some()
        {
            return Err(mismatch());
        }
    }
    Ok(Hold {
        call: call.record_index,
        site: expression,
        invoke: task.record_index,
        caller: task.frame,
        continuation: continuation.ok_or_else(mismatch)?,
    })
}

impl Timeline<'_> {
    fn top(&self) -> Result<LiveFrame, ExecutionError> {
        let level = self.depth.checked_sub(1).ok_or_else(mismatch)?;
        self.live[level].ok_or_else(mismatch)
    }

    fn enter(
        &mut self,
        original: &Original<'_, '_, '_>,
        window: Window<'_>,
        function: FunctionId,
        hold: Option<Hold>,
        failed_at: Option<usize>,
    ) -> Result<(), ExecutionError> {
        let before = self.depth;
        original.work(1)?;
        let definition = original
            .admitted
            .contract()
            .executable
            .program
            .functions()
            .get(function.0)
            .and_then(|definition| definition.as_ordinary())
            .filter(|definition| definition.id == function)
            .ok_or_else(mismatch)?;
        let schedule = original.admitted.contract().schedule();
        let bytes = definition
            .parameters
            .len()
            .checked_mul(schedule.machine[3])
            .and_then(|size| {
                size.checked_add(if self.depth == self.capacity {
                    schedule.machine[0]
                } else {
                    0
                })
            })
            .ok_or_else(mismatch)?;
        if !window.publications.is_empty() {
            return Err(mismatch());
        }
        for (index, expected) in [Cut::Fuel, Cut::Depth, Cut::Storage(bytes)]
            .into_iter()
            .enumerate()
        {
            original.work(1)?;
            let cut = window.cuts.get(index).ok_or_else(mismatch)?;
            if cut.kind != expected || cut.frame_count != self.depth {
                return Err(mismatch());
            }
            if failed_at == Some(cut.record_index) {
                window.no_frame_events(original)?;
                return window.verify_depth(original, before, before, None);
            }
        }
        let frame_cut = &window.cuts[2];
        let first_snapshot = window.cuts.get(3).ok_or_else(mismatch)?.record_index;
        let next_snapshot = window
            .cuts
            .get(4)
            .map_or(window.end, |cut| cut.record_index);
        let (observed, later) = self.births.split_first().ok_or_else(mismatch)?;
        let activation = self
            .next_frame
            .checked_add(1)
            .and_then(|id| u32::try_from(id).ok())
            .ok_or_else(mismatch)?;
        if observed.function != function
            || observed.raw_frame != self.next_frame
            || observed.activation != activation
            || observed.parent_frame != hold.map(|call| call.caller)
            || observed.first_record <= first_snapshot
            || observed.first_record >= next_snapshot
            || hold.is_some() != (before != 0)
        {
            return Err(mismatch());
        }
        Self::parameters(window, original, *observed, &definition.parameters)?;
        *self.live.get_mut(before).ok_or_else(mismatch)? = Some(LiveFrame {
            observed: *observed,
            hold,
            entry: frame_cut.record_index,
        });
        self.births = later;
        self.depth += 1;
        self.capacity = self.capacity.max(self.depth);
        self.next_frame = u64::from(activation);
        window.verify_depth(original, before, self.depth, Some(frame_cut.record_index))
    }

    fn parameters(
        window: Window<'_>,
        original: &Original<'_, '_, '_>,
        frame: ObservedActivation,
        declarations: &[ParameterId],
    ) -> Result<(), ExecutionError> {
        let mut parameters = declarations.iter().copied();
        let mut bound = 0usize;
        let mut first = None;
        let mut truncated = false;
        let storage = window.cuts[2].record_index;
        for event in window.events {
            original.work(1)?;
            let ordinal = bound;
            match event.kind {
                PhysicalKind::BindParameter(parameter, index) => {
                    if parameters.next() != Some(parameter) || truncated {
                        return Err(mismatch());
                    }
                    let start = first.get_or_insert(index);
                    if start.checked_add(bound) != Some(index) {
                        return Err(mismatch());
                    }
                    bound += 1;
                }
                PhysicalKind::TruncateArguments { start, count } => {
                    if truncated
                        || first != Some(start)
                        || count != bound
                        || count != declarations.len()
                    {
                        return Err(mismatch());
                    }
                    truncated = true;
                }
                PhysicalKind::Retire(_) => return Err(mismatch()),
                _ => continue,
            }
            let (_, snapshot_end) = event.storage.ok_or_else(mismatch)?;
            if event.frame != Some(frame.raw_frame)
                || event.storage.map(|(cut, _)| cut) != Some(storage)
                || ordinal
                    .checked_mul(3)
                    .and_then(|offset| offset.checked_add(1))
                    .and_then(|offset| snapshot_end.checked_add(offset))
                    != Some(event.index)
                || event.index >= window.cuts[3].record_index
            {
                return Err(mismatch());
            }
        }
        if bound != declarations.len() || truncated == declarations.is_empty() {
            return Err(mismatch());
        }
        Ok(())
    }

    fn returning(
        &mut self,
        original: &Original<'_, '_, '_>,
        window: Window<'_>,
        tasks: &[ObservedTask],
        task: &ObservedTask,
        failed_at: Option<usize>,
    ) -> Result<Option<(Hold, CallResult)>, ExecutionError> {
        let active = self.top()?;
        let issuer = selected(original, tasks, task.enqueued_by_task_record)?;
        let block = original.body(issuer.function, issuer.block)?;
        let origin = original.admitted.contract().executable.origin_with_work(
            issuer.function,
            issuer.block,
            || original.work(1),
        )?;
        if issuer.kind != Task::Drive
            || issuer.frame != task.frame
            || issuer.function != task.function
            || issuer.block != task.block
            || issuer.statement != task.statement
            || !matches!(block.terminator(), Terminator::Return { .. })
            || issuer.statement != block.statements().len()
            || (origin.span, origin.kind, None)
                != (task.origin_span, task.origin_kind, task.expression_span)
            || issuer.record_index <= active.entry
        {
            return Err(mismatch());
        }
        let [publication] = window.publications else {
            return Err(mismatch());
        };
        let [storage, transition] = window.cuts else {
            return Err(mismatch());
        };
        if !matches!(storage.kind, Cut::Storage(_))
            || transition.kind != Cut::Transition
            || publication.frame != task.frame
            || publication.pending_record <= task.record_index
            || publication.pending_record.checked_add(1) != Some(storage.record_index)
            || publication.storage_cut_record != storage.record_index
            || publication.result_record <= storage.record_index
            || publication.result_record >= transition.record_index
            || publication.succeeded == (failed_at == Some(storage.record_index))
        {
            return Err(mismatch());
        }

        let mut pending = None;
        let mut value_cut = None;
        let mut pushed = None;
        let mut retired = None;
        for event in window.events {
            original.work(1)?;
            if event.executing != Some(task.record_index) {
                // Root delivery follows the Return transition and has no
                // selected task. It cannot retire or publish a callee frame.
                if matches!(event.kind, PhysicalKind::Pop(_)) && event.executing.is_none() {
                    continue;
                }
                return Err(mismatch());
            }
            if event.frame != Some(task.frame) {
                return Err(mismatch());
            }
            match event.kind {
                PhysicalKind::Pending(value) if pending.is_none() && event.storage.is_none() => {
                    pending = Some((event.index, value));
                }
                PhysicalKind::ValueCut(succeeded) if value_cut.is_none() => {
                    let (owner_cut, snapshot_end) = event.storage.ok_or_else(mismatch)?;
                    if owner_cut != storage.record_index
                        || snapshot_end.checked_add(1) != Some(event.index)
                    {
                        return Err(mismatch());
                    }
                    value_cut = Some((event.index, succeeded));
                }
                PhysicalKind::Push(index) if pushed.is_none() => {
                    pushed = Some((event.index, index, event.after));
                }
                PhysicalKind::Retire(function)
                    if retired.is_none() && function == task.function =>
                {
                    retired = Some(event.index);
                }
                PhysicalKind::Pop(_) => {}
                _ => return Err(mismatch()),
            }
        }
        let (pending_at, value) = pending.ok_or_else(mismatch)?;
        if pending_at != publication.pending_record
            || value_cut != Some((publication.result_record, publication.succeeded))
        {
            return Err(mismatch());
        }
        if !publication.succeeded {
            if pushed.is_some()
                || retired.is_some()
                || publication.result_record.checked_add(1) != Some(transition.record_index)
            {
                return Err(mismatch());
            }
            window.verify_depth(original, self.depth, self.depth, None)?;
            return Ok(None);
        }
        // The one Return publication witnesses conversion for this hold.
        // A failed cut above creates neither publication nor retirement.
        let (pushed, index, image) = pushed.ok_or_else(mismatch)?;
        let retired = retired.ok_or_else(mismatch)?;
        if publication.result_record.checked_add(1) != Some(pushed)
            || pushed.checked_add(3) != Some(retired)
            || retired.checked_add(3) != Some(transition.record_index)
            || image != PhysicalImage::Available(value)
            || active.observed.final_depth.is_some()
        {
            return Err(mismatch());
        }
        if let Some(hold) = active.hold {
            let caller =
                self.live[self.depth.checked_sub(2).ok_or_else(mismatch)?].ok_or_else(mismatch)?;
            if caller.observed.raw_frame != hold.caller
                || !(hold.continuation < hold.call
                    && hold.call < hold.invoke
                    && hold.invoke < active.entry
                    && active.entry < publication.pending_record)
            {
                return Err(mismatch());
            }
        }
        let before = self.depth;
        self.depth -= 1;
        self.live[self.depth] = None;
        window.verify_depth(original, before, self.depth, Some(retired))?;
        Ok(active.hold.map(|hold| {
            (
                hold,
                CallResult {
                    call: hold.call,
                    callee: task.frame,
                    returned: task.record_index,
                    published: pushed,
                    index,
                    value,
                    consumed: None,
                },
            )
        }))
    }
}

impl ReturnControls {
    fn check(
        &mut self,
        original: &Original<'_, '_, '_>,
        timeline: Timeline<'_>,
        window: Window<'_>,
        tasks: &[ObservedTask],
        task: &ObservedTask,
    ) -> Result<(), ExecutionError> {
        if timeline.top()?.hold.is_none() || self.crossed && self.tested {
            return Ok(());
        }
        let mut position = None;
        for (index, event) in window.events.iter().enumerate() {
            original.work(1)?;
            if matches!(event.kind, PhysicalKind::Retire(_)) {
                position = Some(index);
                break;
            }
        }
        let Some(position) = position else {
            // A failing Return cut has no retirement to perturb.
            return Ok(());
        };
        // A checked nonroot Return has Pop, Pending, ValueCut, Push and
        // Retire rows. The sixth cell retains a duplicate in the control.
        let len = window.events.len();
        if len != 5 || position != len - 1 {
            return Err(mismatch());
        }
        let retirement = window.events[position];
        let mut changed = [retirement; 6];
        original.work(len)?;
        changed[..len].copy_from_slice(window.events);
        let rejects = |events: &[PhysicalEvent]| {
            let altered = Window {
                cuts: window.cuts,
                events,
                publications: window.publications,
                end: window.end,
            };
            let mut probe = timeline;
            if probe.returning(original, altered, tasks, task, None).err() != Some(mismatch()) {
                return Err(mismatch());
            }
            Ok(())
        };
        if !self.tested {
            // This work window is already checked in its unmodified order.
            original.work(len)?;
            changed[position..len].rotate_left(1);
            rejects(&changed[..len - 1])?;
            original.work(len)?;
            changed[..len].copy_from_slice(window.events);
            changed[position].index = retirement.index.checked_add(1).ok_or_else(mismatch)?;
            rejects(&changed[..len])?;
            changed[position] = retirement;
            // Retire is last in a successful nonroot Return's checked window.
            rejects(&changed)?;
            self.tested = true;
        }
        if let Some((function, earlier)) = self.prior {
            if function == task.function && !self.crossed {
                changed[position].frame = Some(earlier);
                rejects(&changed[..len])?;
                self.crossed = true;
            }
        }
        self.prior = Some((task.function, task.frame));
        Ok(())
    }
}

fn validate(
    original: &Original<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    births: &[ObservedActivation],
    results: &[CallResult],
    trap: Option<i128>,
    (controls, reject): (bool, bool),
) -> Result<(), ExecutionError> {
    let mut cuts = evidence.projection.cuts;
    let mut publications = evidence.projection.publications;
    let mut events = evidence.physical;
    let tasks = evidence.projection.tasks;
    let failed_at = terminal.failed_cut.map(|cut| cut.record_index);
    let final_record = terminal.final_cut.record_index;
    let Some((first, tail)) = cuts.split_first() else {
        return Err(mismatch());
    };
    if first.kind != Cut::Start || first.frame_count != 0 {
        return Err(mismatch());
    }
    cuts = tail;
    let last_task = tasks.last().map(|task| task.record_index);
    if last_task.is_some_and(|last| last >= final_record) {
        return Err(mismatch());
    }
    let mut timeline = Timeline {
        births,
        next_frame: 0,
        live: [None; 2],
        depth: 0,
        capacity: 0,
    };
    let mut result_custody = ResultCustody {
        remaining: results,
        live: [None; 2],
        prior: None,
    };
    let mut return_controls = ReturnControls::default();
    let mut active = None::<held_values::Active<'_>>;
    let mut window_until = |end| -> Result<Window<'_>, ExecutionError> {
        Ok(Window {
            cuts: take_window(original, &mut cuts, end, |cut| cut.record_index)?,
            events: take_window(original, &mut events, end, |event| event.index)?,
            publications: take_window(original, &mut publications, end, |row| row.pending_record)?,
            end,
        })
    };
    let start = window_until(tasks.first().map_or(final_record, |task| task.record_index))?;
    timeline.enter(
        original,
        start,
        original.admitted.contract().entry(),
        None,
        failed_at,
    )?;
    for (position, task) in tasks.iter().enumerate() {
        original.work(1)?;
        let before = timeline.top()?;
        if before.observed.raw_frame != task.frame
            || before.observed.function != task.function
            || before.observed.parent_frame != task.parent_frame
        {
            return Err(mismatch());
        }
        let window = window_until(
            tasks
                .get(position + 1)
                .map_or(final_record, |next| next.record_index),
        )?;
        result_custody.observe(original, window, task, controls)?;
        let closed = if let Some(held) = &mut active {
            held.advance(
                original,
                task,
                window,
                terminal,
                trap,
                (controls && task.frame <= 2, reject),
            )?
        } else {
            false
        };
        match task.kind {
            Task::Invoke { function, .. } => {
                let hold = expected_hold(original, &tasks[..position], evidence.enqueues, task)?;
                timeline.enter(original, window, function, Some(hold), failed_at)?;
                if timeline.depth == 2 {
                    if active.is_some() {
                        return Err(mismatch());
                    }
                    active = Some(held_values::Active::enter(
                        original,
                        timeline.top()?,
                        window,
                        position.checked_sub(1).and_then(|index| tasks.get(index)),
                        evidence.physical,
                    )?);
                }
            }
            Task::Return => {
                let before_return = timeline;
                if let Some((hold, expected)) =
                    timeline.returning(original, window, &tasks[..position], task, failed_at)?
                {
                    if !closed || active.take().is_none() {
                        return Err(mismatch());
                    }
                    result_custody.convert(original, hold, expected, controls)?;
                } else if closed {
                    return Err(mismatch());
                }
                if controls {
                    return_controls.check(
                        original,
                        before_return,
                        window,
                        &tasks[..position],
                        task,
                    )?;
                }
            }
            _ => {
                window.no_frame_events(original)?;
                window.verify_depth(original, timeline.depth, timeline.depth, None)?;
            }
        }
    }
    let [last] = cuts else {
        return Err(mismatch());
    };
    if last.kind != Cut::Final
        || last.record_index != final_record
        || !timeline.births.is_empty()
        || !events.is_empty()
        || !publications.is_empty()
        || last.frame_count != timeline.depth
    {
        return Err(mismatch());
    }
    if let Some(held) = active {
        held.stop(original, terminal, controls)?;
    } else if timeline.depth > 1 {
        return Err(mismatch());
    }
    result_custody.finish(original, terminal, controls)?;
    if terminal.primary_tag == 2 {
        return if timeline.depth == 0 && !last.terminal && failed_at.is_none() {
            Ok(())
        } else {
            Err(mismatch())
        };
    }
    if !last.terminal || !matches!(terminal.primary_tag, 3..=7) {
        return Err(mismatch());
    }
    if terminal
        .final_frame
        .map(|frame| (frame.raw_frame, frame.function, frame.parent_frame))
        != timeline.top().ok().map(|frame| {
            (
                frame.observed.raw_frame,
                frame.observed.function,
                frame.observed.parent_frame,
            )
        })
    {
        return Err(mismatch());
    }
    // An abnormal prefix retains all live interpreter frames. Walking
    // innermost first identifies exactly the holds the FA7-R1 terminal
    // suffix must abandon. No Return or converted generation is invented.
    let terminal_boundary = failed_at.unwrap_or(final_record);
    for level in (0..timeline.depth).rev() {
        original.work(1)?;
        let frame = timeline.live[level].take().ok_or_else(mismatch)?;
        if frame.observed.final_depth != Some(level + 1) || frame.entry >= terminal_boundary {
            return Err(mismatch());
        }
        match frame.hold {
            Some(hold) if level != 0 => {
                let caller = timeline.live[level - 1].ok_or_else(mismatch)?;
                if hold.caller != caller.observed.raw_frame
                    || !(hold.continuation < hold.call
                        && hold.call < hold.invoke
                        && hold.invoke < frame.entry)
                {
                    return Err(mismatch());
                }
            }
            None if level == 0 => {}
            _ => return Err(mismatch()),
        }
    }
    Ok(())
}

fn corruption_controls(
    original: &Original<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    budget: &mut ProjectionBudget,
    births: &[ObservedActivation],
    results: &[CallResult],
    trap: Option<i128>,
) -> Result<(), ExecutionError> {
    if births.len() > 1 {
        let mut changed = budget.buffer(births.len())?;
        original.work(births.len())?;
        changed.extend_from_slice(births);
        // Same census and callee, but no original caller for this activation.
        changed[1].parent_frame = None;
        if validate(
            original,
            evidence,
            terminal,
            &changed,
            results,
            trap,
            (false, false),
        ) != Err(mismatch())
        {
            return Err(mismatch());
        }
        original.work(births.len())?;
        if let Some(index) = births
            .iter()
            .rposition(|frame| frame.final_depth == Some(2))
        {
            original.work(births.len())?;
            changed.copy_from_slice(births);
            // Abandoning a still-live callee cannot witness a successful Return.
            changed[index].final_depth = None;
            if validate(
                original,
                evidence,
                terminal,
                &changed,
                results,
                trap,
                (false, false),
            ) != Err(mismatch())
            {
                return Err(mismatch());
            }
            // Preserve the observed terminal chain and the real earlier
            // conversion. The abandoned callee cannot contribute a result.
            if let [converted] = results {
                budget.charge((0, std::mem::size_of::<[CallResult; 2]>()))?;
                original.work(2)?;
                let fabricated = CallResult {
                    callee: births[index].raw_frame,
                    ..*converted
                };
                if validate(
                    original,
                    evidence,
                    terminal,
                    births,
                    &[*converted, fabricated],
                    trap,
                    (false, false),
                ) != Err(mismatch())
                {
                    return Err(mismatch());
                }
            }
        }
    }
    Ok(())
}

/// The caller first checks exact local queue and value custody. This pass
/// ties those transitions to independently selected original call sites,
/// exact actual activation ancestry and the corresponding Return phase.
pub(super) fn check(
    original: &Original<'_, '_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    budget: &mut ProjectionBudget,
    results: &[CallResult],
    mode: (bool, bool),
) -> Result<(), ExecutionError> {
    if !std::ptr::eq(original.admitted.contract(), bound.contract()) {
        return Err(mismatch());
    }
    let maximum = maximum_calls(original.admitted.contract().entry())? + 1;
    let activations = bound
        .project_activations(maximum, budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(activations.resources())?;
    budget.charge((
        0,
        2 * std::mem::size_of::<Timeline<'_>>()
            + 2 * std::mem::size_of::<Window<'_>>()
            + std::mem::size_of::<ResultCustody<'_>>()
            + 2 * std::mem::size_of::<held_values::Active<'_>>()
            + hold_binary::SCRATCH_BYTES
            + hold_record::SCRATCH_BYTES
            + hold_return::SCRATCH_BYTES
            + std::mem::size_of::<ReturnControls>()
            + std::mem::size_of::<[PhysicalEvent; 6]>(),
    ))?;
    // Terminal projection already cross-checks the raw trap record against
    // the same Session primary. The bounded Binary checker derives its own
    // mathematical value from the exact original operands.
    let trap = if terminal.primary_tag == 3 && original.admitted.contract().entry() == FunctionId(3)
    {
        let ObservedPrimary::RangeTrap(error) = bound.observed_primary().map_err(|_| mismatch())?
        else {
            return Err(mismatch());
        };
        let ErrorKind::RangeTrap { computed, .. } = error.kind else {
            return Err(mismatch());
        };
        Some(computed)
    } else {
        None
    };
    validate(
        original,
        evidence,
        terminal,
        activations.rows(),
        results,
        trap,
        mode,
    )?;
    if mode.0 {
        corruption_controls(
            original,
            evidence,
            terminal,
            budget,
            activations.rows(),
            results,
            trap,
        )?;
    }
    Ok(())
}

// EV2 exact nonroot activation census bounds all permitted stopped prefixes.
pub(super) fn maximum_calls(root: FunctionId) -> Result<usize, ExecutionError> {
    match root {
        FunctionId(2) => Ok(65),
        FunctionId(3) => Ok(2),
        FunctionId(4) => Ok(0),
        FunctionId(6) => Ok(1),
        _ => Err(mismatch()),
    }
}
