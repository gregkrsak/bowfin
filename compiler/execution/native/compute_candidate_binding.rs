//! Stable association of the private compute proposal with its retained source.
//! These diagnostic bytes cannot be used as a validated-plan or product hash.

use super::{canonical, plan, validate};
use crate::execution::{contract::Contract, ExecutionError};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 compute candidate evidence association")
}

pub(super) fn digest(
    candidate: &plan::NativePlanV1<'_>,
    original: &Contract<'_>,
) -> Result<[u8; 32], ExecutionError> {
    use canonical::Writer;

    let root = candidate.fixture.executable().entry("compute")?;
    validate::structural_approval(candidate, original, root)?;
    validate::relationships(candidate)?;
    validate::edges(candidate)?;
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

    let (_, approval) = canonical::approved_contract_record(candidate)?;
    let mut facts = Writer::new();
    canonical::edges(&mut facts, candidate)?;
    canonical::relationships(&mut facts, candidate)?;
    facts.index(candidate.operations.len())?;
    for (index, operation) in candidate.operations.iter().enumerate() {
        if index != qualified {
            canonical::operation(&mut facts, operation)?;
            continue;
        }
        let mut first = operation.clone();
        first.facts = Some(
            candidate
                .operation_facts_at(index, 1)
                .ok_or_else(mismatch)?
                .clone(),
        );
        canonical::operation(&mut facts, &first)?;
        canonical::operation_facts(
            &mut facts,
            candidate
                .operation_facts_at(index, 2)
                .ok_or_else(mismatch)?,
        )?;
    }
    plan::compute_loop_next::write_occurrence_binding(candidate, &mut facts)?;

    let mut geometry = Writer::new();
    geometry.index(candidate.geometry.len())?;
    for cut in &candidate.geometry {
        canonical::geometry_cut(&mut geometry, cut)?;
    }

    let mut suffixes = Writer::new();
    suffixes.index(candidate.limit_suffixes.len())?;
    for suffix in &candidate.limit_suffixes {
        canonical::limit_suffix(&mut suffixes, suffix)?;
    }
    for occurrence in [1, 2] {
        let variant = candidate
            .operation_facts_at(qualified, occurrence)
            .ok_or_else(mismatch)?;
        suffixes.u32(occurrence)?;
        suffixes.index(
            variant
                .template
                .iter()
                .filter(|row| row.cut.is_some())
                .count(),
        )?;
        for (index, row) in variant.template.iter().enumerate() {
            if row.cut.is_some() {
                let suffix = candidate
                    .operation_limit_suffix_at(qualified, occurrence, index)
                    .ok_or_else(mismatch)?;
                canonical::limit_suffix(&mut suffixes, suffix)?;
            }
        }
    }

    let mut record = Writer::new();
    record.bytes(b"Bowfin N1 compute candidate evidence")?;
    record.u32(1)?;
    record.index(root.0)?;
    for digest in [
        approval,
        facts.finish()?.1,
        geometry.finish()?.1,
        suffixes.finish()?.1,
    ] {
        record.bytes(&digest)?;
    }
    Ok(record.finish()?.1)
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
