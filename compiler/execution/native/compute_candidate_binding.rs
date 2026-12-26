//! Stable association of the private compute proposal with its retained source.
//! These diagnostic bytes cannot be used as a validated-plan or product hash.

use super::{
    admit::AdmittedAttempt,
    canonical::{self, Writer},
    compute_join_budget::{Budget, Buffer},
    fixture::{Attempt, Fixture},
    plan::{self, NativePlanV1},
    sha256::Stream,
    validate,
};
use crate::execution::{contract::Contract, ExecutionError};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 compute candidate evidence association")
}

fn encoding_boundary() -> ExecutionError {
    ExecutionError::integrity("N1 compute candidate encoding boundary")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EncodingStage {
    Fixture,
    Approval,
    Facts,
    Geometry,
    Suffixes,
    Record,
    Publication,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EncodingOffsets {
    pub(super) operations: usize,
    pub(super) qualified_operation: usize,
    /// Start of each `OperationFacts` body, before its fuel and depth fields.
    pub(super) first_template: usize,
    pub(super) reuse_template: usize,
    pub(super) after_qualified: usize,
    pub(super) binding: usize,
    pub(super) qualified_suffixes: usize,
}

pub(super) struct EncodedCompute<'a> {
    /// Existing approval, facts, geometry and suffix encodings, respectively.
    pub(super) sections: [&'a [u8]; 4],
    pub(super) digests: &'a [[u8; 32]; 4],
    pub(super) record: &'a [u8],
    pub(super) digest: [u8; 32],
    pub(super) offsets: EncodingOffsets,
}

pub(super) enum EncodingProbe<'a> {
    Stage(EncodingStage),
    ConstrainFacts(&'a mut bool),
    ConstrainRecord(&'a mut bool),
    DeclaredRecordLength(&'a mut usize),
    Published(EncodedCompute<'a>),
}

/// Encode the existing diagnostic v1 components directly from the already
/// checked live owner. The caller provides its checked chronological geometry
/// order and preserves the borrow through publication. No partial section or
/// seal leaves the shared cleanup scope.
pub(super) fn encode_scheduled_accounted(
    candidate: &NativePlanV1<'_>,
    admitted: &AdmittedAttempt<'_, '_>,
    geometry_order: &[usize],
    budget: &Budget<'_, '_, '_>,
    probe: &mut impl FnMut(EncodingProbe<'_>) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    budget.require_attempt(attempt)?;
    let original = admitted.contract();
    budget.work(1)?;
    if !std::ptr::eq(candidate.fixture, attempt.fixture())
        || !std::ptr::eq(candidate.executable, original.executable)
        || candidate.root != original.entry()
        || geometry_order.len() != candidate.geometry.len()
    {
        return Err(mismatch());
    }
    let qualified = qualification(candidate)?;

    probe(EncodingProbe::Stage(EncodingStage::Fixture))?;
    budget.work(Hash::INITIAL_WORK + 64)?;
    let mut hash = budget.boxed(Hash {
        stream: Stream::new(),
        words: [0; 64],
        bytes: 0,
    })?;
    let fixture_digest = hash.encode(budget, |writer| writer.bytes(Fixture::frozen_bytes()))?;

    probe(EncodingProbe::Stage(EncodingStage::Approval))?;
    let approval = encode_section(
        budget,
        &mut hash,
        |_| Ok(None),
        |writer| {
            canonical::write_approved_contract_record(writer, candidate, original, &fixture_digest)
        },
    )?;

    probe(EncodingProbe::Stage(EncodingStage::Facts))?;
    let facts = encode_section(
        budget,
        &mut hash,
        |length| {
            let mut constrain = false;
            probe(EncodingProbe::ConstrainFacts(&mut constrain))?;
            constrain_allocation(attempt, budget, length, constrain)
        },
        |writer| {
            canonical::write_edges(writer, &candidate.edges)?;
            canonical::write_relationships(writer, &candidate.relationships)?;
            writer.work(6)?;
            let mut offsets = FactOffsets::default();
            write_fact_rows(writer, candidate, qualified, Some(&mut offsets))?;
            Ok(offsets)
        },
    )?;

    probe(EncodingProbe::Stage(EncodingStage::Geometry))?;
    let geometry = encode_section(
        budget,
        &mut hash,
        |_| Ok(None),
        |writer| {
            writer.index(geometry_order.len())?;
            for &row in geometry_order {
                writer.work(1)?;
                canonical::geometry_cut(writer, candidate.geometry.get(row).ok_or_else(mismatch)?)?;
            }
            Ok(())
        },
    )?;

    probe(EncodingProbe::Stage(EncodingStage::Suffixes))?;
    let suffixes = encode_section(
        budget,
        &mut hash,
        |_| Ok(None),
        |writer| {
            write_fixed_suffixes(writer, candidate)?;
            let offset = writer.offset()?;
            plan::compute_loop_next::write_occurrence_suffixes(candidate, writer)?;
            Ok(offset)
        },
    )?;

    probe(EncodingProbe::Stage(EncodingStage::Record))?;
    budget.work(4 * 32)?;
    let digests = budget.boxed([
        approval.digest,
        facts.digest,
        geometry.digest,
        suffixes.digest,
    ])?;
    let mut declared = 0;
    let record = encode_section(
        budget,
        &mut hash,
        |length| {
            budget.work(1)?;
            declared = length;
            probe(EncodingProbe::DeclaredRecordLength(&mut declared))?;
            let mut constrain = false;
            probe(EncodingProbe::ConstrainRecord(&mut constrain))?;
            constrain_allocation(attempt, budget, length, constrain)
        },
        |writer| write_record(writer, original.entry().0, &digests),
    )?;

    probe(EncodingProbe::Stage(EncodingStage::Publication))?;
    budget.work(1)?;
    if record.bytes.len() != declared {
        return Err(encoding_boundary());
    }
    budget.work(4 + 7 + 32)?;
    let output = EncodedCompute {
        sections: [
            approval.bytes.as_slice(),
            facts.bytes.as_slice(),
            geometry.bytes.as_slice(),
            suffixes.bytes.as_slice(),
        ],
        digests: &digests,
        record: record.bytes.as_slice(),
        digest: record.digest,
        offsets: EncodingOffsets {
            operations: facts.witness.operations,
            qualified_operation: facts.witness.qualified_operation,
            first_template: facts.witness.first_template,
            reuse_template: facts.witness.reuse_template,
            after_qualified: facts.witness.after_qualified,
            binding: facts.witness.binding,
            qualified_suffixes: suffixes.witness,
        },
    };
    budget.work(1)?;
    probe(EncodingProbe::Published(output))?;
    Ok(())
}

struct EncodedSection<'a, T> {
    bytes: Buffer<'a, u8>,
    digest: [u8; 32],
    witness: T,
}

fn encode_section<'b, T: Eq>(
    budget: &'b Budget<'_, '_, '_>,
    hash: &mut Hash,
    before_allocation: impl FnOnce(usize) -> Result<Option<Buffer<'b, u8>>, ExecutionError>,
    encode: impl Fn(&mut Writer<'_>) -> Result<T, ExecutionError>,
) -> Result<EncodedSection<'b, T>, ExecutionError> {
    let work = |units| budget.work(units);
    let mut discard = |_: &[u8]| Ok(());
    let (length, measured) = {
        let mut writer = Writer::streaming_metered(&mut discard, &work);
        let measured = encode(&mut writer)?;
        (writer.offset()?, measured)
    };
    let _reservation = before_allocation(length)?;
    let mut bytes = budget.buffer(length)?;
    let witness = {
        let mut sink = |bytes_to_write: &[u8]| bytes.extend_from_slice(bytes_to_write);
        encode(&mut Writer::streaming_metered(&mut sink, &work))?
    };
    budget.work(1 + std::mem::size_of::<T>())?;
    if bytes.len() != length || witness != measured {
        return Err(encoding_boundary());
    }
    hash.reset(budget)?;
    hash.write(budget, bytes.as_slice())?;
    let digest = hash.finish(budget)?;
    Ok(EncodedSection {
        bytes,
        digest,
        witness,
    })
}

fn constrain_allocation<'b>(
    attempt: &Attempt<'_>,
    budget: &'b Budget<'_, '_, '_>,
    length: usize,
    constrain: bool,
) -> Result<Option<Buffer<'b, u8>>, ExecutionError> {
    if !constrain {
        return Ok(None);
    }
    budget.work(1)?;
    let room = length.checked_sub(1).ok_or_else(encoding_boundary)?;
    let spare = attempt
        .remaining()
        .1
        .checked_sub(room)
        .ok_or_else(encoding_boundary)?;
    Ok(Some(budget.buffer(spare)?))
}

/// Stream the existing diagnostic association from the caller's retained
/// admission, source correspondence and proposal. The hash does not seal the
/// candidate or confer native entry.
pub(super) fn digest_accounted(
    candidate: &NativePlanV1<'_>,
    admitted: &AdmittedAttempt<'_, '_>,
    budget: &Budget<'_, '_, '_>,
) -> Result<[u8; 32], ExecutionError> {
    let attempt = admitted.attempt();
    budget.require_attempt(attempt)?;
    budget.work(1)?;
    if !std::ptr::eq(candidate.fixture, attempt.fixture()) {
        return Err(mismatch());
    }
    budget.work(1)?;
    let original = admitted.contract();
    let root = original.entry();
    let function = original
        .executable
        .program
        .functions()
        .get(root.0)
        .ok_or_else(mismatch)?;
    let actual = function.name().as_bytes();
    let expected = b"compute";
    if function.id() != root || actual.len() != expected.len() {
        return Err(mismatch());
    }
    for (actual, expected) in actual.iter().zip(expected) {
        budget.work(1)?;
        if actual != expected {
            return Err(mismatch());
        }
    }
    validate::structural_approval_accounted(candidate, original, budget)?;
    validate::relationships_accounted(candidate, budget)?;
    validate::edges_accounted(candidate, original, budget)?;
    budget.work(1)?;
    let qualified = qualification(candidate)?;

    budget.work(Hash::INITIAL_WORK + 64)?;
    let mut hash = budget.boxed(Hash {
        stream: Stream::new(),
        words: [0; 64],
        bytes: 0,
    })?;
    budget.work(4 * 32)?;
    let mut digests = budget.boxed([[0; 32]; 4])?;

    budget.work(32)?;
    digests[0] = hash.encode(budget, |writer| writer.bytes(Fixture::frozen_bytes()))?;
    budget.work(32)?;
    digests[0] = hash.encode(budget, |writer| {
        canonical::write_approved_contract_record(writer, candidate, original, &digests[0])
    })?;
    budget.work(32)?;
    digests[1] = hash.encode(budget, |writer| {
        canonical::write_edges(writer, &candidate.edges)?;
        canonical::write_relationships(writer, &candidate.relationships)?;
        write_facts(writer, candidate, qualified)
    })?;
    budget.work(32)?;
    digests[2] = hash.encode(budget, |writer| write_geometry(writer, candidate))?;
    budget.work(32)?;
    digests[3] = hash.encode(budget, |writer| write_suffixes(writer, candidate))?;
    hash.encode(budget, |writer| write_record(writer, root.0, &digests))
}

#[derive(Clone, Copy)]
struct Hash {
    stream: Stream,
    words: [u32; 64],
    bytes: usize,
}

impl Hash {
    // Eight state words, its block and fill count, and the byte count.
    const INITIAL_WORK: usize = 8 + 64 + 1 + 1;

    fn encode(
        &mut self,
        budget: &Budget<'_, '_, '_>,
        encode: impl FnOnce(&mut Writer<'_>) -> Result<(), ExecutionError>,
    ) -> Result<[u8; 32], ExecutionError> {
        self.reset(budget)?;
        {
            let mut sink = |bytes: &[u8]| self.write(budget, bytes);
            let work = |units| budget.work(units);
            encode(&mut Writer::streaming_metered(&mut sink, &work))?;
        }
        self.finish(budget)
    }

    fn reset(&mut self, budget: &Budget<'_, '_, '_>) -> Result<(), ExecutionError> {
        budget.work(Self::INITIAL_WORK)?;
        self.stream = Stream::new();
        self.bytes = 0;
        Ok(())
    }

    fn finish(&mut self, budget: &Budget<'_, '_, '_>) -> Result<[u8; 32], ExecutionError> {
        let remainder = self.bytes % 64;
        let blocks = if remainder < 56 { 1 } else { 2 };
        let padding = blocks * 64 - remainder;
        budget.work(padding + blocks * Stream::BLOCK_WORK + 32)?;
        let bits = u64::try_from(self.bytes)
            .ok()
            .and_then(|bytes| bytes.checked_mul(8))
            .ok_or_else(mismatch)?;
        Ok(self.stream.finish_with_scratch(bits, &mut self.words))
    }

    fn write(&mut self, budget: &Budget<'_, '_, '_>, bytes: &[u8]) -> Result<(), ExecutionError> {
        let end = self.bytes.checked_add(bytes.len()).ok_or_else(mismatch)?;
        let blocks = end / 64 - self.bytes / 64;
        let work = bytes
            .len()
            .checked_add(
                blocks
                    .checked_mul(Stream::BLOCK_WORK)
                    .ok_or_else(mismatch)?,
            )
            .ok_or_else(mismatch)?;
        budget.work(work)?;
        self.stream.update_with_scratch(bytes, &mut self.words);
        self.bytes = end;
        Ok(())
    }
}

pub(super) fn digest(
    candidate: &plan::NativePlanV1<'_>,
    original: &Contract<'_>,
) -> Result<[u8; 32], ExecutionError> {
    let root = candidate.fixture.executable().entry("compute")?;
    validate::structural_approval(candidate, original, root)?;
    validate::relationships(candidate)?;
    validate::edges(candidate)?;
    let qualified = qualification(candidate)?;

    let (_, approval) = canonical::approved_contract_record(candidate)?;
    let mut facts = Writer::new();
    canonical::edges(&mut facts, candidate)?;
    canonical::relationships(&mut facts, candidate)?;
    write_facts(&mut facts, candidate, qualified)?;

    let mut geometry = Writer::new();
    write_geometry(&mut geometry, candidate)?;

    let mut suffixes = Writer::new();
    write_suffixes(&mut suffixes, candidate)?;

    let mut record = Writer::new();
    write_record(
        &mut record,
        root.0,
        &[
            approval,
            facts.finish()?.1,
            geometry.finish()?.1,
            suffixes.finish()?.1,
        ],
    )?;
    Ok(record.finish()?.1)
}

fn qualification(candidate: &NativePlanV1<'_>) -> Result<usize, ExecutionError> {
    let Some((qualified, 64, [9, 10], 6)) = candidate.next_let_qualification() else {
        return Err(mismatch());
    };
    if candidate.operations.len() != 40
        || candidate.geometry.len() != 1_425
        || candidate.association.is_some()
        || candidate.maxima.is_some()
    {
        return Err(mismatch());
    }

    Ok(qualified)
}

fn write_facts(
    facts: &mut Writer<'_>,
    candidate: &NativePlanV1<'_>,
    qualified: usize,
) -> Result<(), ExecutionError> {
    write_fact_rows(facts, candidate, qualified, None)
}

#[derive(Default, PartialEq, Eq)]
struct FactOffsets {
    operations: usize,
    qualified_operation: usize,
    first_template: usize,
    reuse_template: usize,
    after_qualified: usize,
    binding: usize,
}

fn write_fact_rows(
    facts: &mut Writer<'_>,
    candidate: &NativePlanV1<'_>,
    qualified: usize,
    mut offsets: Option<&mut FactOffsets>,
) -> Result<(), ExecutionError> {
    if let Some(offsets) = offsets.as_deref_mut() {
        offsets.operations = facts.offset()?;
    }
    facts.index(candidate.operations.len())?;
    for (index, operation) in candidate.operations.iter().enumerate() {
        facts.work(1)?;
        if index != qualified {
            canonical::operation(facts, operation)?;
            continue;
        }
        facts.work(1)?;
        if let Some(offsets) = offsets.as_deref_mut() {
            offsets.qualified_operation = facts.offset()?;
        }
        canonical::operation_identity(facts, operation)?;
        if let Some(offsets) = offsets.as_deref_mut() {
            offsets.first_template = facts.offset()?;
        }
        canonical::operation_facts(
            facts,
            candidate
                .operation_facts_at(index, 1)
                .ok_or_else(mismatch)?,
        )?;
        facts.work(1)?;
        if let Some(offsets) = offsets.as_deref_mut() {
            offsets.reuse_template = facts.offset()?;
        }
        canonical::operation_facts(
            facts,
            candidate
                .operation_facts_at(index, 2)
                .ok_or_else(mismatch)?,
        )?;
        if let Some(offsets) = offsets.as_deref_mut() {
            offsets.after_qualified = facts.offset()?;
        }
    }
    if let Some(offsets) = offsets {
        offsets.binding = facts.offset()?;
    }
    plan::compute_loop_next::write_occurrence_binding(candidate, facts)
}

fn write_geometry(
    geometry: &mut Writer<'_>,
    candidate: &NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    geometry.index(candidate.geometry.len())?;
    for cut in &candidate.geometry {
        canonical::geometry_cut(geometry, cut)?;
    }
    Ok(())
}

fn write_suffixes(
    suffixes: &mut Writer<'_>,
    candidate: &NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    write_fixed_suffixes(suffixes, candidate)?;
    plan::compute_loop_next::write_occurrence_suffixes(candidate, suffixes)
}

fn write_fixed_suffixes(
    suffixes: &mut Writer<'_>,
    candidate: &NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    suffixes.index(candidate.limit_suffixes.len())?;
    for suffix in &candidate.limit_suffixes {
        canonical::limit_suffix(suffixes, suffix)?;
    }
    Ok(())
}

fn write_record(
    record: &mut Writer<'_>,
    root: usize,
    digests: &[[u8; 32]; 4],
) -> Result<(), ExecutionError> {
    record.bytes(b"Bowfin N1 compute candidate evidence")?;
    record.u32(1)?;
    record.index(root)?;
    for digest in digests {
        record.work(1)?;
        record.bytes(digest)?;
    }
    Ok(())
}

#[test]
fn compute_candidate_association_changes_with_storage_cut_and_vacancy() {
    use super::{admit, fixture::Fixture, test_gate};

    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let original = admit::admit(&fixture, root).unwrap();
    let lower = || test_gate::checked_compute_plan(plan::lower(&fixture, &original)?, &original);
    let mut plan = lower().unwrap();
    let expected = digest(&plan, &original).unwrap();
    assert_eq!(digest(&lower().unwrap(), &original), Ok(expected));

    plan.geometry.swap(0, 1);
    assert_ne!(digest(&plan, &original).unwrap(), expected);
    plan.geometry.swap(0, 1);
    plan.operations[4].facts.as_mut().unwrap().template[4].payload0 =
        plan::EventOperand::Constant(1);
    assert_ne!(digest(&plan, &original).unwrap(), expected);

    let other_fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let foreign = admit::admit(&other_fixture, root).unwrap();
    assert!(digest(&plan, &foreign).is_err());
}

#[test]
fn compute_candidate_association_streams_with_exact_budget_and_disposal() {
    use super::{admit, compute_join_budget::with_budget, fixture::Request, test_gate};
    use crate::{execution::ErrorKind, hir::FunctionId};

    const PRIOR_BINDING: [u8; 32] = [
        0x76, 0xd1, 0xc2, 0x2b, 0x5c, 0x48, 0xeb, 0xff, 0x22, 0x5d, 0xb0, 0x4f, 0xe6, 0x59, 0x95,
        0x26, 0x28, 0x6e, 0x7b, 0x0d, 0x92, 0x95, 0xc1, 0x93, 0x57, 0xe5, 0xd7, 0xc5, 0xc9, 0x2c,
        0xae, 0xd2,
    ];
    const WORK: usize = 9_000_000;
    const STORAGE: usize = 20_000_000;

    let root = FunctionId(2);
    let request = Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), root).unwrap();
    let fixture = request.fixture();
    let original = admit::admit(fixture, root).unwrap();
    let mut candidate =
        test_gate::checked_compute_plan(plan::lower(fixture, &original).unwrap(), &original)
            .unwrap();
    assert_eq!(digest(&candidate, &original), Ok(PRIOR_BINDING));

    // The proposal above is an input for this encoding control. The bounded
    // construction and joined checks exercise their shared attempts separately.
    fn observe(
        attempt: &super::Attempt<'_>,
        candidate: &NativePlanV1<'_>,
    ) -> Result<[u8; 32], ExecutionError> {
        let admitted = admit::admit_accounted(attempt)?;
        let mut output = None;
        // SAFETY: only the fixed association digest leaves the scope. The
        // encoding's boxed SHA and subdigests are destroyed on either exit.
        unsafe {
            with_budget(attempt, |budget| {
                output = Some(digest_accounted(candidate, &admitted, budget)?);
                Ok(())
            })?;
        }
        Ok(output.expect("successful encoding published its digest"))
    }

    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    assert_eq!(observe(&attempt, &candidate), Ok(PRIOR_BINDING));
    let used = WORK - attempt.remaining().0;
    let (live, peak, _, disposed) = request.attempt_storage_snapshot();
    assert_eq!(live, 0);
    attempt.finish_closed().unwrap();
    println!(
        "candidate encoding and retained admission: work {used}, peak {peak}, disposed {disposed}"
    );

    let attempt = request.begin_attempt(used, peak).unwrap();
    assert_eq!(observe(&attempt, &candidate), Ok(PRIOR_BINDING));
    assert_eq!(attempt.remaining().0, 0);
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, peak, peak, disposed)
    );
    attempt.finish_closed().unwrap();

    for (work, storage, cause) in [
        (used - 1, peak, "N1 attempt work"),
        (used, peak - 1, "N1 attempt storage"),
    ] {
        let attempt = request.begin_attempt(work, storage).unwrap();
        let error = observe(&attempt, &candidate).unwrap_err();
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit(cause));
        let (live, rejected_peak, available, released) = request.attempt_storage_snapshot();
        assert_eq!((live, available), (0, storage));
        assert!(rejected_peak > 0 && rejected_peak <= storage);
        assert!(released > 0 && released <= disposed);
        let remaining = attempt.remaining();
        assert_eq!(observe(&attempt, &candidate), Err(error.clone()));
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.finish_closed(), Err(error));
    }

    // A one-short whole-attempt cap stops during admission, which has a
    // higher peak than encoding. Retain a controlled buffer after admission
    // to leave exactly one byte short for the two encoder allocations.
    let attempt = request.begin_attempt(WORK, peak).unwrap();
    let error = {
        let admitted = admit::admit_accounted(&attempt).unwrap();
        let (live, _, available, released) = request.attempt_storage_snapshot();
        let encoding = std::mem::size_of::<Hash>() + std::mem::size_of::<[[u8; 32]; 4]>();
        let padding = available.checked_sub(encoding - 1).unwrap();
        // SAFETY: both the controlled buffer and any encoder scratch are
        // destroyed inside this unit-returning scope, including on error.
        let error = unsafe {
            with_budget(&attempt, |budget| {
                let _padding = budget.buffer::<u8>(padding)?;
                digest_accounted(&candidate, &admitted, budget)?;
                Ok(())
            })
        }
        .unwrap_err();
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
        assert_eq!(
            request.attempt_storage_snapshot(),
            (live, peak, available, released + 2),
        );
        error
    };
    assert_eq!(request.attempt_storage_snapshot().0, 0);
    assert_eq!(attempt.finish_closed(), Err(error));

    let attempt = request.begin_attempt(used, peak).unwrap();
    let source = candidate.operations[4].origin;
    candidate.operations[4].origin.end -= 1;
    let error = observe(&attempt, &candidate).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Integrity("N1 plan correspondence"));
    candidate.operations[4].origin = source;
    let remaining = attempt.remaining();
    assert_eq!(observe(&attempt, &candidate), Err(error.clone()));
    assert_eq!(attempt.remaining(), remaining);
    assert_eq!(request.attempt_storage_snapshot().0, 0);
    assert_eq!(attempt.finish_closed(), Err(error));
}
