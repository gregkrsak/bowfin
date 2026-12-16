//! Decode factual interpreter transitions from one locally validated capture.
//! Source-dependent ownership and logical generations are checked separately.

use super::{task_record, Cut, Incomplete, Part, Record, SyntheticBoundCapture, ABSENT};
use crate::hir::{FieldId, FunctionId, LocalId, ParameterId, Place, RangeTypeId, RecordId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum PhysicalValue {
    Bool(bool),
    Range(RangeTypeId, i64),
    Raw(i64),
    State(RecordId, i64, i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum PhysicalImage {
    Absent,
    Uninitialized,
    Available(PhysicalValue),
    Vacant,
    Transferred,
    Cleaned,
    Replacing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum PhysicalKind {
    Allocate(Place),
    Read(Place),
    Move(Place),
    PublishSlot(Place),
    WriteField(Place, FieldId),
    BindParameter(ParameterId, usize),
    Push(usize),
    Pop(usize),
    Reinitialize(Place),
    Retire(FunctionId),
    ReadField(Place, FieldId),
    DrainField(usize, FieldId),
    TruncateArguments {
        start: usize,
        count: usize,
    },
    BuildField {
        record: RecordId,
        field: FieldId,
        ty: RangeTypeId,
        value: i64,
        /// One-based builder field count after this write.
        ordinal: usize,
        mask: u64,
    },
    Pending(PhysicalValue),
    ValueCut(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PhysicalEvent {
    pub(in crate::execution) index: usize,
    /// The selected action's raw record position. Root delivery has no action.
    pub(in crate::execution) executing: Option<usize>,
    /// The latest storage cut and its snapshot end in the selected action.
    pub(in crate::execution) storage: Option<(usize, usize)>,
    pub(in crate::execution) frame: Option<u64>,
    pub(in crate::execution) kind: PhysicalKind,
    /// For a slot transition, its exact observed header images. Standalone
    /// builder or publication records carry their payload in the action kind.
    pub(in crate::execution) before: PhysicalImage,
    pub(in crate::execution) after: PhysicalImage,
}

pub(in crate::execution) struct ObservedPhysicalEvents<'b, 's, 'e, 'i> {
    bound: &'b SyntheticBoundCapture<'s, 'e, 'i>,
    rows: Vec<PhysicalEvent>,
    work: usize,
    storage: usize,
}

impl<'s, 'e, 'i> ObservedPhysicalEvents<'_, 's, 'e, 'i> {
    pub(in crate::execution) fn belongs_to(
        &self,
        bound: &SyntheticBoundCapture<'s, 'e, 'i>,
    ) -> bool {
        std::ptr::eq(self.bound, bound)
    }

    pub(in crate::execution) fn rows(&self) -> &[PhysicalEvent] {
        &self.rows
    }

    pub(in crate::execution) fn resources(&self) -> (usize, usize) {
        (self.work, self.storage)
    }
}

fn index(value: u64) -> Result<usize, Incomplete> {
    usize::try_from(value).map_err(|_| Incomplete::InvalidState)
}

fn place(kind: u64, id: u64) -> Result<Place, Incomplete> {
    match kind {
        1 => Ok(Place::Parameter(ParameterId(index(id)?))),
        2 => Ok(Place::Local(LocalId(index(id)?))),
        _ => Err(Incomplete::InvalidState),
    }
}

fn image(state: u64, observed: Record, part: Part) -> Result<PhysicalImage, Incomplete> {
    let Record::Meta(actual, [1, kind, nominal, mask, first, second, 0, 0]) = observed else {
        return Err(Incomplete::InvalidState);
    };
    if actual != part {
        return Err(Incomplete::InvalidState);
    }
    if state == 1 {
        let value = match (kind, nominal, mask, second) {
            (1, 0xffff_fffe, 0, 0) if first <= 1 => PhysicalValue::Bool(first != 0),
            (2, 0xffff_fffd, 0, 0) => PhysicalValue::Raw(first as i64),
            (2, 0..=2, 0, 0) => PhysicalValue::Range(RangeTypeId(index(nominal)?), first as i64),
            (3, 0x8000_0000, 3, _) => {
                PhysicalValue::State(RecordId(0), first as i64, second as i64)
            }
            _ => return Err(Incomplete::InvalidState),
        };
        return Ok(PhysicalImage::Available(value));
    }
    if [kind, nominal, mask, first, second] != [0, u32::MAX as u64, 0, 0, 0] {
        return Err(Incomplete::InvalidState);
    }
    match state {
        0 => Ok(PhysicalImage::Uninitialized),
        2 => Ok(PhysicalImage::Vacant),
        3 => Ok(PhysicalImage::Transferred),
        4 => Ok(PhysicalImage::Cleaned),
        5 => Ok(PhysicalImage::Replacing),
        255 => Ok(PhysicalImage::Absent),
        _ => Err(Incomplete::InvalidState),
    }
}

fn slot_kind(tag: u64, place_kind: u64, id: u64, detail: u64) -> Result<PhysicalKind, Incomplete> {
    use PhysicalKind as Kind;
    let kind = match (tag, place_kind, id, detail) {
        (_, _, ABSENT, _) => return Err(Incomplete::InvalidState),
        (1, kind, id, ABSENT) => Kind::Allocate(place(kind, id)?),
        (2, kind, id, ABSENT) => Kind::Read(place(kind, id)?),
        (3, kind, id, ABSENT) => Kind::Move(place(kind, id)?),
        (4, kind, id, ABSENT) => Kind::PublishSlot(place(kind, id)?),
        (5, kind, id, field @ 0..=1) => Kind::WriteField(place(kind, id)?, FieldId(index(field)?)),
        (6, 1, id, operand) if operand != ABSENT => {
            Kind::BindParameter(ParameterId(index(id)?), index(operand)?)
        }
        (7, 0, operand, ABSENT) => Kind::Push(index(operand)?),
        (8, 0, operand, ABSENT) => Kind::Pop(index(operand)?),
        (9, 2, id, ABSENT) => Kind::Reinitialize(place(2, id)?),
        (10, 0, 0, function) if function != ABSENT => Kind::Retire(FunctionId(index(function)?)),
        (11, kind, id, field @ 0..=1) => Kind::ReadField(place(kind, id)?, FieldId(index(field)?)),
        (12, 0, operand, field @ 0..=1) => {
            Kind::DrainField(index(operand)?, FieldId(index(field)?))
        }
        (13, 0, start, count) if count != 0 && count != ABSENT => Kind::TruncateArguments {
            start: index(start)?,
            count: index(count)?,
        },
        _ => return Err(Incomplete::InvalidState),
    };
    Ok(kind)
}

fn pending_value(words: [u64; 8]) -> Result<PhysicalValue, Incomplete> {
    use PhysicalValue as Value;
    let value = match words {
        [1, _, 1, ABSENT, value @ 0..=1, 0, 0, 0] => Value::Bool(value != 0),
        [1, _, 2, nominal @ 0..=2, value, 0, 0, 0] => {
            Value::Range(RangeTypeId(index(nominal)?), value as i64)
        }
        [1, _, 3, ABSENT, value, 0, 0, 0] => Value::Raw(value as i64),
        [1, _, 4, 0, first, second, 3, 0] => Value::State(RecordId(0), first as i64, second as i64),
        _ => return Err(Incomplete::InvalidState),
    };
    Ok(value)
}

#[derive(Default)]
struct Position {
    executing: Option<usize>,
    snapshot: Option<(usize, Cut)>,
    storage: Option<(usize, usize)>,
    final_seen: bool,
}

impl Position {
    fn cut(&mut self, index: usize, cut: Cut) -> Result<(), Incomplete> {
        if self.final_seen || self.snapshot.replace((index, cut)).is_some() {
            return Err(Incomplete::InvalidState);
        }
        if cut == Cut::Transition {
            if self.executing.take().is_none() {
                return Err(Incomplete::InvalidState);
            }
            self.storage = None;
        } else if cut == Cut::Final {
            if self.executing.is_some() {
                return Err(Incomplete::InvalidState);
            }
            self.final_seen = true;
        }
        Ok(())
    }

    fn select(&mut self, index: usize) -> Result<(), Incomplete> {
        if self.snapshot.is_some() || self.final_seen || self.executing.replace(index).is_some() {
            return Err(Incomplete::InvalidState);
        }
        self.storage = None;
        Ok(())
    }

    fn close_snapshot(&mut self, end: usize) -> Result<(), Incomplete> {
        let (start, kind) = self.snapshot.take().ok_or(Incomplete::InvalidState)?;
        if matches!(kind, Cut::Storage(_)) {
            self.storage = Some((start, end));
        }
        Ok(())
    }

    fn event(
        &self,
        index: usize,
        frame: u64,
        kind: PhysicalKind,
        before: PhysicalImage,
        after: PhysicalImage,
    ) -> Result<PhysicalEvent, Incomplete> {
        if self.snapshot.is_some() || self.final_seen {
            return Err(Incomplete::InvalidState);
        }
        let frame = (frame != ABSENT).then_some(frame);
        match (self.executing, frame, kind) {
            (None, None, PhysicalKind::Pop(0)) | (Some(_), Some(_), _) => (),
            _ => return Err(Incomplete::InvalidState),
        }
        Ok(PhysicalEvent {
            index,
            executing: self.executing,
            storage: self.storage,
            frame,
            kind,
            before,
            after,
        })
    }
}

fn is_event(record: &Record) -> bool {
    matches!(
        record,
        Record::Meta(
            Part::N1SlotTransition | Part::N1Builder | Part::N1Pending | Part::N1ValueCut,
            _
        )
    )
}

impl<'s, 'e, 'i> SyntheticBoundCapture<'s, 'e, 'i> {
    /// Project each fact once, in raw order, including failed publication
    /// results and the root delivery pop. No occurrence or generation is
    /// fabricated for an operation that produced no observation.
    pub(in crate::execution) fn project_physical_events(
        &self,
        maximum_rows: usize,
        maximum_work: usize,
        maximum_storage: usize,
    ) -> Result<ObservedPhysicalEvents<'_, 's, 'e, 'i>, Incomplete> {
        if maximum_rows == 0
            || maximum_rows > 1_048_576
            || maximum_work == 0
            || maximum_work > 100_000_000
            || maximum_storage > 268_435_456
        {
            return Err(Incomplete::Admission);
        }
        let records = &self._local.capture.records;
        let mut work = maximum_work;
        let mut count = 0usize;
        for record in records {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            if is_event(record) {
                count = count.checked_add(1).ok_or(Incomplete::Work)?;
                if count > maximum_rows {
                    return Err(Incomplete::Records);
                }
            }
        }
        let bytes = std::mem::size_of::<PhysicalEvent>();
        let scratch = std::mem::size_of::<Position>();
        let cost = |capacity: usize| {
            capacity
                .checked_mul(bytes)
                .and_then(|size| size.checked_add(scratch))
                .ok_or(Incomplete::Work)
        };
        if cost(count)? > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut rows = Vec::new();
        rows.try_reserve_exact(count)
            .map_err(|_| Incomplete::Allocation)?;
        let storage = cost(rows.capacity())?;
        if storage > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut position = Position::default();
        let mut cursor = 0usize;
        let absent = PhysicalImage::Absent;
        while cursor < records.len() {
            let index = cursor;
            let event = match task_record(records, &mut cursor, &mut work)? {
                Record::Executing => {
                    position.select(index)?;
                    continue;
                }
                Record::Cut(cut, ..) => {
                    position.cut(index, cut)?;
                    continue;
                }
                Record::Accounting(..) => {
                    let buffers = task_record(records, &mut cursor, &mut work)?;
                    if !matches!(buffers, Record::Meta(Part::Buffers, _))
                        || task_record(records, &mut cursor, &mut work)? != Record::End
                    {
                        return Err(Incomplete::InvalidState);
                    }
                    position.close_snapshot(cursor - 1)?;
                    continue;
                }
                Record::Meta(
                    Part::N1SlotTransition,
                    [1, tag, frame, place, id, detail, before, after],
                ) => {
                    let kind = slot_kind(tag, place, id, detail)?;
                    let before = image(
                        before,
                        task_record(records, &mut cursor, &mut work)?,
                        Part::N1SlotBefore,
                    )?;
                    let after = image(
                        after,
                        task_record(records, &mut cursor, &mut work)?,
                        Part::N1SlotAfter,
                    )?;
                    position.event(index, frame, kind, before, after)?
                }
                Record::Meta(
                    Part::N1Builder,
                    [1, frame, 0, field @ 0..=1, ty, value, ordinal @ 1..=2, mask],
                ) => {
                    let kind = PhysicalKind::BuildField {
                        record: RecordId(0),
                        field: FieldId(self::index(field)?),
                        ty: RangeTypeId(self::index(ty)?),
                        value: value as i64,
                        ordinal: self::index(ordinal)?,
                        mask,
                    };
                    position.event(index, frame, kind, absent, absent)?
                }
                Record::Meta(Part::N1Pending, words) => {
                    let kind = PhysicalKind::Pending(pending_value(words)?);
                    position.event(index, words[1], kind, absent, absent)?
                }
                Record::Meta(Part::N1ValueCut, [1, frame, success @ 0..=1, 0, 0, 0, 0, 0]) => {
                    position.event(
                        index,
                        frame,
                        PhysicalKind::ValueCut(success != 0),
                        absent,
                        absent,
                    )?
                }
                Record::Meta(
                    Part::N1SlotTransition
                    | Part::N1SlotBefore
                    | Part::N1SlotAfter
                    | Part::N1Builder
                    | Part::N1ValueCut,
                    _,
                ) => return Err(Incomplete::InvalidState),
                _ => continue,
            };
            if rows.len() == count {
                return Err(Incomplete::Records);
            }
            rows.push(event);
        }
        if !position.final_seen || position.snapshot.is_some() || rows.len() != count {
            return Err(Incomplete::InvalidState);
        }
        Ok(ObservedPhysicalEvents {
            bound: self,
            rows,
            work: maximum_work - work,
            storage,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        contract, prepare_execution, AdmissionLimits, ComparisonLimits, Limits, Session,
        SyntheticCaptureGuard,
    };
    use super::*;
    use crate::execution::native::carrier::NonceIssuer;
    use crate::execution::ExecutionLimits;

    #[test]
    fn n1_physical_projection_owns_short_events_and_exact_budgets() {
        let source = include_str!("../../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let entry = executable.entry("short").unwrap();
        let contract =
            contract::Contract::extract(&executable, entry, contract::Limits::default()).unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let limits = ComparisonLimits::default();
        let guard = SyntheticCaptureGuard::arm_synthetic(issued, limits.work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits::default(),
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        session.advance().unwrap();
        let bound = guard.validate(&session, &contract, nonce, limits).unwrap();
        let observed = bound
            .project_physical_events(24, limits.work, limits.storage)
            .unwrap();
        assert!(observed.belongs_to(&bound));
        let false_value = PhysicalValue::Bool(false);
        let pending = PhysicalKind::Pending(false_value);
        let passed = PhysicalKind::ValueCut(true);
        let push = PhysicalKind::Push(0);
        let pop = PhysicalKind::Pop(0);
        assert!(observed.rows().iter().map(|row| row.kind).eq([
            pending,
            passed,
            push,
            pop,
            pending,
            passed,
            push,
            pop,
            pending,
            passed,
            push,
            PhysicalKind::Retire(entry),
            pop,
        ]));
        assert!(observed
            .rows()
            .windows(2)
            .all(|pair| pair[0].index < pair[1].index));
        let delivery = observed.rows().last().unwrap();
        assert_eq!(
            (delivery.executing, delivery.frame, delivery.storage),
            (None, None, None)
        );
        assert_eq!(delivery.before, PhysicalImage::Available(false_value));
        assert_eq!(delivery.after, PhysicalImage::Absent);
        let count = observed.rows().len();
        let (work, storage) = observed.resources();
        assert_eq!(work, 2 * bound._local.capture.records.len());
        drop(observed);
        let exact = bound.project_physical_events(count, work, storage).unwrap();
        assert_eq!(exact.resources(), (work, storage));
        drop(exact);
        assert!(matches!(
            bound.project_physical_events(count - 1, work, storage),
            Err(Incomplete::Records)
        ));
        assert!(matches!(
            bound.project_physical_events(count, work - 1, storage),
            Err(Incomplete::Work)
        ));
        assert!(matches!(
            bound.project_physical_events(count, work, storage - 1),
            Err(Incomplete::UncoveredState)
        ));
    }
}
