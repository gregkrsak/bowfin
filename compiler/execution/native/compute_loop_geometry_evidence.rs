//! Check source-derived loop storage geometry against the checked cut ledger.
//! The interval ends before the original root Return's first charge.

use super::{
    accounted_compute_cut_ledger::{ComputeCut, CutSite},
    accounted_machine_next::NextGate,
    compute_plan,
    plan::{CutKind, EventCondition, NativePlanV1, Publication},
};
use crate::execution::{contract::Contract, ExecutionError};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 source-owned compute loop cut correspondence")
}

#[derive(Clone, Copy, Default)]
struct Visit {
    operation: usize,
    occurrence: u32,
    next_storage: u16,
}

fn check(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    cuts: impl IntoIterator<Item = ComputeCut>,
) -> Result<(), ExecutionError> {
    super::validate::structural_approval(plan, original, original.entry())?;
    let shape = compute_plan::structure(plan).map_err(|_| mismatch())?;
    let geometry = compute_plan::nominal_loop_geometry(plan).map_err(|_| mismatch())?;
    let mut occurrences = compute_plan::occurrence_proposal(plan)
        .map_err(|_| mismatch())?
        .by_operation;
    let [exit_operand] = plan.operations[shape.root_return].children.as_slice() else {
        return Err(mismatch());
    };
    occurrences[shape.root_return] = 0;
    occurrences[*exit_operand] = 0;
    let mut expected = geometry.rows().iter();
    let mut visits = [Visit::default(); 1_675];
    let mut count = [0u32; 40];
    let mut reached = 0usize;
    let mut boundary = false;
    for cut in cuts {
        let op = usize::try_from(cut.operation).map_err(|_| mismatch())?;
        let operation = plan.operations.get(op).ok_or_else(mismatch)?;
        let ordinal = usize::try_from(cut.occurrence).map_err(|_| mismatch())?;
        if cut.kind == NextGate::Fuel && op == shape.root_return {
            // This row identifies the already-assigned exit, and is excluded
            // from every counter and storage comparison below.
            if cut.site != CutSite::Charge || ordinal != reached {
                return Err(mismatch());
            }
            boundary = true;
            break;
        }
        if cut.kind == NextGate::Fuel {
            let number = count.get_mut(op).ok_or_else(mismatch)?;
            *number = number.checked_add(1).ok_or_else(mismatch)?;
            if ordinal != reached
                || cut.site != CutSite::Charge
                || cut.before != reached as u64
                || cut.before.checked_add(original.schema().fuel_unit()) != Some(cut.prospective)
            {
                return Err(mismatch());
            }
            *visits.get_mut(ordinal).ok_or_else(mismatch)? = Visit {
                operation: op,
                occurrence: *number,
                next_storage: 0,
            };
            reached += 1;
            continue;
        }
        if cut.kind != NextGate::Storage {
            continue;
        }
        if ordinal >= reached {
            return Err(mismatch());
        }
        let visit = visits.get_mut(ordinal).ok_or_else(mismatch)?;
        let source = expected.next().ok_or_else(mismatch)?;
        let site = match source.publication {
            Publication::Frame => CutSite::Frame,
            Publication::Task => CutSite::Queue,
            Publication::FrameSlot if visit.next_storage == 0 => CutSite::LocalLookup,
            Publication::FrameSlot => CutSite::LocalPublication,
            Publication::PublicField => CutSite::RecordFields,
            Publication::Value if operation.role == super::plan::PlanRole::Terminator => {
                CutSite::ReturnPublication
            }
            Publication::Value => CutSite::ValuePublication,
            Publication::LookupOnly => CutSite::FieldLookup,
            _ => return Err(mismatch()),
        };
        if visit.operation != op
            || (
                op,
                visit.occurrence,
                visit.next_storage,
                cut.before,
                cut.prospective,
                cut.site,
            ) != (
                source.operation,
                source.occurrence,
                source.cut_ordinal,
                source.current_bytes,
                source.prospective_bytes,
                site,
            )
            || !source.succeeded
        {
            return Err(mismatch());
        }
        visit.next_storage = visit.next_storage.checked_add(1).ok_or_else(mismatch)?;
    }
    if !boundary || expected.next().is_some() || count.as_slice() != occurrences {
        return Err(mismatch());
    }
    Ok(())
}

pub(super) fn check_checked_cuts(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    cuts: &[ComputeCut],
    controls: bool,
) -> Result<(), ExecutionError> {
    check(plan, original, cuts.iter().copied())?;
    if !controls {
        return Ok(());
    }
    let source = compute_plan::structure(plan).map_err(|_| mismatch())?;
    let mut prior = None;
    let mut target = None;
    for (index, cut) in cuts.iter().copied().enumerate() {
        if cut.operation as usize != source.next_let
            || cut.site != CutSite::LocalLookup
            || cut.kind != NextGate::Storage
            || cut.before != cut.prospective
        {
            continue;
        }
        if let Some(earlier) = prior {
            target = Some((index, earlier));
            break;
        }
        prior = Some(cut.occurrence);
    }
    let (index, stale) = target.ok_or_else(mismatch)?;
    let variants: [fn(&mut ComputeCut, u32); 3] = [
        |cut, _| cut.operation += 1,
        |cut, earlier| cut.occurrence = earlier,
        |cut, _| cut.site = CutSite::LocalPublication,
    ];
    for mutate in variants {
        let changed = cuts.iter().copied().enumerate().map(|(at, mut cut)| {
            if at == index {
                mutate(&mut cut, stale);
            }
            cut
        });
        if check(plan, original, changed) != Err(mismatch()) {
            return Err(mismatch());
        }
    }
    eprintln!("compute loop geometry: 1,422 storage cuts through the false header, including 15 inherited seed-prefix cuts; equal-byte owner, occurrence and phase substitutions rejected");
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct TemplateCursor {
    operation: usize,
    next: usize,
    kinds: [Option<CutKind>; 8],
}

/// Compare each original loop occurrence's installed local cuts to the
/// independently checked diagnostic sequence. Where the exit is installed,
/// include the final Return and its Move operand in the same comparison.
pub(super) fn check_template_cuts(
    plan: &NativePlanV1<'_>,
    cuts: &[ComputeCut],
) -> Result<(), ExecutionError> {
    let source = compute_plan::structure(plan).map_err(|_| mismatch())?;
    let entry = plan.executable.function(plan.root)?;
    let crate::mir::Terminator::Goto { target: header } = entry.block(entry.entry()).terminator()
    else {
        return Err(mismatch());
    };
    let header = source
        .branches
        .into_iter()
        .find(|operation| plan.operations[*operation].block == *header)
        .ok_or_else(mismatch)?;
    let is_charge = |cut: &ComputeCut, operation| {
        cut.kind == NextGate::Fuel && cut.operation as usize == operation
    };
    let start = cuts
        .iter()
        .position(|cut| is_charge(cut, header))
        .ok_or_else(mismatch)?;
    let exit_start = cuts
        .iter()
        .position(|cut| is_charge(cut, source.root_return))
        .ok_or_else(mismatch)?;
    let [exit_operand] = plan.operations[source.root_return].children.as_slice() else {
        return Err(mismatch());
    };
    let end = if plan.has_operation_facts(source.root_return)
        && plan.has_operation_facts(*exit_operand)
    {
        cuts.len()
    } else {
        exit_start
    };
    let interval = cuts.get(start..end).ok_or_else(mismatch)?;
    let base = usize::try_from(cuts[start].occurrence).map_err(|_| mismatch())?;
    let mut visits = [TemplateCursor::default(); 1_675];
    let mut reached = 0usize;
    let mut operation_visits = [0u32; 40];
    for cut in interval {
        let operation = usize::try_from(cut.operation).map_err(|_| mismatch())?;
        let visit = usize::try_from(cut.occurrence)
            .map_err(|_| mismatch())?
            .checked_sub(base)
            .ok_or_else(mismatch)?;
        let kind = match cut.kind {
            NextGate::Fuel => CutKind::Fuel,
            NextGate::CallDepth => CutKind::CallDepth,
            NextGate::ExpressionDepth => CutKind::ExpressionDepth,
            NextGate::Storage => CutKind::LogicalStorage,
        };
        if kind == CutKind::Fuel {
            if visit != reached {
                return Err(mismatch());
            }
            let occurrence = operation_visits.get_mut(operation).ok_or_else(mismatch)?;
            *occurrence = occurrence.checked_add(1).ok_or_else(mismatch)?;
            let facts = plan
                .operation_facts_at(operation, *occurrence)
                .ok_or_else(mismatch)?;
            let mut cursor = TemplateCursor {
                operation,
                ..TemplateCursor::default()
            };
            // EV2's entire post-seed queue is retained. Geometry and the
            // ordinary projection independently check that none of these
            // occurrences triggers a conditional Task-growth cut.
            let expected = facts.template.iter().filter_map(|step| {
                (step.condition != EventCondition::OnGrowth)
                    .then_some(step.cut)
                    .flatten()
            });
            for (index, kind) in expected.enumerate() {
                *cursor.kinds.get_mut(index).ok_or_else(mismatch)? = Some(kind);
            }
            *visits.get_mut(visit).ok_or_else(mismatch)? = cursor;
            reached += 1;
        }
        if visit >= reached {
            return Err(mismatch());
        }
        let cursor = visits.get_mut(visit).ok_or_else(mismatch)?;
        if cursor.operation != operation || cursor.kinds.get(cursor.next) != Some(&Some(kind)) {
            return Err(mismatch());
        }
        cursor.next += 1;
    }
    if operation_visits[source.next_let] != 64
        || visits[..reached]
            .iter()
            .any(|cursor| cursor.kinds.get(cursor.next).is_some_and(Option::is_some))
    {
        return Err(mismatch());
    }
    Ok(())
}
