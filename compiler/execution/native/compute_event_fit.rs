//! Expand the installed nominal template counts by original source occurrence.
//! Counts constrain the proposal but do not establish interleaved event replay.

use super::{
    accounted_compute_cut_ledger::ComputeCut,
    compute_plan,
    events::{self, EventCensus, NominalRoot, OperationClass},
    plan::{EventCondition, EventKind, GeometryVector, NativePlanV1, SlotAction},
};
use crate::execution::ExecutionError;

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 compute nominal EV2 template census and fit")
}

pub(super) fn check(
    plan: &NativePlanV1<'_>,
    cuts: &[ComputeCut],
) -> Result<(u64, u64, u64), ExecutionError> {
    let source = compute_plan::structure(plan).map_err(|_| mismatch())?;
    let visits = compute_plan::occurrence_proposal(plan).map_err(|_| mismatch())?;
    let path = compute_plan::nominal_control_path(plan).map_err(|_| mismatch())?;
    let root = plan.executable.function(plan.root)?;
    let crate::mir::Terminator::Goto { target: header } = root.block(root.entry()).terminator()
    else {
        return Err(mismatch());
    };
    let mut growth = [[0u8; 65]; 40];
    for cut in &plan.geometry {
        if cut
            .components
            .iter()
            .any(|part| part.vector == GeometryVector::Tasks && part.grows)
        {
            let count = growth
                .get_mut(cut.operation)
                .and_then(|op| op.get_mut(cut.occurrence.checked_sub(1)? as usize))
                .ok_or_else(mismatch)?;
            *count = count.checked_add(1).ok_or_else(mismatch)?;
        }
    }

    let mut census = EventCensus {
        cut: 0,
        reached: 0,
        complete: 0,
        suspend: 0,
        activation: 0,
        special: 0,
        generations: 0,
        field_mutations: 0,
    };
    let (mut events, mut growth_events) = (0u64, 0u64);
    for (operation, occurrences) in visits.by_operation.into_iter().enumerate() {
        let class = events::operation_class(plan, operation).ok_or_else(mismatch)?;
        for occurrence in 1..=occurrences {
            let facts = plan
                .operation_facts_at(operation, occurrence)
                .ok_or_else(mismatch)?;
            let outcome = if source.branches.contains(&operation) {
                let index = occurrence.checked_sub(1).ok_or_else(mismatch)? as usize;
                Some(if plan.operations[operation].block == *header {
                    index < path.len()
                } else {
                    path.get(index).ok_or_else(mismatch)?.inner_true
                })
            } else {
                None
            };
            let mut left = growth[operation][occurrence as usize - 1];
            let mut count = 0u32;
            for row in &facts.template {
                use EventCondition::*;
                let selected = match row.condition {
                    Always | OnSuccess | OnCopy | OnMove => true,
                    OnFailure | OnTrap => false,
                    OnBranchTrue => outcome.ok_or_else(mismatch)?,
                    OnBranchFalse => !outcome.ok_or_else(mismatch)?,
                    OnGrowth if left != 0 => {
                        left -= 1;
                        growth_events += 1;
                        true
                    }
                    OnGrowth => false,
                };
                if !selected {
                    continue;
                }
                count += 1;
                use EventKind::*;
                match (row.kind, row.slot_action) {
                    (Cut, None) => census.cut += 1,
                    (OpReached, None) => census.reached += 1,
                    (OpComplete, None) => census.complete += 1,
                    (OpSuspend, None) => census.suspend += 1,
                    (ActivationEnter | ActivationLeave, None) => census.activation += 1,
                    (SlotWrite, Some(SlotAction::Reserve)) => census.generations += 1,
                    (SlotWrite, Some(SlotAction::InPlaceMutation)) => census.field_mutations += 1,
                    (Branch | ReturnDeliver | Terminal, None) => census.special += 1,
                    (SlotWrite, Some(_)) | (SlotTransfer, None) => (),
                    _ => return Err(mismatch()),
                }
            }
            let limit = match (class, occurrence) {
                (OperationClass::EagerBinary, _) => 13,
                (OperationClass::LetScalar, 1) => 11,
                _ => events::occurrence_ceiling(class),
            };
            if left != 0 || count > limit {
                return Err(mismatch());
            }
            events += u64::from(count);
        }
    }
    #[cfg(test)]
    eprintln!("compute nominal installed template census: {census:?}; {events} events, {growth_events} Task-growth cuts");
    if census.cut != cuts.len() as u64
        || growth_events != 6
        || !events::matches_ev2_nominal(NominalRoot::Compute, census)
        || events > census.upper_bound().ok_or_else(mismatch)?
    {
        return Err(mismatch());
    }
    let (envelope, slack) = events::common_envelope(census).ok_or_else(mismatch)?;
    Ok((events, envelope, slack))
}
