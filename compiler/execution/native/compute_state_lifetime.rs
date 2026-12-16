//! Original state LOCAL exit coverage, from successful binding to the final Move.

use super::{
    accounted_compute_cut_ledger::{ComputeCut, CutSite},
    accounted_machine_next::NextGate,
    compute_plan,
    plan::{LifetimeExit, LifetimeExitKind, LifetimePath, NativePlanV1},
    validate,
};
use crate::{
    execution::{contract::Contract, ExecutionError},
    hir::{ExprKind, LocalId},
};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 seed state LOCAL lifetime")
}

pub(super) const EXIT_COUNT: usize = 33;

/// Derive exit ownership from the independently checked, source-bound
/// compute cut ledger. The caller accounts for the exact result allocation.
/// No independently allocated geometry or source proposal is required.
pub(super) fn exits_from_checked_cuts(
    plan: &NativePlanV1<'_>,
    source: &compute_plan::ComputeStructure,
    cuts: &[ComputeCut],
    result: &mut Vec<LifetimeExit>,
    work: validate::SourceWork<'_>,
) -> Result<(), ExecutionError> {
    use NextGate::{CallDepth, ExpressionDepth, Fuel, Storage};

    work(1)?;
    if cuts.len() != super::accounted_compute_cut_ledger::CUTS
        || !result.is_empty()
        || result.capacity() < EXIT_COUNT
    {
        return Err(mismatch());
    }
    let [moved] = plan
        .operations
        .get(source.root_return)
        .ok_or_else(mismatch)?
        .children
        .as_slice()
    else {
        return Err(mismatch());
    };
    let mut binding = None;
    let mut moving = None;
    let mut seen_call = 1;
    let mut seen_expression = 1;
    let mut seen_storage = 1;
    work(super::compute_loop_colors::OPERATIONS)?;
    let mut fuel_owners = [false; super::compute_loop_colors::OPERATIONS];
    for (index, cut) in cuts.iter().enumerate() {
        work(1)?;
        let operation = usize::try_from(cut.operation).map_err(|_| mismatch())?;
        if cut.site == CutSite::LocalPublication && operation == source.initial_let {
            if moving.is_some() || binding.replace(index).is_some() {
                return Err(mismatch());
            }
        } else if cut.site == CutSite::MoveLookup {
            if operation != *moved || binding.is_none() || moving.replace(index).is_some() {
                return Err(mismatch());
            }
        }
        match cut.kind {
            Fuel if moving.is_some() => return Err(mismatch()),
            Fuel if binding.is_some() => {
                *fuel_owners.get_mut(operation).ok_or_else(mismatch)? = true;
            }
            CallDepth if cut.prospective > seen_call => {
                if binding.is_some() {
                    return Err(mismatch());
                }
                seen_call = cut.prospective;
            }
            ExpressionDepth if cut.prospective > seen_expression => {
                if binding.is_some() {
                    return Err(mismatch());
                }
                seen_expression = cut.prospective;
            }
            Storage if cut.prospective > seen_storage => {
                if moving.is_some()
                    || binding.is_some_and(|publication| publication < index)
                        && !fuel_owners.get(operation).copied().ok_or_else(mismatch)?
                {
                    return Err(mismatch());
                }
                seen_storage = cut.prospective;
            }
            _ => (),
        }
    }
    if binding.is_none()
        || moving.is_none()
        || !fuel_owners.get(*moved).copied().ok_or_else(mismatch)?
    {
        return Err(mismatch());
    }
    work(1)?;
    result.push(LifetimeExit {
        path: LifetimePath::Normal,
        operation: *moved,
        kind: LifetimeExitKind::Transferred,
    });
    for (operation, reached) in fuel_owners.into_iter().enumerate() {
        work(1)?;
        if reached {
            if result.len() == EXIT_COUNT {
                return Err(mismatch());
            }
            work(1)?;
            result.push(LifetimeExit {
                path: LifetimePath::ConfiguredLimit,
                operation,
                kind: LifetimeExitKind::RetainedAtTerminal,
            });
        }
    }
    if result.len() != EXIT_COUNT {
        return Err(mismatch());
    }
    Ok(())
}

pub(super) fn exits(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<Vec<LifetimeExit>, ExecutionError> {
    validate::structural_approval(plan, retained, retained.entry())?;
    validate::relationships(plan)?;
    validate::edges(plan)?;
    let source = compute_plan::structure(plan).map_err(|_| mismatch())?;
    let path = compute_plan::nominal_control_path(plan).map_err(|_| mismatch())?;
    if !matches!(path.last(), Some(r) if (r.after_x, r.after_left) == (140, 0)) {
        return Err(mismatch());
    }
    let [moved] = plan.operations[source.root_return].children.as_slice() else {
        return Err(mismatch());
    };
    let state_moves = plan.operations.iter().enumerate().filter_map(|(id, op)| {
        (op.function == plan.root
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Local(LocalId(0)))
            ))
        .then_some(id)
    });
    if !state_moves.eq([*moved]) {
        return Err(mismatch());
    }
    let occurrences = compute_plan::occurrence_proposal(plan).map_err(|_| mismatch())?;
    let seed = plan.operations[source.seed_entry].function;
    let step = plan.operations[source.step_entry].function;
    // The original initial Let is the only creation of state. The structural
    // walk restricts the other statements to the scalar next Let and in-place
    // field assignments, and seed runs once before the first root Goto.
    let mut result = Vec::new();
    for (operation, row) in plan.operations.iter().enumerate() {
        if row.function == seed
            || [source.root_entry, source.initial_let, source.seed_call].contains(&operation)
        {
            continue;
        }
        if (row.function != plan.root && row.function != step)
            || occurrences
                .by_operation
                .get(operation)
                .map_or(true, |count| *count == 0)
        {
            return Err(mismatch());
        }
        // At each reached charge, choosing the previous fuel total denies
        // this operation before any of its effects. This includes the Move
        // operand's own charge: at that cut state is still LOCAL.
        result.push(LifetimeExit {
            path: LifetimePath::ConfiguredLimit,
            operation,
            kind: LifetimeExitKind::RetainedAtTerminal,
        });
    }
    let book = compute_plan::nominal_complete_geometry(plan).map_err(|_| mismatch())?;
    let binding = book
        .rows()
        .iter()
        .rposition(|cut| cut.operation == source.initial_let);
    let move_lookup = book.rows().iter().position(|cut| cut.operation == *moved);
    let (Some(binding), Some(move_lookup)) = (binding, move_lookup) else {
        return Err(mismatch());
    };
    if binding >= move_lookup || result.len() != 32 {
        return Err(mismatch());
    }
    let mut high = 0;
    for (index, cut) in book.rows().iter().enumerate() {
        if cut.prospective_bytes <= high {
            continue;
        }
        high = cut.prospective_bytes;
        if index >= move_lookup
            || (index > binding && !result.iter().any(|exit| exit.operation == cut.operation))
        {
            return Err(mismatch());
        }
    }
    // Depth-one failure first happens during seed, before this LOCAL exists.
    // Lowering several limits can only shorten the common deterministic
    // prefix to the earliest of the independently selected first failures.
    result.insert(
        0,
        LifetimeExit {
            path: LifetimePath::Normal,
            operation: *moved,
            kind: LifetimeExitKind::Transferred,
        },
    );
    Ok(result)
}

/// Compare the independent diagnostic ledger with the source exit inventory.
/// Neither input asserts an actual native slot state or a complete plan seal.
pub(super) fn check_checked_cuts(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    cuts: &[ComputeCut],
) -> Result<(), ExecutionError> {
    let expected = exits(plan, retained)?;
    let source = compute_plan::structure(plan).map_err(|_| mismatch())?;
    let binding = cuts
        .iter()
        .position(|cut| {
            cut.operation as usize == source.initial_let && cut.site == CutSite::LocalPublication
        })
        .ok_or_else(mismatch)?;
    let moving = cuts
        .iter()
        .position(|cut| cut.site == CutSite::MoveLookup)
        .ok_or_else(mismatch)?;
    if binding >= moving {
        return Err(mismatch());
    }
    let (moved, required) = expected.split_first().ok_or_else(mismatch)?;
    let mut retained_at = [false; 40];
    for cut in &cuts[binding + 1..moving] {
        if cut.kind == NextGate::Fuel {
            *retained_at
                .get_mut(cut.operation as usize)
                .ok_or_else(mismatch)? = true;
        }
    }
    if cuts[moving].operation as usize != moved.operation
        || cuts[moving + 1..]
            .iter()
            .any(|cut| cut.kind == NextGate::Fuel)
        || retained_at
            .into_iter()
            .enumerate()
            .filter_map(|(op, seen)| seen.then_some(op))
            .ne(required.iter().map(|exit| exit.operation))
    {
        return Err(mismatch());
    }
    Ok(())
}
