//! Source-bound custody of the interpreter’s root record local.

use super::{Original, PhysicalEvidence, ProjectionBudget};
use crate::execution::machine::conformance::n1::{
    FinalSlotValue, ObservedCut, ObservedCutKind, ObservedFinalSlot, ObservedTask,
    ObservedTaskKind, ObservedTerminal, PhysicalEvent, PhysicalImage as Image,
    PhysicalKind as Event, PhysicalValue as Value, SyntheticBoundCapture,
};
use crate::execution::ExecutionError;
use crate::hir::{ExprKind, ExprType, FieldId, Place, RangeTypeId, RecordId};
use crate::mir::{BasicBlockId, Statement};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 interpreter record custody")
}

#[derive(Clone, Copy)]
struct SourceLocal {
    place: Place,
    record: RecordId,
    block: BasicBlockId,
    statement: usize,
    reads: [Option<(usize, RecordRead)>; 4],
}

#[derive(Clone, Copy)]
enum RecordRead {
    Field(FieldId),
    Move,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Local {
    Absent,
    Pending(usize),
    Available { value: Value, publication: usize },
    // The interpreter physically marks an ordinary moved record Vacant.
    // This witness is a Move, so its logical source has transferred.
    Moved,
}

struct Step<'a> {
    task: &'a ObservedTask,
    cuts: &'a [ObservedCut],
    events: &'a [PhysicalEvent],
    owned: [Option<&'a PhysicalEvent>; 2],
    count: usize,
}

fn require(predicate: bool) -> Result<(), ExecutionError> {
    if predicate {
        Ok(())
    } else {
        Err(mismatch())
    }
}

fn is_record(image: Image) -> bool {
    matches!(image, Image::Available(Value::State(..)))
}

impl SourceLocal {
    fn read(original: &Original<'_, '_, '_>) -> Result<Option<Self>, ExecutionError> {
        let contract = original.admitted.contract();
        let source = contract
            .executable
            .function_with_work(contract.entry(), || original.work(1))?;
        let mut local = None;
        for (id, block) in source.blocks() {
            original.work(1)?;
            for (index, statement) in block.statements().iter().enumerate() {
                original.work(1)?;
                let Statement::Let {
                    local: ident,
                    initializer,
                    ..
                } = statement
                else {
                    continue;
                };
                let ExprType::Record(record) = initializer.ty else {
                    continue;
                };
                require(local.is_none() && matches!(initializer.kind, ExprKind::Call { .. }))?;
                local = Some(Self {
                    place: Place::Local(*ident),
                    record,
                    block: id,
                    statement: index,
                    reads: [None; 4],
                });
            }
        }
        let Some(mut local) = local else {
            return Ok(None);
        };
        let mut next = 0;
        for &(expression, ordinal) in contract.expressions() {
            original.work(1)?;
            let role = match expression.kind {
                ExprKind::CopyFieldRead {
                    owner,
                    record,
                    field,
                } if owner == local.place && record == local.record => RecordRead::Field(field),
                ExprKind::Local(ident)
                    if Place::Local(ident) == local.place
                        && expression.ty == ExprType::Record(local.record) =>
                {
                    RecordRead::Move
                }
                _ => continue,
            };
            if original.ordinal(ordinal)?.function == contract.entry() {
                *local.reads.get_mut(next).ok_or_else(mismatch)? = Some((ordinal, role));
                next += 1;
            }
        }
        Ok(Some(local))
    }

    fn owner(self, task: &ObservedTask) -> bool {
        task.frame == 0 && task.parent_frame.is_none() && task.block == self.block
    }
}

impl<'a> Step<'a> {
    fn owned(
        original: &Original<'_, '_, '_>,
        task: &'a ObservedTask,
        cuts: &'a [ObservedCut],
        events: &'a [PhysicalEvent],
        source: Option<SourceLocal>,
    ) -> Result<Self, ExecutionError> {
        let mut selected = Self {
            task,
            cuts,
            events,
            owned: [None; 2],
            count: 0,
        };
        for event in events {
            original.work(1)?;
            if event.executing != Some(task.record_index) {
                // The unowned terminal delivery is an operand event only.
                require(event.executing.is_none() && matches!(event.kind, Event::Pop(_)))?;
                continue;
            }
            let relevant = match event.kind {
                Event::ReadField(..) | Event::WriteField(..) => true,
                Event::Allocate(place)
                | Event::Reinitialize(place)
                | Event::PublishSlot(place)
                | Event::Move(place)
                | Event::Read(place) => {
                    source.is_some_and(|local| local.place == place)
                        || is_record(event.before)
                        || is_record(event.after)
                }
                _ => false,
            };
            if relevant {
                *selected
                    .owned
                    .get_mut(selected.count)
                    .ok_or_else(mismatch)? = Some(event);
                selected.count += 1;
            }
        }
        Ok(selected)
    }

    fn events(&self) -> impl Iterator<Item = &'a PhysicalEvent> + '_ {
        self.owned[..self.count].iter().flatten().copied()
    }

    fn matching(
        &self,
        original: &Original<'_, '_, '_>,
        predicate: impl Fn(Event) -> bool,
    ) -> Result<Option<&'a PhysicalEvent>, ExecutionError> {
        let mut found = None;
        for event in self.events {
            original.work(1)?;
            if event.executing == Some(self.task.record_index) && predicate(event.kind) {
                require(found.replace(event).is_none())?;
            }
        }
        Ok(found)
    }

    fn storage(&self) -> impl Iterator<Item = &'a ObservedCut> + '_ {
        self.cuts
            .iter()
            .filter(|cut| matches!(cut.kind, ObservedCutKind::Storage(_)))
    }

    fn passed(cut: &ObservedCut) -> Result<bool, ExecutionError> {
        let ObservedCutKind::Storage(delta) = cut.kind else {
            return Err(mismatch());
        };
        Ok(cut.actual_storage.checked_add(delta).ok_or_else(mismatch)?
            <= cut.limits.working_storage)
    }

    fn after(cut: &ObservedCut, event: &PhysicalEvent, rows: usize) -> Result<(), ExecutionError> {
        let (record, end) = event.storage.ok_or_else(mismatch)?;
        require(record == cut.record_index && end.checked_add(rows) == Some(event.index))
    }

    fn slot(
        &self,
        event: &PhysicalEvent,
        kind: Event,
        before: Image,
        after: Image,
    ) -> Result<(), ExecutionError> {
        require(
            event.frame == Some(self.task.frame)
                && event.kind == kind
                && event.before == before
                && event.after == after,
        )
    }

    fn allocate(
        &self,
        original: &Original<'_, '_, '_>,
        source: SourceLocal,
        state: &mut Local,
    ) -> Result<(), ExecutionError> {
        require(*state == Local::Absent && source.owner(self.task))?;
        let bytes = original.admitted.contract().schedule().machine[3];
        let mut entry = self
            .storage()
            .filter(|cut| cut.kind == ObservedCutKind::Storage(bytes));
        let gate = entry.next().map(Self::passed).transpose()?;
        require(entry.next().is_none())?;
        if gate != Some(true) {
            return require(self.count == 0);
        }
        let mut events = self.events();
        let allocate = events.next().ok_or_else(mismatch)?;
        let reset = events.next().ok_or_else(mismatch)?;
        require(events.next().is_none())?;
        let cut = self
            .storage()
            .find(|cut| cut.kind == ObservedCutKind::Storage(bytes))
            .ok_or_else(mismatch)?;
        Self::after(cut, allocate, 1)?;
        Self::after(cut, reset, 4)?;
        self.slot(
            allocate,
            Event::Allocate(source.place),
            Image::Absent,
            Image::Uninitialized,
        )?;
        self.slot(
            reset,
            Event::Reinitialize(source.place),
            Image::Uninitialized,
            Image::Uninitialized,
        )?;
        *state = Local::Pending(self.task.record_index);
        Ok(())
    }

    fn commit(
        &self,
        original: &Original<'_, '_, '_>,
        source: SourceLocal,
        state: &mut Local,
        field: Option<(RecordId, FieldId)>,
    ) -> Result<(), ExecutionError> {
        let mut gates = self.storage();
        let cut = gates.next().ok_or_else(mismatch)?;
        require(gates.next().is_none() && self.task.frame == 0)?;
        let pop = self
            .matching(original, |kind| matches!(kind, Event::Pop(_)))?
            .ok_or_else(mismatch)?;
        let Image::Available(value) = pop.before else {
            return Err(mismatch());
        };
        require(pop.index < cut.record_index && pop.frame == Some(self.task.frame))?;
        let (action, before, after, amount, publication) = match field {
            Some((record, field)) => {
                let (
                    Local::Available {
                        value: Value::State(old, x, left),
                        publication,
                    },
                    Value::Range(ty, update),
                ) = (*state, value)
                else {
                    return Err(mismatch());
                };
                require(
                    record == source.record && record == old && field.0 == ty.0 && field.0 < 2,
                )?;
                let next = if field.0 == 0 {
                    Value::State(record, update, left)
                } else {
                    Value::State(record, x, update)
                };
                (
                    Event::WriteField(source.place, field),
                    Image::Available(Value::State(old, x, left)),
                    next,
                    0,
                    Some(publication),
                )
            }
            None => {
                require(
                    matches!(*state, Local::Pending(owner)
                    if self.task.enqueued_by_task_record == Some(owner))
                        && matches!(value, Value::State(record, ..) if record == source.record),
                )?;
                let amount = original.admitted.contract().schedule().machine[5]
                    .checked_mul(2)
                    .ok_or_else(mismatch)?;
                (
                    Event::PublishSlot(source.place),
                    Image::Uninitialized,
                    value,
                    amount,
                    None,
                )
            }
        };
        require(cut.kind == ObservedCutKind::Storage(amount))?;
        if !Self::passed(cut)? {
            return require(self.count == 0);
        }
        require(self.count == 1)?;
        let event = self.events().next().ok_or_else(mismatch)?;
        Self::after(cut, event, 1)?;
        self.slot(event, action, before, Image::Available(after))?;
        let publication = publication.unwrap_or(event.index);
        require(field.is_none() || publication < event.index)?;
        *state = Local::Available {
            value: after,
            publication,
        };
        Ok(())
    }

    fn read_field(
        &self,
        original: &Original<'_, '_, '_>,
        source: SourceLocal,
        state: Local,
        field: FieldId,
    ) -> Result<(), ExecutionError> {
        let pending = self.matching(original, |kind| matches!(kind, Event::Pending(_)))?;
        let Some(pending) = pending else {
            return require(self.count == 0 && self.storage().next().is_none());
        };
        let Local::Available {
            value: value @ Value::State(record, x, left),
            publication,
        } = state
        else {
            return Err(mismatch());
        };
        require(self.count == 1 && self.task.frame == 0 && source.record == record && field.0 < 2)?;
        let scalar = Value::Range(RangeTypeId(field.0), if field.0 == 0 { x } else { left });
        let event = self.events().next().ok_or_else(mismatch)?;
        self.slot(
            event,
            Event::ReadField(source.place, field),
            Image::Available(value),
            Image::Available(scalar),
        )?;
        require(
            publication < event.index
                && event.storage.is_none()
                && event.index.checked_add(3) == Some(pending.index)
                && pending.kind == Event::Pending(scalar),
        )
    }

    fn move_local(
        &self,
        original: &Original<'_, '_, '_>,
        source: SourceLocal,
        state: &mut Local,
    ) -> Result<(), ExecutionError> {
        let mut gates = self.storage();
        let Some(lookup) = gates.next() else {
            return require(self.count == 0);
        };
        require(lookup.kind == ObservedCutKind::Storage(0))?;
        if !Self::passed(lookup)? {
            return require(self.count == 0 && gates.next().is_none());
        }
        let Local::Available { value, publication } = *state else {
            return Err(mismatch());
        };
        require(self.count == 1 && self.task.frame == 0)?;
        let event = self.events().next().ok_or_else(mismatch)?;
        self.slot(
            event,
            Event::Move(source.place),
            Image::Available(value),
            Image::Vacant,
        )?;
        Self::after(lookup, event, 1)?;
        require(publication < event.index)?;
        let pending = self
            .matching(original, |kind| matches!(kind, Event::Pending(_)))?
            .ok_or_else(mismatch)?;
        let publish = gates.next().ok_or_else(mismatch)?;
        require(
            event.index.checked_add(3) == Some(pending.index)
                && pending.kind == Event::Pending(value)
                && pending.index.checked_add(1) == Some(publish.record_index)
                && gates.next().is_none(),
        )?;
        *state = Local::Moved;
        Ok(())
    }
}

fn validate(
    original: &Original<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    final_slots: &[ObservedFinalSlot],
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
) -> Result<(), ExecutionError> {
    let source = SourceLocal::read(original)?;
    let mut state = Local::Absent;
    let mut cuts = evidence.projection.cuts.iter().peekable();
    let mut events = evidence.physical;
    for pair in events.windows(2) {
        original.work(1)?;
        require(pair[0].index < pair[1].index)?;
    }
    let tasks = evidence.projection.tasks;
    for (i, task) in tasks.iter().enumerate() {
        original.work(1)?;
        let end = tasks
            .get(i + 1)
            .map_or(terminal.final_cut.record_index, |next| next.record_index);
        while cuts
            .peek()
            .is_some_and(|cut| cut.record_index <= task.record_index)
        {
            original.work(1)?;
            cuts.next();
        }
        let mut extent = 0;
        while cuts.peek().is_some_and(|cut| cut.record_index < end) {
            original.work(1)?;
            cuts.next();
            extent += 1;
        }
        let cut_start = evidence.projection.cuts.len() - cuts.len() - extent;
        let mut count = 0;
        for event in events {
            original.work(1)?;
            if event.index >= end {
                break;
            }
            require(event.index > task.record_index)?;
            count += 1;
        }
        let (window, rest) = events.split_at(count);
        events = rest;
        let step = Step::owned(
            original,
            task,
            &evidence.projection.cuts[cut_start..cut_start + extent],
            window,
            source,
        )?;
        match (task.kind, source) {
            (ObservedTaskKind::Drive, Some(local))
                if local.owner(task) && task.statement == local.statement =>
            {
                step.allocate(original, local, &mut state)?;
            }
            (
                ObservedTaskKind::Commit {
                    frame,
                    place,
                    field,
                },
                Some(local),
            ) if place == local.place => {
                require(frame == 0)?;
                step.commit(original, local, &mut state, field)?;
            }
            (ObservedTaskKind::Eval { expression, .. }, Some(local)) => {
                let mut role = None;
                for &(ordinal, read) in local.reads.iter().flatten() {
                    original.work(1)?;
                    if ordinal == expression {
                        require(role.replace(read).is_none())?;
                    }
                }
                match role {
                    Some(RecordRead::Field(field)) => {
                        step.read_field(original, local, state, field)?
                    }
                    Some(RecordRead::Move) => step.move_local(original, local, &mut state)?,
                    None => require(step.count == 0)?,
                }
            }
            _ => require(step.count == 0)?,
        }
    }
    require(events.iter().all(|event| {
        !matches!(
            event.kind,
            Event::BuildField { .. }
                | Event::DrainField(..)
                | Event::ReadField(..)
                | Event::WriteField(..)
                | Event::Move(_)
        )
    }))?;
    let Some(source) = source else {
        return require(
            final_slots
                .iter()
                .all(|row| !matches!(row.value, FinalSlotValue::State(..))),
        );
    };
    let mut found = None;
    for row in final_slots {
        original.work(1)?;
        if row.place == source.place || matches!(row.value, FinalSlotValue::State(..)) {
            require(
                row.frame == 0
                    && row.place == source.place
                    && found.replace((row.state, row.value)).is_none(),
            )?;
        }
    }
    let expected = match state {
        Local::Absent => None,
        Local::Pending(_) => Some((0, FinalSlotValue::None)),
        Local::Available {
            value: Value::State(record, x, left),
            ..
        } => Some((1, FinalSlotValue::State(record, x, left))),
        Local::Moved if terminal.primary_tag == 2 => None,
        Local::Moved => Some((2, FinalSlotValue::None)),
        _ => return Err(mismatch()),
    };
    require(found == expected && (terminal.primary_tag != 2 || state == Local::Moved))
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    budget: &mut ProjectionBudget,
    controls: bool,
) -> Result<(), ExecutionError> {
    budget.charge((
        0,
        std::mem::size_of::<Step<'_>>()
            + std::mem::size_of::<Option<SourceLocal>>()
            + std::mem::size_of::<Local>(),
    ))?;
    let final_slots = bound
        .project_final_slots(3, budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(final_slots.resources())?;
    validate(original, evidence, final_slots.rows(), terminal)?;
    if !controls || !matches!(original.admitted.contract().entry().0, 2 | 3) {
        return Ok(());
    }
    let mut rows = budget.buffer(evidence.physical.len())?;
    rows.extend_from_slice(evidence.physical);
    let index = rows
        .iter()
        .position(|event| matches!(event.kind, Event::WriteField(..)))
        .ok_or_else(mismatch)?;
    let write = rows[index];
    rows[index].frame = Some(1);
    let reject = |rows: &[PhysicalEvent]| {
        require(
            validate(
                original,
                PhysicalEvidence {
                    physical: rows,
                    ..evidence
                },
                final_slots.rows(),
                terminal,
            ) == Err(mismatch()),
        )
    };
    reject(&rows)?;
    rows[index] = write;
    let removed = rows.remove(index);
    reject(&rows)?;
    rows.insert(index, removed);
    if let Some(moved) = rows
        .iter_mut()
        .find(|event| matches!(event.kind, Event::Move(..)))
    {
        moved.index = moved.index.checked_add(1).ok_or_else(mismatch)?;
        reject(&rows)?;
    }
    Ok(())
}
