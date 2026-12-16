//! Budgeted diagnostic encoding of a checked compute timeline.
//! The resulting digest grants no plan, product, or carrier authority.

use super::{
    canonical::{self, Writer},
    compute_join_budget::Budget,
    compute_work_evidence::{TimelineBoundary, TimelineEvent, TimelinePosition, WorkPoint},
    sha256::Stream,
};
use crate::execution::ExecutionError;

#[derive(Clone, Copy)]
pub(super) struct Transcript {
    digest: Stream,
    schedule: [u32; 64],
    bytes: usize,
    events: usize,
}

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 compute joined transcript encoding")
}

impl Transcript {
    pub(super) fn new(budget: &Budget<'_, '_, '_>) -> Result<Self, ExecutionError> {
        // Eight digest words, one byte block and one compression schedule
        // remain in the caller's accounted scratch box.
        budget.work(8 + 64 + 64)?;
        Ok(Self {
            digest: Stream::new(),
            schedule: [0; 64],
            bytes: 0,
            events: 0,
        })
    }

    fn bytes(&mut self, budget: &Budget<'_, '_, '_>, bytes: &[u8]) -> Result<(), ExecutionError> {
        let next = self.bytes.checked_add(bytes.len()).ok_or_else(invalid)?;
        let blocks = next / 64 - self.bytes / 64;
        let compression = blocks.checked_mul(Stream::BLOCK_WORK).ok_or_else(invalid)?;
        budget.work(bytes.len().checked_add(compression).ok_or_else(invalid)?)?;
        self.digest.update_with_scratch(bytes, &mut self.schedule);
        self.bytes = next;
        Ok(())
    }

    pub(super) fn start(&mut self, budget: &Budget<'_, '_, '_>) -> Result<(), ExecutionError> {
        self.bytes(budget, b"Bowfin N1 compute joined projection v1\0")
    }

    pub(super) fn observe(
        &mut self,
        budget: &Budget<'_, '_, '_>,
        event: TimelineEvent<'_>,
    ) -> Result<(), ExecutionError> {
        budget.work(1)?;
        let (position, row, cut, tag) = match event {
            TimelineEvent::Slot { position, row } => (position, Some(row), None, 1),
            TimelineEvent::Boundary { position, row, cut } => (position, row, cut, 2),
        };
        {
            let mut sink = |bytes: &[u8]| self.bytes(budget, bytes);
            let work = |units| budget.work(units);
            let mut out = Writer::streaming_metered(&mut sink, &work);
            out.byte(tag)?;
            encode_position(&mut out, position)?;
            match (tag, row) {
                (1, Some(step)) => {
                    out.byte(1)?;
                    canonical::template_step(&mut out, step)?;
                }
                (_, Some(_)) => out.byte(2)?,
                (_, None) => out.byte(0)?,
            }
            match cut {
                Some(cut) => {
                    out.byte(1)?;
                    out.var_u64(cut.cut.before)?;
                    out.var_u64(cut.cut.prospective)?;
                    out.index(cut.open_count)?;
                    for open in cut.open_work {
                        out.work(1)?;
                        let Some(open) = open else { continue };
                        out.var_u64(u64::from(open.point.work))?;
                        out.var_u64(u64::from(open.point.activation))?;
                        out.byte(u8::from(open.entered))?;
                    }
                }
                None => out.byte(0)?,
            }
        }
        self.events = self
            .events
            .checked_add(usize::from(row.is_some()))
            .ok_or_else(invalid)?;
        Ok(())
    }

    pub(super) fn finish(
        &mut self,
        budget: &Budget<'_, '_, '_>,
    ) -> Result<[u8; 32], ExecutionError> {
        budget.work(1)?;
        if self.events != 12_819 {
            return Err(invalid());
        }
        let remainder = self.bytes % 64;
        let blocks = if remainder < 56 { 1 } else { 2 };
        // Charge final padding writes, every compression loop and the
        // 32 output bytes before mutating the running hash.
        budget.work(blocks * (64 + Stream::BLOCK_WORK) - remainder + 32)?;
        let bits = u64::try_from(self.bytes)
            .ok()
            .and_then(|bytes| bytes.checked_mul(8))
            .ok_or_else(invalid)?;
        Ok(self.digest.finish_with_scratch(bits, &mut self.schedule))
    }
}

fn encode_point(out: &mut Writer<'_>, point: WorkPoint) -> Result<(), ExecutionError> {
    out.work(1)?;
    for field in [
        point.work,
        point.operation,
        point.occurrence,
        point.activation,
        point.parent_activation,
    ] {
        out.var_u64(u64::from(field))?;
    }
    out.index(point.iteration)
}

fn encode_position(out: &mut Writer<'_>, position: TimelinePosition) -> Result<(), ExecutionError> {
    out.work(1)?;
    for field in [
        position.ordinal,
        position.diagnostic,
        position.template_index,
    ] {
        out.var_u64(u64::try_from(field).map_err(|_| invalid())?)?;
    }
    encode_point(out, position.point)?;
    use TimelineBoundary::*;
    match position.boundary {
        Cut(kind, site) => {
            out.byte(1)?;
            out.byte(kind as u8)?;
            out.byte(site as u8)
        }
        Reached => out.byte(2),
        Suspend { child, reason } => {
            out.byte(3)?;
            encode_point(out, child)?;
            out.byte(reason as u8)
        }
        Complete => out.byte(4),
        Enter => out.byte(5),
        EntryBody => out.byte(6),
        Leave => out.byte(7),
        Branch => out.byte(8),
        ReturnDeliver => out.byte(9),
        Terminal => out.byte(10),
    }
}
