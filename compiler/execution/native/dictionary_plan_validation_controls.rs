//! Focused controls applied to live bytes in the isolated route.

use super::{
    accounted_compute_cut_ledger::ComputeCut,
    accounted_occurrences::OrderedNominal,
    admit::{admit_accounted, AdmittedAttempt},
    compute_join_budget::{Budget, Buffer},
    dictionary_plan_controls::frame_ranges,
    dictionary_plan_decode::Decoded,
    dictionary_plan_encode::Profile,
    dictionary_plan_validate::{self, Original},
    fixture::{Fixture, Request},
    plan::{Backend, NativePlanV1},
};
use crate::{execution::ExecutionError, hir::FunctionId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Nominal,
    ForeignApproval,
    WrongProfile,
    WrongRoot,
    FixtureIdentity,
    SourceRange,
    Operand,
    Qualification,
    GeometryOrder,
    SuffixIdentity,
    SuffixDetail,
    FrameExtent,
    ReferenceDomain,
    NonminimalInteger,
    OverflowInteger,
    ParserAllocation,
    ValidatorAllocation,
}

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 dictionary plan control configuration")
}

/// Change a separately charged copy of the live object's bytes. These offsets
/// identify the exact frozen fixture's fields and never feed the writer.
pub(super) fn altered<'b>(
    control: Control,
    original: &[u8],
    budget: &'b Budget<'_, '_, '_>,
) -> Result<Option<Buffer<'b, u8>>, ExecutionError> {
    use Control::*;
    if matches!(
        control,
        Nominal | ForeignApproval | WrongProfile | ParserAllocation | ValidatorAllocation
    ) {
        return Ok(None);
    }
    let frame = frame_ranges(original);
    let mut bytes = budget.buffer(original.len())?;
    bytes.extend_from_slice(original)?;
    let output = bytes.as_mut_slice();
    let field = match control {
        WrongRoot => (12, 1),
        FixtureIdentity => (frame[0].start, 1),
        SourceRange => (frame[1].start + 8, 1),
        Operand => {
            let constant = frame[4].start + 4 + 3 + 58;
            if output.get(constant..constant + 9) != Some(&[1, 0, 0, 0, 0, 0, 0, 0, 0]) {
                return Err(invalid());
            }
            (constant + 1, 1)
        }
        Qualification => (frame[5].start + 46, 3),
        SuffixIdentity => (frame[11].start + 12, 1),
        SuffixDetail => (frame[10].end - 1, 1),
        FrameExtent => (frame[0].start - 4, 8),
        ReferenceDomain => (frame[9].start + 5, 2),
        NonminimalInteger => {
            let at = frame[9].start + 2;
            output
                .get_mut(at..at + 2)
                .ok_or_else(invalid)?
                .copy_from_slice(&[0x80, 0]);
            return Ok(Some(bytes));
        }
        OverflowInteger => {
            let at = frame[9].start + 2;
            let mut overflow = [0x80; 10];
            overflow[9] = 2;
            output
                .get_mut(at..at + 10)
                .ok_or_else(invalid)?
                .copy_from_slice(&overflow);
            return Ok(Some(bytes));
        }
        GeometryOrder => {
            let first = frame[9].start + 2;
            let key = |index: usize| first + index * 6;
            if frame[9].len() != 2 + 1_425 * 6 {
                return Err(invalid());
            }
            budget.work(1_424)?;
            let pair = (0..1_424)
                .find(|&index| output[key(index)] != output[key(index + 1)])
                .ok_or_else(invalid)?;
            // Adjacent distinct operations retain their local ordering.
            budget.work(12)?;
            for offset in 0..6 {
                output.swap(key(pair) + offset, key(pair + 1) + offset);
            }
            return Ok(Some(bytes));
        }
        _ => return Err(invalid()),
    };
    *output.get_mut(field.0).ok_or_else(invalid)? ^= field.1;
    Ok(Some(bytes))
}

pub(super) fn check<'p>(
    control: Control,
    original: Original<'_, '_, '_>,
    admitted: &AdmittedAttempt<'_, '_>,
    decoded: &Decoded<'_, '_>,
    plan: &'p NativePlanV1<'p>,
    inputs: (&'p [ComputeCut], &OrderedNominal, &[usize]),
    budget: &Budget<'_, '_, '_>,
) -> Result<[u8; 32], ExecutionError> {
    let mut profile = Profile::RESTRICTED_COMPUTE;
    if control == Control::WrongProfile {
        profile.backend = Backend::DirectLlvm;
    }
    if control == Control::ForeignApproval {
        let source = Fixture::prepare(Fixture::frozen_bytes())?;
        let request = Request::new(source, FunctionId(2))?;
        // Admission retains the foreign Contract while validating a second extraction.
        let storage = crate::execution::contract::Limits::default().storage;
        let foreign_attempt = request.begin_attempt(100_000, storage)?;
        let foreign = admit_accounted(&foreign_attempt)?;
        assert!(!admitted.contract().same_approval(foreign.contract()));
        let result = dictionary_plan_validate::check(
            original, &foreign, profile, decoded, plan, inputs, budget,
        );
        drop(foreign);
        foreign_attempt.finish_closed()?;
        return result;
    }
    dictionary_plan_validate::check(original, admitted, profile, decoded, plan, inputs, budget)
}
