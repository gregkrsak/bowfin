//! A closed, pre-emission check of the original compute timeline.

use super::{
    accounted_compute_cut_ledger::ComputeCut,
    accounted_machine_next::NextGate,
    accounted_occurrences::OrderedNominal,
    admit::AdmittedAttempt,
    compute_candidate_binding::{self, EncodedCompute},
    compute_join_budget::{with_budget, Budget},
    compute_join_stops::StopVerifier,
    compute_join_transcript::Transcript,
    compute_limit_frontier,
    compute_loop_colors::{self, LoopSource},
    compute_plan,
    compute_slot_payloads::Oracle,
    compute_slot_replay::Replay,
    compute_work_evidence::{self, PreparedWork, TimelineBoundary, TimelineEvent},
    fixture::Attempt,
    plan::{
        compute_schedule, EventOperand, GeometryVector, NativePlanV1, SlotAction, StaticMaxima,
    },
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
                (control, stopped_control),
                None,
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
        (control, stopped_control),
        None,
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

/// Independently rebuild the checked representation's nominal source
/// authority under its original opaque approval. Neither the wire object nor
/// any constructor-derived maxima enter this pass.
pub(super) fn check_dictionary_source<'p>(
    admitted: &AdmittedAttempt<'_, '_>,
    plan: &'p NativePlanV1<'p>,
    cuts: &'p [ComputeCut],
    ordered: &OrderedNominal,
    geometry_order: &[usize],
    budget: &Budget<'_, '_, '_>,
) -> Result<(StaticMaxima, [u8; 32]), ExecutionError> {
    let original = admitted.contract();
    let attempt = admitted.attempt();
    budget.require_attempt(attempt)?;
    attempt.require_executable(plan.executable)?;
    #[cfg(test)]
    characterization::phase("p2/source-ownership", attempt);
    let (source, peak_slots) =
        compute_loop_colors::prepare_accounted_with_peak(plan, original, budget)?;
    let source = budget.boxed(source)?;
    source.check_installed_colors(plan, budget)?;

    #[cfg(test)]
    characterization::phase("p2/independent-geometry", attempt);
    compute_plan::check_canonical_geometry_order(plan, &source, budget, geometry_order)?;
    // The exact chronological walk above checked every body against original
    // geometry before it could contribute a retained capacity.
    budget.work(3)?;
    let mut capacities = [0; 3];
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

    #[cfg(test)]
    characterization::phase("p2/independent-schedule", attempt);
    compute_schedule::check_facts_and_suffixes(plan, admitted, &source, ordered, budget)?;
    compute_limit_frontier::check_scheduled_accounted(plan, cuts, geometry_order, budget)?;
    let prepared = budget.boxed(compute_work_evidence::bind_joined_source(
        plan, original, &source, budget,
    )?)?;

    #[cfg(test)]
    characterization::phase("p2/stopped-histories", attempt);
    budget.work(4)?;
    let mut stats = HistoryMaxima::default();
    let timeline = replay_history(
        &prepared,
        original,
        cuts,
        attempt,
        budget,
        (Control::None, false),
        Some(&mut stats),
    )?;
    budget.work(11)?;
    let events = u32::try_from(stats.nominal.max(stats.stopped)).map_err(|_| maxima_error())?;
    if events > 16_384 || peak_slots > super::carrier::SLOT_CAPACITY as u32 {
        return Err(maxima_error());
    }
    let [frames, tasks, values] = capacities;
    let [call_depth, expression_depth] = stats.depths;
    let maxima = StaticMaxima {
        frames,
        tasks,
        values,
        slots: peak_slots,
        events,
        call_depth: u32::try_from(call_depth).map_err(|_| maxima_error())?,
        expression_depth: u32::try_from(expression_depth).map_err(|_| maxima_error())?,
        loop_iterations: *source
            .occurrences
            .get(source.shape.next_let)
            .ok_or_else(maxima_error)?,
    };
    Ok((maxima, timeline))
}

fn maxima_error() -> ExecutionError {
    ExecutionError::integrity("N1 independently checked dictionary maxima")
}

#[derive(Default)]
struct HistoryMaxima {
    nominal: usize,
    stopped: usize,
    depths: [u64; 2],
}

impl HistoryMaxima {
    fn observe(
        &mut self,
        event: &TimelineEvent<'_>,
        stopped_suffix: Option<usize>,
        budget: &Budget<'_, '_, '_>,
    ) -> Result<(), ExecutionError> {
        budget.work(1)?;
        let (position, emitted) = match *event {
            TimelineEvent::Slot { position, .. } => (position, true),
            TimelineEvent::Boundary { position, row, .. } => (position, row.is_some()),
        };
        if position.ordinal != self.nominal {
            return Err(maxima_error());
        }
        self.nominal = self
            .nominal
            .checked_add(usize::from(emitted))
            .ok_or_else(maxima_error)?;
        if let Some(suffix_rows) = stopped_suffix {
            budget.work(4)?;
            let TimelineEvent::Boundary { cut: Some(cut), .. } = *event else {
                return Err(maxima_error());
            };
            let fuel_reach = usize::from(cut.cut.kind == NextGate::Fuel);
            let events = self
                .nominal
                .checked_add(fuel_reach)
                .and_then(|prefix| prefix.checked_add(suffix_rows))
                .ok_or_else(maxima_error)?;
            self.stopped = self.stopped.max(events);
        }
        Ok(())
    }
}

fn replay_history<'p>(
    prepared: &PreparedWork<'p>,
    original: &Contract<'_>,
    cuts: &'p [ComputeCut],
    attempt: &Attempt<'_>,
    budget: &Budget<'_, '_, '_>,
    (control, stopped_control): (Control, bool),
    mut maxima: Option<&mut HistoryMaxima>,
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
        let suffix_rows =
            stops.observe(plan, &event, replay.inventory(), budget, stopped_control)?;
        if let Some(maxima) = maxima.as_deref_mut() {
            maxima.observe(&event, suffix_rows, budget)?;
        }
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
    if let Some(maxima) = maxima {
        budget.work(2)?;
        maxima.depths = stops.depth_maxima();
    }
    #[cfg(test)]
    characterization::phase("join/transcript-finish", attempt);
    transcript.finish(budget)
}

fn control_error() -> ExecutionError {
    ExecutionError::integrity("N1 compute joined mutation was not rejected")
}
