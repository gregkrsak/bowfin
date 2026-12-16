//! Original-source local, parameter, and hold lifetimes for compute and trap.

use super::interference_graph::{Change, Generation, Key};
use super::interference_sites::key;
use super::invocation::{push, retain, TimedChange};
use super::operand_custody::CallResult;
use super::{
    ObservedCut, ObservedCutKind as Cut, ObservedTask, ObservedTaskKind as Task, ObservedTerminal,
    Original, PhysicalEvidence, PhysicalImage as Image, PhysicalKind as Event, ProjectionBudget,
    Source,
};
use crate::execution::machine::conformance::n1::{PhysicalEvent, PhysicalValue};
use crate::execution::ExecutionError;
use crate::hir::{ExprKind, ExprType, FunctionId, LocalId, ParameterId, Place};
use crate::mir::{Statement, Terminator};

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 invocation slot and hold lifetimes")
}

fn require(condition: bool) -> Result<(), ExecutionError> {
    if condition {
        Ok(())
    } else {
        Err(invalid())
    }
}

#[derive(Clone, Copy)]
struct LocalSite {
    local: LocalId,
    ty: ExprType,
    key: Key,
}

#[derive(Clone, Copy)]
struct Live {
    generation: Generation,
    value: PhysicalValue,
}

#[derive(Clone, Copy)]
enum Slot {
    Absent,
    Uninitialized,
    Live(Live),
    PendingMove(Live, usize),
    Transferred,
}

#[derive(Clone, Copy)]
struct Hold {
    generation: Generation,
    call: usize,
    function: FunctionId,
    callee: u64,
}

struct State {
    local_sites: [Option<LocalSite>; 2],
    locals: [Slot; 2],
    parameter: Option<(ParameterId, Live)>,
    hold: Option<Hold>,
}

fn selected<'a>(
    original: &Original<'_, '_, '_>,
    tasks: &'a [ObservedTask],
    at: usize,
) -> Result<&'a ObservedTask, ExecutionError> {
    original.work(2 + (usize::BITS - tasks.len().leading_zeros()) as usize)?;
    let index = tasks
        .binary_search_by_key(&at, |task| task.record_index)
        .map_err(|_| invalid())?;
    Ok(&tasks[index])
}

fn call_site(
    original: &Original<'_, '_, '_>,
    task: &ObservedTask,
) -> Result<(Key, FunctionId, usize), ExecutionError> {
    let Task::Eval { expression, .. } = task.kind else {
        return Err(invalid());
    };
    let source = original.expression(expression)?;
    let site = original.ordinal(expression)?;
    let ExprKind::Call {
        function,
        arguments,
    } = &source.kind
    else {
        return Err(invalid());
    };
    require(task.function == site.function && task.block == site.block)?;
    Ok((key(original.site(site, 0)?, 0), *function, arguments.len()))
}

pub(super) fn converted(
    original: &Original<'_, '_, '_>,
    tasks: &[ObservedTask],
    result: &CallResult,
) -> Result<Generation, ExecutionError> {
    let call = selected(original, tasks, result.call)?;
    let returned = selected(original, tasks, result.returned)?;
    let (site, function, _) = call_site(original, call)?;
    require(
        returned.kind == Task::Return
            && returned.function == function
            && returned.frame == result.callee
            && returned.parent_frame == Some(call.frame)
            && result.call < result.returned
            && result.returned < result.published,
    )?;
    Ok(Generation {
        site,
        frame: call.frame,
        selected: returned.record_index,
        incarnation: 1,
    })
}

fn local_site(
    original: &Original<'_, '_, '_>,
    task: &ObservedTask,
) -> Result<LocalSite, ExecutionError> {
    require(task.kind == Task::Drive && task.parent_frame.is_none())?;
    let owner = original.drive(task, 0)?;
    let Source::Site(site) = owner.source else {
        return Err(invalid());
    };
    let body = original.body(site.function, site.block)?;
    let Some(Statement::Let {
        local, initializer, ..
    }) = body.statements().get(site.statement)
    else {
        return Err(invalid());
    };
    Ok(LocalSite {
        local: *local,
        ty: initializer.ty,
        key: key(owner, 0),
    })
}

struct Window<'a> {
    task: &'a ObservedTask,
    cuts: &'a [ObservedCut],
    events: &'a [PhysicalEvent],
}

impl Window<'_> {
    fn storage(&self, event: &PhysicalEvent, width: usize) -> Result<&ObservedCut, ExecutionError> {
        let (owner, end) = event.storage.ok_or_else(invalid)?;
        let cut = self
            .cuts
            .iter()
            .find(|cut| cut.record_index == owner)
            .ok_or_else(invalid)?;
        require(
            end.checked_add(width) == Some(event.index)
                && passed(cut)?
                && event.frame == Some(self.task.frame),
        )?;
        Ok(cut)
    }

    fn find(
        &self,
        original: &Original<'_, '_, '_>,
        accepts: impl Fn(Event) -> bool,
    ) -> Result<Option<&PhysicalEvent>, ExecutionError> {
        let mut result = None;
        for row in self.events {
            original.work(1)?;
            if row.executing == Some(self.task.record_index) && accepts(row.kind) {
                require(result.replace(row).is_none())?;
            }
        }
        Ok(result)
    }
}

fn passed(cut: &ObservedCut) -> Result<bool, ExecutionError> {
    let Cut::Storage(delta) = cut.kind else {
        return Err(invalid());
    };
    Ok(cut.actual_storage.checked_add(delta).ok_or_else(invalid)? <= cut.limits.working_storage)
}

impl State {
    fn new(original: &Original<'_, '_, '_>) -> Result<Self, ExecutionError> {
        let mut state = Self {
            local_sites: [None; 2],
            locals: [Slot::Absent; 2],
            parameter: None,
            hold: None,
        };
        let contract = original.admitted.contract();
        let mut count = 0;
        for &site in contract.sites() {
            original.work(1)?;
            if site.role != super::Role::Statement {
                continue;
            }
            let body = original.body(site.function, site.block)?;
            if let Some(Statement::Let {
                local, initializer, ..
            }) = body.statements().get(site.statement)
            {
                require(site.function == contract.entry())?;
                let owner = original.site(site, 0)?;
                *state.local_sites.get_mut(count).ok_or_else(invalid)? = Some(LocalSite {
                    local: *local,
                    ty: initializer.ty,
                    key: key(owner, 0),
                });
                count += 1;
            }
        }
        let expected = match contract.entry() {
            FunctionId(2) => 2,
            FunctionId(3) => 1,
            _ => return Err(invalid()),
        };
        require(count == expected)?;
        Ok(state)
    }

    fn local(&mut self, id: LocalId) -> Result<(LocalSite, &mut Slot), ExecutionError> {
        self.local_sites
            .iter()
            .flatten()
            .zip(&mut self.locals)
            .find(|(site, _)| site.local == id)
            .map(|(site, slot)| (*site, slot))
            .ok_or_else(invalid)
    }

    fn enter(
        &mut self,
        original: &Original<'_, '_, '_>,
        window: &Window<'_>,
        (tasks, next): (&[ObservedTask], Option<&ObservedTask>),
        (function, count): (FunctionId, u64),
        changes: &mut Vec<TimedChange>,
    ) -> Result<(), ExecutionError> {
        let task = window.task;
        require(self.hold.is_none() && self.parameter.is_none() && task.parent_frame.is_none())?;
        let call = selected(
            original,
            tasks,
            task.enqueued_by_task_record.ok_or_else(invalid)?,
        )?;
        let (site, target, arguments) = call_site(original, call)?;
        require(
            call.record_index < task.record_index
                && call.frame == task.frame
                && target == function
                && u64::try_from(arguments).ok() == Some(count),
        )?;
        let bind = window.find(original, |kind| matches!(kind, Event::BindParameter(..)))?;
        if !window
            .cuts
            .last()
            .is_some_and(|cut| cut.kind == Cut::Transition && cut.frame_count == 2)
        {
            return require(bind.is_none());
        }
        let [fuel, depth, storage, ..] = window.cuts else {
            return Err(invalid());
        };
        let next = next.ok_or_else(invalid)?;
        require(
            fuel.kind == Cut::Fuel
                && depth.kind == Cut::Depth
                && passed(storage)?
                && next.kind == Task::Drive
                && next.function == function
                && next.parent_frame == Some(task.frame),
        )?;
        let generation = Generation {
            site,
            frame: call.frame,
            selected: task.record_index,
            incarnation: 0,
        };
        self.hold = Some(Hold {
            generation,
            call: call.record_index,
            function,
            callee: next.frame,
        });
        // The accepted entry and authenticated callee selection establish the
        // hold before any callee-owned value, including the bound parameter.
        push(changes, storage.record_index, 10, Change::Begin(generation))?;
        match (count, bind) {
            (0, None) => Ok(()),
            (1, Some(bound)) => {
                let Event::BindParameter(parameter, _) = bound.kind else {
                    return Err(invalid());
                };
                let definition = original
                    .admitted
                    .contract()
                    .executable
                    .program
                    .functions()
                    .get(function.0)
                    .and_then(|declaration| declaration.as_ordinary())
                    .ok_or_else(invalid)?;
                let Image::Available(value) = bound.after else {
                    return Err(invalid());
                };
                require(
                    definition.id == function
                        && definition.parameters == [parameter]
                        && bound.before == Image::Absent
                        && bound.frame == Some(next.frame)
                        && bound
                            .storage
                            .is_some_and(|(at, _)| at == storage.record_index)
                        && bound.index < next.record_index,
                )?;
                let parameter_generation = Generation {
                    site: key(original.entry(function, 0)?, 0),
                    frame: next.frame,
                    selected: task.record_index,
                    incarnation: 1,
                };
                self.parameter = Some((
                    parameter,
                    Live {
                        generation: parameter_generation,
                        value,
                    },
                ));
                push(
                    changes,
                    bound.index,
                    10,
                    Change::Begin(parameter_generation),
                )
            }
            _ => Err(invalid()),
        }
    }

    fn retire(
        &mut self,
        original: &Original<'_, '_, '_>,
        window: &Window<'_>,
        (tasks, results): (&[ObservedTask], &mut &[CallResult]),
        event: &PhysicalEvent,
        changes: &mut Vec<TimedChange>,
    ) -> Result<(), ExecutionError> {
        let task = window.task;
        let Event::Retire(function) = event.kind else {
            return Err(invalid());
        };
        require(
            task.kind == Task::Return
                && task.function == function
                && event.frame == Some(task.frame)
                && matches!(
                    original.body(function, task.block)?.terminator(),
                    Terminator::Return { .. }
                ),
        )?;
        if let Some(caller) = task.parent_frame {
            let hold = self.hold.take().ok_or_else(invalid)?;
            let (result, remaining) = results.split_first().ok_or_else(invalid)?;
            let publication = window
                .find(original, |kind| matches!(kind, Event::Push(_)))?
                .ok_or_else(invalid)?;
            let generation = converted(original, tasks, result)?;
            require(
                hold.call == result.call
                    && hold.function == function
                    && hold.callee == task.frame
                    && result.returned == task.record_index
                    && publication.index == result.published
                    && publication.index < event.index
                    && publication.kind == Event::Push(result.index)
                    && publication.after == Image::Available(result.value)
                    && generation.frame == caller
                    && generation.site == hold.generation.site,
            )?;
            *results = remaining;
            push(
                changes,
                publication.index,
                10,
                Change::Convert(hold.generation, generation),
            )?;
            if let Some((_, parameter)) = self.parameter.take() {
                require(parameter.generation.frame == task.frame)?;
                push(changes, event.index, 20, Change::End(parameter.generation))?;
            }
        } else {
            require(self.hold.is_none() && self.parameter.is_none())?;
            for (position, slot) in self.locals.iter_mut().enumerate() {
                if let Slot::Live(local) = *slot {
                    require(local.generation.frame == task.frame)?;
                    push(
                        changes,
                        event.index,
                        20 + position as u8,
                        Change::End(local.generation),
                    )?;
                    *slot = Slot::Absent;
                }
                require(matches!(slot, Slot::Absent | Slot::Transferred))?;
            }
        }
        Ok(())
    }

    fn use_local(
        &mut self,
        original: &Original<'_, '_, '_>,
        window: &Window<'_>,
        tasks: &[ObservedTask],
        id: LocalId,
        event: &PhysicalEvent,
        changes: &mut Vec<TimedChange>,
    ) -> Result<(), ExecutionError> {
        let task = window.task;
        let (site, slot) = self.local(id)?;
        require(event.frame == Some(task.frame) && task.parent_frame.is_none())?;
        match event.kind {
            Event::Allocate(_) => {
                let declared = local_site(original, task)?;
                require(
                    declared.local == id
                        && declared.key == site.key
                        && matches!(slot, Slot::Absent)
                        && (event.before, event.after) == (Image::Absent, Image::Uninitialized),
                )?;
                window.storage(event, 1)?;
                *slot = Slot::Uninitialized;
            }
            Event::Reinitialize(_) => {
                let declared = local_site(original, task)?;
                require(
                    declared.local == id
                        && declared.key == site.key
                        && event.after == Image::Uninitialized,
                )?;
                match *slot {
                    Slot::Uninitialized => {
                        require(event.before == Image::Uninitialized)?;
                        window.storage(event, 4)?;
                    }
                    Slot::Live(previous) => {
                        let cut = window.storage(event, 1)?;
                        require(
                            matches!(site.ty, ExprType::Range(_))
                                && previous.generation.frame == task.frame
                                && cut.kind == Cut::Storage(0)
                                && event.before == Image::Available(previous.value),
                        )?;
                        push(
                            changes,
                            cut.record_index,
                            20,
                            Change::End(previous.generation),
                        )?;
                    }
                    _ => return Err(invalid()),
                }
                *slot = Slot::Uninitialized;
            }
            Event::PublishSlot(_) => {
                let drive = selected(
                    original,
                    tasks,
                    task.enqueued_by_task_record.ok_or_else(invalid)?,
                )?;
                let declared = local_site(original, drive)?;
                let Image::Available(value) = event.after else {
                    return Err(invalid());
                };
                require(
                    declared.local == id
                        && declared.key == site.key
                        && drive.frame == task.frame
                        && matches!(task.kind, Task::Commit { frame, place: Place::Local(local), field: None }
                            if frame == task.frame && local == id)
                        && matches!(slot, Slot::Uninitialized)
                        && event.before == Image::Uninitialized,
                )?;
                let cut = window.storage(event, 1)?;
                let generation = Generation {
                    site: site.key,
                    frame: task.frame,
                    selected: task.record_index,
                    incarnation: 1,
                };
                // FA9/FA10 reserve immediately follows the accepted cut, then
                // the transfer supplies availability. A denied cut has no
                // PublishSlot witness and leaves this generation absent.
                push(changes, cut.record_index, 10, Change::Begin(generation))?;
                *slot = Slot::Live(Live { generation, value });
            }
            Event::Move(_) => {
                let Slot::Live(previous) = *slot else {
                    return Err(invalid());
                };
                let Task::Eval { expression, .. } = task.kind else {
                    return Err(invalid());
                };
                let original_value = original.expression(expression)?;
                let cut = window.storage(event, 1)?;
                require(
                    original_value.ty == site.ty
                        && matches!(site.ty, ExprType::Record(_))
                        && matches!(original_value.kind, ExprKind::Local(local) if local == id)
                        && cut.kind == Cut::Storage(0)
                        && event.before == Image::Available(previous.value)
                        && event.after == Image::Vacant,
                )?;
                let publication = window.find(original, |kind| matches!(kind, Event::Push(_)))?;
                if let Some(publication) = publication {
                    let publication_cut = window.storage(publication, 2)?;
                    require(
                        event.index < publication_cut.record_index
                            && publication.after == Image::Available(previous.value),
                    )?;
                    // CRR-01: lookup, operand publication, and root Return
                    // publication are distinct. The physical Move into the
                    // pending operand is only a custody change. The semantic
                    // source ends with the successful operand transfer.
                    push(
                        changes,
                        publication.index,
                        20,
                        Change::End(previous.generation),
                    )?;
                    *slot = Slot::Transferred;
                } else {
                    let denied = window
                        .find(original, |kind| kind == Event::ValueCut(false))?
                        .ok_or_else(invalid)?;
                    let (cut, snapshot_end) = denied.storage.ok_or_else(invalid)?;
                    require(
                        event.index < cut
                            && snapshot_end.checked_add(1) == Some(denied.index)
                            && window.cuts.iter().any(|observed| {
                                observed.record_index == cut
                                    && matches!(observed.kind, Cut::Storage(_))
                            }),
                    )?;
                    *slot = Slot::PendingMove(previous, cut);
                }
            }
            Event::Read(_) | Event::ReadField(..) | Event::WriteField(..) => {
                let Slot::Live(live) = slot else {
                    return Err(invalid());
                };
                require(
                    live.generation.frame == task.frame
                        && event.before == Image::Available(live.value),
                )?;
                if matches!(event.kind, Event::WriteField(..)) {
                    let Image::Available(value) = event.after else {
                        return Err(invalid());
                    };
                    live.value = value;
                }
            }
            _ => return Err(invalid()),
        }
        Ok(())
    }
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
        std::mem::size_of::<State>() + std::mem::size_of::<Window<'_>>(),
    ))?;
    let mut state = State::new(original)?;
    let mut raw = evidence.physical;
    let mut cuts = evidence.projection.cuts;
    let tasks = evidence.projection.tasks;
    let terminal_at = terminal.final_cut.record_index;
    for (position, task) in tasks.iter().enumerate() {
        original.work(1)?;
        let startup = cuts.partition_point(|cut| cut.record_index < task.record_index);
        original.work(startup + 1)?;
        cuts = &cuts[startup..];
        let next = tasks.get(position + 1);
        let until = next.map_or(terminal_at, |next| next.record_index);
        let cut_end = cuts
            .iter()
            .take_while(|cut| cut.record_index < until)
            .count();
        let event_end = raw.iter().take_while(|event| event.index < until).count();
        original.work(cut_end + event_end + 2)?;
        let window = Window {
            task,
            cuts: &cuts[..cut_end],
            events: &raw[..event_end],
        };
        cuts = &cuts[cut_end..];
        raw = &raw[event_end..];
        if let Task::Invoke {
            function,
            arguments,
            ..
        } = task.kind
        {
            state.enter(
                original,
                &window,
                (tasks, next),
                (function, arguments),
                changes,
            )?;
        }
        for event in window.events {
            original.work(1)?;
            if event.executing.is_none() && matches!(event.kind, Event::Pop(_)) {
                continue;
            }
            require(event.executing == Some(task.record_index))?;
            match event.kind {
                Event::Allocate(Place::Local(id))
                | Event::Read(Place::Local(id))
                | Event::Move(Place::Local(id))
                | Event::PublishSlot(Place::Local(id))
                | Event::WriteField(Place::Local(id), _)
                | Event::Reinitialize(Place::Local(id))
                | Event::ReadField(Place::Local(id), _) => {
                    state.use_local(original, &window, tasks, id, event, changes)?;
                }
                Event::Read(Place::Parameter(id)) => {
                    let (expected, live) = state.parameter.ok_or_else(invalid)?;
                    require(
                        id == expected
                            && event.frame == Some(live.generation.frame)
                            && task.frame == live.generation.frame
                            && event.before == Image::Available(live.value)
                            && event.before == event.after,
                    )?;
                }
                Event::Retire(_) => {
                    state.retire(original, &window, (tasks, &mut results), event, changes)?
                }
                _ => (),
            }
        }
    }
    require(raw.is_empty() && results.is_empty())?;
    let failed = terminal.primary_tag != 2;
    if let Some(hold) = state.hold {
        require(
            failed
                && terminal.final_frame.is_some_and(|frame| {
                    frame.raw_frame == hold.callee
                        && frame.function == hold.function
                        && frame.parent_frame == Some(hold.generation.frame)
                }),
        )?;
        // End the hold at the proved abnormal leave without any simulated
        // row write. Earlier live-set reconstruction still includes it.
        push(changes, terminal_at, 30, Change::End(hold.generation))?;
    }
    if let Some((_, parameter)) = state.parameter {
        require(failed && state.hold.is_some())?;
        retain(retained, parameter.generation)?;
    }
    for slot in state.locals {
        match slot {
            Slot::PendingMove(local, denied) => {
                require(
                    terminal
                        .failed_cut
                        .is_some_and(|cut| cut.record_index == denied),
                )?;
                retain(retained, local.generation)?;
            }
            Slot::Live(local) => {
                require(failed)?;
                retain(retained, local.generation)?;
            }
            Slot::Uninitialized => require(failed)?,
            Slot::Absent | Slot::Transferred => (),
        }
    }
    Ok(())
}
