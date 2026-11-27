//! Static maxima for the checked compute schedule.

use super::{
    accounted_compute_cut_ledger::ComputeCut,
    accounted_machine_next::NextGate,
    admit::AdmittedAttempt,
    compute_join_budget::Budget,
    compute_join_stops::select_suffix_at,
    compute_loop_colors::LoopSource,
    compute_work_evidence::{self, TimelineEvent},
    plan::{GeometryVector, NativePlanV1, StaticMaxima},
};
use crate::execution::ExecutionError;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 dictionary plan maxima")
}

/// Derive from the original recurrence and the checked chronological cuts and
/// storage schedule. The color proof measures simultaneous live and held
/// rows between cuts. The lawful stop histories are common prefixes followed
/// by their already checked, separately stored suffix.
pub(super) fn derive<'p>(
    admitted: &AdmittedAttempt<'_, '_>,
    plan: &'p NativePlanV1<'p>,
    source: &LoopSource,
    cuts: &'p [ComputeCut],
    budget: &Budget<'_, '_, '_>,
) -> Result<StaticMaxima, ExecutionError> {
    budget.require_attempt(admitted.attempt())?;
    admitted.attempt().require_executable(plan.executable)?;
    let mut capacities = [0_u32; 3];
    for row in &plan.geometry {
        budget.work(1)?;
        if !row.retained {
            continue;
        }
        for component in &row.components {
            budget.work(1)?;
            let index = match component.vector {
                GeometryVector::Frames => 0,
                GeometryVector::Tasks => 1,
                GeometryVector::Values => 2,
                _ => continue,
            };
            capacities[index] = capacities[index].max(component.after.capacity);
        }
    }
    budget.work(source.colors.len())?;
    let slots = u32::from(
        source
            .colors
            .iter()
            .copied()
            .flatten()
            .max()
            .ok_or_else(invalid)?,
    ) + 1;
    let original = admitted.contract();
    let prepared = budget.boxed(compute_work_evidence::bind_joined_source(
        plan, original, source, budget,
    )?)?;
    let mut rows = 0_usize;
    let mut stopped_rows = 0_usize;
    let mut call_depth = 0_u64;
    let mut expression_depth = 0_u64;
    compute_work_evidence::check_joined(
        &prepared,
        original,
        cuts,
        |operation, occurrence| plan.operation_facts_at(operation, occurrence),
        budget,
        |event| {
            budget.work(1)?;
            match event {
                TimelineEvent::Slot { .. } => rows += 1,
                TimelineEvent::Boundary { position, row, cut } => {
                    rows += usize::from(row.is_some());
                    if let Some(cut) = cut {
                        budget.work(1)?;
                        let kind = cut.cut.kind;
                        match kind {
                            NextGate::CallDepth => call_depth = call_depth.max(cut.cut.prospective),
                            NextGate::ExpressionDepth => {
                                expression_depth = expression_depth.max(cut.cut.prospective);
                            }
                            _ => (),
                        }
                        let suffix = select_suffix_at(
                            plan,
                            cut.cut.operation as usize,
                            cut.occurrence,
                            cut.template_index,
                            budget,
                        )?
                        .ok_or_else(invalid)?;
                        let count = position
                            .ordinal
                            .checked_add(1 + usize::from(kind == NextGate::Fuel))
                            .and_then(|prefix| prefix.checked_add(suffix.steps.len()))
                            .ok_or_else(invalid)?;
                        stopped_rows = stopped_rows.max(count);
                    }
                }
            }
            Ok(())
        },
    )?;
    let events = u32::try_from(rows.max(stopped_rows)).map_err(|_| invalid())?;
    if events > 16_384 || slots > 16 {
        return Err(invalid());
    }
    Ok(StaticMaxima {
        frames: capacities[0],
        tasks: capacities[1],
        values: capacities[2],
        slots,
        events,
        call_depth: u32::try_from(call_depth).map_err(|_| invalid())?,
        expression_depth: u32::try_from(expression_depth).map_err(|_| invalid())?,
        loop_iterations: *source
            .occurrences
            .get(source.shape.next_let)
            .ok_or_else(invalid)?,
    })
}
