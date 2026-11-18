//! Reused scalar-Copy Let chronology over one validated interpreter prefix.
//!
//! The fragment contains only reused locals, their initializer holds, and
//! converted initializer results. The first scalar Let and the initial
//! record-Move Let need their own templates before whole-root coloring.

use super::{
    interference_graph::{self, Change, Generation, Key},
    interference_sites::key,
    operand_custody::CallResult,
    ObservedCut, ObservedCutKind as Cut, ObservedTask, ObservedTaskKind as Task, ObservedTerminal,
    Original, PhysicalEvidence, PhysicalImage as Image, PhysicalKind as Physical, ProjectionBudget,
    Role, ROOT,
};
use crate::{
    execution::{
        machine::conformance::n1::{PhysicalEvent, PhysicalValue},
        ExecutionError,
    },
    hir::{ExprKind, ExprType, FunctionId, LocalId, Place, RangeTypeId},
    mir::{BasicBlockId, Statement, Terminator},
};

const OCCURRENCES: usize = 64;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 FA9 reused scalar binding chronology")
}

fn require(condition: bool) -> Result<(), ExecutionError> {
    if condition {
        Ok(())
    } else {
        Err(invalid())
    }
}

struct BindingSite {
    block: BasicBlockId,
    statement: usize,
    local: LocalId,
    ty: RangeTypeId,
    binding: Key,
    call: Key,
    expression: usize,
    callee: FunctionId,
}

impl BindingSite {
    fn derive(original: &Original<'_, '_, '_>) -> Result<Self, ExecutionError> {
        let contract = original.admitted.contract();
        let mut found = None;
        for &site in contract.sites() {
            original.work(1)?;
            if site.function != ROOT || site.role != Role::Statement {
                continue;
            }
            let body = original.body(ROOT, site.block)?;
            let Some(Statement::Let {
                initializer, local, ..
            }) = body.statements().get(site.statement)
            else {
                continue;
            };
            let ExprType::Range(ty) = initializer.ty else {
                continue;
            };
            let ExprKind::Call {
                function,
                arguments,
            } = &initializer.kind
            else {
                return Err(invalid());
            };
            require(arguments.len() == 1 && *function != ROOT)?;
            let expression = original.expression_ordinal(initializer)?;
            let call_site = original.ordinal(expression)?;
            require(
                call_site.function == ROOT
                    && call_site.block == site.block
                    && call_site.statement == site.statement
                    && call_site.role == Role::Expression,
            )?;
            require(
                found
                    .replace(Self {
                        block: site.block,
                        statement: site.statement,
                        local: *local,
                        ty,
                        binding: key(original.site(site, 0)?, 0),
                        call: key(original.site(call_site, 0)?, 0),
                        expression,
                        callee: *function,
                    })
                    .is_none(),
            )?;
        }
        found.ok_or_else(invalid)
    }

    fn drive(&self, task: &ObservedTask) -> bool {
        task.kind == Task::Drive
            && task.function == ROOT
            && task.block == self.block
            && task.statement == self.statement
    }

    fn commit(&self, task: &ObservedTask) -> bool {
        task.function == ROOT
            && task.block == self.block
            && self.statement.checked_add(1) == Some(task.statement)
            && task.kind
                == (Task::Commit {
                    frame: task.frame,
                    place: Place::Local(self.local),
                    field: None,
                })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Local {
    generation: Generation,
    value: PhysicalValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Publication {
    request: u64,
    attempt: u64,
    root: FunctionId,
    local: LocalId,
    occurrence: usize,
    drive: usize,
    lookup: usize,
    vacancy: usize,
    previous: Local,
    destination: Local,
    result: CallResult,
    cut: usize,
    passed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    BindingCut(Publication),
    ReserveLocal(Local),
    Copy(CallResult, Local),
    VacateSource(CallResult),
    // Fault controls describe prohibited extra semantic events.
    RestoreOld(Local),
    PublishAgain(Local),
}

fn events(binding: Publication) -> [Event; 4] {
    let destination = binding.destination;
    let source = binding.result;
    [
        Event::BindingCut(binding),
        Event::ReserveLocal(destination),
        Event::Copy(source, destination),
        Event::VacateSource(source),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BindingOutcome {
    Retained(CallResult),
    Published { local: Local, vacated: CallResult },
}

// The local subject and the actual CallResult identity are separate. Array
// position denotes semantic order, not the raw index of a physical event.
fn check_events(expected: Publication, events: &[Event]) -> Result<BindingOutcome, ExecutionError> {
    let [Event::BindingCut(cut), suffix @ ..] = events else {
        return Err(invalid());
    };
    require(*cut == expected)?;
    if !expected.passed {
        require(suffix.is_empty())?;
        return Ok(BindingOutcome::Retained(expected.result));
    }
    match suffix {
        [Event::ReserveLocal(local), Event::Copy(source, target), Event::VacateSource(vacancy)] => {
            require(
                *local == expected.destination
                    && *target == *local
                    && *source == expected.result
                    && *vacancy == *source
                    && expected.previous.generation.site == local.generation.site
                    && expected.previous.generation.selected < expected.drive
                    && expected.lookup < expected.vacancy
                    && expected.vacancy < source.call
                    && source.call < source.returned
                    && source.returned < source.published
                    && source.published < local.generation.selected
                    && local.generation.selected < expected.cut,
            )?;
            Ok(BindingOutcome::Published {
                local: *local,
                vacated: *vacancy,
            })
        }
        _ => Err(invalid()),
    }
}

fn controls(original: &Original<'_, '_, '_>, binding: Publication) -> Result<(), ExecutionError> {
    let good = events(binding);
    original.work(52)?;
    let reject = |expected, rows: &[Event]| require(check_events(expected, rows) == Err(invalid()));
    check_events(binding, &good)?;
    reject(binding, &good[..3])?;
    reject(binding, &good[1..])?;
    reject(binding, &[good[0], good[2], good[3]])?;
    reject(binding, &[good[0], good[1], good[1], good[2], good[3]])?;
    reject(binding, &[good[1], good[0], good[2], good[3]])?;
    reject(binding, &[good[0], good[2], good[1], good[3]])?;
    reject(binding, &[good[0], good[3], good[1], good[2]])?;
    reject(binding, &[good[0], good[1], good[2], good[3], good[1]])?;
    reject(
        binding,
        &[
            good[0],
            Event::RestoreOld(binding.previous),
            good[1],
            good[2],
            good[3],
        ],
    )?;
    reject(
        binding,
        &[
            good[0],
            good[1],
            good[2],
            Event::PublishAgain(binding.destination),
            good[3],
        ],
    )?;
    let mut wrong = good;
    wrong[0] = Event::BindingCut(Publication {
        attempt: binding.attempt ^ 1,
        ..binding
    });
    reject(binding, &wrong)?;
    wrong[0] = Event::BindingCut(Publication {
        cut: binding.cut - 1,
        ..binding
    });
    reject(binding, &wrong)?;
    wrong[0] = Event::BindingCut(Publication {
        occurrence: binding.occurrence - 1,
        ..binding
    });
    reject(binding, &wrong)?;
    wrong[0] = Event::BindingCut(Publication {
        local: LocalId(binding.local.0 ^ 1),
        ..binding
    });
    reject(binding, &wrong)?;
    wrong[0] = good[0];
    wrong[1] = Event::ReserveLocal(binding.previous);
    reject(binding, &wrong)?;
    let mut crossed = binding.destination;
    crossed.generation.frame ^= 1;
    wrong[1] = Event::ReserveLocal(crossed);
    reject(binding, &wrong)?;
    crossed = binding.destination;
    crossed.generation.site.operation ^= 1;
    wrong[1] = Event::ReserveLocal(crossed);
    reject(binding, &wrong)?;
    wrong[1] = good[1];
    wrong[2] = Event::Copy(
        CallResult {
            published: binding.result.published - 1,
            ..binding.result
        },
        binding.destination,
    );
    reject(binding, &wrong)?;

    // Isolated model control. In the admitted scalar prefix this cut
    // requests zero bytes, so a new fixed-limit denial is not manufactured.
    let denied = Publication {
        passed: false,
        ..binding
    };
    require(
        check_events(denied, &[Event::BindingCut(denied)])?
            == BindingOutcome::Retained(binding.result),
    )?;
    reject(denied, &events(denied))?;
    reject(denied, &[])?;
    Ok(())
}

#[derive(Clone, Copy)]
struct Pending {
    occurrence: usize,
    drive: usize,
    frame: u64,
    previous: Option<Local>,
    lookup: Option<(usize, usize)>,
    eval: Option<usize>,
    hold: Option<Generation>,
    source: Option<(CallResult, Generation)>,
}

impl Pending {
    fn reused(&self) -> bool {
        self.previous.is_some()
    }
}

#[derive(Clone, Copy)]
struct Prefix {
    current: Option<Pending>,
    local: Option<Local>,
    encountered: usize,
    completed: usize,
    reused: usize,
    retired: bool,
}

fn take_window<'a, T>(
    original: &Original<'_, '_, '_>,
    rows: &mut &'a [T],
    end: usize,
    index: impl Fn(&T) -> usize,
) -> Result<&'a [T], ExecutionError> {
    let len = rows.iter().take_while(|row| index(row) < end).count();
    original.work(len + 1)?;
    let (window, tail) = rows.split_at(len);
    *rows = tail;
    Ok(window)
}

fn begin(
    site: &BindingSite,
    state: &mut Prefix,
    task: &ObservedTask,
    cuts: &[ObservedCut],
    physical: &[PhysicalEvent],
    denied: Option<usize>,
    changes: &mut Vec<Change>,
) -> Result<(), ExecutionError> {
    require(state.current.is_none() && !state.retired && state.encountered < OCCURRENCES)?;
    state.encountered += 1;
    let previous = state.local;
    require(previous.is_none() == (state.encountered == 1))?;
    let mut pending = Pending {
        occurrence: state.encountered,
        drive: task.record_index,
        frame: task.frame,
        previous,
        lookup: None,
        eval: None,
        hold: None,
        source: None,
    };
    let place = Place::Local(site.local);
    let reinit = physical
        .iter()
        .find(|row| row.kind == Physical::Reinitialize(place));
    let lookup = cuts.iter().find(|cut| matches!(cut.kind, Cut::Storage(_)));
    match (lookup, reinit) {
        (Some(lookup), Some(row)) => {
            let (start, end) = row.storage.ok_or_else(invalid)?;
            let before = previous.map_or(Image::Uninitialized, |old| Image::Available(old.value));
            require(
                lookup.record_index == start
                    && denied != Some(start)
                    && row.frame == Some(task.frame)
                    && row.executing == Some(task.record_index)
                    && row.before == before
                    && row.after == Image::Uninitialized,
            )?;
            if let Some(old) = previous {
                require(lookup.kind == Cut::Storage(0) && end.checked_add(1) == Some(row.index))?;
                if pending.occurrence > 2 {
                    changes.push(Change::End(old.generation));
                }
            }
            pending.lookup = Some((start, row.index));
            state.local = None;
        }
        (Some(lookup), None) => require(denied == Some(lookup.record_index))?,
        (None, None) => require(cuts.iter().any(|cut| Some(cut.record_index) == denied))?,
        (None, Some(_)) => return Err(invalid()),
    }
    state.current = Some(pending);
    Ok(())
}

fn publish(
    original: &Original<'_, '_, '_>,
    site: &BindingSite,
    pending: &Pending,
    task: &ObservedTask,
    (cuts, physical): (&[ObservedCut], &[PhysicalEvent]),
    (denied, probe, fault): (Option<usize>, bool, bool),
    changes: &mut Vec<Change>,
) -> Result<Option<Local>, ExecutionError> {
    let (result, source) = pending.source.ok_or_else(invalid)?;
    let (lookup, vacancy) = pending.lookup.ok_or_else(invalid)?;
    let [cut, transition] = cuts else {
        return Err(invalid());
    };
    let place = Place::Local(site.local);
    let [pop, rest @ ..] = physical else {
        return Err(invalid());
    };
    require(
        task.enqueued_by_task_record == Some(pending.drive)
            && task.frame == pending.frame
            && cut.kind == Cut::Storage(0)
            && transition.kind == Cut::Transition
            && pop.kind == Physical::Pop(result.index)
            && pop.index < cut.record_index
            && pop.before == Image::Available(result.value)
            && result.consumed == Some((task.record_index, pop.index)),
    )?;
    let passed = cut.actual_storage <= cut.limits.working_storage;
    require(passed == (denied != Some(cut.record_index)))?;
    let local = Local {
        generation: Generation {
            site: site.binding,
            frame: task.frame,
            selected: task.record_index,
            incarnation: 1,
        },
        value: result.value,
    };
    if passed {
        let [written] = rest else {
            return Err(invalid());
        };
        require(
            written.kind == Physical::PublishSlot(place)
                && written.frame == Some(task.frame)
                && written.executing == Some(task.record_index)
                && written.before == Image::Uninitialized
                && written.after == Image::Available(result.value)
                && written.storage.is_some_and(|(start, end)| {
                    start == cut.record_index && end.checked_add(1) == Some(written.index)
                }),
        )?;
    } else {
        require(rest.is_empty())?;
    }
    if let Some(previous) = pending.previous {
        let attempt = original.admitted.attempt();
        let binding = Publication {
            request: attempt.request_identity(),
            attempt: attempt.identity(),
            root: attempt.root(),
            local: site.local,
            occurrence: pending.occurrence,
            drive: pending.drive,
            lookup,
            vacancy,
            previous,
            destination: local,
            result,
            cut: cut.record_index,
            passed,
        };
        let mut proposed = events(binding);
        if fault && pending.occurrence == 2 {
            // Keep the scalar bits and every earlier physical witness.
            proposed[2] = Event::Copy(
                CallResult {
                    published: result.published - 1,
                    ..result
                },
                local,
            );
        }
        let accepted = check_events(binding, if passed { &proposed } else { &proposed[..1] })?;
        if probe && pending.occurrence == 2 && passed {
            controls(original, binding)?;
        }
        return match accepted {
            BindingOutcome::Published { local, vacated } => {
                // Copy itself makes the LOCAL available. The validated
                // separate vacancy closes the precise converted result.
                require(vacated == result)?;
                changes.extend([Change::Begin(local.generation), Change::End(source)]);
                Ok(Some(local))
            }
            BindingOutcome::Retained(retained) => {
                require(retained == result)?;
                Ok(None)
            }
        };
    }
    Ok(passed.then_some(local))
}

fn returned(
    original: &Original<'_, '_, '_>,
    site: &BindingSite,
    pending: &mut Pending,
    task: &ObservedTask,
    results: &[CallResult],
    changes: &mut Vec<Change>,
) -> Result<(), ExecutionError> {
    let hold = pending.hold.ok_or_else(invalid)?;
    let source = original.body(task.function, task.block)?;
    let Terminator::Return { value } = source.terminator() else {
        return Err(invalid());
    };
    require(value.ty == ExprType::Range(site.ty) && task.parent_frame == Some(pending.frame))?;
    original.work(2 + (usize::BITS - results.len().leading_zeros()) as usize)?;
    let Ok(index) = results.binary_search_by_key(&task.record_index, |row| row.returned) else {
        // The independently checked hold remains live to abandonment when
        // the callee cannot publish. The first-stop guard rejects continuation.
        return Ok(());
    };
    let result = results[index];
    require(
        result.call == pending.eval.ok_or_else(invalid)?
            && result.callee == task.frame
            && result.published > result.returned
            && matches!(result.value, PhysicalValue::Range(ty, _) if ty == site.ty),
    )?;
    let converted = Generation {
        site: site.call,
        frame: pending.frame,
        selected: task.record_index,
        incarnation: 1,
    };
    if pending.reused() {
        changes.push(Change::Convert(hold, converted));
    }
    pending.hold = None;
    require(pending.source.replace((result, converted)).is_none())
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    budget: &mut ProjectionBudget,
    results: &[CallResult],
    (probe, fault): (bool, bool),
) -> Result<(), ExecutionError> {
    let site = BindingSite::derive(original)?;
    let mut changes = budget.buffer(5 * OCCURRENCES)?;
    budget.charge((
        0,
        2 * std::mem::size_of::<Prefix>() + std::mem::size_of::<[Event; 10]>(),
    ))?;
    let mut state = Prefix {
        current: None,
        local: None,
        encountered: 0,
        completed: 0,
        reused: 0,
        retired: false,
    };
    let mut cuts = evidence.projection.cuts;
    let mut physical = evidence.physical;
    let tasks = evidence.projection.tasks;
    let denied = terminal.failed_cut.map(|cut| cut.record_index);
    for (index, task) in tasks.iter().enumerate() {
        original.work(1)?;
        let end = tasks
            .get(index + 1)
            .map_or(terminal.final_cut.record_index, |row| row.record_index);
        let window = take_window(original, &mut cuts, end, |row| row.record_index)?;
        let events = take_window(original, &mut physical, end, |row| row.index)?;
        require(changes.capacity().saturating_sub(changes.len()) >= 5)?;
        if site.drive(task) {
            require(key(original.drive(task, 0)?, 0) == site.binding)?;
            if probe && state.encountered == 1 {
                // Isolated failed lookup on the exact second Let. A real
                // fixed-limit zero-byte lookup cannot newly exceed the cap.
                let lookup = *window
                    .iter()
                    .find(|cut| cut.kind == Cut::Storage(0))
                    .ok_or_else(invalid)?;
                let mut model = state;
                let prior_len = changes.len();
                begin(
                    &site,
                    &mut model,
                    task,
                    &[lookup],
                    &[],
                    Some(lookup.record_index),
                    &mut changes,
                )?;
                let pending = model.current.ok_or_else(invalid)?;
                require(
                    pending.previous == state.local
                        && model.local == state.local
                        && pending.lookup.is_none()
                        && changes.len() == prior_len,
                )?;
            }
            begin(
                &site,
                &mut state,
                task,
                window,
                events,
                denied,
                &mut changes,
            )?;
            continue;
        }
        if let Some(pending) = &mut state.current {
            match task.kind {
                Task::Eval { expression, .. } if expression == site.expression => {
                    require(
                        task.frame == pending.frame
                            && task.enqueued_by_task_record == Some(pending.drive)
                            && pending.lookup.is_some()
                            && pending.eval.replace(task.record_index).is_none(),
                    )?;
                }
                Task::Invoke {
                    function,
                    arguments: 1,
                    ..
                } if function == site.callee => {
                    require(
                        task.frame == pending.frame
                            && pending.eval.is_some()
                            && task.enqueued_by_task_record == pending.eval,
                    )?;
                    if window
                        .last()
                        .is_some_and(|cut| cut.kind == Cut::Transition && cut.frame_count == 2)
                    {
                        let hold = Generation {
                            site: site.call,
                            frame: pending.frame,
                            selected: task.record_index,
                            incarnation: 0,
                        };
                        require(pending.hold.replace(hold).is_none())?;
                        if pending.reused() {
                            changes.push(Change::Begin(hold));
                        }
                    }
                }
                Task::Return if task.function == site.callee => {
                    returned(original, &site, pending, task, results, &mut changes)?;
                }
                _ if site.commit(task) => {
                    let local = publish(
                        original,
                        &site,
                        pending,
                        task,
                        (window, events),
                        (denied, probe, fault),
                        &mut changes,
                    )?;
                    if let Some(local) = local {
                        state.reused += usize::from(pending.reused());
                        state.completed += 1;
                        state.local = Some(local);
                        state.current = None;
                    }
                }
                _ => (),
            }
        }
        if task.function == ROOT
            && task.kind == Task::Return
            && events.iter().any(|row| row.kind == Physical::Retire(ROOT))
        {
            require(state.current.is_none() && state.completed == OCCURRENCES)?;
            changes.push(Change::End(
                state.local.take().ok_or_else(invalid)?.generation,
            ));
            state.retired = true;
        }
    }
    if terminal.primary_tag == 2 {
        require(
            state.retired
                && state.encountered == OCCURRENCES
                && state.completed == OCCURRENCES
                && state.reused == OCCURRENCES - 1,
        )?;
    } else {
        require(!state.retired && state.completed <= state.encountered)?;
    }
    if let Some(failed) = terminal.failed_cut {
        if matches!(failed.kind, Cut::Fuel) && matches!(failed.limits.steps, 37 | 38) {
            let pending = state.current.as_ref().ok_or_else(invalid)?;
            require(pending.occurrence == 2 && state.completed == 1 && state.reused == 0)?;
            match failed.limits.steps {
                37 => require(
                    state.local == pending.previous
                        && pending.lookup.is_none()
                        && pending.eval.is_none()
                        && tasks.last().is_some_and(|last| {
                            site.drive(last) && pending.drive == last.record_index
                        })
                        && failed.origin
                            == original
                                .drive(tasks.last().ok_or_else(invalid)?, 0)?
                                .origin
                                .span,
                )?,
                38 => require(
                    state.local.is_none()
                        && pending.previous.is_some()
                        && pending.lookup.is_some()
                        && pending.eval == Some(tasks.last().ok_or_else(invalid)?.record_index)
                        && pending.hold.is_none()
                        && pending.source.is_none(),
                )?,
                _ => unreachable!(),
            }
        }
    }

    require(
        physical.is_empty()
            && matches!(cuts, [cut] if cut.kind == Cut::Final && cut.record_index == terminal.final_cut.record_index),
    )?;
    let mut retained = None;
    if let Some(pending) = state.current.filter(Pending::reused) {
        if let Some(hold) = pending.hold {
            // The prior checked hold model authenticates abnormal abandonment.
            require(terminal.primary_tag != 2 && pending.source.is_none())?;
            changes.push(Change::End(hold));
        }
        retained = pending.source.map(|(_, converted)| converted);
    }
    require(retained.is_none() || state.local.is_none())?;
    let local = state
        .local
        .filter(|_| state.completed >= 2)
        .map(|local| local.generation);
    let retained = retained.or(local);
    let relation =
        interference_graph::check(original, budget, &changes, retained.as_slice(), probe)?;
    if fault {
        return Err(ExecutionError::integrity(
            "N1 FA9 control missed the replacement binding",
        ));
    }
    if terminal.primary_tag == 2 {
        // Scoped census only. Other roots and the rest of compute's sites
        // cannot claim a row assignment from this one proven edge.
        require(relation.summary() == (2, 1, 3 * (OCCURRENCES - 1), 2))?;
    }
    Ok(())
}
