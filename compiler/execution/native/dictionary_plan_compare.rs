//! Correspondence of a decoded dictionary plan with independently checked
//! live source facts. No wire digest confers source or approval authority.

use super::{
    admit::AdmittedAttempt,
    canonical::{self, Writer},
    carrier::{SCHEDULE, SCHEDULE_ID},
    compute_join_budget::Budget,
    dictionary_plan_decode::Decoded,
    fixture::Fixture,
    plan::{self, CutKind, NativePlanV1, StaticMaxima},
    sha256::Stream,
};
use crate::{execution::ExecutionError, hir::FunctionId};

const ASSOCIATION: &str = "N1 dictionary plan semantic association";
const SOURCE_TABLES: &str = "N1 dictionary plan semantic source tables";
const FUNCTIONS: &str = "N1 dictionary plan semantic functions";
const EDGES: &str = "N1 dictionary plan semantic edges";
const OPERATIONS: &str = "N1 dictionary plan semantic operations";
const QUALIFICATION: &str = "N1 dictionary plan semantic qualification";
const RELATIONSHIPS: &str = "N1 dictionary plan semantic relationships";
const DEPTHS: &str = "N1 dictionary plan semantic depths";
const GEOMETRY: &str = "N1 dictionary plan semantic geometry";
const ORDINARY_SUFFIXES: &str = "N1 dictionary plan semantic ordinary suffixes";
const QUALIFIED_SUFFIXES: &str = "N1 dictionary plan semantic qualified suffixes";
const MAXIMA: &str = "N1 dictionary plan semantic maxima";
const QUALIFIED: usize = 8;
const COMPUTE: FunctionId = FunctionId(2);

type Result<T> = std::result::Result<T, ExecutionError>;
type Charge<'a> = &'a dyn Fn(usize) -> Result<()>;

/// The caller holds the original opaque approval and has independently
/// checked the typed owner, chronology and maxima against the approved MIR.
/// Only the structural decoder may supply a decoded object. Its dictionary
/// order, extent, references and all bounded encodings are already checked;
/// this comparison establishes the content and source origin of every byte.
pub(super) fn check(
    decoded: &Decoded<'_, '_>,
    admitted: &AdmittedAttempt<'_, '_>,
    candidate: &NativePlanV1<'_>,
    geometry_order: &[usize],
    maxima: StaticMaxima,
    budget: &Budget<'_, '_, '_>,
) -> Result<()> {
    let attempt = admitted.attempt();
    budget.require_attempt(attempt)?;
    check_held(decoded, admitted, candidate, geometry_order, maxima, budget)
        .map_err(|error| attempt.fail(error))
}

fn check_held(
    decoded: &Decoded<'_, '_>,
    admitted: &AdmittedAttempt<'_, '_>,
    candidate: &NativePlanV1<'_>,
    geometry_order: &[usize],
    maxima: StaticMaxima,
    budget: &Budget<'_, '_, '_>,
) -> Result<()> {
    let attempt = admitted.attempt();
    let original = admitted.contract();
    attempt.require_executable(original.executable)?;
    budget.work(5)?;
    if !std::ptr::eq(candidate.fixture, attempt.fixture())
        || !std::ptr::eq(candidate.executable, original.executable)
        || candidate.root != COMPUTE
        || original.entry() != COMPUTE
        || attempt.root() != COMPUTE
    {
        return Err(ExecutionError::integrity(ASSOCIATION));
    }

    let charge = |units| budget.work(units);
    let field = |tag: u8, reason: &'static str| -> Result<_> {
        let section = decoded
            .section(tag)
            .ok_or_else(|| ExecutionError::integrity(reason))?;
        Ok(WireFields::new(section, &charge, reason))
    };
    association(&mut field(1, ASSOCIATION)?, admitted, candidate, budget)?;
    field(2, SOURCE_TABLES)?
        .entire(|writer| canonical::source_tables(writer, &original.executable.program))?;
    field(3, FUNCTIONS)?.entire(|writer| {
        writer.index(candidate.functions.len())?;
        for function in &candidate.functions {
            canonical::function(writer, function)?;
        }
        Ok(())
    })?;
    field(4, EDGES)?.entire(|writer| canonical::write_edges(writer, &candidate.edges))?;
    operation_fields(&mut field(5, OPERATIONS)?, candidate)?;
    field(6, QUALIFICATION)?
        .entire(|writer| plan::compute_loop_next::write_occurrence_binding(candidate, writer))?;
    field(7, RELATIONSHIPS)?
        .entire(|writer| canonical::write_relationships(writer, &candidate.relationships))?;
    depth_fields(&mut field(8, DEPTHS)?, candidate)?;
    geometry_fields(decoded, candidate, geometry_order, &charge)?;
    field(11, ORDINARY_SUFFIXES)?.entire(|writer| {
        writer.index(candidate.limit_suffixes.len())?;
        for suffix in &candidate.limit_suffixes {
            canonical::limit_suffix(writer, suffix)?;
        }
        Ok(())
    })?;
    field(12, QUALIFIED_SUFFIXES)?
        .entire(|writer| plan::compute_loop_next::write_occurrence_suffixes(candidate, writer))?;
    field(13, MAXIMA)?.entire(|writer| canonical::static_maxima(writer, maxima))
}

struct WireFields<'a, 'm> {
    remaining: &'a [u8],
    charge: Charge<'m>,
    reason: &'static str,
}

impl<'a, 'm> WireFields<'a, 'm> {
    fn new(bytes: &'a [u8], charge: Charge<'m>, reason: &'static str) -> Self {
        Self {
            remaining: bytes,
            charge,
            reason,
        }
    }

    fn error(&self) -> ExecutionError {
        ExecutionError::integrity(self.reason)
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        if size > self.remaining.len() {
            (self.charge)(1)?;
            return Err(self.error());
        }
        (self.charge)(size + 1)?;
        let (field, rest) = self.remaining.split_at(size);
        self.remaining = rest;
        Ok(field)
    }

    fn u16(&mut self) -> Result<u16> {
        let field = self.take(2)?.try_into().map_err(|_| self.error())?;
        Ok(u16::from_le_bytes(field))
    }

    fn u32(&mut self) -> Result<u32> {
        let field = self.take(4)?.try_into().map_err(|_| self.error())?;
        Ok(u32::from_le_bytes(field))
    }

    fn expect(&mut self, origin: &[u8]) -> Result<()> {
        if self.take(origin.len())? != origin {
            return Err(self.error());
        }
        Ok(())
    }

    fn compare(&mut self, origin: impl FnOnce(&mut Writer<'_>) -> Result<()>) -> Result<()> {
        let charge = self.charge;
        let mut match_field = |bytes: &[u8]| self.expect(bytes);
        origin(&mut Writer::streaming_metered(&mut match_field, charge))
    }

    fn entire(mut self, origin: impl FnOnce(&mut Writer<'_>) -> Result<()>) -> Result<()> {
        self.compare(origin)?;
        self.closed()
    }

    fn closed(&self) -> Result<()> {
        (self.charge)(1)?;
        if self.remaining.is_empty() {
            Ok(())
        } else {
            Err(self.error())
        }
    }
}

fn operation_fields(frame: &mut WireFields<'_, '_>, candidate: &NativePlanV1<'_>) -> Result<()> {
    let count = candidate.operations.len();
    if usize::try_from(frame.u32()?).ok() != Some(count) {
        return Err(frame.error());
    }
    for (position, operation) in candidate.operations.iter().enumerate() {
        (frame.charge)(1)?;
        let qualified = position == QUALIFIED;
        frame.expect(&[if qualified { 2 } else { 1 }])?;
        let width = usize::from(frame.u16()?);
        let row = frame.take(width)?;
        let reason = if qualified { QUALIFICATION } else { OPERATIONS };
        let mut fields = WireFields::new(row, frame.charge, reason);
        fields.compare(|writer| canonical::operation_identity(writer, operation))?;
        if qualified {
            for occurrence in [1, 2] {
                let variant = candidate
                    .operation_facts_at(position, occurrence)
                    .ok_or_else(|| fields.error())?;
                let body_width = usize::from(fields.u16()?);
                let body = fields.take(body_width)?;
                WireFields::new(body, frame.charge, reason)
                    .entire(|writer| canonical::operation_facts(writer, variant))?;
            }
            fields.closed()?;
        } else {
            let facts = operation.facts.as_ref().ok_or_else(|| fields.error())?;
            fields.entire(|writer| canonical::operation_facts(writer, facts))?;
        }
    }
    frame.closed()
}

fn depth_fields(frame: &mut WireFields<'_, '_>, candidate: &NativePlanV1<'_>) -> Result<()> {
    let declared = frame.u32()?;
    let mut seen = 0u32;
    for (position, _) in candidate.operations.iter().enumerate() {
        (frame.charge)(1)?;
        let encounters: &[u32] = if position == QUALIFIED { &[1, 2] } else { &[1] };
        for &occurrence in encounters {
            let facts = candidate
                .operation_facts_at(position, occurrence)
                .ok_or_else(|| frame.error())?;
            for (index, step) in facts.template.iter().enumerate() {
                (frame.charge)(1)?;
                let (kind, offset) = match step.cut {
                    Some(CutKind::CallDepth) => (1, 84),
                    Some(CutKind::ExpressionDepth) => (2, 92),
                    _ => continue,
                };
                if position == QUALIFIED {
                    return Err(frame.error());
                }
                frame.compare(|writer| {
                    writer.index(position)?;
                    writer.index(index)?;
                    writer.byte(kind)?;
                    writer.u32(offset)
                })?;
                seen = seen.checked_add(1).ok_or_else(|| frame.error())?;
            }
        }
    }
    if seen != declared {
        return Err(frame.error());
    }
    frame.closed()
}

fn geometry_fields(
    decoded: &Decoded<'_, '_>,
    candidate: &NativePlanV1<'_>,
    order: &[usize],
    charge: Charge<'_>,
) -> Result<()> {
    let error = || ExecutionError::integrity(GEOMETRY);
    let rows = decoded.geometry();
    charge(2)?;
    if rows.len() != order.len() || rows.len() != candidate.geometry.len() {
        return Err(error());
    }
    for (row, &index) in rows.iter().zip(order) {
        charge(4)?;
        let cut = candidate.geometry.get(index).ok_or_else(error)?;
        if usize::try_from(row.operation).ok() != Some(cut.operation)
            || row.occurrence != cut.occurrence
            || row.cut_ordinal != cut.cut_ordinal
        {
            return Err(error());
        }
        // Compare the reconstructible legacy geometry row without allocating
        // either a reconstructed copy or a replacement dictionary. The body
        // is the decoder's exact view through the original typed reference.
        let mut key = WireFields::new(row.key_bytes, charge, GEOMETRY);
        let mut body = WireFields::new(row.body, charge, GEOMETRY);
        {
            let mut match_row = |data: &[u8]| {
                let key_bytes = key.remaining.len().min(data.len());
                if key_bytes != 0 {
                    key.expect(&data[..key_bytes])?;
                }
                if key_bytes != data.len() {
                    body.expect(&data[key_bytes..])?;
                }
                Ok(())
            };
            canonical::geometry_cut(&mut Writer::streaming_metered(&mut match_row, charge), cut)?;
        }
        key.closed()?;
        body.closed()?;
    }
    Ok(())
}

fn association(
    frame: &mut WireFields<'_, '_>,
    admitted: &AdmittedAttempt<'_, '_>,
    candidate: &NativePlanV1<'_>,
    budget: &Budget<'_, '_, '_>,
) -> Result<()> {
    // Hashes in this frame identify the original held authority. Every
    // section encoding source-semantic content is still compared directly.
    budget.work(8 + 64 + 2 + 64)?;
    let mut scratch = budget.boxed(AssociationHash {
        stream: Stream::new(),
        words: [0; 64],
        size: 0,
    })?;
    let fixture = scratch.digest(budget, |writer| writer.bytes(Fixture::frozen_bytes()))?;
    let contract = scratch.digest(budget, |writer| {
        canonical::write_approved_contract_record(writer, candidate, admitted.contract(), &fixture)
    })?;
    frame.expect(&fixture)?;
    frame.expect(&contract)?;
    frame.expect(&[1, 2, 1])?;
    let schedule_id = u32::try_from(SCHEDULE_ID).map_err(|_| frame.error())?;
    frame.expect(&schedule_id.to_le_bytes())?;

    let compatibility = admitted.contract().schedule();
    for (expected, quantity) in SCHEDULE.into_iter().zip(compatibility.quantities()) {
        budget.work(1)?;
        let quantity = u64::try_from(quantity).map_err(|_| frame.error())?;
        if expected != quantity {
            return Err(frame.error());
        }
        frame.expect(&quantity.to_le_bytes())?;
    }
    frame.closed()
}

#[derive(Clone, Copy)]
struct AssociationHash {
    stream: Stream,
    words: [u32; 64],
    size: usize,
}

impl AssociationHash {
    fn digest(
        &mut self,
        budget: &Budget<'_, '_, '_>,
        write: impl FnOnce(&mut Writer<'_>) -> Result<()>,
    ) -> Result<[u8; 32]> {
        let invalid = || ExecutionError::integrity(ASSOCIATION);
        budget.work(8 + 64 + 2)?;
        self.stream = Stream::new();
        self.size = 0;
        let charge = |units| budget.work(units);
        {
            let mut hash = |bytes: &[u8]| {
                let next = self.size.checked_add(bytes.len()).ok_or_else(invalid)?;
                let blocks = next / 64 - self.size / 64;
                let cost = blocks
                    .checked_mul(Stream::BLOCK_WORK)
                    .and_then(|work| work.checked_add(bytes.len()))
                    .ok_or_else(invalid)?;
                budget.work(cost)?;
                self.stream.update_with_scratch(bytes, &mut self.words);
                self.size = next;
                Ok(())
            };
            write(&mut Writer::streaming_metered(&mut hash, &charge))?;
        }
        let remainder = self.size % 64;
        let blocks = if remainder < 56 { 1 } else { 2 };
        budget.work(blocks * (64 + Stream::BLOCK_WORK) - remainder + 32)?;
        let bits = u64::try_from(self.size)
            .ok()
            .and_then(|size| size.checked_mul(8))
            .ok_or_else(invalid)?;
        Ok(self.stream.finish_with_scratch(bits, &mut self.words))
    }
}
