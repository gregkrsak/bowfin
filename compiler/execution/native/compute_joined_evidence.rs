//! A closed, pre-emission check of the original compute timeline.

use super::{
    accounted_compute_cut_ledger::ComputeCut,
    admit::AdmittedAttempt,
    compute_candidate_binding::{self, EncodedCompute},
    compute_join_budget::{with_budget, Budget},
    compute_join_stops::StopVerifier,
    compute_join_transcript::Transcript,
    compute_limit_frontier,
    compute_loop_colors::LoopSource,
    compute_plan,
    compute_slot_payloads::Oracle,
    compute_slot_replay::Replay,
    compute_work_evidence::{self, PreparedWork, TimelineBoundary, TimelineEvent},
    fixture::Attempt,
    plan::{EventOperand, NativePlanV1, SlotAction},
};
use crate::execution::{contract::Contract, ExecutionError};

#[cfg(test)]
use super::joined_characterization as characterization;


#[derive(Debug, PartialEq, Eq)]
pub(super) struct JoinedBindings {
    pub(super) timeline: [u8; 32],
    pub(super) candidate: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    None,
    /// Preserve the isolated work order and slot row order but move the
    /// first slot mutation after the next work/cut record.
    ShiftAcrossBoundary,
    /// Preserve every position and generation while changing the payload.
    NonzeroVacancy,
    /// Reserve all but one fewer byte than the replay owner needs.
    DenyReplayAllocation,
}

pub(super) fn check(
    admitted: &AdmittedAttempt<'_, '_>,
    plan: &NativePlanV1<'_>,
    cuts: &[ComputeCut],
    control: Control,
    stopped_control: bool,
) -> Result<JoinedBindings, ExecutionError> {
    let original = admitted.contract();
    let attempt = admitted.attempt();
    attempt.require_executable(plan.executable)?;
    let mut digest = None;
    // SAFETY: Scratch, the oracle's row buffers and every temporary owner
    // die inside the budget boundary, including on any rejected row.
    unsafe {
        with_budget(attempt, |budget| {
            let prepared = budget.boxed(compute_work_evidence::prepare_joined_source(
                plan, original, budget,
            )?)?;
            compute_plan::check_accounted_geometry(
                plan,
                &prepared.shape,
                &prepared.iterations,
                budget,
            )?;
            compute_limit_frontier::check_accounted(plan, &prepared.shape, cuts, budget)?;
            let timeline = replay_history(
                &prepared,
                original,
                cuts,
                attempt,
                budget,
                control,
                stopped_control,
            )?;
            digest = Some(JoinedBindings {
                timeline,
                candidate: compute_candidate_binding::digest_accounted(plan, admitted, budget)?,
            });
            Ok(())
        })?;
    }
    digest.ok_or_else(|| ExecutionError::integrity("N1 compute joined missing digest"))
}

/// Join the same checked owner, geometry order, source context and diagnostic
/// buffers already retained on this attempt. The supplied-plan regression
/// above still starts from an externally assembled candidate.
pub(super) fn check_live<'p>(
    admitted: &AdmittedAttempt<'_, '_>,
    plan: &'p NativePlanV1<'p>,
    cuts: &'p [ComputeCut],
    source: &LoopSource,
    (geometry_order, encoded): (&[usize], &EncodedCompute<'_>),
    budget: &Budget<'_, '_, '_>,
    (control, stopped_control): (Control, bool),
) -> Result<JoinedBindings, ExecutionError> {
    let original = admitted.contract();
    let attempt = admitted.attempt();
    budget.require_attempt(attempt)?;
    attempt.require_executable(plan.executable)?;
    #[cfg(test)]
    characterization::phase("join/source", attempt);
    let prepared = budget.boxed(compute_work_evidence::bind_joined_source(
        plan, original, source, budget,
    )?)?;
    #[cfg(test)]
    characterization::phase("join/frontier", attempt);
    compute_limit_frontier::check_scheduled_accounted(plan, cuts, geometry_order, budget)?;
    let timeline = replay_history(
        &prepared,
        original,
        cuts,
        attempt,
        budget,
        control,
        stopped_control,
    )?;
    // The reviewed diagnostic buffers remain borrowed through the full join.
    // The digest identifies this input without re-encoding it.
    #[cfg(test)]
    characterization::phase("join/candidate-digest", attempt);
    budget.work(encoded.digest.len())?;
    Ok(JoinedBindings {
        timeline,
        candidate: encoded.digest,
    })
}

fn replay_history<'p>(
    prepared: &PreparedWork<'p>,
    original: &Contract<'_>,
    cuts: &'p [ComputeCut],
    attempt: &Attempt<'_>,
    budget: &Budget<'_, '_, '_>,
    control: Control,
    stopped_control: bool,
) -> Result<[u8; 32], ExecutionError> {
    let plan = prepared.plan;
    let mut changed = false;
    #[cfg(test)]
    characterization::phase("join/replay-owners", attempt);
    let oracle = Oracle::build(plan, original, budget)?;
    let vacancy = if matches!(control, Control::NonzeroVacancy) {
        let facts = plan.operation_facts_at(4, 1).ok_or_else(control_error)?;
        budget.work(facts.template.len())?;
        let original = facts
            .template
            .iter()
            .find(|row| {
                row.slot_action == Some(SlotAction::Vacate)
                    && matches!(row.activation, EventOperand::ActivationId)
                    && matches!(row.subject, EventOperand::Constant(_))
                    && row.payload0 == EventOperand::Constant(0)
                    && row.payload1 == EventOperand::Constant(0)
            })
            .ok_or_else(control_error)?;
        // All four operand nodes are leaves. This test row has no
        // heap-owned operands to clone.
        budget.work(4)?;
        let mut substitute = original.clone();
        substitute.payload0 = EventOperand::Constant(1);
        Some((original, substitute))
    } else {
        None
    };
    let replay = Replay::new(plan, prepared, &oracle, budget)?;
    let mut replay = {
        let _reservation = if matches!(control, Control::DenyReplayAllocation) {
            budget.work(1)?;
            let room = std::mem::size_of_val(&replay)
                .checked_sub(1)
                .ok_or_else(control_error)?;
            let spare = attempt
                .remaining()
                .1
                .checked_sub(room)
                .ok_or_else(control_error)?;
            Some(budget.buffer::<u8>(spare)?)
        } else {
            None
        };
        budget.boxed(replay)?
    };
    let mut stops = budget.boxed(StopVerifier::new(budget)?)?;
    let mut transcript = budget.boxed(Transcript::new(budget)?)?;
    let mut deferred = budget.buffer(5)?;
    transcript.start(budget)?;
    #[cfg(test)]
    characterization::phase("join/walk", attempt);
    let mut accept = |event| {
        replay.accept(event, |units| budget.work(units))?;
        stops.observe(plan, &event, replay.inventory(), budget, stopped_control)?;
        let result = transcript.observe(budget, event);
        #[cfg(test)]
        if result.is_ok() {
            characterization::event(event);
        }
        #[cfg(test)]
        if result.is_err() {
            let position = match event {
                TimelineEvent::Slot { position, .. } | TimelineEvent::Boundary { position, .. } => {
                    position
                }
            };
            eprintln!(
                "joined transcript rejected at prior accepted position count {}: {position:?}",
                position.ordinal
            );
        }
        result
    };
    compute_work_evidence::check_joined(
        prepared,
        original,
        cuts,
        |operation, occurrence| plan.operation_facts_at(operation, occurrence),
        budget,
        |event| {
            if matches!(control, Control::ShiftAcrossBoundary) && !changed {
                match event {
                    TimelineEvent::Slot { position, .. }
                        if matches!(position.boundary, TimelineBoundary::Cut(..)) =>
                    {
                        return deferred.push(event);
                    }
                    TimelineEvent::Boundary {
                        mut position,
                        row,
                        cut,
                    } if deferred.len() != 0 => {
                        changed = true;
                        position.ordinal = position
                            .ordinal
                            .checked_sub(deferred.len())
                            .ok_or_else(control_error)?;
                        accept(TimelineEvent::Boundary { position, row, cut })?;
                        // Only the interleaving and its chronological
                        // ordinal change. Both isolated subsequences
                        // keep each original source-owned event.
                        for delayed in deferred.as_slice() {
                            let TimelineEvent::Slot { mut position, row } = *delayed else {
                                return Err(control_error());
                            };
                            position.ordinal =
                                position.ordinal.checked_add(1).ok_or_else(control_error)?;
                            accept(TimelineEvent::Slot { position, row })?;
                        }
                        return Ok(());
                    }
                    _ => (),
                }
            }
            if !changed {
                if let (Some((original, wrong)), TimelineEvent::Slot { position, row }) =
                    (&vacancy, event)
                {
                    if std::ptr::eq(*original, row) {
                        changed = true;
                        return accept(TimelineEvent::Slot {
                            position,
                            row: wrong,
                        });
                    }
                }
            }
            accept(event)
        },
    )?;
    if !matches!(control, Control::None) {
        return Err(control_error());
    }
    #[cfg(test)]
    characterization::phase("join/inventory-and-stops", attempt);
    budget.work(super::compute_loop_colors::OPERATIONS + super::carrier::SLOT_CAPACITY + 1)?;
    replay.finish()?;
    stops.finish(budget, stopped_control)?;
    #[cfg(test)]
    characterization::phase("join/transcript-finish", attempt);
    transcript.finish(budget)
}

fn control_error() -> ExecutionError {
    ExecutionError::integrity("N1 compute joined mutation was not rejected")
}
