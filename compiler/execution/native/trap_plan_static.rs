//! Static BWN1PLAN version-2 frames under one live original trap admission.
//! These bytes describe the approval and confer no authority.

use super::{
    accounted_core_check, accounted_relations,
    admit::AdmittedAttempt,
    canonical::{self, Writer},
    carrier::SCHEDULE,
    compute_join_budget::Budget,
    fixture::{Attempt, Fixture},
    plan::{Backend, NativeMode, NativePlanV1, PlanAssociation, Target},
    sha256::Stream,
};
use crate::{
    execution::{contract::Schema, ExecutionError},
    hir::FunctionId,
    mir::Terminator,
};

pub(super) use super::dictionary_plan_encode::Profile;

pub(super) const ROOT: FunctionId = FunctionId(3);
pub(super) const PROFILE: Profile = Profile {
    target: Target::X86_64LinuxSysV,
    backend: Backend::RestrictedC,
    mode: NativeMode::Unoptimized,
};

type Result<T> = std::result::Result<T, ExecutionError>;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 trap plan approved source")
}

pub(super) struct StaticFrames<'v, 'fixture> {
    attempt: &'v Attempt<'fixture>,
    approved_plan: &'v NativePlanV1<'fixture>,
    association: PlanAssociation,
}

impl<'v, 'fixture> StaticFrames<'v, 'fixture> {
    pub(super) fn new(
        admitted: &'v AdmittedAttempt<'fixture, '_>,
        candidate: &'v NativePlanV1<'fixture>,
        profile: Profile,
        budget: &Budget<'_, '_, '_>,
    ) -> Result<Self> {
        let attempt = admitted.attempt();
        budget.require_attempt(attempt)?;
        Self::new_checked(admitted, candidate, profile, budget).map_err(|error| attempt.fail(error))
    }

    fn new_checked(
        admitted: &'v AdmittedAttempt<'fixture, '_>,
        candidate: &'v NativePlanV1<'fixture>,
        profile: Profile,
        budget: &Budget<'_, '_, '_>,
    ) -> Result<Self> {
        let attempt = admitted.attempt();
        let original = admitted.contract();
        let executable = original.executable;
        attempt.require_executable(executable)?;
        budget.work(11)?;
        if profile != PROFILE
            || attempt.root() != ROOT
            || original.entry() != ROOT
            || candidate.root != ROOT
            || original.schema() != Schema::V1
            || !std::ptr::eq(executable, candidate.executable)
            || !std::ptr::eq(executable, candidate.fixture.executable())
            || candidate.functions.len() != 3
            || candidate.operations.len() != 18
            || candidate.relationships.len() != 18
            || !candidate.edges.is_empty()
        {
            return Err(invalid());
        }

        // The producer constructs owned rows. This checker walks the live
        // original MIR, comparing statements, origins, and typed expressions
        // recursively rather than consulting the candidate's wire or digest.
        accounted_core_check::validate(admitted, &candidate.functions, &candidate.operations)?;
        for &id in original.functions() {
            budget.work(1)?;
            let function = executable.function_with_work(id, || budget.work(1))?;
            if function.blocks().len() != 1 {
                return Err(invalid());
            }
            for (_, block) in function.blocks() {
                budget.work(1)?;
                if !matches!(block.terminator(), Terminator::Return { .. }) {
                    return Err(invalid());
                }
            }
        }
        // SAFETY: the independent relationship index is local to validate
        // and destroyed on every exit before its allocation scope closes.
        unsafe {
            attempt.with_temporary_scope(|cleanup| {
                accounted_relations::validate(
                    admitted,
                    &candidate.relationships,
                    &candidate.operations,
                    cleanup,
                )
            })
        }?;

        let compatibility = original.schedule();
        let mut quantities = compatibility.quantities();
        let mut schedule = [0; SCHEDULE.len()];
        for (expected, actual) in SCHEDULE.into_iter().zip(&mut schedule) {
            budget.work(1)?;
            *actual =
                u64::try_from(quantities.next().ok_or_else(invalid)?).map_err(|_| invalid())?;
            if *actual != expected {
                return Err(invalid());
            }
        }
        let fixture_sha256 = metered_hash(budget, |writer| writer.bytes(Fixture::frozen_bytes()))?;
        let contract_sha256 = metered_hash(budget, |writer| {
            canonical::write_approved_contract_record(writer, candidate, original, &fixture_sha256)
        })?;
        budget.work(64 + SCHEDULE.len() + 3)?;
        Ok(Self {
            attempt,
            approved_plan: candidate,
            association: PlanAssociation {
                fixture_sha256,
                contract_sha256,
                target: profile.target,
                backend: profile.backend,
                mode: profile.mode,
                schedule,
            },
        })
    }

    pub(super) fn write(&self, tag: u8, writer: &mut Writer<'_>) -> Result<()> {
        match tag {
            1 => canonical::association(writer, &self.association),
            2 => canonical::source_tables(writer, &self.approved_plan.executable.program),
            3 => {
                writer.index(self.approved_plan.functions.len())?;
                for function in &self.approved_plan.functions {
                    canonical::function(writer, function)?;
                }
                Ok(())
            }
            4 => canonical::write_edges(writer, &self.approved_plan.edges),
            5 => {
                writer.index(self.approved_plan.operations.len())?;
                for op in &self.approved_plan.operations {
                    canonical::operation_identity(writer, op)?;
                }
                Ok(())
            }
            6 => canonical::write_relationships(writer, &self.approved_plan.relationships),
            _ => Err(invalid()),
        }
    }

    /// The caller presents only a structurally decoded frame. Compare its
    /// complete contents with leaves checked against the held original.
    pub(super) fn compare(&self, tag: u8, bytes: &[u8], budget: &Budget<'_, '_, '_>) -> Result<()> {
        budget.require_attempt(self.attempt)?;
        let result = (|| {
            let work = |units| budget.work(units);
            let mut remaining = bytes;
            let mut compare = |expected: &[u8]| {
                budget.work(expected.len().checked_add(1).ok_or_else(invalid)?)?;
                remaining = remaining.strip_prefix(expected).ok_or_else(invalid)?;
                Ok(())
            };
            self.write(tag, &mut Writer::streaming_metered(&mut compare, &work))?;
            if remaining.is_empty() {
                Ok(())
            } else {
                Err(invalid())
            }
        })();
        result.map_err(|error| self.attempt.fail(error))
    }
}

#[derive(Clone, Copy)]
struct HashScratch {
    stream: Stream,
    words: [u32; 64],
    bytes: usize,
}

pub(super) fn metered_hash(
    budget: &Budget<'_, '_, '_>,
    encode: impl FnOnce(&mut Writer<'_>) -> Result<()>,
) -> Result<[u8; 32]> {
    budget.work(8 + 64 + 2 + 64)?;
    let mut scratch = budget.boxed(HashScratch {
        stream: Stream::new(),
        words: [0; 64],
        bytes: 0,
    })?;
    let scratch = &mut *scratch;
    {
        let work = |units| budget.work(units);
        let mut sink = |data: &[u8]| {
            let next = scratch.bytes.checked_add(data.len()).ok_or_else(invalid)?;
            let blocks = next / 64 - scratch.bytes / 64;
            let cost = blocks
                .checked_mul(Stream::BLOCK_WORK)
                .and_then(|work| work.checked_add(data.len()))
                .ok_or_else(invalid)?;
            budget.work(cost)?;
            scratch.stream.update_with_scratch(data, &mut scratch.words);
            scratch.bytes = next;
            Ok(())
        };
        encode(&mut Writer::streaming_metered(&mut sink, &work))?;
    }
    let remainder = scratch.bytes % 64;
    let blocks = if remainder < 56 { 1 } else { 2 };
    budget.work(blocks * (64 + Stream::BLOCK_WORK) - remainder + 32)?;
    let bits = u64::try_from(scratch.bytes)
        .ok()
        .and_then(|size| size.checked_mul(8))
        .ok_or_else(invalid)?;
    Ok(scratch.stream.finish_with_scratch(bits, &mut scratch.words))
}
