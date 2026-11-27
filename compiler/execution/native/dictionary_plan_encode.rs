//! BWN1DCT1 encoding for the checked Restricted C compute proposal.

use std::cmp::Ordering;

use super::{
    admit::AdmittedAttempt,
    canonical::{self, Writer},
    carrier::{SCHEDULE, SCHEDULE_ID},
    compute_join_budget::{Budget, Buffer},
    fixture::Fixture,
    plan::{self, Backend, CutKind, NativeMode, NativePlanV1, StaticMaxima, Target},
    sha256::Stream,
};
use crate::{
    execution::{ErrorKind, ExecutionError},
    hir::FunctionId,
};

pub(super) const CAP: usize = 65_536;
const PREFIX: usize = 21;
const FRAME_BYTES: usize = 5;
const FRAMES: usize = 13;
const GEOMETRY_DOMAIN: u8 = 9;
const BODY_BYTES: usize = 188;
const GEOMETRY_ROW_BYTES: usize = 3 * 10 + BODY_BYTES;
const QUALIFIED_OPERATION: usize = 8;
const SOURCE_ROOT: FunctionId = FunctionId(2);

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 dictionary plan encoding")
}

fn aggregate_limit() -> ExecutionError {
    ExecutionError::new(
        ErrorKind::ConfiguredLimit("N1 dictionary plan aggregate"),
        super::super::START,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Profile {
    pub(super) target: Target,
    pub(super) backend: Backend,
    pub(super) mode: NativeMode,
}

impl Profile {
    pub(super) const RESTRICTED_COMPUTE: Self = Self {
        target: Target::X86_64LinuxSysV,
        backend: Backend::RestrictedC,
        mode: NativeMode::Unoptimized,
    };
}

pub(super) struct Encoded<'b> {
    bytes: Buffer<'b, u8>,
    digest: [u8; 32],
}

impl Encoded<'_> {
    pub(super) fn bytes(&self) -> &[u8] {
        self.bytes.as_slice()
    }

    pub(super) fn digest(&self) -> [u8; 32] {
        self.digest
    }
}

/// Only an admitted live owner and its checked chronological geometry order
/// may reach this writer. All scratch and the returned bytes are scoped to
/// that attempt. The result cannot act as an approval or validated plan.
pub(super) fn encode<'b>(
    admitted: &AdmittedAttempt<'_, '_>,
    candidate: &NativePlanV1<'_>,
    geometry_order: &[usize],
    maxima: StaticMaxima,
    profile: Profile,
    cap: usize,
    budget: &'b Budget<'_, '_, '_>,
) -> Result<Encoded<'b>, ExecutionError> {
    let attempt = admitted.attempt();
    // A foreign caller does not gain authority to latch an error on this
    // attempt merely by supplying a different attempt's budget.
    budget.require_attempt(attempt)?;
    encode_checked(
        admitted,
        candidate,
        geometry_order,
        maxima,
        profile,
        cap,
        budget,
    )
    .map_err(|error| attempt.fail(error))
}

fn encode_checked<'b>(
    admitted: &AdmittedAttempt<'_, '_>,
    candidate: &NativePlanV1<'_>,
    geometry_order: &[usize],
    maxima: StaticMaxima,
    profile: Profile,
    cap: usize,
    budget: &'b Budget<'_, '_, '_>,
) -> Result<Encoded<'b>, ExecutionError> {
    let attempt = admitted.attempt();
    let original = admitted.contract();
    attempt.require_executable(original.executable)?;
    budget.work(12)?;
    if profile != Profile::RESTRICTED_COMPUTE
        || candidate.root != SOURCE_ROOT
        || original.entry() != SOURCE_ROOT
        || candidate.root != attempt.root()
        || !std::ptr::eq(candidate.fixture, attempt.fixture())
        || !std::ptr::eq(candidate.executable, original.executable)
        || candidate.functions.len() != 3
        || candidate.operations.len() != 40
        || candidate.geometry.len() != 1_425
        || geometry_order.len() != candidate.geometry.len()
        || candidate.limit_suffixes.len() != 111
        || candidate.next_let_qualification() != Some((QUALIFIED_OPERATION, 64, [9, 10], 6))
    {
        return Err(invalid());
    }

    let compatibility = original.schedule();
    let mut schedule = compatibility.quantities();
    let mut quantities = [0; SCHEDULE.len()];
    for (expected, actual) in SCHEDULE.into_iter().zip(&mut quantities) {
        budget.work(1)?;
        *actual = u64::try_from(schedule.next().ok_or_else(invalid)?).map_err(|_| invalid())?;
        if *actual != expected {
            return Err(invalid());
        }
    }

    budget.work(8 + 64 + 2 + 64)?;
    let mut hash = budget.boxed(HashScratch {
        stream: Stream::new(),
        words: [0; 64],
        bytes: 0,
    })?;
    let fixture_hash = hash.hash(budget, |writer| writer.bytes(Fixture::frozen_bytes()))?;
    let contract_hash = hash.hash(budget, |writer| {
        canonical::write_approved_contract_record(writer, candidate, original, &fixture_hash)
    })?;
    let geometry = prepare_geometry(candidate, geometry_order, budget)?;
    let (measures, operations_length) = measure_operations(candidate, budget)?;
    let depth_sites = collect_depth_sites(candidate, budget)?;
    budget.work(64 + quantities.len() + 8)?;
    let records = Frames {
        candidate,
        geometry_order,
        maxima,
        fixture_hash,
        contract_hash,
        quantities,
        geometry,
        measures,
        depth_sites,
    };

    let mut payloads = [0; FRAMES];
    for (index, length) in payloads.iter_mut().enumerate() {
        budget.work(1)?;
        *length = if index == 4 {
            operations_length
        } else {
            measure(budget, |writer| records.write(index, writer))?
        };
    }
    budget.work(FRAMES + 1)?;
    let total = aggregate_size(payloads, cap)?;
    let mut bytes = budget.buffer::<u8>(total)?;
    let realized = {
        let work = |units| budget.work(units);
        let mut sink = |data: &[u8]| bytes.extend_from_slice(data);
        let mut writer = Writer::streaming_metered(&mut sink, &work);
        writer.bytes(b"BWN1DCT1")?;
        writer.u32(2)?;
        writer.index(candidate.root.0)?;
        writer.index(total)?;
        writer.byte(u8::try_from(FRAMES).map_err(|_| invalid())?)?;
        for (index, length) in payloads.into_iter().enumerate() {
            writer.byte(u8::try_from(index + 1).map_err(|_| invalid())?)?;
            writer.index(length)?;
            write_sized(&mut writer, length, |writer| records.write(index, writer))?;
        }
        writer.offset()?
    };
    budget.work(1)?;
    if realized != total || bytes.len() != total {
        return Err(invalid());
    }
    let digest = hash.hash(budget, |writer| writer.bytes(bytes.as_slice()))?;
    budget.work(32)?;
    Ok(Encoded { bytes, digest })
}

fn measure(
    budget: &Budget<'_, '_, '_>,
    encode: impl FnOnce(&mut Writer<'_>) -> Result<(), ExecutionError>,
) -> Result<usize, ExecutionError> {
    let work = |units| budget.work(units);
    let mut sink = |_: &[u8]| Ok(());
    let mut writer = Writer::streaming_metered(&mut sink, &work);
    encode(&mut writer)?;
    writer.offset()
}

fn write_sized(
    writer: &mut Writer<'_>,
    length: usize,
    encode: impl FnOnce(&mut Writer<'_>) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    let start = writer.offset()?;
    encode(writer)?;
    let end = writer.offset()?;
    if end.checked_sub(start) != Some(length) {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn aggregate_size(
    payloads: [usize; FRAMES],
    cap: usize,
) -> Result<usize, ExecutionError> {
    if cap > CAP {
        return Err(aggregate_limit());
    }
    let total = payloads.into_iter().try_fold(PREFIX, |size, payload| {
        size.checked_add(FRAME_BYTES)
            .and_then(|size| size.checked_add(payload))
            .filter(|size| *size <= cap)
            .ok_or_else(aggregate_limit)
    })?;
    Ok(total)
}

#[derive(Clone, Copy)]
struct OperationMeasure {
    payload: u16,
    qualified: [u16; 2],
}

fn measure_operations<'b>(
    plan: &NativePlanV1<'_>,
    budget: &'b Budget<'_, '_, '_>,
) -> Result<(Buffer<'b, OperationMeasure>, usize), ExecutionError> {
    let mut measures = budget.buffer(plan.operations.len())?;
    let mut total = 4usize;
    for (index, operation) in plan.operations.iter().enumerate() {
        budget.work(1)?;
        let mut variants = [0; 2];
        let size = if index == QUALIFIED_OPERATION {
            if operation.facts.is_some() {
                return Err(invalid());
            }
            let mut size = measure(budget, |writer| {
                canonical::operation_identity(writer, operation)
            })?;
            for (occurrence, length) in [1, 2].into_iter().zip(&mut variants) {
                let facts = plan
                    .operation_facts_at(index, occurrence)
                    .ok_or_else(invalid)?;
                let body = measure(budget, |writer| canonical::operation_facts(writer, facts))?;
                *length = u16::try_from(body).map_err(|_| invalid())?;
                size = size
                    .checked_add(2)
                    .and_then(|size| size.checked_add(body))
                    .ok_or_else(invalid)?;
            }
            size
        } else {
            measure(budget, |writer| canonical::operation(writer, operation))?
        };
        let payload = u16::try_from(size).map_err(|_| invalid())?;
        measures.push(OperationMeasure {
            payload,
            qualified: variants,
        })?;
        total = total
            .checked_add(3)
            .and_then(|total| total.checked_add(size))
            .ok_or_else(aggregate_limit)?;
    }
    Ok((measures, total))
}

#[derive(Clone, Copy)]
struct DepthSite {
    operation: usize,
    template: usize,
    kind: u8,
    offset: u32,
}

fn collect_depth_sites<'b>(
    plan: &NativePlanV1<'_>,
    budget: &'b Budget<'_, '_, '_>,
) -> Result<Buffer<'b, DepthSite>, ExecutionError> {
    let mut depth_sites = budget.buffer(64)?;
    for (operation, owner) in plan.operations.iter().enumerate() {
        budget.work(1)?;
        if operation == QUALIFIED_OPERATION {
            for occurrence in [1, 2] {
                let facts = plan
                    .operation_facts_at(operation, occurrence)
                    .ok_or_else(invalid)?;
                for step in &facts.template {
                    budget.work(1)?;
                    if matches!(
                        step.cut,
                        Some(CutKind::CallDepth | CutKind::ExpressionDepth)
                    ) {
                        return Err(invalid());
                    }
                }
            }
            continue;
        }
        let facts = owner.facts.as_ref().ok_or_else(invalid)?;
        for (template, step) in facts.template.iter().enumerate() {
            budget.work(1)?;
            let (kind, offset) = match step.cut {
                Some(CutKind::CallDepth) => (1, 84),
                Some(CutKind::ExpressionDepth) => (2, 92),
                _ => continue,
            };
            if depth_sites.len() == 64 {
                return Err(invalid());
            }
            depth_sites.push(DepthSite {
                operation,
                template,
                kind,
                offset,
            })?;
        }
    }
    Ok(depth_sites)
}

#[derive(Clone, Copy)]
struct Body {
    start: u32,
    length: u16,
    rank: u16,
}

impl Body {
    fn bytes(self, pool: &[u8]) -> Result<&[u8], ExecutionError> {
        let start = usize::try_from(self.start).map_err(|_| invalid())?;
        let end = start
            .checked_add(usize::from(self.length))
            .ok_or_else(invalid)?;
        pool.get(start..end).ok_or_else(invalid)
    }
}

struct Geometry<'b> {
    pool: Buffer<'b, u8>,
    bodies: Buffer<'b, Body>,
    references: Buffer<'b, u16>,
    unique: usize,
}

fn uleb_length(value: u64) -> usize {
    (64 - value.leading_zeros()).div_ceil(7).max(1) as usize
}

fn prepare_geometry<'b>(
    plan: &NativePlanV1<'_>,
    order: &[usize],
    budget: &'b Budget<'_, '_, '_>,
) -> Result<Geometry<'b>, ExecutionError> {
    let count = order.len();
    let maximum_pool = count.checked_mul(BODY_BYTES).ok_or_else(invalid)?;
    let mut pool = budget.buffer(maximum_pool)?;
    let mut bodies = budget.buffer(count)?;
    let mut reference = budget.buffer(count)?;
    for _ in order {
        reference.push(u16::MAX)?;
    }

    budget.work(GEOMETRY_ROW_BYTES)?;
    let mut row = [0; GEOMETRY_ROW_BYTES];
    let work = |units| budget.work(units);
    for (rank, &index) in order.iter().enumerate() {
        budget.work(4)?;
        let seen = reference
            .as_mut_slice()
            .get_mut(index)
            .ok_or_else(invalid)?;
        if *seen != u16::MAX {
            return Err(invalid());
        }
        *seen = 0;
        let cut = plan.geometry.get(index).ok_or_else(invalid)?;
        if cut.operation >= plan.operations.len() || !(1..=65).contains(&cut.occurrence) {
            return Err(invalid());
        }
        let mut copied = 0usize;
        {
            let mut sink = |data: &[u8]| {
                budget.work(data.len())?;
                let end = copied.checked_add(data.len()).ok_or_else(invalid)?;
                row.get_mut(copied..end)
                    .ok_or_else(invalid)?
                    .copy_from_slice(data);
                copied = end;
                Ok(())
            };
            let mut writer = Writer::streaming_metered(&mut sink, &work);
            canonical::geometry_cut(&mut writer, cut)?;
        }
        budget.work(3)?;
        let key_size = uleb_length(u64::try_from(cut.operation).map_err(|_| invalid())?)
            + uleb_length(u64::from(cut.occurrence))
            + uleb_length(u64::from(cut.cut_ordinal));
        let body = row.get(key_size..copied).ok_or_else(invalid)?;
        if !(10..=BODY_BYTES).contains(&body.len()) {
            return Err(invalid());
        }
        let start = u32::try_from(pool.len()).map_err(|_| invalid())?;
        pool.extend_from_slice(body)?;
        bodies.push(Body {
            start,
            length: u16::try_from(body.len()).map_err(|_| invalid())?,
            rank: u16::try_from(rank).map_err(|_| invalid())?,
        })?;
    }

    let mut sorted = merge_bodies(bodies, pool.as_slice(), budget)?;
    let mut unique = 0usize;
    for ordinal in 0..count {
        budget.work(1)?;
        let row = sorted.as_slice()[ordinal];
        let equal = if unique == 0 {
            false
        } else {
            body_order(
                &row,
                &sorted.as_slice()[unique - 1],
                pool.as_slice(),
                budget,
            )? == Ordering::Equal
        };
        if !equal {
            budget.work(1)?;
            sorted.as_mut_slice()[unique] = row;
            unique += 1;
        }
        budget.work(1)?;
        reference.as_mut_slice()[usize::from(row.rank)] =
            u16::try_from(unique - 1).map_err(|_| invalid())?;
    }
    Ok(Geometry {
        pool,
        bodies: sorted,
        references: reference,
        unique,
    })
}

fn body_order(
    lhs: &Body,
    rhs: &Body,
    pool: &[u8],
    budget: &Budget<'_, '_, '_>,
) -> Result<Ordering, ExecutionError> {
    budget.work(1 + usize::from(lhs.length.min(rhs.length)))?;
    Ok(lhs.bytes(pool)?.cmp(rhs.bytes(pool)?))
}

/// Charged iterative merge sort. Every comparison is paid before it reads
/// the body bytes. Both descriptor buffers use the same construction scope.
fn merge_bodies<'b>(
    mut rows: Buffer<'b, Body>,
    pool: &[u8],
    budget: &'b Budget<'_, '_, '_>,
) -> Result<Buffer<'b, Body>, ExecutionError> {
    let count = rows.len();
    let mut scratch = budget.buffer(count)?;
    scratch.extend_from_slice(rows.as_slice())?;
    let mut width = 1usize;
    while width < count {
        let pass = width.checked_mul(2).ok_or_else(invalid)?;
        for start in (0..count).step_by(pass) {
            budget.work(1)?;
            let middle = start.checked_add(width).ok_or_else(invalid)?.min(count);
            let end = start.checked_add(pass).ok_or_else(invalid)?.min(count);
            let (mut left, mut right) = (start, middle);
            let source = rows.as_slice();
            for target in &mut scratch.as_mut_slice()[start..end] {
                budget.work(1)?;
                if left < middle
                    && (right == end
                        || body_order(&source[left], &source[right], pool, budget)?
                            != Ordering::Greater)
                {
                    *target = source[left];
                    left += 1;
                } else {
                    *target = source[right];
                    right += 1;
                }
            }
        }
        std::mem::swap(&mut rows, &mut scratch);
        width = pass;
    }
    Ok(rows)
}

struct Frames<'p, 'a, 'b> {
    candidate: &'p NativePlanV1<'a>,
    geometry_order: &'p [usize],
    maxima: StaticMaxima,
    fixture_hash: [u8; 32],
    contract_hash: [u8; 32],
    quantities: [u64; 8],
    geometry: Geometry<'b>,
    measures: Buffer<'b, OperationMeasure>,
    depth_sites: Buffer<'b, DepthSite>,
}

impl Frames<'_, '_, '_> {
    fn write(&self, index: usize, writer: &mut Writer<'_>) -> Result<(), ExecutionError> {
        let plan = self.candidate;
        match index {
            0 => {
                writer.bytes(&self.fixture_hash)?;
                writer.bytes(&self.contract_hash)?;
                writer.bytes(&[1, 2, 1])?;
                writer.u32(u32::try_from(SCHEDULE_ID).map_err(|_| invalid())?)?;
                for quantity in self.quantities {
                    writer.u64(quantity)?;
                }
            }
            1 => canonical::source_tables(writer, &plan.executable.program)?,
            2 => {
                writer.index(plan.functions.len())?;
                for function in &plan.functions {
                    canonical::function(writer, function)?;
                }
            }
            3 => canonical::write_edges(writer, &plan.edges)?,
            4 => self.write_operations(writer)?,
            5 => plan::compute_loop_next::write_occurrence_binding(plan, writer)?,
            6 => canonical::write_relationships(writer, &plan.relationships)?,
            7 => {
                writer.index(self.depth_sites.len())?;
                for row in self.depth_sites.as_slice() {
                    writer.index(row.operation)?;
                    writer.index(row.template)?;
                    writer.byte(row.kind)?;
                    writer.u32(row.offset)?;
                }
            }
            8 => {
                writer.u16(u16::try_from(self.geometry.unique).map_err(|_| invalid())?)?;
                for row in &self.geometry.bodies.as_slice()[..self.geometry.unique] {
                    writer.u16(row.length)?;
                    writer.bytes(row.bytes(self.geometry.pool.as_slice())?)?;
                }
            }
            9 => {
                writer.u16(u16::try_from(self.geometry_order.len()).map_err(|_| invalid())?)?;
                for (&index, &reference) in self
                    .geometry_order
                    .iter()
                    .zip(self.geometry.references.as_slice())
                {
                    writer.work(1)?;
                    let cut = plan.geometry.get(index).ok_or_else(invalid)?;
                    writer.var_u64(u64::try_from(cut.operation).map_err(|_| invalid())?)?;
                    writer.var_u64(u64::from(cut.occurrence))?;
                    writer.var_u64(u64::from(cut.cut_ordinal))?;
                    writer.byte(GEOMETRY_DOMAIN)?;
                    writer.u16(reference)?;
                }
            }
            10 => {
                writer.index(plan.limit_suffixes.len())?;
                for suffix in &plan.limit_suffixes {
                    canonical::limit_suffix(writer, suffix)?;
                }
            }
            11 => plan::compute_loop_next::write_occurrence_suffixes(plan, writer)?,
            12 => canonical::static_maxima(writer, self.maxima)?,
            _ => return Err(invalid()),
        }
        Ok(())
    }

    fn write_operations(&self, writer: &mut Writer<'_>) -> Result<(), ExecutionError> {
        let plan = self.candidate;
        writer.index(plan.operations.len())?;
        for (index, (operation, length)) in plan
            .operations
            .iter()
            .zip(self.measures.as_slice())
            .enumerate()
        {
            writer.work(1)?;
            let qualified = index == QUALIFIED_OPERATION;
            writer.byte(if qualified { 2 } else { 1 })?;
            writer.u16(length.payload)?;
            write_sized(writer, usize::from(length.payload), |writer| {
                if !qualified {
                    return canonical::operation(writer, operation);
                }
                canonical::operation_identity(writer, operation)?;
                for (occurrence, size) in [1, 2].into_iter().zip(length.qualified) {
                    let facts = plan
                        .operation_facts_at(index, occurrence)
                        .ok_or_else(invalid)?;
                    writer.u16(size)?;
                    write_sized(writer, usize::from(size), |writer| {
                        canonical::operation_facts(writer, facts)
                    })?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct HashScratch {
    stream: Stream,
    words: [u32; 64],
    bytes: usize,
}

impl HashScratch {
    fn hash(
        &mut self,
        budget: &Budget<'_, '_, '_>,
        encode: impl FnOnce(&mut Writer<'_>) -> Result<(), ExecutionError>,
    ) -> Result<[u8; 32], ExecutionError> {
        budget.work(8 + 64 + 2)?;
        self.stream = Stream::new();
        self.bytes = 0;
        {
            let work = |units| budget.work(units);
            let mut sink = |data: &[u8]| {
                let next = self.bytes.checked_add(data.len()).ok_or_else(invalid)?;
                let blocks = next / 64 - self.bytes / 64;
                let cost = blocks
                    .checked_mul(Stream::BLOCK_WORK)
                    .and_then(|work| work.checked_add(data.len()))
                    .ok_or_else(invalid)?;
                budget.work(cost)?;
                self.stream.update_with_scratch(data, &mut self.words);
                self.bytes = next;
                Ok(())
            };
            encode(&mut Writer::streaming_metered(&mut sink, &work))?;
        }
        let remainder = self.bytes % 64;
        let blocks = if remainder < 56 { 1 } else { 2 };
        budget.work(blocks * (64 + Stream::BLOCK_WORK) - remainder + 32)?;
        let bits = u64::try_from(self.bytes)
            .ok()
            .and_then(|size| size.checked_mul(8))
            .ok_or_else(invalid)?;
        Ok(self.stream.finish_with_scratch(bits, &mut self.words))
    }
}

#[test]
fn dictionary_plan_encode_checks_single_aggregate_ceiling_and_overflow() {
    let mut frames = [1; FRAMES];
    frames[0] = CAP - PREFIX - FRAME_BYTES * FRAMES - (FRAMES - 1);
    assert_eq!(aggregate_size(frames, CAP), Ok(CAP));
    assert!(aggregate_size(frames, CAP - 1).is_err());
    frames[0] += 1;
    assert_eq!(aggregate_size(frames, CAP), Err(aggregate_limit()));
    assert!(aggregate_size(frames, CAP + 1).is_err());
    frames[0] = usize::MAX;
    assert_eq!(aggregate_size(frames, CAP), Err(aggregate_limit()));
}
