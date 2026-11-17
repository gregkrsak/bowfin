//! Observed physical predecessor local transitions, before N1 normalization.

use super::{task_record, Cut, Incomplete, Part, Record, SyntheticBoundCapture};
use crate::hir::{FunctionId, LocalId, Place, RangeTypeId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum LocalState {
    Absent,
    Uninitialized,
    Scalar(RangeTypeId, i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum LocalAction {
    Allocate,
    Read,
    Publish,
    Reinitialize,
    Retire(FunctionId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct LocalWitness {
    pub(in crate::execution) index: usize,
    pub(in crate::execution) executing: usize,
    /// Most recent storage cut and its snapshot's closing record, if any.
    pub(in crate::execution) storage: Option<(usize, usize)>,
    pub(in crate::execution) action: LocalAction,
    pub(in crate::execution) before: LocalState,
    pub(in crate::execution) after: LocalState,
}

pub(in crate::execution) struct ObservedLocalSlot {
    pub(in crate::execution) rows: Vec<LocalWitness>,
    pub(in crate::execution) final_frame: bool,
    pub(in crate::execution) final_slot: LocalState,
    pub(in crate::execution) work: usize,
    pub(in crate::execution) storage: usize,
}

fn image(state: u64, record: Record, part: Part) -> Result<LocalState, Incomplete> {
    let Record::Meta(actual, words) = record else {
        return Err(Incomplete::InvalidState);
    };
    if actual != part {
        return Err(Incomplete::InvalidState);
    }
    match state {
        255 | 0 if words == [1, 0, u32::MAX as u64, 0, 0, 0, 0, 0] => Ok(if state == 255 {
            LocalState::Absent
        } else {
            LocalState::Uninitialized
        }),
        1 if words[0] == 1 && words[1] == 2 && words[3] == 0 && words[5..] == [0; 3] => {
            let ty = usize::try_from(words[2]).map_err(|_| Incomplete::InvalidState)?;
            Ok(LocalState::Scalar(RangeTypeId(ty), words[4] as i64))
        }
        _ => Err(Incomplete::InvalidState),
    }
}

impl SyntheticBoundCapture<'_, '_, '_> {
    /// Read the bound capture's exact local lifetime and containing frame's
    /// retirement. The caller must bind action, gate and semantic generation.
    pub(in crate::execution) fn project_local_slot(
        &self,
        frame: u64,
        local: LocalId,
        maximum_rows: usize,
        (maximum_work, maximum_storage): (usize, usize),
    ) -> Result<ObservedLocalSlot, Incomplete> {
        if maximum_rows == 0
            || maximum_rows > 1_048_576
            || maximum_work == 0
            || maximum_work > 100_000_000
            || maximum_storage > 268_435_456
        {
            return Err(Incomplete::Admission);
        }
        let row_size = std::mem::size_of::<LocalWitness>();
        if maximum_rows.checked_mul(row_size).ok_or(Incomplete::Work)? > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut rows = Vec::new();
        rows.try_reserve_exact(maximum_rows)
            .map_err(|_| Incomplete::Allocation)?;
        let storage = rows
            .capacity()
            .checked_mul(row_size)
            .ok_or(Incomplete::Work)?;
        if storage > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let records = &self._local.capture.records;
        let mut work = maximum_work;
        let mut cursor = 0usize;
        let mut executing = None;
        let mut opened_storage = None;
        let mut storage_snapshot = None;
        let mut final_seen = false;
        let mut final_frame = false;
        let mut final_slot = LocalState::Absent;
        let mut current_final_frame = None;
        while cursor < records.len() {
            let index = cursor;
            match task_record(records, &mut cursor, &mut work)? {
                Record::Executing => {
                    if executing.replace(index).is_some() || final_seen {
                        return Err(Incomplete::InvalidState);
                    }
                    storage_snapshot = None;
                }
                Record::Cut(kind, ..) => {
                    if final_seen || opened_storage.is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                    match kind {
                        Cut::Storage(_) => opened_storage = Some(index),
                        Cut::Transition => {
                            if executing.take().is_none() {
                                return Err(Incomplete::InvalidState);
                            }
                            storage_snapshot = None;
                        }
                        Cut::Final => final_seen = true,
                        _ => (),
                    }
                }
                Record::Accounting(..) => {
                    if let Some(cut) = opened_storage.take() {
                        // Every validated snapshot closes Accounting, Buffers, End.
                        let end = index.checked_add(2).ok_or(Incomplete::Work)?;
                        work = work.checked_sub(2).ok_or(Incomplete::Work)?;
                        if !matches!(records.get(index + 1), Some(Record::Meta(Part::Buffers, _)))
                            || records.get(end) != Some(&Record::End)
                        {
                            return Err(Incomplete::InvalidState);
                        }
                        storage_snapshot = Some((cut, end));
                    }
                }
                Record::Frame(id, ..) if final_seen => {
                    current_final_frame = Some(id);
                    if id == frame && std::mem::replace(&mut final_frame, true) {
                        return Err(Incomplete::InvalidState);
                    }
                }
                Record::Slot(Place::Local(id), state)
                    if final_seen && current_final_frame == Some(frame) && id == local =>
                {
                    if final_slot != LocalState::Absent {
                        return Err(Incomplete::InvalidState);
                    }
                    final_slot = match state {
                        0 => LocalState::Uninitialized,
                        1 => match task_record(records, &mut cursor, &mut work)? {
                            Record::Range(ty, value) => LocalState::Scalar(ty, value),
                            _ => return Err(Incomplete::InvalidState),
                        },
                        _ => return Err(Incomplete::InvalidState),
                    };
                }
                Record::Meta(Part::N1SlotTransition, header)
                    if header[2] == frame
                        && ((header[3], header[4]) == (2, local.0 as u64) || header[1] == 10) =>
                {
                    if final_seen || opened_storage.is_some() || rows.len() == maximum_rows {
                        return Err(Incomplete::InvalidState);
                    }
                    let action = match header[1] {
                        1 => LocalAction::Allocate,
                        2 => LocalAction::Read,
                        4 => LocalAction::Publish,
                        9 => LocalAction::Reinitialize,
                        10 => LocalAction::Retire(FunctionId(
                            usize::try_from(header[5]).map_err(|_| Incomplete::InvalidState)?,
                        )),
                        _ => return Err(Incomplete::InvalidState),
                    };
                    let before = image(
                        header[6],
                        task_record(records, &mut cursor, &mut work)?,
                        Part::N1SlotBefore,
                    )?;
                    let after = image(
                        header[7],
                        task_record(records, &mut cursor, &mut work)?,
                        Part::N1SlotAfter,
                    )?;
                    rows.push(LocalWitness {
                        index,
                        executing: executing.ok_or(Incomplete::InvalidState)?,
                        storage: storage_snapshot,
                        action,
                        before,
                        after,
                    });
                }
                _ => (),
            }
        }
        if !final_seen || executing.is_some() || opened_storage.is_some() {
            return Err(Incomplete::InvalidState);
        }
        Ok(ObservedLocalSlot {
            rows,
            final_frame,
            final_slot,
            work: maximum_work - work,
            storage,
        })
    }
}
