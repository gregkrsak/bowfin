//! First-use binding chronology over an independently checked interpreter prefix.
//!
//! These relations end at the binding boundary (or first stop). They describe
//! initializer hold, converted result, and LOCAL occupancy in that fragment.
//! They do not supply a whole-root graph or a physical carrier row history.

use super::{
    interference_graph::{self, Change, Generation, Key},
    interference_sites::key,
    operand_custody::CallResult,
    ObservedCut, ObservedCutKind as Cut, ObservedTask, ObservedTaskKind as Task, ObservedTerminal,
    Original, PhysicalEvidence, PhysicalImage as Image, PhysicalKind as Physical, ProjectionBudget,
    Role, ROOT, TRAP,
};
use crate::{
    execution::{
        machine::conformance::n1::{PhysicalEvent, PhysicalValue},
        ExecutionError,
    },
    hir::{ExprKind, ExprType, FunctionId, LocalId, Place},
    lexer::Span,
    mir::{BasicBlockId, Statement, Terminator},
};

#[path = "interpreter_fa10/row_controls.rs"]
mod row_controls;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 FA10 first-use binding chronology")
}

fn require(valid: bool) -> Result<(), ExecutionError> {
    if valid {
        Ok(())
    } else {
        Err(invalid())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transfer {
    Copy,
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Site {
    root: FunctionId,
    block: BasicBlockId,
    statement: usize,
    local: LocalId,
    ty: ExprType,
    let_key: Key,
    call_key: Key,
    expression: usize,
    call_span: Span,
    callee: FunctionId,
    arguments: usize,
    transfer: Transfer,
}

fn sites(original: &Original<'_, '_, '_>) -> Result<[Option<Site>; 2], ExecutionError> {
    let contract = original.admitted.contract();
    let root = contract.entry();
    require(root == ROOT || root == TRAP)?;
    let definition = contract
        .executable
        .function_with_work(root, || original.work(1))?;
    let mut record = None;
    let mut scalar = None;
    for &site in contract.sites() {
        original.work(1)?;
        if site.function != root || site.role != Role::Statement {
            continue;
        }
        let body = original.body(root, site.block)?;
        let Some(Statement::Let {
            local, initializer, ..
        }) = body.statements().get(site.statement)
        else {
            continue;
        };
        let ExprKind::Call {
            function,
            arguments,
        } = &initializer.kind
        else {
            return Err(invalid());
        };
        let (target, transfer) = match initializer.ty {
            ExprType::Record(_)
                if site.block == definition.entry()
                    && site.statement == 0
                    && *function == FunctionId(0)
                    && arguments.is_empty() =>
            {
                (&mut record, Transfer::Move)
            }
            ExprType::Range(_)
                if root == ROOT
                    && site.block != definition.entry()
                    && *function == FunctionId(1)
                    && arguments.len() == 1 =>
            {
                (&mut scalar, Transfer::Copy)
            }
            _ => return Err(invalid()),
        };
        let local_definition = contract
            .executable
            .program
            .locals()
            .get(local.0)
            .ok_or_else(invalid)?;
        require(
            local_definition.id == *local
                && local_definition.function == root
                && ExprType::from(local_definition.ty) == initializer.ty,
        )?;
        let expression = original.expression_ordinal(initializer)?;
        let call = original.ordinal(expression)?;
        require(
            call.function == root
                && call.block == site.block
                && call.statement == site.statement
                && call.role == Role::Expression,
        )?;
        require(
            target
                .replace(Site {
                    root,
                    block: site.block,
                    statement: site.statement,
                    local: *local,
                    ty: initializer.ty,
                    let_key: key(original.site(site, 1)?, 0),
                    call_key: key(original.site(call, 1)?, 0),
                    expression,
                    call_span: initializer.span,
                    callee: *function,
                    arguments: arguments.len(),
                    transfer,
                })
                .is_none(),
        )?;
    }
    require(record.is_some() && scalar.is_some() == (root == ROOT))?;
    Ok([record, scalar])
}

impl Site {
    fn drive(self, task: &ObservedTask) -> bool {
        task.function == self.root
            && task.block == self.block
            && task.statement == self.statement
            && task.kind == Task::Drive
    }

    fn commit(self, task: &ObservedTask) -> bool {
        task.function == self.root
            && task.block == self.block
            && self.statement.checked_add(1) == Some(task.statement)
            && task.kind
                == (Task::Commit {
                    frame: task.frame,
                    place: Place::Local(self.local),
                    field: None,
                })
    }

    fn accepts(self, value: PhysicalValue) -> bool {
        match (self.ty, value) {
            (ExprType::Range(want), PhysicalValue::Range(got, _)) => want == got,
            (ExprType::Record(want), PhysicalValue::State(got, ..)) => want == got,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Binding {
    request: u64,
    attempt: u64,
    site: Site,
    drive: usize,
    lookup: usize,
    invoke: usize,
    commit: usize,
    cut: usize,
    result: CallResult,
    hold: Generation,
    converted: Generation,
    destination: Generation,
    passed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Publication {
    request: u64,
    attempt: u64,
    root: FunctionId,
    frame: u64,
    local: LocalId,
    owner: Key,
    drive: usize,
    lookup: usize,
    invoke: usize,
    commit: usize,
    index: usize,
    converted_at: usize,
    passed: bool,
}

impl Binding {
    fn publication(self) -> Publication {
        Publication {
            request: self.request,
            attempt: self.attempt,
            root: self.site.root,
            frame: self.destination.frame,
            local: self.site.local,
            owner: self.site.let_key,
            drive: self.drive,
            lookup: self.lookup,
            invoke: self.invoke,
            commit: self.commit,
            index: self.cut,
            converted_at: self.converted.selected,
            passed: self.passed,
        }
    }
}

/// One Move event carries both terminal and publication effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    PublicationCut(Publication),
    Reserve(Generation),
    Copy {
        source: CallResult,
        dest: Generation,
    },
    Move {
        source: CallResult,
        dest: Generation,
        available: bool,
        transferred: bool,
    },
    Vacate(CallResult),
    PriorVacancy(Generation),
    PublishAgain(Generation),
}

fn proposed(binding: Binding) -> ([Event; 4], usize) {
    let (transfer, len) = match binding.site.transfer {
        Transfer::Copy => (
            Event::Copy {
                source: binding.result,
                dest: binding.destination,
            },
            4,
        ),
        Transfer::Move => (
            Event::Move {
                source: binding.result,
                dest: binding.destination,
                available: true,
                transferred: true,
            },
            3,
        ),
    };
    (
        [
            Event::PublicationCut(binding.publication()),
            Event::Reserve(binding.destination),
            transfer,
            Event::Vacate(binding.result),
        ],
        if binding.passed { len } else { 1 },
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Retained(Generation),
    Bound {
        destination: Generation,
        ended: Generation,
    },
}

fn validate(binding: Binding, events: &[Event]) -> Result<Outcome, ExecutionError> {
    let [Event::PublicationCut(cut), rest @ ..] = events else {
        return Err(invalid());
    };
    require(
        *cut == binding.publication()
            && binding.drive < binding.lookup
            && binding.lookup < binding.result.call
            && binding.result.call < binding.invoke
            && binding.invoke < binding.result.returned
            && binding.result.returned < binding.result.published
            && binding.result.published < binding.commit
            && binding.commit < binding.cut
            && binding.hold.site == binding.converted.site
            && binding.hold.site != binding.destination.site,
    )?;
    if !binding.passed {
        require(rest.is_empty())?;
        return Ok(Outcome::Retained(binding.converted));
    }
    let (dest, source) = match (binding.site.transfer, rest) {
        (
            Transfer::Copy,
            [Event::Reserve(reserve), Event::Copy { source, dest }, Event::Vacate(vacancy)],
        ) => {
            require(reserve == dest && source == vacancy)?;
            (dest, source)
        }
        (
            Transfer::Move,
            [Event::Reserve(reserve), Event::Move {
                source,
                dest,
                available: true,
                transferred: true,
            }],
        ) => {
            require(reserve == dest)?;
            (dest, source)
        }
        _ => return Err(invalid()),
    };
    require(*dest == binding.destination && *source == binding.result)?;
    Ok(Outcome::Bound {
        destination: *dest,
        ended: binding.converted,
    })
}

fn controls(original: &Original<'_, '_, '_>, binding: Binding) -> Result<(), ExecutionError> {
    let (correct, len) = proposed(binding);
    let reject = |rows: &[Event]| require(validate(binding, rows) == Err(invalid()));
    original.work(100)?;
    reject(&correct[1..len])?;
    reject(&correct[..len - 1])?;
    // Missing reserve, reserve before publication, unrelated event interposed,
    // duplicate reserve, transfer before reserve, and restored prior state.
    let mut bad = correct;
    bad.rotate_left(1);
    reject(&bad[..len])?;
    for (a, b) in [(0, 1), (1, 2), (0, 2)] {
        bad = correct;
        bad.swap(a, b);
        reject(&bad[..len])?;
    }
    bad = correct;
    bad[1] = bad[2];
    reject(&bad[..len])?;
    bad[1] = Event::PriorVacancy(binding.destination);
    reject(&bad[..len])?;
    bad = correct;
    bad[2] = bad[1];
    reject(&bad[..len])?;
    bad = correct;
    bad[2] = Event::PublishAgain(binding.destination);
    reject(&bad[..len])?;
    for wrong in [
        Binding {
            request: binding.request ^ 1,
            ..binding
        },
        Binding {
            attempt: binding.attempt ^ 1,
            ..binding
        },
        Binding {
            cut: binding.lookup,
            ..binding
        },
        Binding {
            commit: binding.drive,
            ..binding
        },
        Binding {
            invoke: binding.result.call,
            ..binding
        },
        Binding {
            converted: binding.hold,
            ..binding
        },
        Binding {
            site: Site {
                root: FunctionId(binding.site.root.0 ^ 1),
                ..binding.site
            },
            ..binding
        },
        Binding {
            site: Site {
                local: LocalId(binding.site.local.0 ^ 1),
                ..binding.site
            },
            ..binding
        },
    ] {
        bad = correct;
        bad[0] = Event::PublicationCut(wrong.publication());
        reject(&bad[..len])?;
    }
    for destination in [
        Generation {
            frame: binding.destination.frame ^ 1,
            ..binding.destination
        },
        Generation {
            selected: binding.lookup,
            ..binding.destination
        },
        Generation {
            incarnation: binding.destination.incarnation ^ 1,
            ..binding.destination
        },
        binding.converted,
    ] {
        bad = correct;
        bad[1] = Event::Reserve(destination);
        reject(&bad[..len])?;
    }
    bad = correct;
    bad[2] = wrong_source(binding, correct[2]);
    reject(&bad[..len])?;
    match binding.site.transfer {
        Transfer::Copy => {
            bad = correct;
            bad.swap(2, 3);
            reject(&bad)?;
            bad[2] = Event::Move {
                source: binding.result,
                dest: binding.destination,
                available: true,
                transferred: true,
            };
            reject(&bad)?;
        }
        Transfer::Move => {
            // The unused fourth event is an expressly invalid post-Move vacancy.
            reject(&correct)?;
            for (available, transferred) in [(true, false), (false, true), (false, false)] {
                bad = correct;
                bad[2] = Event::Move {
                    source: binding.result,
                    dest: binding.destination,
                    available,
                    transferred,
                };
                reject(&bad[..len])?;
                bad[3] = Event::Move {
                    source: binding.result,
                    dest: binding.destination,
                    available: !available,
                    transferred: !transferred,
                };
                reject(&bad)?;
            }
        }
    }

    // Isolated publication-denial model. This does not alter the fixed limits
    // of the captured execution or claim a separately reachable denial.
    let denied = Binding {
        passed: false,
        ..binding
    };
    let (stopped, stop_len) = proposed(denied);
    require(validate(denied, &stopped[..stop_len])? == Outcome::Retained(binding.converted))?;
    require(validate(denied, &stopped[..len]) == Err(invalid()))
}

fn wrong_source(binding: Binding, event: Event) -> Event {
    let source = CallResult {
        published: binding.result.returned,
        ..binding.result
    };
    match event {
        Event::Copy { dest, .. } => Event::Copy { source, dest },
        Event::Move {
            dest,
            available,
            transferred,
            ..
        } => Event::Move {
            source,
            dest,
            available,
            transferred,
        },
        _ => event,
    }
}

#[derive(Clone, Copy)]
struct Window<'a> {
    task: &'a ObservedTask,
    cuts: &'a [ObservedCut],
    physical: &'a [PhysicalEvent],
}

impl Window<'_> {
    fn lookup(
        self,
        original: &Original<'_, '_, '_>,
        site: Site,
    ) -> Result<Option<usize>, ExecutionError> {
        let place = Place::Local(site.local);
        let first = self
            .cuts
            .iter()
            .find(|cut| matches!(cut.kind, Cut::Storage(_)));
        let mut events = self
            .physical
            .iter()
            .filter(|row| row.executing == Some(self.task.record_index));
        let allocate = events.next();
        let reset = events.next();
        require(events.next().is_none())?;
        let Some(first) = first else {
            require(allocate.is_none() && reset.is_none())?;
            return Ok(None);
        };
        require(first.kind == Cut::Storage(original.admitted.contract().schedule().machine[3]))?;
        if !passed(first)? {
            require(allocate.is_none() && reset.is_none())?;
            return Ok(None);
        }
        let (Some(allocate), Some(reset)) = (allocate, reset) else {
            return Err(invalid());
        };
        let (cut, end) = allocate.storage.ok_or_else(invalid)?;
        require(
            cut == first.record_index
                && allocate.kind == Physical::Allocate(place)
                && allocate.frame == Some(self.task.frame)
                && allocate.before == Image::Absent
                && allocate.after == Image::Uninitialized
                && end.checked_add(1) == Some(allocate.index)
                && reset.kind == Physical::Reinitialize(place)
                && reset.frame == Some(self.task.frame)
                && reset.storage == allocate.storage
                && reset.before == Image::Uninitialized
                && reset.after == Image::Uninitialized
                && end.checked_add(4) == Some(reset.index),
        )?;
        Ok(Some(first.record_index))
    }
}

fn passed(cut: &ObservedCut) -> Result<bool, ExecutionError> {
    let Cut::Storage(delta) = cut.kind else {
        return Err(invalid());
    };
    Ok(cut.actual_storage.checked_add(delta).ok_or_else(invalid)? <= cut.limits.working_storage)
}

#[derive(Clone, Copy)]
struct Activation {
    eval: usize,
    invoke: usize,
    hold: Generation,
}

#[derive(Clone, Copy)]
struct Source {
    active: Activation,
    result: CallResult,
    converted: Generation,
}

struct Trace {
    drive: Option<usize>,
    lookup: Option<usize>,
    eval: Option<usize>,
    invoke: Option<usize>,
    hold: Option<Activation>,
    source: Option<Source>,
    binding: Option<Binding>,
}

impl Trace {
    fn new() -> Self {
        Self {
            drive: None,
            lookup: None,
            eval: None,
            invoke: None,
            hold: None,
            source: None,
            binding: None,
        }
    }
}

fn bind(
    original: &Original<'_, '_, '_>,
    site: Site,
    trace: &Trace,
    window: Window<'_>,
    denied: Option<usize>,
) -> Result<Binding, ExecutionError> {
    let source = trace.source.ok_or_else(invalid)?;
    let task = window.task;
    let drive = trace.drive.ok_or_else(invalid)?;
    let lookup = trace.lookup.ok_or_else(invalid)?;
    require(task.enqueued_by_task_record == Some(drive) && task.frame == source.converted.frame)?;
    let [cut, transition] = window.cuts else {
        return Err(invalid());
    };
    let bytes = match site.transfer {
        Transfer::Copy => 0,
        Transfer::Move => original.admitted.contract().schedule().machine[5]
            .checked_mul(2)
            .ok_or_else(invalid)?,
    };
    require(cut.kind == Cut::Storage(bytes) && transition.kind == Cut::Transition)?;
    let admitted = passed(cut)?;
    require(admitted == (denied != Some(cut.record_index)))?;
    let mut physical = window
        .physical
        .iter()
        .filter(|row| row.executing == Some(task.record_index));
    let pop = physical.next().ok_or_else(invalid)?;
    require(
        pop.kind == Physical::Pop(source.result.index)
            && pop.frame == Some(task.frame)
            && pop.before == Image::Available(source.result.value)
            && pop.after == Image::Absent
            && pop.index < cut.record_index
            && source.result.consumed == Some((task.record_index, pop.index)),
    )?;
    if admitted {
        let publication = physical.next().ok_or_else(invalid)?;
        require(
            publication.kind == Physical::PublishSlot(Place::Local(site.local))
                && publication.frame == Some(task.frame)
                && publication.before == Image::Uninitialized
                && publication.after == Image::Available(source.result.value)
                && publication.storage.is_some_and(|(start, end)| {
                    start == cut.record_index && end.checked_add(1) == Some(publication.index)
                }),
        )?;
    }
    require(physical.next().is_none())?;
    let attempt = original.admitted.attempt();
    Ok(Binding {
        request: attempt.request_identity(),
        attempt: attempt.identity(),
        site,
        drive,
        lookup,
        invoke: source.active.invoke,
        commit: task.record_index,
        cut: cut.record_index,
        result: source.result,
        hold: source.active.hold,
        converted: source.converted,
        destination: Generation {
            site: site.let_key,
            frame: task.frame,
            selected: task.record_index,
            incarnation: 1,
        },
        passed: admitted,
    })
}

fn trace(
    original: &Original<'_, '_, '_>,
    site: Site,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    results: &[CallResult],
) -> Result<Trace, ExecutionError> {
    let mut trace = Trace::new();
    let mut cuts = evidence.projection.cuts;
    let mut physical = evidence.physical;
    let tasks = evidence.projection.tasks;
    let denied = terminal.failed_cut.map(|cut| cut.record_index);
    for (index, task) in tasks.iter().enumerate() {
        original.work(1)?;
        let end = tasks
            .get(index + 1)
            .map_or(terminal.final_cut.record_index, |row| row.record_index);
        // Startup cuts have no selected owner and cannot belong to the first
        // Drive. Predecessor and successor selections bound each task window.
        let startup = cuts
            .iter()
            .take_while(|cut| cut.record_index < task.record_index)
            .count();
        original.work(startup)?;
        cuts = &cuts[startup..];
        let (cut_window, next) =
            cuts.split_at(cuts.iter().take_while(|cut| cut.record_index < end).count());
        cuts = next;
        let (events, next) =
            physical.split_at(physical.iter().take_while(|row| row.index < end).count());
        physical = next;
        original.work(cut_window.len() + events.len() + 2)?;
        let window = Window {
            task,
            cuts: cut_window,
            physical: events,
        };
        if site.drive(task) {
            require(
                trace.drive.is_none()
                    && task.parent_frame.is_none()
                    && key(original.drive(task, 1)?, 0) == site.let_key,
            )?;
            trace.drive = Some(task.record_index);
            trace.lookup = window.lookup(original, site)?;
            continue;
        }
        let Some(drive) = trace.drive else {
            continue;
        };
        match task.kind {
            Task::Eval { expression, .. } if expression == site.expression => {
                require(
                    task.function == site.root
                        && task.parent_frame.is_none()
                        && task.enqueued_by_task_record == Some(drive)
                        && trace.lookup.is_some()
                        && trace.eval.replace(task.record_index).is_none(),
                )?;
            }
            Task::Invoke {
                function,
                arguments,
                callsite,
            } if function == site.callee && callsite == site.call_span => {
                let eval = trace.eval.ok_or_else(invalid)?;
                require(
                    task.function == site.root
                        && task.parent_frame.is_none()
                        && task.enqueued_by_task_record == Some(eval)
                        && arguments as usize == site.arguments
                        && trace.invoke.replace(task.record_index).is_none(),
                )?;
                if cut_window
                    .last()
                    .is_some_and(|cut| cut.kind == Cut::Transition && cut.frame_count == 2)
                {
                    trace.hold = Some(Activation {
                        eval,
                        invoke: task.record_index,
                        hold: Generation {
                            site: site.call_key,
                            frame: task.frame,
                            selected: task.record_index,
                            incarnation: 0,
                        },
                    });
                }
            }
            Task::Return if task.function == site.callee => {
                let active = trace.hold.ok_or_else(invalid)?;
                let body = original.body(task.function, task.block)?;
                let Terminator::Return { value } = body.terminator() else {
                    return Err(invalid());
                };
                require(value.ty == site.ty && task.parent_frame == Some(active.hold.frame))?;
                original.work(results.len())?;
                let mut matches = results
                    .iter()
                    .filter(|result| result.returned == task.record_index);
                if let Some(&result) = matches.next() {
                    require(
                        matches.next().is_none()
                            && result.call == active.eval
                            && result.callee == task.frame
                            && result.returned < result.published
                            && result.published < end
                            && site.accepts(result.value),
                    )?;
                    let converted = Generation {
                        site: site.call_key,
                        frame: active.hold.frame,
                        selected: result.returned,
                        incarnation: 1,
                    };
                    require(
                        trace
                            .source
                            .replace(Source {
                                active,
                                result,
                                converted,
                            })
                            .is_none(),
                    )?;
                    trace.hold = None;
                } else {
                    require(denied.is_some_and(|at| task.record_index < at && at < end))?;
                }
            }
            _ if site.commit(task) => {
                trace.binding = Some(bind(original, site, &trace, window, denied)?);
                // Only the first exact occurrence participates. Later instances
                // of the same original scalar Let are covered by FA8 and FA9.
                break;
            }
            _ => (),
        }
    }
    Ok(trace)
}

fn check_stop(
    site: Site,
    trace: &Trace,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
) -> Result<(), ExecutionError> {
    let Some(failed) = terminal.failed_cut else {
        return require(trace.binding.is_some_and(|binding| binding.passed));
    };
    match (site.transfer, failed.kind) {
        (Transfer::Move, Cut::Depth) if failed.limits.call_depth == 1 => require(
            trace.lookup.is_some()
                && trace.eval.is_some()
                && trace
                    .invoke
                    .is_some_and(|invoke| invoke < failed.record_index)
                && failed.frame_count == 1
                && trace.hold.is_none()
                && trace.source.is_none()
                && trace.binding.is_none(),
        ),
        (Transfer::Copy, Cut::Fuel) if failed.limits.steps == 14 => require(
            trace.lookup.is_some()
                && trace.eval.is_some_and(|eval| eval < failed.record_index)
                && failed.expression == Some(site.call_span)
                && failed.fuel_observed == 14
                && trace.invoke.is_none()
                && trace.hold.is_none()
                && trace.source.is_none()
                && trace.binding.is_none(),
        ),
        _ => Ok(()),
    }
}

fn check_bound_changes(
    original: &Original<'_, '_, '_>,
    binding: Binding,
    changes: &[Change],
) -> Result<(), ExecutionError> {
    original.work(changes.len())?;
    let [Change::Begin(hold), Change::Convert(from, result), Change::Begin(local), Change::End(source)] =
        changes
    else {
        return Err(invalid());
    };
    require(
        *hold == binding.hold
            && *from == *hold
            && *result == binding.converted
            && *local == binding.destination
            && *source == *result,
    )
}

fn relation(
    original: &Original<'_, '_, '_>,
    budget: &mut ProjectionBudget,
    site: Site,
    trace: Trace,
    retained_record: Option<Generation>,
    (probe, fault): (bool, bool),
) -> Result<Option<Generation>, ExecutionError> {
    let mut changes = budget.buffer(4)?;
    let mut stopped = None;
    let binding = trace.binding;
    if let Some(source) = trace.source {
        changes.extend([
            Change::Begin(source.active.hold),
            Change::Convert(source.active.hold, source.converted),
        ]);
        stopped = Some(source.converted);
    } else if let Some(active) = trace.hold {
        changes.extend([Change::Begin(active.hold), Change::End(active.hold)]);
    }
    if let Some(binding) = binding {
        let (mut events, len) = proposed(binding);
        if fault && binding.passed {
            validate(binding, &events[..len])?;
            events[2] = wrong_source(binding, events[2]);
            if validate(binding, &events[..len]) == Err(invalid()) {
                return Err(ExecutionError::integrity(
                    "N1 FA10 first-use source substitution",
                ));
            }
            return Err(ExecutionError::integrity(
                "N1 FA10 accepted the substituted first-use source",
            ));
        }
        let outcome = validate(binding, &events[..len])?;
        if probe && binding.passed {
            controls(original, binding)?;
        }
        match outcome {
            Outcome::Retained(source) => require(stopped == Some(source))?,
            Outcome::Bound { destination, ended } => {
                require(stopped == Some(ended))?;
                changes.extend([Change::Begin(destination), Change::End(ended)]);
                check_bound_changes(original, binding, &changes)?;
                if probe {
                    // Static edges alone cannot distinguish the predecessor
                    // hold from its conversion: both share one static site.
                    let false_overlap = [
                        Change::Begin(binding.hold),
                        Change::Begin(destination),
                        Change::Convert(binding.hold, ended),
                        Change::End(ended),
                    ];
                    budget.charge((0, std::mem::size_of_val(&false_overlap)))?;
                    require(
                        check_bound_changes(original, binding, &false_overlap) == Err(invalid()),
                    )?;
                }
                stopped = Some(destination);
            }
        }
    }
    let graph = interference_graph::check(original, budget, &changes, stopped.as_slice(), probe)?;
    let complete = binding.is_some_and(|binding| binding.passed);
    let expected = if complete {
        (2, 1, 3, 2)
    } else if trace.source.is_some() {
        (1, 0, 2, 1)
    } else if trace.hold.is_some() {
        (1, 0, 1, 1)
    } else {
        (0, 0, 0, 0)
    };
    require(graph.summary() == expected)?;
    if complete && probe {
        row_controls::check(original, &graph, [site.call_key, site.let_key], budget)?;
    }
    if let Some(record) = retained_record {
        require(
            site.transfer == Transfer::Copy
                && record.site != site.let_key
                && record.site != site.call_key
                && trace.drive.map_or(true, |drive| record.selected < drive)
                && stopped.map_or(true, |current| record.frame == current.frame),
        )?;
        let mut joint = budget.buffer(5)?;
        joint.push(Change::Begin(record));
        joint.extend(changes.iter().copied());
        let pending = [record, stopped.unwrap_or(record)];
        let count = 1 + usize::from(stopped.is_some());
        let joint_graph =
            interference_graph::check(original, budget, &joint, &pending[..count], probe)?;
        let (sites, edges, intervals, peak) = expected;
        require(joint_graph.summary() == (sites + 1, edges + sites, intervals + 1, peak + 1))?;
    }
    Ok(if complete { stopped } else { None })
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    budget: &mut ProjectionBudget,
    results: &[CallResult],
    (probe, fault): (bool, bool),
) -> Result<(), ExecutionError> {
    budget.charge((
        0,
        std::mem::size_of::<Trace>() + std::mem::size_of::<[Event; 10]>(),
    ))?;
    let mut retained_record = None;
    for site in sites(original)?.into_iter().flatten() {
        let trace = trace(original, site, evidence, terminal, results)?;
        check_stop(site, &trace, terminal)?;
        let inject = fault && (site.transfer == Transfer::Copy || site.root == TRAP);
        let published = relation(
            original,
            budget,
            site,
            trace,
            retained_record,
            (probe, inject),
        )?;
        if site.transfer == Transfer::Move {
            retained_record = published;
        }
    }
    if fault {
        return Err(ExecutionError::integrity(
            "N1 FA10 control missed the first-use binding",
        ));
    }
    Ok(())
}
