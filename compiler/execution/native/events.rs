//! Arithmetic primitives for the N1 geometry and EV2 event proof.
//!
//! These helpers are deliberately not a plan validator: callers must derive
//! their inputs independently from the approved MIR and machine capacity trace.
//! Until that derivation and full ordered event replay exist, these checks must
//! not authorize emission or native entry.

#[cfg(test)]
#[path = "events/custody_tests.rs"]
mod custody_tests;

#[cfg(test)]
#[path = "compute_seed_event_order.rs"]
pub(in crate::execution::native) mod compute_seed_event_order;
#[path = "events/compute_seed_hold.rs"]
pub(super) mod compute_seed_hold;

#[cfg(test)]
#[path = "events/wide_order_controls.rs"]
mod wide_order_controls;

/// One component of a prospective logical-storage reservation. A combined
/// frame/parameter reservation has more than one component; reserve(0) is
/// represented by an empty slice or by a zero-capacity delta, never omitted by
/// the caller from its event trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CapacityDelta {
    pub before: u64,
    pub after: u64,
    pub unit_bytes: u64,
}

/// Calculate a prospective storage cut with checked arithmetic. This does not
/// establish that the capacities, units, operation or publication are correct;
/// each must be independently derived and compared by the plan validator.
pub(super) fn prospective_storage(current: u64, deltas: &[CapacityDelta]) -> Option<u64> {
    deltas.iter().try_fold(current, |sum, delta| {
        let growth = delta.after.checked_sub(delta.before)?;
        sum.checked_add(growth.checked_mul(delta.unit_bytes)?)
    })
}

/// Check the arithmetic and schedule of a proposed site's exact storage cuts.
/// The caller must independently reproduce and compare the complete ordered
/// list from the approved MIR; internally consistent proposed rows are not a
/// geometry proof. Zero-component reserve(0) cuts remain present as rows.
pub(super) fn geometry_arithmetic_is_consistent(plan: &super::plan::NativePlanV1<'_>) -> bool {
    use super::plan::GeometryVector;
    if plan.geometry.is_empty() {
        return false;
    }
    plan.geometry.iter().all(|cut| {
        if cut.operation >= plan.operations.len() {
            return false;
        }
        let prospective = cut
            .components
            .iter()
            .try_fold(cut.current_bytes, |sum, component| {
                let unit = match component.vector {
                    GeometryVector::Frames => 88,
                    GeometryVector::Tasks => 136,
                    GeometryVector::Values => 48,
                    GeometryVector::FrameSlots => 64,
                    GeometryVector::RecordFields => 56,
                    GeometryVector::PublicFields => 24,
                };
                if component.unit_bytes != unit
                    || component.before.length > component.before.capacity
                    || component.after.length > component.after.capacity
                    || component.after.capacity < component.before.capacity
                    || component.grows != (component.after.capacity > component.before.capacity)
                {
                    return None;
                }
                prospective_storage(
                    sum,
                    &[CapacityDelta {
                        before: u64::from(component.before.capacity),
                        after: u64::from(component.after.capacity),
                        unit_bytes: component.unit_bytes,
                    }],
                )
            });
        prospective == Some(cut.prospective_bytes)
    })
}

/// Reject impossible framing before ordered replay. Success here is only a
/// necessary condition: it does not establish any semantic validity or permit
/// creation of a validated view. In particular every identity, payload, stack
/// edge, cut, slot transition and terminal must still match the approved plan.
pub(super) fn framing_is_bounded(events: &[super::carrier::N1EventV1], budget: usize) -> bool {
    framing_is_bounded_inner(events, budget, &mut || Ok(())).unwrap_or(false)
}

/// Detached provisional accounting: one fixed debit and one per visited
/// event are only a partial lower-level charge, not a complete cost bound.
pub(super) enum AccountedFraming<'b> {
    Valid(ProvisionalReplayClaim<'b>),
    Invalid,
}
pub(super) fn framing_is_bounded_accounted<'b>(
    events: &[super::carrier::N1EventV1],
    budget: usize,
    claim: ProvisionalReplayClaim<'b>,
) -> Result<AccountedFraming<'b>, super::super::machine::conformance::Incomplete> {
    if framing_is_bounded_inner(events, budget, &mut || claim.charge_work(1))? {
        Ok(AccountedFraming::Valid(claim))
    } else {
        Ok(AccountedFraming::Invalid)
    }
}

/// Owner-scoped partial framing only; success is not a replay admission.
pub(super) fn owner_partial_framing(
    events: &[super::carrier::N1EventV1],
    budget: usize,
    claim: &ProvisionalReplayClaim<'_>,
) -> Result<bool, super::super::machine::conformance::Incomplete> {
    framing_is_bounded_inner(events, budget, &mut || claim.charge_work(1))
}

fn framing_is_bounded_inner(
    events: &[super::carrier::N1EventV1],
    budget: usize,
    charge: &mut impl FnMut() -> Result<(), super::super::machine::conformance::Incomplete>,
) -> Result<bool, super::super::machine::conformance::Incomplete> {
    use super::carrier::{EVENT_CAPACITY, SLOT_CAPACITY};
    charge()?;
    if budget > EVENT_CAPACITY || events.len() > budget {
        return Ok(false);
    }
    for (index, event) in events.iter().enumerate() {
        charge()?;
        if event.sequence != index as u64 || !(1..=14).contains(&event.kind) {
            return Ok(false);
        }
        let valid = match event.kind {
            1 | 13 => (1..=4).contains(&event.subject),
            7 => {
                let slot = (event.subject & 0xffff) as usize;
                let action = event.subject >> 16;
                slot < SLOT_CAPACITY && (1..=4).contains(&action)
            }
            8 => {
                let source = (event.subject & 0xffff) as usize;
                let destination = (event.subject >> 16) as usize;
                source < SLOT_CAPACITY && destination < SLOT_CAPACITY
            }
            9 | 10 => event.payload0 <= 1,
            _ => true,
        };
        if !valid {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Authenticate the framing input to replay against one original invocation.
/// This is deliberately not a replay proof or a validated semantic view: the
/// inspected product, queues, occurrence order, slots, cuts and outcome still
/// require independent validation. Exhausted evidence cannot qualify.
pub(super) struct CarrierReplayPrecheck<'c, 'p, 'a> {
    pub(super) events: &'c [super::carrier::N1EventV1],
    carrier: &'c super::carrier::N1CarrierV1,
    input: super::carrier::N1InputV1,
    association: super::carrier::N1AssociationV1,
    nonce: u64,
    plan: &'p super::plan::NativePlanV1<'a>,
    /// Nonce scan, recorded-counter admission and event framing work. The
    /// full driver must charge these to its shared budget, along with product
    /// authentication/canonicalization and all subsequent replay work.
    pub(super) work: usize,
}
/// A necessary guard only; true does not establish product, plan, carrier,
/// invocation custody or complete accounting.
pub(in crate::execution) fn owner_scope_precheck_gate(
    activity: &super::super::machine::conformance::n1::NativeZeroActivity<'_>,
) -> bool {
    activity.is_owner_scoped()
}
pub(super) fn carrier_replay_precheck<'c, 'p, 'a>(
    carrier: &'c super::carrier::N1CarrierV1,
    original_input: &super::carrier::N1InputV1,
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
    activity: &super::super::machine::conformance::n1::NativeZeroActivity<'_>,
    nonce_work_limit: usize,
) -> Result<CarrierReplayPrecheck<'c, 'p, 'a>, super::carrier::EnvelopeError> {
    use super::carrier::{EnvelopeError, EvidenceState};
    // Synthetic counter controls never constitute a native owner scope.
    if !owner_scope_precheck_gate(activity) {
        return Err(EnvelopeError::Incomplete);
    }
    let (_, association) = product
        .for_plan(validated)
        .map_err(|_| EnvelopeError::Incomplete)?;
    let counts = activity.counts();
    if counts.creations != 0
        || counts.starts != 0
        || counts.steps != 0
        || original_input.root as usize != validated.plan().root.0
    {
        return Err(EnvelopeError::Incomplete);
    }
    let nonce_scan = match activity.is_recorded(nonce_work_limit) {
        Ok((true, work)) => work,
        _ => return Err(EnvelopeError::Incomplete),
    };
    if super::carrier::precheck_carrier(
        carrier,
        original_input,
        &association,
        activity.nonce(),
        false,
    )? != EvidenceState::Complete
    {
        return Err(EnvelopeError::Incomplete);
    }
    let count =
        usize::try_from(carrier.header.event_count).map_err(|_| EnvelopeError::Incomplete)?;
    let events = carrier
        .events
        .get(..count)
        .ok_or(EnvelopeError::Incomplete)?;
    if !framing_is_bounded(events, carrier.header.event_capacity as usize) {
        return Err(EnvelopeError::Incomplete);
    }
    let work = nonce_scan
        .checked_add(activity.admission_work())
        .and_then(|n| n.checked_add(count))
        .ok_or(EnvelopeError::Incomplete)?;
    Ok(CarrierReplayPrecheck {
        events,
        carrier,
        input: *original_input,
        association,
        nonce: activity.nonce(),
        plan: validated.plan(),
        work,
    })
}

impl CarrierReplayPrecheck<'_, '_, '_> {
    /// Out-of-band identity gate. It reads no peer, changes no replay state
    /// and spends none of this invocation's budget on a crossed candidate.
    /// Product bytes still require their separate post-emission proof.
    fn admit_same_carrier(
        &self,
        candidate: &super::carrier::N1CarrierV1,
    ) -> Result<(), super::carrier::EnvelopeError> {
        use super::carrier::EnvelopeError;
        if !std::ptr::eq(self.carrier, candidate)
            || self.nonce == 0
            || self.input.run_nonce != self.nonce
            || candidate.input != self.input
            || candidate.association != self.association
            || candidate.header.run_nonce != self.nonce
        {
            return Err(EnvelopeError::AssociationRejected);
        }
        Ok(())
    }
}

/// Same-carrier fuel arithmetic component. It cannot establish that all
/// planned cuts occurred or that an event is the next scheduled occurrence;
/// the enclosing driver must prove those facts and debit its shared budget.
struct FuelReplay<'b, 'c, 'p, 'a> {
    precheck: &'b CarrierReplayPrecheck<'c, 'p, 'a>,
    fuel: u64,
    unit: u64,
    limit: u64,
    last_index: Option<usize>,
    failed: bool,
    invalid: bool,
    consumed_work: usize,
    shared: Option<&'b ReplayClaim<'b>>,
    attempt: Option<super::super::machine::conformance::n1::ReplayCorrelation>,
}
impl<'b, 'c, 'p, 'a> FuelReplay<'b, 'c, 'p, 'a> {
    pub(super) fn new(
        precheck: &'b CarrierReplayPrecheck<'c, 'p, 'a>,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
    ) -> Option<Self> {
        if !std::ptr::eq(precheck.plan, validated.plan()) || precheck.input.fuel_limit == 0 {
            return None;
        }
        // The sealed N1 plan is bound to the already validated V1 schema.
        // Reading its fixed constant avoids a fresh unaccounted extraction.
        let unit = super::super::contract::Schema::V1.fuel_unit();
        if unit != 1 {
            return None;
        }
        Some(Self {
            precheck,
            fuel: 0,
            unit,
            limit: precheck.input.fuel_limit,
            last_index: None,
            failed: false,
            invalid: false,
            consumed_work: 0,
            shared: None,
            attempt: None,
        })
    }
    pub(super) fn with_shared(
        precheck: &'b CarrierReplayPrecheck<'c, 'p, 'a>,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
        shared: &'b ReplayClaim<'b>,
    ) -> Option<Self> {
        if shared.failure().is_some() {
            return None;
        }
        let mut result = Self::new(precheck, validated)?;
        result.shared = Some(shared);
        result.attempt = shared.attempt_identity();
        Some(result)
    }
    /// The event's before/attempted values are checked against previously
    /// committed local fuel, not accepted as the source of truth.
    pub(super) fn apply(&mut self, index: usize) -> Option<bool> {
        if self.invalid {
            return None;
        }
        let result = self.apply_inner(index);
        if result.is_none() {
            self.invalid = true;
            if let Some(shared) = self.shared {
                shared.fail(
                    shared
                        .failure()
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        result
    }
    fn apply_inner(&mut self, index: usize) -> Option<bool> {
        if let Some(shared) = self.shared {
            shared.charge_work(1).ok()?;
        }
        if self.failed || self.last_index.is_some_and(|prior| index <= prior) {
            return None;
        }
        let event = self.precheck.events.get(index)?;
        if event.sequence != index as u64 || event.kind != 1 || event.subject != 1 {
            return None;
        }
        let attempted = self.fuel.checked_add(self.unit)?;
        if event.payload0 != self.fuel || event.payload1 != attempted {
            return None;
        }
        self.consumed_work = self.consumed_work.checked_add(1)?;
        self.last_index = Some(index);
        let passed = attempted <= self.limit;
        if passed {
            self.fuel = attempted;
        } else {
            self.failed = true;
        }
        Some(passed)
    }
    pub(super) fn reconcile(&self) -> bool {
        let ok = !self.invalid
            && self
                .shared
                .map_or(true, |budget| budget.failure().is_none())
            && self.fuel == self.precheck.carrier.header.fuel_used
            && (self.failed == (self.precheck.carrier.header.primary == 4));
        if !ok {
            if let Some(shared) = self.shared {
                shared.fail(super::super::machine::conformance::Incomplete::InvalidState);
            }
        }
        ok
    }
    pub(super) fn work(&self) -> usize {
        self.consumed_work
    }
}

/// A locally replayed depth occurrence, derived by the enclosing driver from
/// the approved plan and this invocation's actual work/activation stacks.
/// It is not valid to fill this from a peer, a header or a proposed ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DepthOccurrence {
    operation: usize,
    kind: super::plan::CutKind,
    current: u32,
    attempted: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SuccessfulDepths {
    pub(super) call: u32,
    pub(super) expression: u32,
}

fn terminal_identity_fields_match(
    terminal: (u32, u32, u32),
    reached: (u32, u32, u32),
    header: (u32, u32, u32),
    actual_origin_tag: u32,
) -> bool {
    terminal == reached && header == (terminal.0, terminal.1, actual_origin_tag)
}

#[derive(Clone, Copy)]
struct FailedDepth {
    event: super::carrier::N1EventV1,
    primary: u32,
}

/// The FA4 fold is intentionally private and non-sealing. Its input must be
/// the original retained carrier, and a separate replay must establish each
/// supplied occurrence, fuel/depth ordering, queue/activation custody and
/// complete terminal ancestry. This object never repairs a header.
struct DepthReplay<'b, 'c, 'p, 'a> {
    precheck: &'b CarrierReplayPrecheck<'c, 'p, 'a>,
    next: usize,
    work_left: usize,
    spent: usize,
    maxima: SuccessfulDepths,
    pending: Option<FailedDepth>,
    stopped: bool,
    failed_primary: Option<u32>,
    shared: Option<&'b ReplayClaim<'b>>,
    attempt: Option<super::super::machine::conformance::n1::ReplayCorrelation>,
}

impl<'b, 'c, 'p, 'a> DepthReplay<'b, 'c, 'p, 'a> {
    fn new(
        precheck: &'b CarrierReplayPrecheck<'c, 'p, 'a>,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
        work_budget: usize,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        if !std::ptr::eq(precheck.plan, validated.plan())
            || precheck.input.call_depth_limit == 0
            || precheck.input.expression_depth_limit == 0
        {
            return Err(Incomplete::InvalidState);
        }
        if work_budget == 0 {
            return Err(Incomplete::Work);
        }
        Ok(Self {
            precheck,
            next: 0,
            work_left: work_budget,
            spent: 0,
            maxima: SuccessfulDepths {
                call: 0,
                expression: 0,
            },
            pending: None,
            stopped: false,
            failed_primary: None,
            shared: None,
            attempt: None,
        })
    }

    /// Visit every retained event exactly once in order. The independently
    /// derived occurrence is required for every depth cut and forbidden for
    /// all other records; skipped cuts therefore cannot update either fold.
    fn observe(
        &mut self,
        index: usize,
        occurrence: Option<DepthOccurrence>,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        use super::plan::CutKind;
        if let Some(shared) = self.shared {
            shared.charge_work(1)?;
        }
        if self.work_left == 0 {
            return Err(Incomplete::Work);
        }
        self.work_left -= 1;
        self.spent = self.spent.checked_add(1).ok_or(Incomplete::Work)?;
        if index != self.next {
            return Err(Incomplete::InvalidState);
        }
        let event = *self
            .precheck
            .events
            .get(index)
            .ok_or(Incomplete::InvalidState)?;
        if event.sequence != index as u64 {
            return Err(Incomplete::InvalidState);
        }
        self.next = self.next.checked_add(1).ok_or(Incomplete::Work)?;
        if let Some(failed) = self.pending.take() {
            let cut = failed.event;
            if occurrence.is_some()
                || event.kind != 13
                || event.subject != cut.subject
                || event.payload0 != cut.payload0
                || event.payload1 != cut.payload1
                || event.function != cut.function
                || event.block != cut.block
                || event.operation != cut.operation
                || event.activation != cut.activation
            {
                return Err(Incomplete::InvalidState);
            }
            self.failed_primary = Some(failed.primary);
            self.stopped = true;
            return Ok(());
        }
        if self.stopped && !matches!(event.kind, 6 | 14) {
            return Err(Incomplete::InvalidState);
        }
        if event.kind == 13 {
            if occurrence.is_some() || matches!(event.subject, 2 | 3) || self.stopped {
                return Err(Incomplete::InvalidState);
            }
            self.stopped = true;
            self.failed_primary = match event.subject {
                1 => Some(4),
                4 => Some(7),
                _ => return Err(Incomplete::InvalidState),
            };
            return Ok(());
        }
        let is_depth = event.kind == 1 && matches!(event.subject, 2 | 3);
        let Some(expected) = occurrence else {
            return if is_depth {
                Err(Incomplete::InvalidState)
            } else {
                Ok(())
            };
        };
        if !is_depth
            || self.stopped
            || expected.operation != event.operation as usize
            || expected.operation >= self.precheck.plan.operations.len()
            || expected.current.checked_add(1) != Some(expected.attempted)
            || event.payload0 != u64::from(expected.current)
            || event.payload1 != u64::from(expected.attempted)
        {
            return Err(Incomplete::InvalidState);
        }
        let (subject, primary, limit, maximum) = match expected.kind {
            CutKind::CallDepth => (
                2,
                5,
                self.precheck.input.call_depth_limit,
                &mut self.maxima.call,
            ),
            CutKind::ExpressionDepth => (
                3,
                6,
                self.precheck.input.expression_depth_limit,
                &mut self.maxima.expression,
            ),
            _ => return Err(Incomplete::InvalidState),
        };
        if event.subject != subject {
            return Err(Incomplete::InvalidState);
        }
        if expected.attempted <= limit {
            *maximum = (*maximum).max(expected.attempted);
        } else {
            self.pending = Some(FailedDepth { event, primary });
        }
        Ok(())
    }

    /// Reconcile only after all retained events are consumed. A result here is
    /// a necessary FA4 check, not a local-view or generated-entry authority.
    fn finish(
        self,
    ) -> Result<(SuccessfulDepths, usize), super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        if self.next != self.precheck.events.len()
            || self.pending.is_some()
            || self
                .failed_primary
                .is_some_and(|p| p != self.precheck.carrier.header.primary)
            || (self.failed_primary.is_none()
                && matches!(self.precheck.carrier.header.primary, 4..=7))
            || self.maxima.call != self.precheck.carrier.header.call_depth_reached
            || self.maxima.expression != self.precheck.carrier.header.expression_depth_reached
        {
            return Err(Incomplete::InvalidState);
        }
        Ok((self.maxima, self.spent))
    }
}

/// Binds the depth fold to the same carrier's actual entered activation stack
/// and open work chain. This is still not a semantic seal: a complete driver
/// must also replay template order, storage, slots, terminal ancestry and the
/// remaining carrier facts under one shared resource budget.
struct ActualDepthReplay<'b, 'c, 'p, 'a> {
    fold: DepthReplay<'b, 'c, 'p, 'a>,
    active: [u32; 2],
    count: usize,
    last_activation: u32,
    invalid: Option<super::super::machine::conformance::Incomplete>,
}

impl<'b, 'c, 'p, 'a> ActualDepthReplay<'b, 'c, 'p, 'a> {
    pub(super) fn new(
        precheck: &'b CarrierReplayPrecheck<'c, 'p, 'a>,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
        work_budget: usize,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        Ok(Self {
            fold: DepthReplay::new(precheck, validated, work_budget)?,
            active: [0; 2],
            count: 0,
            last_activation: 0,
            invalid: None,
        })
    }
    pub(super) fn with_shared(
        precheck: &'b CarrierReplayPrecheck<'c, 'p, 'a>,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
        shared: &'b ReplayClaim<'b>,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        if let Some(error) = shared.failure() {
            return Err(error);
        }
        let mut result = Self::new(precheck, validated, shared.remaining().0).map_err(|error| {
            if error == super::super::machine::conformance::Incomplete::Work {
                let _ = shared.charge_work(1);
            } else {
                shared.fail(error);
            }
            shared.failure().unwrap_or(error)
        })?;
        result.fold.shared = Some(shared);
        result.fold.attempt = shared.attempt_identity();
        Ok(result)
    }

    /// Work records up to this index must already have been replayed from the
    /// same carrier. Entry binding and the ordered template remain separate
    /// checks; neither this method nor a supplied peer may create a view.
    pub(super) fn visit(
        &mut self,
        index: usize,
        work: &WorkReplay,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        if let Some(error) = self.invalid {
            return Err(error);
        }
        let result = self.visit_inner(index, work);
        if let Err(error) = result {
            self.invalid = Some(error);
            if let Some(shared) = self.fold.shared {
                shared.fail(error);
            }
        }
        result
    }

    fn visit_inner(
        &mut self,
        index: usize,
        work: &WorkReplay,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        if self.fold.attempt != work.budget.attempt {
            return Err(Incomplete::InvalidState);
        }
        match (self.fold.shared, work.budget.shared) {
            (Some(a), Some(b)) if std::ptr::eq(a, b) => (),
            (None, None) => (),
            _ => return Err(Incomplete::InvalidState),
        }
        let event = *self
            .fold
            .precheck
            .events
            .get(index)
            .ok_or(Incomplete::InvalidState)?;
        let parent = self
            .count
            .checked_sub(1)
            .map(|i| self.active[i])
            .unwrap_or(0);
        let occurrence = if event.kind == 1 && matches!(event.subject, 2 | 3) {
            Some(work.depth_occurrence(self.fold.precheck, index, self.count, parent)?)
        } else {
            None
        };
        self.fold.observe(index, occurrence)?;
        match event.kind {
            5 => {
                if event.activation != parent
                    || event.subject == 0
                    || event.subject == u32::MAX
                    || event.subject <= self.last_activation
                    || (self.last_activation == 0 && event.subject != 1)
                    || self.count == self.active.len()
                {
                    return Err(Incomplete::InvalidState);
                }
                self.active[self.count] = event.subject;
                self.count += 1;
                self.last_activation = event.subject;
            }
            6 => {
                if self.count == 0
                    || self.active[self.count - 1] != event.subject
                    || event.activation
                        != if self.count > 1 {
                            self.active[self.count - 2]
                        } else {
                            0
                        }
                {
                    return Err(Incomplete::InvalidState);
                }
                self.count -= 1;
                self.active[self.count] = 0;
            }
            14 if self.count != 0 => return Err(Incomplete::InvalidState),
            _ => {}
        }
        Ok(())
    }

    pub(super) fn finish(
        self,
    ) -> Result<(SuccessfulDepths, usize), super::super::machine::conformance::Incomplete> {
        if let Some(error) = self.invalid {
            return Err(error);
        }
        if let Some(error) = self.fold.shared.and_then(ReplayClaim::failure) {
            return Err(error);
        }
        if self.count != 0 {
            let error = super::super::machine::conformance::Incomplete::InvalidState;
            if let Some(shared) = self.fold.shared {
                shared.fail(error);
            }
            return Err(error);
        }
        let shared = self.fold.shared;
        let result = self.fold.finish();
        if let Err(error) = result {
            if let Some(shared) = shared {
                shared.fail(error);
            }
        }
        result
    }
}

/// Actual-carrier logical-storage cut replay for the closed wide root. The
/// fixed-array prediction is separately reconstructed from original MIR; it
/// does not predict values or consult an interpreter/peer. This component
/// proves only the observed storage-cut prefix and attempted high-water.
/// Work/template/queue chronology, first-failure precedence, terminal
/// ancestry and the complete local view must still be proved independently.
struct WideStorageReplay<'b, 'c, 'p, 'a> {
    precheck: &'b CarrierReplayPrecheck<'c, 'p, 'a>,
    claim: &'b ReplayClaim<'b>,
    attempt: Option<super::super::machine::conformance::n1::ReplayCorrelation>,
    validated: &'b super::plan::ValidatedPlan<'p, 'a>,
    prediction: super::geometry::WideStoragePrediction<'p, 'a, 'b, 'b>,
    next_event: usize,
    next_cut: usize,
    high: u64,
    pending: Option<super::carrier::N1EventV1>,
    stopped: bool,
    invalid: Option<super::super::machine::conformance::Incomplete>,
}
impl<'b, 'c, 'p, 'a> WideStorageReplay<'b, 'c, 'p, 'a> {
    fn new(
        precheck: &'b CarrierReplayPrecheck<'c, 'p, 'a>,
        validated: &'b super::plan::ValidatedPlan<'p, 'a>,
        claim: &'b ReplayClaim<'b>,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        if !std::ptr::eq(precheck.plan, validated.plan()) {
            return Err(Incomplete::Authority);
        }
        let overhead = std::mem::size_of::<Self>()
            .checked_sub(std::mem::size_of::<
                super::geometry::WideStoragePrediction<'p, 'a, 'b, 'b>,
            >())
            .ok_or(Incomplete::Work)?;
        claim.charge_storage(overhead)?;
        let prediction = super::geometry::wide_storage_prediction(
            validated,
            claim,
            precheck.input.storage_limit,
        )?;
        Ok(Self {
            precheck,
            claim,
            attempt: claim.attempt_identity(),
            validated,
            prediction,
            next_event: 0,
            next_cut: 0,
            high: 0,
            pending: None,
            stopped: false,
            invalid: None,
        })
    }

    /// Every retained event is visited in sequence. A failed storage CUT must
    /// be followed by its exact LIMIT_STOP before terminal leaves. Any earlier
    /// fuel/depth stop must be established by the integrated driver.
    fn visit(
        &mut self,
        index: usize,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        if let Some(error) = self.invalid {
            return Err(error);
        }
        let result = self.visit_inner(index);
        if let Err(error) = result {
            self.invalid = Some(error);
            self.claim.fail(error);
        }
        result
    }
    fn visit_inner(
        &mut self,
        index: usize,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        self.claim.charge_work(1)?;
        if index != self.next_event {
            return Err(Incomplete::InvalidState);
        }
        let event = *self
            .precheck
            .events
            .get(index)
            .ok_or(Incomplete::InvalidState)?;
        if event.sequence != index as u64 {
            return Err(Incomplete::InvalidState);
        }
        self.next_event = self.next_event.checked_add(1).ok_or(Incomplete::Work)?;
        if let Some(cut) = self.pending.take() {
            if event.kind != 13
                || event.subject != 4
                || event.function != cut.function
                || event.block != cut.block
                || event.operation != cut.operation
                || event.activation != cut.activation
                || event.payload0 != cut.payload0
                || event.payload1 != cut.payload1
            {
                return Err(Incomplete::InvalidState);
            }
            self.stopped = true;
            return Ok(());
        }
        if self.stopped && !matches!(event.kind, 6 | 14) {
            return Err(Incomplete::InvalidState);
        }
        if event.kind == 13 && event.subject == 4 {
            return Err(Incomplete::InvalidState);
        }
        if event.kind != 1 || event.subject != 4 {
            return Ok(());
        }
        if self.stopped {
            return Err(Incomplete::InvalidState);
        }
        let row = self
            .prediction
            .rows_for(self.validated, self.claim)?
            .get(self.next_cut)
            .ok_or(Incomplete::InvalidState)?;
        let operation = self
            .precheck
            .plan
            .operations
            .get(row.operation)
            .ok_or(Incomplete::InvalidState)?;
        if event.operation as usize != row.operation
            || event.function as usize != operation.function.0
            || event.block as usize != operation.block.0
            || event.payload0 != row.current
            || event.payload1 != row.attempted
            || row.succeeded != (row.attempted <= self.precheck.input.storage_limit)
        {
            return Err(Incomplete::InvalidState);
        }
        self.high = self.high.max(row.attempted);
        self.next_cut = self.next_cut.checked_add(1).ok_or(Incomplete::Work)?;
        if !row.succeeded {
            self.pending = Some(event);
        }
        Ok(())
    }

    fn finish(self) -> Result<u64, super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        if let Some(error) = self.invalid.or(self.claim.failure()) {
            return Err(error);
        }
        let ok = self.next_event == self.precheck.events.len()
            && self.pending.is_none()
            && self.high == self.precheck.carrier.header.storage_high_water
            && if self.precheck.carrier.header.primary == 7 {
                self.stopped
                    && self.next_cut == self.prediction.rows_for(self.validated, self.claim)?.len()
            } else if self.precheck.carrier.header.primary == 3 {
                !self.stopped
                    && self.next_cut == self.prediction.rows_for(self.validated, self.claim)?.len()
            } else {
                !self.stopped
            };
        if !ok {
            self.claim.fail(Incomplete::InvalidState);
            return Err(Incomplete::InvalidState);
        }
        Ok(self.high)
    }
}

/// One cut in the closed nominal trap storage-neighbor sequence. This is a
/// necessary observation check, not a queue proof or a validated view.
#[derive(Clone, Copy)]
struct TrapNeighborCut {
    operation: usize,
    current: u64,
    attempted: u64,
}

/// Reconstruct the trap-neighbor cut owners from the original retained MIR
/// and its already validated plan. The fixed ledger is the 21-cut capacity
/// sequence for this exact closure, including both staged and published
/// record fields and the zero-growth lookup. No carrier values are used.
/// This deliberately does not call the allocation-bearing admission or
/// GeometryBook proposal while using the invocation's observation budget.
fn trap_neighbor_cuts(plan: &super::plan::NativePlanV1<'_>) -> Option<[TrapNeighborCut; 21]> {
    use super::plan::PlanRole;
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, FunctionId},
        mir::{Statement, Terminator},
    };
    if plan.root != FunctionId(3)
        || plan.operations.len() != 18
        || plan.functions.len() != 3
        || plan.association.as_ref().map(|a| a.schedule) != Some(super::carrier::SCHEDULE)
    {
        return None;
    }
    let block = |id| {
        let f = plan.executable.function(FunctionId(id)).ok()?;
        if f.blocks().len() != 1 {
            return None;
        }
        f.blocks().next().map(|(_, b)| b)
    };
    let root = block(3)?;
    let [Statement::Let {
        local, initializer, ..
    }, Statement::CopyFieldAssign { owner, value, .. }] = root.statements()
    else {
        return None;
    };
    if local != owner
        || !matches!(&initializer.kind, ExprKind::Call { function, arguments }
        if *function == FunctionId(0) && arguments.is_empty())
        || !matches!(&value.kind, ExprKind::FormedRangeLiteral(11))
    {
        return None;
    }
    let Terminator::Return { value: returned } = root.terminator() else {
        return None;
    };
    let ExprKind::Call {
        function,
        arguments,
    } = &returned.kind
    else {
        return None;
    };
    if *function != FunctionId(1)
        || arguments.len() != 1
        || !matches!(&arguments[0].kind, ExprKind::FormedRangeLiteral(999))
    {
        return None;
    }
    let seed = block(0)?;
    if !seed.statements().is_empty() {
        return None;
    }
    let Terminator::Return { value: record } = seed.terminator() else {
        return None;
    };
    let ExprKind::RecordConstruct {
        record: record_id,
        fields,
    } = &record.kind
    else {
        return None;
    };
    if record_id.0 != 0
        || fields.len() != 2
        || fields[0].field.0 != 1
        || fields[1].field.0 != 0
        || !matches!(&fields[0].value.kind, ExprKind::FormedRangeLiteral(64))
        || !matches!(&fields[1].value.kind, ExprKind::FormedRangeLiteral(10))
    {
        return None;
    }
    let step = block(1)?;
    if !step.statements().is_empty() {
        return None;
    }
    let Terminator::Return { value: binary } = step.terminator() else {
        return None;
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &binary.kind
    else {
        return None;
    };
    if !matches!(&left.kind, ExprKind::Parameter(id) if id.0 == 0)
        || !matches!(&right.kind, ExprKind::IntegerLiteral(-3))
    {
        return None;
    }
    let unique = |function, role, statement| {
        let mut rows = plan.operations.iter().enumerate().filter(|(_, op)| {
            op.function == FunctionId(function) && op.role == role && op.statement == statement
        });
        let first = rows.next()?.0;
        if rows.next().is_some() {
            None
        } else {
            Some(first)
        }
    };
    let entry = unique(3, PlanRole::Entry, usize::MAX)?;
    let seed_entry = unique(0, PlanRole::Entry, usize::MAX)?;
    let step_entry = unique(1, PlanRole::Entry, usize::MAX)?;
    let initial = unique(3, PlanRole::Statement, 0)?;
    let assign = unique(3, PlanRole::Statement, 1)?;
    let ret = unique(3, PlanRole::Terminator, 2)?;
    let seed_ret = unique(0, PlanRole::Terminator, 0)?;
    let step_ret = unique(1, PlanRole::Terminator, 0)?;
    let only_child = |parent: usize, expression: &crate::hir::TypedExpr| {
        let [child] = plan.operations.get(parent)?.children.as_slice() else {
            return None;
        };
        if plan.operations.get(*child)?.expression.as_ref()? != expression {
            return None;
        }
        Some(*child)
    };
    let _seed_call = only_child(initial, initializer)?;
    let assigned = only_child(assign, value)?;
    let call = only_child(ret, returned)?;
    let argument = only_child(call, &arguments[0])?;
    let record_op = only_child(seed_ret, record)?;
    let [field1, field2] = plan.operations.get(record_op)?.children.as_slice() else {
        return None;
    };
    if plan.operations.get(*field1)?.expression.as_ref()? != &fields[0].value
        || plan.operations.get(*field2)?.expression.as_ref()? != &fields[1].value
    {
        return None;
    }
    let binary_op = only_child(step_ret, binary)?;
    let [lhs, rhs] = plan.operations.get(binary_op)?.children.as_slice() else {
        return None;
    };
    if plan.operations.get(*lhs)?.expression.as_ref()? != left.as_ref()
        || plan.operations.get(*rhs)?.expression.as_ref()? != right.as_ref()
    {
        return None;
    }
    let row = |operation, current, attempted| TrapNeighborCut {
        operation,
        current,
        attempted,
    };
    Some([
        row(entry, 0, 88),
        row(entry, 88, 224),
        row(initial, 224, 288),
        row(initial, 288, 424),
        row(initial, 424, 560),
        row(seed_entry, 560, 648),
        row(seed_ret, 648, 784),
        row(record_op, 784, 920),
        row(record_op, 920, 1056),
        row(*field1, 1056, 1104),
        row(*field2, 1104, 1152),
        row(record_op, 1152, 1200),
        row(record_op, 1152, 1200),
        row(seed_ret, 1152, 1200),
        row(initial, 1152, 1200),
        row(assigned, 1200, 1200),
        row(assign, 1200, 1200),
        row(argument, 1200, 1200),
        row(step_entry, 1200, 1264),
        row(*lhs, 1264, 1264),
        row(*rhs, 1264, 1264),
    ])
}

/// Actual carrier matching for the two fixed neighbors. Full chronology,
/// template binding, activation/work identity, and failure precedence remain
/// the responsibility of the independent complete ordered driver.
fn trap_neighbor_cut_events_match(
    events: &[super::carrier::N1EventV1],
    rows: &[TrapNeighborCut; 21],
    plan: &super::plan::NativePlanV1<'_>,
    limit: u64,
    primary: u32,
    header_high: u64,
) -> bool {
    if !matches!((limit, primary), (1263, 7) | (1264, 3)) {
        return false;
    }
    let count = if limit == 1263 { 19 } else { 21 };
    let mut next = 0usize;
    let mut high = 0u64;
    let mut pending: Option<super::carrier::N1EventV1> = None;
    let mut stopped = false;
    for (index, event) in events.iter().enumerate() {
        if event.sequence != index as u64 {
            return false;
        }
        if let Some(cut) = pending.take() {
            if event.kind != 13
                || event.subject != 4
                || event.function != cut.function
                || event.block != cut.block
                || event.operation != cut.operation
                || event.activation != cut.activation
                || event.payload0 != cut.payload0
                || event.payload1 != cut.payload1
            {
                return false;
            }
            stopped = true;
            continue;
        }
        if stopped && !matches!(event.kind, 6 | 14) {
            return false;
        }
        if event.kind == 13 && event.subject == 4 {
            return false;
        }
        if event.kind != 1 || event.subject != 4 {
            continue;
        }
        if next >= count {
            return false;
        }
        let row = rows[next];
        let Some(op) = plan.operations.get(row.operation) else {
            return false;
        };
        if event.operation as usize != row.operation
            || event.function as usize != op.function.0
            || event.block as usize != op.block.0
            || event.payload0 != row.current
            || event.payload1 != row.attempted
        {
            return false;
        }
        high = high.max(row.attempted);
        next += 1;
        if row.attempted > limit {
            pending = Some(*event);
        }
    }
    next == count
        && pending.is_none()
        && stopped == (limit == 1263)
        && high == 1264
        && header_high == high
}

/// Check one plan-selected template item against its static identity and kind.
/// The caller must independently choose the applicable item and occurrence,
/// prove all conditional decisions, and prove that no template item was
/// omitted, repeated, or reordered. This check is not a replay seal.
pub(super) fn template_item_matches(
    plan: &super::plan::NativePlanV1<'_>,
    operation: usize,
    template_index: usize,
    event: &super::carrier::N1EventV1,
) -> bool {
    use super::plan::{CutKind, EventKind, SlotAction};
    let Some(op) = plan.operations.get(operation) else {
        return false;
    };
    let Some(facts) = op.facts.as_ref() else {
        return false;
    };
    let Some(step) = facts.template.get(template_index) else {
        return false;
    };
    let kind = match step.kind {
        EventKind::Cut => 1,
        EventKind::OpReached => 2,
        EventKind::OpSuspend => 3,
        EventKind::OpComplete => 4,
        EventKind::ActivationEnter => 5,
        EventKind::ActivationLeave => 6,
        EventKind::SlotWrite => 7,
        EventKind::SlotTransfer => 8,
        EventKind::Branch => 9,
        EventKind::ShortCircuit => 10,
        EventKind::ReturnDeliver => 11,
        EventKind::RangeTrap => 12,
        EventKind::LimitStop => 13,
        EventKind::Terminal => 14,
    };
    if event.kind != kind
        || event.operation as usize != operation
        || event.function as usize != op.function.0
        || event.block as usize != op.block.0
    {
        return false;
    }
    match step.kind {
        EventKind::Cut | EventKind::LimitStop => {
            let subject = match step.cut {
                Some(CutKind::Fuel) => 1,
                Some(CutKind::CallDepth) => 2,
                Some(CutKind::ExpressionDepth) => 3,
                Some(CutKind::LogicalStorage) => 4,
                None => return false,
            };
            event.subject == subject
        }
        EventKind::SlotWrite => {
            let slot = match step.destination_slot.or(step.source_slot) {
                Some(slot) if slot < 16 => slot,
                _ => return false,
            };
            let action = match step.slot_action {
                Some(SlotAction::Reserve) => 1,
                Some(SlotAction::Partial) => 2,
                Some(SlotAction::Available) | Some(SlotAction::InPlaceMutation) => 3,
                Some(SlotAction::Vacate) => 4,
                None => return false,
            };
            event.subject == (u32::from(slot) | (action << 16))
        }
        EventKind::SlotTransfer => {
            let (Some(source), Some(destination)) = (step.source_slot, step.destination_slot)
            else {
                return false;
            };
            source < 16
                && destination < 16
                && source != destination
                && event.subject == (u32::from(source) | (u32::from(destination) << 16))
        }
        _ => true,
    }
}

/// Necessary protocol checks that do not rely on values predicted by an
/// emitter. This is not the plan-dependent replay: the latter must still
/// validate each suspension's child and continuation, every exact cut and
/// storage publication, slot transitions, terminal ancestry and final state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PrefixError {
    Framing,
    WorkIdentity,
    WorkCompletion,
    ActivationIdentity,
    ActivationNesting,
    TerminalOrder,
    /// Physical allocation failure is not a malformed semantic history.
    Incomplete(super::super::machine::conformance::Incomplete),
}

/// Verify the context-free portion of an EV2 prefix. Exhausted evidence may
/// be a proper prefix, so this function does not require a terminal record.
/// Incomplete work may only be accepted by the later plan-dependent terminal
/// chain proof; this function never certifies a complete semantic execution.
pub(super) fn check_prefix(
    events: &[super::carrier::N1EventV1],
    budget: usize,
) -> Result<(), PrefixError> {
    if !framing_is_bounded(events, budget) {
        return Err(PrefixError::Framing);
    }
    // This necessary-only framing pass does not create a validation seal.
    // Use fallible allocations with the carrier's hard finite event bound;
    // the complete validator must also debit its shared observation budget.
    let (mut work, _) = BoundedMap::<bool>::new(usize::MAX, 0).map_err(PrefixError::Incomplete)?;
    let mut last_work = 0u32;
    let mut last_activation = 0u32;
    let mut activations = Vec::<u32>::new();
    activations.try_reserve_exact(events.len()).map_err(|_| {
        PrefixError::Incomplete(super::super::machine::conformance::Incomplete::Allocation)
    })?;
    let mut terminal = false;
    for event in events {
        if terminal {
            return Err(PrefixError::TerminalOrder);
        }
        match event.kind {
            2 => {
                if event.subject == 0 || event.subject <= last_work {
                    return Err(PrefixError::WorkIdentity);
                }
                last_work = event.subject;
                if !work.insert(event.subject, false) {
                    return Err(PrefixError::WorkIdentity);
                }
            }
            3 => {
                if work.get(&event.subject) != Some(&false) {
                    return Err(PrefixError::WorkIdentity);
                }
            }
            4 => match work.get_mut(&event.subject) {
                Some(completed) if !*completed => *completed = true,
                _ => return Err(PrefixError::WorkCompletion),
            },
            5 => {
                if event.subject == 0
                    || event.subject == u32::MAX
                    || event.subject <= last_activation
                    || (last_activation == 0 && event.subject != 1)
                {
                    return Err(PrefixError::ActivationIdentity);
                }
                if event.activation != activations.last().copied().unwrap_or(0) {
                    return Err(PrefixError::ActivationNesting);
                }
                last_activation = event.subject;
                activations.push(event.subject);
            }
            6 => {
                if activations.pop() != Some(event.subject)
                    || event.activation != activations.last().copied().unwrap_or(0)
                {
                    return Err(PrefixError::ActivationNesting);
                }
            }
            14 => {
                if !activations.is_empty() {
                    return Err(PrefixError::TerminalOrder);
                }
                terminal = true;
            }
            _ => {}
        }
    }
    Ok(())
}

/// The independently derived EV2 occurrence census for a nominal row. The
/// lifecycle term is an upper bound, not a claim that each generation emitted
/// five records. This aggregate cannot substitute for ordered replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EventCensus {
    pub cut: u64,
    pub reached: u64,
    pub complete: u64,
    pub suspend: u64,
    pub activation: u64,
    pub special: u64,
    pub generations: u64,
    pub field_mutations: u64,
}

impl EventCensus {
    pub(super) fn upper_bound(self) -> Option<u64> {
        self.cut
            .checked_add(self.reached)?
            .checked_add(self.complete)?
            .checked_add(self.suspend)?
            .checked_add(self.activation)?
            .checked_add(self.special)?
            .checked_add(self.generations.checked_mul(5)?)?
            .checked_add(self.field_mutations)
    }
}

/// Compare a separately derived census with EV2. Never create the census from
/// these numbers and present that comparison as an independent proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NominalRoot {
    Compute,
    Trap,
    Short,
    WideTrap,
}

/// The frozen EV2 aggregate is a separate conservative census. In particular
/// its trap/wide completion contributions remain 14/6 even though FA3
/// parentage independently makes the actual terminal completions 12/5.
pub(super) fn ev2_conservative_bound(root: NominalRoot) -> Option<u64> {
    let aggregate = match root {
        NominalRoot::Compute => EventCensus {
            cut: 4258,
            reached: 1675,
            complete: 1675,
            suspend: 1157,
            activation: 132,
            special: 131,
            generations: 1222,
            field_mutations: 128,
        },
        NominalRoot::Trap => EventCensus {
            cut: 52,
            reached: 18,
            complete: 14,
            suspend: 12,
            activation: 6,
            special: 2,
            generations: 11,
            field_mutations: 1,
        },
        NominalRoot::Short => EventCensus {
            cut: 14,
            reached: 4,
            complete: 4,
            suspend: 2,
            activation: 2,
            special: 3,
            generations: 3,
            field_mutations: 0,
        },
        NominalRoot::WideTrap => EventCensus {
            cut: 24,
            reached: 8,
            complete: 6,
            suspend: 5,
            activation: 4,
            special: 2,
            generations: 4,
            field_mutations: 0,
        },
    };
    let expected = match root {
        NominalRoot::Compute => 15_266,
        NominalRoot::Trap => 160,
        NominalRoot::Short => 44,
        NominalRoot::WideTrap => 69,
    };
    aggregate.upper_bound().filter(|bound| *bound == expected)
}

pub(super) fn matches_ev2_nominal(root: NominalRoot, actual: EventCensus) -> bool {
    // The EV2 aggregate's completion columns for terminal rows are upper
    // bounds. FA3's open Entry/Return/Call ancestry determines the smaller
    // actual counts below; no event is manufactured to fill the ceiling.
    let expected = match root {
        NominalRoot::Compute => EventCensus {
            cut: 4258,
            reached: 1675,
            complete: 1675,
            suspend: 1157,
            activation: 132,
            special: 131,
            generations: 1222,
            field_mutations: 128,
        },
        NominalRoot::Trap => EventCensus {
            cut: 52,
            reached: 18,
            complete: 12,
            suspend: 12,
            activation: 6,
            special: 2,
            generations: 11,
            field_mutations: 1,
        },
        NominalRoot::Short => EventCensus {
            cut: 14,
            reached: 4,
            complete: 4,
            suspend: 2,
            activation: 2,
            special: 3,
            generations: 3,
            field_mutations: 0,
        },
        NominalRoot::WideTrap => EventCensus {
            cut: 24,
            reached: 8,
            complete: 5,
            suspend: 5,
            activation: 4,
            special: 2,
            generations: 4,
            field_mutations: 0,
        },
    };
    actual == expected
        && actual
            .upper_bound()
            .zip(ev2_conservative_bound(root))
            .is_some_and(|(actual_bound, bound)| actual_bound <= bound)
}

/// Derive the six nominal `trap` terminal ancestors from original-MIR
/// structure and FA3 reach relationships. This proposal neither establishes
/// that the operations were reached nor proves dynamic completion, terminal
/// state, resource accounting, or complete plan validation.
pub(super) fn trap_terminal_ancestor_proposal(
    plan: &super::plan::NativePlanV1<'_>,
) -> Option<[u32; 6]> {
    use super::plan::{
        contained_relationship, operand_relationship, relationship_matches, root_relationship,
    };
    let shape = super::plan::trap_structure(plan).ok()?;
    super::validate::relationships(plan).ok()?;
    super::validate::edges(plan).ok()?;
    let rows = [
        root_relationship(plan).ok()?,
        contained_relationship(
            plan,
            shape.root_entry,
            shape.assignment,
            shape.root_return,
            None,
        )
        .ok()?,
        operand_relationship(plan, shape.root_return, 0).ok()?,
        contained_relationship(
            plan,
            shape.step_call,
            shape.step_call,
            shape.step_entry,
            None,
        )
        .ok()?,
        contained_relationship(
            plan,
            shape.step_entry,
            shape.step_entry,
            shape.step_return,
            None,
        )
        .ok()?,
        operand_relationship(plan, shape.step_return, 0).ok()?,
    ];
    let expected = [
        shape.root_entry,
        shape.root_return,
        shape.step_call,
        shape.step_entry,
        shape.step_return,
        shape.step_binary,
    ];
    for (index, (row, operation)) in rows.iter().zip(expected).enumerate() {
        if usize::try_from(row.operation).ok()? != operation
            || !relationship_matches(plan, *row)
            || expected[..index].contains(&operation)
        {
            return None;
        }
    }
    Some([
        rows[5].operation,
        rows[4].operation,
        rows[3].operation,
        rows[2].operation,
        rows[1].operation,
        rows[0].operation,
    ])
}

/// Necessary-only independent check of the nominal trap seed Entry fragment.
/// Other operation templates, all-path liveness, limits and full plan validation
/// remain mandatory and this check never authorizes emission.
pub(super) fn trap_seed_entry_nominal_guard(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(), ()> {
    use super::plan::{
        Completion, CompletionDisposition, CompletionTarget, CutKind as K, EventCondition as C,
        EventKind as E, EventOperand as O, ExitTarget, Responsibility,
    };
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    super::validate::edges(plan).map_err(|_| ())?;
    let (book, terminal) = super::geometry::trap_neighbors(plan, 1264)?;
    super::validate::trap_neighbors(plan, 1264, &book, terminal).map_err(|_| ())?;
    if !terminal
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.seed_entry
                    && cut.publication == super::plan::Publication::Frame
            })
            .count()
            != 1
        || book.rows().iter().any(|cut| {
            cut.operation == shape.seed_entry && cut.publication == super::plan::Publication::Task
        })
    {
        return Err(());
    }
    // Use the same held-index structural candidate as the rebuilt trap
    // fragments; the graph remains necessary-only and is not a plan seal.
    let (sites, edges) = super::liveness::trap_structural_success_interference(plan)?;
    super::liveness::validate_trap_structural_success_interference(plan, &sites, &edges)?;
    let mut colors = [0u16; 64];
    if sites.len() > colors.len() {
        return Err(());
    }
    for index in 0..sites.len() {
        let mut used = [false; 16];
        for &(left, right) in &edges {
            if usize::from(right) == index {
                let color = usize::from(colors[usize::from(left)]);
                *used.get_mut(color).ok_or(())? = true;
            }
        }
        colors[index] =
            u16::try_from(used.iter().position(|used| !used).ok_or(())?).map_err(|_| ())?;
    }
    let mut matches = sites.iter().enumerate().filter(|(_, site)| {
        site.key.operation as usize == shape.seed_call
            && site.role == super::liveness::SiteRole::CallResult
    });
    let result = colors[matches.next().ok_or(())?.0];
    if matches.next().is_some() {
        return Err(());
    }
    let call = u32::try_from(shape.seed_call).map_err(|_| ())?;
    let facts = plan.operations[shape.seed_entry].facts.as_ref().ok_or(())?;
    if facts.fuel_charge != 1
        || facts.structural_depth != 0
        || facts.continuation != Some(shape.seed_call)
        || !facts.slots.is_empty()
        || facts.responsibility != Responsibility::Generated
        || facts.template.len() != 6
    {
        return Err(());
    }
    let signatures = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::Always, Some(K::CallDepth)),
        (E::Cut, C::Always, Some(K::LogicalStorage)),
        (E::ActivationEnter, C::OnSuccess, None),
        (E::OpComplete, C::OnSuccess, None),
    ];
    for (index, step) in facts.template.iter().enumerate() {
        if (step.kind, step.condition, step.cut) != signatures[index]
            || step.child.is_some()
            || step.suspension_reason.is_some()
            || step.source_slot.is_some()
            || step.destination_slot.is_some()
            || step.transfer.is_some()
            || step.slot_action.is_some()
            || step.mask_before != 0
            || step.mask_after != 0
            || step.detail != 0
            || step.growth_component.is_some()
            || step.completion.is_some() != (index == 5)
            || step.success_target
                != if index == 5 {
                    ExitTarget::Return
                } else {
                    ExitTarget::Continue(index + 1)
                }
            || step.failure_target
                != match index {
                    0 => ExitTarget::Continue(1),
                    1..=3 => ExitTarget::LimitUnwind,
                    4 => ExitTarget::Continue(5),
                    5 => ExitTarget::Return,
                    _ => return Err(()),
                }
            || step.activation
                != if index < 5 {
                    O::ParentActivationId
                } else {
                    O::ActivationId
                }
        {
            return Err(());
        }
    }
    let pair = |v: &O, a: O, b: O| matches!(v, O::Pack32(x,y) if **x == a && **y == b);
    let triple = |v: &O, a: O, b: O, c: O| matches!(v, O::Pack32_16_16(x,y,z) if **x == a && **y == b && **z == c);
    let t = &facts.template;
    if t[0].subject != O::Constant(1)
        || t[0].payload0 != O::CurrentFuel
        || t[0].payload1 != O::AttemptedFuel
        || t[1].subject != O::WorkId
        || !triple(
            &t[1].payload0,
            O::ParentWorkId,
            O::Constant(u64::from(u16::MAX)),
            O::Constant(0),
        )
        || !pair(
            &t[1].payload1,
            O::ContinuationOperation,
            O::ProducerOperation,
        )
        || t[2].subject != O::Constant(2)
        || t[2].payload0 != O::PriorCallDepth
        || t[2].payload1 != O::CallDepth
        || t[3].subject != O::Constant(4)
        || t[3].payload0 != O::CurrentStorage
        || t[3].payload1 != O::AttemptedStorage
        || t[4].subject != O::ActivationId
        || !pair(&t[4].payload0, O::Constant(0), O::Constant(u64::from(call)))
        || !triple(
            &t[4].payload1,
            O::Constant(u64::from(call)),
            O::Constant(0),
            O::Constant(u64::from(result)),
        )
        || t[5].subject != O::WorkId
        || !pair(
            &t[5].payload0,
            O::Constant(1),
            O::Constant(u64::from(result)),
        )
        || !pair(
            &t[5].payload1,
            O::ParentWorkId,
            O::Constant(u64::from(call)),
        )
        || t[5].completion
            != Some(Completion {
                disposition: CompletionDisposition::Value,
                result_slot: Some(result),
                target: CompletionTarget::ResumeParent {
                    parent_operation: call,
                },
            })
    {
        return Err(());
    }
    Ok(())
}

/// Independently check the nominal trap seed Return's exact Move fragment.
/// This does not prove all-path coloring, source-slot custody or a plan seal.
pub(super) fn trap_seed_return_nominal_guard(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(), ()> {
    use super::plan::{
        Completion, CompletionDisposition, CompletionTarget, CutKind as K, EventCondition as C,
        EventKind as E, EventOperand as O, ExitTarget, Responsibility, SlotAction,
        SuspensionReason, Transfer,
    };
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    super::validate::edges(plan).map_err(|_| ())?;
    let (book, terminal) = super::geometry::trap_neighbors(plan, 1264)?;
    super::validate::trap_neighbors(plan, 1264, &book, terminal).map_err(|_| ())?;
    if !terminal
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.seed_return
                    && cut.publication == super::plan::Publication::Task
            })
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.seed_return
                    && cut.publication == super::plan::Publication::Value
            })
            .count()
            != 1
    {
        return Err(());
    }
    // Match the held-index structural candidate used by the rebuilt plan.
    // The independent full-path graph and replay remain separate gates.
    let (sites, edges) = super::liveness::trap_structural_success_interference(plan)?;
    super::liveness::validate_trap_structural_success_interference(plan, &sites, &edges)?;
    let mut colors = [0u16; 64];
    if sites.len() > colors.len() {
        return Err(());
    }
    for index in 0..sites.len() {
        let mut used = [false; 16];
        for &(left, right) in &edges {
            if usize::from(right) == index {
                *used
                    .get_mut(usize::from(colors[usize::from(left)]))
                    .ok_or(())? = true;
            }
        }
        colors[index] =
            u16::try_from(used.iter().position(|used| !used).ok_or(())?).map_err(|_| ())?;
    }
    let color = |operation: usize, role| -> Result<u16, ()> {
        let mut rows = sites
            .iter()
            .enumerate()
            .filter(|(_, site)| site.key.operation as usize == operation && site.role == role);
        let index = rows.next().ok_or(())?.0;
        if rows.next().is_some() {
            return Err(());
        }
        Ok(colors[index])
    };
    let source = color(shape.seed_record, super::liveness::SiteRole::RecordBuild)?;
    let result = color(shape.seed_call, super::liveness::SiteRole::CallResult)?;
    if source == result {
        return Err(());
    }
    let ret = u32::try_from(shape.seed_return).map_err(|_| ())?;
    let call = u32::try_from(shape.seed_call).map_err(|_| ())?;
    let record = u32::try_from(shape.seed_record).map_err(|_| ())?;
    let facts = plan.operations[shape.seed_return]
        .facts
        .as_ref()
        .ok_or(())?;
    if facts.fuel_charge != 1
        || facts.structural_depth != 0
        || facts.continuation != Some(shape.seed_entry)
        || !facts.slots.is_empty()
        || facts.responsibility != Responsibility::Generated
        || facts.template.len() != 9
    {
        return Err(());
    }
    let signature = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::OnGrowth, Some(K::LogicalStorage)),
        (E::OpSuspend, C::OnSuccess, None),
        (E::Cut, C::OnSuccess, Some(K::LogicalStorage)),
        (E::SlotWrite, C::OnSuccess, None),
        (E::SlotTransfer, C::OnMove, None),
        (E::ActivationLeave, C::OnSuccess, None),
        (E::OpComplete, C::OnSuccess, None),
    ];
    for (i, step) in facts.template.iter().enumerate() {
        if (step.kind, step.condition, step.cut) != signature[i]
            || step.child
                != if i == 3 {
                    Some(shape.seed_record)
                } else {
                    None
                }
            || step.suspension_reason
                != if i == 3 {
                    Some(SuspensionReason::Child)
                } else {
                    None
                }
            || step.source_slot != if i == 6 { Some(source) } else { None }
            || step.destination_slot != if i == 5 || i == 6 { Some(result) } else { None }
            || step.transfer != if i == 6 { Some(Transfer::Move) } else { None }
            || step.slot_action
                != if i == 5 {
                    Some(SlotAction::Reserve)
                } else {
                    None
                }
            || step.growth_component != if i == 2 { Some(0) } else { None }
            || step.mask_before != 0
            || step.mask_after != 0
            || step.detail != 0
            || step.completion.is_some() != (i == 8)
            || step.success_target
                != if i == 8 {
                    ExitTarget::Return
                } else {
                    ExitTarget::Continue(i + 1)
                }
            || step.failure_target
                != match i {
                    0 => ExitTarget::Continue(1),
                    1 | 2 | 4 => ExitTarget::LimitUnwind,
                    3 | 5 | 6 | 7 => ExitTarget::Continue(i + 1),
                    8 => ExitTarget::Return,
                    _ => return Err(()),
                }
            || step.activation
                != if i == 5 || i == 7 {
                    O::ParentActivationId
                } else {
                    O::ActivationId
                }
        {
            return Err(());
        }
    }
    let pair = |v: &O, a: O, b: O| matches!(v, O::Pack32(x,y) if **x == a && **y == b);
    let triple = |v: &O, a: O, b: O, c: O| matches!(v, O::Pack32_16_16(x,y,z) if **x == a && **y == b && **z == c);
    let t = &facts.template;
    if t[0].subject != O::Constant(1)
        || t[0].payload0 != O::CurrentFuel
        || t[0].payload1 != O::AttemptedFuel
        || t[1].subject != O::WorkId
        || !triple(
            &t[1].payload0,
            O::ParentWorkId,
            O::Constant(u64::from(u16::MAX)),
            O::Constant(0),
        )
        || !pair(
            &t[1].payload1,
            O::ContinuationOperation,
            O::ProducerOperation,
        )
        || t[2].subject != O::Constant(4)
        || t[2].payload0 != O::CurrentStorage
        || t[2].payload1 != O::AttemptedStorage
        || t[3].subject != O::WorkId
        || !pair(
            &t[3].payload0,
            O::ChildWorkId,
            O::Constant(u64::from(record)),
        )
        || !pair(&t[3].payload1, O::Constant(u64::from(ret)), O::Constant(1))
        || t[4].subject != O::Constant(4)
        || t[4].payload0 != O::CurrentStorage
        || t[4].payload1 != O::AttemptedStorage
        || t[5].subject != O::Constant(u64::from(result) | (1u64 << 16))
        || !triple(
            &t[5].payload0,
            O::NextSlotGeneration(result),
            O::Constant(6),
            O::Constant(1),
        )
        || !pair(
            &t[5].payload1,
            O::Constant(u64::from(call)),
            O::Constant(0x8000_0000),
        )
        || t[6].subject != O::Constant(u64::from(source) | (u64::from(result) << 16))
        || !pair(
            &t[6].payload0,
            O::SlotGeneration(source),
            O::SlotGeneration(result),
        )
        || !pair(&t[6].payload1, O::ParentActivationId, O::Constant(2))
        || t[7].subject != O::ActivationId
        || !pair(
            &t[7].payload0,
            O::Constant(u64::from(ret)),
            O::Constant(u64::from(call)),
        )
        || !pair(
            &t[7].payload1,
            O::Constant(u64::from(result)),
            O::Constant(1),
        )
        || t[8].subject != O::WorkId
        || !pair(
            &t[8].payload0,
            O::Constant(1),
            O::Constant(u64::from(result)),
        )
        || !pair(
            &t[8].payload1,
            O::ParentWorkId,
            O::Constant(u64::try_from(shape.seed_entry).map_err(|_| ())?),
        )
        || t[8].completion
            != Some(Completion {
                disposition: CompletionDisposition::Value,
                result_slot: Some(result),
                target: CompletionTarget::ResumeParent {
                    parent_operation: u32::try_from(shape.seed_entry).map_err(|_| ())?,
                },
            })
    {
        return Err(());
    }
    Ok(())
}

/// Stack-only lookup of the already validated trap plan's terminal chain.
/// This lookup is not itself a plan validator: its caller must bind the plan
/// to the original MIR through the independent validation seal first.
fn trap_terminal_chain_from_validated_plan(
    plan: &super::plan::NativePlanV1<'_>,
) -> Option<[u32; 6]> {
    use super::plan::PlanRole;
    use crate::hir::{BinaryOp, ExprKind};
    if plan.root.0 != 3 || plan.operations.len() != 18 {
        return None;
    }
    let unique = |function: usize, role: PlanRole| -> Option<usize> {
        let mut rows = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function.0 == function && op.role == role);
        let found = rows.next()?.0;
        rows.next().is_none().then_some(found)
    };
    let root_entry = unique(3, PlanRole::Entry)?;
    let root_return = unique(3, PlanRole::Terminator)?;
    let [call] = plan.operations.get(root_return)?.children.as_slice() else {
        return None;
    };
    if !matches!(plan.operations.get(*call)?.expression.as_ref().map(|e| &e.kind),
        Some(ExprKind::Call { function, arguments }) if function.0 == 1 && arguments.len() == 1)
    {
        return None;
    }
    let step_entry = unique(1, PlanRole::Entry)?;
    let step_return = unique(1, PlanRole::Terminator)?;
    let [binary] = plan.operations.get(step_return)?.children.as_slice() else {
        return None;
    };
    if !matches!(
        plan.operations
            .get(*binary)?
            .expression
            .as_ref()
            .map(|e| &e.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::Subtract,
            ..
        })
    ) {
        return None;
    }
    let mut chain = [0u32; 6];
    for (slot, index) in chain.iter_mut().zip([
        *binary,
        step_return,
        step_entry,
        *call,
        root_return,
        root_entry,
    ]) {
        *slot = u32::try_from(index).ok()?;
    }
    Some(chain)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TrapWorkShape {
    kind: u32,
    operation: u32,
}

/// Derive only nominal trap's ordered work-record shapes from the fixed MIR.
/// The plan's independent validation is required before a caller can use this
/// against a carrier. Work IDs, links, values, cuts and slots remain separate.
fn trap_nominal_work_shapes(plan: &super::plan::NativePlanV1<'_>) -> Option<[TrapWorkShape; 42]> {
    use super::plan::PlanRole;
    if plan.root.0 != 3 || plan.operations.len() != 18 {
        return None;
    }
    let unique = |function: usize, role: PlanRole, statement: Option<usize>| -> Option<usize> {
        let mut rows = plan.operations.iter().enumerate().filter(|(_, op)| {
            op.function.0 == function
                && op.role == role
                && statement.map_or(true, |expected| op.statement == expected)
        });
        let index = rows.next()?.0;
        rows.next().is_none().then_some(index)
    };
    let child = |index: usize| -> Option<usize> {
        let [only] = plan.operations.get(index)?.children.as_slice() else {
            return None;
        };
        Some(*only)
    };
    let root = unique(3, PlanRole::Entry, None)?;
    let let_op = unique(3, PlanRole::Statement, Some(0))?;
    let assign = unique(3, PlanRole::Statement, Some(1))?;
    let root_return = unique(3, PlanRole::Terminator, None)?;
    let seed_call = child(let_op)?;
    let assigned = child(assign)?;
    let step_call = child(root_return)?;
    let argument = child(step_call)?;
    let seed_entry = unique(0, PlanRole::Entry, None)?;
    let seed_return = unique(0, PlanRole::Terminator, None)?;
    let record = child(seed_return)?;
    let [field0, field1] = plan.operations.get(record)?.children.as_slice() else {
        return None;
    };
    let step_entry = unique(1, PlanRole::Entry, None)?;
    let step_return = unique(1, PlanRole::Terminator, None)?;
    let binary = child(step_return)?;
    let [left, right] = plan.operations.get(binary)?.children.as_slice() else {
        return None;
    };
    let operations = [
        root,
        let_op,
        seed_call,
        seed_entry,
        seed_return,
        record,
        *field0,
        *field1,
        assign,
        assigned,
        root_return,
        step_call,
        argument,
        step_entry,
        step_return,
        binary,
        *left,
        *right,
    ];
    let mut present = 0u32;
    for operation in operations {
        if operation >= 18 {
            return None;
        }
        let bit = 1u32 << operation;
        if present & bit != 0 {
            return None;
        }
        present |= bit;
    }
    if present != (1u32 << 18) - 1 {
        return None;
    }
    let make = |kind, operation: usize| -> Option<TrapWorkShape> {
        Some(TrapWorkShape {
            kind,
            operation: u32::try_from(operation).ok()?,
        })
    };
    Some([
        make(2, root)?,
        make(2, let_op)?,
        make(3, let_op)?,
        make(2, seed_call)?,
        make(3, seed_call)?,
        make(2, seed_entry)?,
        make(2, seed_return)?,
        make(3, seed_return)?,
        make(2, record)?,
        make(3, record)?,
        make(2, *field0)?,
        make(4, *field0)?,
        make(3, record)?,
        make(2, *field1)?,
        make(4, *field1)?,
        make(4, record)?,
        make(4, seed_return)?,
        make(4, seed_entry)?,
        make(4, seed_call)?,
        make(4, let_op)?,
        make(2, assign)?,
        make(3, assign)?,
        make(2, assigned)?,
        make(4, assigned)?,
        make(4, assign)?,
        make(2, root_return)?,
        make(3, root_return)?,
        make(2, step_call)?,
        make(3, step_call)?,
        make(2, argument)?,
        make(4, argument)?,
        make(3, step_call)?,
        make(2, step_entry)?,
        make(2, step_return)?,
        make(3, step_return)?,
        make(2, binary)?,
        make(3, binary)?,
        make(2, *left)?,
        make(4, *left)?,
        make(3, binary)?,
        make(2, *right)?,
        make(4, *right)?,
    ])
}

fn trap_nominal_work_shapes_match(
    shapes: &[TrapWorkShape; 42],
    events: &[super::carrier::N1EventV1],
) -> bool {
    let mut work = events
        .iter()
        .filter(|event| matches!(event.kind, 2 | 3 | 4));
    shapes.iter().all(|shape| {
        work.next()
            .is_some_and(|event| event.kind == shape.kind && event.operation == shape.operation)
    }) && work.next().is_none()
}

/// Recompute EV2's checked stop/duplication envelope from a separately
/// reproduced compute census. This bound alone proves neither the census nor
/// any ordered event template.
pub(super) fn common_envelope(compute: EventCensus) -> Option<(u64, u64)> {
    if !matches_ev2_nominal(NominalRoot::Compute, compute) {
        return None;
    }
    let nominal_bound = ev2_conservative_bound(NominalRoot::Compute)?;
    if compute.upper_bound()? != nominal_bound {
        return None;
    }
    let bound = nominal_bound.checked_add(4)?.checked_add(1)?;
    let slack = (super::carrier::EVENT_CAPACITY as u64).checked_sub(bound)?;
    if bound != 15_271 || slack != 1_113 {
        return None;
    }
    Some((bound, slack))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Component-only controls use identities from the admitted wide fixture.
    // They are not a completed work replay or proof of a sealed plan.
    fn hold_event(
        sequence: u64,
        kind: u32,
        function: u32,
        operation: u32,
        activation: u32,
        subject: u32,
        payload0: u64,
        payload1: u64,
    ) -> super::super::carrier::N1EventV1 {
        super::super::carrier::N1EventV1 {
            sequence,
            kind,
            function,
            block: 0,
            operation,
            activation,
            subject,
            payload0,
            payload1,
        }
    }
    fn wide_hold_binding() -> (CallHoldBinding, u32) {
        use super::super::{admit, fixture::Fixture, liveness, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let [_, _, _, call, entry, ret, value, _] = plan::wide_reach_proposal(&candidate)
            .unwrap()
            .map(|row| row.operation as usize);
        let (sites, edges) = liveness::wide_interference(&candidate).unwrap();
        let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
        let colors = liveness::color(&keys, &edges).unwrap();
        let index = sites
            .iter()
            .position(|site| {
                site.key.operation as usize == call && site.role == liveness::SiteRole::CallResult
            })
            .unwrap();
        (
            CallHoldBinding {
                activation: 2,
                parent: 1,
                caller: root.0 as u32,
                callee: candidate.operations[entry].function.0 as u32,
                entry: entry as u32,
                call: call as u32,
                continuation: call as u32,
                return_operation: ret as u32,
                arguments: 0,
                result_row: colors[index],
                result_kind: 2,
                result_nominal: 2,
            },
            value as u32,
        )
    }

    /// Synthetic component prefix for the admitted wide root's original
    /// root -> Return -> Binary -> Call -> callee Entry work chain. This
    /// uses no peer trace and does not authenticate carrier/cut/stack state.
    fn wide_hold_work_prefix(plan: &super::super::plan::NativePlanV1<'_>) -> WorkReplay<'static> {
        let rows = super::super::plan::wide_reach_proposal(plan).unwrap();
        let mut replay = WorkReplay::new(20_000_000, 20_000_000).unwrap();
        let mut sequence = 0u64;
        for index in 0..5usize {
            let row = rows[index];
            let work = (index + 1) as u32;
            let parent = index as u32;
            if index >= 2 {
                let parent_operation = rows[index - 1].operation;
                let reason = if index == 4 { 2 } else { 1 };
                let event = hold_event(
                    sequence,
                    3,
                    plan.root.0 as u32,
                    parent_operation,
                    1,
                    parent,
                    u64::from(work) | (u64::from(row.operation) << 32),
                    u64::from(parent_operation) | (u64::from(reason) << 32),
                );
                assert!(replay.apply(
                    &event,
                    WorkIntent::Suspend {
                        work: parent,
                        next_work: work,
                        next_operation: row.operation,
                        continuation: parent_operation,
                        reason
                    }
                ));
                sequence += 1;
            }
            let operation = &plan.operations[row.operation as usize];
            let event = hold_event(
                sequence,
                2,
                operation.function.0 as u32,
                row.operation,
                if index == 0 { 0 } else { 1 },
                work,
                u64::from(parent)
                    | (u64::from(row.operand_ordinal) << 32)
                    | (u64::from(row.parent_operand_arity) << 48),
                u64::from(row.continuation_operation) | (u64::from(row.producer_operation) << 32),
            );
            assert!(replay.apply(
                &event,
                WorkIntent::Reached {
                    work,
                    parent,
                    operand: row.operand_ordinal,
                    arity: row.parent_operand_arity,
                    continuation: row.continuation_operation,
                    producer: row.producer_operation
                }
            ));
            if index == 0 {
                // The real driver must authenticate root ACTIVATION_ENTER;
                // this component control supplies that prerequisite only.
                replay.work.get_mut(&work).unwrap().entered_activation = Some(1);
            }
            sequence += 1;
        }
        replay
    }

    #[test]
    fn wide_hold_entry_work_proposal_rejects_redirected_occurrences() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let (binding, _) = wide_hold_binding();
        let event = hold_enter(20, binding);
        let mut work = wide_hold_work_prefix(&candidate);
        let derived = work.hold_entry_work_proposal(&candidate, &event).unwrap();
        assert_eq!(
            (
                derived.call_work,
                derived.entry_work,
                derived.parent_activation,
                derived.activation
            ),
            (4, 5, 1, 2)
        );
        assert_eq!(
            (
                derived.static_association.call,
                derived.static_association.entry,
                derived.static_association.return_operation
            ),
            (binding.call, binding.entry, binding.return_operation)
        );

        let mut work = wide_hold_work_prefix(&candidate);
        let mut wrong = event;
        wrong.payload0 ^= 1u64 << 32;
        assert!(work.hold_entry_work_proposal(&candidate, &wrong).is_none());
        assert!(work.hold_entry_work_proposal(&candidate, &event).is_none()); // sticky failure
        let mut work = wide_hold_work_prefix(&candidate);
        let mut wrong = event;
        wrong.activation = 2;
        assert!(work.hold_entry_work_proposal(&candidate, &wrong).is_none());
        let mut work = wide_hold_work_prefix(&candidate);
        let mut wrong = event;
        wrong.payload1 ^= 1;
        assert!(work.hold_entry_work_proposal(&candidate, &wrong).is_none());
        let mut work = wide_hold_work_prefix(&candidate);
        work.work
            .get_mut(&4)
            .unwrap()
            .pending_event
            .as_mut()
            .unwrap()
            .payload0 ^= 1;
        assert!(work.hold_entry_work_proposal(&candidate, &event).is_none());
        let mut work = wide_hold_work_prefix(&candidate);
        work.work.get_mut(&5).unwrap().entered_activation = Some(2);
        assert!(work.hold_entry_work_proposal(&candidate, &event).is_none());

        // All non-entry work claims activation 7, including the call's
        // suspension and the proposed entry; the actual caller Entry work
        // was entered as activation 1 and must prevent that substitution.
        let mut work = wide_hold_work_prefix(&candidate);
        for id in 2..=5 {
            work.work.get_mut(&id).unwrap().reached_event.activation = 7;
        }
        work.work
            .get_mut(&4)
            .unwrap()
            .pending_event
            .as_mut()
            .unwrap()
            .activation = 7;
        let mut wrong = event;
        wrong.activation = 7;
        wrong.subject = 8;
        assert!(work.hold_entry_work_proposal(&candidate, &wrong).is_none());

        // A changed but in-range result row is only a producer claim here.
        // Independent canonical coloring is a separate mandatory gate.
        let mut work = wide_hold_work_prefix(&candidate);
        let mut unchecked_color = event;
        unchecked_color.payload1 ^= 1u64 << 48;
        assert!(work
            .hold_entry_work_proposal(&candidate, &unchecked_color)
            .is_some());
    }

    /// Extend the synthetic admitted wide work prefix through the callee's
    /// Return and its completed operand. The child observation is supplied
    /// for this component test; it is not proof of a retained carrier slot.
    fn wide_hold_return_work_prefix(
        plan: &super::super::plan::NativePlanV1<'_>,
    ) -> (WorkReplay<'static>, HoldEntryWorkProposal, CallHoldBinding) {
        let rows = super::super::plan::wide_reach_proposal(plan).unwrap();
        let (binding, value) = wide_hold_binding();
        let mut work = wide_hold_work_prefix(plan);
        let entry = work
            .hold_entry_work_proposal(plan, &hold_enter(20, binding))
            .unwrap();
        work.work
            .get_mut(&entry.entry_work)
            .unwrap()
            .entered_activation = Some(entry.activation);

        let ret = rows[5];
        let event = hold_event(
            21,
            2,
            binding.callee,
            ret.operation,
            binding.activation,
            6,
            u64::from(entry.entry_work)
                | (u64::from(ret.operand_ordinal) << 32)
                | (u64::from(ret.parent_operand_arity) << 48),
            u64::from(ret.continuation_operation) | (u64::from(ret.producer_operation) << 32),
        );
        assert!(work.apply(
            &event,
            WorkIntent::Reached {
                work: 6,
                parent: entry.entry_work,
                operand: ret.operand_ordinal,
                arity: ret.parent_operand_arity,
                continuation: ret.continuation_operation,
                producer: ret.producer_operation
            }
        ));
        let child = rows[6];
        let suspend = hold_event(
            22,
            3,
            binding.callee,
            ret.operation,
            binding.activation,
            6,
            7 | (u64::from(child.operation) << 32),
            u64::from(ret.operation) | (1u64 << 32),
        );
        assert!(work.apply(
            &suspend,
            WorkIntent::Suspend {
                work: 6,
                next_work: 7,
                next_operation: child.operation,
                continuation: ret.operation,
                reason: 1
            }
        ));
        let reached = hold_event(
            23,
            2,
            binding.callee,
            child.operation,
            binding.activation,
            7,
            6 | (u64::from(child.operand_ordinal) << 32)
                | (u64::from(child.parent_operand_arity) << 48),
            u64::from(child.continuation_operation) | (u64::from(child.producer_operation) << 32),
        );
        assert!(work.apply(
            &reached,
            WorkIntent::Reached {
                work: 7,
                parent: 6,
                operand: child.operand_ordinal,
                arity: child.parent_operand_arity,
                continuation: child.continuation_operation,
                producer: child.producer_operation
            }
        ));
        let complete = hold_event(
            24,
            4,
            binding.callee,
            child.operation,
            binding.activation,
            7,
            1 | (3u64 << 32),
            6 | (u64::from(ret.operation) << 32),
        );
        assert!(work.apply(
            &complete,
            WorkIntent::Complete {
                work: 7,
                disposition: 1,
                result_slot: 3,
                next_work: 6,
                next_operation: ret.operation
            }
        ));
        let observed = ObservedChild {
            operation: value,
            ordinal: 0,
            value: SlotObservation {
                owner: binding.callee,
                subject: value,
                role: 3,
                state: 3,
                kind: 2,
                mask: 0,
                nominal: binding.result_nominal,
                activation: binding.activation,
                generation: 1,
                payload0: i64::MIN as u64,
                payload1: 0,
            },
        };
        work.work.get_mut(&6).unwrap().operands[0] = Some(observed);
        work.work.get_mut(&6).unwrap().last_child = Some(observed);
        // The real carrier work wrapper records the last consumed work-event
        // index. This synthetic component setup supplies it for the guard;
        // it does not authenticate any carrier or complete global ordering.
        work.last_carrier_event = Some(24);
        (work, entry, binding)
    }

    #[test]
    fn wide_hold_return_work_proposal_rejects_crossed_bindings() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let (mut work, entry, binding) = wide_hold_return_work_prefix(&candidate);
        let (event, _) = hold_reserve(30, binding, 1);
        let returned = work
            .hold_return_work_proposal(&candidate, entry, &event)
            .unwrap();
        assert_eq!(
            (
                returned.entry.call_work,
                returned.entry.entry_work,
                returned.return_work
            ),
            (4, 5, 6)
        );

        let (mut work, entry, _) = wide_hold_return_work_prefix(&candidate);
        let mut wrong = event;
        wrong.activation = 2;
        assert!(work
            .hold_return_work_proposal(&candidate, entry, &wrong)
            .is_none());
        assert!(work
            .hold_return_work_proposal(&candidate, entry, &event)
            .is_none()); // sticky
        let (mut work, entry, _) = wide_hold_return_work_prefix(&candidate);
        let mut wrong = event;
        wrong.payload1 ^= 1;
        assert!(work
            .hold_return_work_proposal(&candidate, entry, &wrong)
            .is_none());
        let (mut work, mut entry, _) = wide_hold_return_work_prefix(&candidate);
        std::mem::swap(&mut entry.call_work, &mut entry.entry_work);
        assert!(work
            .hold_return_work_proposal(&candidate, entry, &event)
            .is_none());
        let (mut work, entry, _) = wide_hold_return_work_prefix(&candidate);
        work.work.get_mut(&5).unwrap().entered_activation = Some(3);
        assert!(work
            .hold_return_work_proposal(&candidate, entry, &event)
            .is_none());
        let (mut work, entry, _) = wide_hold_return_work_prefix(&candidate);
        work.work.get_mut(&6).unwrap().operands[0]
            .as_mut()
            .unwrap()
            .operation ^= 1;
        assert!(work
            .hold_return_work_proposal(&candidate, entry, &event)
            .is_none());
        let (mut work, entry, _) = wide_hold_return_work_prefix(&candidate);
        work.work.get_mut(&6).unwrap().last_child = None;
        assert!(work
            .hold_return_work_proposal(&candidate, entry, &event)
            .is_none());
        let (mut work, entry, _) = wide_hold_return_work_prefix(&candidate);
        let mut early = event;
        early.sequence = 22; // before synthetic child completion 24
        assert!(work
            .hold_return_work_proposal(&candidate, entry, &early)
            .is_none());
        let (mut work, entry, _) = wide_hold_return_work_prefix(&candidate);
        work.last_carrier_event = None;
        assert!(work
            .hold_return_work_proposal(&candidate, entry, &event)
            .is_none());
    }

    fn hold_enter(sequence: u64, b: CallHoldBinding) -> super::super::carrier::N1EventV1 {
        hold_event(
            sequence,
            5,
            b.callee,
            b.entry,
            b.parent,
            b.activation,
            u64::from(b.callee) | (u64::from(b.call) << 32),
            u64::from(b.continuation)
                | (u64::from(b.arguments) << 32)
                | (u64::from(b.result_row) << 48),
        )
    }
    fn hold_reserve(
        sequence: u64,
        b: CallHoldBinding,
        generation: u32,
    ) -> (super::super::carrier::N1EventV1, SlotIntent) {
        (
            hold_event(
                sequence,
                7,
                b.callee,
                b.return_operation,
                b.parent,
                u32::from(b.result_row) | (1 << 16),
                u64::from(generation) | (6u64 << 32) | (1u64 << 48),
                u64::from(b.call) | (u64::from(b.result_nominal) << 32),
            ),
            SlotIntent::Reserve {
                slot: b.result_row,
                owner: b.caller,
                subject: b.call,
                role: 6,
                kind: b.result_kind,
                nominal: b.result_nominal,
                activation: b.parent,
                generation,
            },
        )
    }
    fn hold_leave(
        sequence: u64,
        b: CallHoldBinding,
        disposition: u32,
    ) -> super::super::carrier::N1EventV1 {
        let result = if disposition == 1 {
            u32::from(b.result_row)
        } else {
            u32::MAX
        };
        hold_event(
            sequence,
            6,
            b.callee,
            b.return_operation,
            b.parent,
            b.activation,
            0,
            u64::from(result) | (u64::from(disposition) << 32),
        )
    }
    fn admitted_literal_reserve(
        sequence: u64,
        b: CallHoldBinding,
        value: u32,
        row: u16,
    ) -> (super::super::carrier::N1EventV1, SlotIntent) {
        (
            hold_event(
                sequence,
                7,
                b.callee,
                value,
                b.activation,
                u32::from(row) | (1 << 16),
                1 | (3u64 << 32) | (1u64 << 48),
                u64::from(value) | (2u64 << 32),
            ),
            SlotIntent::Reserve {
                slot: row,
                owner: b.callee,
                subject: value,
                role: 3,
                kind: 2,
                nominal: 2,
                activation: b.activation,
                generation: 1,
            },
        )
    }

    #[test]
    fn wide_hold_rejects_entry_reserve_and_occupied_or_competing_rows() {
        let (b, value) = wide_hold_binding();
        let (reserve, intent) = hold_reserve(1, b, 1);
        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        assert!(!replay.slot(&reserve, intent)); // no activation exists

        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let (occupied, intent) = admitted_literal_reserve(0, b, value, b.result_row);
        assert!(slots.apply(&occupied, intent));
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        assert!(!replay.enter(&hold_enter(1, b), b));

        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        slots.slots[usize::from(b.result_row)].owner = 7; // malformed UNUSED
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        assert!(!replay.enter(&hold_enter(1, b), b));

        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        assert!(replay.enter(&hold_enter(1, b), b));
        let (child, intent) = admitted_literal_reserve(2, b, value, b.result_row);
        assert!(!replay.slot(&child, intent)); // temporary use is forbidden
        assert!(!replay.leave(&hold_leave(3, b, 2)));

        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        assert!(replay.enter(&hold_enter(1, b), b));
        let (mut early, intent) = hold_reserve(2, b, 1);
        early.operation = b.entry;
        assert!(!replay.slot(&early, intent));

        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        assert!(replay.enter(&hold_enter(1, b), b));
        let (mut wrong, intent) = hold_reserve(2, b, 1);
        wrong.subject = u32::from((b.result_row + 1) % 16) | (1 << 16);
        assert!(!replay.slot(&wrong, intent));
    }

    #[test]
    fn rejected_hold_poison_blocks_slot_work_and_carrier_reconciliation() {
        use super::super::super::machine::conformance::Incomplete;
        use super::super::{admit, carrier::N1CarrierV1, fixture::Fixture, plan};
        let (binding, value) = wide_hold_binding();
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let root_entry = plan::wide_reach_proposal(&candidate).unwrap()[0].operation;
        let reached = hold_event(
            3,
            2,
            binding.caller,
            root_entry,
            1,
            1,
            u64::from(u16::MAX) << 32,
            u64::MAX,
        );
        let intent = WorkIntent::Reached {
            work: 1,
            parent: 0,
            operand: u16::MAX,
            arity: 0,
            continuation: u32::MAX,
            producer: u32::MAX,
        };
        let mut positive_work = WorkReplay::new(20_000_000, 20_000_000).unwrap();
        assert!(positive_work.apply(&reached, intent));

        // All carrier fields are integer values, so an all-zero carrier is a
        // valid synthetic byte pattern. Allocate it directly on the heap.
        let layout = std::alloc::Layout::new::<N1CarrierV1>();
        let raw = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<N1CarrierV1>();
        assert!(!raw.is_null());
        // Every field is an integer or integer array, and the allocation used
        // the exact layout expected by Box's global allocator.
        let carrier = unsafe { Box::from_raw(raw) };
        let mut positive_slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        assert!(positive_slots.matches_carrier(&carrier));

        let budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
        let claim = budget.claim_invocation().unwrap();
        let mut slots = SlotReplay::with_shared(&claim).unwrap();
        let mut work = WorkReplay::with_shared(&claim).unwrap();
        {
            let mut hold = CallHoldReplay::new(1, &mut slots).unwrap();
            assert!(hold.enter(&hold_enter(1, binding), binding));
            let (illegal, slot_intent) =
                admitted_literal_reserve(2, binding, value, binding.result_row);
            assert!(!hold.slot(&illegal, slot_intent));
        }
        assert_eq!(slots.incomplete(), Some(Incomplete::InvalidState));
        assert_eq!(claim.failure(), Some(Incomplete::InvalidState));
        assert!(slots.observation(binding.result_row).is_none());
        assert!(!slots.spend(1));
        let (later, slot_intent) =
            admitted_literal_reserve(4, binding, value, (binding.result_row + 1) % 16);
        assert!(!slots.apply(&later, slot_intent));
        assert!(!work.apply(&reached, intent));
        assert_eq!(work.incomplete(), Some(Incomplete::InvalidState));
        assert!(!slots.matches_carrier(&carrier));
        assert_eq!(claim.charge_work(1), Err(Incomplete::InvalidState));
    }

    #[test]
    fn dropping_an_active_hold_or_unfinished_unwind_poisons_shared_replay() {
        use super::super::super::machine::conformance::Incomplete;
        let (binding, value) = wide_hold_binding();
        for abandon_first in [false, true] {
            let budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
            let claim = budget.claim_invocation().unwrap();
            let mut slots = SlotReplay::with_shared(&claim).unwrap();
            {
                let mut hold = CallHoldReplay::new(1, &mut slots).unwrap();
                assert!(hold.enter(&hold_enter(1, binding), binding));
                if abandon_first {
                    assert!(hold.leave(&hold_leave(2, binding, 2)));
                }
            }
            assert_eq!(slots.incomplete(), Some(Incomplete::InvalidState));
            assert_eq!(claim.failure(), Some(Incomplete::InvalidState));
            let (later, intent) = admitted_literal_reserve(4, binding, value, binding.result_row);
            assert!(!slots.apply(&later, intent));
        }
    }

    #[test]
    fn completed_abandonment_allows_reconciliation_but_not_slot_or_work_resumption() {
        use super::super::super::machine::conformance::Incomplete;
        use super::super::{admit, fixture::Fixture, plan};
        let (binding, value) = wide_hold_binding();
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let root_entry = plan::wide_reach_proposal(&candidate).unwrap()[0].operation;
        let reached = hold_event(
            3,
            2,
            binding.caller,
            root_entry,
            1,
            1,
            u64::from(u16::MAX) << 32,
            u64::MAX,
        );
        let intent = WorkIntent::Reached {
            work: 1,
            parent: 0,
            operand: u16::MAX,
            arity: 0,
            continuation: u32::MAX,
            producer: u32::MAX,
        };
        for disposition in [2, 3] {
            // Use separate claims so each rejected successor is independently tested.
            for test_work in [false, true] {
                let budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
                let claim = budget.claim_invocation().unwrap();
                let mut slots = SlotReplay::with_shared(&claim).unwrap();
                let mut work = WorkReplay::with_shared(&claim).unwrap();
                let original = slots.slots[usize::from(binding.result_row)];
                {
                    let mut hold = CallHoldReplay::new(1, &mut slots).unwrap();
                    assert!(hold.enter(&hold_enter(1, binding), binding));
                    assert!(hold.leave(&hold_leave(2, binding, disposition)));
                    assert!(hold.terminal(&hold_event(
                        3,
                        14,
                        binding.caller,
                        binding.call,
                        0,
                        0,
                        0,
                        0
                    )));
                }
                assert_eq!(slots.incomplete(), None);
                assert_eq!(slots.slots[usize::from(binding.result_row)], original);
                assert!(slots.free_for_hold(binding.result_row).is_some());
                assert!(claim.charge_work(1).is_ok());
                if test_work {
                    assert!(!work.apply(&reached, intent));
                } else {
                    let (later, slot_intent) =
                        admitted_literal_reserve(4, binding, value, binding.result_row);
                    assert!(!slots.apply(&later, slot_intent));
                }
                assert_eq!(claim.failure(), Some(Incomplete::InvalidState));
            }
        }
    }

    #[test]
    fn hold_monitor_charges_storage_and_preserves_budget_failure() {
        use super::super::super::machine::conformance::Incomplete;
        let (binding, _) = wide_hold_binding();
        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let before = slots.resources().0;
        {
            let _hold = CallHoldReplay::new(1, &mut slots).unwrap();
        }
        assert_eq!(
            slots.resources().0,
            before + std::mem::size_of::<CallHoldReplay<'_, '_>>()
        );
        let mut exhausted = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        exhausted.storage_limit = exhausted.reserved_bytes;
        assert!(CallHoldReplay::new(1, &mut exhausted).is_none());
        assert_eq!(exhausted.incomplete(), Some(Incomplete::UncoveredState));

        let shared = SharedReplayBudget::new(20_000_000, 1_048_576).unwrap();
        let claim = shared.claim_invocation().unwrap();
        let mut slots = SlotReplay::with_shared(&claim).unwrap();
        claim.charge_storage(claim.remaining().1).unwrap();
        assert!(CallHoldReplay::new(1, &mut slots).is_none());
        assert_eq!(claim.failure(), Some(Incomplete::UncoveredState));
        assert_eq!(slots.incomplete(), Some(Incomplete::UncoveredState));

        let mut work_limited = SlotReplay::new(1_048_576, 1).unwrap();
        {
            let mut hold = CallHoldReplay::new(1, &mut work_limited).unwrap();
            assert!(!hold.enter(&hold_enter(1, binding), binding));
        }
        assert_eq!(work_limited.incomplete(), Some(Incomplete::Work));

        let shared = SharedReplayBudget::new(1, 1_048_576).unwrap();
        let claim = shared.claim_invocation().unwrap();
        let mut slots = SlotReplay::with_shared(&claim).unwrap();
        {
            let mut hold = CallHoldReplay::new(1, &mut slots).unwrap();
            assert!(!hold.enter(&hold_enter(1, binding), binding));
        }
        assert_eq!(claim.failure(), Some(Incomplete::Work));
        assert_eq!(slots.incomplete(), Some(Incomplete::Work));
    }

    #[test]
    fn first_wide_seed_hold_converts_from_untouched_unused() {
        let (b, value) = wide_hold_binding();
        let child = (b.result_row + 1) % 16;
        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let before = slots.slots[usize::from(b.result_row)];
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        assert!(replay.enter(&hold_enter(1, b), b));
        assert_eq!(replay.slots.slots[usize::from(b.result_row)], before);
        let (child_reserve, intent) = admitted_literal_reserve(2, b, value, child);
        assert!(replay.slot(&child_reserve, intent));
        let write = hold_event(
            3,
            7,
            b.callee,
            value,
            b.activation,
            u32::from(child) | (3 << 16),
            i64::MIN as u64,
            0,
        );
        assert!(replay.slot(
            &write,
            SlotIntent::Write {
                slot: child,
                partial: false,
                mask: 0,
                field_mutation: None
            }
        ));
        let (result, intent) = hold_reserve(4, b, 1);
        assert!(replay.slot(&result, intent));
        let transfer = hold_event(
            5,
            8,
            b.callee,
            b.return_operation,
            b.activation,
            u32::from(child) | (u32::from(b.result_row) << 16),
            1 | (1u64 << 32),
            u64::from(b.parent) | (1u64 << 32),
        );
        assert!(replay.slot(
            &transfer,
            SlotIntent::Transfer {
                source: child,
                destination: b.result_row,
                move_value: false
            }
        ));
        let vacate = hold_event(
            6,
            7,
            b.callee,
            b.return_operation,
            b.activation,
            u32::from(child) | (4 << 16),
            0,
            0,
        );
        assert!(replay.slot(&vacate, SlotIntent::Vacate { slot: child }));
        assert!(replay.leave(&hold_leave(7, b, 1)));
        assert!(replay.terminal(&hold_event(8, 14, b.caller, b.call, 0, 0, 0, 0)));
    }

    #[test]
    fn wide_hold_abandonment_preserves_row_and_cannot_resume() {
        let (b, _) = wide_hold_binding();
        for disposition in [2, 3] {
            let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
            let initial = slots.slots[usize::from(b.result_row)];
            let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
            assert!(replay.enter(&hold_enter(1, b), b));
            assert!(replay.leave(&hold_leave(2, b, disposition)));
            assert_eq!(replay.slots.slots[usize::from(b.result_row)], initial);
            let mut later = b;
            later.activation += 1;
            assert!(!replay.enter(&hold_enter(3, later), later));
        }
        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        assert!(replay.enter(&hold_enter(1, b), b));
        assert!(!replay.leave(&hold_leave(2, b, 1))); // missing conversion
    }

    #[test]
    fn wide_hold_rejects_nonfree_tags_competing_entry_and_wrong_leave() {
        let (b, value) = wide_hold_binding();
        for tag in [1u16, 2, 3, 6] {
            let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
            slots.slots[usize::from(b.result_row)].state = tag;
            let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
            assert!(!replay.enter(&hold_enter(1, b), b));
        }
        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        assert!(replay.enter(&hold_enter(1, b), b));
        // Mutate the admitted entry's dynamic association to exercise the
        // competing-held-row guard; this is not a lawful nested call graph.
        let mut second = b;
        second.parent = b.activation;
        second.activation += 1;
        assert!(replay.slots.free_for_hold(b.result_row).is_some());
        assert_eq!(second.parent, b.activation);
        assert!(!replay.enter(&hold_enter(2, second), second));

        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        assert!(replay.enter(&hold_enter(1, b), b));
        let mut wrong = hold_leave(2, b, 3);
        wrong.subject += 1;
        assert!(!replay.leave(&wrong));

        for action in [1u32, 4] {
            let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
            let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
            assert!(replay.enter(&hold_enter(1, b), b));
            if action == 1 {
                let (event, intent) = admitted_literal_reserve(2, b, value, b.result_row);
                assert!(!replay.slot(&event, intent)); // dummy generation
            } else {
                let event = hold_event(
                    2,
                    7,
                    b.callee,
                    value,
                    b.activation,
                    u32::from(b.result_row) | (4 << 16),
                    0,
                    0,
                );
                assert!(!replay.slot(&event, SlotIntent::Vacate { slot: b.result_row }));
                // normalization
            }
        }
    }

    // Exercise the row-history predicate using only sites/roles from the
    // admitted compute closure. These are local component histories; the
    // complete ordered driver must separately prove full-path reachability.
    fn compute_hold_binding() -> (CallHoldBinding, u32, u32, u32) {
        use super::super::{admit, compute_plan, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let shape = compute_plan::structure(&candidate).unwrap();
        let ret = candidate
            .operations
            .iter()
            .enumerate()
            .find(|(_, op)| {
                op.function.0 == 1
                    && op.role == plan::PlanRole::Terminator
                    && op.children.as_slice() == [shape.step_subtract]
            })
            .unwrap()
            .0;
        (
            CallHoldBinding {
                activation: 4,
                parent: 1,
                caller: root.0 as u32,
                callee: 1,
                entry: shape.step_entry as u32,
                call: shape.step_call as u32,
                continuation: shape.step_call as u32,
                return_operation: ret as u32,
                arguments: 1,
                result_row: 4,
                result_kind: 2,
                result_nominal: 0,
            },
            shape.step_subtract as u32,
            shape.seed_call as u32,
            shape.record_build as u32,
        )
    }
    fn history_reserve(
        slots: &mut SlotReplay<'_>,
        row: u16,
        owner: u32,
        subject: u32,
        role: u16,
        kind: u16,
        nominal: u32,
        activation: u32,
        generation: u32,
    ) {
        let event = hold_event(
            0,
            7,
            owner,
            subject,
            activation,
            u32::from(row) | (1 << 16),
            u64::from(generation) | (u64::from(role) << 32) | (1u64 << 48),
            u64::from(subject) | (u64::from(nominal) << 32),
        );
        assert!(slots.apply(
            &event,
            SlotIntent::Reserve {
                slot: row,
                owner,
                subject,
                role,
                kind,
                nominal,
                activation,
                generation
            }
        ));
    }
    fn history_write(
        slots: &mut SlotReplay<'_>,
        row: u16,
        owner: u32,
        operation: u32,
        activation: u32,
        partial: bool,
        mask: u16,
        p0: u64,
        p1: u64,
    ) {
        let action = if partial { 2 } else { 3 };
        let event = hold_event(
            0,
            7,
            owner,
            operation,
            activation,
            u32::from(row) | (action << 16),
            p0,
            p1,
        );
        assert!(slots.apply(
            &event,
            SlotIntent::Write {
                slot: row,
                partial,
                mask,
                field_mutation: None
            }
        ));
    }
    fn history_transfer(
        slots: &mut SlotReplay<'_>,
        source: u16,
        destination: u16,
        owner: u32,
        operation: u32,
        activation: u32,
        destination_activation: u32,
        move_value: bool,
    ) {
        let transfer = if move_value { 2u64 } else { 1u64 };
        let event = hold_event(
            0,
            8,
            owner,
            operation,
            activation,
            u32::from(source) | (u32::from(destination) << 16),
            1 | (1u64 << 32),
            u64::from(destination_activation) | (transfer << 32),
        );
        assert!(slots.apply(
            &event,
            SlotIntent::Transfer {
                source,
                destination,
                move_value
            }
        ));
    }
    fn history_vacate(
        slots: &mut SlotReplay<'_>,
        row: u16,
        owner: u32,
        operation: u32,
        activation: u32,
    ) {
        let event = hold_event(
            0,
            7,
            owner,
            operation,
            activation,
            u32::from(row) | (4 << 16),
            0,
            0,
        );
        assert!(slots.apply(&event, SlotIntent::Vacate { slot: row }));
    }
    fn compute_terminal_history(transferred: bool) -> (SlotReplay<'static>, CallHoldBinding) {
        let (mut b, step_value, seed_call, builder) = compute_hold_binding();
        let mut slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        if transferred {
            // seed RECORD_BUILD -> seed CALL_RESULT -> root local, both Moves.
            history_reserve(&mut slots, 5, 0, builder, 4, 3, 0x8000_0000, 2, 1);
            history_write(&mut slots, 5, 0, builder, 2, true, 2, 0, 64);
            history_write(&mut slots, 5, 0, builder, 2, true, 3, 10, 64);
            history_write(&mut slots, 5, 0, builder, 2, false, 3, 10, 64);
            history_reserve(&mut slots, 4, b.caller, seed_call, 6, 3, 0x8000_0000, 1, 1);
            history_transfer(&mut slots, 5, 4, 0, builder, 2, 1, true);
            history_reserve(&mut slots, 6, b.caller, 0, 2, 3, 0x8000_0000, 1, 1);
            history_transfer(&mut slots, 4, 6, b.caller, seed_call, 1, 1, true);
            b.activation = 3;
        } else {
            // A previous step result -> next local, then the reused local is
            // vacated. The next step call result generation is therefore 2.
            history_reserve(&mut slots, 5, 1, step_value, 3, 2, 0, 3, 1);
            history_write(&mut slots, 5, 1, step_value, 3, false, 0, 13, 0);
            history_reserve(&mut slots, 6, b.caller, b.call, 6, 2, 0, 1, 1);
            history_transfer(&mut slots, 5, 6, 1, b.return_operation, 3, 1, false);
            history_vacate(&mut slots, 5, 1, b.return_operation, 3);
            history_reserve(&mut slots, 4, b.caller, 1, 2, 2, 0, 1, 1);
            history_transfer(&mut slots, 6, 4, b.caller, b.call, 1, 1, false);
            history_vacate(&mut slots, 6, b.caller, b.call, 1);
            history_vacate(&mut slots, 4, b.caller, b.call, 1);
        }
        (slots, b)
    }

    #[test]
    fn terminal_histories_are_eligible_without_normalization() {
        for transferred in [false, true] {
            let (mut slots, b) = compute_terminal_history(transferred);
            let (_, step_value, _, _) = compute_hold_binding();
            let before = slots.slots[usize::from(b.result_row)];
            let serial = slots.row_serial[usize::from(b.result_row)];
            assert_eq!(before.state, if transferred { 4 } else { 5 });
            let snapshot = slots.free_for_hold(b.result_row).unwrap();
            assert_eq!((snapshot.row, snapshot.serial), (before, serial));
            let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
            assert!(replay.enter(&hold_enter(1, b), b));
            assert_eq!(
                (
                    replay.slots.slots[usize::from(b.result_row)],
                    replay.slots.row_serial[usize::from(b.result_row)]
                ),
                (before, serial)
            );
            let source = 7u16;
            let source_event = hold_event(
                2,
                7,
                b.callee,
                step_value,
                b.activation,
                u32::from(source) | (1 << 16),
                1 | (3u64 << 32) | (1u64 << 48),
                u64::from(step_value),
            );
            assert!(replay.slot(
                &source_event,
                SlotIntent::Reserve {
                    slot: source,
                    owner: b.callee,
                    subject: step_value,
                    role: 3,
                    kind: 2,
                    nominal: 0,
                    activation: b.activation,
                    generation: 1
                }
            ));
            let write = hold_event(
                3,
                7,
                b.callee,
                step_value,
                b.activation,
                u32::from(source) | (3 << 16),
                13,
                0,
            );
            assert!(replay.slot(
                &write,
                SlotIntent::Write {
                    slot: source,
                    partial: false,
                    mask: 0,
                    field_mutation: None
                }
            ));
            // The call-result reserve starts the only new generation. A
            // previous step result requires generation 2; first step uses 1.
            let generation = if transferred { 1 } else { 2 };
            let (event, intent) = hold_reserve(4, b, generation);
            assert!(replay.slot(&event, intent));
            assert_eq!(replay.slots.slots[usize::from(b.result_row)].state, 1);
            let transfer = hold_event(
                5,
                8,
                b.callee,
                b.return_operation,
                b.activation,
                u32::from(source) | (u32::from(b.result_row) << 16),
                1 | (u64::from(generation) << 32),
                u64::from(b.parent) | (1u64 << 32),
            );
            assert!(replay.slot(
                &transfer,
                SlotIntent::Transfer {
                    source,
                    destination: b.result_row,
                    move_value: false
                }
            ));
            let vacate = hold_event(
                6,
                7,
                b.callee,
                b.return_operation,
                b.activation,
                u32::from(source) | (4 << 16),
                0,
                0,
            );
            assert!(replay.slot(&vacate, SlotIntent::Vacate { slot: source }));
            assert!(replay.leave(&hold_leave(7, b, 1)));
        }
    }

    #[test]
    fn terminal_history_abandonment_and_post_move_vacancy() {
        for transferred in [false, true] {
            for disposition in [2, 3] {
                let (mut slots, b) = compute_terminal_history(transferred);
                let before = slots.free_for_hold(b.result_row).unwrap();
                let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
                assert!(replay.enter(&hold_enter(1, b), b));
                assert!(replay.leave(&hold_leave(2, b, disposition)));
                assert_eq!(replay.slots.free_for_hold(b.result_row), Some(before));
                let mut later = b;
                later.activation += 1;
                assert!(!replay.enter(&hold_enter(3, later), later));
            }
        }
        let (mut slots, b) = compute_terminal_history(true);
        let event = hold_event(
            0,
            7,
            b.caller,
            b.call,
            b.parent,
            u32::from(b.result_row) | (4 << 16),
            0,
            0,
        );
        assert!(!slots.apply(&event, SlotIntent::Vacate { slot: b.result_row }));
        assert!(slots.free_for_hold(b.result_row).is_none());
    }

    #[test]
    fn held_row_rejects_restored_bytes_after_intervening_transition() {
        let (mut slots, b) = compute_terminal_history(false);
        let before = slots.free_for_hold(b.result_row).unwrap();
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        assert!(replay.enter(&hold_enter(1, b), b));
        // Model a bypass fault inside the component only: bytes are restored
        // but the replay-owned transition serial proves an intervening use.
        replay.slots.row_serial[usize::from(b.result_row)] += 1;
        assert_eq!(replay.slots.slots[usize::from(b.result_row)], before.row);
        assert!(!replay.leave(&hold_leave(2, b, 3)));
    }

    #[test]
    fn compute_step_sequential_hold_reuse_increments_generation() {
        let (mut slots, b) = compute_terminal_history(false);
        let (_, step_value, _, _) = compute_hold_binding();
        let mut replay = CallHoldReplay::new(1, &mut slots).unwrap();
        let run = |replay: &mut CallHoldReplay<'_, '_>,
                   b: CallHoldBinding,
                   generation: u32,
                   first: u64| {
            assert!(replay.enter(&hold_enter(first, b), b));
            let source = 7u16;
            let reserve = hold_event(
                first + 1,
                7,
                b.callee,
                step_value,
                b.activation,
                u32::from(source) | (1 << 16),
                1 | (3u64 << 32) | (1u64 << 48),
                u64::from(step_value),
            );
            assert!(replay.slot(
                &reserve,
                SlotIntent::Reserve {
                    slot: source,
                    owner: b.callee,
                    subject: step_value,
                    role: 3,
                    kind: 2,
                    nominal: 0,
                    activation: b.activation,
                    generation: 1
                }
            ));
            let write = hold_event(
                first + 2,
                7,
                b.callee,
                step_value,
                b.activation,
                u32::from(source) | (3 << 16),
                13,
                0,
            );
            assert!(replay.slot(
                &write,
                SlotIntent::Write {
                    slot: source,
                    partial: false,
                    mask: 0,
                    field_mutation: None
                }
            ));
            let (result, intent) = hold_reserve(first + 3, b, generation);
            assert!(replay.slot(&result, intent));
            let transfer = hold_event(
                first + 4,
                8,
                b.callee,
                b.return_operation,
                b.activation,
                u32::from(source) | (u32::from(b.result_row) << 16),
                1 | (u64::from(generation) << 32),
                u64::from(b.parent) | (1u64 << 32),
            );
            assert!(replay.slot(
                &transfer,
                SlotIntent::Transfer {
                    source,
                    destination: b.result_row,
                    move_value: false
                }
            ));
            let vacate = hold_event(
                first + 5,
                7,
                b.callee,
                b.return_operation,
                b.activation,
                u32::from(source) | (4 << 16),
                0,
                0,
            );
            assert!(replay.slot(&vacate, SlotIntent::Vacate { slot: source }));
            assert!(replay.leave(&hold_leave(first + 6, b, 1)));
        };
        run(&mut replay, b, 2, 1);
        let vacancy = hold_event(
            8,
            7,
            b.caller,
            b.call,
            b.parent,
            u32::from(b.result_row) | (4 << 16),
            0,
            0,
        );
        assert!(replay.slot(&vacancy, SlotIntent::Vacate { slot: b.result_row }));
        let mut next = b;
        next.activation += 1;
        run(&mut replay, next, 3, 9);
    }

    // This tests the real carrier record layout and matcher with geometry-derived
    // synthetic cut records. It does not construct a ValidatedPlan, assert a
    // complete execution, or stand in for generated-engine evidence.
    #[test]
    fn trap_neighbor_storage_carrier_component_rejects_mutated_cuts() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                use super::super::{admit, carrier::*, fixture::Fixture, geometry, plan};
                let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
                let root = fixture.executable().entry("trap").unwrap();
                let contract = admit::admit(&fixture, root).unwrap();
                let mut plan = plan::lower(&fixture, &contract).unwrap();
                plan.association =
                    Some(plan::proposed_association(&plan, plan::Backend::RestrictedC).unwrap());
                let rows = trap_neighbor_cuts(&plan).unwrap();
                for limit in [1263_u64, 1264] {
                    let (book, terminal) = geometry::trap_neighbors(&plan, limit).unwrap();
                    super::super::validate::trap_neighbors(&plan, limit, &book, terminal).unwrap();
                    let mut events = Vec::new();
                    for cut in book.rows() {
                        let op = &plan.operations[cut.operation];
                        let event = N1EventV1 {
                            sequence: events.len() as u64,
                            kind: 1,
                            function: op.function.0 as u32,
                            block: op.block.0 as u32,
                            operation: cut.operation as u32,
                            activation: 1,
                            subject: 4,
                            payload0: cut.current_bytes,
                            payload1: cut.prospective_bytes,
                        };
                        events.push(event);
                        if !cut.succeeded {
                            events.push(N1EventV1 {
                                sequence: events.len() as u64,
                                kind: 13,
                                ..event
                            });
                        }
                    }
                    let input = N1InputV1 {
                        magic: INPUT_MAGIC,
                        version: ABI_VERSION,
                        input_bytes: 64,
                        root: 3,
                        slot_budget: 16,
                        event_budget: EVENT_CAPACITY as u32,
                        reserved: 0,
                        fuel_limit: 18,
                        storage_limit: limit,
                        call_depth_limit: 2,
                        expression_depth_limit: 2,
                        run_nonce: 1,
                    };
                    let header = N1HeaderV1 {
                        magic: HEADER_MAGIC,
                        version: ABI_VERSION,
                        header_bytes: 160,
                        total_bytes: CARRIER_BYTES as u32,
                        primary: if terminal { 3 } else { 7 },
                        evidence: 1,
                        flags: 0,
                        root: 3,
                        terminal_function: 1,
                        terminal_block: 0,
                        terminal_origin: 0,
                        fuel_limit: 18,
                        fuel_used: 0,
                        storage_limit: limit,
                        storage_high_water: 1264,
                        call_depth_limit: 2,
                        call_depth_reached: 0,
                        expression_depth_limit: 2,
                        expression_depth_reached: 0,
                        used_slots: 0,
                        slot_capacity: 16,
                        event_count: events.len() as u32,
                        event_capacity: EVENT_CAPACITY as u32,
                        dropped_events: 0,
                        rejection_reason: 0,
                        trap_lo: 0,
                        trap_hi: 0,
                        run_nonce: 1,
                        final_frames: 0,
                        final_values: 0,
                        schedule_id: SCHEDULE_ID,
                    };
                    let slot = N1SlotV1 {
                        owner_function: 0,
                        subject: 0,
                        role: 0,
                        state: 0,
                        kind: 0,
                        field_mask: 0,
                        nominal_type: 0,
                        activation: 0,
                        generation: 0,
                        reserved_flags: 0,
                        payload0: 0,
                        payload1: 0,
                    };
                    let blank = N1EventV1 {
                        sequence: 0,
                        kind: 0,
                        function: 0,
                        block: 0,
                        operation: 0,
                        activation: 0,
                        subject: 0,
                        payload0: 0,
                        payload1: 0,
                    };
                    let mut carrier = Box::new(N1CarrierV1 {
                        header,
                        input,
                        association: N1AssociationV1 {
                            fixture: [0; 32],
                            plan: [0; 32],
                            product: [0; 32],
                            contract: [0; 32],
                        },
                        slots: [slot; SLOT_CAPACITY],
                        events: [blank; EVENT_CAPACITY],
                    });
                    carrier.events[..events.len()].copy_from_slice(&events);
                    let matches = |carrier: &N1CarrierV1, count: usize| {
                        trap_neighbor_cut_events_match(
                            &carrier.events[..count],
                            &rows,
                            &plan,
                            limit,
                            carrier.header.primary,
                            carrier.header.storage_high_water,
                        )
                    };
                    let count = events.len();
                    assert!(matches(&carrier, count));
                    carrier.events[0].payload1 += 1;
                    assert!(!matches(&carrier, count));
                    carrier.events[0] = events[0];
                    carrier.events[0].operation = events[2].operation;
                    assert!(!matches(&carrier, count));
                    carrier.events[0] = events[0];
                    carrier.events.swap(8, 9);
                    carrier.events[8].sequence = 8;
                    carrier.events[9].sequence = 9;
                    assert!(!matches(&carrier, count));
                    carrier.events[8] = events[8];
                    carrier.events[9] = events[9];
                    carrier.header.storage_high_water = 1200;
                    assert!(!matches(&carrier, count));
                    carrier.header.storage_high_water = 1264;
                    assert!(!matches(&carrier, count - 1)); // missing final cut or failed-cut stop
                    if limit == 1263 {
                        carrier.events[count - 1].activation += 1;
                        assert!(!matches(&carrier, count));
                        carrier.events[count - 1] = events[count - 1];
                    }
                    // Duplicate a cut and fix framing; an extra actual transition
                    // must not be accepted even when its operands are unchanged.
                    carrier.events[count] = N1EventV1 {
                        sequence: count as u64,
                        ..events[count - 1]
                    };
                    assert!(!matches(&carrier, count + 1));
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    // These are synthetic component controls, not engine evidence or a
    // fabricated ValidatedPlan. The real constructor remains seal-gated.
    fn depth_case(
        rows: &[(super::super::carrier::N1EventV1, Option<DepthOccurrence>)],
        call_limit: u32,
        expression_limit: u32,
        primary: u32,
        header_call: u32,
        header_expression: u32,
        work: usize,
    ) -> Result<(SuccessfulDepths, usize), super::super::super::machine::conformance::Incomplete>
    {
        use super::super::{admit, carrier::*, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let mut data = rows.to_vec();
        for (index, (event, _)) in data.iter_mut().enumerate() {
            event.sequence = index as u64;
        }
        let copied = data.clone();
        let carrier = std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let input = N1InputV1 {
                    magic: INPUT_MAGIC,
                    version: ABI_VERSION,
                    input_bytes: 64,
                    root: 4,
                    slot_budget: 16,
                    event_budget: EVENT_CAPACITY as u32,
                    reserved: 0,
                    fuel_limit: 100,
                    storage_limit: 952,
                    call_depth_limit: call_limit,
                    expression_depth_limit: expression_limit,
                    run_nonce: 1,
                };
                let header = N1HeaderV1 {
                    magic: HEADER_MAGIC,
                    version: ABI_VERSION,
                    header_bytes: 160,
                    total_bytes: CARRIER_BYTES as u32,
                    primary,
                    evidence: 1,
                    flags: 0,
                    root: 4,
                    terminal_function: 4,
                    terminal_block: 0,
                    terminal_origin: 2,
                    fuel_limit: 100,
                    fuel_used: 0,
                    storage_limit: 952,
                    storage_high_water: 0,
                    call_depth_limit: call_limit,
                    call_depth_reached: header_call,
                    expression_depth_limit: expression_limit,
                    expression_depth_reached: header_expression,
                    used_slots: 0,
                    slot_capacity: 16,
                    event_count: copied.len() as u32,
                    event_capacity: EVENT_CAPACITY as u32,
                    dropped_events: 0,
                    rejection_reason: 0,
                    trap_lo: 0,
                    trap_hi: 0,
                    run_nonce: 1,
                    final_frames: 0,
                    final_values: 0,
                    schedule_id: SCHEDULE_ID,
                };
                let zero_slot = N1SlotV1 {
                    owner_function: 0,
                    subject: 0,
                    role: 0,
                    state: 0,
                    kind: 0,
                    field_mask: 0,
                    nominal_type: 0,
                    activation: 0,
                    generation: 0,
                    reserved_flags: 0,
                    payload0: 0,
                    payload1: 0,
                };
                let zero_event = N1EventV1 {
                    sequence: 0,
                    kind: 0,
                    function: 0,
                    block: 0,
                    operation: 0,
                    activation: 0,
                    subject: 0,
                    payload0: 0,
                    payload1: 0,
                };
                let mut carrier = Box::new(N1CarrierV1 {
                    header,
                    input,
                    association: N1AssociationV1 {
                        fixture: [0; 32],
                        plan: [0; 32],
                        product: [0; 32],
                        contract: [0; 32],
                    },
                    slots: [zero_slot; SLOT_CAPACITY],
                    events: [zero_event; EVENT_CAPACITY],
                });
                for (index, (event, _)) in copied.iter().enumerate() {
                    carrier.events[index] = *event;
                }
                carrier
            })
            .unwrap()
            .join()
            .unwrap();
        let precheck = CarrierReplayPrecheck {
            events: &carrier.events[..data.len()],
            carrier: &carrier,
            input: carrier.input,
            association: carrier.association,
            nonce: carrier.input.run_nonce,
            plan: &plan,
            work: 0,
        };
        let mut replay = DepthReplay {
            precheck: &precheck,
            next: 0,
            work_left: work,
            spent: 0,
            maxima: SuccessfulDepths {
                call: 0,
                expression: 0,
            },
            pending: None,
            stopped: false,
            failed_primary: None,
            shared: None,
            attempt: None,
        };
        for (index, (_, occurrence)) in data.iter().enumerate() {
            replay.observe(index, *occurrence)?;
        }
        replay.finish()
    }

    fn depth_cut(
        subject: u32,
        current: u32,
        attempted: u32,
    ) -> (super::super::carrier::N1EventV1, Option<DepthOccurrence>) {
        use super::super::plan::CutKind;
        let kind = match subject {
            2 => CutKind::CallDepth,
            3 => CutKind::ExpressionDepth,
            _ => unreachable!(),
        };
        (
            super::super::carrier::N1EventV1 {
                sequence: 0,
                kind: 1,
                function: 0,
                block: 0,
                operation: 0,
                activation: 1,
                subject,
                payload0: u64::from(current),
                payload1: u64::from(attempted),
            },
            Some(DepthOccurrence {
                operation: 0,
                kind,
                current,
                attempted,
            }),
        )
    }
    fn depth_stop(
        subject: u32,
        current: u32,
        attempted: u32,
    ) -> (super::super::carrier::N1EventV1, Option<DepthOccurrence>) {
        let (mut event, _) = depth_cut(subject, current, attempted);
        event.kind = 13;
        (event, None)
    }
    fn other_event(
        kind: u32,
        subject: u32,
        current: u64,
        attempted: u64,
    ) -> (super::super::carrier::N1EventV1, Option<DepthOccurrence>) {
        (
            super::super::carrier::N1EventV1 {
                sequence: 0,
                kind,
                function: 0,
                block: 0,
                operation: 0,
                activation: 1,
                subject,
                payload0: current,
                payload1: attempted,
            },
            None,
        )
    }

    #[test]
    fn fa4_failed_depth_never_increments_either_maximum() {
        let call = [
            depth_cut(2, 0, 1),
            depth_cut(3, 0, 1),
            depth_cut(2, 1, 2),
            depth_stop(2, 1, 2),
        ];
        assert!(depth_case(&call, 1, 2, 5, 1, 1, 10).is_ok());
        assert!(depth_case(&call, 1, 2, 5, 2, 1, 10).is_err()); // attempted call depth
        assert!(depth_case(&call, 1, 2, 5, 1, 2, 10).is_err()); // cross-kind update
        let expr = [
            depth_cut(2, 0, 1),
            depth_cut(3, 0, 1),
            depth_cut(3, 1, 2),
            depth_stop(3, 1, 2),
        ];
        assert!(depth_case(&expr, 2, 1, 6, 1, 1, 10).is_ok());
        assert!(depth_case(&expr, 2, 1, 6, 1, 2, 10).is_err()); // attempted expression depth
        assert!(depth_case(&expr, 2, 1, 6, 2, 1, 10).is_err()); // configured call limit
    }

    #[test]
    fn fa4_success_is_retained_through_later_storage_failure_or_unwind() {
        let call = [
            depth_cut(2, 0, 1),
            depth_cut(2, 1, 2),
            other_event(1, 4, 1264, 1328),
            other_event(13, 4, 1264, 1328),
        ];
        assert!(depth_case(&call, 2, 2, 7, 2, 0, 10).is_ok());
        assert!(depth_case(&call, 2, 2, 7, 1, 0, 10).is_err());
        let expr = [
            depth_cut(2, 0, 1),
            depth_cut(3, 0, 1),
            depth_cut(3, 1, 2),
            other_event(1, 4, 904, 952),
            other_event(13, 4, 904, 952),
        ];
        assert!(depth_case(&expr, 2, 2, 7, 1, 2, 10).is_ok());
        assert!(depth_case(&expr, 2, 2, 7, 1, 1, 10).is_err());
        let unwind = [
            depth_cut(2, 0, 1),
            depth_cut(2, 1, 2),
            other_event(6, 2, 0, 0),
            other_event(6, 1, 0, 0),
            other_event(14, 2, 0, 0),
        ];
        assert!(depth_case(&unwind, 2, 2, 2, 2, 0, 10).is_ok());
        assert!(depth_case(&unwind, 2, 2, 2, 1, 0, 10).is_err());
    }

    #[test]
    fn fa4_missing_mismatched_and_fabricated_cuts_fail_closed() {
        let failed = [depth_cut(2, 0, 1), depth_cut(3, 0, 1), depth_cut(3, 1, 2)];
        assert!(depth_case(&failed, 2, 1, 6, 1, 1, 10).is_err()); // missing LIMIT_STOP
        let mut wrong = failed.to_vec();
        wrong.push(depth_stop(3, 1, 3));
        assert!(depth_case(&wrong, 2, 1, 6, 1, 1, 10).is_err());
        let fabricated = [depth_cut(2, 0, 1), depth_stop(3, 1, 2)];
        assert!(depth_case(&fabricated, 2, 1, 6, 1, 0, 10).is_err());
        let later_work = [
            depth_cut(3, 0, 1),
            depth_cut(3, 1, 2),
            depth_stop(3, 1, 2),
            depth_cut(2, 0, 1),
        ];
        assert!(depth_case(&later_work, 2, 1, 6, 1, 1, 10).is_err());
        assert!(depth_case(&[depth_cut(2, 0, 1)], 2, 2, 2, 1, 0, 0).is_err()); // bounded work
                                                                               // An admitted-but-skipped structural depth is not a cut and does not
                                                                               // appear in this invocation's successful-depth maximum.
        assert!(depth_case(&[depth_cut(2, 0, 1), depth_cut(3, 0, 1)], 2, 4, 2, 1, 4, 10).is_err());
    }

    #[test]
    fn fa4_reached_after_failed_fuel_does_not_fabricate_depth_success() {
        let reached = [
            other_event(1, 1, 1, 2),
            other_event(2, 9, 0, 0),
            other_event(13, 1, 1, 2),
            other_event(14, 4, 1, 0),
        ];
        assert!(depth_case(&reached, 2, 2, 4, 0, 0, 10).is_ok());
        assert!(depth_case(&reached, 2, 2, 4, 0, 1, 10).is_err());
        let mut hidden_cut = reached.to_vec();
        hidden_cut.push(depth_cut(3, 0, 1));
        assert!(depth_case(&hidden_cut, 2, 2, 4, 0, 1, 10).is_err());
    }

    #[test]
    fn fa4_component_fold_is_independent_of_other_invocations() {
        // Necessary-only synthetic component test, not a sealed view or a
        // semantic comparison. The local rows are held byte-for-byte fixed.
        let local = [depth_cut(2, 0, 1), depth_cut(3, 0, 1)];
        let before = depth_case(&local, 2, 2, 2, 1, 1, 10);
        let wrong_peer = [depth_cut(2, 0, 1), depth_cut(2, 1, 2)];
        assert!(depth_case(&wrong_peer, 2, 2, 2, 1, 0, 10).is_err());
        let after_peer_rejected = depth_case(&local, 2, 2, 2, 1, 1, 10);
        assert_eq!(before, after_peer_rejected);
        let after_peer_removed = depth_case(&local, 2, 2, 2, 1, 1, 10);
        assert_eq!(before, after_peer_removed);
    }

    #[test]
    fn shared_replay_budget_is_monotonic_and_exhaustion_is_sticky() {
        use super::super::super::machine::conformance::Incomplete;
        let budget = SharedReplayBudget::new(5, 10).unwrap();
        let claim = budget.claim_invocation().unwrap();
        assert!(matches!(
            budget.claim_invocation(),
            Err(Incomplete::Authority)
        ));
        assert_eq!(claim.bind_replay(), Ok(()));
        assert_eq!(claim.bind_replay(), Err(Incomplete::Authority));
        assert_eq!(claim.failure(), None); // rejected peer cannot poison local state
        assert_eq!(claim.charge_work(3), Ok(()));
        assert_eq!(claim.charge_storage(7), Ok(()));
        assert_eq!(claim.remaining(), (2, 3));
        assert_eq!(claim.charge_work(3), Err(Incomplete::Work));
        assert_eq!(claim.charge_storage(1), Err(Incomplete::Work));
        assert_eq!(claim.failure(), Some(Incomplete::Work));
        let storage = SharedReplayBudget::new(4, 2).unwrap();
        let storage_claim = storage.claim_invocation().unwrap();
        assert_eq!(
            storage_claim.charge_storage(3),
            Err(Incomplete::UncoveredState)
        );
        assert_eq!(
            storage_claim.charge_work(1),
            Err(Incomplete::UncoveredState)
        );
    }

    #[test]
    fn provisional_claim_keeps_early_debits_on_drop_and_retry() {
        use super::super::super::machine::conformance::Incomplete;
        let owner = SharedReplayBudget::new(9, 7).unwrap();
        {
            let early = owner.begin_provisional_attempt().unwrap();
            assert!(matches!(
                owner.begin_provisional_attempt(),
                Err(Incomplete::Authority)
            ));
            assert_eq!(early.charge_work(3), Ok(()));
            assert_eq!(early.charge_storage(2), Ok(()));
        }
        {
            let retry = owner.begin_provisional_attempt().unwrap();
            assert_eq!(retry.charge_work(6), Ok(()));
            assert_eq!(retry.charge_storage(5), Ok(()));
            assert_eq!(retry.charge_work(1), Err(Incomplete::Work));
        }
        assert!(matches!(
            owner.begin_provisional_attempt(),
            Err(Incomplete::Work)
        ));
    }

    #[test]
    fn sequential_claims_keep_debits_and_separate_failure_sources() {
        use super::super::super::machine::conformance::Incomplete;
        let owner = SharedReplayBudget::new(9, 7).unwrap();
        {
            let first = owner.claim_invocation().unwrap();
            assert!(matches!(
                owner.claim_invocation(),
                Err(Incomplete::Authority)
            ));
            assert_eq!(first.charge_work(3), Ok(()));
            first.fail(Incomplete::InvalidState);
            assert_eq!(first.charge_storage(1), Err(Incomplete::InvalidState));
        }
        {
            let second = owner.claim_invocation().unwrap();
            assert_eq!(second.remaining(), (6, 7));
            assert_eq!(second.charge_storage(8), Err(Incomplete::UncoveredState));
            assert_eq!(second.remaining(), (6, 7));
        }
        assert!(matches!(
            owner.claim_invocation(),
            Err(Incomplete::UncoveredState)
        ));
        let overflow_owner = SharedReplayBudget::new(2, 2).unwrap();
        {
            let claim = overflow_owner.claim_invocation().unwrap();
            assert_eq!(claim.required_charge_overflow(), Incomplete::Work);
            assert_eq!(claim.remaining(), (2, 2));
        }
        assert!(matches!(
            overflow_owner.claim_invocation(),
            Err(Incomplete::Work)
        ));
        let local_work_owner = SharedReplayBudget::new(2, 2).unwrap();
        {
            let claim = local_work_owner.claim_invocation().unwrap();
            claim.fail(Incomplete::Work); // An index invariant, not a failed debit.
            assert_eq!(claim.failure(), Some(Incomplete::Work));
        }
        assert!(local_work_owner.claim_invocation().is_ok());
    }

    #[test]
    fn constructor_storage_shortage_is_owner_sticky() {
        use super::super::super::machine::conformance::Incomplete;
        let owner = SharedReplayBudget::new(10, 1).unwrap();
        {
            let claim = owner.claim_invocation().unwrap();
            assert!(matches!(
                SlotReplay::with_shared(&claim),
                Err(Incomplete::UncoveredState)
            ));
            assert_eq!(claim.remaining(), (10, 1));
        }
        assert!(matches!(
            owner.claim_invocation(),
            Err(Incomplete::UncoveredState)
        ));
        for occurrence in [false, true] {
            let owner = SharedReplayBudget::new(10, 1).unwrap();
            {
                let claim = owner.claim_invocation().unwrap();
                if occurrence {
                    assert!(matches!(
                        OccurrenceReplay::with_shared(&claim),
                        Err(Incomplete::UncoveredState)
                    ));
                } else {
                    assert!(matches!(
                        WorkReplay::with_shared(&claim),
                        Err(Incomplete::UncoveredState)
                    ));
                }
                assert_eq!(claim.remaining(), (10, 1));
            }
            assert!(matches!(
                owner.claim_invocation(),
                Err(Incomplete::UncoveredState)
            ));
        }
    }

    #[test]
    fn terminal_entry_identity_is_distinct_from_caller_origin() {
        // Synthetic scalar guard only. The real terminal check derives these
        // identities from the actual carrier-bound current work and origin.
        let callee_entry = (5, 0, 7);
        assert!(terminal_identity_fields_match(
            callee_entry,
            callee_entry,
            (5, 0, 2),
            2
        ));
        assert!(!terminal_identity_fields_match(
            callee_entry,
            callee_entry,
            (6, 0, 2),
            2
        )); // caller function
        assert!(!terminal_identity_fields_match(
            (5, 1, 7),
            callee_entry,
            (5, 1, 2),
            2
        )); // wrong static block
        assert!(!terminal_identity_fields_match(
            (5, 0, 8),
            callee_entry,
            (5, 0, 2),
            2
        )); // wrong operation
        assert!(!terminal_identity_fields_match(
            callee_entry,
            callee_entry,
            (5, 0, 1),
            2
        )); // declaration origin
    }

    #[test]
    fn fa2_raw_and_trap_pairings_are_disjoint() {
        let raw = SlotShadow {
            role: 3,
            kind: 2,
            nominal: 0xffff_fffd,
            payload0: (-3_i64) as u64,
            ..SlotShadow::default()
        };
        assert!(SlotReplay::valid_value(&raw));
        assert!(!SlotReplay::valid_value(&SlotShadow { kind: 4, ..raw }));
        assert!(!SlotReplay::valid_value(&SlotShadow {
            payload1: u64::MAX,
            ..raw
        }));
        assert!(!SlotReplay::valid_value(&SlotShadow { mask: 1, ..raw }));
        for role in [1, 2, 5, 6, 7, 9] {
            assert!(!SlotReplay::valid_value(&SlotShadow { role, ..raw }));
        }
        let formed = SlotShadow {
            role: 3,
            kind: 2,
            nominal: 0,
            payload0: 11,
            ..SlotShadow::default()
        };
        assert!(SlotReplay::valid_value(&formed));
        assert!(!SlotReplay::valid_value(&SlotShadow { role: 8, ..formed }));
        let trap = SlotShadow {
            role: 8,
            kind: 4,
            nominal: 2,
            payload0: i64::MAX as u64,
            payload1: u64::MAX,
            ..SlotShadow::default()
        };
        assert!(SlotReplay::valid_value(&trap));
        assert!(!SlotReplay::valid_value(&SlotShadow {
            nominal: 0xffff_fffd,
            ..trap
        }));
        assert!(!SlotReplay::valid_value(&SlotShadow { role: 3, ..trap }));
        assert_eq!(signed_trap_value(1002, 0), 1002);
        assert_eq!(
            signed_trap_value(i64::MAX as u64, u64::MAX),
            i128::from(i64::MIN) - 1
        );
    }

    #[test]
    fn storage_arithmetic_handles_zero_combined_and_overflow() {
        assert_eq!(
            prospective_storage(
                904,
                &[CapacityDelta {
                    before: 0,
                    after: 1,
                    unit_bytes: 48
                }]
            ),
            Some(952)
        );
        assert_eq!(prospective_storage(904, &[]), Some(904));
        assert_eq!(
            prospective_storage(
                0,
                &[
                    CapacityDelta {
                        before: 0,
                        after: 1,
                        unit_bytes: 88
                    },
                    CapacityDelta {
                        before: 0,
                        after: 1,
                        unit_bytes: 64
                    }
                ]
            ),
            Some(152)
        );
        assert_eq!(
            prospective_storage(
                u64::MAX,
                &[CapacityDelta {
                    before: 0,
                    after: 1,
                    unit_bytes: 1
                }]
            ),
            None
        );
        assert_eq!(
            prospective_storage(
                0,
                &[CapacityDelta {
                    before: 2,
                    after: 1,
                    unit_bytes: 1
                }]
            ),
            None
        );
    }

    #[test]
    fn duplicate_control_extra_record_is_not_preempted_by_lawful_plan_maximum() {
        use super::super::carrier::{N1EventV1, EVENT_CAPACITY};
        // Framing only: this is not a lawful trace or proof of the later
        // duplicate guard. The deliberately extra control event must get
        // past the physical evidence-capacity check to that named guard.
        let base = N1EventV1 {
            sequence: 0,
            kind: 2,
            function: 6,
            block: 0,
            operation: 0,
            activation: 1,
            subject: 1,
            payload0: 0,
            payload1: 0,
        };
        let rows: Vec<_> = (0..60)
            .map(|sequence| N1EventV1 { sequence, ..base })
            .collect();
        assert!(framing_is_bounded(&rows, EVENT_CAPACITY));
        assert!(!framing_is_bounded(&rows, 59));
    }

    #[test]
    fn framing_checks_sequence_tags_and_bounded_slot_indices() {
        use super::super::carrier::N1EventV1;
        let event = N1EventV1 {
            sequence: 0,
            kind: 7,
            function: 0,
            block: 0,
            operation: 0,
            activation: 1,
            subject: 1 << 16,
            payload0: 0,
            payload1: 0,
        };
        assert!(framing_is_bounded(&[event], 1));
        assert!(!framing_is_bounded(&[event], 0));
        assert!(!framing_is_bounded(
            &[N1EventV1 {
                sequence: 1,
                ..event
            }],
            1
        ));
        assert!(!framing_is_bounded(&[N1EventV1 { kind: 15, ..event }], 1));
        assert!(!framing_is_bounded(
            &[N1EventV1 {
                subject: (1 << 16) | 16,
                ..event
            }],
            1
        ));
        assert!(!framing_is_bounded(
            &[N1EventV1 {
                subject: 0,
                ..event
            }],
            1
        ));
    }

    #[test]
    fn prefix_rejects_duplicate_completion_and_wrong_activation_parent() {
        use super::super::carrier::N1EventV1;
        let event = N1EventV1 {
            sequence: 0,
            kind: 5,
            function: 0,
            block: 0,
            operation: 0,
            activation: 0,
            subject: 1,
            payload0: 0,
            payload1: 0,
        };
        let reached = N1EventV1 {
            sequence: 1,
            kind: 2,
            activation: 1,
            subject: 1,
            ..event
        };
        let done = N1EventV1 {
            sequence: 2,
            kind: 4,
            activation: 1,
            subject: 1,
            ..event
        };
        assert_eq!(check_prefix(&[event, reached, done], 3), Ok(()));
        assert_eq!(
            check_prefix(
                &[
                    event,
                    reached,
                    done,
                    N1EventV1 {
                        sequence: 3,
                        ..done
                    }
                ],
                4
            ),
            Err(PrefixError::WorkCompletion)
        );
        let child = N1EventV1 {
            sequence: 3,
            kind: 5,
            subject: 2,
            activation: 0,
            ..event
        };
        assert_eq!(
            check_prefix(&[event, reached, done, child], 4),
            Err(PrefixError::ActivationNesting)
        );
    }

    #[test]
    fn reserved_activation_rejected_even_with_coherent_terminal_ancestry() {
        use super::super::carrier::N1EventV1;
        let root = N1EventV1 {
            sequence: 0,
            kind: 5,
            function: 0,
            block: 0,
            operation: 0,
            activation: 0,
            subject: 1,
            payload0: 0,
            payload1: 0,
        };
        let nested = N1EventV1 {
            sequence: 1,
            activation: 1,
            subject: u32::MAX,
            ..root
        };
        let nested_leave = N1EventV1 {
            sequence: 2,
            kind: 6,
            activation: 1,
            subject: u32::MAX,
            ..root
        };
        let root_leave = N1EventV1 {
            sequence: 3,
            kind: 6,
            activation: 0,
            subject: 1,
            ..root
        };
        let terminal = N1EventV1 {
            sequence: 4,
            kind: 14,
            ..root
        };
        assert_eq!(
            check_prefix(&[root, nested, nested_leave, root_leave, terminal], 5),
            Err(PrefixError::ActivationIdentity)
        );
        let permitted_nested = N1EventV1 {
            subject: 3,
            ..nested
        };
        let permitted_leave = N1EventV1 {
            subject: 3,
            ..nested_leave
        };
        assert_eq!(
            check_prefix(
                &[
                    root,
                    permitted_nested,
                    permitted_leave,
                    root_leave,
                    terminal
                ],
                5
            ),
            Ok(())
        );
        let reached = N1EventV1 {
            sequence: 0,
            kind: 2,
            subject: u32::MAX,
            ..root
        };
        assert_eq!(check_prefix(&[reached], 1), Ok(()));
        let duplicate = N1EventV1 {
            sequence: 1,
            ..reached
        };
        assert_eq!(
            check_prefix(&[reached, duplicate], 2),
            Err(PrefixError::WorkIdentity)
        );
        assert_eq!(
            check_prefix(
                &[N1EventV1 {
                    subject: 0,
                    ..reached
                }],
                1
            ),
            Err(PrefixError::WorkIdentity)
        );
        assert!(real_work_identity(u32::MAX)); // NONE32 is an operation sentinel, not a work sentinel
        assert!(!real_work_identity(0)); // accepted only by the matched no-work sentinel
        assert!(real_work_identity(3));
    }

    #[test]
    fn cuts_and_stops_require_live_work_not_merely_mutual_agreement() {
        use super::super::carrier::N1EventV1;
        let reached = N1EventV1 {
            sequence: 1,
            kind: 2,
            function: 3,
            block: 4,
            operation: 5,
            activation: 1,
            subject: 9,
            payload0: 0,
            payload1: 0,
        };
        let fuel = N1EventV1 {
            sequence: 0,
            kind: 1,
            subject: 1,
            ..reached
        };
        assert!(fuel_cut_has_live_owner(&fuel, &reached, 1));
        let bad_fuel = N1EventV1 {
            activation: 2,
            ..fuel
        };
        let bad_reached = N1EventV1 {
            activation: 2,
            ..reached
        };
        assert!(!fuel_cut_has_live_owner(&bad_fuel, &bad_reached, 1));
        let row = WorkShadow {
            parent: 8,
            pending: None,
            pending_event: None,
            reached_event: reached,
            entered_activation: None,
            contained_started: false,
            last_child: None,
            operands: [None; 2],
            selected_target: None,
            skipped_child: None,
            completed: false,
        };
        let cut = N1EventV1 {
            sequence: 2,
            kind: 1,
            subject: 4,
            payload0: 904,
            payload1: 952,
            ..reached
        };
        let stop = N1EventV1 {
            sequence: 3,
            kind: 13,
            ..cut
        };
        assert!(work_event_has_live_owner(&cut, &row, 1));
        assert!(work_event_has_live_owner(&stop, &row, 1));
        // The two altered records agree with one another, yet neither owns
        // this occurrence or matches the independently observed stack.
        let bad_cut = N1EventV1 {
            activation: 2,
            ..cut
        };
        let bad_stop = N1EventV1 {
            activation: 2,
            ..stop
        };
        assert_eq!(bad_cut.activation, bad_stop.activation);
        assert!(!work_event_has_live_owner(&bad_cut, &row, 1));
        assert!(!work_event_has_live_owner(&bad_stop, &row, 1));
        let entered = WorkShadow {
            entered_activation: Some(2),
            ..row
        };
        assert!(work_event_has_live_owner(&bad_cut, &entered, 2));
        assert!(!work_event_has_live_owner(&cut, &entered, 2));
    }

    #[test]
    fn slot_move_preserves_destination_and_forbids_source_vacancy() {
        use super::super::carrier::N1EventV1;
        let mut replay = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let mut event = N1EventV1 {
            sequence: 0,
            kind: 7,
            function: 0,
            block: 0,
            operation: 0,
            activation: 1,
            subject: 1 << 16,
            payload0: 1 | (3u64 << 32) | (1u64 << 48),
            payload1: 7,
        };
        assert!(replay.apply(
            &event,
            SlotIntent::Reserve {
                slot: 0,
                owner: 0,
                subject: 7,
                role: 3,
                kind: 2,
                nominal: 0,
                activation: 1,
                generation: 1
            }
        ));
        event.subject = 3 << 16;
        event.payload0 = 11;
        event.payload1 = 0;
        assert!(replay.apply(
            &event,
            SlotIntent::Write {
                slot: 0,
                partial: false,
                mask: 0,
                field_mutation: None
            }
        ));
        event.subject = 1 | (1 << 16);
        event.payload0 = 1 | (6u64 << 32) | (1u64 << 48);
        event.payload1 = 9;
        assert!(replay.apply(
            &event,
            SlotIntent::Reserve {
                slot: 1,
                owner: 1,
                subject: 9,
                role: 6,
                kind: 2,
                nominal: 0,
                activation: 1,
                generation: 1
            }
        ));
        event.kind = 8;
        event.subject = 1 << 16;
        event.payload0 = 1 | (1u64 << 32);
        event.payload1 = 1 | (2u64 << 32);
        let observed = replay
            .apply_observed(
                &event,
                SlotIntent::Transfer {
                    source: 0,
                    destination: 1,
                    move_value: true,
                },
            )
            .unwrap();
        assert_eq!(
            (
                observed.source_before.unwrap().state,
                observed.source_after.unwrap().state
            ),
            (3, 4)
        );
        assert_eq!(
            (
                observed.destination_before.owner,
                observed.destination_after.owner,
                observed.destination_after.subject,
                observed.destination_after.payload0
            ),
            (1, 1, 9, 11)
        );
        assert_eq!(
            (
                replay.slots[1].owner,
                replay.slots[1].subject,
                replay.slots[1].payload0
            ),
            (1, 9, 11)
        );
        event.kind = 7;
        event.subject = 4 << 16;
        event.payload0 = 0;
        event.payload1 = 0;
        assert!(!replay.apply(&event, SlotIntent::Vacate { slot: 0 }));
    }

    #[test]
    fn slot_reserve_rejects_reserved_activation_identity() {
        use super::super::carrier::N1EventV1;
        let mut replay = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let event = N1EventV1 {
            sequence: 0,
            kind: 7,
            function: 0,
            block: 0,
            operation: 0,
            activation: u32::MAX,
            subject: 1 << 16,
            payload0: 1 | (3u64 << 32) | (1u64 << 48),
            payload1: 7,
        };
        assert!(!replay.apply(
            &event,
            SlotIntent::Reserve {
                slot: 0,
                owner: 0,
                subject: 7,
                role: 3,
                kind: 2,
                nominal: 0,
                activation: u32::MAX,
                generation: 1
            }
        ));
    }

    #[test]
    fn slot_generation_follows_semantic_identity_across_physical_rows() {
        use super::super::carrier::N1EventV1;
        fn setup() -> (SlotReplay<'static>, N1EventV1) {
            let mut replay = SlotReplay::new(1_048_576, 20_000_000).unwrap();
            let mut event = N1EventV1 {
                sequence: 0,
                kind: 7,
                function: 0,
                block: 0,
                operation: 0,
                activation: 1,
                subject: 1 << 16,
                payload0: 1 | (3u64 << 32) | (1u64 << 48),
                payload1: 7,
            };
            assert!(replay.apply(
                &event,
                SlotIntent::Reserve {
                    slot: 0,
                    owner: 0,
                    subject: 7,
                    role: 3,
                    kind: 2,
                    nominal: 0,
                    activation: 1,
                    generation: 1
                }
            ));
            event.subject = 3 << 16;
            event.payload0 = 11;
            event.payload1 = 0;
            assert!(replay.apply(
                &event,
                SlotIntent::Write {
                    slot: 0,
                    partial: false,
                    mask: 0,
                    field_mutation: None
                }
            ));
            (replay, event)
        }
        let reserve = |slot, generation| SlotIntent::Reserve {
            slot,
            owner: 0,
            subject: 7,
            role: 3,
            kind: 2,
            nominal: 0,
            activation: 1,
            generation,
        };
        let (mut replay, mut event) = setup();
        event.subject = 1 | (1 << 16);
        event.payload0 = 2 | (3u64 << 32) | (1u64 << 48);
        event.payload1 = 7;
        assert!(!replay.apply(&event, reserve(1, 2))); // old generation still live
        event.subject = 4 << 16;
        event.payload0 = 0;
        event.payload1 = 0;
        assert!(!replay.apply(&event, SlotIntent::Vacate { slot: 0 })); // failure is sticky

        let (mut replay, mut event) = setup();
        event.subject = 4 << 16;
        event.payload0 = 0;
        event.payload1 = 0;
        assert!(replay.apply(&event, SlotIntent::Vacate { slot: 0 }));
        event.subject = 1 | (1 << 16);
        event.payload0 = 1 | (3u64 << 32) | (1u64 << 48);
        event.payload1 = 7;
        assert!(!replay.apply(&event, reserve(1, 1))); // cannot repeat generation

        let (mut replay, mut event) = setup();
        event.subject = 4 << 16;
        event.payload0 = 0;
        event.payload1 = 0;
        assert!(replay.apply(&event, SlotIntent::Vacate { slot: 0 }));
        event.subject = 1 | (1 << 16);
        event.payload0 = 2 | (3u64 << 32) | (1u64 << 48);
        event.payload1 = 7;
        assert!(replay.apply(&event, reserve(1, 2)));
        // A later generation in a different row does not undo the first
        // row's replay-authenticated terminal VACANT history. This component
        // control does not claim that a sealed canonical plan uses that map.
        assert!(replay.free_for_hold(0).is_some());
    }

    #[test]
    fn generation_index_orders_complete_semantic_keys() {
        use super::super::carrier::N1EventV1;
        let mut replay = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let mut event = N1EventV1 {
            sequence: 0,
            kind: 7,
            function: 0,
            block: 0,
            operation: 0,
            activation: 1,
            subject: 1 << 16,
            payload0: 1 | (3u64 << 32) | (1u64 << 48),
            payload1: 9,
        };
        assert!(replay.apply(
            &event,
            SlotIntent::Reserve {
                slot: 0,
                owner: 0,
                subject: 9,
                role: 3,
                kind: 2,
                nominal: 0,
                activation: 1,
                generation: 1
            }
        ));
        event.subject = 1 | (1 << 16);
        event.payload1 = 7;
        assert!(replay.apply(
            &event,
            SlotIntent::Reserve {
                slot: 1,
                owner: 0,
                subject: 7,
                role: 3,
                kind: 2,
                nominal: 0,
                activation: 1,
                generation: 1
            }
        ));
        assert_eq!(
            replay
                .generations
                .iter()
                .map(|row| row.1)
                .collect::<Vec<_>>(),
            [7, 9]
        );
    }

    #[test]
    fn generation_ledger_rejects_insufficient_observation_storage() {
        assert!(matches!(
            SlotReplay::new(0, 20_000_000),
            Err(super::super::super::machine::conformance::Incomplete::UncoveredState)
        ));
        let mut replay = SlotReplay::new(1_048_576, 1).unwrap();
        let event = super::super::carrier::N1EventV1 {
            sequence: 0,
            kind: 7,
            function: 0,
            block: 0,
            operation: 0,
            activation: 1,
            subject: 1 << 16,
            payload0: 1 | (3u64 << 32) | (1u64 << 48),
            payload1: 7,
        };
        assert!(!replay.apply(
            &event,
            SlotIntent::Reserve {
                slot: 0,
                owner: 0,
                subject: 7,
                role: 3,
                kind: 2,
                nominal: 0,
                activation: 1,
                generation: 1
            }
        ));
        assert_eq!(
            replay.incomplete(),
            Some(super::super::super::machine::conformance::Incomplete::Work)
        );
        assert_eq!(replay.used, 0);
    }

    #[test]
    fn failed_fuel_keeps_selected_work_reached_and_exact_ancestor_chain() {
        use super::super::carrier::N1EventV1;
        fn reach(
            r: &mut WorkReplay,
            work: u32,
            parent: u32,
            operation: u32,
            ordinal: u16,
            arity: u16,
            continuation: u32,
            producer: u32,
        ) -> bool {
            let event = N1EventV1 {
                sequence: 0,
                kind: 2,
                function: 0,
                block: 0,
                operation,
                activation: 1,
                subject: work,
                payload0: u64::from(parent) | (u64::from(ordinal) << 32) | (u64::from(arity) << 48),
                payload1: u64::from(continuation) | (u64::from(producer) << 32),
            };
            r.apply(
                &event,
                WorkIntent::Reached {
                    work,
                    parent,
                    operand: ordinal,
                    arity,
                    continuation,
                    producer,
                },
            )
        }
        fn suspend(r: &mut WorkReplay, work: u32, operation: u32, next: u32, target: u32) -> bool {
            let event = N1EventV1 {
                sequence: 0,
                kind: 3,
                function: 0,
                block: 0,
                operation,
                activation: 1,
                subject: work,
                payload0: u64::from(next) | (u64::from(target) << 32),
                payload1: u64::from(operation) | (1u64 << 32),
            };
            r.apply(
                &event,
                WorkIntent::Suspend {
                    work,
                    next_work: next,
                    next_operation: target,
                    continuation: operation,
                    reason: 1,
                },
            )
        }
        let mut replay = WorkReplay::new(
            std::mem::size_of::<(u32, WorkShadow)>() * super::super::carrier::EVENT_CAPACITY
                + 2 * std::mem::size_of::<[u32; super::super::carrier::EVENT_CAPACITY]>(),
            20_000_000,
        )
        .unwrap();
        assert!(reach(
            &mut replay,
            10,
            0,
            100,
            u16::MAX,
            0,
            u32::MAX,
            u32::MAX
        ));
        // The initial body is contained work; no artificial suspension exists.
        assert!(reach(&mut replay, 20, 10, 101, u16::MAX, 0, 100, 100));
        assert!(suspend(&mut replay, 20, 101, 30, 102));
        assert!(reach(&mut replay, 30, 20, 102, 0, 1, 101, 101));
        assert!(suspend(&mut replay, 30, 102, 40, 103));
        // Fuel may fail after selection; its reached evidence must remain.
        assert!(reach(&mut replay, 40, 30, 103, 0, 2, 102, 102));
        let leave = N1EventV1 {
            sequence: 0,
            kind: 6,
            function: 0,
            block: 0,
            operation: 103,
            activation: 0,
            subject: 1,
            payload0: 103 | (102u64 << 32),
            payload1: u64::from(u32::MAX) | (3u64 << 32),
        };
        assert!(replay.reached_terminal_leaves_match(40, 103, 3, &[leave]));
        assert!(!replay.reached_terminal_leaves_match(40, 103, 2, &[leave]));
        assert!(!replay.reached_terminal_leaves_match(30, 103, 3, &[leave]));
    }

    #[test]
    fn returned_work_census_rejects_unfinished_or_misidentified_rows() {
        use super::super::carrier::N1EventV1;
        let mut replay = WorkReplay::new(
            std::mem::size_of::<(u32, WorkShadow)>() * super::super::carrier::EVENT_CAPACITY
                + 2 * std::mem::size_of::<[u32; super::super::carrier::EVENT_CAPACITY]>(),
            20_000_000,
        )
        .unwrap();
        let reached = N1EventV1 {
            sequence: 1,
            kind: 2,
            function: 2,
            block: 0,
            operation: 10,
            activation: 0,
            subject: 1,
            payload0: u64::from(u16::MAX) << 32,
            payload1: u64::MAX,
        };
        let root = WorkShadow {
            parent: 0,
            pending: None,
            pending_event: None,
            reached_event: reached,
            entered_activation: Some(1),
            contained_started: true,
            last_child: None,
            operands: [None; 2],
            selected_target: None,
            skipped_child: None,
            completed: true,
        };
        let child = WorkShadow {
            parent: 1,
            reached_event: N1EventV1 {
                operation: 11,
                subject: 2,
                ..reached
            },
            ..root
        };
        assert!(replay.work.insert(1, root));
        assert!(replay.work.insert(2, child));
        assert!(replay.normal_completion_census(2, 10));
        assert!(!replay.normal_completion_census(3, 10));
        assert!(!replay.normal_completion_census(2, 11));
        replay.work.get_mut(&2).unwrap().completed = false;
        assert!(!replay.normal_completion_census(2, 10));
        replay.work.get_mut(&2).unwrap().completed = true;
        replay.work.get_mut(&1).unwrap().pending = Some(2);
        assert!(!replay.normal_completion_census(2, 10));
        replay.work.get_mut(&1).unwrap().pending = None;
        replay.work.get_mut(&2).unwrap().parent = 0;
        assert!(!replay.normal_completion_census(2, 10));
        replay.work.get_mut(&2).unwrap().parent = 1;
        replay.current_work = Some(2);
        assert!(!replay.normal_completion_census(2, 10));
        replay.current_work = None;
        assert!(replay.normal_completion_census(2, 10));
    }

    #[test]
    fn pre_root_entry_stop_has_no_fabricated_activation_leaf() {
        use super::super::carrier::N1EventV1;
        let mut replay = WorkReplay::new(
            std::mem::size_of::<(u32, WorkShadow)>() * super::super::carrier::EVENT_CAPACITY
                + 2 * std::mem::size_of::<[u32; super::super::carrier::EVENT_CAPACITY]>(),
            20_000_000,
        )
        .unwrap();
        let reached = N1EventV1 {
            sequence: 1,
            kind: 2,
            function: 0,
            block: 0,
            operation: 0,
            activation: 0,
            subject: 1,
            payload0: u64::from(u16::MAX) << 32,
            payload1: u64::MAX,
        };
        assert!(replay.apply(
            &reached,
            WorkIntent::Reached {
                work: 1,
                parent: 0,
                operand: u16::MAX,
                arity: 0,
                continuation: u32::MAX,
                producer: u32::MAX
            }
        ));
        assert!(replay.reached_terminal_leaves_match(1, 0, 3, &[]));
        let invented = N1EventV1 {
            sequence: 2,
            kind: 6,
            function: 0,
            block: 0,
            operation: 0,
            activation: 0,
            subject: 1,
            payload0: u64::from(u32::MAX) << 32,
            payload1: u64::from(u32::MAX) | (3u64 << 32),
        };
        assert!(!replay.reached_terminal_leaves_match(1, 0, 3, &[invented]));
    }

    #[test]
    fn record_masks_preserve_prior_field_and_require_both_fields() {
        use super::super::carrier::N1EventV1;
        let mut replay = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let mut event = N1EventV1 {
            sequence: 0,
            kind: 7,
            function: 0,
            block: 0,
            operation: 0,
            activation: 1,
            subject: 1 << 16,
            payload0: 1 | (4u64 << 32) | (1u64 << 48),
            payload1: 7 | (0x8000_0000u64 << 32),
        };
        assert!(replay.apply(
            &event,
            SlotIntent::Reserve {
                slot: 0,
                owner: 0,
                subject: 7,
                role: 4,
                kind: 3,
                nominal: 0x8000_0000,
                activation: 1,
                generation: 1
            }
        ));
        event.subject = 2 << 16;
        event.payload0 = 0;
        event.payload1 = 64;
        assert!(replay.apply(
            &event,
            SlotIntent::Write {
                slot: 0,
                partial: true,
                mask: 2,
                field_mutation: None
            }
        ));
        event.payload0 = 10;
        event.payload1 = 64;
        assert!(replay.apply(
            &event,
            SlotIntent::Write {
                slot: 0,
                partial: true,
                mask: 3,
                field_mutation: None
            }
        ));
        event.subject = 3 << 16;
        assert!(replay.apply(
            &event,
            SlotIntent::Write {
                slot: 0,
                partial: false,
                mask: 3,
                field_mutation: None
            }
        ));
        assert_eq!(
            (
                replay.slots[0].mask,
                replay.slots[0].payload0,
                replay.slots[0].payload1
            ),
            (3, 10, 64)
        );
    }

    #[test]
    fn vacancy_zeroes_slot_payload_and_cannot_supply_value_bits() {
        use super::super::{carrier::N1EventV1, plan::EventOperand};
        let mut replay = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let mut event = N1EventV1 {
            sequence: 0,
            kind: 7,
            function: 0,
            block: 0,
            operation: 7,
            activation: 2,
            subject: 1 | (1 << 16),
            payload0: 1 | (3u64 << 32) | (1u64 << 48),
            payload1: 7 | (1u64 << 32),
        };
        assert!(replay.apply(
            &event,
            SlotIntent::Reserve {
                slot: 1,
                owner: 0,
                subject: 7,
                role: 3,
                kind: 2,
                nominal: 1,
                activation: 2,
                generation: 1
            }
        ));
        event.sequence = 1;
        event.subject = 1 | (3 << 16);
        event.payload0 = 64;
        event.payload1 = 0;
        assert!(replay.apply(
            &event,
            SlotIntent::Write {
                slot: 1,
                partial: false,
                mask: 0,
                field_mutation: None
            }
        ));
        event.sequence = 2;
        event.subject = 1 | (4 << 16);
        event.payload0 = 0;
        assert!(replay.apply(&event, SlotIntent::Vacate { slot: 1 }));
        let row = replay.observation(1).unwrap();
        assert_eq!((row.state, row.payload0, row.payload1), (5, 0, 0));
        assert_eq!(
            (
                row.owner,
                row.subject,
                row.role,
                row.nominal,
                row.activation,
                row.generation
            ),
            (0, 7, 3, 1, 2, 1)
        );
        assert_eq!(
            evaluate_operand(
                &EventOperand::ValueBits { slot: 1, half: 0 },
                &OperandContext::default(),
                &replay,
                0
            ),
            None
        );
        assert!(!replay.apply(&event, SlotIntent::Vacate { slot: 1 }));
    }

    #[test]
    fn assignment_requires_actual_rhs_and_adjacent_owner_vacancy() {
        use super::super::{carrier::N1EventV1, plan::SlotAction};
        assert!(assignment_requires_ordered_path(
            true,
            Some(SlotAction::InPlaceMutation)
        ));
        assert!(assignment_requires_ordered_path(
            true,
            Some(SlotAction::Vacate)
        ));
        assert!(!assignment_requires_ordered_path(
            false,
            Some(SlotAction::Vacate)
        ));
        assert!(!assignment_requires_ordered_path(
            true,
            Some(SlotAction::Available)
        ));
        let rhs = SlotObservation {
            owner: 0,
            subject: 7,
            role: 3,
            state: 3,
            kind: 2,
            mask: 0,
            nominal: 0,
            activation: 2,
            generation: 4,
            payload0: 11,
            payload1: 0,
        };
        let child = ObservedChild {
            operation: 7,
            ordinal: 0,
            value: rhs,
        };
        let owner = SlotObservation {
            owner: 0,
            subject: 5,
            role: 2,
            state: 3,
            kind: 3,
            mask: 3,
            nominal: 0x8000_0000,
            activation: 2,
            generation: 1,
            payload0: 10,
            payload1: 64,
        };
        let write = N1EventV1 {
            sequence: 4,
            kind: 7,
            function: 0,
            block: 0,
            operation: 9,
            activation: 2,
            subject: 2 | (3 << 16),
            payload0: 11,
            payload1: 64,
        };
        let vacancy = N1EventV1 {
            sequence: 5,
            subject: 1 | (4 << 16),
            payload0: 0,
            payload1: 0,
            ..write
        };
        let check = |s, o, w: &N1EventV1, v: &N1EventV1| {
            assignment_pair_matches(1, 2, 5, 9, child, s, o, w, v)
        };
        assert!(check(rhs, owner, &write, &vacancy));
        assert!(!assignment_pair_matches(
            1, 1, 5, 9, child, rhs, owner, &write, &vacancy
        ));
        assert!(!check(
            SlotObservation { state: 5, ..rhs },
            owner,
            &write,
            &vacancy
        ));
        assert!(!check(
            SlotObservation {
                generation: 5,
                ..rhs
            },
            owner,
            &write,
            &vacancy
        ));
        assert!(!check(
            SlotObservation { nominal: 1, ..rhs },
            owner,
            &write,
            &vacancy
        ));
        assert!(!check(
            rhs,
            SlotObservation {
                subject: 6,
                ..owner
            },
            &write,
            &vacancy
        ));
        assert!(!check(
            rhs,
            SlotObservation {
                activation: 3,
                ..owner
            },
            &write,
            &vacancy
        ));
        assert!(!check(
            rhs,
            SlotObservation { state: 2, ..owner },
            &write,
            &vacancy
        ));
        assert!(!check(
            rhs,
            owner,
            &N1EventV1 {
                payload0: 10,
                ..write
            },
            &vacancy
        ));
        assert!(!check(
            rhs,
            owner,
            &N1EventV1 {
                payload1: 63,
                ..write
            },
            &vacancy
        ));
        assert!(!check(
            rhs,
            owner,
            &write,
            &N1EventV1 {
                subject: 3 | (4 << 16),
                ..vacancy
            }
        ));
        assert!(!check(
            rhs,
            owner,
            &write,
            &N1EventV1 {
                operation: 8,
                ..vacancy
            }
        ));
        let intervening = N1EventV1 {
            sequence: 5,
            subject: 3 | (1 << 16),
            ..write
        };
        let delayed = N1EventV1 {
            sequence: 6,
            ..vacancy
        };
        assert!(!fa6_is_next_slot_transition(
            &[write, intervening, delayed],
            0,
            2
        ));
    }

    #[test]
    fn fa6_record_pair_requires_live_source_and_exact_matching_vacancy() {
        use super::super::carrier::N1EventV1;
        use super::super::plan::SlotAction;
        assert!(fa6_slot_requires_ordered_path(
            true,
            Some(SlotAction::Partial)
        ));
        assert!(fa6_slot_requires_ordered_path(
            true,
            Some(SlotAction::Vacate)
        ));
        assert!(!fa6_slot_requires_ordered_path(
            false,
            Some(SlotAction::Vacate)
        ));
        assert!(!fa6_slot_requires_ordered_path(
            true,
            Some(SlotAction::Available)
        ));
        let source = SlotObservation {
            owner: 0,
            subject: 7,
            role: 3,
            state: 3,
            kind: 2,
            mask: 0,
            nominal: 1,
            activation: 2,
            generation: 4,
            payload0: 64,
            payload1: 0,
        };
        let child = ObservedChild {
            operation: 7,
            ordinal: 0,
            value: source,
        };
        let builder = SlotObservation {
            owner: 0,
            subject: 9,
            role: 4,
            state: 1,
            kind: 3,
            mask: 0,
            nominal: 0x8000_0000,
            activation: 2,
            generation: 1,
            payload0: 0,
            payload1: 0,
        };
        let partial = N1EventV1 {
            sequence: 4,
            kind: 7,
            function: 0,
            block: 0,
            operation: 9,
            activation: 2,
            subject: 2 | (2 << 16),
            payload0: 0,
            payload1: 64,
        };
        let vacancy = N1EventV1 {
            sequence: 5,
            subject: 1 | (4 << 16),
            payload0: 0,
            payload1: 0,
            ..partial
        };
        let check = |s, b, p: &N1EventV1, v: &N1EventV1| {
            fa6_record_pair_matches(0, 1, 1, 2, child, s, b, p, v)
        };
        assert!(check(source, builder, &partial, &vacancy));
        assert!(!check(
            SlotObservation { state: 5, ..source },
            builder,
            &partial,
            &vacancy
        ));
        assert!(!check(
            SlotObservation {
                generation: 5,
                ..source
            },
            builder,
            &partial,
            &vacancy
        ));
        assert!(!check(
            SlotObservation {
                subject: 8,
                ..source
            },
            builder,
            &partial,
            &vacancy
        ));
        assert!(!check(
            SlotObservation {
                nominal: 0,
                ..source
            },
            builder,
            &partial,
            &vacancy
        ));
        assert!(!check(
            SlotObservation {
                activation: 3,
                ..source
            },
            builder,
            &partial,
            &vacancy
        ));
        assert!(!check(
            source,
            SlotObservation {
                state: 2,
                mask: 1,
                ..builder
            },
            &partial,
            &vacancy
        ));
        assert!(!check(
            source,
            builder,
            &N1EventV1 {
                payload1: 63,
                ..partial
            },
            &vacancy
        ));
        assert!(!check(
            source,
            builder,
            &partial,
            &N1EventV1 {
                subject: 3 | (4 << 16),
                ..vacancy
            }
        ));
        assert!(!check(
            source,
            builder,
            &partial,
            &N1EventV1 {
                sequence: 3,
                ..vacancy
            }
        ));
        assert!(!check(
            source,
            builder,
            &partial,
            &N1EventV1 { kind: 8, ..vacancy }
        ));
        assert!(!fa6_record_pair_matches(
            0, 0, 1, 2, child, source, builder, &partial, &vacancy
        ));
        // The lookahead finds the next actual slot transition, rather than
        // skipping an intervening write or a fabricated field transfer.
        let intervening = N1EventV1 {
            sequence: 5,
            subject: 3 | (1 << 16),
            ..partial
        };
        let delayed = N1EventV1 {
            sequence: 6,
            ..vacancy
        };
        let trace = [partial, intervening, delayed];
        let (index, actual_next) = fa6_next_slot_transition(&trace, 0).unwrap();
        assert_eq!(index, 1);
        assert!(!check(source, builder, &partial, actual_next));
        assert!(!fa6_is_next_slot_transition(&trace, 0, 2));
        let duplicate = N1EventV1 {
            sequence: 6,
            ..vacancy
        };
        let duplicated_trace = [partial, vacancy, duplicate];
        assert!(fa6_is_next_slot_transition(&duplicated_trace, 0, 1));
        assert!(!fa6_is_next_slot_transition(&duplicated_trace, 0, 2));
        assert!(fa6_next_slot_transition(&[partial], 0).is_none());
        assert!(!check(
            SlotObservation { state: 5, ..source },
            builder,
            &partial,
            &vacancy
        ));
        let copied = SlotObservation {
            state: 2,
            mask: 2,
            payload1: 64,
            ..builder
        };
        assert!(fa6_vacancy_matches(
            0, 1, 1, 2, child, source, copied, &partial, &vacancy
        ));
        assert!(!fa6_vacancy_matches(
            0,
            1,
            1,
            2,
            child,
            SlotObservation {
                generation: 5,
                ..source
            },
            copied,
            &partial,
            &vacancy
        ));
        assert!(!fa6_vacancy_matches(
            0,
            1,
            1,
            2,
            child,
            source,
            copied,
            &intervening,
            &vacancy
        ));
        assert!(!fa6_vacancy_matches(
            0,
            1,
            1,
            2,
            child,
            source,
            copied,
            &partial,
            &N1EventV1 {
                subject: 3 | (4 << 16),
                ..vacancy
            }
        ));

        let next_source = SlotObservation {
            subject: 8,
            nominal: 0,
            generation: 2,
            payload0: 10,
            ..source
        };
        let next_child = ObservedChild {
            operation: 8,
            ordinal: 1,
            value: next_source,
        };
        let next_builder = SlotObservation {
            state: 2,
            mask: 2,
            payload1: 64,
            ..builder
        };
        let second = N1EventV1 {
            sequence: 6,
            payload0: 10,
            payload1: 64,
            ..partial
        };
        let second_vacancy = N1EventV1 {
            sequence: 7,
            subject: 3 | (4 << 16),
            ..vacancy
        };
        assert!(fa6_record_pair_matches(
            1,
            0,
            3,
            2,
            next_child,
            next_source,
            next_builder,
            &second,
            &second_vacancy
        ));
        assert!(!fa6_record_pair_matches(
            1,
            0,
            3,
            2,
            next_child,
            next_source,
            next_builder,
            &N1EventV1 {
                payload1: 0,
                ..second
            },
            &second_vacancy
        ));
        assert!(!fa6_record_pair_matches(
            1,
            0,
            3,
            2,
            child,
            source,
            next_builder,
            &second,
            &second_vacancy
        ));
        assert!(!fa6_record_pair_matches(
            1,
            0,
            3,
            2,
            next_child,
            SlotObservation {
                state: 5,
                ..next_source
            },
            next_builder,
            &second,
            &second_vacancy
        ));
        assert!(!fa6_record_pair_matches(
            1,
            0,
            3,
            2,
            next_child,
            next_source,
            SlotObservation {
                mask: 3,
                ..next_builder
            },
            &second,
            &second_vacancy
        ));
        let next_copied = SlotObservation {
            mask: 3,
            payload0: 10,
            ..next_builder
        };
        assert!(fa6_vacancy_matches(
            1,
            0,
            3,
            2,
            next_child,
            next_source,
            next_copied,
            &second,
            &second_vacancy
        ));
        assert!(!fa6_vacancy_matches(
            1,
            0,
            3,
            2,
            next_child,
            next_source,
            next_copied,
            &second,
            &N1EventV1 {
                sequence: 5,
                ..second_vacancy
            }
        ));
    }

    #[test]
    fn replay_ledgers_enforce_storage_and_work_without_partial_mutation() {
        use super::super::super::machine::conformance::Incomplete;
        use super::super::carrier::N1EventV1;
        assert!(matches!(
            WorkReplay::new(0, 100),
            Err(Incomplete::UncoveredState)
        ));
        assert!(matches!(
            OccurrenceReplay::new(0, 100),
            Err(Incomplete::UncoveredState)
        ));
        let mut replay = WorkReplay::new(
            std::mem::size_of::<(u32, WorkShadow)>() * super::super::carrier::EVENT_CAPACITY
                + 2 * std::mem::size_of::<[u32; super::super::carrier::EVENT_CAPACITY]>(),
            64,
        )
        .unwrap();
        let event = N1EventV1 {
            sequence: 0,
            kind: 2,
            function: 0,
            block: 0,
            operation: 0,
            activation: 1,
            subject: 1,
            payload0: 0,
            payload1: 0,
        };
        assert!(!replay.apply(
            &event,
            WorkIntent::Reached {
                work: 1,
                parent: 0,
                operand: 0,
                arity: 0,
                continuation: 0,
                producer: 0
            }
        ));
        assert_eq!(replay.incomplete(), Some(Incomplete::Work));
        assert!(replay.work.is_empty());
        assert_eq!(replay.open_count, 0);
        assert!(!replay.only_ancestor_chain_open(1));

        let mut map = BoundedMap::new(1_048_576, 0).unwrap().0;
        assert!(map.insert(3, 30u32));
        assert!(map.insert(1, 10u32));
        assert!(!map.insert(3, 31u32));
        assert_eq!(map.get(&3), Some(&30));
        assert!(map.remove(&1));
        assert!(!map.remove(&1));
        assert_eq!(map.get(&3), Some(&30));
    }

    #[test]
    fn work_transition_discriminates_fresh_successor_and_duplicate_completion() {
        use super::super::carrier::N1EventV1;
        let mut replay = WorkReplay::new(
            std::mem::size_of::<(u32, WorkShadow)>() * super::super::carrier::EVENT_CAPACITY
                + 2 * std::mem::size_of::<[u32; super::super::carrier::EVENT_CAPACITY]>(),
            20_000_000,
        )
        .unwrap();
        let mut event = N1EventV1 {
            sequence: 0,
            kind: 2,
            function: 0,
            block: 0,
            operation: 10,
            activation: 1,
            subject: 1,
            payload0: u64::from(u16::MAX) << 32,
            payload1: u64::MAX,
        };
        assert!(replay.apply(
            &event,
            WorkIntent::Reached {
                work: 1,
                parent: 0,
                operand: u16::MAX,
                arity: 0,
                continuation: u32::MAX,
                producer: u32::MAX
            }
        ));
        event.operation = 11;
        event.subject = 2;
        event.payload0 = 1 | (u64::from(u16::MAX) << 32);
        event.payload1 = 10 | (10u64 << 32);
        assert!(replay.apply(
            &event,
            WorkIntent::Reached {
                work: 2,
                parent: 1,
                operand: u16::MAX,
                arity: 0,
                continuation: 10,
                producer: 10
            }
        ));
        event.kind = 4;
        event.payload0 = 3 | (u64::from(u32::MAX) << 32);
        event.payload1 = 5 | (12u64 << 32);
        let completed = WorkIntent::Complete {
            work: 2,
            disposition: 3,
            result_slot: u32::MAX,
            next_work: 5,
            next_operation: 12,
        };
        assert!(replay.apply(&event, completed));
        assert!(!replay.apply(&event, completed));
        event.kind = 2;
        event.subject = 5;
        event.operation = 12;
        event.payload0 = 1 | (u64::from(u16::MAX) << 32);
        event.payload1 = 10 | (11u64 << 32);
        assert!(!replay.apply(
            &event,
            WorkIntent::Reached {
                work: 5,
                parent: 1,
                operand: u16::MAX,
                arity: 0,
                continuation: 10,
                producer: 10
            }
        ));
        assert!(replay.apply(
            &event,
            WorkIntent::Reached {
                work: 5,
                parent: 1,
                operand: u16::MAX,
                arity: 0,
                continuation: 10,
                producer: 11
            }
        ));
        event.kind = 4;
        event.payload0 = 3 | (u64::from(u32::MAX) << 32);
        event.payload1 = 1 | (10u64 << 32);
        assert!(replay.apply(
            &event,
            WorkIntent::Complete {
                work: 5,
                disposition: 3,
                result_slot: u32::MAX,
                next_work: 1,
                next_operation: 10
            }
        ));
        event.subject = 1;
        event.operation = 10;
        event.payload1 = u64::from(u32::MAX) << 32;
        assert!(replay.apply(
            &event,
            WorkIntent::Complete {
                work: 1,
                disposition: 3,
                result_slot: u32::MAX,
                next_work: 0,
                next_operation: u32::MAX
            }
        ));
    }

    #[test]
    fn fa5_completion_ancestry_component_rejects_structural_mutations() {
        use super::super::carrier::N1EventV1;
        // This deliberately small work table exercises a component boundary;
        // it is not an original-MIR nominal trace or execution evidence.
        fn start() -> WorkReplay<'static> {
            let mut r = WorkReplay::new(
                std::mem::size_of::<(u32, WorkShadow)>() * super::super::carrier::EVENT_CAPACITY
                    + 2 * std::mem::size_of::<[u32; super::super::carrier::EVENT_CAPACITY]>(),
                20_000_000,
            )
            .unwrap();
            let root = N1EventV1 {
                sequence: 0,
                kind: 2,
                function: 0,
                block: 0,
                operation: 10,
                activation: 1,
                subject: 1,
                payload0: u64::from(u16::MAX) << 32,
                payload1: u64::MAX,
            };
            assert!(r.apply(
                &root,
                WorkIntent::Reached {
                    work: 1,
                    parent: 0,
                    operand: u16::MAX,
                    arity: 0,
                    continuation: u32::MAX,
                    producer: u32::MAX
                }
            ));
            let parent = N1EventV1 {
                operation: 11,
                subject: 2,
                payload0: 1 | (u64::from(u16::MAX) << 32),
                payload1: 10 | (10u64 << 32),
                ..root
            };
            assert!(r.apply(
                &parent,
                WorkIntent::Reached {
                    work: 2,
                    parent: 1,
                    operand: u16::MAX,
                    arity: 0,
                    continuation: 10,
                    producer: 10
                }
            ));
            let suspend = N1EventV1 {
                kind: 3,
                payload0: 3 | (12u64 << 32),
                payload1: 11 | (1u64 << 32),
                ..parent
            };
            assert!(r.apply(
                &suspend,
                WorkIntent::Suspend {
                    work: 2,
                    next_work: 3,
                    next_operation: 12,
                    continuation: 11,
                    reason: 1
                }
            ));
            let child = N1EventV1 {
                operation: 12,
                subject: 3,
                payload0: 2 | (2u64 << 48),
                payload1: 11 | (11u64 << 32),
                ..root
            };
            assert!(r.apply(
                &child,
                WorkIntent::Reached {
                    work: 3,
                    parent: 2,
                    operand: 0,
                    arity: 2,
                    continuation: 11,
                    producer: 11
                }
            ));
            r
        }
        fn completion(work: u32, operation: u32, next_work: u32, next_operation: u32) -> N1EventV1 {
            N1EventV1 {
                sequence: 0,
                kind: 4,
                function: 0,
                block: 0,
                operation,
                activation: 1,
                subject: work,
                payload0: 1 | (7u64 << 32),
                payload1: u64::from(next_work) | (u64::from(next_operation) << 32),
            }
        }
        let done = completion(3, 12, 2, 11);
        let done_intent = WorkIntent::Complete {
            work: 3,
            disposition: 1,
            result_slot: 7,
            next_work: 2,
            next_operation: 11,
        };
        let suspend = N1EventV1 {
            sequence: 0,
            kind: 3,
            function: 0,
            block: 0,
            operation: 11,
            activation: 1,
            subject: 2,
            payload0: 4 | (13u64 << 32),
            payload1: 11 | (1u64 << 32),
        };
        let suspend_intent = WorkIntent::Suspend {
            work: 2,
            next_work: 4,
            next_operation: 13,
            continuation: 11,
            reason: 1,
        };

        // A missing lawful completion cannot be skipped; a count-preserving
        // swap for the still-suspended parent also fails at local work replay.
        let mut missing = start();
        assert!(!missing.apply(&suspend, suspend_intent));
        let mut swapped = start();
        assert!(!swapped.apply(
            &completion(2, 11, 1, 10),
            WorkIntent::Complete {
                work: 2,
                disposition: 1,
                result_slot: 7,
                next_work: 1,
                next_operation: 10
            }
        ));
        let mut redirected = start();
        assert!(!redirected.apply(
            &completion(3, 12, 2, 10),
            WorkIntent::Complete {
                work: 3,
                disposition: 1,
                result_slot: 7,
                next_work: 2,
                next_operation: 10
            }
        ));

        let mut valid = start();
        assert!(valid.apply(&done, done_intent));
        assert!(valid.apply(&suspend, suspend_intent));
        let stopped = N1EventV1 {
            sequence: 0,
            kind: 2,
            function: 0,
            block: 0,
            operation: 13,
            activation: 1,
            subject: 4,
            payload0: 2 | (1u64 << 32) | (2u64 << 48),
            payload1: 11 | (11u64 << 32),
        };
        assert!(valid.apply(
            &stopped,
            WorkIntent::Reached {
                work: 4,
                parent: 2,
                operand: 1,
                arity: 2,
                continuation: 11,
                producer: 11
            }
        ));
        assert!(valid.terminal_completion_census(4, 4, 1));
        assert!(!valid.terminal_completion_census(4, 4, 2));
        assert!(!valid.apply(
            &completion(2, 11, 1, 10),
            WorkIntent::Complete {
                work: 2,
                disposition: 1,
                result_slot: 7,
                next_work: 1,
                next_operation: 10
            }
        ));
        // WorkReplay alone cannot know that the current operation trapped.
        // The terminal ancestry/census check must reject its added completion.
        assert!(valid.apply(
            &completion(4, 13, 2, 11),
            WorkIntent::Complete {
                work: 4,
                disposition: 1,
                result_slot: 7,
                next_work: 2,
                next_operation: 11
            }
        ));
        assert!(!valid.terminal_completion_census(4, 4, 1));
    }

    #[test]
    fn fa3_root_sentinels_and_maximum_nonzero_work_id_are_distinct() {
        use super::super::carrier::N1EventV1;
        let root = N1EventV1 {
            sequence: 0,
            kind: 2,
            function: 0,
            block: 0,
            operation: 0,
            activation: 1,
            subject: u32::MAX,
            payload0: u64::from(u16::MAX) << 32,
            payload1: u64::MAX,
        };
        let good = WorkIntent::Reached {
            work: u32::MAX,
            parent: 0,
            operand: u16::MAX,
            arity: 0,
            continuation: u32::MAX,
            producer: u32::MAX,
        };
        let mut replay = WorkReplay::new(
            std::mem::size_of::<(u32, WorkShadow)>() * super::super::carrier::EVENT_CAPACITY
                + 2 * std::mem::size_of::<[u32; super::super::carrier::EVENT_CAPACITY]>(),
            20_000_000,
        )
        .unwrap();
        let wrong = WorkIntent::Reached {
            work: u32::MAX,
            parent: 0,
            operand: 0,
            arity: 0,
            continuation: u32::MAX,
            producer: u32::MAX,
        };
        let wrong_event = N1EventV1 {
            payload0: 0,
            ..root
        };
        assert!(!replay.apply(&wrong_event, wrong));
        assert!(replay.apply(&root, good));
        assert!(replay.only_ancestor_chain_open(u32::MAX));
    }

    #[test]
    fn fa3_maximum_work_id_can_be_a_suspended_child_but_not_reused() {
        use super::super::carrier::N1EventV1;
        let mut replay = WorkReplay::new(
            std::mem::size_of::<(u32, WorkShadow)>() * super::super::carrier::EVENT_CAPACITY
                + 2 * std::mem::size_of::<[u32; super::super::carrier::EVENT_CAPACITY]>(),
            20_000_000,
        )
        .unwrap();
        let root = N1EventV1 {
            sequence: 0,
            kind: 2,
            function: 0,
            block: 0,
            operation: 10,
            activation: 1,
            subject: 1,
            payload0: u64::from(u16::MAX) << 32,
            payload1: u64::MAX,
        };
        assert!(replay.apply(
            &root,
            WorkIntent::Reached {
                work: 1,
                parent: 0,
                operand: u16::MAX,
                arity: 0,
                continuation: u32::MAX,
                producer: u32::MAX
            }
        ));
        let body = N1EventV1 {
            operation: 11,
            subject: 2,
            payload0: 1 | (u64::from(u16::MAX) << 32),
            payload1: 10 | (10u64 << 32),
            ..root
        };
        assert!(replay.apply(
            &body,
            WorkIntent::Reached {
                work: 2,
                parent: 1,
                operand: u16::MAX,
                arity: 0,
                continuation: 10,
                producer: 10
            }
        ));
        let suspend = N1EventV1 {
            kind: 3,
            operation: 11,
            subject: 2,
            payload0: u64::from(u32::MAX) | (12u64 << 32),
            payload1: 11 | (1u64 << 32),
            ..root
        };
        assert!(replay.apply(
            &suspend,
            WorkIntent::Suspend {
                work: 2,
                next_work: u32::MAX,
                next_operation: 12,
                continuation: 11,
                reason: 1
            }
        ));
        let child = N1EventV1 {
            operation: 12,
            subject: u32::MAX,
            payload0: 2 | (1u64 << 48),
            payload1: 11 | (11u64 << 32),
            ..root
        };
        let reach = WorkIntent::Reached {
            work: u32::MAX,
            parent: 2,
            operand: 0,
            arity: 1,
            continuation: 11,
            producer: 11,
        };
        assert!(replay.apply(&child, reach));
        assert!(!replay.apply(&child, reach));
        let complete = N1EventV1 {
            kind: 4,
            payload0: 1 | (7u64 << 32),
            payload1: 2 | (11u64 << 32),
            ..child
        };
        assert!(replay.apply(
            &complete,
            WorkIntent::Complete {
                work: u32::MAX,
                disposition: 1,
                result_slot: 7,
                next_work: 2,
                next_operation: 11
            }
        ));
        assert!(!replay.apply(
            &suspend,
            WorkIntent::Suspend {
                work: 2,
                next_work: u32::MAX,
                next_operation: 12,
                continuation: 11,
                reason: 1
            }
        ));
    }

    #[test]
    fn fa3_maximum_work_id_can_be_a_fresh_successor() {
        use super::super::carrier::N1EventV1;
        let mut replay = WorkReplay::new(
            std::mem::size_of::<(u32, WorkShadow)>() * super::super::carrier::EVENT_CAPACITY
                + 2 * std::mem::size_of::<[u32; super::super::carrier::EVENT_CAPACITY]>(),
            20_000_000,
        )
        .unwrap();
        let root = N1EventV1 {
            sequence: 0,
            kind: 2,
            function: 0,
            block: 0,
            operation: 10,
            activation: 1,
            subject: 1,
            payload0: u64::from(u16::MAX) << 32,
            payload1: u64::MAX,
        };
        assert!(replay.apply(
            &root,
            WorkIntent::Reached {
                work: 1,
                parent: 0,
                operand: u16::MAX,
                arity: 0,
                continuation: u32::MAX,
                producer: u32::MAX
            }
        ));
        let body = N1EventV1 {
            operation: 11,
            subject: 2,
            payload0: 1 | (u64::from(u16::MAX) << 32),
            payload1: 10 | (10u64 << 32),
            ..root
        };
        assert!(replay.apply(
            &body,
            WorkIntent::Reached {
                work: 2,
                parent: 1,
                operand: u16::MAX,
                arity: 0,
                continuation: 10,
                producer: 10
            }
        ));
        let complete = N1EventV1 {
            kind: 4,
            payload0: 3 | (u64::from(u32::MAX) << 32),
            payload1: u64::from(u32::MAX) | (12u64 << 32),
            ..body
        };
        assert!(replay.apply(
            &complete,
            WorkIntent::Complete {
                work: 2,
                disposition: 3,
                result_slot: u32::MAX,
                next_work: u32::MAX,
                next_operation: 12
            }
        ));
        let successor = N1EventV1 {
            operation: 12,
            subject: u32::MAX,
            payload0: 1 | (u64::from(u16::MAX) << 32),
            payload1: 10 | (11u64 << 32),
            ..root
        };
        assert!(replay.apply(
            &successor,
            WorkIntent::Reached {
                work: u32::MAX,
                parent: 1,
                operand: u16::MAX,
                arity: 0,
                continuation: 10,
                producer: 11
            }
        ));
        assert!(!replay.apply(
            &successor,
            WorkIntent::Reached {
                work: u32::MAX,
                parent: 1,
                operand: u16::MAX,
                arity: 0,
                continuation: 10,
                producer: 11
            }
        ));
    }

    // Vec allocations cannot exceed isize::MAX bytes. The allowance is a
    // cap, not an allocation request: the map still requests EVENT_CAPACITY
    // entries and reports the allocator's actual capacity in resources().
    fn occurrence_fixture_storage_bounds() -> (usize, usize) {
        let requested = super::super::carrier::EVENT_CAPACITY
            .checked_mul(std::mem::size_of::<(u32, OccurrenceCursor)>())
            .expect("occurrence map requested storage must fit usize");
        let allowance = isize::MAX as usize;
        assert!(requested > 0 && requested <= allowance);
        (requested, allowance)
    }

    #[test]
    fn fa3_occurrence_cursor_accepts_maximum_work_id_but_not_no_work() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        plan::populate_short_left_literal(&mut plan).unwrap();
        let operation = short_work_relationships(&plan).unwrap()[3].operation;
        let (requested, allowance) = occurrence_fixture_storage_bounds();
        let mut permitted = OccurrenceReplay::new(allowance, 20_000_000).unwrap();
        assert!((requested..=allowance).contains(&permitted.resources().0));
        assert!(permitted.begin(&plan, u32::MAX, operation));
        let mut rejected = OccurrenceReplay::new(allowance, 20_000_000).unwrap();
        assert!((requested..=allowance).contains(&rejected.resources().0));
        assert!(!rejected.begin(&plan, 0, operation));
    }

    #[test]
    fn occurrence_storage_preflight_rejects_short_cap_and_accounts_actual_capacity() {
        use super::super::super::machine::conformance::Incomplete;
        let (requested, allowance) = occurrence_fixture_storage_bounds();
        let short = requested.checked_sub(1).unwrap();
        assert!(matches!(
            OccurrenceReplay::new(short, 1),
            Err(Incomplete::UncoveredState)
        ));

        let insufficient = SharedReplayBudget::new(1, short).unwrap();
        {
            let claim = insufficient.claim_invocation().unwrap();
            assert!(matches!(
                OccurrenceReplay::with_shared(&claim),
                Err(Incomplete::UncoveredState)
            ));
            assert_eq!(claim.failure(), Some(Incomplete::UncoveredState));
            assert!(!claim.is_bound());
            assert!(matches!(
                OccurrenceReplay::with_shared(&claim),
                Err(Incomplete::UncoveredState)
            ));
        }
        assert!(matches!(
            insufficient.claim_invocation(),
            Err(Incomplete::UncoveredState)
        ));

        let sufficient = SharedReplayBudget::new(1, allowance).unwrap();
        let claim = sufficient.claim_invocation().unwrap();
        let replay = OccurrenceReplay::with_shared(&claim).unwrap();
        let actual = replay.resources().0;
        assert!((requested..=allowance).contains(&actual));
        assert_eq!(claim.remaining().1, allowance.checked_sub(actual).unwrap());
        assert_eq!(claim.failure(), None);
        assert!(replay.active.is_empty());
    }

    #[test]
    fn occurrence_begin_at_capacity_debits_one_search_and_keeps_failures_sticky() {
        use super::super::super::machine::conformance::Incomplete;
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        plan::populate_short_left_literal(&mut plan).unwrap();
        let operation = short_work_relationships(&plan).unwrap()[3].operation;
        let capacity = super::super::carrier::EVENT_CAPACITY;
        let required = capacity - 1 + 17;

        // Preload sorted detached cursors as test setup, bypassing replay
        // charges. The insertion itself shifts every existing entry.
        let budget = SharedReplayBudget::new(required, 20_000_000).unwrap();
        let claim = budget.claim_invocation().unwrap();
        let mut replay = OccurrenceReplay::with_shared(&claim).unwrap();
        for key in 2..=capacity as u32 {
            replay
                .active
                .entries
                .push((key, OccurrenceCursor::new(&plan, operation, None).unwrap()));
        }
        assert_eq!(replay.active.len(), capacity - 1);
        assert!(replay.begin(&plan, 1, operation));
        assert_eq!(replay.active.len(), capacity);
        assert_eq!(replay.active.entries[0].0, 1);
        assert_eq!(replay.resources().1, required);
        assert_eq!(claim.remaining().0, 0);
        assert!(!replay.begin(&plan, (capacity + 1) as u32, operation));
        assert_eq!(claim.failure(), Some(Incomplete::Work));
        assert!(!replay.begin(&plan, (capacity + 2) as u32, operation));
        assert_eq!(claim.failure(), Some(Incomplete::Work));

        // A fresh receiver one work unit short must fail before insertion and
        // cannot spend or poison an unrelated invocation's claim.
        let short_budget = SharedReplayBudget::new(required - 1, 20_000_000).unwrap();
        let short_claim = short_budget.claim_invocation().unwrap();
        let foreign_budget = SharedReplayBudget::new(100, 100).unwrap();
        let foreign_claim = foreign_budget.claim_invocation().unwrap();
        let foreign_remaining = foreign_claim.remaining();
        let mut short = OccurrenceReplay::with_shared(&short_claim).unwrap();
        for key in 2..=capacity as u32 {
            short
                .active
                .entries
                .push((key, OccurrenceCursor::new(&plan, operation, None).unwrap()));
        }
        assert!(!short.begin(&plan, 1, operation));
        assert_eq!(short.active.len(), capacity - 1);
        assert_eq!(short.active.entries[0].0, 2);
        assert_eq!(short.resources().1, 0);
        assert_eq!(short_claim.failure(), Some(Incomplete::Work));
        assert_eq!(foreign_claim.failure(), None);
        assert_eq!(foreign_claim.remaining(), foreign_remaining);
        assert!(!short.begin(&plan, 1, operation));
        assert_eq!(short_claim.failure(), Some(Incomplete::Work));

        // A duplicate remains a malformed local failure; insertion does not
        // replace or move the existing cursor or clear the shared failure.
        let duplicate_budget = SharedReplayBudget::new(required, 20_000_000).unwrap();
        let duplicate_claim = duplicate_budget.claim_invocation().unwrap();
        let mut duplicate = OccurrenceReplay::with_shared(&duplicate_claim).unwrap();
        for key in 2..=capacity as u32 {
            duplicate
                .active
                .entries
                .push((key, OccurrenceCursor::new(&plan, operation, None).unwrap()));
        }
        assert!(!duplicate.begin(&plan, 2, operation));
        assert_eq!(duplicate.active.len(), capacity - 1);
        assert_eq!(duplicate.active.entries[0].0, 2);
        assert_eq!(duplicate.resources().1, required);
        assert_eq!(duplicate_claim.failure(), Some(Incomplete::InvalidState));
        assert!(!duplicate.begin(&plan, 1, operation));
        assert_eq!(duplicate_claim.failure(), Some(Incomplete::InvalidState));
    }

    #[test]
    fn fa3_suspension_binding_rejects_mismatch_and_reuse() {
        use super::super::carrier::N1EventV1;
        let mut replay = WorkReplay::new(
            std::mem::size_of::<(u32, WorkShadow)>() * super::super::carrier::EVENT_CAPACITY
                + 2 * std::mem::size_of::<[u32; super::super::carrier::EVENT_CAPACITY]>(),
            20_000_000,
        )
        .unwrap();
        let root = N1EventV1 {
            sequence: 0,
            kind: 2,
            function: 0,
            block: 0,
            operation: 10,
            activation: 1,
            subject: 1,
            payload0: u64::from(u16::MAX) << 32,
            payload1: u64::MAX,
        };
        assert!(replay.apply(
            &root,
            WorkIntent::Reached {
                work: 1,
                parent: 0,
                operand: u16::MAX,
                arity: 0,
                continuation: u32::MAX,
                producer: u32::MAX
            }
        ));
        let body = N1EventV1 {
            operation: 11,
            subject: 2,
            payload0: 1 | (u64::from(u16::MAX) << 32),
            payload1: 10 | (10u64 << 32),
            ..root
        };
        assert!(replay.apply(
            &body,
            WorkIntent::Reached {
                work: 2,
                parent: 1,
                operand: u16::MAX,
                arity: 0,
                continuation: 10,
                producer: 10
            }
        ));
        let suspend = N1EventV1 {
            kind: 3,
            operation: 11,
            subject: 2,
            payload0: 3 | (12u64 << 32),
            payload1: 11 | (1u64 << 32),
            ..root
        };
        let intent = WorkIntent::Suspend {
            work: 2,
            next_work: 3,
            next_operation: 12,
            continuation: 11,
            reason: 1,
        };
        let bad = N1EventV1 {
            payload0: 12u64 << 32,
            ..suspend
        };
        assert!(!replay.apply(
            &bad,
            WorkIntent::Suspend {
                work: 2,
                next_work: 0,
                next_operation: 12,
                continuation: 11,
                reason: 1
            }
        ));
        assert!(replay.apply(&suspend, intent));
        assert!(!replay.apply(&suspend, intent));
        let child = N1EventV1 {
            operation: 12,
            subject: 3,
            payload0: 2 | (1u64 << 48),
            payload1: 11 | (11u64 << 32),
            ..root
        };
        let reach = WorkIntent::Reached {
            work: 3,
            parent: 2,
            operand: 0,
            arity: 1,
            continuation: 11,
            producer: 11,
        };
        assert!(!replay.apply(
            &N1EventV1 {
                operation: 13,
                ..child
            },
            reach
        ));
        assert!(!replay.apply(
            &N1EventV1 {
                payload0: 1 | (2u64 << 32) | (1u64 << 48),
                ..child
            },
            reach
        ));
        assert!(!replay.apply(
            &N1EventV1 {
                payload1: 11 | (12u64 << 32),
                ..child
            },
            reach
        ));
        assert!(replay.apply(&child, reach));
        assert!(!replay.apply(&child, reach));
    }

    #[test]
    fn fa3_short_operand_relationship_rejects_each_structural_mutation() {
        use super::super::carrier::N1EventV1;
        use super::super::{admit, fixture::Fixture, plan};
        use crate::hir::{BinaryOp, ExprKind};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        assert!(super::super::validate::relationships(&plan).is_ok());
        let parent = plan
            .operations
            .iter()
            .position(|op| {
                matches!(
                    op.expression.as_ref().map(|e| &e.kind),
                    Some(ExprKind::Binary {
                        op: BinaryOp::And,
                        ..
                    })
                )
            })
            .unwrap();
        let lhs = plan.operations[parent].children[0];
        let op = &plan.operations[lhs];
        let event = N1EventV1 {
            sequence: 0,
            kind: 2,
            function: op.function.0 as u32,
            block: op.block.0 as u32,
            operation: lhs as u32,
            activation: 1,
            subject: 80,
            payload0: 70 | (2u64 << 48),
            payload1: (parent as u64) | ((parent as u64) << 32),
        };
        let p = parent as u32;
        assert!(reached_relationship_matches(
            &plan, &event, p, 0, 2, p, p, None
        ));
        assert!(!reached_relationship_matches(
            &plan, &event, p, 0, 0, p, p, None
        ));
        assert!(!reached_relationship_matches(
            &plan, &event, p, 1, 2, p, p, None
        ));
        assert!(!reached_relationship_matches(
            &plan,
            &event,
            u32::MAX,
            0,
            2,
            p,
            p,
            None
        ));
        assert!(!reached_relationship_matches(
            &plan,
            &event,
            p,
            0,
            2,
            u32::MAX,
            p,
            None
        ));
        assert!(!reached_relationship_matches(
            &plan,
            &event,
            p,
            0,
            2,
            p,
            u32::MAX,
            None
        ));
        // A nested RHS operation cannot be treated as a direct And operand.
        let rhs = plan.operations[parent].children[1];
        let nested = plan.operations[rhs].children[1];
        let wrong = N1EventV1 {
            operation: nested as u32,
            ..event
        };
        assert!(!reached_relationship_matches(
            &plan, &wrong, p, 1, 2, p, p, None
        ));
    }

    #[test]
    fn move_read_keeps_lookup_cut_separate_from_publication() {
        use SkeletonStep::*;
        assert_eq!(
            fixed_normal_skeleton(OperationClass::RecordMoveRead),
            Some(
                &[
                    Fuel,
                    Reached,
                    ExpressionDepth,
                    Storage,
                    Storage,
                    Reserve,
                    MoveTransfer,
                    Complete
                ][..]
            )
        );
        assert_eq!(fixed_normal_skeleton(OperationClass::RecordConstruct), None);
    }

    #[test]
    fn wide_geometry_derives_seven_and_fourteen_parent_records() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let lower = wide_prefix_from_geometry(&plan, 951).unwrap();
        let upper = wide_prefix_from_geometry(&plan, 952).unwrap();
        assert_eq!(
            (
                lower.parent_events,
                lower.before,
                lower.attempted,
                lower.right_published
            ),
            (7, 904, 952, false)
        );
        assert_eq!(
            (
                upper.parent_events,
                upper.before,
                upper.attempted,
                upper.right_published
            ),
            (14, 904, 952, true)
        );
        assert_eq!(
            (lower.binary_operation, lower.right_operation),
            (upper.binary_operation, upper.right_operation)
        );
    }

    #[test]
    fn event_operand_packing_rejects_missing_and_oversize_context() {
        use super::super::plan::EventOperand;
        let slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let packed = EventOperand::Pack32(
            Box::new(EventOperand::WorkId),
            Box::new(EventOperand::Constant(7)),
        );
        assert_eq!(
            evaluate_operand(&packed, &OperandContext::default(), &slots, 0),
            None
        );
        let context = OperandContext {
            work: Some(3),
            ..OperandContext::default()
        };
        assert_eq!(
            evaluate_operand(&packed, &context, &slots, 0),
            Some(3 | (7u64 << 32))
        );
        let too_large = OperandContext {
            work: Some(u64::from(u32::MAX) + 1),
            ..OperandContext::default()
        };
        assert_eq!(evaluate_operand(&packed, &too_large, &slots, 0), None);
    }

    #[test]
    fn fa3_failed_fuel_still_advances_to_selected_reached_record() {
        use super::super::carrier::N1EventV1;
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        plan::populate_short_left_literal(&mut plan).unwrap();
        let work = short_work_relationships(&plan).unwrap();
        let operation = work[3].operation;
        let parent = work[2].operation;
        let op = &plan.operations[operation];
        let slots = SlotReplay::new(1_048_576, 20_000_000).unwrap();
        let context = OperandContext {
            work: Some(40),
            parent_work: Some(30),
            activation: Some(1),
            fuel: Some(3),
            attempted_fuel: Some(4),
            continuation_operation: Some(parent as u64),
            producer_operation: Some(parent as u64),
            ..OperandContext::default()
        };
        let guards = StepGuards {
            success: Some(false),
            ..StepGuards::default()
        };
        let cut = N1EventV1 {
            sequence: 0,
            kind: 1,
            function: op.function.0 as u32,
            block: op.block.0 as u32,
            operation: operation as u32,
            activation: 1,
            subject: 1,
            payload0: 3,
            payload1: 4,
        };
        let reached = N1EventV1 {
            sequence: 1,
            kind: 2,
            subject: 40,
            payload0: 30 | (2u64 << 48),
            payload1: (parent as u64) | ((parent as u64) << 32),
            ..cut
        };
        let mut cursor = OccurrenceCursor::new(&plan, operation, None).unwrap();
        assert!(cursor.consume(&plan, &cut, &context, &slots, &guards));
        assert!(cursor.consume(&plan, &reached, &context, &slots, &guards));
        assert_eq!(
            cursor.exit,
            Some(super::super::plan::ExitTarget::LimitUnwind)
        );
        assert!(!cursor.complete(&plan));
        let facts = plan.operations[operation].facts.as_mut().unwrap();
        facts.template[0].failure_target = super::super::plan::ExitTarget::LimitUnwind;
        let mut bad = OccurrenceCursor::new(&plan, operation, None).unwrap();
        assert!(!bad.consume(&plan, &cut, &context, &slots, &guards));
    }

    #[test]
    fn terminal_abandonment_blocks_existing_and_fresh_occurrences() {
        use super::super::super::machine::conformance::Incomplete;
        use super::super::{admit, carrier::N1EventV1, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        plan::populate_short_left_literal(&mut plan).unwrap();
        let relationships = short_work_relationships(&plan).unwrap();
        let operation = relationships[3].operation;
        let parent = relationships[2].operation;
        let op = &plan.operations[operation];
        let context = OperandContext {
            work: Some(40),
            parent_work: Some(30),
            activation: Some(1),
            fuel: Some(3),
            attempted_fuel: Some(4),
            continuation_operation: Some(parent as u64),
            producer_operation: Some(parent as u64),
            ..OperandContext::default()
        };
        let guards = StepGuards {
            success: Some(false),
            ..StepGuards::default()
        };
        let cut = N1EventV1 {
            sequence: 0,
            kind: 1,
            function: op.function.0 as u32,
            block: op.block.0 as u32,
            operation: operation as u32,
            activation: 1,
            subject: 1,
            payload0: 3,
            payload1: 4,
        };
        let reached = N1EventV1 {
            sequence: 1,
            kind: 2,
            subject: 40,
            payload0: 30 | (2u64 << 48),
            payload1: (parent as u64) | ((parent as u64) << 32),
            ..cut
        };
        let (binding, _) = wide_hold_binding();
        for disposition in [2, 3] {
            for action in 0..8 {
                let budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
                let claim = budget.claim_invocation().unwrap();
                let mut slots = SlotReplay::with_shared(&claim).unwrap();
                let mut occurrences = OccurrenceReplay::with_shared(&claim).unwrap();
                assert!(occurrences.begin(&plan, 40, operation));
                assert!(occurrences.consume(&plan, 40, &cut, &context, &slots, &guards));
                let next = occurrences.active.get(&40).unwrap().next;
                {
                    let mut hold = CallHoldReplay::new(1, &mut slots).unwrap();
                    assert!(hold.enter(&hold_enter(1, binding), binding));
                    assert!(hold.leave(&hold_leave(2, binding, disposition)));
                    assert!(hold.terminal(&hold_event(
                        3,
                        14,
                        binding.caller,
                        binding.call,
                        0,
                        0,
                        0,
                        0
                    )));
                }
                assert_eq!(claim.failure(), None);
                match action {
                    0 => {
                        assert!(!occurrences.consume(&plan, 40, &reached, &context, &slots, &guards))
                    }
                    1 => assert!(!occurrences.skip_disabled(&plan, 40, &guards)),
                    2 => assert!(!occurrences.begin(&plan, 41, operation)),
                    3 => assert!(!occurrences.finish(&plan, 40)),
                    4 => assert!(CallHoldReplay::new(1, &mut slots).is_none()),
                    5 => assert!(OccurrenceReplay::with_shared(&claim).is_err()),
                    6 => assert!(SlotReplay::with_shared(&claim).is_err()),
                    _ => assert!(WorkReplay::with_shared(&claim).is_err()),
                }
                assert_eq!(occurrences.active.get(&40).unwrap().next, next);
                assert_eq!(claim.failure(), Some(Incomplete::InvalidState));
            }
        }
    }

    // Provisional component control for pointer association only. It does not
    // establish the identity, custody, or semantic validity of a replay.
    #[test]
    fn mismatched_component_claim_poison_is_receiver_local() {
        use super::super::super::machine::conformance::Incomplete;
        for prior in 0..3 {
            let receiver_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
            let foreign_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
            let receiver_claim = receiver_budget.claim_invocation().unwrap();
            let foreign_claim = foreign_budget.claim_invocation().unwrap();
            let foreign_slots = SlotReplay::with_shared(&foreign_claim).unwrap();
            let mut receiver = ReplayBudget::new(0, 1000).unwrap();
            receiver.shared = Some(&receiver_claim);
            if prior == 1 {
                receiver.incomplete.set(Some(Incomplete::Work));
            }
            if prior == 2 {
                receiver_claim.fail(Incomplete::Work);
            }
            foreign_claim.stop_execution();
            let foreign_remaining = foreign_claim.remaining();
            let receiver_remaining = receiver_claim.remaining();
            assert!(!receiver.allow_slots_execution(&foreign_slots));
            let expected = if prior == 0 {
                Incomplete::InvalidState
            } else {
                Incomplete::Work
            };
            assert_eq!(receiver.incomplete.get(), Some(expected));
            assert_eq!(receiver_claim.failure(), Some(expected));
            assert_eq!(receiver_claim.remaining(), receiver_remaining);
            assert_eq!(foreign_claim.failure(), None);
            assert!(foreign_claim.execution_stopped());
            assert_eq!(foreign_claim.remaining(), foreign_remaining);
        }
        let budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
        let claim = budget.claim_invocation().unwrap();
        let slots = SlotReplay::with_shared(&claim).unwrap();
        let mut receiver = ReplayBudget::new(0, 1000).unwrap();
        receiver.shared = Some(&claim);
        assert!(receiver.allow_slots_execution(&slots));
        assert_eq!(claim.failure(), None);
    }

    #[test]
    fn short_cut_neighbors_derive_precedence_from_mir_and_geometry() {
        use super::super::plan::CutKind;
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let nominal = derive_short_cuts(&plan, 4, 1, 2, 544).unwrap();
        assert_eq!(
            (
                nominal.cuts.len(),
                nominal.fuel,
                nominal.reached.len(),
                nominal.stopped
            ),
            (14, 4, 4, None)
        );
        let fuel = derive_short_cuts(&plan, 3, 2, 2, 544).unwrap();
        assert_eq!(
            (fuel.fuel, fuel.reached.len(), fuel.stopped),
            (3, 4, Some(CutKind::Fuel))
        );
        let fuel_chain = short_terminal_chain(&plan, &fuel).unwrap().unwrap();
        let work = short_work_relationships(&plan).unwrap();
        assert!(fuel_chain.stopped_was_reached);
        assert_eq!(
            fuel_chain.ancestors_innermost_first,
            vec![work[2].operation, work[1].operation, work[0].operation]
        );
        let depth = derive_short_cuts(&plan, 4, 2, 1, 544).unwrap();
        assert_eq!(
            (depth.fuel, depth.reached.len(), depth.stopped),
            (4, 4, Some(CutKind::ExpressionDepth))
        );
        let depth_chain = short_terminal_chain(&plan, &depth).unwrap().unwrap();
        assert!(depth_chain.stopped_was_reached);
        assert_eq!(
            depth_chain.ancestors_innermost_first,
            vec![work[2].operation, work[1].operation, work[0].operation]
        );
        let storage = derive_short_cuts(&plan, 4, 2, 2, 543).unwrap();
        let last = storage.cuts.last().unwrap();
        assert_eq!(
            (last.current, last.attempted, last.passed, storage.stopped),
            (496, 544, false, Some(CutKind::LogicalStorage))
        );
        assert!(derive_short_cuts(&plan, 0, 2, 2, 544).is_none());
        assert!(derive_short_cuts(&plan, 4, 0, 2, 544).is_none());
        assert!(derive_short_cuts(&plan, 4, 2, 0, 544).is_none());
        assert!(derive_short_cuts(&plan, 4, 2, 2, 0).is_none());
    }

    #[test]
    fn short_timeline_respects_cut_precedence_and_terminal_prefixes() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let nominal = derive_short_timeline(&plan, 4, 1, 2, 544).unwrap();
        let work = short_work_relationships(&plan).unwrap();
        assert_eq!(nominal.len(), 37);
        assert_eq!(
            nominal
                .iter()
                .filter(|e| matches!(e, ShortEventShape::Cut(_)))
                .count(),
            14
        );
        let fuel = derive_short_timeline(&plan, 3, 2, 2, 544).unwrap();
        assert!(fuel.contains(&ShortEventShape::Reached(work[3].operation)));
        assert!(matches!(
            fuel.last(),
            Some(ShortEventShape::Terminal { limit: true })
        ));
        let depth = derive_short_timeline(&plan, 4, 2, 1, 544).unwrap();
        assert!(depth.contains(&ShortEventShape::Reached(work[3].operation)));
        assert!(!depth.contains(&ShortEventShape::Reserve(ShortSlot::LeftCondition)));
        let storage = derive_short_timeline(&plan, 4, 2, 2, 543).unwrap();
        assert!(storage.contains(&ShortEventShape::Reached(work[3].operation)));
        assert!(!storage.contains(&ShortEventShape::Reserve(ShortSlot::LeftCondition)));
        assert!(derive_short_timeline(&plan, 0, 2, 2, 544).is_none());
    }

    #[test]
    fn short_slots_come_from_canonical_static_liveness() {
        use super::super::{admit, fixture::Fixture, liveness, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let proof = liveness::validate_short_liveness(&plan).unwrap();
        let left = short_slot_facts(&proof, ShortSlot::LeftCondition).unwrap();
        let and = short_slot_facts(&proof, ShortSlot::AndResult).unwrap();
        let delivery = short_slot_facts(&proof, ShortSlot::RootDelivery).unwrap();
        assert_eq!((left.slot, and.slot, delivery.slot), (0, 1, 0));
        assert_eq!(
            (left.generation, and.generation, delivery.generation),
            (1, 1, 1)
        );
        assert_eq!((left.role, and.role, delivery.role), (9, 3, 7));
        assert_eq!((left.owner, and.owner, delivery.owner), (4, 4, 4));
    }

    #[test]
    fn census_must_match_each_ev2_component_not_only_the_sum() {
        let valid = EventCensus {
            cut: 24,
            reached: 8,
            complete: 5,
            suspend: 5,
            activation: 4,
            special: 2,
            generations: 4,
            field_mutations: 0,
        };
        assert!(matches_ev2_nominal(NominalRoot::WideTrap, valid));
        assert_eq!(valid.upper_bound(), Some(68));
        assert_eq!(ev2_conservative_bound(NominalRoot::WideTrap), Some(69));
        assert!(!matches_ev2_nominal(
            NominalRoot::WideTrap,
            EventCensus {
                complete: 6,
                ..valid
            }
        ));
        let changed = EventCensus {
            cut: 23,
            reached: 9,
            ..valid
        };
        assert_eq!(changed.upper_bound(), valid.upper_bound());
        assert!(!matches_ev2_nominal(NominalRoot::WideTrap, changed));
        let trapped = EventCensus {
            cut: 52,
            reached: 18,
            complete: 12,
            suspend: 12,
            activation: 6,
            special: 2,
            generations: 11,
            field_mutations: 1,
        };
        assert!(matches_ev2_nominal(NominalRoot::Trap, trapped));
        assert_eq!(trapped.upper_bound(), Some(158));
        assert_eq!(ev2_conservative_bound(NominalRoot::Trap), Some(160));
        assert!(!matches_ev2_nominal(
            NominalRoot::Trap,
            EventCensus {
                complete: 14,
                ..trapped
            }
        ));
    }

    #[test]
    fn fa5_trap_source_chain_rejects_relationship_substitution() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let shape = plan::trap_structure(&candidate).unwrap();
        let chain = trap_terminal_ancestor_proposal(&candidate).unwrap();
        assert_eq!(
            trap_terminal_chain_from_validated_plan(&candidate),
            Some(chain)
        );
        assert_eq!(
            chain.map(|id| id as usize),
            [
                shape.step_binary,
                shape.step_return,
                shape.step_entry,
                shape.step_call,
                shape.root_return,
                shape.root_entry
            ]
        );
        assert_eq!(
            candidate.operations.len().checked_sub(chain.len()),
            Some(12)
        );
        let callee = candidate
            .relationships
            .iter()
            .position(|row| {
                row.operation as usize == shape.step_entry
                    && row.parent_operation as usize == shape.step_call
            })
            .unwrap();
        candidate.relationships[callee].producer_operation = shape.root_return as u32;
        assert!(trap_terminal_ancestor_proposal(&candidate).is_none());
    }

    #[test]
    fn fa5_nominal_trap_work_shape_rejects_completion_mutations() {
        use super::super::{admit, carrier::N1EventV1, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let chain = trap_terminal_ancestor_proposal(&candidate).unwrap();
        let shapes = trap_nominal_work_shapes(&candidate).unwrap();
        assert_eq!(
            (
                shapes.iter().filter(|x| x.kind == 2).count(),
                shapes.iter().filter(|x| x.kind == 3).count(),
                shapes.iter().filter(|x| x.kind == 4).count()
            ),
            (18, 12, 12)
        );
        assert!(!shapes
            .iter()
            .any(|x| x.kind == 4 && chain.contains(&x.operation)));
        // Synthetic work-shape records only: these are not an executable
        // carrier, a lawful full trace, or independent runtime evidence.
        let events: Vec<_> = shapes
            .iter()
            .enumerate()
            .map(|(i, shape)| N1EventV1 {
                sequence: i as u64,
                kind: shape.kind,
                function: 0,
                block: 0,
                operation: shape.operation,
                activation: 0,
                subject: 0,
                payload0: 0,
                payload1: 0,
            })
            .collect();
        assert!(trap_nominal_work_shapes_match(&shapes, &events));
        let mut added_trap = events.clone();
        added_trap.push(N1EventV1 {
            operation: chain[0],
            kind: 4,
            ..events[0]
        });
        assert!(!trap_nominal_work_shapes_match(&shapes, &added_trap));
        let mut added_ancestor = events.clone();
        added_ancestor.push(N1EventV1 {
            operation: chain[1],
            kind: 4,
            ..events[0]
        });
        assert!(!trap_nominal_work_shapes_match(&shapes, &added_ancestor));
        let completion = events.iter().position(|event| event.kind == 4).unwrap();
        let mut omitted = events.clone();
        omitted.remove(completion);
        assert!(!trap_nominal_work_shapes_match(&shapes, &omitted));
        let mut swapped = events.clone();
        swapped[completion].operation = chain[0];
        assert_eq!(swapped.iter().filter(|event| event.kind == 4).count(), 12);
        assert!(!trap_nominal_work_shapes_match(&shapes, &swapped));
    }

    #[test]
    fn trap_seed_entry_fragment_rejects_metadata_and_linkage_mutations() {
        use super::super::plan::{CutKind, EventOperand};
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let entry = plan::trap_structure(&candidate).unwrap().seed_entry;
        plan::populate_trap_seed_entry(&mut candidate).unwrap();
        assert!(trap_seed_entry_nominal_guard(&candidate).is_ok());
        assert!(plan::populate_trap_seed_entry(&mut candidate).is_err());
        let original = candidate.operations[entry].facts.clone().unwrap();
        candidate.operations[entry].facts.as_mut().unwrap().template[2].cut = Some(CutKind::Fuel);
        assert!(trap_seed_entry_nominal_guard(&candidate).is_err());
        candidate.operations[entry].facts = Some(original.clone());
        candidate.operations[entry].facts.as_mut().unwrap().template[4].payload0 =
            EventOperand::Constant(0);
        assert!(trap_seed_entry_nominal_guard(&candidate).is_err());
        candidate.operations[entry].facts = Some(original.clone());
        candidate.operations[entry].facts.as_mut().unwrap().template[5].activation =
            EventOperand::ParentActivationId;
        assert!(trap_seed_entry_nominal_guard(&candidate).is_err());
        candidate.operations[entry].facts = Some(original.clone());
        candidate.operations[entry].facts.as_mut().unwrap().template[5].completion = None;
        assert!(trap_seed_entry_nominal_guard(&candidate).is_err());
        candidate.operations[entry].facts = Some(original.clone());
        candidate.operations[entry]
            .facts
            .as_mut()
            .unwrap()
            .template
            .remove(3);
        assert!(trap_seed_entry_nominal_guard(&candidate).is_err());
        candidate.operations[entry].facts = Some(original);
        assert!(trap_seed_entry_nominal_guard(&candidate).is_ok());
    }

    #[test]
    fn trap_seed_return_fragment_rejects_move_and_ownership_mutations() {
        use super::super::plan::{EventCondition, EventOperand, Transfer};
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let entry = plan::trap_structure(&candidate).unwrap().seed_return;
        plan::populate_trap_seed_return(&mut candidate).unwrap();
        assert!(trap_seed_return_nominal_guard(&candidate).is_ok());
        assert!(plan::populate_trap_seed_return(&mut candidate).is_err());
        let original = candidate.operations[entry].facts.clone().unwrap();
        candidate.operations[entry].facts.as_mut().unwrap().template[6].condition =
            EventCondition::OnCopy;
        candidate.operations[entry].facts.as_mut().unwrap().template[6].transfer =
            Some(Transfer::Copy);
        assert!(trap_seed_return_nominal_guard(&candidate).is_err());
        candidate.operations[entry].facts = Some(original.clone());
        candidate.operations[entry].facts.as_mut().unwrap().template[5].activation =
            EventOperand::ActivationId;
        assert!(trap_seed_return_nominal_guard(&candidate).is_err());
        candidate.operations[entry].facts = Some(original.clone());
        candidate.operations[entry].facts.as_mut().unwrap().template[6].payload1 =
            EventOperand::Constant(2);
        assert!(trap_seed_return_nominal_guard(&candidate).is_err());
        candidate.operations[entry].facts = Some(original.clone());
        candidate.operations[entry].facts.as_mut().unwrap().template[2].growth_component = None;
        assert!(trap_seed_return_nominal_guard(&candidate).is_err());
        candidate.operations[entry].facts = Some(original.clone());
        let extra = candidate.operations[entry].facts.as_ref().unwrap().template[6].clone();
        candidate.operations[entry]
            .facts
            .as_mut()
            .unwrap()
            .template
            .insert(7, extra);
        assert!(trap_seed_return_nominal_guard(&candidate).is_err());
        candidate.operations[entry].facts = Some(original);
        assert!(trap_seed_return_nominal_guard(&candidate).is_ok());
    }
}

/// Plan-selected slot transition. These values must come from independently
/// validated operation templates, never from the event under examination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SlotIntent {
    Reserve {
        slot: u16,
        owner: u32,
        subject: u32,
        role: u16,
        kind: u16,
        nominal: u32,
        activation: u32,
        generation: u32,
    },
    Write {
        slot: u16,
        partial: bool,
        mask: u16,
        field_mutation: Option<u8>,
    },
    Vacate {
        slot: u16,
    },
    Transfer {
        source: u16,
        destination: u16,
        move_value: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SlotShadow {
    owner: u32,
    subject: u32,
    role: u16,
    state: u16,
    kind: u16,
    mask: u16,
    nominal: u32,
    activation: u32,
    generation: u32,
    payload0: u64,
    payload1: u64,
    lifecycle: u8,
    outbound: u8,
}

/// Immutable local replay projection for one slot at one event boundary.
/// This is not a validation token: occurrence, association, complete-history,
/// budget and carrier binding must all be proven by the eventual replay owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SlotObservation {
    pub(super) owner: u32,
    pub(super) subject: u32,
    pub(super) role: u16,
    pub(super) state: u16,
    pub(super) kind: u16,
    pub(super) mask: u16,
    pub(super) nominal: u32,
    pub(super) activation: u32,
    pub(super) generation: u32,
    pub(super) payload0: u64,
    pub(super) payload1: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SlotTransition {
    pub(super) sequence: u64,
    pub(super) source: Option<u16>,
    pub(super) destination: u16,
    pub(super) source_before: Option<SlotObservation>,
    pub(super) source_after: Option<SlotObservation>,
    pub(super) destination_before: SlotObservation,
    pub(super) destination_after: SlotObservation,
}

/// A proposed nonroot activation/result binding. The enclosing ordered replay
/// must independently derive it from the original MIR, validated call and
/// Return relationships, the live work chain and the actual activation stack.
/// Constructing this value does not authenticate a plan color or an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CallHoldBinding {
    activation: u32,
    parent: u32,
    caller: u32,
    callee: u32,
    entry: u32,
    call: u32,
    continuation: u32,
    return_operation: u32,
    arguments: u16,
    result_row: u16,
    result_kind: u16,
    result_nominal: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveCallHold {
    binding: CallHoldBinding,
    converted_generation: Option<u32>,
    row: HoldRowSnapshot,
}

/// A replay-owned snapshot, including an internal transition serial. Equal
/// carrier contents alone cannot prove that a temporary use was not restored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HoldRowSnapshot {
    row: SlotShadow,
    serial: u64,
}

/// Detached bounded component for checking the owner's static result-index
/// hold. It creates no carrier transition or semantic generation. The caller
/// must visit every relevant event in global order, bind each activation and
/// Return to independently replayed work and slot state, and discard this
/// component on any rejection. This is not yet connected to LocalReplay and
/// cannot validate a plan, carrier, product, or view by itself.
struct CallHoldReplay<'s, 'c> {
    slots: &'s mut SlotReplay<'c>,
    root: u32,
    active: [Option<ActiveCallHold>; 16],
    depth: usize,
    last_activation: u32,
    last_sequence: Option<u64>,
    failed: bool,
    finished: bool,
    unwinding: Option<u32>,
}

impl<'s, 'c> CallHoldReplay<'s, 'c> {
    fn new(root: u32, slots: &'s mut SlotReplay<'c>) -> Option<Self> {
        if root == 0
            || root == u32::MAX
            || slots.incomplete().is_some()
            || slots.is_execution_stopped()
        {
            slots.poison(super::super::machine::conformance::Incomplete::InvalidState);
            return None;
        }
        if !slots.charge_hold_storage(std::mem::size_of::<Self>()) {
            return None;
        }
        Some(Self {
            slots,
            root,
            active: [None; 16],
            depth: 0,
            last_activation: root,
            last_sequence: None,
            failed: false,
            finished: false,
            unwinding: None,
        })
    }

    fn next(&mut self, event: &super::carrier::N1EventV1) -> bool {
        if self.failed
            || self.finished
            || self
                .last_sequence
                .is_some_and(|prior| event.sequence <= prior)
        {
            return self.reject();
        }
        self.last_sequence = Some(event.sequence);
        true
    }

    fn reject(&mut self) -> bool {
        self.failed = true;
        self.slots
            .poison(super::super::machine::conformance::Incomplete::InvalidState);
        false
    }

    /// Check all still-active holds against this invocation's replay-owned
    /// history. This is necessary only; the enclosing driver must also bind
    /// the replay and event to the authenticated source/activation chain.
    fn retained(&mut self) -> bool {
        if self.slots.incomplete().is_some() {
            return false;
        }
        if !self.slots.spend(self.depth.saturating_add(1)) {
            return false;
        }
        for index in 0..self.depth {
            let Some(active) = self.active[index] else {
                return false;
            };
            if active.converted_generation.is_none()
                && self.slots.free_for_hold(active.binding.result_row) != Some(active.row)
            {
                return false;
            }
        }
        true
    }

    /// The entire row and its provenance come from this invocation's slot
    /// replay before the independently validated ACTIVATION_ENTER event.
    fn enter(&mut self, event: &super::carrier::N1EventV1, binding: CallHoldBinding) -> bool {
        if !self.next(event) {
            return false;
        }
        if self.slots.is_execution_stopped() || self.unwinding.is_some() || !self.retained() {
            return self.reject();
        }
        // `retained` charges its own scans. Entry additionally scans active
        // holds for a competing index; charge before performing that scan.
        if !self.slots.spend(self.depth.saturating_add(1)) {
            return self.reject();
        }
        let Some(row) = self.slots.free_for_hold(binding.result_row) else {
            return self.reject();
        };
        let expected_parent = if self.depth == 0 {
            self.root
        } else {
            match self.active[self.depth - 1] {
                Some(active) => active.binding.activation,
                None => return self.reject(),
            }
        };
        if self.depth == self.active.len()
            || binding.parent != expected_parent
            || binding.activation <= self.last_activation
            || binding.activation == u32::MAX
            || binding.result_row >= 16
            || !(1..=4).contains(&binding.result_kind)
            || event.kind != 5
            || event.subject != binding.activation
            || event.activation != binding.parent
            || event.function != binding.callee
            || event.operation != binding.entry
            || event.payload0 != (u64::from(binding.callee) | (u64::from(binding.call) << 32))
            || event.payload1
                != (u64::from(binding.continuation)
                    | (u64::from(binding.arguments) << 32)
                    | (u64::from(binding.result_row) << 48))
            || self.active[..self.depth].iter().flatten().any(|active| {
                active.converted_generation.is_none()
                    && active.binding.result_row == binding.result_row
            })
        {
            return self.reject();
        }
        self.active[self.depth] = Some(ActiveCallHold {
            binding,
            converted_generation: None,
            row,
        });
        self.depth += 1;
        self.last_activation = binding.activation;
        true
    }

    /// Check a carrier slot event before the actual slot replay applies it.
    /// A held row permits only its matching callee Return-owned RESERVE. That
    /// one event is applied to slot replay atomically with conversion. The
    /// enclosing driver must independently bind the plan-selected site and
    /// discard both components if either rejects.
    fn slot(&mut self, event: &super::carrier::N1EventV1, intent: SlotIntent) -> bool {
        if !self.next(event) {
            return false;
        }
        if self.unwinding.is_some() || !self.retained() {
            return self.reject();
        }
        // Position, destination and wrong-row checks each scan at most depth
        // active holds. Debit their worst case even on an early rejection.
        let Some(scan) = self.depth.checked_mul(3).and_then(|n| n.checked_add(1)) else {
            return self.reject();
        };
        if !self.slots.spend(scan) {
            return self.reject();
        }
        let (first, second) = match event.kind {
            7 => (event.subject & 0xffff, None),
            8 => (event.subject & 0xffff, Some(event.subject >> 16)),
            _ => return self.reject(),
        };
        if first >= 16 || second.is_some_and(|row| row >= 16) {
            return self.reject();
        }
        let target = first as u16;
        let held_index = self.active[..self.depth].iter().position(|active| {
            active.is_some_and(|active| {
                active.converted_generation.is_none() && active.binding.result_row == target
            })
        });
        if second.is_some_and(|row| {
            self.active[..self.depth].iter().flatten().any(|active| {
                active.converted_generation.is_none() && u32::from(active.binding.result_row) == row
            })
        }) {
            return self.reject();
        }
        // Every CALL_RESULT reserve belongs to a matching active hold. A
        // role-6 reserve before entry, after conversion, or on an unheld row
        // is not a valid shortcut around activation/Return custody.
        if event.kind == 7
            && event.subject >> 16 == 1
            && ((event.payload0 >> 32) & 0xffff) == 6
            && held_index.is_none()
        {
            return self.reject();
        }
        // A fabricated call-result generation on a different row must not
        // evade the hold merely because the row itself is not held.
        if event.kind == 7 && event.subject >> 16 == 1 && ((event.payload0 >> 32) & 0xffff) == 6 {
            let wrong_row = self.active[..self.depth].iter().flatten().any(|active| {
                active.converted_generation.is_none()
                    && event.payload1 as u32 == active.binding.call
                    && event.activation == active.binding.parent
                    && active.binding.result_row != target
            });
            if wrong_row {
                return self.reject();
            }
        }
        if let Some(index) = held_index {
            if index + 1 != self.depth {
                return self.reject();
            }
            let Some(active) = self.active[index] else {
                return self.reject();
            };
            let binding = active.binding;
            let generation = event.payload0 as u32;
            if event.kind != 7
                || event.subject >> 16 != 1
                || self.slots.free_for_hold(target) != Some(active.row)
                || event.function != binding.callee
                || event.operation != binding.return_operation
                || event.activation != binding.parent
                || generation == 0
                || event.payload0 != (u64::from(generation) | (6u64 << 32) | (1u64 << 48))
                || event.payload1
                    != (u64::from(binding.call) | (u64::from(binding.result_nominal) << 32))
            {
                return self.reject();
            }
            let expected = SlotIntent::Reserve {
                slot: target,
                owner: binding.caller,
                subject: binding.call,
                role: 6,
                kind: binding.result_kind,
                nominal: binding.result_nominal,
                activation: binding.parent,
                generation,
            };
            if intent != expected || !self.slots.apply(event, expected) {
                return self.reject();
            }
            self.active[index] = Some(ActiveCallHold {
                binding,
                converted_generation: Some(generation),
                row: active.row,
            });
        } else if !self.slots.apply(event, intent) {
            return self.reject();
        }
        true
    }

    /// A successful Return must already have converted the hold. Trap/limit
    /// abandons it at the activation leave without synthesizing a slot event.
    fn leave(&mut self, event: &super::carrier::N1EventV1) -> bool {
        if !self.next(event) {
            return false;
        }
        if !self.retained() {
            return self.reject();
        }
        let Some(index) = self.depth.checked_sub(1) else {
            return self.reject();
        };
        let Some(active) = self.active[index] else {
            return self.reject();
        };
        let disposition = (event.payload1 >> 32) as u32;
        let result = event.payload1 as u32;
        if self.unwinding.is_some_and(|kind| kind != disposition)
            || event.kind != 6
            || event.subject != active.binding.activation
            || event.activation != active.binding.parent
            || !match disposition {
                1 => active.converted_generation.is_some_and(|generation| {
                    self.slots
                        .slots
                        .get(usize::from(active.binding.result_row))
                        .is_some_and(|row| {
                            row.state == 3
                                && row.owner == active.binding.caller
                                && row.role == 6
                                && row.subject == active.binding.call
                                && row.activation == active.binding.parent
                                && row.generation == generation
                        })
                        && result == u32::from(active.binding.result_row)
                }),
                2 | 3 => active.converted_generation.is_none() && result == u32::MAX,
                _ => false,
            }
        {
            return self.reject();
        }
        if disposition == 2 || disposition == 3 {
            self.unwinding = Some(disposition);
            // An activation's terminal unwind is bookkeeping, not a carrier
            // event. Keep its no-resumption boundary in the shared replay
            // owner even if this detached monitor is later dropped.
            self.slots.stop_execution();
        }
        self.active[index] = None;
        self.depth = index;
        true
    }

    fn terminal(&mut self, event: &super::carrier::N1EventV1) -> bool {
        if !self.next(event) {
            return false;
        }
        if self.slots.incomplete().is_some() || event.kind != 14 || self.depth != 0 {
            return self.reject();
        }
        self.slots.stop_execution();
        self.finished = true;
        true
    }
}

impl<'s, 'c> Drop for CallHoldReplay<'s, 'c> {
    fn drop(&mut self) {
        // Dropping a still-owned hold or an unfinished unwind must not release
        // its row or let a later replay use it. Final reconciliation is still
        // permitted after an explicitly completed terminal chain.
        if self.depth != 0 || (self.unwinding.is_some() && !self.finished) {
            self.slots
                .poison(super::super::machine::conformance::Incomplete::InvalidState);
        }
    }
}

/// A bounded local slot replay. Successful transitions only establish local
/// consistency; the caller must first authenticate each intent against the
/// validated operation template and later reconcile all rows with the carrier.
struct SlotReplay<'c> {
    carrier: Option<&'c super::carrier::N1CarrierV1>,
    last_carrier_event: Option<usize>,
    carrier_failed: bool,
    shared: Option<&'c ReplayClaim<'c>>,
    construction_work: Option<&'c dyn Fn(usize) -> bool>,
    attempt: Option<super::super::machine::conformance::n1::ReplayCorrelation>,
    slots: [SlotShadow; 16],
    // These are local replay provenance, never carrier fields or events.
    row_serial: [u64; 16],
    terminal_rows: [Option<SlotShadow>; 16],
    history_failed: bool,
    // Local replay phase, never serialized as a carrier field or event.
    execution_stopped: bool,
    used: usize,
    // Sorted by the complete semantic key, never by reusable carrier row.
    // Comparisons and shifted entries are debited to the invocation budget.
    generations: Vec<(u32, u32, u16, u32, u32)>,
    reserved_bytes: usize,
    storage_limit: usize,
    initial_work: usize,
    remaining_work: usize,
    incomplete: Option<super::super::machine::conformance::Incomplete>,
}

impl<'c> SlotReplay<'c> {
    fn allow_execution(&mut self) -> bool {
        if self.incomplete().is_some() {
            return false;
        }
        if self.is_execution_stopped() {
            self.poison(super::super::machine::conformance::Incomplete::InvalidState);
            return false;
        }
        true
    }
    fn is_execution_stopped(&self) -> bool {
        self.execution_stopped || self.shared.is_some_and(|claim| claim.execution_stopped())
    }
    /// Latch no further semantic slot/work execution after terminal unwind.
    /// Inspection and final carrier reconciliation remain available.
    fn stop_execution(&mut self) {
        self.execution_stopped = true;
        if let Some(shared) = self.shared {
            shared.stop_execution();
        }
    }

    /// Poison the complete local slot history and its invocation claim.
    /// Preserve an already reported work/storage failure over a later
    /// malformed-event rejection. No rejected history may be reused.
    fn poison(&mut self, fallback: super::super::machine::conformance::Incomplete) {
        let error = self
            .shared
            .and_then(ReplayClaim::failure)
            .or(self.incomplete)
            .unwrap_or(fallback);
        self.history_failed = true;
        if self.incomplete.is_none() {
            self.incomplete = Some(error);
        }
        if let Some(shared) = self.shared {
            shared.fail(error);
        }
    }

    /// Charge the fixed, invocation-local monitor before constructing it.
    /// This counts the monitor itself, not the already charged SlotReplay it
    /// borrows. Repeated constructions are charged monotonically.
    fn charge_hold_storage(&mut self, bytes: usize) -> bool {
        use super::super::machine::conformance::Incomplete;
        if self.incomplete().is_some() {
            return false;
        }
        if self.construction_work.is_some() {
            // The caller's construction account separately owns the hold
            // monitor allocation. Pay initialization before writing it.
            return self.spend(16);
        }
        let Some(total) = self.reserved_bytes.checked_add(bytes) else {
            if let Some(shared) = self.shared {
                shared.required_charge_overflow();
            }
            self.poison(Incomplete::Work);
            return false;
        };
        if total > self.storage_limit {
            if let Some(shared) = self.shared {
                let _ = shared.charge_storage(bytes);
            }
            self.poison(Incomplete::UncoveredState);
            return false;
        }
        if let Some(shared) = self.shared {
            if let Err(error) = shared.charge_storage(bytes) {
                self.poison(error);
                return false;
            }
        }
        self.reserved_bytes = total;
        true
    }

    /// The sole eligibility predicate for a call-result hold. The shadow and
    /// terminal witness are advanced by this same local replay, never supplied
    /// by a producer or peer. This does not authenticate an incomplete driver.
    fn free_for_hold(&mut self, index: u16) -> Option<HoldRowSnapshot> {
        if self.history_failed || self.incomplete().is_some() {
            return None;
        }
        let work = self.generations.len().checked_add(1)?;
        if !self.spend(work) {
            return None;
        }
        let index = usize::from(index);
        let row = *self.slots.get(index)?;
        let serial = *self.row_serial.get(index)?;
        match row.state {
            0 if row == SlotShadow::default()
                && serial == 0
                && self.terminal_rows[index].is_none() =>
            {
                ()
            }
            4 | 5
                if serial != 0
                    && self.terminal_rows[index] == Some(row)
                    && row.generation != 0
                    && row.activation != 0
                    && row.activation != u32::MAX
                    && self
                        .generations
                        .binary_search_by_key(
                            &(row.owner, row.subject, row.role, row.activation),
                            |&(owner, subject, role, activation, _)| {
                                (owner, subject, role, activation)
                            },
                        )
                        .ok()
                        .is_some_and(|i| self.generations[i].4 >= row.generation) =>
            {
                ()
            }
            _ => return None,
        }
        Some(HoldRowSnapshot { row, serial })
    }

    fn observation(&self, index: u16) -> Option<SlotObservation> {
        if self.incomplete().is_some() {
            return None;
        }
        let slot = self.slots.get(usize::from(index))?;
        Some(SlotObservation {
            owner: slot.owner,
            subject: slot.subject,
            role: slot.role,
            state: slot.state,
            kind: slot.kind,
            mask: slot.mask,
            nominal: slot.nominal,
            activation: slot.activation,
            generation: slot.generation,
            payload0: slot.payload0,
            payload1: slot.payload1,
        })
    }

    /// Derive the next reserve generation solely from the source-validated
    /// semantic site and this invocation's own prior generation table. The
    /// resulting context is a replay input, not a slot write or a seal.
    fn prepare_reserve_generation(
        &mut self,
        plan: &super::plan::NativePlanV1<'_>,
        operation: usize,
        template_index: usize,
        context: &mut OperandContext,
    ) -> bool {
        use super::plan::{ActivationSource, EventKind, EventOperand as O, SlotAction, SlotRole};
        let Some(step) = plan
            .operations
            .get(operation)
            .and_then(|op| op.facts.as_ref())
            .and_then(|facts| facts.template.get(template_index))
        else {
            return false;
        };
        if step.kind != EventKind::SlotWrite || step.slot_action != Some(SlotAction::Reserve) {
            return true;
        }
        let Some(color) = step.destination_slot.filter(|slot| *slot < 16) else {
            return false;
        };
        let (role, subject, nominal) = match (&step.payload0, &step.payload1) {
            (O::Pack32_16_16(generation, role, state), O::Pack32(subject, nominal)) => {
                if generation.as_ref() != &O::NextSlotGeneration(color)
                    || state.as_ref() != &O::Constant(1)
                {
                    return false;
                }
                match (role.as_ref(), subject.as_ref(), nominal.as_ref()) {
                    (O::Constant(role), O::Constant(subject), O::Constant(nominal)) => {
                        (*role, *subject, *nominal)
                    }
                    _ => return false,
                }
            }
            _ => return false,
        };
        if !self.spend(plan.operations.len()) {
            return false;
        }
        let Some(count) = plan.operations.iter().try_fold(0usize, |n, op| {
            n.checked_add(op.facts.as_ref().map_or(0, |facts| facts.slots.len()))
        }) else {
            return false;
        };
        let Some(charge) = count.checked_add(17) else {
            return false;
        };
        if !self.spend(charge) {
            return false;
        }
        let tag = |role| match role {
            SlotRole::Parameter => 1,
            SlotRole::Local => 2,
            SlotRole::Expression => 3,
            SlotRole::RecordBuild => 4,
            SlotRole::CallArgument => 5,
            SlotRole::CallResult => 6,
            SlotRole::ReturnDelivery => 7,
            SlotRole::TrapOperand => 8,
            SlotRole::ControlValue => 9,
        };
        let mut sites = plan
            .operations
            .iter()
            .filter_map(|op| op.facts.as_ref())
            .flat_map(|facts| facts.slots.iter())
            .filter(|site| {
                site.color == color
                    && tag(site.role) == role
                    && u64::from(site.subject) == subject
                    && u64::from(site.nominal_type) == nominal
            });
        let Some(site) = sites.next() else {
            return false;
        };
        if sites.next().is_some() {
            return false;
        }
        let activation = if site.operation == operation {
            match site.activation {
                ActivationSource::Current => context.activation,
                ActivationSource::Parent => context.parent_activation,
                ActivationSource::Child => context.child_activation,
            }
        } else if site.role == SlotRole::CallResult && site.activation == ActivationSource::Current
        {
            context.parent_activation
        } else {
            None
        }
        .and_then(|value| u32::try_from(value).ok());
        let Some(activation) = activation.filter(|value| *value != 0 && *value != u32::MAX) else {
            return false;
        };
        let Ok(owner) = u32::try_from(site.owner_function.0) else {
            return false;
        };
        let Ok(role) = u16::try_from(role) else {
            return false;
        };
        let key = (owner, site.subject, role, activation);
        let prior = self
            .generations
            .binary_search_by_key(&key, |&(o, s, r, a, _)| (o, s, r, a))
            .ok()
            .map(|index| self.generations[index].4)
            .unwrap_or(0);
        let Some(next) = prior.checked_add(1) else {
            return false;
        };
        context.next_slot_generation[usize::from(color)] = Some(u64::from(next));
        true
    }

    /// Preserve the exact replayed before/after state, including transfer
    /// source metadata and reused-row generations. The eventual caller must
    /// charge any retained projections to its shared observation budget.
    fn apply_observed(
        &mut self,
        event: &super::carrier::N1EventV1,
        intent: SlotIntent,
    ) -> Option<SlotTransition> {
        if !self.allow_execution() {
            return None;
        }
        let (source, destination) = match intent {
            SlotIntent::Reserve { slot, .. }
            | SlotIntent::Write { slot, .. }
            | SlotIntent::Vacate { slot } => (None, slot),
            SlotIntent::Transfer {
                source,
                destination,
                ..
            } => (Some(source), destination),
        };
        let source_before = match source {
            Some(index) => Some(self.observation(index)?),
            None => None,
        };
        let destination_before = self.observation(destination)?;
        if !self.apply(event, intent) {
            return None;
        }
        Some(SlotTransition {
            sequence: event.sequence,
            source,
            destination,
            source_before,
            source_after: match source {
                Some(index) => Some(self.observation(index)?),
                None => None,
            },
            destination_before,
            destination_after: self.observation(destination)?,
        })
    }

    /// Project only an indexed record of the same prechecked carrier. The
    /// enclosing driver must derive the occurrence, step and context from its
    /// own prior replay; this method does not elevate them into authority.
    pub(super) fn apply_carrier_slot(
        &mut self,
        precheck: &CarrierReplayPrecheck<'c, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        event_index: usize,
        operation: usize,
        template_index: usize,
        context: &OperandContext,
    ) -> Option<SlotTransition> {
        if self.carrier_failed || !self.allow_execution() {
            return None;
        }
        // Constructor field PARTIAL and VACATE both require the FA6 ordered
        // path. Other operation-owned vacancies retain their existing route.
        let op = validated.plan().operations.get(operation);
        let action = op
            .and_then(|item| item.facts.as_ref())
            .and_then(|facts| facts.template.get(template_index))
            .and_then(|step| step.slot_action);
        let constructor = op
            .and_then(|item| item.expression.as_ref())
            .is_some_and(|expr| matches!(&expr.kind, crate::hir::ExprKind::RecordConstruct { .. }));
        let fa6_only = fa6_slot_requires_ordered_path(constructor, action);
        // Assignment mutation and its source vacancy must use an ordered
        // two-row path. A destination-only generic write cannot prove that
        // the changed field came from the live RHS generation.
        let assignment =
            op.and_then(|item| item.facts.as_ref())
                .is_some_and(|facts| {
                    facts.template.iter().any(|step| {
                        step.slot_action == Some(super::plan::SlotAction::InPlaceMutation)
                    })
                });
        let assignment_only = assignment_requires_ordered_path(assignment, action);
        let result = if fa6_only || assignment_only {
            None
        } else {
            self.apply_carrier_slot_inner(
                precheck,
                validated,
                event_index,
                operation,
                template_index,
                context,
            )
        };
        if result.is_none() {
            self.carrier_failed = true;
            if let Some(shared) = self.shared {
                shared.fail(
                    self.incomplete
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        result
    }

    /// Apply a carrier PARTIAL only after the FA6 live-source and following
    /// vacancy check. This does not consume the VACATE or finish replay; the
    /// enclosing ordered driver must still do both before any view can seal.
    fn apply_carrier_fa6_partial(
        &mut self,
        precheck: &CarrierReplayPrecheck<'c, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        work: &WorkReplay<'_>,
        constructor_work: u32,
        ordinal: u16,
        template_index: usize,
        event_index: usize,
        context: &OperandContext,
    ) -> Option<SlotTransition> {
        if self.carrier_failed || !self.allow_execution() {
            return None;
        }
        let result = if fa6_carrier_pair_matches(
            precheck,
            validated,
            work,
            self,
            constructor_work,
            ordinal,
            template_index,
            event_index,
            context,
        ) {
            let operation = precheck.events.get(event_index)?.operation as usize;
            self.apply_carrier_slot_inner(
                precheck,
                validated,
                event_index,
                operation,
                template_index,
                context,
            )
        } else {
            None
        };
        if result.is_none() {
            self.carrier_failed = true;
            if let Some(shared) = self.shared {
                shared.fail(
                    self.incomplete
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        result
    }

    fn apply_carrier_slot_inner(
        &mut self,
        precheck: &CarrierReplayPrecheck<'c, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        event_index: usize,
        operation: usize,
        template_index: usize,
        context: &OperandContext,
    ) -> Option<SlotTransition> {
        if !self.allow_execution() || !std::ptr::eq(precheck.plan, validated.plan()) {
            return None;
        }
        match self.carrier {
            Some(carrier) if !std::ptr::eq(carrier, precheck.carrier) => return None,
            None if self.used != 0 || !self.generations.is_empty() => return None,
            None => self.carrier = Some(precheck.carrier),
            Some(_) => (),
        }
        if self
            .last_carrier_event
            .is_some_and(|prior| event_index <= prior)
        {
            return None;
        }
        let event = precheck.events.get(event_index)?;
        if event.sequence != event_index as u64
            || !template_operands_match(
                validated.plan(),
                operation,
                template_index,
                event,
                context,
                self,
            )
        {
            return None;
        }
        let result =
            self.apply_template_observed(validated, operation, template_index, event, context)?;
        self.last_carrier_event = Some(event_index);
        Some(result)
    }

    /// Derive a slot transition from this operation's validated template,
    /// rather than accepting a caller-supplied slot action. Selection of the
    /// exact occurrence/step and derivation of activation context are still
    /// the enclosing local replay's obligations.
    fn apply_template_observed(
        &mut self,
        plan: &super::plan::ValidatedPlan<'_, '_>,
        operation: usize,
        template_index: usize,
        event: &super::carrier::N1EventV1,
        context: &OperandContext,
    ) -> Option<SlotTransition> {
        use super::plan::{EventKind, SlotAction, Transfer};
        if !self.allow_execution() {
            return None;
        }
        let plan = plan.plan();
        let facts = plan.operations.get(operation)?.facts.as_ref()?;
        let step = facts.template.get(template_index)?;
        if !template_item_matches(plan, operation, template_index, event) {
            return None;
        }
        match step.kind {
            EventKind::SlotWrite if step.slot_action == Some(SlotAction::Reserve) => {
                let destination = step.destination_slot?;
                let before = self.observation(destination)?;
                if !self.reserve_from_plan(plan, operation, template_index, event, context) {
                    return None;
                }
                Some(SlotTransition {
                    sequence: event.sequence,
                    source: None,
                    destination,
                    source_before: None,
                    source_after: None,
                    destination_before: before,
                    destination_after: self.observation(destination)?,
                })
            }
            EventKind::SlotWrite => {
                let intent = match step.slot_action? {
                    SlotAction::Partial => SlotIntent::Write {
                        slot: step.destination_slot?,
                        partial: true,
                        mask: step.mask_after,
                        field_mutation: None,
                    },
                    SlotAction::Available => SlotIntent::Write {
                        slot: step.destination_slot?,
                        partial: false,
                        mask: step.mask_after,
                        field_mutation: None,
                    },
                    SlotAction::InPlaceMutation => SlotIntent::Write {
                        slot: step.destination_slot?,
                        partial: false,
                        mask: step.mask_after,
                        field_mutation: Some(u8::try_from(step.detail).ok()?),
                    },
                    SlotAction::Vacate => SlotIntent::Vacate {
                        slot: step.source_slot?,
                    },
                    SlotAction::Reserve => return None,
                };
                self.apply_observed(event, intent)
            }
            EventKind::SlotTransfer => self.apply_observed(
                event,
                SlotIntent::Transfer {
                    source: step.source_slot?,
                    destination: step.destination_slot?,
                    move_value: match step.transfer? {
                        Transfer::Copy => false,
                        Transfer::Move => true,
                    },
                },
            ),
            _ => None,
        }
    }
    /// Allocate the bounded generation ledger before replay so allocation
    /// failure cannot be mislabeled as a malformed semantic event.
    pub(super) fn new(
        storage_budget: usize,
        work_budget: usize,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        Self::new_inner(storage_budget, work_budget, None)
    }
    fn new_inner(
        storage_budget: usize,
        work_budget: usize,
        claim: Option<&ReplayClaim<'_>>,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        if work_budget == 0 {
            if let Some(claim) = claim {
                claim.charge_work(1)?;
            }
            return Err(Incomplete::Work);
        }
        let overflow = || claim.map_or(Incomplete::Work, ReplayClaim::required_charge_overflow);
        // Include all fixed fields, not only the three embedded arrays.
        // The generation Vec's allocated elements are charged separately.
        let shadow_bytes = std::mem::size_of::<Self>();
        let expected = super::carrier::EVENT_CAPACITY
            .checked_mul(std::mem::size_of::<(u32, u32, u16, u32, u32)>())
            .and_then(|n| n.checked_add(shadow_bytes))
            .ok_or_else(overflow)?;
        if let Some(claim) = claim {
            claim.preflight_storage(expected)?;
        }
        if expected > storage_budget {
            return Err(Incomplete::UncoveredState);
        }
        let mut generations = Vec::new();
        generations
            .try_reserve_exact(super::carrier::EVENT_CAPACITY)
            .map_err(|_| Incomplete::Allocation)?;
        let actual = generations
            .capacity()
            .checked_mul(std::mem::size_of::<(u32, u32, u16, u32, u32)>())
            .and_then(|n| n.checked_add(shadow_bytes))
            .ok_or_else(overflow)?;
        if let Some(claim) = claim {
            claim.preflight_storage(actual)?;
        }
        if actual > storage_budget {
            return Err(Incomplete::UncoveredState);
        }
        Ok(Self::from_generations(
            generations,
            actual,
            storage_budget,
            work_budget,
            None,
        ))
    }

    fn from_generations(
        generations: Vec<(u32, u32, u16, u32, u32)>,
        reserved_bytes: usize,
        storage_limit: usize,
        initial_work: usize,
        construction_work: Option<&'c dyn Fn(usize) -> bool>,
    ) -> Self {
        Self {
            carrier: None,
            last_carrier_event: None,
            carrier_failed: false,
            shared: None,
            attempt: None,
            construction_work,
            slots: [SlotShadow::default(); 16],
            row_serial: [0; 16],
            terminal_rows: [None; 16],
            history_failed: false,
            execution_stopped: false,
            used: 0,
            generations,
            reserved_bytes,
            storage_limit,
            initial_work,
            remaining_work: initial_work,
            incomplete: None,
        }
    }

    pub(super) fn with_shared(
        shared: &'c ReplayClaim<'c>,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        if let Some(error) = shared.failure() {
            return Err(error);
        }
        if shared.execution_stopped() {
            let error = super::super::machine::conformance::Incomplete::InvalidState;
            shared.fail(error);
            return Err(error);
        }
        let (work, storage) = shared.remaining();
        let mut result = Self::new_inner(storage, work, Some(shared)).map_err(|error| {
            shared.fail(error);
            shared.failure().unwrap_or(error)
        })?;
        shared.charge_storage(result.reserved_bytes)?;
        result.shared = Some(shared);
        result.attempt = shared.attempt_identity();
        Ok(result)
    }

    /// The full local validator must charge these amounts to its own shared
    /// observation budget and preserve Incomplete rather than call it malformed.
    pub(super) fn resources(&self) -> (usize, usize) {
        (self.reserved_bytes, self.initial_work - self.remaining_work)
    }
    pub(super) fn incomplete(&self) -> Option<super::super::machine::conformance::Incomplete> {
        self.shared
            .and_then(ReplayClaim::failure)
            .or(self.incomplete)
            .or_else(|| {
                (self.carrier_failed || self.history_failed)
                    .then_some(super::super::machine::conformance::Incomplete::InvalidState)
            })
    }
    fn spend(&mut self, amount: usize) -> bool {
        if self.incomplete().is_some() {
            return false;
        }
        if let Some(charge) = self.construction_work {
            if charge(amount) {
                return true;
            }
            self.incomplete = Some(super::super::machine::conformance::Incomplete::Work);
            return false;
        }
        match self.remaining_work.checked_sub(amount) {
            Some(remaining) => {
                if let Some(shared) = self.shared {
                    if let Err(error) = shared.charge_work(amount) {
                        self.incomplete = Some(error);
                        return false;
                    }
                }
                self.remaining_work = remaining;
                true
            }
            None => {
                let error = super::super::machine::conformance::Incomplete::Work;
                self.incomplete = Some(error);
                if let Some(shared) = self.shared {
                    let _ = shared.charge_work(amount);
                }
                false
            }
        }
    }

    /// Reconcile every retained row and the used-prefix census. This is only
    /// meaningful after the caller has independently authenticated every slot
    /// intent and replayed the whole complete history.
    pub(super) fn matches_carrier(&mut self, carrier: &super::carrier::N1CarrierV1) -> bool {
        let ok = self.matches_carrier_inner(carrier);
        if !ok {
            self.carrier_failed = true;
            if let Some(shared) = self.shared {
                shared.fail(
                    self.incomplete
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        ok
    }
    fn matches_carrier_inner(&mut self, carrier: &super::carrier::N1CarrierV1) -> bool {
        if self.history_failed {
            return false;
        }
        if self.carrier_failed
            || self.incomplete.is_some()
            || self.shared.is_some_and(|budget| budget.failure().is_some())
            || carrier.header.used_slots as usize != self.used
        {
            return false;
        }
        match self.carrier {
            Some(bound) if !std::ptr::eq(bound, carrier) => return false,
            None if self.used != 0 || !self.generations.is_empty() => return false,
            _ => (),
        }
        if !self.spend(16) {
            return false;
        }
        self.slots.iter().zip(carrier.slots.iter()).all(|(s, c)| {
            s.owner == c.owner_function
                && s.subject == c.subject
                && s.role == c.role
                && s.state == c.state
                && s.kind == c.kind
                && s.mask == c.field_mask
                && s.nominal == c.nominal_type
                && s.activation == c.activation
                && s.generation == c.generation
                && c.reserved_flags == 0
                && s.payload0 == c.payload0
                && s.payload1 == c.payload1
        })
    }

    /// Derive a reserve transition from one selected plan template, its unique
    /// colored semantic site, and independently replayed activation state.
    /// This does not select the occurrence, validate prior cuts, or seal a
    /// view. In particular an ambiguous color/site fails closed.
    fn reserve_from_plan(
        &mut self,
        plan: &super::plan::NativePlanV1<'_>,
        operation: usize,
        template_index: usize,
        event: &super::carrier::N1EventV1,
        context: &OperandContext,
    ) -> bool {
        use super::plan::{
            ActivationSource, EventKind, EventOperand, GenerationRule, SlotAction, SlotRole,
            SlotValueKind,
        };
        let Some(facts) = plan
            .operations
            .get(operation)
            .and_then(|op| op.facts.as_ref())
        else {
            return false;
        };
        let Some(step) = facts.template.get(template_index) else {
            return false;
        };
        if step.kind != EventKind::SlotWrite
            || step.slot_action != Some(SlotAction::Reserve)
            || !template_item_matches(plan, operation, template_index, event)
            || evaluate_operand(&step.activation, context, self, 0)
                != Some(u64::from(event.activation))
        {
            return false;
        }
        let Some(color) = step.destination_slot else {
            return false;
        };
        let Some(scan) = plan
            .operations
            .len()
            .checked_add(plan.relationships.len())
            .and_then(|n| n.checked_add(32))
        else {
            self.incomplete = Some(super::super::machine::conformance::Incomplete::Work);
            return false;
        };
        if !self.spend(scan) {
            return false;
        }
        let Some(site_count) = plan.operations.iter().try_fold(0usize, |count, op| {
            count.checked_add(op.facts.as_ref().map_or(0, |facts| facts.slots.len()))
        }) else {
            return false;
        };
        if site_count > super::carrier::EVENT_CAPACITY || !self.spend(site_count.saturating_add(17))
        {
            return false;
        }
        let role_tag = |role| match role {
            SlotRole::Parameter => 1,
            SlotRole::Local => 2,
            SlotRole::Expression => 3,
            SlotRole::RecordBuild => 4,
            SlotRole::CallArgument => 5,
            SlotRole::CallResult => 6,
            SlotRole::ReturnDelivery => 7,
            SlotRole::TrapOperand => 8,
            SlotRole::ControlValue => 9,
        };
        let declared_role = match &step.payload0 {
            EventOperand::Pack32_16_16(_, role, state) => match (role.as_ref(), state.as_ref()) {
                (EventOperand::Constant(role), EventOperand::Constant(1)) => {
                    u16::try_from(*role).ok()
                }
                _ => None,
            },
            _ => None,
        };
        let Some(declared_role) = declared_role else {
            return false;
        };
        let declared_identity = match &step.payload1 {
            EventOperand::Pack32(subject, nominal) => match (subject.as_ref(), nominal.as_ref()) {
                (EventOperand::Constant(subject), EventOperand::Constant(nominal)) => {
                    Some((*subject, *nominal))
                }
                _ => None,
            },
            _ => None,
        };
        let Some((declared_subject, declared_nominal)) = declared_identity else {
            return false;
        };
        let mut candidates = plan
            .operations
            .iter()
            .filter_map(|op| op.facts.as_ref())
            .flat_map(|facts| facts.slots.iter())
            .filter(|site| {
                site.color == color
                    && role_tag(site.role) == declared_role
                    && u64::from(site.subject) == declared_subject
                    && u64::from(site.nominal_type) == declared_nominal
            });
        let Some(site) = candidates.next() else {
            return false;
        };
        if candidates.next().is_some() {
            return false;
        }
        let Some(owner) = u32::try_from(site.owner_function.0).ok() else {
            return false;
        };
        let role = role_tag(site.role);
        let kind = match site.value_kind {
            SlotValueKind::Bool => 1,
            SlotValueKind::Range => 2,
            SlotValueKind::State => 3,
            SlotValueKind::WideSigned => 4,
        };
        let activation = if site.operation == operation {
            match site.activation {
                ActivationSource::Current => context.activation,
                ActivationSource::Parent => context.parent_activation,
                ActivationSource::Child => context.child_activation,
            }
        } else {
            // A successful callee Return writes the caller Call's result
            // generation; no duplicate semantic site is manufactured. The
            // approved call→entry relationship and return operation must be
            // exact, and the target activation is the caller's actual parent.
            let Some(reserver) = plan.operations.get(operation) else {
                return false;
            };
            let Some(producer) = plan.operations.get(site.operation) else {
                return false;
            };
            if site.role != SlotRole::CallResult
                || site.activation != ActivationSource::Current
                || producer.function != site.owner_function
                || reserver.role != super::plan::PlanRole::Terminator
            {
                return false;
            }
            let Some(callee) = plan.executable.function(reserver.function).ok() else {
                return false;
            };
            let Some((_, block)) = callee.blocks().find(|(id, _)| *id == reserver.block) else {
                return false;
            };
            if !matches!(block.terminator(), crate::mir::Terminator::Return { .. }) {
                return false;
            }
            let mut entries = plan.relationships.iter().filter(|row| {
                row.parent_operation as usize == site.operation
                    && row.producer_operation as usize == site.operation
                    && row.operand_ordinal == u16::MAX
                    && plan
                        .operations
                        .get(row.operation as usize)
                        .is_some_and(|entry| {
                            entry.role == super::plan::PlanRole::Entry
                                && entry.function == reserver.function
                        })
            });
            if entries.next().is_none() || entries.next().is_some() {
                return false;
            }
            context.parent_activation
        }
        .and_then(|id| u32::try_from(id).ok());
        let Some(activation) = activation.filter(|id| *id != 0 && *id != u32::MAX) else {
            return false;
        };
        let key = (owner, site.subject, role, activation);
        let prior = self
            .generations
            .binary_search_by_key(&key, |&(o, s, r, a, _)| (o, s, r, a))
            .ok()
            .map(|index| self.generations[index].4);
        if site.generation == GenerationRule::FirstForSemanticIdentity && prior.is_some() {
            return false;
        }
        let Some(generation) = prior.unwrap_or(0).checked_add(1) else {
            return false;
        };
        self.apply(
            event,
            SlotIntent::Reserve {
                slot: color,
                owner,
                subject: site.subject,
                role,
                kind,
                nominal: site.nominal_type,
                activation,
                generation,
            },
        )
    }

    fn lifecycle(slot: &mut SlotShadow) -> bool {
        match slot.lifecycle.checked_add(1) {
            Some(n) if n <= 5 => {
                slot.lifecycle = n;
                true
            }
            _ => false,
        }
    }

    fn valid_value(slot: &SlotShadow) -> bool {
        // FA2-R1 reserves WIDE_SIGNED for the retained trap operand; ordinary
        // arithmetic widening never reclassifies a source or result slot.
        if (slot.role == 8) != (slot.kind == 4) {
            return false;
        }
        match slot.kind {
            1 => {
                slot.nominal == 0xffff_fffe
                    && slot.mask == 0
                    && slot.payload0 <= 1
                    && slot.payload1 == 0
            }
            2 => {
                (slot.nominal <= 2 || (slot.nominal == 0xffff_fffd && slot.role == 3))
                    && slot.mask == 0
                    && slot.payload1 == 0
            }
            3 => {
                slot.nominal == 0x8000_0000
                    && slot.mask & !3 == 0
                    && (slot.mask & 1 != 0 || slot.payload0 == 0)
                    && (slot.mask & 2 != 0 || slot.payload1 == 0)
            }
            4 => slot.role == 8 && slot.nominal <= 2 && slot.mask == 0,
            _ => false,
        }
    }

    /// On failure the caller must discard this replay, not use partial shadow
    /// state as a valid view. Carrier bytes are never mutated by this method.
    fn apply(&mut self, event: &super::carrier::N1EventV1, intent: SlotIntent) -> bool {
        if self.incomplete().is_some() {
            return false;
        }
        if self.is_execution_stopped() {
            self.poison(super::super::machine::conformance::Incomplete::InvalidState);
            return false;
        }
        let (first, second) = match intent {
            SlotIntent::Reserve { slot, .. }
            | SlotIntent::Write { slot, .. }
            | SlotIntent::Vacate { slot } => (slot, None),
            SlotIntent::Transfer {
                source,
                destination,
                ..
            } => (source, Some(destination)),
        };
        // Preflight before mutation: no serial may wrap and no out-of-range
        // row can be allowed to acquire a provenance witness.
        if self
            .row_serial
            .get(usize::from(first))
            .and_then(|n| n.checked_add(1))
            .is_none()
            || second.is_some_and(|slot| {
                self.row_serial
                    .get(usize::from(slot))
                    .and_then(|n| n.checked_add(1))
                    .is_none()
            })
        {
            self.poison(super::super::machine::conformance::Incomplete::InvalidState);
            return false;
        }
        if !self.apply_inner(event, intent) {
            self.poison(super::super::machine::conformance::Incomplete::InvalidState);
            return false;
        }
        for index in [Some(first), second].into_iter().flatten() {
            let index = usize::from(index);
            self.row_serial[index] += 1;
            self.terminal_rows[index] = match intent {
                SlotIntent::Vacate { slot } if usize::from(slot) == index => {
                    Some(self.slots[index])
                }
                SlotIntent::Transfer {
                    source,
                    move_value: true,
                    ..
                } if usize::from(source) == index => Some(self.slots[index]),
                _ => None,
            };
        }
        true
    }

    fn apply_inner(&mut self, event: &super::carrier::N1EventV1, intent: SlotIntent) -> bool {
        if !self.spend(1) {
            return false;
        }
        match intent {
            SlotIntent::Reserve {
                slot,
                owner,
                subject,
                role,
                kind,
                nominal,
                activation,
                generation,
            } => {
                let index = slot as usize;
                if index >= self.slots.len()
                    || event.kind != 7
                    || event.subject != (u32::from(slot) | (1 << 16))
                    || generation == 0
                    || activation == 0
                    || activation == u32::MAX
                    || !(1..=9).contains(&role)
                    || !(1..=4).contains(&kind)
                    || event.payload0
                        != (u64::from(generation) | (u64::from(role) << 32) | (1u64 << 48))
                    || event.payload1 != (u64::from(subject) | (u64::from(nominal) << 32))
                    || !matches!(self.slots[index].state, 0 | 4 | 5)
                {
                    return false;
                }
                let row = SlotShadow {
                    owner,
                    subject,
                    role,
                    state: 1,
                    kind,
                    mask: 0,
                    nominal,
                    activation,
                    generation,
                    payload0: 0,
                    payload1: 0,
                    lifecycle: 1,
                    outbound: 0,
                };
                if !Self::valid_value(&row) {
                    return false;
                }
                let Some(scan) = self.slots.len().checked_add(17) else {
                    self.incomplete = Some(super::super::machine::conformance::Incomplete::Work);
                    return false;
                };
                if !self.spend(scan) {
                    return false;
                }
                if self.slots.iter().any(|s| {
                    matches!(s.state, 1..=3)
                        && (s.owner, s.subject, s.role, s.activation)
                            == (owner, subject, role, activation)
                }) {
                    return false;
                }
                let key = (owner, subject, role, activation);
                let prior = self
                    .generations
                    .binary_search_by_key(&key, |&(o, s, r, a, _)| (o, s, r, a));
                let next = match prior {
                    Ok(i) => match self.generations[i].4.checked_add(1) {
                        Some(value) => value,
                        None => return false,
                    },
                    Err(_) => 1,
                };
                if generation != next {
                    return false;
                }
                match prior {
                    Ok(i) => self.generations[i].4 = generation,
                    Err(i) => {
                        if self.generations.len()
                            == self
                                .generations
                                .capacity()
                                .min(super::carrier::EVENT_CAPACITY)
                        {
                            return false;
                        }
                        let shifted = self.generations.len() - i;
                        if !self.spend(shifted) {
                            return false;
                        }
                        self.generations
                            .insert(i, (owner, subject, role, activation, generation));
                    }
                }
                self.slots[index] = row;
                self.used = self.used.max(index + 1);
                true
            }
            SlotIntent::Write {
                slot,
                partial,
                mask,
                field_mutation,
            } => {
                let index = slot as usize;
                let action = if partial { 2 } else { 3 };
                if index >= self.slots.len()
                    || event.kind != 7
                    || event.subject != (u32::from(slot) | (action << 16))
                {
                    return false;
                }
                let row = &mut self.slots[index];
                if let Some(field) = field_mutation {
                    if partial
                        || row.state != 3
                        || row.kind != 3
                        || row.role != 2
                        || mask != row.mask
                        || field > 1
                        || (field == 0 && event.payload1 != row.payload1)
                        || (field == 1 && event.payload0 != row.payload0)
                    {
                        return false;
                    }
                } else if !matches!(row.state, 1 | 2) || !Self::lifecycle(row) {
                    return false;
                }
                if partial {
                    if row.kind != 3
                        || mask & row.mask != row.mask
                        || (mask ^ row.mask).count_ones() != 1
                        || (row.mask & 1 != 0 && event.payload0 != row.payload0)
                        || (row.mask & 2 != 0 && event.payload1 != row.payload1)
                    {
                        return false;
                    }
                } else if row.kind == 3 {
                    if mask != 3
                        || (row.state == 2
                            && (mask != row.mask
                                || event.payload0 != row.payload0
                                || event.payload1 != row.payload1))
                    {
                        return false;
                    }
                }
                row.state = if partial { 2 } else { 3 };
                row.mask = mask;
                row.payload0 = event.payload0;
                row.payload1 = event.payload1;
                Self::valid_value(row)
            }
            SlotIntent::Vacate { slot } => {
                let index = slot as usize;
                if index >= self.slots.len()
                    || event.kind != 7
                    || event.subject != (u32::from(slot) | (4 << 16))
                    || event.payload0 != 0
                    || event.payload1 != 0
                {
                    return false;
                }
                let row = &mut self.slots[index];
                if row.state != 3 || !Self::lifecycle(row) {
                    return false;
                }
                row.state = 5;
                // FC6 VACATE writes the zero payload represented by the
                // retained event; stale values must not survive as slot data.
                row.payload0 = 0;
                row.payload1 = 0;
                true
            }
            SlotIntent::Transfer {
                source,
                destination,
                move_value,
            } => {
                let si = source as usize;
                let di = destination as usize;
                if si >= self.slots.len()
                    || di >= self.slots.len()
                    || si == di
                    || event.kind != 8
                    || event.subject != (u32::from(source) | (u32::from(destination) << 16))
                {
                    return false;
                }
                let src = self.slots[si];
                let dst = self.slots[di];
                let transfer_kind = if move_value { 2u64 } else { 1u64 };
                if src.state != 3
                    || dst.state != 1
                    || src.kind != dst.kind
                    || src.nominal != dst.nominal
                    || event.payload0
                        != (u64::from(src.generation) | (u64::from(dst.generation) << 32))
                    || event.payload1 != (u64::from(dst.activation) | (transfer_kind << 32))
                    || !Self::valid_value(&src)
                    || src.outbound >= 2
                {
                    return false;
                }
                let mut source_row = src;
                let mut destination_row = dst;
                if !Self::lifecycle(&mut source_row) || !Self::lifecycle(&mut destination_row) {
                    return false;
                }
                source_row.outbound += 1;
                if move_value {
                    source_row.state = 4;
                }
                destination_row.state = 3;
                destination_row.mask = src.mask;
                destination_row.payload0 = src.payload0;
                destination_row.payload1 = src.payload1;
                self.slots[si] = source_row;
                self.slots[di] = destination_row;
                true
            }
        }
    }
}

fn signed_trap_value(low: u64, high: u64) -> i128 {
    ((u128::from(high) << 64) | u128::from(low)) as i128
}

/// Necessary FA2-R1 check of an actual retained raw literal slot against its
/// own approved plan operation. This does not validate event history or issue
/// an N1 view; callers must prove the slot's complete planned lifecycle.
pub(super) fn raw_literal_slot_matches_operation(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation_index: usize,
    slot: &super::carrier::N1SlotV1,
) -> bool {
    use crate::hir::{ExprKind, ExprType};

    let Some(operation) = validated.plan().operations.get(operation_index) else {
        return false;
    };
    let Some(expression) = operation.expression.as_ref() else {
        return false;
    };
    let ExprKind::IntegerLiteral(value) = &expression.kind else {
        return false;
    };
    if expression.ty != ExprType::IntegerLiteral {
        return false;
    }
    let Ok(owner) = u32::try_from(operation.function.0) else {
        return false;
    };
    let Ok(subject) = u32::try_from(operation_index) else {
        return false;
    };
    slot.owner_function == owner
        && slot.subject == subject
        && slot.role == 3
        && slot.state == 3
        && slot.kind == 2
        && slot.nominal_type == 0xffff_fffd
        && slot.field_mask == 0
        && slot.payload0 == (*value as u64)
        && slot.payload1 == 0
        && slot.activation != 0
        && slot.activation != u32::MAX
        && slot.generation != 0
        && slot.reserved_flags == 0
}

/// Necessary check for a formed range literal, kept distinct from Raw(i64).
/// The original expression supplies the nominal range; its numeric value
/// alone never manufactures a range identity.
pub(super) fn formed_literal_slot_matches_operation(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation_index: usize,
    slot: &super::carrier::N1SlotV1,
) -> bool {
    use crate::hir::{ExprKind, ExprType};

    let Some(operation) = validated.plan().operations.get(operation_index) else {
        return false;
    };
    let Some(expression) = operation.expression.as_ref() else {
        return false;
    };
    let ExprKind::FormedRangeLiteral(value) = &expression.kind else {
        return false;
    };
    let ExprType::Range(range) = expression.ty else {
        return false;
    };
    let Ok(owner) = u32::try_from(operation.function.0) else {
        return false;
    };
    let Ok(subject) = u32::try_from(operation_index) else {
        return false;
    };
    let Ok(nominal) = u32::try_from(range.0) else {
        return false;
    };
    nominal <= 2
        && slot.owner_function == owner
        && slot.subject == subject
        && slot.role == 3
        && slot.state == 3
        && slot.kind == 2
        && slot.nominal_type == nominal
        && slot.field_mask == 0
        && slot.payload0 == (*value as u64)
        && slot.payload1 == 0
        && slot.activation != 0
        && slot.activation != u32::MAX
        && slot.generation != 0
        && slot.reserved_flags == 0
}

/// Necessary native-local trap reconciliation for one retained RANGE_TRAP.
///
/// This deliberately has no peer or interpreter argument. It cannot seal a
/// view: the caller must independently prove admission and nonce association,
/// the arithmetic producer, full event replay, terminal ancestry and census,
/// the actual invocation outcome, and all remaining FA2-R1 guards first.
pub(super) fn native_trap_fragments_consistent(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    carrier: &super::carrier::N1CarrierV1,
    event_index: usize,
) -> bool {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };

    let count = carrier.header.event_count as usize;
    if count > super::carrier::EVENT_CAPACITY || event_index >= count || carrier.header.primary != 3
    {
        return false;
    }
    let event = &carrier.events[event_index];
    if event.kind != 12
        || event.subject == super::carrier::NONE32
        || carrier.header.used_slots as usize > super::carrier::SLOT_CAPACITY
        || event.subject >= carrier.header.used_slots
    {
        return false;
    }
    let Some(slot) = carrier.slots.get(event.subject as usize) else {
        return false;
    };
    let plan = validated.plan();
    let Some(operation) = plan.operations.get(event.operation as usize) else {
        return false;
    };
    let Some(expression) = operation.expression.as_ref() else {
        return false;
    };
    if !matches!(
        &expression.kind,
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            ..
        }
    ) {
        return false;
    }
    let ExprType::Range(range) = expression.ty else {
        return false;
    };
    if range.0 >= plan.executable.program.ranges.len() {
        return false;
    }
    let Ok(function) = u32::try_from(operation.function.0) else {
        return false;
    };
    let Ok(block) = u32::try_from(operation.block.0) else {
        return false;
    };
    let Ok(range_id) = u32::try_from(range.0) else {
        return false;
    };
    if event.function != function
        || event.block != block
        || carrier.header.terminal_function != function
        || carrier.header.terminal_block != block
        || slot.owner_function != function
        || slot.subject != event.operation
        || slot.role != 8
        || slot.state != 3
        || slot.kind != 4
        || slot.nominal_type != range_id
        || slot.field_mask != 0
        || slot.reserved_flags != 0
        || slot.activation == 0
        || slot.activation == u32::MAX
        || slot.activation != event.activation
        || slot.generation == 0
        || slot.payload0 != event.payload0
        || slot.payload1 != event.payload1
        || carrier.header.trap_lo != slot.payload0
        || carrier.header.trap_hi != slot.payload1
    {
        return false;
    }
    let value = signed_trap_value(slot.payload0, slot.payload1);
    let bounds = plan.executable.program.range(range);
    value < i128::from(bounds.min) || value > i128::from(bounds.max)
}

/// Exact structural work fields independently selected from the validated
/// operation template and current replay state. Values are never sourced from
/// a second emitter or a recorded interpreter trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WorkIntent {
    Reached {
        work: u32,
        parent: u32,
        operand: u16,
        arity: u16,
        continuation: u32,
        producer: u32,
    },
    Suspend {
        work: u32,
        next_work: u32,
        next_operation: u32,
        continuation: u32,
        reason: u32,
    },
    Complete {
        work: u32,
        disposition: u32,
        result_slot: u32,
        next_work: u32,
        next_operation: u32,
    },
}

/// Decode linkage claims from one retained event. These claims are not
/// authority: `apply_checked` independently checks the approved relationship,
/// packing, fresh IDs, open parent and selected successor before accepting.
fn decode_work_intent(event: &super::carrier::N1EventV1) -> Option<WorkIntent> {
    Some(match event.kind {
        2 => WorkIntent::Reached {
            work: event.subject,
            parent: event.payload0 as u32,
            operand: (event.payload0 >> 32) as u16,
            arity: (event.payload0 >> 48) as u16,
            continuation: event.payload1 as u32,
            producer: (event.payload1 >> 32) as u32,
        },
        3 => WorkIntent::Suspend {
            work: event.subject,
            next_work: event.payload0 as u32,
            next_operation: (event.payload0 >> 32) as u32,
            continuation: event.payload1 as u32,
            reason: (event.payload1 >> 32) as u32,
        },
        4 => WorkIntent::Complete {
            work: event.subject,
            disposition: event.payload0 as u32,
            result_slot: (event.payload0 >> 32) as u32,
            next_work: event.payload1 as u32,
            next_operation: (event.payload1 >> 32) as u32,
        },
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug)]
struct WorkShadow {
    parent: u32,
    pending: Option<u32>,
    pending_event: Option<super::carrier::N1EventV1>,
    reached_event: super::carrier::N1EventV1,
    // An entry is reached before its frame exists. Assigned only after the
    // checked ACTIVATION_ENTER; not a prediction of a live frame.
    entered_activation: Option<u32>,
    contained_started: bool,
    last_child: Option<ObservedChild>,
    operands: [Option<ObservedChild>; 2],
    selected_target: Option<crate::mir::BasicBlockId>,
    skipped_child: Option<u32>,
    completed: bool,
}

// A fuel gate occurs immediately before its reached record.  The reached
// record is subsequently admitted by WorkReplay; matching only the two
// records to each other would not bind them to the live activation stack.
fn fuel_cut_has_live_owner(
    cut: &super::carrier::N1EventV1,
    reached: &super::carrier::N1EventV1,
    active: u32,
) -> bool {
    cut.kind == 1
        && cut.subject == 1
        && reached.kind == 2
        && cut.sequence.checked_add(1) == Some(reached.sequence)
        && (cut.function, cut.block, cut.operation, cut.activation)
            == (
                reached.function,
                reached.block,
                reached.operation,
                reached.activation,
            )
        && cut.activation == active
}

// FA3 reserves zero for NO_WORK; NONE32 is reserved in operation-ID fields.
fn real_work_identity(work: u32) -> bool {
    work != 0
}

// Storage and stop records occur after the owning work has been reached.
// A callee Entry before ACT_ENTER still belongs to the parent activation.
fn work_event_has_live_owner(
    event: &super::carrier::N1EventV1,
    row: &WorkShadow,
    active: u32,
) -> bool {
    !row.completed
        && row.pending.is_none()
        && (event.function, event.block, event.operation)
            == (
                row.reached_event.function,
                row.reached_event.block,
                row.reached_event.operation,
            )
        && event.activation
            == row
                .entered_activation
                .unwrap_or(row.reached_event.activation)
        && event.activation == active
}

#[derive(Clone, Copy, Debug)]
struct ObservedChild {
    operation: u32,
    ordinal: u16,
    value: SlotObservation,
}

/// Necessary FA6 check over two actual slot records and the *current* local
/// slot state. `child` identifies the independently replayed completed
/// operand; it is never used as a replacement for a vacant source. The caller
/// must derive the field and both slot indices from the validated plan and
/// identify `vacancy` as the next authorized constructor-owned transition.
/// This check neither mutates state nor establishes a complete local replay.
fn fa6_record_pair_matches(
    ordinal: u16,
    field: u32,
    child_index: u16,
    builder_index: u16,
    child: ObservedChild,
    source: SlotObservation,
    builder: SlotObservation,
    partial: &super::carrier::N1EventV1,
    vacancy: &super::carrier::N1EventV1,
) -> bool {
    if child_index == builder_index
        || child_index >= 16
        || builder_index >= 16
        || child.ordinal != ordinal
        || child.operation != source.subject
        || source != child.value
        || source.state != 3
        || source.role != 3
        || source.kind != 2
        || source.mask != 0
        || source.payload1 != 0
        || source.generation == 0
        || source.activation == 0
        || builder.owner != source.owner
        || builder.activation != source.activation
        || builder.role != 4
        || builder.kind != 3
        || builder.nominal != 0x8000_0000
        || builder.generation == 0
        || builder.subject != partial.operation
        || partial.kind != 7
        || partial.function != builder.owner
        || partial.activation != builder.activation
        || partial.subject != (u32::from(builder_index) | (2 << 16))
        || vacancy.kind != 7
        || vacancy.function != partial.function
        || vacancy.block != partial.block
        || vacancy.operation != partial.operation
        || vacancy.activation != partial.activation
        || vacancy.sequence <= partial.sequence
        || vacancy.subject != (u32::from(child_index) | (4 << 16))
        || vacancy.payload0 != 0
        || vacancy.payload1 != 0
    {
        return false;
    }
    match (ordinal, field) {
        // First source initializer is left (field 1). The as-yet
        // uninitialized x half must be zero.
        (0, 1) => {
            source.nominal == 1
                && builder.state == 1
                && builder.mask == 0
                && builder.payload0 == 0
                && builder.payload1 == 0
                && partial.payload0 == 0
                && partial.payload1 == source.payload0
        }
        // Then x (field 0); preserve the previously copied left half.
        (1, 0) => {
            source.nominal == 0
                && builder.state == 2
                && builder.mask == 2
                && builder.payload0 == 0
                && partial.payload0 == source.payload0
                && partial.payload1 == builder.payload1
        }
        _ => false,
    }
}

fn fa6_next_slot_transition(
    events: &[super::carrier::N1EventV1],
    after: usize,
) -> Option<(usize, &super::carrier::N1EventV1)> {
    events
        .iter()
        .enumerate()
        .skip(after.checked_add(1)?)
        .find(|(_, event)| matches!(event.kind, 7 | 8))
}

fn fa6_slot_requires_ordered_path(
    constructor: bool,
    action: Option<super::plan::SlotAction>,
) -> bool {
    action == Some(super::plan::SlotAction::Partial)
        || (constructor && action == Some(super::plan::SlotAction::Vacate))
}

fn assignment_requires_ordered_path(
    assignment: bool,
    action: Option<super::plan::SlotAction>,
) -> bool {
    action == Some(super::plan::SlotAction::InPlaceMutation)
        || (assignment && action == Some(super::plan::SlotAction::Vacate))
}

/// Necessary local check for the admitted nominal CopyFieldAssign. The
/// selected field is x (field zero, range nominal zero). Both rows are the
/// live replay observations; the completed child snapshot is an identity
/// witness, never a replacement value for a missing or recycled RHS row.
fn assignment_pair_matches(
    rhs_index: u16,
    owner_index: u16,
    owner_subject: u32,
    operation: u32,
    child: ObservedChild,
    rhs: SlotObservation,
    owner: SlotObservation,
    write: &super::carrier::N1EventV1,
    vacancy: &super::carrier::N1EventV1,
) -> bool {
    if rhs_index >= 16
        || owner_index >= 16
        || rhs_index == owner_index
        || child.ordinal != 0
        || child.operation != rhs.subject
        || child.value != rhs
        || rhs.state != 3
        || rhs.role != 3
        || rhs.kind != 2
        || rhs.nominal != 0
        || rhs.mask != 0
        || rhs.payload1 != 0
        || rhs.generation == 0
        || rhs.activation == 0
        || owner.state != 3
        || owner.role != 2
        || owner.kind != 3
        || owner.mask != 3
        || owner.nominal != 0x8000_0000
        || owner.subject != owner_subject
        || owner.generation == 0
        || owner.owner != rhs.owner
        || owner.activation != rhs.activation
        || write.kind != 7
        || write.function != owner.owner
        || write.operation != operation
        || write.activation != owner.activation
        || write.subject != (u32::from(owner_index) | (3 << 16))
        || write.payload0 != rhs.payload0
        || write.payload1 != owner.payload1
        || vacancy.kind != 7
        || vacancy.function != write.function
        || vacancy.block != write.block
        || vacancy.operation != write.operation
        || vacancy.activation != write.activation
        || vacancy.sequence <= write.sequence
        || vacancy.subject != (u32::from(rhs_index) | (4 << 16))
        || vacancy.payload0 != 0
        || vacancy.payload1 != 0
    {
        return false;
    }
    true
}

/// Check a nominal assignment's proposed owner write and the next slot
/// transition against the same carrier and invocation-local work and slot
/// ledgers. This does not replay either record or establish a sealed view.
fn assignment_carrier_pair_matches(
    precheck: &CarrierReplayPrecheck<'_, '_, '_>,
    validated: &super::plan::ValidatedPlan<'_, '_>,
    work: &WorkReplay<'_>,
    slots: &SlotReplay<'_>,
    assignment_work: u32,
    template_index: usize,
    event_index: usize,
    context: &OperandContext,
) -> bool {
    use super::plan::{EventKind, SlotAction, SlotRole};
    use crate::mir::Statement;
    let plan = validated.plan();
    if !std::ptr::eq(precheck.plan, plan)
        || work.incomplete().is_some()
        || slots.incomplete().is_some()
        || !work
            .carrier
            .is_some_and(|c| std::ptr::eq(c, precheck.carrier))
        || !slots
            .carrier
            .is_some_and(|c| std::ptr::eq(c, precheck.carrier))
        || work.current_work != Some(assignment_work)
        || context.work != Some(u64::from(assignment_work))
        || !work.budget.spend(precheck.events.len().saturating_add(128))
    {
        return false;
    }
    let Ok(shape) = super::plan::trap_structure(plan) else {
        return false;
    };
    let Some(open) = work.work.get(&assignment_work) else {
        return false;
    };
    if open.completed
        || open.pending.is_some()
        || open.reached_event.operation as usize != shape.assignment
    {
        return false;
    }
    let Some(op) = plan.operations.get(shape.assignment) else {
        return false;
    };
    let Ok(function) = plan.executable.function(op.function) else {
        return false;
    };
    let block = function.block(op.block);
    let Some(Statement::CopyFieldAssign {
        owner,
        record,
        field,
        value,
        ..
    }) = block.statements().get(op.statement)
    else {
        return false;
    };
    if record.0 != 0 || field.0 != 0 {
        return false;
    }
    let Ok(owner_subject) = u32::try_from(owner.0) else {
        return false;
    };
    let Some(rhs_op) = plan.operations.get(shape.assigned_value) else {
        return false;
    };
    if rhs_op.expression.as_ref() != Some(value) || op.children.as_slice() != [shape.assigned_value]
    {
        return false;
    }
    let Some(facts) = op.facts.as_ref() else {
        return false;
    };
    let Some(step) = facts.template.get(template_index) else {
        return false;
    };
    let (Some(rhs_index), Some(owner_index)) = (step.source_slot, step.destination_slot) else {
        return false;
    };
    if step.kind != EventKind::SlotWrite
        || step.slot_action != Some(SlotAction::InPlaceMutation)
        || (step.mask_before, step.mask_after, step.detail) != (3, 3, 0)
    {
        return false;
    }
    let Some(owner_facts) = plan
        .operations
        .get(shape.initial_let)
        .and_then(|o| o.facts.as_ref())
    else {
        return false;
    };
    let mut sites = owner_facts.slots.iter().filter(|site| {
        site.role == SlotRole::Local
            && site.operation == shape.initial_let
            && site.subject == owner_subject
            && site.owner_function == op.function
            && site.color == owner_index
    });
    if sites.next().is_none() || sites.next().is_some() {
        return false;
    }
    let Some(child) = open.operands[0] else {
        return false;
    };
    if usize::try_from(child.operation).ok() != Some(shape.assigned_value) {
        return false;
    }
    let (Some(rhs), Some(owner_row)) =
        (slots.observation(rhs_index), slots.observation(owner_index))
    else {
        return false;
    };
    let current = |slot: SlotObservation| {
        let key = (slot.owner, slot.subject, slot.role, slot.activation);
        slots
            .generations
            .binary_search_by_key(&key, |&(owner, subject, role, activation, _)| {
                (owner, subject, role, activation)
            })
            .ok()
            .is_some_and(|index| slots.generations[index].4 == slot.generation)
    };
    if !current(rhs) || !current(owner_row) {
        return false;
    }
    let Some(write) = precheck.events.get(event_index) else {
        return false;
    };
    if write.sequence != event_index as u64
        || work
            .last_carrier_event
            .is_some_and(|index| index >= event_index)
        || slots
            .last_carrier_event
            .is_some_and(|index| index >= event_index)
        || !template_operands_match(
            plan,
            shape.assignment,
            template_index,
            write,
            context,
            slots,
        )
    {
        return false;
    }
    let Some((vacancy_index, vacancy)) = fa6_next_slot_transition(precheck.events, event_index)
    else {
        return false;
    };
    let Some((vacancy_template_index, vacancy_step)) = facts
        .template
        .iter()
        .enumerate()
        .skip(template_index.saturating_add(1))
        .find(|(_, item)| matches!(item.kind, EventKind::SlotWrite | EventKind::SlotTransfer))
    else {
        return false;
    };
    if vacancy_step.kind != EventKind::SlotWrite
        || vacancy_step.slot_action != Some(SlotAction::Vacate)
        || vacancy_step.source_slot != Some(rhs_index)
        || vacancy_step.destination_slot.is_some()
        || vacancy.sequence != vacancy_index as u64
        || !template_operands_match(
            plan,
            shape.assignment,
            vacancy_template_index,
            vacancy,
            context,
            slots,
        )
    {
        return false;
    }
    assignment_pair_matches(
        rhs_index,
        owner_index,
        owner_subject,
        open.reached_event.operation,
        child,
        rhs,
        owner_row,
        write,
        vacancy,
    )
}

fn fa6_is_next_slot_transition(
    events: &[super::carrier::N1EventV1],
    after: usize,
    selected: usize,
) -> bool {
    fa6_next_slot_transition(events, after).is_some_and(|(index, _)| index == selected)
}

/// The prior PARTIAL must already have been accepted through the FA6 path.
/// Check the current authoritative rows and the actual immediately preceding
/// slot transition before consuming its matching VACATE. No previous child
/// payload is used as a substitute for the live source.
fn fa6_vacancy_matches(
    ordinal: u16,
    field: u32,
    child_index: u16,
    builder_index: u16,
    child: ObservedChild,
    source: SlotObservation,
    builder: SlotObservation,
    partial: &super::carrier::N1EventV1,
    vacancy: &super::carrier::N1EventV1,
) -> bool {
    if child_index == builder_index
        || child_index >= 16
        || builder_index >= 16
        || child.ordinal != ordinal
        || child.operation != source.subject
        || source != child.value
        || source.state != 3
        || source.role != 3
        || source.kind != 2
        || source.mask != 0
        || source.payload1 != 0
        || source.generation == 0
        || source.activation == 0
        || builder.owner != source.owner
        || builder.activation != source.activation
        || builder.role != 4
        || builder.kind != 3
        || builder.nominal != 0x8000_0000
        || builder.generation == 0
        || builder.state != 2
        || builder.subject != partial.operation
        || partial.kind != 7
        || partial.function != builder.owner
        || partial.activation != builder.activation
        || partial.subject != (u32::from(builder_index) | (2 << 16))
        || partial.payload0 != builder.payload0
        || partial.payload1 != builder.payload1
        || vacancy.kind != 7
        || vacancy.function != partial.function
        || vacancy.block != partial.block
        || vacancy.operation != partial.operation
        || vacancy.activation != partial.activation
        || vacancy.sequence <= partial.sequence
        || vacancy.subject != (u32::from(child_index) | (4 << 16))
        || vacancy.payload0 != 0
        || vacancy.payload1 != 0
    {
        return false;
    }
    match (ordinal, field) {
        (0, 1) => {
            source.nominal == 1
                && builder.mask == 2
                && builder.payload0 == 0
                && builder.payload1 == source.payload0
        }
        (1, 0) => source.nominal == 0 && builder.mask == 3 && builder.payload0 == source.payload0,
        _ => false,
    }
}

/// Check one FA6 pair against the same carrier, validated constructor plan,
/// current replayed slots, and its own completed child occurrence. The
/// enclosing ordered driver must call this *before* applying the PARTIAL and
/// must subsequently replay the matching VACATE. Passing is necessary only;
/// it does not validate other events, publication or a complete view.
fn fa6_carrier_pair_matches(
    precheck: &CarrierReplayPrecheck<'_, '_, '_>,
    validated: &super::plan::ValidatedPlan<'_, '_>,
    work: &WorkReplay<'_>,
    slots: &SlotReplay<'_>,
    constructor_work: u32,
    ordinal: u16,
    template_index: usize,
    event_index: usize,
    context: &OperandContext,
) -> bool {
    use super::plan::{EventKind, PlanRole, SlotAction, SlotRole};
    use crate::hir::ExprKind;
    let plan = validated.plan();
    if !std::ptr::eq(precheck.plan, plan)
        || work.incomplete().is_some()
        || slots.incomplete().is_some()
        || !work
            .carrier
            .is_some_and(|carrier| std::ptr::eq(carrier, precheck.carrier))
        || !slots
            .carrier
            .is_some_and(|carrier| std::ptr::eq(carrier, precheck.carrier))
        || work.current_work != Some(constructor_work)
        || ordinal >= 2
        || !work.budget.spend(precheck.events.len().saturating_add(128))
    {
        return false;
    }
    let Some(open) = work.work.get(&constructor_work) else {
        return false;
    };
    if open.completed || open.pending.is_some() {
        return false;
    }
    let Ok(operation) = usize::try_from(open.reached_event.operation) else {
        return false;
    };
    let Some(op) = plan.operations.get(operation) else {
        return false;
    };
    if op.role != PlanRole::Expression {
        return false;
    }
    let Some(expression) = op.expression.as_ref() else {
        return false;
    };
    let ExprKind::RecordConstruct { fields, .. } = &expression.kind else {
        return false;
    };
    if fields.len() != 2 || op.children.len() != 2 {
        return false;
    }
    let field = fields[usize::from(ordinal)].field.0;
    let Ok(field_id) = u32::try_from(field) else {
        return false;
    };
    let Some(facts) = op.facts.as_ref() else {
        return false;
    };
    if !work
        .budget
        .spend(facts.template.len().saturating_add(facts.slots.len()))
    {
        return false;
    }
    let Some(step) = facts.template.get(template_index) else {
        return false;
    };
    let (Some(child_index), Some(builder_index)) = (step.source_slot, step.destination_slot) else {
        return false;
    };
    let expected_masks = if ordinal == 0 { (0, 2) } else { (2, 3) };
    if step.kind != EventKind::SlotWrite
        || step.slot_action != Some(SlotAction::Partial)
        || (step.mask_before, step.mask_after) != expected_masks
        || step.detail as usize != field
    {
        return false;
    }
    let mut builders = facts.slots.iter().filter(|site| {
        site.role == SlotRole::RecordBuild
            && site.operation == operation
            && site.color == builder_index
    });
    if builders.next().is_none() || builders.next().is_some() {
        return false;
    }
    let Some(child) = open.operands[usize::from(ordinal)] else {
        return false;
    };
    if usize::try_from(child.operation).ok() != Some(op.children[usize::from(ordinal)]) {
        return false;
    }
    let (Some(source), Some(builder)) = (
        slots.observation(child_index),
        slots.observation(builder_index),
    ) else {
        return false;
    };
    // A recycled physical row cannot stand in for the current semantic
    // generation. The ledger is populated by this same invocation's replayed
    // reserves, not by either engine's peer or a fixture expectation.
    let generation_is_current = |slot: SlotObservation| {
        let key = (slot.owner, slot.subject, slot.role, slot.activation);
        slots
            .generations
            .binary_search_by_key(&key, |&(owner, subject, role, activation, _)| {
                (owner, subject, role, activation)
            })
            .ok()
            .is_some_and(|index| slots.generations[index].4 == slot.generation)
    };
    if !generation_is_current(source) || !generation_is_current(builder) {
        return false;
    }
    let Some(partial) = precheck.events.get(event_index) else {
        return false;
    };
    if partial.sequence != event_index as u64
        || work
            .last_carrier_event
            .is_some_and(|index| index >= event_index)
        || slots
            .last_carrier_event
            .is_some_and(|index| index >= event_index)
        || !template_operands_match(plan, operation, template_index, partial, context, slots)
    {
        return false;
    }
    let Some((vacancy_index, vacancy)) = fa6_next_slot_transition(precheck.events, event_index)
    else {
        return false;
    };
    let Some((vacancy_template_index, vacancy_step)) = facts
        .template
        .iter()
        .enumerate()
        .skip(template_index.saturating_add(1))
        .find(|(_, item)| matches!(item.kind, EventKind::SlotWrite | EventKind::SlotTransfer))
    else {
        return false;
    };
    if vacancy_step.kind != EventKind::SlotWrite
        || vacancy_step.slot_action != Some(SlotAction::Vacate)
        || vacancy_step.source_slot != Some(child_index)
        || vacancy_step.destination_slot.is_some()
        || !template_operands_match(
            plan,
            operation,
            vacancy_template_index,
            vacancy,
            context,
            slots,
        )
        || vacancy.sequence != vacancy_index as u64
    {
        return false;
    }
    fa6_record_pair_matches(
        ordinal,
        field_id,
        child_index,
        builder_index,
        child,
        source,
        builder,
        partial,
        vacancy,
    )
}

/// A locally recomputed binary result based only on this invocation's own
/// replayed operand snapshots. It is not a semantic view or expected ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReplayedBinary {
    Bool(bool),
    Range { nominal: u32, value: i64 },
    RangeTrap { nominal: u32, value: i128 },
}

#[derive(Clone, Copy, Debug)]
struct FreshSuccessor {
    work: u32,
    operation: u32,
    parent: u32,
    producer: u32,
    producer_work: u32,
}

/// Check exactly one source-derived FA3 static relationship. The plan and
/// selected target must already have been independently validated; this
/// helper neither establishes that authority nor validates dynamic custody.
fn reached_relationship_matches(
    plan: &super::plan::NativePlanV1<'_>,
    event: &super::carrier::N1EventV1,
    parent_operation: u32,
    operand: u16,
    arity: u16,
    continuation: u32,
    producer: u32,
    selected_target: Option<crate::mir::BasicBlockId>,
) -> bool {
    let mut rows = plan.relationships.iter().filter(|row| {
        row.operation == event.operation
            && row.parent_operation == parent_operation
            && row.operand_ordinal == operand
            && row.parent_operand_arity == arity
            && row.continuation_operation == continuation
            && row.producer_operation == producer
            && row.selected_target == selected_target
    });
    rows.next().is_some() && rows.next().is_none()
}

/// Plan-conditioned work transitions. This verifies packed fields and parent
/// custody but does not authenticate the supplied intents. Full replay must
/// additionally check that each intent is exactly the next applicable plan
/// template item and that activation, cut, queue and terminal facts reconcile.
struct WorkReplay<'c> {
    // A production replay is bound on its first carrier work event. Holding
    // the borrow prevents the observed carrier from being replaced or its
    // address reused while replay state survives.
    carrier: Option<&'c super::carrier::N1CarrierV1>,
    last_carrier_event: Option<usize>,
    // Number of strictly ordered carrier work records actually consumed.
    carrier_work_events: usize,
    carrier_failed: bool,
    // Work identifiers increase monotonically; ordering makes each lookup
    // bounded without an infallibly allocated tree.
    work: BoundedMap<WorkShadow>,
    last_work: u32,
    // Includes IDs assigned by suspension or completion before OP_REACHED.
    last_assigned: u32,
    successor: Option<FreshSuccessor>,
    open_count: usize,
    current_work: Option<u32>,
    budget: ReplayBudget<'c>,
}

/// Necessary source/work identities at a proposed nonroot entry. This carries
/// no slot color, hold authority, or validated execution view. The enclosing
/// driver must establish the actual carrier, entry cuts, occurrence cursor,
/// activation stack, canonical coloring and shared resource budget separately.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HoldEntryWorkProposal {
    static_association: super::validate::HoldStaticAssociation,
    call_work: u32,
    entry_work: u32,
    parent_activation: u32,
    activation: u32,
}

/// Necessary work identities at a proposed Return-owned call-result reserve.
/// This is not a hold conversion or authority to emit a carrier transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HoldReturnWorkProposal {
    entry: HoldEntryWorkProposal,
    return_work: u32,
}

/// A fixed-capacity, fallibly allocated sorted map. No operation allocates
/// after construction. A failed physical allocation remains Incomplete.
struct BoundedMap<T> {
    entries: Vec<(u32, T)>,
}
impl<T> BoundedMap<T> {
    fn new(
        storage_budget: usize,
        extra: usize,
    ) -> Result<(Self, usize), super::super::machine::conformance::Incomplete> {
        Self::new_inner(storage_budget, extra, None)
    }
    fn new_inner(
        storage_budget: usize,
        extra: usize,
        claim: Option<&ReplayClaim<'_>>,
    ) -> Result<(Self, usize), super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        let overflow = || claim.map_or(Incomplete::Work, ReplayClaim::required_charge_overflow);
        let bytes = super::carrier::EVENT_CAPACITY
            .checked_mul(std::mem::size_of::<(u32, T)>())
            .and_then(|n| n.checked_add(extra))
            .ok_or_else(overflow)?;
        if let Some(claim) = claim {
            claim.preflight_storage(bytes)?;
        }
        if bytes > storage_budget {
            return Err(Incomplete::UncoveredState);
        }
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(super::carrier::EVENT_CAPACITY)
            .map_err(|_| Incomplete::Allocation)?;
        let actual = entries
            .capacity()
            .checked_mul(std::mem::size_of::<(u32, T)>())
            .and_then(|n| n.checked_add(extra))
            .ok_or_else(overflow)?;
        if let Some(claim) = claim {
            claim.preflight_storage(actual)?;
        }
        if actual > storage_budget {
            return Err(Incomplete::UncoveredState);
        }
        Ok((Self { entries }, actual))
    }
    fn index(&self, key: &u32) -> Result<usize, usize> {
        self.entries.binary_search_by_key(key, |(id, _)| *id)
    }
    fn get(&self, key: &u32) -> Option<&T> {
        self.index(key).ok().map(|i| &self.entries[i].1)
    }
    fn get_mut(&mut self, key: &u32) -> Option<&mut T> {
        self.index(key).ok().map(move |i| &mut self.entries[i].1)
    }
    fn insert(&mut self, key: u32, value: T) -> bool {
        if self.entries.len() >= self.entries.capacity().min(super::carrier::EVENT_CAPACITY) {
            return false;
        }
        match self.index(&key) {
            Ok(_) => false,
            Err(i) => {
                self.entries.insert(i, (key, value));
                true
            }
        }
    }
    fn remove(&mut self, key: &u32) -> bool {
        match self.index(key) {
            Ok(i) => {
                self.entries.remove(i);
                true
            }
            Err(_) => false,
        }
    }
    fn len(&self) -> usize {
        self.entries.len()
    }
    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    fn values(&self) -> impl Iterator<Item = &T> {
        self.entries.iter().map(|(_, value)| value)
    }
    fn iter(&self) -> impl Iterator<Item = (&u32, &T)> {
        self.entries.iter().map(|(key, value)| (key, value))
    }
}

/// One invocation-local budget shared by all replay components. Charges are
/// monotonic, checked, and sticky; a failed allocation or exhausted allowance
/// cannot be converted into semantic inequality. The eventual owner must also
/// charge its plan/inspection, projection and index allocations to this object.
pub(in crate::execution) struct SharedReplayBudget {
    work_left: std::cell::Cell<usize>,
    storage_left: std::cell::Cell<usize>,
    failure: std::cell::Cell<Option<super::super::machine::conformance::Incomplete>>,
    claimed: std::cell::Cell<bool>,
}
/// Unique, non-Clone capability for one invocation's observation resources.
/// The coordinator owns this value and lends it only to components and the
/// fact arena for that invocation. It is not a semantic or evidence seal.
pub(super) struct ReplayClaim<'b> {
    budget: &'b SharedReplayBudget,
    attempt: Option<super::super::machine::conformance::n1::ReplayCorrelation>,
    failure: std::cell::Cell<Option<super::super::machine::conformance::Incomplete>>,
    // Bit 0 binds one validator; bit 1 prevents semantic work after unwind.
    // This is invocation-local replay bookkeeping, not a carrier field.
    replay_state: std::cell::Cell<u8>,
}

/// Exclusive early bookkeeping against the same account later used by replay.
/// This is neither invocation authentication nor a claim that early work has
/// been fully charged. It cannot be passed to replay or a view constructor.
pub(in crate::execution) struct ProvisionalReplayClaim<'b> {
    claim: ReplayClaim<'b>,
}

impl<'b> ProvisionalReplayClaim<'b> {
    #[cfg(test)]
    pub(in crate::execution) fn remaining(&self) -> (usize, usize) {
        self.claim.remaining()
    }
    pub(in crate::execution) fn charge_work(
        &self,
        amount: usize,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        self.claim.charge_work(amount)
    }
    pub(super) fn charge_storage(
        &self,
        amount: usize,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        self.claim.charge_storage(amount)
    }
    // There is deliberately no transition from this provisional claim to
    // replay yet. The claim and replay attempt must be transferred together
    // from the same owner after custody and charge reconciliation are proved.
}

impl SharedReplayBudget {
    pub(in crate::execution) fn new(
        work: usize,
        storage: usize,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        if work == 0 {
            return Err(Incomplete::Work);
        }
        Ok(Self {
            work_left: std::cell::Cell::new(work),
            storage_left: std::cell::Cell::new(storage),
            failure: std::cell::Cell::new(None),
            claimed: std::cell::Cell::new(false),
        })
    }
    /// Claims are exclusive and sequential. A fresh claim reuses this
    /// owner's remaining allowance; it is not an authentication seal.
    fn issue_claim(
        &self,
    ) -> Result<ReplayClaim<'_>, super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        if let Some(error) = self.failure.get() {
            return Err(error);
        }
        if self.claimed.replace(true) {
            // Reject the second claimant without modifying the already
            // running invocation's work, storage or failure result.
            return Err(Incomplete::Authority);
        }
        Ok(ReplayClaim {
            budget: self,
            attempt: None,
            failure: std::cell::Cell::new(None),
            replay_state: std::cell::Cell::new(0),
        })
    }
    /// Begin accounting before prechecks; this grants no admission right.
    pub(in crate::execution) fn begin_provisional_attempt(
        &self,
    ) -> Result<ProvisionalReplayClaim<'_>, super::super::machine::conformance::Incomplete> {
        Ok(ProvisionalReplayClaim {
            claim: self.issue_claim()?,
        })
    }
    #[cfg(test)]
    pub(super) fn claim_invocation(
        &self,
    ) -> Result<ReplayClaim<'_>, super::super::machine::conformance::Incomplete> {
        self.issue_claim()
    }
    fn charge_work(
        &self,
        amount: usize,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        if let Some(error) = self.failure.get() {
            return Err(error);
        }
        match self.work_left.get().checked_sub(amount) {
            Some(left) => {
                self.work_left.set(left);
                Ok(())
            }
            None => {
                self.failure.set(Some(Incomplete::Work));
                Err(Incomplete::Work)
            }
        }
    }
    fn charge_storage(
        &self,
        amount: usize,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        if let Some(error) = self.failure.get() {
            return Err(error);
        }
        match self.storage_left.get().checked_sub(amount) {
            Some(left) => {
                self.storage_left.set(left);
                Ok(())
            }
            None => {
                self.failure.set(Some(Incomplete::UncoveredState));
                Err(Incomplete::UncoveredState)
            }
        }
    }
    fn remaining(&self) -> (usize, usize) {
        (self.work_left.get(), self.storage_left.get())
    }
    fn failure(&self) -> Option<super::super::machine::conformance::Incomplete> {
        self.failure.get()
    }
    fn fail(&self, error: super::super::machine::conformance::Incomplete) {
        if self.failure.get().is_none() {
            self.failure.set(Some(error));
        }
    }
}
impl ReplayClaim<'_> {
    pub(super) fn attempt_identity(
        &self,
    ) -> Option<super::super::machine::conformance::n1::ReplayCorrelation> {
        self.attempt
    }
    /// Bind at most one engine-local validation to this claim. A rejected
    /// second binding cannot change the first invocation's resource state.
    pub(super) fn bind_replay(&self) -> Result<(), super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        if let Some(error) = self.failure() {
            return Err(error);
        }
        if self.is_bound() || self.execution_stopped() {
            return Err(Incomplete::Authority);
        }
        self.replay_state.set(self.replay_state.get() | 1);
        Ok(())
    }
    pub(super) fn charge_work(
        &self,
        amount: usize,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.budget.charge_work(amount).map_err(|error| {
            self.fail(error);
            error
        })
    }
    pub(super) fn charge_storage(
        &self,
        amount: usize,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.budget.charge_storage(amount).map_err(|error| {
            self.fail(error);
            error
        })
    }
    pub(super) fn remaining(&self) -> (usize, usize) {
        self.budget.remaining()
    }
    pub(super) fn failure(&self) -> Option<super::super::machine::conformance::Incomplete> {
        self.failure.get().or(self.budget.failure())
    }
    pub(super) fn is_bound(&self) -> bool {
        self.replay_state.get() & 1 != 0
    }
    fn execution_stopped(&self) -> bool {
        self.replay_state.get() & 2 != 0
    }
    fn stop_execution(&self) {
        self.replay_state.set(self.replay_state.get() | 2);
    }
    pub(super) fn fail(&self, error: super::super::machine::conformance::Incomplete) {
        if self.failure.get().is_none() {
            self.failure
                .set(Some(self.budget.failure().unwrap_or(error)));
        }
    }
    /// A required charge exceeds every representable account balance.
    pub(super) fn required_charge_overflow(
        &self,
    ) -> super::super::machine::conformance::Incomplete {
        use super::super::machine::conformance::Incomplete;
        if let Some(error) = self.failure() {
            return error;
        }
        self.budget.fail(Incomplete::Work);
        self.fail(Incomplete::Work);
        Incomplete::Work
    }
    /// Probe only a known failing reservation; success is charged after the
    /// allocator reports its actual capacity, as in the existing path.
    pub(super) fn preflight_storage(
        &self,
        bytes: usize,
    ) -> Result<(), super::super::machine::conformance::Incomplete> {
        if let Some(error) = self.failure() {
            return Err(error);
        }
        if bytes > self.remaining().1 {
            self.charge_storage(bytes)?;
        }
        Ok(())
    }
}
impl Drop for ReplayClaim<'_> {
    fn drop(&mut self) {
        self.budget.claimed.set(false);
    }
}

struct ReplayBudget<'s> {
    remaining: std::cell::Cell<usize>,
    initial: usize,
    reserved: usize,
    incomplete: std::cell::Cell<Option<super::super::machine::conformance::Incomplete>>,
    shared: Option<&'s ReplayClaim<'s>>,
    construction_work: Option<&'s dyn Fn(usize) -> bool>,
    attempt: Option<super::super::machine::conformance::n1::ReplayCorrelation>,
}
impl<'s> ReplayBudget<'s> {
    fn for_construction(work: &'s dyn Fn(usize) -> bool) -> Self {
        Self {
            remaining: std::cell::Cell::new(0),
            initial: 0,
            reserved: 0,
            incomplete: std::cell::Cell::new(None),
            shared: None,
            construction_work: Some(work),
            attempt: None,
        }
    }

    // A terminal chain may still spend budget on reconciliation. Only calls
    // that begin or advance semantic execution use this separate guard.
    fn allow_execution(&self) -> bool {
        if self.incomplete.get().is_some()
            || self.shared.is_some_and(|claim| claim.failure().is_some())
        {
            return false;
        }
        if self.shared.is_some_and(|claim| claim.execution_stopped()) {
            let error = super::super::machine::conformance::Incomplete::InvalidState;
            if self.incomplete.get().is_none() {
                self.incomplete.set(Some(error));
            }
            if let Some(shared) = self.shared {
                shared.fail(error);
            }
            return false;
        }
        true
    }
    fn allow_slots_execution(&self, slots: &SlotReplay<'_>) -> bool {
        if self.attempt != slots.attempt {
            let error = self
                .shared
                .and_then(ReplayClaim::failure)
                .or(self.incomplete.get())
                .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState);
            if self.incomplete.get().is_none() {
                self.incomplete.set(Some(error));
            }
            if let Some(shared) = self.shared {
                shared.fail(error);
            }
            return false;
        }
        match (self.shared, slots.shared) {
            (Some(a), Some(b)) if std::ptr::eq(a, b) => (),
            (None, None) => (),
            _ => {
                // An internal cross-claim association invalidates only the
                // receiver. Do not read or modify the foreign claim.
                let error = self
                    .shared
                    .and_then(ReplayClaim::failure)
                    .or(self.incomplete.get())
                    .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState);
                if self.incomplete.get().is_none() {
                    self.incomplete.set(Some(error));
                }
                if let Some(shared) = self.shared {
                    shared.fail(error);
                }
                return false;
            }
        }
        if !self.allow_execution() {
            return false;
        }
        if slots.incomplete().is_some() || slots.is_execution_stopped() {
            let error = slots
                .incomplete()
                .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState);
            if self.incomplete.get().is_none() {
                self.incomplete.set(Some(error));
            }
            if let Some(shared) = self.shared {
                shared.fail(error);
            }
            return false;
        }
        true
    }
    fn new(
        reserved: usize,
        work: usize,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        if work == 0 {
            return Err(super::super::machine::conformance::Incomplete::Work);
        }
        Ok(Self {
            remaining: std::cell::Cell::new(work),
            initial: work,
            reserved,
            incomplete: std::cell::Cell::new(None),
            shared: None,
            construction_work: None,
            attempt: None,
        })
    }
    fn spend(&self, amount: usize) -> bool {
        if self.incomplete.get().is_some() {
            return false;
        }
        if let Some(charge) = self.construction_work {
            if charge(amount) {
                return true;
            }
            self.incomplete
                .set(Some(super::super::machine::conformance::Incomplete::Work));
            return false;
        }
        match self.remaining.get().checked_sub(amount) {
            Some(n) => {
                if let Some(shared) = self.shared {
                    if let Err(error) = shared.charge_work(amount) {
                        self.incomplete.set(Some(error));
                        return false;
                    }
                }
                self.remaining.set(n);
                true
            }
            None => {
                let error = super::super::machine::conformance::Incomplete::Work;
                self.incomplete.set(Some(error));
                if let Some(shared) = self.shared {
                    let _ = shared.charge_work(amount);
                }
                false
            }
        }
    }
    fn resources(&self) -> (usize, usize) {
        (self.reserved, self.initial - self.remaining.get())
    }
}

impl<'c> WorkReplay<'c> {
    pub(super) fn new(
        storage_budget: usize,
        work_budget: usize,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        Self::new_inner(storage_budget, work_budget, None)
    }
    fn new_inner(
        storage_budget: usize,
        work_budget: usize,
        claim: Option<&ReplayClaim<'_>>,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        // The bounded terminal-chain check uses two fixed arrays of u32.
        let chain_bytes = std::mem::size_of::<[u32; super::carrier::EVENT_CAPACITY]>()
            .checked_mul(2)
            .ok_or_else(|| {
                claim.map_or(
                    super::super::machine::conformance::Incomplete::Work,
                    ReplayClaim::required_charge_overflow,
                )
            })?;
        let (work, reserved) = BoundedMap::new_inner(storage_budget, chain_bytes, claim)?;
        if work_budget == 0 {
            if let Some(claim) = claim {
                claim.charge_work(1)?;
            }
        }
        Ok(Self::from_map(
            work,
            ReplayBudget::new(reserved, work_budget)?,
        ))
    }

    fn from_map(work: BoundedMap<WorkShadow>, budget: ReplayBudget<'c>) -> Self {
        Self {
            carrier: None,
            last_carrier_event: None,
            carrier_work_events: 0,
            carrier_failed: false,
            work,
            last_work: 0,
            last_assigned: 0,
            successor: None,
            open_count: 0,
            current_work: None,
            budget,
        }
    }
    pub(super) fn with_shared(
        shared: &'c ReplayClaim<'c>,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        if let Some(error) = shared.failure() {
            return Err(error);
        }
        if shared.execution_stopped() {
            let error = super::super::machine::conformance::Incomplete::InvalidState;
            shared.fail(error);
            return Err(error);
        }
        let (work, storage) = shared.remaining();
        let mut result = Self::new_inner(storage, work, Some(shared)).map_err(|error| {
            shared.fail(error);
            shared.failure().unwrap_or(error)
        })?;
        shared.charge_storage(result.budget.reserved)?;
        result.budget.shared = Some(shared);
        result.budget.attempt = shared.attempt_identity();
        Ok(result)
    }
    pub(super) fn resources(&self) -> (usize, usize) {
        self.budget.resources()
    }
    pub(super) fn incomplete(&self) -> Option<super::super::machine::conformance::Incomplete> {
        self.budget
            .shared
            .and_then(ReplayClaim::failure)
            .or(self.budget.incomplete.get())
            .or_else(|| {
                self.carrier_failed
                    .then_some(super::super::machine::conformance::Incomplete::InvalidState)
            })
    }

    /// Reconstruct the source and suspension identities for the current
    /// proposed nonroot entry. This is a detached necessary check: neither
    /// the passed record nor the resulting value authenticates a carrier,
    /// canonical color, entry cuts, activation stack, or complete work
    /// history. The eventual single ordered driver must establish those and
    /// charge its full source-validation and observation resources before use.
    /// A rejected proposal poisons this work replay and any shared claim.
    fn hold_entry_work_proposal(
        &mut self,
        plan: &super::plan::NativePlanV1<'_>,
        event: &super::carrier::N1EventV1,
    ) -> Option<HoldEntryWorkProposal> {
        use super::super::machine::conformance::Incomplete;
        if self.incomplete().is_some() || !self.budget.allow_execution() {
            return None;
        }
        let result = self.hold_entry_work_proposal_inner(plan, event);
        if result.is_none() {
            self.carrier_failed = true;
            if let Some(shared) = self.budget.shared {
                shared.fail(
                    self.budget
                        .incomplete
                        .get()
                        .unwrap_or(Incomplete::InvalidState),
                );
            }
        }
        result
    }

    fn hold_entry_work_proposal_inner(
        &self,
        plan: &super::plan::NativePlanV1<'_>,
        event: &super::carrier::N1EventV1,
    ) -> Option<HoldEntryWorkProposal> {
        // Charge a bounded necessary scan here; full original-source
        // validation/allocation accounting remains an integration obligation.
        let scan = plan
            .operations
            .len()
            .checked_mul(plan.relationships.len())?
            .checked_add(128)?;
        if !self.budget.spend(scan) {
            return None;
        }
        let entry_work = self.current_work?;
        if !real_work_identity(entry_work) || !self.only_work_and_ancestors_open(entry_work) {
            return None;
        }
        let entry = *self.work.get(&entry_work)?;
        if entry.completed
            || entry.pending.is_some()
            || entry.entered_activation.is_some()
            || !real_work_identity(entry.parent)
        {
            return None;
        }
        let call_work = entry.parent;
        let call = *self.work.get(&call_work)?;
        if call.completed || call.pending != Some(entry_work) {
            return None;
        }
        let suspend = call.pending_event?;
        let call_operation = usize::try_from(call.reached_event.operation).ok()?;
        let source = super::validate::derive_hold_static_association(plan, call_operation).ok()?;
        let entry_op = plan.operations.get(usize::try_from(source.entry).ok()?)?;
        let parent_activation = call
            .entered_activation
            .unwrap_or(call.reached_event.activation);
        let activation = event.subject;
        if parent_activation == 0
            || parent_activation == u32::MAX
            || activation <= parent_activation
            || activation == u32::MAX
            || event.kind != 5
            || event.activation != parent_activation
            || event.function != u32::try_from(source.callee.0).ok()?
            || event.block != u32::try_from(entry_op.block.0).ok()?
            || event.operation != source.entry
            || event.sequence <= entry.reached_event.sequence
            || entry.reached_event.kind != 2
            || entry.reached_event.subject != entry_work
            || entry.reached_event.function != event.function
            || entry.reached_event.block != event.block
            || entry.reached_event.operation != source.entry
            || entry.reached_event.activation != parent_activation
            || entry.reached_event.payload0 != (u64::from(call_work) | (u64::from(u16::MAX) << 32))
            || entry.reached_event.payload1
                != (u64::from(source.call) | (u64::from(source.call) << 32))
            || call.reached_event.kind != 2
            || call.reached_event.subject != call_work
            || call.reached_event.function != u32::try_from(source.caller.0).ok()?
            || call.reached_event.operation != source.call
            || suspend.kind != 3
            || suspend.subject != call_work
            || suspend.function != call.reached_event.function
            || suspend.block != call.reached_event.block
            || suspend.operation != source.call
            || suspend.activation != parent_activation
            || suspend.sequence <= call.reached_event.sequence
            || entry.reached_event.sequence <= suspend.sequence
            || suspend.payload0 != (u64::from(entry_work) | (u64::from(source.entry) << 32))
            || suspend.payload1 != (u64::from(source.continuation) | (2u64 << 32))
            || event.payload0 != (u64::from(event.function) | (u64::from(source.call) << 32))
            || event.payload1 as u32 != source.continuation
            || ((event.payload1 >> 32) & 0xffff) != u64::from(source.arguments)
            || (event.payload1 >> 48) >= 16
        {
            return None;
        }
        if !self.hold_caller_entry_matches(plan, call_work, source.caller, parent_activation) {
            return None;
        }
        Some(HoldEntryWorkProposal {
            static_association: source,
            call_work,
            entry_work,
            parent_activation,
            activation,
        })
    }

    /// Bind a caller activation to the nearest enclosing original-MIR Entry
    /// work. The separately maintained dynamic activation stack remains an
    /// independent required check.
    fn hold_caller_entry_matches(
        &self,
        plan: &super::plan::NativePlanV1<'_>,
        mut cursor: u32,
        caller: crate::hir::FunctionId,
        activation: u32,
    ) -> bool {
        for _ in 0..super::carrier::EVENT_CAPACITY {
            if !self.budget.spend(17) {
                return false;
            }
            let Some(ancestor) = self.work.get(&cursor) else {
                return false;
            };
            let Some(operation) = usize::try_from(ancestor.reached_event.operation)
                .ok()
                .and_then(|index| plan.operations.get(index))
            else {
                return false;
            };
            if ancestor.completed
                || operation.function != caller
                || ancestor
                    .entered_activation
                    .unwrap_or(ancestor.reached_event.activation)
                    != activation
            {
                return false;
            }
            if operation.role == super::plan::PlanRole::Entry {
                return ancestor.entered_activation == Some(activation);
            }
            if !real_work_identity(ancestor.parent) {
                return false;
            }
            cursor = ancestor.parent;
        }
        false
    }

    /// Necessary source/work check for a proposed Return-owned call-result
    /// reserve. It does not apply a reserve or authenticate the held color,
    /// actual source slot, generation progression, carrier, cut success, or
    /// complete global event order. The retained work cursor and child data
    /// must themselves be authenticated by the same-carrier ordered driver.
    /// All remain mandatory before any replay integration.
    fn hold_return_work_proposal(
        &mut self,
        plan: &super::plan::NativePlanV1<'_>,
        entry: HoldEntryWorkProposal,
        event: &super::carrier::N1EventV1,
    ) -> Option<HoldReturnWorkProposal> {
        use super::super::machine::conformance::Incomplete;
        if self.incomplete().is_some() || !self.budget.allow_execution() {
            return None;
        }
        let result = self.hold_return_work_proposal_inner(plan, entry, event);
        if result.is_none() {
            self.carrier_failed = true;
            if let Some(shared) = self.budget.shared {
                shared.fail(
                    self.budget
                        .incomplete
                        .get()
                        .unwrap_or(Incomplete::InvalidState),
                );
            }
        }
        result
    }

    fn hold_return_work_proposal_inner(
        &self,
        plan: &super::plan::NativePlanV1<'_>,
        expected: HoldEntryWorkProposal,
        event: &super::carrier::N1EventV1,
    ) -> Option<HoldReturnWorkProposal> {
        use crate::hir::ExprType;
        let scan = plan
            .operations
            .len()
            .checked_mul(plan.relationships.len())?
            .checked_add(128)?;
        if !self.budget.spend(scan) {
            return None;
        }
        let return_work = self.current_work?;
        if !real_work_identity(return_work) || !self.only_work_and_ancestors_open(return_work) {
            return None;
        }
        let returned = *self.work.get(&return_work)?;
        let entry_work = returned.parent;
        let entered = *self.work.get(&entry_work)?;
        let call_work = entered.parent;
        let call = *self.work.get(&call_work)?;
        let suspend = call.pending_event?;
        let source = super::validate::derive_hold_static_association(
            plan,
            usize::try_from(call.reached_event.operation).ok()?,
        )
        .ok()?;
        let return_op = plan
            .operations
            .get(usize::try_from(source.return_operation).ok()?)?;
        let [operand] = return_op.children.as_slice() else {
            return None;
        };
        let child = returned.operands[0]?;
        let last_child = returned.last_child?;
        let last_work_sequence = u64::try_from(self.last_carrier_event?).ok()?;
        let call_expr = plan
            .operations
            .get(usize::try_from(source.call).ok()?)?
            .expression
            .as_ref()?;
        let nominal = match call_expr.ty {
            ExprType::Bool => 0xffff_fffe,
            ExprType::Range(id) if id.0 < 3 => u32::try_from(id.0).ok()?,
            ExprType::Record(id) if id.0 == 0 => 0x8000_0000,
            _ => return None,
        };
        let activation = entered.entered_activation?;
        let parent_activation = call
            .entered_activation
            .unwrap_or(call.reached_event.activation);
        let generation = event.payload0 as u32;
        if source != expected.static_association
            || call_work != expected.call_work
            || entry_work != expected.entry_work
            || activation != expected.activation
            || parent_activation != expected.parent_activation
            || activation <= parent_activation
            || activation == u32::MAX
            || parent_activation == 0
            || parent_activation == u32::MAX
            || returned.completed
            || returned.pending.is_some()
            || returned.pending_event.is_some()
            || entered.completed
            || entered.pending != Some(return_work)
            || entered.pending_event.is_some()
            || call.completed
            || call.pending != Some(entry_work)
            || returned.reached_event.kind != 2
            || returned.reached_event.subject != return_work
            || returned.reached_event.function != u32::try_from(source.callee.0).ok()?
            || returned.reached_event.block != u32::try_from(return_op.block.0).ok()?
            || returned.reached_event.operation != source.return_operation
            || returned.reached_event.activation != activation
            || returned.reached_event.payload0
                != (u64::from(entry_work) | (u64::from(u16::MAX) << 32))
            || returned.reached_event.payload1
                != (u64::from(source.entry) | (u64::from(source.entry) << 32))
            || entered.reached_event.kind != 2
            || entered.reached_event.subject != entry_work
            || entered.reached_event.operation != source.entry
            || entered.reached_event.activation != parent_activation
            || call.reached_event.kind != 2
            || call.reached_event.subject != call_work
            || call.reached_event.function != u32::try_from(source.caller.0).ok()?
            || call.reached_event.operation != source.call
            || suspend.kind != 3
            || suspend.subject != call_work
            || suspend.function != call.reached_event.function
            || suspend.block != call.reached_event.block
            || suspend.operation != source.call
            || suspend.activation != parent_activation
            || suspend.payload0 != (u64::from(entry_work) | (u64::from(source.entry) << 32))
            || suspend.payload1 != (u64::from(source.continuation) | (2u64 << 32))
            || child.ordinal != 0
            || usize::try_from(child.operation).ok() != Some(*operand)
            || child.value.subject != child.operation
            || child.value.state != 3
            || child.value.owner != u32::try_from(source.callee.0).ok()?
            || child.value.activation != activation
            || last_child.ordinal != child.ordinal
            || last_child.operation != child.operation
            || last_child.value != child.value
            || event.kind != 7
            || event.function != u32::try_from(source.callee.0).ok()?
            || event.block != u32::try_from(return_op.block.0).ok()?
            || event.operation != source.return_operation
            || event.activation != parent_activation
            || last_work_sequence <= returned.reached_event.sequence
            || event.sequence <= last_work_sequence
            || generation == 0
            || event.subject >> 16 != 1
            || event.subject & 0xffff >= 16
            || event.payload0 != (u64::from(generation) | (6u64 << 32) | (1u64 << 48))
            || event.payload1 != (u64::from(source.call) | (u64::from(nominal) << 32))
        {
            return None;
        }
        if !self.hold_caller_entry_matches(plan, call_work, source.caller, parent_activation) {
            return None;
        }
        Some(HoldReturnWorkProposal {
            entry: expected,
            return_work,
        })
    }

    /// Derive a gate occurrence from the local open work chain and active
    /// stack, never from a header, ledger, peer or a proposed occurrence.
    /// The caller must still establish exact template position and ordering.
    fn depth_occurrence(
        &self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        index: usize,
        active_count: usize,
        active: u32,
    ) -> Result<DepthOccurrence, super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        use super::plan::{CutKind, PlanRole};
        if !self.budget.allow_execution() {
            return Err(self.incomplete().unwrap_or(Incomplete::InvalidState));
        }
        if self.carrier_failed
            || !self
                .carrier
                .is_some_and(|carrier| std::ptr::eq(carrier, precheck.carrier))
            || !self.last_carrier_event.is_some_and(|prior| prior < index)
        {
            return Err(Incomplete::InvalidState);
        }
        if !self.budget.spend(32) {
            return Err(Incomplete::Work);
        }
        let event = precheck.events.get(index).ok_or(Incomplete::InvalidState)?;
        let operation = usize::try_from(event.operation).map_err(|_| Incomplete::InvalidState)?;
        let op = precheck
            .plan
            .operations
            .get(operation)
            .ok_or(Incomplete::InvalidState)?;
        if event.kind != 1
            || event.activation != active
            || event.function as usize != op.function.0
            || event.block as usize != op.block.0
        {
            return Err(Incomplete::InvalidState);
        }
        let work = self.current_work.ok_or(Incomplete::InvalidState)?;
        let current = self.work.get(&work).ok_or(Incomplete::InvalidState)?;
        if current.completed
            || current.pending.is_some()
            || current.entered_activation.is_some()
            || current.reached_event.operation != event.operation
            || current.reached_event.activation != active
        {
            return Err(Incomplete::InvalidState);
        }
        if !self.only_work_and_ancestors_open(work) {
            return Err(Incomplete::InvalidState);
        }
        let (kind, current, attempted) = match (event.subject, op.role) {
            (2, PlanRole::Entry) => {
                let current = u32::try_from(active_count).map_err(|_| Incomplete::Work)?;
                (
                    CutKind::CallDepth,
                    current,
                    current.checked_add(1).ok_or(Incomplete::Work)?,
                )
            }
            (3, PlanRole::Expression) => {
                let mut cursor = work;
                let mut depth = 0u32;
                while cursor != 0 {
                    if !self.budget.spend(17) {
                        return Err(Incomplete::Work);
                    }
                    let row = self.work.get(&cursor).ok_or(Incomplete::InvalidState)?;
                    let ancestor = precheck
                        .plan
                        .operations
                        .get(row.reached_event.operation as usize)
                        .ok_or(Incomplete::InvalidState)?;
                    if ancestor.role != PlanRole::Expression {
                        break;
                    }
                    if row.reached_event.activation != active {
                        return Err(Incomplete::InvalidState);
                    }
                    depth = depth.checked_add(1).ok_or(Incomplete::Work)?;
                    if row.parent >= cursor {
                        return Err(Incomplete::InvalidState);
                    }
                    cursor = row.parent;
                }
                let current = depth.checked_sub(1).ok_or(Incomplete::InvalidState)?;
                (CutKind::ExpressionDepth, current, depth)
            }
            _ => return Err(Incomplete::InvalidState),
        };
        Ok(DepthOccurrence {
            operation,
            kind,
            current,
            attempted,
        })
    }

    /// Source-derived task origin for an actually open work occurrence. An
    /// entry's static declaration origin remains unchanged; an Invoke inherits
    /// its observed parent call task's origin. The result does not seal a
    /// terminal or assert a frame existed before successful entry.
    pub(super) fn task_origin_for_carrier(
        &self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        index: usize,
    ) -> Option<super::plan::ProposedTaskOrigin> {
        use super::plan::{PlanRole, ProposedTaskOrigin};
        use crate::mir::{Origin, OriginKind, Statement};
        if self.carrier_failed
            || !std::ptr::eq(precheck.plan, validated.plan())
            || !self
                .carrier
                .is_some_and(|carrier| std::ptr::eq(carrier, precheck.carrier))
            || !self.last_carrier_event.is_some_and(|prior| prior < index)
        {
            return None;
        }
        // Charge the work scan, open-chain walk and bounded source-block scan.
        // No admission, extraction, peer, or fallible allocation occurs here.
        if !self.budget.spend(64) {
            return None;
        }
        let event = precheck.events.get(index)?;
        if event.sequence != index as u64 {
            return None;
        }
        let operation = usize::try_from(event.operation).ok()?;
        let op = precheck.plan.operations.get(operation)?;
        if event.function as usize != op.function.0 || event.block as usize != op.block.0 {
            return None;
        }
        let work = self.current_work?;
        let current = self.work.get(&work)?;
        if current.completed
            || current.reached_event.operation != event.operation
            || current
                .entered_activation
                .unwrap_or(current.reached_event.activation)
                != event.activation
        {
            return None;
        }
        if !self.only_work_and_ancestors_open(work) {
            return None;
        }
        let row = self.work.get(&work)?;
        let owner = if op.role != PlanRole::Entry {
            Some(op)
        } else if op.function == precheck.plan.root {
            if row.parent != 0 || row.reached_event.activation != 0 {
                return None;
            }
            None
        } else {
            let parent = self.work.get(&row.parent)?;
            if parent.pending != Some(work)
                || parent.reached_event.activation != row.reached_event.activation
            {
                return None;
            }
            let parent_index = usize::try_from(parent.reached_event.operation).ok()?;
            let caller_op = precheck.plan.operations.get(parent_index)?;
            if !matches!(caller_op.expression.as_ref().map(|e| &e.kind),
                Some(crate::hir::ExprKind::Call { function, .. }) if *function == op.function)
            {
                return None;
            }
            Some(caller_op)
        };
        let actual = if let Some(owner) = owner {
            let function = precheck.plan.executable.function(owner.function).ok()?;
            let (_, block) = function.blocks().find(|(id, _)| *id == owner.block)?;
            let origin = if let Some(statement) = block.statements().get(owner.statement) {
                let span = match statement {
                    Statement::Let { span, .. } | Statement::CopyFieldAssign { span, .. } => *span,
                    _ => return None,
                };
                Origin {
                    span,
                    kind: OriginKind::Statement,
                }
            } else if owner.statement == block.statements().len() {
                precheck
                    .plan
                    .executable
                    .origin(owner.function, owner.block)
                    .ok()?
            } else {
                return None;
            };
            ProposedTaskOrigin {
                frame: Some((owner.function, owner.block)),
                origin,
                expression: if owner.role == PlanRole::Expression {
                    Some(owner.expression.as_ref()?.span)
                } else {
                    None
                },
            }
        } else {
            ProposedTaskOrigin {
                frame: None,
                origin: Origin {
                    span: precheck
                        .plan
                        .executable
                        .program
                        .function(precheck.plan.root)
                        .span(),
                    kind: OriginKind::FunctionBoundary,
                },
                expression: None,
            }
        };
        Some(actual)
    }

    /// Match linkage against the independently validated plan and this
    /// invocation's own replay state. This still is not a full replay seal:
    /// the caller must authenticate template occurrence, cuts, queues, slots,
    /// association, terminal chain, carrier census and shared resource budget.
    fn apply_checked(
        &mut self,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        event: &super::carrier::N1EventV1,
        intent: WorkIntent,
        slots: &SlotReplay,
    ) -> bool {
        use super::plan::{EdgeKind, PlanRole};
        use crate::mir::Terminator;
        if !self.budget.allow_slots_execution(slots) || !self.budget.spend(256) {
            return false;
        }
        let plan = validated.plan();
        let Some(op) = plan.operations.get(event.operation as usize) else {
            return false;
        };
        if usize::try_from(event.function).ok() != Some(op.function.0)
            || usize::try_from(event.block).ok() != Some(op.block.0)
        {
            return false;
        }
        let mut child_value = None;
        let mut parent_for_value = 0;
        let mut goto_target = None;
        match intent {
            WorkIntent::Reached {
                parent,
                operand,
                arity,
                continuation,
                producer,
                ..
            } => {
                let parent_op = if parent == 0 {
                    u32::MAX
                } else {
                    let Some(parent) = self.work.get(&parent) else {
                        return false;
                    };
                    parent.reached_event.operation
                };
                let target = match self.successor {
                    Some(next) => {
                        let Some(source) = self.work.get(&next.producer_work) else {
                            return false;
                        };
                        source.selected_target
                    }
                    None => None,
                };
                if !reached_relationship_matches(
                    plan,
                    event,
                    parent_op,
                    operand,
                    arity,
                    continuation,
                    producer,
                    target,
                ) {
                    return false;
                }
            }
            WorkIntent::Suspend {
                work,
                next_operation,
                reason,
                ..
            } => {
                let Some(parent) = self.work.get(&work) else {
                    return false;
                };
                if parent.skipped_child == Some(next_operation) {
                    return false;
                }
                // The exact direct RHS of And is skipped after an observed
                // false left operand, even if a defective trace omits the
                // SHORT_CIRCUIT event before trying to suspend it.
                if matches!(
                    op.expression.as_ref().map(|e| &e.kind),
                    Some(crate::hir::ExprKind::Binary {
                        op: crate::hir::BinaryOp::And,
                        ..
                    })
                ) && op.children.get(1).copied() == Some(next_operation as usize)
                {
                    let Some(left) = parent.last_child else {
                        return false;
                    };
                    if op.children.first().copied() != Some(left.operation as usize)
                        || left.value.kind != 1
                        || left.value.state != 3
                        || left.value.payload0 != 1
                    {
                        return false;
                    }
                }
                let matches = plan
                    .relationships
                    .iter()
                    .filter(|row| {
                        row.operation == next_operation
                            && row.parent_operation == event.operation
                            && row.continuation_operation == event.operation
                            && row.producer_operation == event.operation
                            && row.selected_target.is_none()
                            && if reason == 2 {
                                row.operand_ordinal == u16::MAX && row.parent_operand_arity == 0
                            } else {
                                row.operand_ordinal != u16::MAX && row.parent_operand_arity > 0
                            }
                    })
                    .count();
                if matches != 1 {
                    return false;
                }
            }
            WorkIntent::Complete {
                work,
                disposition,
                result_slot,
                next_work,
                next_operation,
            } => {
                let Some(current) = self.work.get(&work).copied() else {
                    return false;
                };
                let ordinal = (current.reached_event.payload0 >> 32) as u16;
                if current.parent != 0 && ordinal != u16::MAX {
                    if disposition != 1 || result_slot == u32::MAX {
                        return false;
                    }
                    let Ok(slot) = u16::try_from(result_slot) else {
                        return false;
                    };
                    let Some(value) = slots.observation(slot) else {
                        return false;
                    };
                    if value.state != 3
                        || value.activation != event.activation
                        || value.owner != event.function
                        || value.subject != event.operation
                        || ordinal >= 2
                    {
                        return false;
                    }
                    let Some(parent) = self.work.get(&current.parent) else {
                        return false;
                    };
                    if parent.operands[usize::from(ordinal)].is_some() {
                        return false;
                    }
                    child_value = Some(ObservedChild {
                        operation: event.operation,
                        ordinal,
                        value,
                    });
                    parent_for_value = current.parent;
                }
                if next_work != 0 && next_work != current.parent {
                    let Some(parent) = self.work.get(&current.parent) else {
                        return false;
                    };
                    let target = match op.role {
                        PlanRole::Terminator => {
                            let Ok(original) = plan.executable.function(op.function) else {
                                return false;
                            };
                            let Some((_, block)) =
                                original.blocks().find(|(id, _)| *id == op.block)
                            else {
                                return false;
                            };
                            match block.terminator() {
                                Terminator::Branch { .. } => match current.selected_target {
                                    Some(target) => Some(target),
                                    None => return false,
                                },
                                Terminator::Goto { .. } => {
                                    match super::plan::goto_edge(plan, op.function, op.block) {
                                        Ok(edge) if edge.kind == EdgeKind::Goto => {
                                            goto_target = Some(edge.target);
                                            Some(edge.target)
                                        }
                                        _ => return false,
                                    }
                                }
                                _ => return false,
                            }
                        }
                        PlanRole::Statement => None,
                        _ => return false,
                    };
                    let mut rows = plan.relationships.iter().filter(|row| {
                        row.operation == next_operation
                            && row.parent_operation == parent.reached_event.operation
                            && row.operand_ordinal == u16::MAX
                            && row.parent_operand_arity == 0
                            && row.continuation_operation == parent.reached_event.operation
                            && row.producer_operation == event.operation
                            && row.selected_target == target
                    });
                    if rows.next().is_none() || rows.next().is_some() {
                        return false;
                    }
                }
            }
        }
        if !self.apply(event, intent) {
            return false;
        }
        if let Some(value) = child_value {
            let Some(parent) = self.work.get_mut(&parent_for_value) else {
                return false;
            };
            parent.last_child = Some(value);
            parent.operands[usize::from(value.ordinal)] = Some(value);
        }
        if let Some(target) = goto_target {
            let Some(current) = self.work.get_mut(&event.subject) else {
                return false;
            };
            current.selected_target = Some(target);
        }
        true
    }

    /// Bind an entry work item to the actual activation-enter record only
    /// after the independently checked entry cuts have succeeded. The caller
    /// must additionally prove the exact template position, parent stack and
    /// monotonic activation allocation against this same carrier.
    fn observe_entry(
        &mut self,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        work: u32,
        event: &super::carrier::N1EventV1,
    ) -> bool {
        use super::plan::PlanRole;
        if !self.budget.spend(128)
            || event.kind != 5
            || event.subject == 0
            || event.subject == u32::MAX
        {
            return false;
        }
        let Some(row) = self.work.get(&work).copied() else {
            return false;
        };
        let Some(op) = validated
            .plan()
            .operations
            .get(row.reached_event.operation as usize)
        else {
            return false;
        };
        if op.role != PlanRole::Entry
            || row.completed
            || row.pending.is_some()
            || row.entered_activation.is_some()
            || !self.only_work_and_ancestors_open(work)
            || event.function != row.reached_event.function
            || event.block != row.reached_event.block
            || event.operation != row.reached_event.operation
            || event.activation != row.reached_event.activation
            || event.subject == event.activation
            || (row.parent == 0 && (event.activation != 0 || event.subject != 1))
        {
            return false;
        }
        self.work.get_mut(&work).unwrap().entered_activation = Some(event.subject);
        true
    }

    /// Replay a work-linkage record directly from the original carrier slice;
    /// the caller cannot replace it with a constructed intent. This does not
    /// establish template order, cuts, queue state or complete local validity.
    pub(super) fn apply_carrier_work(
        &mut self,
        precheck: &CarrierReplayPrecheck<'c, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        index: usize,
        slots: &SlotReplay,
    ) -> bool {
        if self.carrier_failed || !self.budget.allow_slots_execution(slots) {
            return false;
        }
        // Preserve an already diagnosed slot failure, including resource
        // exhaustion, before reporting this cross-ledger rejection.
        if let Some(error) = slots.incomplete() {
            if self.budget.incomplete.get().is_none() {
                self.budget.incomplete.set(Some(error));
            }
        }
        let ok = self.apply_carrier_work_inner(precheck, validated, index, slots);
        if !ok {
            self.carrier_failed = true;
            if let Some(shared) = self.budget.shared {
                shared.fail(
                    self.budget
                        .incomplete
                        .get()
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        ok
    }

    fn apply_carrier_work_inner(
        &mut self,
        precheck: &CarrierReplayPrecheck<'c, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        index: usize,
        slots: &SlotReplay,
    ) -> bool {
        if !std::ptr::eq(precheck.plan, validated.plan()) || slots.incomplete().is_some() {
            return false;
        }
        match (self.budget.shared, slots.shared) {
            (Some(a), Some(b)) if std::ptr::eq(a, b) => (),
            (None, None) => (),
            _ => return false,
        }
        match slots.carrier {
            Some(carrier) if !std::ptr::eq(carrier, precheck.carrier) => return false,
            None if slots.used != 0 || !slots.generations.is_empty() => return false,
            _ => (),
        }
        if slots.last_carrier_event.is_some_and(|prior| prior >= index) {
            return false;
        }
        match self.carrier {
            Some(carrier) if !std::ptr::eq(carrier, precheck.carrier) => return false,
            None if !self.work.is_empty() => return false,
            None => self.carrier = Some(precheck.carrier),
            Some(_) => (),
        }
        if self.last_carrier_event.is_some_and(|prior| index <= prior) {
            return false;
        }
        let Some(event) = precheck.events.get(index) else {
            return false;
        };
        if event.sequence != index as u64 {
            return false;
        }
        let Some(intent) = decode_work_intent(event) else {
            return false;
        };
        if !self.apply_checked(validated, event, intent, slots) {
            return false;
        }
        let Some(consumed) = self.carrier_work_events.checked_add(1) else {
            return false;
        };
        self.carrier_work_events = consumed;
        self.last_carrier_event = Some(index);
        true
    }

    /// Locate the unique open entry occurrence from an indexed event of the
    /// same retained prechecked carrier. This still needs independent template
    /// position, cut success and activation-stack validation by the driver.
    pub(super) fn observe_carrier_entry(
        &mut self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        index: usize,
    ) -> bool {
        if self.carrier_failed || !self.budget.allow_execution() {
            return false;
        }
        let ok = self.observe_carrier_entry_inner(precheck, validated, index);
        if !ok {
            self.carrier_failed = true;
            if let Some(shared) = self.budget.shared {
                shared.fail(
                    self.budget
                        .incomplete
                        .get()
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        ok
    }

    fn observe_carrier_entry_inner(
        &mut self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        index: usize,
    ) -> bool {
        if !std::ptr::eq(precheck.plan, validated.plan())
            || !self
                .carrier
                .is_some_and(|carrier| std::ptr::eq(carrier, precheck.carrier))
            || self.last_carrier_event.is_some_and(|prior| index <= prior)
            || !self.budget.spend(17)
        {
            return false;
        }
        let Some(event) = precheck.events.get(index) else {
            return false;
        };
        if event.kind != 5 || event.sequence != index as u64 {
            return false;
        }
        let Some(work) = self.current_work else {
            return false;
        };
        if !self.observe_entry(validated, work, event) {
            return false;
        }
        self.last_carrier_event = Some(index);
        true
    }

    /// Bind a branch/short-circuit observation to the same retained carrier.
    /// Work selection is accepted only after that work's own state and
    /// original-MIR branch relationship have been independently checked.
    pub(super) fn observe_carrier_control(
        &mut self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        index: usize,
        work: u32,
    ) -> bool {
        if self.carrier_failed || !self.budget.allow_execution() {
            return false;
        }
        let ok = self.observe_carrier_control_inner(precheck, validated, index, work);
        if !ok {
            self.carrier_failed = true;
            if let Some(shared) = self.budget.shared {
                shared.fail(
                    self.budget
                        .incomplete
                        .get()
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        ok
    }

    fn observe_carrier_control_inner(
        &mut self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        index: usize,
        work: u32,
    ) -> bool {
        if !std::ptr::eq(precheck.plan, validated.plan())
            || !self
                .carrier
                .is_some_and(|carrier| std::ptr::eq(carrier, precheck.carrier))
            || self.last_carrier_event.is_some_and(|prior| index <= prior)
        {
            return false;
        }
        let Some(event) = precheck.events.get(index) else {
            return false;
        };
        if event.sequence != index as u64 {
            return false;
        }
        let ok = match event.kind {
            9 => self.observe_branch(validated, work, event),
            10 => self.observe_short(validated, work, event),
            _ => false,
        };
        if ok {
            self.last_carrier_event = Some(index);
        }
        ok
    }

    /// Match a BRANCH event to the actual completed condition slot from this
    /// replay before that slot is retired; no peer or expected ledger is read.
    fn observe_branch(
        &mut self,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        work: u32,
        event: &super::carrier::N1EventV1,
    ) -> bool {
        use super::plan::PlanRole;
        if !self.budget.spend(192) {
            return false;
        }
        let Some(current) = self.work.get(&work).copied() else {
            return false;
        };
        if current.completed
            || current.pending.is_some()
            || current.selected_target.is_some()
            || !self.only_work_and_ancestors_open(work)
        {
            return false;
        }
        let plan = validated.plan();
        let Some(op) = plan
            .operations
            .get(current.reached_event.operation as usize)
        else {
            return false;
        };
        let Some(child) = current.last_child else {
            return false;
        };
        if op.role != PlanRole::Terminator
            || op.children.len() != 1
            || usize::try_from(child.operation).ok() != Some(op.children[0])
            || child.value.state != 3
            || child.value.kind != 1
            || child.value.nominal != 0xffff_fffe
            || child.value.mask != 0
            || child.value.payload1 != 0
            || child.value.payload0 > 1
            || event.kind != 9
            || event.function != current.reached_event.function
            || event.block != current.reached_event.block
            || event.operation != current.reached_event.operation
            || event.activation != current.reached_event.activation
            || event.payload0 != child.value.payload0
        {
            return false;
        }
        let Ok(edge) = super::plan::selected_branch_edge(
            plan,
            op.function,
            op.block,
            child.value.payload0 == 1,
        ) else {
            return false;
        };
        if event.subject != edge.id || event.payload1 != edge.target.0 as u64 {
            return false;
        }
        self.work.get_mut(&work).unwrap().selected_target = Some(edge.target);
        true
    }

    /// Bind a lawful And short circuit to the actual completed left Bool and
    /// forbid later suspension of the exact skipped direct RHS operation.
    fn observe_short(
        &mut self,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        work: u32,
        event: &super::carrier::N1EventV1,
    ) -> bool {
        use crate::hir::{BinaryOp, ExprKind};
        if !self.budget.spend(128) {
            return false;
        }
        let Some(current) = self.work.get(&work).copied() else {
            return false;
        };
        if current.completed
            || current.pending.is_some()
            || current.skipped_child.is_some()
            || !self.only_work_and_ancestors_open(work)
        {
            return false;
        }
        let plan = validated.plan();
        let Some(op) = plan
            .operations
            .get(current.reached_event.operation as usize)
        else {
            return false;
        };
        let Some(child) = current.last_child else {
            return false;
        };
        if !matches!(
            op.expression.as_ref().map(|e| &e.kind),
            Some(ExprKind::Binary {
                op: BinaryOp::And,
                ..
            })
        ) || op.children.len() != 2
            || usize::try_from(child.operation).ok() != Some(op.children[0])
            || child.value.state != 3
            || child.value.kind != 1
            || child.value.nominal != 0xffff_fffe
            || child.value.mask != 0
            || child.value.payload0 != 0
            || child.value.payload1 != 0
            || event.kind != 10
            || event.function != current.reached_event.function
            || event.block != current.reached_event.block
            || event.operation != current.reached_event.operation
            || event.activation != current.reached_event.activation
            || event.payload0 != 0
            || usize::try_from(event.subject).ok() != Some(op.children[1])
            || event.payload1 != (current.reached_event.payload1 as u32) as u64
        {
            return false;
        }
        self.work.get_mut(&work).unwrap().skipped_child = Some(event.subject);
        true
    }

    /// Recompute one actual reached Binary from validated same-invocation
    /// operand generations; source slots are never widened or rewritten.
    /// The caller must still validate the actual result/trap slot, event,
    /// terminal chain, outcome, ordered occurrence and comparison boundary.
    fn binary_result(
        &self,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        work: u32,
    ) -> Option<ReplayedBinary> {
        use crate::hir::{BinaryOp, ExprKind, ExprType};
        if !self.budget.spend(192) {
            return None;
        }
        let current = self.work.get(&work)?;
        if current.completed
            || current.pending.is_some()
            || !self.only_work_and_ancestors_open(work)
        {
            return None;
        }
        let plan = validated.plan();
        let operation = plan
            .operations
            .get(current.reached_event.operation as usize)?;
        let expression = operation.expression.as_ref()?;
        let ExprKind::Binary { op, .. } = &expression.kind else {
            return None;
        };
        if operation.children.len() != 2 {
            return None;
        }
        let lhs = current.operands[0]?;
        if usize::try_from(lhs.operation).ok()? != operation.children[0] || lhs.ordinal != 0 {
            return None;
        }
        if *op == BinaryOp::And {
            if lhs.value.state != 3
                || lhs.value.kind != 1
                || lhs.value.nominal != 0xffff_fffe
                || lhs.value.mask != 0
                || lhs.value.payload1 != 0
                || lhs.value.payload0 > 1
            {
                return None;
            }
            if lhs.value.payload0 == 0 {
                return (current.skipped_child == u32::try_from(operation.children[1]).ok()
                    && current.operands[1].is_none())
                .then_some(ReplayedBinary::Bool(false));
            }
            let rhs = current.operands[1]?;
            if usize::try_from(rhs.operation).ok()? != operation.children[1]
                || rhs.ordinal != 1
                || rhs.value.state != 3
                || rhs.value.kind != 1
                || rhs.value.nominal != 0xffff_fffe
                || rhs.value.mask != 0
                || rhs.value.payload1 != 0
                || rhs.value.payload0 > 1
            {
                return None;
            }
            return Some(ReplayedBinary::Bool(rhs.value.payload0 == 1));
        }
        let rhs = current.operands[1]?;
        if usize::try_from(rhs.operation).ok()? != operation.children[1] || rhs.ordinal != 1 {
            return None;
        }
        let integer = |value: SlotObservation| -> Option<i64> {
            if value.kind != 2 || value.state != 3 || value.mask != 0 || value.payload1 != 0 {
                return None;
            }
            let number = value.payload0 as i64;
            if value.nominal != 0xffff_fffd {
                let range = plan
                    .executable
                    .program
                    .ranges
                    .get(usize::try_from(value.nominal).ok()?)?;
                if number < range.min || number > range.max {
                    return None;
                }
            }
            Some(number)
        };
        let left = i128::from(integer(lhs.value)?);
        let right = i128::from(integer(rhs.value)?);
        match op {
            BinaryOp::LessEqual => Some(ReplayedBinary::Bool(left <= right)),
            BinaryOp::Equal => Some(ReplayedBinary::Bool(left == right)),
            BinaryOp::Subtract => {
                let ExprType::Range(range) = expression.ty else {
                    return None;
                };
                let nominal = u32::try_from(range.0).ok()?;
                let bounds = plan.executable.program.ranges.get(range.0)?;
                let result = left.checked_sub(right)?;
                if result < i128::from(bounds.min) || result > i128::from(bounds.max) {
                    Some(ReplayedBinary::RangeTrap {
                        nominal,
                        value: result,
                    })
                } else {
                    Some(ReplayedBinary::Range {
                        nominal,
                        value: i64::try_from(result).ok()?,
                    })
                }
            }
            _ => None,
        }
    }

    /// Populate only arithmetic operands in the occurrence context from the
    /// retained local input generations. A later template check must still
    /// match the actual result/trap event and carrier slot.
    pub(super) fn set_binary_context(
        &self,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        work: u32,
        context: &mut OperandContext,
    ) -> bool {
        if !self.budget.allow_execution() {
            return false;
        }
        context.computed_low = None;
        context.trap_low = None;
        context.trap_high = None;
        match self.binary_result(validated, work) {
            Some(ReplayedBinary::Bool(value)) => context.computed_low = Some(u64::from(value)),
            Some(ReplayedBinary::Range { value, .. }) => context.computed_low = Some(value as u64),
            Some(ReplayedBinary::RangeTrap { value, .. }) => {
                let bits = value as u128;
                context.trap_low = Some(bits as u64);
                context.trap_high = Some((bits >> 64) as u64);
            }
            None => return false,
        }
        true
    }

    /// Bind a native subtraction trap to this carrier's actual operand
    /// generations, exact i128 result, slot/header/event and terminal chain.
    /// Association, complete occurrence/queue/cut replay and outcome proof
    /// remain mandatory before constructing any semantic view.
    pub(super) fn binary_trap_matches(
        &self,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        carrier: &super::carrier::N1CarrierV1,
        work: u32,
        event_index: usize,
    ) -> bool {
        let ok = self.binary_trap_matches_inner(validated, carrier, work, event_index);
        if !ok {
            if let Some(shared) = self.budget.shared {
                shared.fail(
                    self.budget
                        .incomplete
                        .get()
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        ok
    }
    fn binary_trap_matches_inner(
        &self,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        carrier: &super::carrier::N1CarrierV1,
        work: u32,
        event_index: usize,
    ) -> bool {
        if self.carrier_failed
            || !self
                .carrier
                .is_some_and(|bound| std::ptr::eq(bound, carrier))
            || !self
                .last_carrier_event
                .is_some_and(|prior| prior < event_index)
            || self.current_work != Some(work)
        {
            return false;
        }
        let Some(ReplayedBinary::RangeTrap { nominal, value }) =
            self.binary_result(validated, work)
        else {
            return false;
        };
        if !native_trap_fragments_consistent(validated, carrier, event_index) {
            return false;
        }
        let Some(event) = carrier.events.get(event_index) else {
            return false;
        };
        let Some(current) = self.work.get(&work) else {
            return false;
        };
        let Some(slot) = carrier.slots.get(event.subject as usize) else {
            return false;
        };
        let bits = value as u128;
        if event.operation != current.reached_event.operation
            || slot.nominal_type != nominal
            || event.payload0 != bits as u64
            || event.payload1 != (bits >> 64) as u64
        {
            return false;
        }
        self.terminal_chain_matches(carrier, work, event.operation, 2)
    }

    /// Construct and validate the current open chain without allocating. A
    /// parent must be older than its child, so cycles cannot be hidden.
    fn open_chain(&self, mut cursor: u32, mut pending: Option<u32>) -> bool {
        let mut len = 0usize;
        loop {
            // 16 comparisons bound a binary search over the carrier cap.
            if !self.budget.spend(17) || len == super::carrier::EVENT_CAPACITY {
                return false;
            }
            let Some(row) = self.work.get(&cursor) else {
                return false;
            };
            if row.completed || pending.is_some_and(|p| row.pending != Some(p)) {
                return false;
            }
            len += 1;
            if row.parent == 0 {
                break;
            }
            if row.parent >= cursor {
                return false;
            }
            pending = Some(cursor);
            cursor = row.parent;
        }
        // Every visited row is distinct and open. Equality proves no other
        // open row exists without a quadratic scan of all completed work.
        len == self.open_count
    }

    fn only_work_and_ancestors_open(&self, work: u32) -> bool {
        self.open_chain(work, None)
    }

    fn apply(&mut self, event: &super::carrier::N1EventV1, intent: WorkIntent) -> bool {
        // Reached IDs are monotonic, so insertion appends without shifting.
        if !self.budget.allow_execution() || !self.budget.spend(65) || event.operation == u32::MAX {
            return false;
        }
        match intent {
            WorkIntent::Reached {
                work,
                parent,
                operand,
                arity,
                continuation,
                producer,
            } => {
                if self.work.len() >= super::carrier::EVENT_CAPACITY
                    || event.kind != 2
                    || !real_work_identity(work)
                    || work <= self.last_work
                    || event.subject != work
                    || event.payload0
                        != (u64::from(parent)
                            | (u64::from(operand) << 32)
                            | (u64::from(arity) << 48))
                    || event.payload1 != (u64::from(continuation) | (u64::from(producer) << 32))
                {
                    return false;
                }
                let mut assign_now = false;
                let mut attach = false;
                let mut consume_successor = false;
                if parent == 0 {
                    if !self.work.is_empty()
                        || self.open_count != 0
                        || self.successor.is_some()
                        || operand != u16::MAX
                        || arity != 0
                        || continuation != u32::MAX
                        || producer != u32::MAX
                        || work <= self.last_assigned
                    {
                        return false;
                    }
                    assign_now = true;
                } else {
                    if self.current_work != Some(parent) {
                        return false;
                    }
                    let Some(p) = self.work.get(&parent).copied() else {
                        return false;
                    };
                    if p.completed
                        || !self.only_work_and_ancestors_open(parent)
                        || continuation != p.reached_event.operation
                    {
                        return false;
                    }
                    let direct = operand != u16::MAX;
                    if (direct
                        && (arity == 0
                            || operand >= arity
                            || producer != p.reached_event.operation))
                        || (!direct && arity != 0)
                    {
                        return false;
                    }
                    match p.pending {
                        Some(id) if id == work => {
                            // A suspended child must match the exact queued pair,
                            // reason, continuation and producer, not only its ID.
                            let Some(suspend) = p.pending_event else {
                                return false;
                            };
                            let next_operation = (suspend.payload0 >> 32) as u32;
                            let next_id = suspend.payload0 as u32;
                            let suspend_continuation = suspend.payload1 as u32;
                            let reason = (suspend.payload1 >> 32) as u32;
                            if self.successor.is_some()
                                || next_id != work
                                || next_operation != event.operation
                                || suspend_continuation != continuation
                                || producer != p.reached_event.operation
                                || (reason == 2 && direct)
                                || (reason != 2 && !direct)
                            {
                                return false;
                            }
                        }
                        Some(_) => return false,
                        None => {
                            // Non-operand body/control work may be scheduled without
                            // a synthetic suspension. The independent MIR/CFG guard
                            // still proves the exact initial or successor operation.
                            if direct {
                                return false;
                            }
                            if let Some(next) = self.successor {
                                if next.work != work
                                    || next.operation != event.operation
                                    || next.parent != parent
                                    || next.producer != producer
                                {
                                    return false;
                                }
                                consume_successor = true;
                            } else {
                                if p.contained_started
                                    || producer != p.reached_event.operation
                                    || work <= self.last_assigned
                                {
                                    return false;
                                }
                                assign_now = true;
                            }
                            attach = true;
                        }
                    }
                }
                if assign_now {
                    self.last_assigned = work;
                }
                if consume_successor {
                    self.successor = None;
                }
                if attach {
                    let p = self.work.get_mut(&parent).unwrap();
                    p.pending = Some(work);
                    p.pending_event = None;
                    p.contained_started = true;
                }
                if !self.work.insert(
                    work,
                    WorkShadow {
                        parent,
                        pending: None,
                        pending_event: None,
                        reached_event: *event,
                        entered_activation: None,
                        contained_started: false,
                        last_child: None,
                        operands: [None; 2],
                        selected_target: None,
                        skipped_child: None,
                        completed: false,
                    },
                ) {
                    return false;
                }
                self.last_work = work;
                self.open_count += 1;
                self.current_work = Some(work);
                true
            }
            WorkIntent::Suspend {
                work,
                next_work,
                next_operation,
                continuation,
                reason,
            } => {
                if event.kind != 3
                    || event.subject != work
                    || !real_work_identity(next_work)
                    || next_work <= self.last_assigned
                    || next_operation == u32::MAX
                    || continuation != event.operation
                    || self.successor.is_some()
                    || !(1..=3).contains(&reason)
                    || event.payload0 != (u64::from(next_work) | (u64::from(next_operation) << 32))
                    || event.payload1 != (u64::from(continuation) | (u64::from(reason) << 32))
                {
                    return false;
                }
                if self.current_work != Some(work) || !self.only_work_and_ancestors_open(work) {
                    return false;
                }
                match self.work.get_mut(&work) {
                    Some(parent)
                        if !parent.completed
                            && parent.pending.is_none()
                            && parent.reached_event.function == event.function
                            && parent.reached_event.block == event.block
                            && parent.reached_event.operation == event.operation
                            && parent
                                .entered_activation
                                .unwrap_or(parent.reached_event.activation)
                                == event.activation =>
                    {
                        parent.pending = Some(next_work);
                        parent.pending_event = Some(*event);
                        self.last_assigned = next_work;
                        true
                    }
                    _ => false,
                }
            }
            WorkIntent::Complete {
                work,
                disposition,
                result_slot,
                next_work,
                next_operation,
            } => {
                if event.kind != 4
                    || event.subject != work
                    || !(1..=4).contains(&disposition)
                    || event.payload0 != (u64::from(disposition) | (u64::from(result_slot) << 32))
                    || event.payload1 != (u64::from(next_work) | (u64::from(next_operation) << 32))
                {
                    return false;
                }
                let Some(current) = self.work.get(&work).copied() else {
                    return false;
                };
                if current.completed
                    || current.pending.is_some()
                    || self.current_work != Some(work)
                    || !self.only_work_and_ancestors_open(work)
                    || current.reached_event.function != event.function
                    || current.reached_event.block != event.block
                    || current.reached_event.operation != event.operation
                    || current
                        .entered_activation
                        .unwrap_or(current.reached_event.activation)
                        != event.activation
                {
                    return false;
                }
                if current.parent != 0 {
                    match self.work.get(&current.parent) {
                        Some(parent) if !parent.completed && parent.pending == Some(work) => {}
                        _ => return false,
                    }
                }
                if self.successor.is_some() {
                    return false;
                }
                if next_work != 0 && !real_work_identity(next_work) {
                    return false;
                }
                let next = if next_work == 0 {
                    if next_operation != u32::MAX || current.parent != 0 {
                        return false;
                    }
                    None
                } else if next_work == current.parent {
                    let Some(parent) = self.work.get(&current.parent) else {
                        return false;
                    };
                    if next_operation != parent.reached_event.operation {
                        return false;
                    }
                    None
                } else {
                    if current.parent == 0
                        || next_work <= self.last_assigned
                        || next_operation == u32::MAX
                    {
                        return false;
                    }
                    Some(FreshSuccessor {
                        work: next_work,
                        operation: next_operation,
                        parent: current.parent,
                        producer: current.reached_event.operation,
                        producer_work: work,
                    })
                };
                self.work.get_mut(&work).unwrap().completed = true;
                self.open_count -= 1;
                self.current_work = (current.parent != 0).then_some(current.parent);
                if current.parent != 0 {
                    let parent = self.work.get_mut(&current.parent).unwrap();
                    parent.pending = None;
                    parent.pending_event = None;
                }
                if let Some(next) = next {
                    self.last_assigned = next.work;
                    self.successor = Some(next);
                }
                true
            }
        }
    }

    pub(super) fn only_ancestor_chain_open(&self, stopped: u32) -> bool {
        self.open_chain(stopped, None)
    }

    /// Necessary-only normal-completion census over already replayed work.
    /// This does not establish that the caller selected the proper root,
    /// consumed the carrier, replayed occurrence templates, or validated any
    /// slot, cut, activation, outcome, or final semantic view.
    fn normal_completion_census(&self, reached: usize, root_operation: u32) -> bool {
        if !self.budget.spend(self.work.len().saturating_add(17))
            || reached == 0
            || self.work.len() != reached
            || self.open_count != 0
            || self.current_work.is_some()
            || self.successor.is_some()
        {
            return false;
        }
        let mut root = None;
        for row in self.work.values() {
            if !row.completed || row.pending.is_some() || row.pending_event.is_some() {
                return false;
            }
            if row.parent == 0 {
                if row.reached_event.operation != root_operation || root.replace(()).is_some() {
                    return false;
                }
            }
        }
        root.is_some()
    }

    /// Check the EV2 nominal `compute` work census after all carrier work
    /// records have been replayed through the ordered work-linkage machinery.
    /// The exact 1,675/1,675/1,157 counts come from EV2, not a peer or a
    /// product's observed behavior. This is a necessary component only: the
    /// enclosing validator must still replay every occurrence, cut, slot,
    /// activation, branch, delivery and result before it can seal a view.
    fn nominal_compute_completion_matches_inner(
        &self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
    ) -> bool {
        use super::plan::PlanRole;
        let plan = validated.plan();
        if self.carrier_failed
            || !std::ptr::eq(precheck.plan, plan)
            || !self
                .carrier
                .is_some_and(|carrier| std::ptr::eq(carrier, precheck.carrier))
            || precheck.input.root != 2
            || plan.root.0 != 2
            || precheck.carrier.header.primary != 2
            || precheck.carrier.header.evidence != 1
            || precheck.carrier.header.fuel_used != 1675
        {
            return false;
        }
        let Some(scan) = precheck
            .events
            .len()
            .checked_mul(2)
            .and_then(|n| n.checked_add(plan.operations.len()))
        else {
            return false;
        };
        if !self.budget.spend(scan) {
            return false;
        }
        let mut entries = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.role == PlanRole::Entry && op.function == plan.root);
        let Some((entry, _)) = entries.next() else {
            return false;
        };
        if entries.next().is_some() {
            return false;
        }
        let Ok(entry) = u32::try_from(entry) else {
            return false;
        };
        if !self.normal_completion_census(1675, entry) {
            return false;
        }
        let mut reached = 0usize;
        let mut suspended = 0usize;
        let mut completed = 0usize;
        let mut deliveries = 0usize;
        let mut terminals = 0usize;
        for event in precheck.events {
            match event.kind {
                2 => reached += 1,
                3 => suspended += 1,
                4 => completed += 1,
                11 => deliveries += 1,
                14 => terminals += 1,
                _ => (),
            }
        }
        let Some(work_records) = reached
            .checked_add(suspended)
            .and_then(|n| n.checked_add(completed))
        else {
            return false;
        };
        let Some(last) = precheck.events.last() else {
            return false;
        };
        reached == 1675
            && suspended == 1157
            && completed == 1675
            && self.carrier_work_events == work_records
            && deliveries == 1
            && terminals == 1
            && last.kind == 14
            && last.sequence == (precheck.events.len() - 1) as u64
            && last.subject == 2
            && last.payload0 == precheck.carrier.header.fuel_used
            && last.payload1 == precheck.carrier.header.storage_high_water
    }

    pub(super) fn nominal_compute_completion_matches(
        &self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
    ) -> bool {
        let ok = self.nominal_compute_completion_matches_inner(precheck, validated);
        if !ok {
            if let Some(shared) = self.budget.shared {
                shared.fail(
                    self.budget
                        .incomplete
                        .get()
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        ok
    }

    /// Necessary-only FA5 completion census over the work already replayed.
    /// The caller must independently bind `stopped` and the expected counts to
    /// the selected original-MIR occurrence, input row and terminal primary.
    /// This does not establish ordered occurrence, carrier, slot or outcome
    /// validity and cannot construct a validated execution view.
    fn terminal_completion_census(&self, stopped: u32, reached: usize, completed: usize) -> bool {
        if !self.budget.spend(self.work.len().saturating_add(17))
            || self.current_work != Some(stopped)
            || self.successor.is_some()
            || self.work.len() != reached
            || self.open_count.checked_add(completed) != Some(reached)
            || !self
                .work
                .get(&stopped)
                .is_some_and(|row| row.pending.is_none())
            || !self.only_ancestor_chain_open(stopped)
        {
            return false;
        }
        self.work.values().filter(|row| row.completed).count() == completed
    }

    /// Necessary-only check for the exact nominal trap completion set on the
    /// same carrier and independently validated plan. It requires every carrier
    /// work record to have been consumed in order. Template, slot, arithmetic,
    /// depth, geometry and outcome proofs remain separate; this is not a seal.
    pub(super) fn nominal_trap_completion_matches(
        &self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
    ) -> bool {
        let ok = self.nominal_trap_completion_matches_inner(precheck, validated);
        if !ok {
            if let Some(shared) = self.budget.shared {
                shared.fail(
                    self.budget
                        .incomplete
                        .get()
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        ok
    }

    fn nominal_trap_completion_matches_inner(
        &self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
    ) -> bool {
        if self.carrier_failed
            || !std::ptr::eq(precheck.plan, validated.plan())
            || !self
                .carrier
                .is_some_and(|carrier| std::ptr::eq(carrier, precheck.carrier))
            || precheck.input.root != 3
            || precheck.input.fuel_limit != 18
            || precheck.input.storage_limit != 1264
            || precheck.input.call_depth_limit != 2
            || precheck.input.expression_depth_limit != 2
            || precheck.input.event_budget != 16384
            || precheck.carrier.header.primary != 3
        {
            return false;
        }
        let Some(scan) = precheck.events.len().checked_add(8192) else {
            return false;
        };
        if !self.budget.spend(scan) {
            return false;
        }
        let Some(chain) = trap_terminal_chain_from_validated_plan(validated.plan()) else {
            return false;
        };
        let Some(stopped) = self.current_work else {
            return false;
        };
        if !self.terminal_completion_census(stopped, 18, 12) {
            return false;
        }
        let work_records = precheck
            .events
            .iter()
            .filter(|event| matches!(event.kind, 2 | 3 | 4))
            .count();
        if self.carrier_work_events != work_records {
            return false;
        }
        let mut present = 0u32;
        for row in self.work.values() {
            let operation = row.reached_event.operation;
            if operation >= 18 {
                return false;
            }
            let bit = 1u32 << operation;
            if present & bit != 0 || row.completed == chain.contains(&operation) {
                return false;
            }
            present |= bit;
        }
        if present != (1u32 << 18) - 1 {
            return false;
        }
        let mut work = stopped;
        for (index, &operation) in chain.iter().enumerate() {
            let Some(row) = self.work.get(&work) else {
                return false;
            };
            if row.completed || row.reached_event.operation != operation {
                return false;
            }
            if index + 1 == chain.len() {
                if row.parent != 0 {
                    return false;
                }
            } else {
                if row.parent == 0 {
                    return false;
                }
                work = row.parent;
            }
        }
        let Some(last) = precheck.events.len().checked_sub(1) else {
            return false;
        };
        self.terminal_record_identity_matches(precheck, validated, last)
    }

    /// Validate the disposition-specific leaves of a *reached* terminal work
    /// item against this invocation's retained suspension chain. This is one
    /// component only: the caller must independently establish the selected
    /// stopped occurrence, plan template, slots, counters and final terminal.
    /// A failed fuel cut still retains the selected work's reached record.
    pub(super) fn reached_terminal_leaves_match(
        &self,
        stopped: u32,
        stopped_operation: u32,
        disposition: u32,
        leaves: &[super::carrier::N1EventV1],
    ) -> bool {
        let mut activations = [0u32; super::carrier::EVENT_CAPACITY];
        let mut ancestors = [u32::MAX; super::carrier::EVENT_CAPACITY];
        self.reached_terminal_leaves_match_in(
            stopped,
            stopped_operation,
            disposition,
            leaves,
            &mut activations,
            &mut ancestors,
        )
    }

    fn reached_terminal_leaves_match_in(
        &self,
        stopped: u32,
        stopped_operation: u32,
        disposition: u32,
        leaves: &[super::carrier::N1EventV1],
        activations: &mut [u32],
        ancestors: &mut [u32],
    ) -> bool {
        if !(2..=3).contains(&disposition)
            || !self.only_ancestor_chain_open(stopped)
            || activations.is_empty()
            || activations.len() != ancestors.len()
        {
            return false;
        }
        let Some(first) = self.work.get(&stopped) else {
            return false;
        };
        if first.reached_event.operation != stopped_operation || first.pending.is_some() {
            return false;
        }
        let first_activation = first
            .entered_activation
            .unwrap_or(first.reached_event.activation);
        let mut groups = usize::from(first_activation != 0);
        if groups != 0 {
            activations[0] = first_activation;
        }
        let mut current = stopped;
        loop {
            if !self.budget.spend(34) {
                return false;
            }
            let Some(row) = self.work.get(&current) else {
                return false;
            };
            let parent = row.parent;
            if parent == 0 {
                break;
            }
            let Some(ancestor) = self.work.get(&parent) else {
                return false;
            };
            let activation = ancestor
                .entered_activation
                .unwrap_or(ancestor.reached_event.activation);
            if activation == 0 {
                if groups != 0 {
                    return false;
                }
                current = parent;
                continue;
            }
            if groups == 0 {
                activations[0] = activation;
                ancestors[0] = ancestor.reached_event.operation;
                groups = 1;
            } else if activation == activations[groups - 1] {
                if ancestors[groups - 1] == u32::MAX {
                    ancestors[groups - 1] = ancestor.reached_event.operation;
                }
            } else {
                // Active ancestors were entered earlier and cannot recur.
                if activation >= activations[groups - 1] || groups == activations.len() {
                    return false;
                }
                activations[groups] = activation;
                ancestors[groups] = ancestor.reached_event.operation;
                groups += 1;
            }
            current = parent;
        }
        if !self.budget.spend(groups)
            || leaves.len() != groups
            || (groups != 0 && activations[groups - 1] != 1)
        {
            return false;
        }
        leaves.iter().enumerate().all(|(i, leave)| {
            let parent = activations
                .get(i + 1)
                .copied()
                .filter(|_| i + 1 < groups)
                .unwrap_or(0);
            leave.kind == 6
                && leave.subject == activations[i]
                && leave.activation == parent
                && leave.payload0
                    == (u64::from(stopped_operation) | (u64::from(ancestors[i]) << 32))
                && leave.payload1 == (u64::from(u32::MAX) | (u64::from(disposition) << 32))
        })
    }

    /// Bind a terminal-ancestry proof to the actual retained carrier, not a
    /// caller-supplied synthesized leave slice. Cut/slot/plan/outcome/nonce
    /// validation and the complete replay seal remain independent gates.
    fn terminal_chain_matches(
        &self,
        carrier: &super::carrier::N1CarrierV1,
        stopped: u32,
        stopped_operation: u32,
        disposition: u32,
    ) -> bool {
        if !(2..=3).contains(&disposition)
            || carrier.header.evidence != 1
            || carrier.header.dropped_events != 0
            || carrier.header.event_count as usize > super::carrier::EVENT_CAPACITY
        {
            return false;
        }
        let events = &carrier.events[..carrier.header.event_count as usize];
        let Some(scan) = events.len().checked_mul(4).and_then(|n| n.checked_add(16)) else {
            return false;
        };
        if !self.budget.spend(scan)
            || !framing_is_bounded(events, carrier.header.event_capacity as usize)
        {
            return false;
        }
        let Some(last) = events.last() else {
            return false;
        };
        if last.kind != 14
            || last.subject != carrier.header.primary
            || last.payload0 != carrier.header.fuel_used
            || last.payload1 != carrier.header.storage_high_water
            || events.iter().filter(|e| e.kind == 14).count() != 1
            || (disposition == 2 && carrier.header.primary != 3)
            || (disposition == 3 && !(4..=7).contains(&carrier.header.primary))
        {
            return false;
        }
        let Some(row) = self.work.get(&stopped) else {
            return false;
        };
        let Ok(sequence) = usize::try_from(row.reached_event.sequence) else {
            return false;
        };
        if row.reached_event.operation != stopped_operation
            || events.get(sequence) != Some(&row.reached_event)
        {
            return false;
        }
        let marker_kind = if disposition == 2 { 12 } else { 13 };
        let mut markers = events
            .iter()
            .enumerate()
            .filter(|(_, event)| event.kind == marker_kind);
        let Some((index, marker)) = markers.next() else {
            return false;
        };
        if markers.next().is_some()
            || marker.operation != stopped_operation
            || (marker.function, marker.block)
                != (row.reached_event.function, row.reached_event.block)
            || marker.activation
                != row
                    .entered_activation
                    .unwrap_or(row.reached_event.activation)
            || index <= sequence
            || index + 1 >= events.len()
        {
            return false;
        }
        let leaves = &events[index + 1..events.len() - 1];
        if !leaves.iter().all(|event| event.kind == 6) {
            return false;
        }
        self.reached_terminal_leaves_match(stopped, stopped_operation, disposition, leaves)
    }

    /// Reconcile the actual stopped operation's TERMINAL/header identity
    /// separately from the live activation and inherited task origin. In
    /// particular a failed nested Entry names the callee's static operation,
    /// while its activation/origin still belong to the caller. This is only
    /// a necessary terminal proof; full event, slot, limits, outcome and
    /// final-census checks remain mandatory before creating a view.
    pub(super) fn terminal_record_identity_matches(
        &self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        index: usize,
    ) -> bool {
        let ok = self.terminal_record_identity_matches_inner(precheck, validated, index);
        if !ok {
            if let Some(shared) = self.budget.shared {
                shared.fail(
                    self.budget
                        .incomplete
                        .get()
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        ok
    }
    fn terminal_record_identity_matches_inner(
        &self,
        precheck: &CarrierReplayPrecheck<'_, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        index: usize,
    ) -> bool {
        use crate::mir::OriginKind;
        if self.carrier_failed
            || !self
                .carrier
                .is_some_and(|carrier| std::ptr::eq(carrier, precheck.carrier))
            || index.checked_add(1) != Some(precheck.events.len())
        {
            return false;
        }
        if !self.budget.spend(17) {
            return false;
        }
        let Some(event) = precheck.events.get(index) else {
            return false;
        };
        if event.kind != 14 || event.sequence != index as u64 {
            return false;
        }
        let Some(work) = self.current_work else {
            return false;
        };
        let Some(row) = self.work.get(&work) else {
            return false;
        };
        let Some(origin) = self.task_origin_for_carrier(precheck, validated, index) else {
            return false;
        };
        let origin_tag = match origin.origin.kind {
            OriginKind::FunctionBoundary => 1,
            OriginKind::Statement => 2,
            OriginKind::If => 3,
            OriginKind::While => 4,
            _ => return false,
        };
        if !terminal_identity_fields_match(
            (event.function, event.block, event.operation),
            (
                row.reached_event.function,
                row.reached_event.block,
                row.reached_event.operation,
            ),
            (
                precheck.carrier.header.terminal_function,
                precheck.carrier.header.terminal_block,
                precheck.carrier.header.terminal_origin,
            ),
            origin_tag,
        ) {
            return false;
        }
        let disposition = match precheck.carrier.header.primary {
            3 => 2,
            4..=7 => 3,
            _ => return false,
        };
        self.terminal_chain_matches(precheck.carrier, work, event.operation, disposition)
    }
}

/// Closed operation classes used while deriving event templates from the
/// approved MIR. The dynamic variant, exact ordered steps and slot/cut facts
/// remain independently required; a class or its ceiling is not a template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OperationClass {
    EntryZero,
    EntryOne,
    LetRecordMove,
    LetScalar,
    FieldAssign,
    Goto,
    Branch,
    RootReturn,
    CalleeReturn,
    LiteralOrFieldRead,
    ScalarRead,
    RecordMoveRead,
    CallZero,
    CallOne,
    EagerBinary,
    ShortAnd,
    RecordConstruct,
}

pub(super) fn operation_class(
    plan: &super::plan::NativePlanV1<'_>,
    index: usize,
) -> Option<OperationClass> {
    operation_class_accounted(plan, index, &|_| Ok(()))
        .ok()
        .flatten()
}

pub(super) fn operation_class_from_source(
    plan: &super::plan::NativePlanV1<'_>,
    index: usize,
    work: super::validate::SourceWork<'_>,
) -> Result<OperationClass, crate::execution::ExecutionError> {
    operation_class_accounted(plan, index, work)?
        .ok_or_else(|| crate::execution::ExecutionError::integrity("N1 operation class"))
}

fn operation_class_accounted(
    plan: &super::plan::NativePlanV1<'_>,
    index: usize,
    work: super::validate::SourceWork<'_>,
) -> Result<Option<OperationClass>, crate::execution::ExecutionError> {
    use super::plan::PlanRole;
    use crate::{
        hir::{BinaryOp, ExprKind, ExprType},
        mir::{Statement, Terminator},
    };
    work(1)?;
    let Some(op) = plan.operations.get(index) else {
        return Ok(None);
    };
    let block = || -> Result<_, crate::execution::ExecutionError> {
        for function in &plan.functions {
            work(1)?;
            if function.id != op.function {
                continue;
            }
            for block in &function.blocks {
                work(1)?;
                if block.id == op.block {
                    return Ok(Some(block));
                }
            }
            break;
        }
        Ok(None)
    };
    Ok(match &op.role {
        PlanRole::Entry => {
            let Some(function) = plan
                .fixture
                .executable()
                .program
                .functions()
                .get(op.function.0)
                .and_then(|function| function.as_ordinary())
            else {
                return Ok(None);
            };
            match function.parameters.len() {
                0 => Some(OperationClass::EntryZero),
                1 => Some(OperationClass::EntryOne),
                _ => None,
            }
        }
        PlanRole::Statement => {
            let Some(block) = block()? else {
                return Ok(None);
            };
            let Some(statement) = block.statements.get(op.statement) else {
                return Ok(None);
            };
            match statement {
                Statement::Let { initializer, .. } => match initializer.ty {
                    ExprType::Record(_) => Some(OperationClass::LetRecordMove),
                    ExprType::Range(_) | ExprType::IntegerLiteral | ExprType::Bool => {
                        Some(OperationClass::LetScalar)
                    }
                    _ => None,
                },
                Statement::CopyFieldAssign { .. } => Some(OperationClass::FieldAssign),
                _ => None,
            }
        }
        PlanRole::Terminator => {
            let Some(block) = block()? else {
                return Ok(None);
            };
            match &block.terminator {
                Terminator::Goto { .. } => Some(OperationClass::Goto),
                Terminator::Branch { .. } => Some(OperationClass::Branch),
                Terminator::Return { .. } if op.function == plan.root => {
                    Some(OperationClass::RootReturn)
                }
                Terminator::Return { .. } => Some(OperationClass::CalleeReturn),
                _ => None,
            }
        }
        PlanRole::Expression => {
            let Some(expression) = op.expression.as_ref() else {
                return Ok(None);
            };
            match &expression.kind {
                ExprKind::BoolLiteral(_)
                | ExprKind::IntegerLiteral(_)
                | ExprKind::FormedRangeLiteral(_)
                | ExprKind::CopyFieldRead { .. } => Some(OperationClass::LiteralOrFieldRead),
                ExprKind::Parameter(_) => Some(OperationClass::ScalarRead),
                ExprKind::Local(_) => match expression.ty {
                    ExprType::Record(_) => Some(OperationClass::RecordMoveRead),
                    ExprType::Range(_) | ExprType::IntegerLiteral | ExprType::Bool => {
                        Some(OperationClass::ScalarRead)
                    }
                    _ => None,
                },
                ExprKind::Call { arguments, .. } => match arguments.len() {
                    0 => Some(OperationClass::CallZero),
                    1 => Some(OperationClass::CallOne),
                    _ => None,
                },
                ExprKind::Binary {
                    op: BinaryOp::And, ..
                } => Some(OperationClass::ShortAnd),
                ExprKind::Binary {
                    op: BinaryOp::Subtract | BinaryOp::Equal | BinaryOp::LessEqual,
                    ..
                } => Some(OperationClass::EagerBinary),
                ExprKind::RecordConstruct { fields, .. } if fields.len() == 2 => {
                    Some(OperationClass::RecordConstruct)
                }
                _ => None,
            }
        }
    })
}

/// EV2's conservative per-occurrence ceiling. Binary and return variants are
/// intentionally distinguished by the caller's derived path; in particular a
/// seven-event terminally suspended Binary is not a six-event prefix.
pub(super) fn occurrence_ceiling(class: OperationClass) -> u32 {
    match class {
        OperationClass::EntryZero => 7,
        OperationClass::EntryOne => 9,
        OperationClass::LetRecordMove => 10,
        OperationClass::LetScalar => 12,
        OperationClass::FieldAssign => 9,
        OperationClass::Goto => 3,
        OperationClass::Branch => 7,
        OperationClass::RootReturn => 12,
        OperationClass::CalleeReturn => 11,
        OperationClass::LiteralOrFieldRead | OperationClass::ScalarRead => 7,
        OperationClass::RecordMoveRead => 8,
        OperationClass::CallZero => 5,
        OperationClass::CallOne => 7,
        OperationClass::EagerBinary => 15,
        OperationClass::ShortAnd => 11,
        OperationClass::RecordConstruct => 16,
    }
}

/// Independent necessary discriminator for the frozen wide-trap storage
/// neighbors. `binary` and `right_literal` must already be authenticated
/// against the original MIR. The 952 check requires the actual transient
/// literal's source-anchored `1` publication before the trap. The final trap
/// is not compared to the independent ledger here: own arithmetic consistency
/// is a separate local check and a locally valid disagreement reaches Different.
/// This is not complete event or slot replay.
fn wide_storage_neighbor_matches(
    carrier: &super::carrier::N1CarrierV1,
    binary: u32,
    right_literal: u32,
    budget: &ReplayClaim<'_>,
) -> bool {
    let ok = wide_storage_neighbor_matches_inner(carrier, binary, right_literal, budget);
    if !ok {
        budget.fail(super::super::machine::conformance::Incomplete::InvalidState);
    }
    ok
}
fn wide_storage_neighbor_matches_inner(
    carrier: &super::carrier::N1CarrierV1,
    binary: u32,
    right_literal: u32,
    budget: &ReplayClaim<'_>,
) -> bool {
    let count = carrier.header.event_count as usize;
    if count > super::carrier::EVENT_CAPACITY
        || carrier.header.evidence != 1
        || carrier.header.fuel_used != 8
        || binary == right_literal
    {
        return false;
    }
    let Some(scan_work) = count.checked_mul(16).and_then(|n| n.checked_add(16)) else {
        budget.required_charge_overflow();
        return false;
    };
    if budget.charge_work(scan_work).is_err() {
        return false;
    }
    let events = &carrier.events[..count];
    if !framing_is_bounded(events, carrier.header.event_capacity as usize) {
        return false;
    }
    let mut literal_storage = events.iter().filter(|e| {
        e.operation == right_literal
            && e.kind == 1
            && e.subject == 4
            && e.payload0 == 904
            && e.payload1 == 952
    });
    let Some(cut) = literal_storage.next() else {
        return false;
    };
    if literal_storage.next().is_some() {
        return false;
    }
    let after_cut = (cut.sequence as usize)
        .checked_add(1)
        .and_then(|n| events.get(n..));
    let Some(after_cut) = after_cut else {
        return false;
    };
    let parent = || events.iter().filter(|e| e.operation == binary);
    match carrier.input.storage_limit {
        951 => {
            carrier.header.primary == 7
                && parent().count() == 7
                && parent().filter(|e| e.kind == 1 && e.subject == 1).count() == 1
                && parent().filter(|e| e.kind == 1 && e.subject == 3).count() == 1
                && parent().filter(|e| e.kind == 1 && e.subject == 4).count() == 2
                && parent().filter(|e| e.kind == 2).count() == 1
                && parent().filter(|e| e.kind == 3).count() == 2
                && !parent().any(|e| e.kind == 4)
                && !after_cut
                    .iter()
                    .any(|e| e.operation == right_literal && e.kind == 7)
                && after_cut.iter().any(|e| {
                    e.kind == 13 && e.subject == 4 && e.payload0 == 904 && e.payload1 == 952
                })
        }
        952 => {
            let Some(reserve) = after_cut.first() else {
                return false;
            };
            let Some(available) = after_cut.get(1) else {
                return false;
            };
            let slot = reserve.subject & 0xffff;
            let generation = reserve.payload0 as u32;
            if slot >= super::carrier::SLOT_CAPACITY as u32
                || reserve.kind != 7
                || reserve.subject >> 16 != 1
                || generation == 0
                || (reserve.payload0 >> 32) as u16 != 3
                || (reserve.payload0 >> 48) as u16 != 1
                || reserve.payload1
                    != (u64::from(right_literal) | (u64::from(0xffff_fffdu32) << 32))
                || reserve.function != cut.function
                || reserve.block != cut.block
                || reserve.operation != right_literal
                || reserve.activation != cut.activation
                || available.kind != 7
                || available.subject != (slot | (3 << 16))
                || available.function != cut.function
                || available.block != cut.block
                || available.operation != right_literal
                || available.activation != cut.activation
                || available.payload0 != 1
                || available.payload1 != 0
            {
                return false;
            }
            carrier.header.primary == 3
                && parent().count() == 14
                && !parent().any(|e| e.kind == 4)
                && after_cut[2..]
                    .iter()
                    .any(|e| e.kind == 12 && e.operation == binary)
        }
        _ => false,
    }
}

/// Independently check the *actual* wide 951/952 carrier's event-kind and
/// source-operation order. This derives the eight source operations directly
/// from the sealed original-MIR plan and binds the static cut and slot lanes
/// of each selected template item. Dynamic operands, counters, slot contents,
/// activation ownership and terminal state still require separate replay.
/// A trailing or inserted duplicate is rejected here at the named ordering
/// guard, after physical carrier framing rather than by the lawful maximum.
#[derive(Clone, Copy)]
struct WideEventPath {
    // The actual event index selects an independently source-derived template
    // item; NONE marks the separate failed-cut suffix, never a semantic ID.
    template: [u16; 59],
    count: usize,
}
fn wide_neighbor_event_order_matches(
    precheck: &CarrierReplayPrecheck<'_, '_, '_>,
    validated: &super::plan::ValidatedPlan<'_, '_>,
    claim: &ReplayClaim<'_>,
) -> Result<WideEventPath, super::super::machine::conformance::Incomplete> {
    use super::super::machine::conformance::Incomplete;
    if !claim.is_bound() || !std::ptr::eq(precheck.plan, validated.plan()) {
        return Err(Incomplete::Authority);
    }
    let work = precheck
        .events
        .len()
        .checked_add(1024)
        .ok_or(Incomplete::Work)?;
    claim.charge_work(work)?;
    let result = wide_event_order_shape(validated.plan(), &precheck.input, precheck.events);
    if let Err(error) = &result {
        claim.fail(*error);
    }
    result
}

// This component checks only the ordered projection of event rows. The replay
// caller must authenticate the input and charge the work before invoking it.
fn wide_event_order_shape(
    plan: &super::plan::NativePlanV1<'_>,
    input: &super::carrier::N1InputV1,
    events: &[super::carrier::N1EventV1],
) -> Result<WideEventPath, super::super::machine::conformance::Incomplete> {
    use super::super::machine::conformance::Incomplete;
    use super::plan::PlanRole;
    use crate::{ast::BinaryOp, hir::ExprKind};
    let limit = input.storage_limit;
    if plan.root.0 != 6
        || input.fuel_limit != 8
        || input.call_depth_limit != 2
        || input.expression_depth_limit != 2
        || !matches!(limit, 951 | 952)
        || plan.operations.len() != 8
    {
        return Err(Incomplete::Admission);
    }
    let unique = |function: usize, role: PlanRole| -> Result<usize, Incomplete> {
        let mut rows = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function.0 == function && op.role == role);
        let index = rows
            .next()
            .map(|(i, _)| i)
            .ok_or(Incomplete::InvalidState)?;
        if rows.next().is_some() {
            return Err(Incomplete::InvalidState);
        }
        Ok(index)
    };
    let entry = unique(6, PlanRole::Entry)?;
    let ret = unique(6, PlanRole::Terminator)?;
    let seed_entry = unique(5, PlanRole::Entry)?;
    let seed_ret = unique(5, PlanRole::Terminator)?;
    let binary = *plan.operations[ret]
        .children
        .first()
        .ok_or(Incomplete::InvalidState)?;
    let binary_op = plan
        .operations
        .get(binary)
        .ok_or(Incomplete::InvalidState)?;
    if binary_op.children.len() != 2
        || !matches!(
            binary_op.expression.as_ref().map(|e| &e.kind),
            Some(ExprKind::Binary {
                op: BinaryOp::Subtract,
                ..
            })
        )
    {
        return Err(Incomplete::InvalidState);
    }
    let call = binary_op.children[0];
    let right = binary_op.children[1];
    if !matches!(plan.operations.get(call).and_then(|op| op.expression.as_ref()).map(|e| &e.kind),
        Some(ExprKind::Call { function, arguments }) if function.0 == 5 && arguments.is_empty())
        || !matches!(
            plan.operations
                .get(right)
                .and_then(|op| op.expression.as_ref())
                .map(|e| &e.kind),
            Some(ExprKind::IntegerLiteral(1))
        )
    {
        return Err(Incomplete::InvalidState);
    }
    let formed = *plan.operations[seed_ret]
        .children
        .first()
        .ok_or(Incomplete::InvalidState)?;
    if !matches!(plan.operations.get(formed).and_then(|op| op.expression.as_ref()).map(|e| &e.kind),
        Some(ExprKind::FormedRangeLiteral(value)) if *value == i64::MIN)
    {
        return Err(Incomplete::InvalidState);
    }
    let prefix: &[(usize, &[u32], u16)] = &[
        (entry, &[1, 2, 1, 1, 5, 1], 0),
        (ret, &[1, 2, 1, 3], 0),
        (binary, &[1, 2, 1, 1, 1, 3], 0),
        (call, &[1, 2, 1, 3], 0),
        (seed_entry, &[1, 2, 1, 1, 5], 0),
        (seed_ret, &[1, 2, 1, 3], 0),
        (formed, &[1, 2, 1, 1, 7, 7, 4], 0),
        (seed_ret, &[1, 7, 8, 7, 6, 4], 4),
        (seed_entry, &[4], 5),
        (call, &[4], 4),
        (binary, &[3], 6),
    ];
    let tail_951: [(usize, &[u32], u16); 2] =
        [(right, &[1, 2, 1, 1], 0), (right, &[13, 6, 14], u16::MAX)];
    let tail_952: [(usize, &[u32], u16); 2] = [
        (right, &[1, 2, 1, 1, 7, 7, 4], 0),
        (binary, &[7, 7, 7, 7, 12, 6, 14], 7),
    ];
    let tail: &[(usize, &[u32], u16)] = if limit == 951 { &tail_951 } else { &tail_952 };
    let mut index = 0usize;
    let mut path = WideEventPath {
        template: [u16::MAX; 59],
        count: 0,
    };
    for (operation, kinds, start) in prefix.iter().chain(tail) {
        let op = plan
            .operations
            .get(*operation)
            .ok_or(Incomplete::InvalidState)?;
        for (offset, &kind) in kinds.iter().enumerate() {
            let event = events.get(index).ok_or(Incomplete::InvalidState)?;
            if event.sequence != index as u64
                || event.kind != kind
                || event.operation as usize != *operation
                || event.function as usize != op.function.0
                || event.block as usize != op.block.0
            {
                return Err(Incomplete::InvalidState);
            }
            let template = if *start == u16::MAX {
                u16::MAX
            } else {
                start
                    .checked_add(u16::try_from(offset).map_err(|_| Incomplete::Work)?)
                    .ok_or(Incomplete::Work)?
            };
            if template != u16::MAX
                && !template_item_matches(plan, *operation, usize::from(template), event)
            {
                return Err(Incomplete::InvalidState);
            }
            *path
                .template
                .get_mut(index)
                .ok_or(Incomplete::InvalidState)? = template;
            index = index.checked_add(1).ok_or(Incomplete::Work)?;
        }
    }
    if index != events.len() {
        return Err(Incomplete::InvalidState);
    }
    path.count = index;
    Ok(path)
}

/// Ordered parent-owned normal-path skeletons for selected EV2 operations.
/// Child histories interleave at suspensions; optional queue growth is selected
/// only by independently derived geometry. These omit identities and values;
/// callers must derive those and all other variants independently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SkeletonStep {
    Fuel,
    Reached,
    ExpressionDepth,
    Storage,
    OptionalTaskGrowth,
    Suspend,
    Reserve,
    Available,
    Vacate,
    CopyTransfer,
    MoveTransfer,
    Branch,
    ShortCircuit,
    Complete,
}

pub(super) fn fixed_normal_skeleton(class: OperationClass) -> Option<&'static [SkeletonStep]> {
    use SkeletonStep::*;
    match class {
        OperationClass::Goto => Some(&[Fuel, Reached, Complete]),
        OperationClass::LiteralOrFieldRead => Some(&[
            Fuel,
            Reached,
            ExpressionDepth,
            Storage,
            Reserve,
            Available,
            Complete,
        ]),
        OperationClass::ScalarRead => Some(&[
            Fuel,
            Reached,
            ExpressionDepth,
            Storage,
            Reserve,
            CopyTransfer,
            Complete,
        ]),
        OperationClass::RecordMoveRead => Some(&[
            Fuel,
            Reached,
            ExpressionDepth,
            Storage,
            Storage,
            Reserve,
            MoveTransfer,
            Complete,
        ]),
        OperationClass::Branch => Some(&[
            Fuel,
            Reached,
            OptionalTaskGrowth,
            Suspend,
            Vacate,
            Branch,
            Complete,
        ]),
        OperationClass::CallZero => Some(&[Fuel, Reached, ExpressionDepth, Suspend, Complete]),
        OperationClass::CallOne => Some(&[
            Fuel,
            Reached,
            ExpressionDepth,
            OptionalTaskGrowth,
            Suspend,
            Suspend,
            Complete,
        ]),
        OperationClass::EagerBinary => Some(&[
            Fuel,
            Reached,
            ExpressionDepth,
            OptionalTaskGrowth,
            OptionalTaskGrowth,
            Suspend,
            Suspend,
            Vacate,
            Vacate,
            Storage,
            Reserve,
            Available,
            Complete,
        ]),
        OperationClass::ShortAnd => Some(&[
            Fuel,
            Reached,
            ExpressionDepth,
            OptionalTaskGrowth,
            Suspend,
            Vacate,
            ShortCircuit,
            Storage,
            Reserve,
            Available,
            Complete,
        ]),
        _ => None,
    }
}

/// A partial pre-entry derivation from the original-MIR wide geometry. This
/// prediction covers only the two storage neighbors and their Binary-owned
/// event ceilings. It does not derive the full event stream, slot identities,
/// or allow construction of a validated plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WidePrefixPrediction {
    pub binary_operation: usize,
    pub right_operation: usize,
    pub parent_events: u32,
    pub before: u64,
    pub attempted: u64,
    pub right_published: bool,
}

pub(super) fn wide_prefix_from_geometry(
    plan: &super::plan::NativePlanV1<'_>,
    limit: u64,
) -> Option<WidePrefixPrediction> {
    use super::plan::{GeometryVector, PlanRole};
    use crate::hir::{BinaryOp, ExprKind};
    let (book, published) = super::geometry::wide_neighbors(plan, limit).ok()?;
    let mut binaries = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function == plan.root
            && matches!(&op.role, PlanRole::Expression)
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    ..
                })
            )
    });
    let (binary_operation, binary) = binaries.next()?;
    if binaries.next().is_some() || binary.children.len() != 2 {
        return None;
    }
    let right_operation = binary.children[1];
    let right = plan.operations.get(right_operation)?.expression.as_ref()?;
    if !matches!(&right.kind, ExprKind::IntegerLiteral(1)) {
        return None;
    }
    let growths = book
        .rows()
        .iter()
        .filter(|cut| cut.operation == binary_operation)
        .flat_map(|cut| &cut.components)
        .filter(|c| c.vector == GeometryVector::Tasks && c.grows)
        .count();
    let mut cuts = book
        .rows()
        .iter()
        .filter(|cut| cut.operation == right_operation);
    let cut = cuts.next()?;
    if cuts.next().is_some()
        || growths != 2
        || cut.current_bytes != 904
        || cut.prospective_bytes != 952
        || cut.succeeded != published
        || published != (limit == 952)
    {
        return None;
    }
    // Fuel + reached + expression depth, then the two derived queue growths
    // and both child suspensions. In the trap path, add the two operand
    // vacancies, trap reserve/write, trap, root leave and terminal.
    let suspended = 3u32
        .checked_add(u32::try_from(growths).ok()?)?
        .checked_add(2)?;
    let parent_events = if published {
        suspended.checked_add(7)?
    } else {
        suspended
    };
    Some(WidePrefixPrediction {
        binary_operation,
        right_operation,
        parent_events,
        before: cut.current_bytes,
        attempted: cut.prospective_bytes,
        right_published: published,
    })
}

/// Inputs to operand evaluation must be supplied by validated replay state,
/// not copied from the event being tested. Missing context fails closed.
#[derive(Clone, Copy, Default)]
pub(super) struct OperandContext {
    pub work: Option<u64>,
    pub child_work: Option<u64>,
    pub parent_work: Option<u64>,
    pub next_work: Option<u64>,
    pub continuation_operation: Option<u64>,
    pub producer_operation: Option<u64>,
    pub next_operation: Option<u64>,
    pub next_slot_generation: [Option<u64>; 16],
    pub activation: Option<u64>,
    pub parent_activation: Option<u64>,
    pub child_activation: Option<u64>,
    pub fuel: Option<u64>,
    pub attempted_fuel: Option<u64>,
    pub storage: Option<u64>,
    pub attempted_storage: Option<u64>,
    pub storage_high_water: Option<u64>,
    pub prior_expression_depth: Option<u64>,
    pub prior_call_depth: Option<u64>,
    pub edge: Option<u64>,
    pub block: Option<u64>,
    pub expression_depth: Option<u64>,
    pub call_depth: Option<u64>,
    pub loop_iteration: Option<u64>,
    /// Derived from this invocation's validated operand generations and
    /// original arithmetic; never copied from a peer or the carrier header.
    pub computed_low: Option<u64>,
    pub trap_low: Option<u64>,
    pub trap_high: Option<u64>,
}

fn evaluate_operand(
    operand: &super::plan::EventOperand,
    context: &OperandContext,
    slots: &SlotReplay,
    depth: u8,
) -> Option<u64> {
    use super::plan::EventOperand::*;
    if depth >= 16 {
        return None;
    }
    let eval =
        |value: &super::plan::EventOperand| evaluate_operand(value, context, slots, depth + 1);
    match operand {
        Constant(n) => Some(*n),
        WorkId => context.work,
        ChildWorkId => context.child_work,
        ParentWorkId => context.parent_work,
        NextWorkId => context.next_work,
        ContinuationOperation => context.continuation_operation,
        ProducerOperation => context.producer_operation,
        NextOperation => context.next_operation,
        NextSlotGeneration(slot) => context
            .next_slot_generation
            .get(usize::from(*slot))
            .copied()
            .flatten(),
        AttemptedFuel => context.attempted_fuel,
        PriorExpressionDepth => context.prior_expression_depth,
        PriorCallDepth => context.prior_call_depth,
        ActivationId => context.activation,
        ParentActivationId => context.parent_activation,
        CurrentFuel => context.fuel,
        CurrentStorage => context.storage,
        StorageHighWater => context.storage_high_water,
        AttemptedStorage => context.attempted_storage,
        SelectedEdge => context.edge,
        SelectedBlock => context.block,
        ExpressionDepth => context.expression_depth,
        CallDepth => context.call_depth,
        LoopIteration => context.loop_iteration,
        ComputedLow => context.computed_low,
        TrapLow => context.trap_low,
        TrapHigh => context.trap_high,
        ValueBits { slot, half } => {
            let value = slots.slots.get(usize::from(*slot))?;
            if !matches!(value.state, 2 | 3) {
                return None;
            }
            match half {
                0 => Some(value.payload0),
                1 => Some(value.payload1),
                _ => None,
            }
        }
        SlotGeneration(slot) => {
            let value = slots.slots.get(usize::from(*slot))?;
            if value.state == 0 {
                None
            } else {
                Some(u64::from(value.generation))
            }
        }
        Pack32(low, high) => {
            let (low, high) = (eval(low)?, eval(high)?);
            if low > u64::from(u32::MAX) || high > u64::from(u32::MAX) {
                return None;
            }
            Some(low | (high << 32))
        }
        Pack16(low, high) => {
            let (low, high) = (eval(low)?, eval(high)?);
            if low > u64::from(u16::MAX) || high > u64::from(u16::MAX) {
                return None;
            }
            Some(low | (high << 16))
        }
        Pack32_16_16(low, middle, high) => {
            let (low, middle, high) = (eval(low)?, eval(middle)?, eval(high)?);
            if low > u64::from(u32::MAX)
                || middle > u64::from(u16::MAX)
                || high > u64::from(u16::MAX)
            {
                return None;
            }
            Some(low | (middle << 32) | (high << 48))
        }
    }
}

/// Check the selected plan item's complete encoded operands against already
/// replayed context. Selection, dynamic conditions and observation of new
/// semantic values must be validated separately before this can be authoritative.
fn template_operands_match(
    plan: &super::plan::NativePlanV1<'_>,
    operation: usize,
    template_index: usize,
    event: &super::carrier::N1EventV1,
    context: &OperandContext,
    slots: &SlotReplay,
) -> bool {
    if !template_item_matches(plan, operation, template_index, event) {
        return false;
    }
    let Some(step) = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
    else {
        return false;
    };
    evaluate_operand(&step.activation, context, slots, 0) == Some(u64::from(event.activation))
        && evaluate_operand(&step.subject, context, slots, 0) == Some(u64::from(event.subject))
        && evaluate_operand(&step.payload0, context, slots, 0) == Some(event.payload0)
        && evaluate_operand(&step.payload1, context, slots, 0) == Some(event.payload1)
}

/// Replay facts that decide the applicability of a single template step.
/// These are not admission authority: each value must be derived from the
/// previously replayed state and the independently validated geometry/plan.
#[derive(Clone, Copy, Default)]
pub(super) struct StepGuards {
    pub success: Option<bool>,
    pub trap: Option<bool>,
    pub branch: Option<bool>,
    pub growth: Option<bool>,
    pub moved: Option<bool>,
}

fn step_enabled(condition: super::plan::EventCondition, guards: &StepGuards) -> Option<bool> {
    use super::plan::EventCondition::*;
    match condition {
        Always => Some(true),
        OnSuccess => guards.success,
        OnFailure => guards.success.map(|v| !v),
        OnTrap => guards.trap,
        OnBranchTrue => guards.branch,
        OnBranchFalse => guards.branch.map(|v| !v),
        OnGrowth => guards.growth,
        OnCopy => guards.moved.map(|v| !v),
        OnMove => guards.moved,
    }
}

/// Ordered cursor for one dynamic operation occurrence. Suspended children
/// must be checked in their own cursors and completed before the enclosing
/// work can resume. This cursor is a component of replay, not a proof object.
struct OccurrenceCursor {
    attempt: Option<super::super::machine::conformance::n1::ReplayCorrelation>,
    operation: usize,
    next: usize,
    exit: Option<super::plan::ExitTarget>,
    reached: bool,
    failed_fuel: bool,
}

impl OccurrenceCursor {
    fn new(
        plan: &super::plan::NativePlanV1<'_>,
        operation: usize,
        attempt: Option<super::super::machine::conformance::n1::ReplayCorrelation>,
    ) -> Option<Self> {
        if attempt.is_none() && !cfg!(test) {
            return None;
        }
        let facts = plan.operations.get(operation)?.facts.as_ref()?;
        if facts.template.is_empty() {
            return None;
        }
        Some(Self {
            attempt,
            operation,
            next: 0,
            exit: None,
            reached: false,
            failed_fuel: false,
        })
    }

    /// Skip one condition established false by the caller's independently
    /// replayed state. Re-evaluate at each step; an unknown condition fails.
    pub(super) fn skip_disabled(
        &mut self,
        plan: &super::plan::NativePlanV1<'_>,
        guards: &StepGuards,
    ) -> Option<()> {
        let template = &plan
            .operations
            .get(self.operation)?
            .facts
            .as_ref()?
            .template;
        if self.exit.is_some() || self.failed_fuel {
            return None;
        }
        let step = template.get(self.next)?;
        if step_enabled(step.condition, guards)? {
            return None;
        }
        self.next = self.next.checked_add(1)?;
        Some(())
    }

    pub(super) fn consume(
        &mut self,
        plan: &super::plan::NativePlanV1<'_>,
        event: &super::carrier::N1EventV1,
        context: &OperandContext,
        slots: &SlotReplay,
        guards: &StepGuards,
    ) -> bool {
        let Some(step) = plan
            .operations
            .get(self.operation)
            .and_then(|op| op.facts.as_ref())
            .and_then(|facts| facts.template.get(self.next))
        else {
            return false;
        };
        if self.exit.is_some() {
            return false;
        }
        if step_enabled(step.condition, guards) != Some(true)
            || !template_operands_match(plan, self.operation, self.next, event, context, slots)
        {
            return false;
        }
        use super::plan::{CutKind, EventKind, ExitTarget};
        let mut failed_fuel = self.failed_fuel;
        let mut reached = self.reached;
        let failed = if step.kind == EventKind::Cut {
            let Some(success) = guards.success else {
                return false;
            };
            if !success && step.cut == Some(CutKind::Fuel) {
                failed_fuel = true;
            }
            !success
        } else if step.kind == EventKind::OpReached {
            if reached {
                return false;
            }
            reached = true;
            failed_fuel
        } else {
            if failed_fuel && !reached {
                return false;
            }
            false
        };
        let target = if failed {
            step.failure_target
        } else {
            step.success_target
        };
        if failed_fuel && !reached {
            let ExitTarget::Continue(next) = target else {
                return false;
            };
            let Some(next_step) = plan
                .operations
                .get(self.operation)
                .and_then(|op| op.facts.as_ref())
                .and_then(|facts| facts.template.get(next))
            else {
                return false;
            };
            if next_step.kind != EventKind::OpReached {
                return false;
            }
        }
        match target {
            ExitTarget::Continue(next) => {
                let Some(facts) = plan
                    .operations
                    .get(self.operation)
                    .and_then(|op| op.facts.as_ref())
                else {
                    return false;
                };
                if next <= self.next || next >= facts.template.len() {
                    return false;
                }
                self.next = next;
            }
            ExitTarget::Return | ExitTarget::TrapUnwind | ExitTarget::LimitUnwind => {
                self.exit = Some(target)
            }
        }
        self.reached = reached;
        self.failed_fuel = failed_fuel;
        true
    }

    pub(super) fn complete(&self, plan: &super::plan::NativePlanV1<'_>) -> bool {
        plan.operations
            .get(self.operation)
            .and_then(|op| op.facts.as_ref())
            .is_some()
            && self.exit == Some(super::plan::ExitTarget::Return)
            && self.reached
            && !self.failed_fuel
    }
}

/// Bounded coordinator for occurrence cursors. The full replay driver must
/// establish parent/child work and activation ownership with WorkReplay before
/// calling these methods and must separately validate terminal abandonment.
struct OccurrenceReplay<'c> {
    carrier: Option<&'c super::carrier::N1CarrierV1>,
    last_carrier_event: Option<usize>,
    carrier_failed: bool,
    active: BoundedMap<OccurrenceCursor>,
    budget: ReplayBudget<'c>,
}

impl<'c> OccurrenceReplay<'c> {
    // A cursor's tag is checked before any of its occurrence state is read or
    // changed. Synthetic unbound components exist only in test builds.
    fn cursor_owned(&mut self, work: u32) -> bool {
        if self.incomplete().is_some() {
            return false;
        }
        // BoundedMap lookup needs at most sixteen binary-search comparisons.
        if !self.budget.spend(17) {
            return false;
        }
        let expected = self.budget.attempt;
        let owned = (expected.is_some() || cfg!(test))
            && self
                .active
                .get(&work)
                .is_some_and(|cursor| cursor.attempt == expected);
        self.finish_check(owned)
    }
    fn finish_check(&mut self, ok: bool) -> bool {
        if !ok {
            self.carrier_failed = true;
            if let Some(shared) = self.budget.shared {
                shared.fail(
                    self.budget
                        .incomplete
                        .get()
                        .unwrap_or(super::super::machine::conformance::Incomplete::InvalidState),
                );
            }
        }
        ok
    }
    pub(super) fn new(
        storage_budget: usize,
        work_budget: usize,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        Self::new_inner(storage_budget, work_budget, None)
    }
    fn new_inner(
        storage_budget: usize,
        work_budget: usize,
        claim: Option<&ReplayClaim<'_>>,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        let (active, reserved) = BoundedMap::new_inner(storage_budget, 0, claim)?;
        if work_budget == 0 {
            if let Some(claim) = claim {
                claim.charge_work(1)?;
            }
        }
        Ok(Self {
            carrier: None,
            last_carrier_event: None,
            carrier_failed: false,
            active,
            budget: ReplayBudget::new(reserved, work_budget)?,
        })
    }
    pub(super) fn with_shared(
        shared: &'c ReplayClaim<'c>,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        if let Some(error) = shared.failure() {
            return Err(error);
        }
        if shared.attempt_identity().is_none() && !cfg!(test) {
            let error = super::super::machine::conformance::Incomplete::InvalidState;
            shared.fail(error);
            return Err(error);
        }
        if shared.execution_stopped() {
            let error = super::super::machine::conformance::Incomplete::InvalidState;
            shared.fail(error);
            return Err(error);
        }
        let (work, storage) = shared.remaining();
        let mut result = Self::new_inner(storage, work, Some(shared)).map_err(|error| {
            shared.fail(error);
            shared.failure().unwrap_or(error)
        })?;
        shared.charge_storage(result.budget.reserved)?;
        result.budget.shared = Some(shared);
        result.budget.attempt = shared.attempt_identity();
        Ok(result)
    }
    pub(super) fn resources(&self) -> (usize, usize) {
        self.budget.resources()
    }
    pub(super) fn incomplete(&self) -> Option<super::super::machine::conformance::Incomplete> {
        self.budget
            .shared
            .and_then(ReplayClaim::failure)
            .or(self.budget.incomplete.get())
            .or_else(|| {
                self.carrier_failed
                    .then_some(super::super::machine::conformance::Incomplete::InvalidState)
            })
    }

    pub(super) fn begin(
        &mut self,
        plan: &super::plan::NativePlanV1<'_>,
        work: u32,
        operation: usize,
    ) -> bool {
        if self.carrier_failed || !self.budget.allow_execution() {
            return false;
        }
        // One bounded binary search (at most 17 comparisons) plus at most
        // `len` shifted entries. `insert` itself rejects duplicate work IDs.
        let ok = if !self.budget.spend(self.active.len().saturating_add(17))
            || !real_work_identity(work)
            || self.active.len() >= super::carrier::EVENT_CAPACITY
        {
            false
        } else {
            OccurrenceCursor::new(plan, operation, self.budget.attempt)
                .is_some_and(|cursor| self.active.insert(work, cursor))
        };
        self.finish_check(ok)
    }
    /// Each skipped step requires its separately derived decision.
    pub(super) fn skip_disabled(
        &mut self,
        plan: &super::plan::NativePlanV1<'_>,
        work: u32,
        guards: &StepGuards,
    ) -> bool {
        if self.carrier_failed || !self.budget.allow_execution() {
            return false;
        }
        if !self.cursor_owned(work) {
            return false;
        }
        let ok = self.budget.spend(17)
            && self
                .active
                .get_mut(&work)
                .and_then(|c| c.skip_disabled(plan, guards))
                .is_some();
        self.finish_check(ok)
    }
    fn consume(
        &mut self,
        plan: &super::plan::NativePlanV1<'_>,
        work: u32,
        event: &super::carrier::N1EventV1,
        context: &OperandContext,
        slots: &SlotReplay,
        guards: &StepGuards,
    ) -> bool {
        if self.carrier_failed
            || !self.budget.allow_slots_execution(slots)
            || !self.cursor_owned(work)
        {
            return false;
        }
        if !self.budget.spend(17) || context.work != Some(u64::from(work)) {
            return false;
        }
        match self.active.get_mut(&work) {
            Some(cursor) => cursor.consume(plan, event, context, slots, guards),
            None => false,
        }
    }
    /// Consume the exact indexed occurrence record from the retained carrier.
    /// The integrated driver must derive work, guards and operands from the
    /// locally replayed queue/activation/cut state before calling this method.
    pub(super) fn consume_carrier(
        &mut self,
        precheck: &CarrierReplayPrecheck<'c, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        event_index: usize,
        work: u32,
        context: &OperandContext,
        slots: &SlotReplay,
        guards: &StepGuards,
    ) -> bool {
        if self.carrier_failed
            || !self.budget.allow_slots_execution(slots)
            || !self.cursor_owned(work)
        {
            return false;
        }
        if let Some(error) = slots.incomplete() {
            if self.budget.incomplete.get().is_none() {
                self.budget.incomplete.set(Some(error));
            }
        }
        let ok = self.consume_carrier_inner(
            precheck,
            validated,
            event_index,
            work,
            context,
            slots,
            guards,
        );
        self.finish_check(ok)
    }

    fn consume_carrier_inner(
        &mut self,
        precheck: &CarrierReplayPrecheck<'c, '_, '_>,
        validated: &super::plan::ValidatedPlan<'_, '_>,
        event_index: usize,
        work: u32,
        context: &OperandContext,
        slots: &SlotReplay,
        guards: &StepGuards,
    ) -> bool {
        if self.carrier_failed
            || !self.budget.allow_slots_execution(slots)
            || !self.cursor_owned(work)
        {
            return false;
        }
        if !std::ptr::eq(precheck.plan, validated.plan()) || slots.incomplete().is_some() {
            return false;
        }
        match (self.budget.shared, slots.shared) {
            (Some(a), Some(b)) if std::ptr::eq(a, b) => (),
            (None, None) => (),
            _ => return false,
        }
        match self.carrier {
            Some(carrier) if !std::ptr::eq(carrier, precheck.carrier) => return false,
            None => self.carrier = Some(precheck.carrier),
            Some(_) => (),
        }
        match slots.carrier {
            Some(carrier) if !std::ptr::eq(carrier, precheck.carrier) => return false,
            None if slots.used != 0 || !slots.generations.is_empty() => return false,
            _ => (),
        }
        if slots
            .last_carrier_event
            .is_some_and(|prior| prior >= event_index)
        {
            return false;
        }
        if self
            .last_carrier_event
            .is_some_and(|prior| event_index <= prior)
        {
            return false;
        }
        let Some(event) = precheck.events.get(event_index) else {
            return false;
        };
        if event.sequence != event_index as u64 {
            return false;
        }
        if !self.consume(validated.plan(), work, event, context, slots, guards) {
            return false;
        }
        self.last_carrier_event = Some(event_index);
        true
    }

    pub(super) fn finish(&mut self, plan: &super::plan::NativePlanV1<'_>, work: u32) -> bool {
        if self.carrier_failed || !self.budget.allow_execution() {
            return false;
        }
        if !self.cursor_owned(work) {
            return false;
        }
        let ok = self.budget.spend(self.active.len().saturating_add(34))
            && match self.active.get(&work) {
                Some(cursor) if cursor.complete(plan) => self.active.remove(&work),
                _ => false,
            };
        self.finish_check(ok)
    }
    /// Remove only the selected occurrence whose own validated template has
    /// reached the requested trap/limit exit. Abandoned parents remain in the
    /// table until the separate terminal-ancestry proof has checked them.
    pub(super) fn finish_stopped(&mut self, work: u32, exit: super::plan::ExitTarget) -> bool {
        use super::plan::ExitTarget;
        if self.incomplete().is_some() {
            return false;
        }
        if !self.cursor_owned(work) {
            return false;
        }
        let ok = matches!(exit, ExitTarget::TrapUnwind | ExitTarget::LimitUnwind)
            && self.budget.spend(self.active.len().saturating_add(34))
            && match self.active.get(&work) {
                Some(cursor) if cursor.exit == Some(exit) && cursor.reached => {
                    self.active.remove(&work)
                }
                _ => false,
            };
        self.finish_check(ok)
    }
    pub(super) fn is_empty(&self) -> bool {
        !self.carrier_failed
            && self.budget.incomplete.get().is_none()
            && self
                .budget
                .shared
                .map_or(true, |budget| budget.failure().is_none())
            && self.active.is_empty()
    }
}

/// Shared-budget custody for the real carrier replay. Construction debits
/// precheck work and all retained component allocations once; every component
/// subsequently debits this same budget. It is deliberately not a finished
/// replay or validated-view seal: the driver must derive each context, visit
/// every event in global order, reconcile geometry/terminal/slots, charge
/// projection/index storage and prove all required evidence before sealing.
pub(super) struct LocalReplay<'s, 'c, 'p, 'a> {
    precheck: &'s CarrierReplayPrecheck<'c, 'p, 'a>,
    budget: &'s ReplayClaim<'s>,
    attempt: super::super::machine::conformance::n1::NativeReplayIdentity,
    fuel: FuelReplay<'s, 'c, 'p, 'a>,
    depth: Option<ActualDepthReplay<'s, 'c, 'p, 'a>>,
    work: WorkReplay<'s>,
    slots: SlotReplay<'s>,
    occurrences: OccurrenceReplay<'s>,
    wide_storage: Option<WideStorageReplay<'s, 'c, 'p, 'a>>,
    fuel_checked: bool,
    storage_checked: bool,
    storage_high: Option<u64>,
    lifecycle_checked: bool,
    wide_path: std::cell::Cell<Option<WideEventPath>>,
    neighbor_order_checked: std::cell::Cell<bool>,
    neighbor_publication_checked: std::cell::Cell<bool>,
    trap_order_checked: std::cell::Cell<bool>,
}
pub(super) enum LocalOrderError {
    AssociationRejected,
    Incomplete(super::super::machine::conformance::Incomplete),
}
impl<'s, 'c: 's, 'p, 'a> LocalReplay<'s, 'c, 'p, 'a> {
    pub(super) fn new(
        receiver: super::admission::NativeBoundReceiver<'s, 'c, 'p, 'a>,
    ) -> Result<Self, super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::{n1::ReplayCorrelation, Incomplete};
        let admission = receiver.admission();
        let budget = receiver.claim();
        // The provisional nonce/ordinal identity is not yet authenticated
        // against the exact retained carrier, plan and inspected product.
        // No production local replay may start until that custody is proven.
        const SOURCE_CUSTODY_AUTHENTICATED: bool = false;
        if !SOURCE_CUSTODY_AUTHENTICATED {
            budget.fail(Incomplete::Authority);
            return Err(budget.failure().unwrap_or(Incomplete::Authority));
        }
        let precheck = admission.precheck();
        let validated = admission.validated();
        let Some(attempt) = admission.receiver_attempt() else {
            budget.fail(Incomplete::InvalidState);
            return Err(budget.failure().unwrap_or(Incomplete::InvalidState));
        };
        if budget.attempt_identity() != Some(ReplayCorrelation::Native(attempt)) {
            budget.fail(Incomplete::InvalidState);
            return Err(budget.failure().unwrap_or(Incomplete::InvalidState));
        }
        if !attempt.matches_nonce(precheck.nonce) {
            budget.fail(Incomplete::InvalidState);
            return Err(budget.failure().unwrap_or(Incomplete::InvalidState));
        }
        budget.bind_replay()?;
        if !std::ptr::eq(precheck.plan, validated.plan()) {
            budget.fail(Incomplete::InvalidState);
            return Err(Incomplete::InvalidState);
        }
        budget.charge_work(precheck.work)?;
        // Charge the complete retained owner as well as component capacities.
        // Embedded fixed arrays are therefore conservatively double-counted.
        budget.charge_storage(std::mem::size_of::<Self>())?;
        let slots = SlotReplay::with_shared(budget).map_err(|error| {
            budget.fail(error);
            error
        })?;
        let work = WorkReplay::with_shared(budget).map_err(|error| {
            budget.fail(error);
            error
        })?;
        let occurrences = OccurrenceReplay::with_shared(budget).map_err(|error| {
            budget.fail(error);
            error
        })?;
        let fuel = FuelReplay::with_shared(precheck, validated, budget).ok_or_else(|| {
            budget.fail(Incomplete::InvalidState);
            Incomplete::InvalidState
        })?;
        let depth =
            ActualDepthReplay::with_shared(precheck, validated, budget).map_err(|error| {
                budget.fail(error);
                error
            })?;
        let wide_storage = if validated.plan().root.0 == 6 {
            Some(
                WideStorageReplay::new(precheck, validated, budget).map_err(|error| {
                    budget.fail(error);
                    error
                })?,
            )
        } else {
            None
        };
        Ok(Self {
            precheck,
            budget,
            attempt,
            fuel,
            depth: Some(depth),
            work,
            slots,
            occurrences,
            wide_storage,
            fuel_checked: false,
            storage_checked: false,
            storage_high: None,
            lifecycle_checked: false,
            wide_path: std::cell::Cell::new(None),
            neighbor_order_checked: std::cell::Cell::new(false),
            neighbor_publication_checked: std::cell::Cell::new(false),
            trap_order_checked: std::cell::Cell::new(false),
        })
    }

    /// Perform this before any invocation-scoped replay operation. A crossed
    /// carrier is rejected out-of-band; in particular neither components nor
    /// the survivor's resource claim are touched by this method.
    pub(super) fn association_gate(
        &self,
        candidate: &super::carrier::N1CarrierV1,
    ) -> Result<(), super::carrier::EnvelopeError> {
        self.precheck.admit_same_carrier(candidate)
    }

    /// Compare receiver-owned copies before following subordinate claims.
    /// This is only an internal mismatch detector, not source custody proof.
    fn check_internal_attempts(&self) -> Result<(), LocalOrderError> {
        use super::super::machine::conformance::{n1::ReplayCorrelation, Incomplete};
        if let Some(error) = self.budget.failure() {
            return Err(LocalOrderError::Incomplete(error));
        }
        self.budget
            .charge_work(16)
            .map_err(LocalOrderError::Incomplete)?;
        let expected = Some(ReplayCorrelation::Native(self.attempt));
        if self.budget.attempt_identity() != expected
            || self.fuel.attempt != expected
            || self.work.budget.attempt != expected
            || self.slots.attempt != expected
            || self.occurrences.budget.attempt != expected
            || self
                .depth
                .as_ref()
                .is_some_and(|depth| depth.fold.attempt != expected)
            || self
                .wide_storage
                .as_ref()
                .is_some_and(|storage| storage.attempt != expected)
            || !self
                .fuel
                .shared
                .is_some_and(|claim| std::ptr::eq(claim, self.budget))
            || !self
                .work
                .budget
                .shared
                .is_some_and(|claim| std::ptr::eq(claim, self.budget))
            || !self
                .slots
                .shared
                .is_some_and(|claim| std::ptr::eq(claim, self.budget))
            || !self
                .occurrences
                .budget
                .shared
                .is_some_and(|claim| std::ptr::eq(claim, self.budget))
            || self.depth.as_ref().is_some_and(|depth| {
                !depth
                    .fold
                    .shared
                    .is_some_and(|claim| std::ptr::eq(claim, self.budget))
            })
            || self
                .wide_storage
                .as_ref()
                .is_some_and(|storage| !std::ptr::eq(storage.claim, self.budget))
        {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(
                self.budget.failure().unwrap_or(Incomplete::InvalidState),
            ));
        }
        Ok(())
    }

    /// Consume a nominal CopyFieldAssign write or its matching RHS vacancy.
    /// The caller must supply the independently derived occurrence context,
    /// consume every other event, and finish the complete local replay. This
    /// method is a bounded component; it cannot itself authorize a view.
    pub(super) fn replay_assignment_slot(
        &mut self,
        candidate: &super::carrier::N1CarrierV1,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
        assignment_work: u32,
        event_index: usize,
        context: &OperandContext,
        guards: &StepGuards,
    ) -> Result<SlotTransition, LocalOrderError> {
        use super::super::machine::conformance::Incomplete;
        use super::plan::{EventKind, SlotAction};
        use crate::mir::Statement;
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        macro_rules! reject {
            () => {{
                self.budget.fail(Incomplete::InvalidState);
                return Err(LocalOrderError::Incomplete(
                    self.budget.failure().unwrap_or(Incomplete::InvalidState),
                ));
            }};
        }
        if !self.work.budget.allow_slots_execution(&self.slots) {
            reject!();
        }
        if context.work != Some(u64::from(assignment_work))
            || self.work.current_work != Some(assignment_work)
        {
            reject!();
        }
        if !self.occurrences.cursor_owned(assignment_work) {
            reject!();
        }
        let Some(cursor) = self.occurrences.active.get(&assignment_work) else {
            reject!();
        };
        let (operation, template_index) = (cursor.operation, cursor.next);
        let Ok(shape) = super::plan::trap_structure(validated.plan()) else {
            reject!();
        };
        if operation != shape.assignment {
            reject!();
        }
        let Some(op) = validated.plan().operations.get(operation) else {
            reject!();
        };
        let Some(facts) = op.facts.as_ref() else {
            reject!();
        };
        let Some(step) = facts.template.get(template_index) else {
            reject!();
        };
        if step.kind != EventKind::SlotWrite {
            reject!();
        }
        if step.slot_action == Some(SlotAction::InPlaceMutation) {
            if !assignment_carrier_pair_matches(
                self.precheck,
                validated,
                &self.work,
                &self.slots,
                assignment_work,
                template_index,
                event_index,
                context,
            ) {
                reject!();
            }
            if !self.occurrences.consume_carrier(
                self.precheck,
                validated,
                event_index,
                assignment_work,
                context,
                &self.slots,
                guards,
            ) {
                reject!();
            }
            let Some(transition) = self.slots.apply_carrier_slot_inner(
                self.precheck,
                validated,
                event_index,
                operation,
                template_index,
                context,
            ) else {
                reject!();
            };
            return Ok(transition);
        }
        if step.slot_action != Some(SlotAction::Vacate)
            || !self.work.budget.spend(
                facts
                    .template
                    .len()
                    .saturating_add(self.precheck.events.len())
                    .saturating_add(128),
            )
        {
            reject!();
        }
        let Some((_, previous)) = facts.template[..template_index]
            .iter()
            .enumerate()
            .rev()
            .find(|(_, item)| matches!(item.kind, EventKind::SlotWrite | EventKind::SlotTransfer))
        else {
            reject!();
        };
        let (Some(rhs_index), Some(owner_index)) =
            (previous.source_slot, previous.destination_slot)
        else {
            reject!();
        };
        if previous.kind != EventKind::SlotWrite
            || previous.slot_action != Some(SlotAction::InPlaceMutation)
            || (previous.mask_before, previous.mask_after, previous.detail) != (3, 3, 0)
            || step.source_slot != Some(rhs_index)
            || step.destination_slot.is_some()
        {
            reject!();
        }
        let Ok(function) = validated.plan().executable.function(op.function) else {
            reject!();
        };
        let Some(Statement::CopyFieldAssign {
            owner,
            record,
            field,
            ..
        }) = function.block(op.block).statements().get(op.statement)
        else {
            reject!();
        };
        let Ok(owner_subject) = u32::try_from(owner.0) else {
            reject!();
        };
        if record.0 != 0 || field.0 != 0 {
            reject!();
        }
        let Some(open) = self.work.work.get(&assignment_work) else {
            reject!();
        };
        if open.completed
            || open.pending.is_some()
            || open.reached_event.operation as usize != operation
        {
            reject!();
        }
        let Some(child) = open.operands[0] else {
            reject!();
        };
        if usize::try_from(child.operation).ok() != Some(shape.assigned_value) {
            reject!();
        }
        let (Some(rhs), Some(owner_row)) = (
            self.slots.observation(rhs_index),
            self.slots.observation(owner_index),
        ) else {
            reject!();
        };
        let current = |slot: SlotObservation| {
            let key = (slot.owner, slot.subject, slot.role, slot.activation);
            self.slots
                .generations
                .binary_search_by_key(&key, |&(o, s, r, a, _)| (o, s, r, a))
                .ok()
                .is_some_and(|index| self.slots.generations[index].4 == slot.generation)
        };
        if !current(rhs) || !current(owner_row) {
            reject!();
        }
        let Some(prior_index) = self.slots.last_carrier_event else {
            reject!();
        };
        let (Some(write), Some(vacancy)) = (
            self.precheck.events.get(prior_index),
            self.precheck.events.get(event_index),
        ) else {
            reject!();
        };
        if write.sequence != prior_index as u64
            || vacancy.sequence != event_index as u64
            || !fa6_is_next_slot_transition(self.precheck.events, prior_index, event_index)
            || (write.payload0, write.payload1) != (owner_row.payload0, owner_row.payload1)
            || !assignment_pair_matches(
                rhs_index,
                owner_index,
                owner_subject,
                open.reached_event.operation,
                child,
                rhs,
                owner_row,
                write,
                vacancy,
            )
        {
            reject!();
        }
        if !self.occurrences.consume_carrier(
            self.precheck,
            validated,
            event_index,
            assignment_work,
            context,
            &self.slots,
            guards,
        ) {
            reject!();
        }
        let Some(transition) = self.slots.apply_carrier_slot_inner(
            self.precheck,
            validated,
            event_index,
            operation,
            template_index,
            context,
        ) else {
            reject!();
        };
        Ok(transition)
    }

    /// Necessary FA6 guard for a PARTIAL and its next slot transition in one
    /// invocation. The ordered driver must then actually replay both records
    /// and prove all other constructor events and the final publication.
    /// This check cannot construct or authorize a validated view.
    pub(super) fn check_fa6_record_pair(
        &self,
        candidate: &super::carrier::N1CarrierV1,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
        constructor_work: u32,
        ordinal: u16,
        template_index: usize,
        event_index: usize,
        context: &OperandContext,
    ) -> Result<(), LocalOrderError> {
        use super::super::machine::conformance::Incomplete;
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        if !self.work.budget.allow_slots_execution(&self.slots) {
            return Err(LocalOrderError::Incomplete(
                self.budget.failure().unwrap_or(Incomplete::InvalidState),
            ));
        }
        if context.work != Some(u64::from(constructor_work))
            || !fa6_carrier_pair_matches(
                self.precheck,
                validated,
                &self.work,
                &self.slots,
                constructor_work,
                ordinal,
                template_index,
                event_index,
                context,
            )
        {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(
                self.budget.failure().unwrap_or(Incomplete::InvalidState),
            ));
        }
        Ok(())
    }

    /// Consume an actual FA6 constructor slot record in occurrence order and
    /// apply it to the same invocation's slots. For a vacancy, the preceding
    /// replayed slot record and current rows bind it to the corresponding
    /// PARTIAL; no scalar is saved in an auxiliary replay holder. The caller
    /// must independently derive `context` and `guards`, account for every
    /// intervening non-slot event, and finish all other local checks. This
    /// component does not authorize a view or replace the complete driver.
    pub(super) fn replay_fa6_record_slot(
        &mut self,
        candidate: &super::carrier::N1CarrierV1,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
        constructor_work: u32,
        ordinal: u16,
        event_index: usize,
        context: &OperandContext,
        guards: &StepGuards,
    ) -> Result<SlotTransition, LocalOrderError> {
        use super::super::machine::conformance::Incomplete;
        use super::plan::{EventKind, SlotAction};
        use crate::hir::ExprKind;
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        macro_rules! reject {
            () => {{
                self.budget.fail(Incomplete::InvalidState);
                return Err(LocalOrderError::Incomplete(
                    self.budget.failure().unwrap_or(Incomplete::InvalidState),
                ));
            }};
        }
        if !self.work.budget.allow_slots_execution(&self.slots) {
            reject!();
        }
        if ordinal >= 2
            || context.work != Some(u64::from(constructor_work))
            || self.work.current_work != Some(constructor_work)
        {
            reject!();
        }
        if !self.occurrences.cursor_owned(constructor_work) {
            reject!();
        }
        let Some(cursor) = self.occurrences.active.get(&constructor_work) else {
            reject!();
        };
        let (operation, template_index) = (cursor.operation, cursor.next);
        let Some(op) = validated.plan().operations.get(operation) else {
            reject!();
        };
        let Some(expression) = op.expression.as_ref() else {
            reject!();
        };
        let ExprKind::RecordConstruct { fields, .. } = &expression.kind else {
            reject!();
        };
        if fields.len() != 2 || op.children.len() != 2 {
            reject!();
        }
        let Ok(field) = u32::try_from(fields[usize::from(ordinal)].field.0) else {
            reject!();
        };
        let Some(facts) = op.facts.as_ref() else {
            reject!();
        };
        let Some(step) = facts.template.get(template_index) else {
            reject!();
        };
        if step.kind != EventKind::SlotWrite {
            reject!();
        }

        if step.slot_action == Some(SlotAction::Partial) {
            if !fa6_carrier_pair_matches(
                self.precheck,
                validated,
                &self.work,
                &self.slots,
                constructor_work,
                ordinal,
                template_index,
                event_index,
                context,
            ) {
                reject!();
            }
            if !self.occurrences.consume_carrier(
                self.precheck,
                validated,
                event_index,
                constructor_work,
                context,
                &self.slots,
                guards,
            ) {
                reject!();
            }
            return self
                .slots
                .apply_carrier_fa6_partial(
                    self.precheck,
                    validated,
                    &self.work,
                    constructor_work,
                    ordinal,
                    template_index,
                    event_index,
                    context,
                )
                .ok_or_else(|| {
                    self.budget.fail(Incomplete::InvalidState);
                    LocalOrderError::Incomplete(
                        self.budget.failure().unwrap_or(Incomplete::InvalidState),
                    )
                });
        }

        if step.slot_action != Some(SlotAction::Vacate)
            || !self.work.budget.spend(
                facts
                    .template
                    .len()
                    .saturating_add(self.precheck.events.len())
                    .saturating_add(128),
            )
        {
            reject!();
        }
        let Some((_, previous_step)) = facts.template[..template_index]
            .iter()
            .enumerate()
            .rev()
            .find(|(_, item)| matches!(item.kind, EventKind::SlotWrite | EventKind::SlotTransfer))
        else {
            reject!();
        };
        let (Some(child_index), Some(builder_index)) =
            (previous_step.source_slot, previous_step.destination_slot)
        else {
            reject!();
        };
        let expected_masks = if ordinal == 0 { (0, 2) } else { (2, 3) };
        if previous_step.kind != EventKind::SlotWrite
            || previous_step.slot_action != Some(SlotAction::Partial)
            || previous_step.detail != field
            || (previous_step.mask_before, previous_step.mask_after) != expected_masks
            || step.source_slot != Some(child_index)
            || step.destination_slot.is_some()
        {
            reject!();
        }
        let Some(open) = self.work.work.get(&constructor_work) else {
            reject!();
        };
        if open.completed
            || open.pending.is_some()
            || open.reached_event.operation as usize != operation
        {
            reject!();
        }
        let Some(child) = open.operands[usize::from(ordinal)] else {
            reject!();
        };
        if usize::try_from(child.operation).ok() != Some(op.children[usize::from(ordinal)]) {
            reject!();
        }
        let (Some(source), Some(builder)) = (
            self.slots.observation(child_index),
            self.slots.observation(builder_index),
        ) else {
            reject!();
        };
        let current_generation = |slot: SlotObservation| {
            let key = (slot.owner, slot.subject, slot.role, slot.activation);
            self.slots
                .generations
                .binary_search_by_key(&key, |&(owner, subject, role, activation, _)| {
                    (owner, subject, role, activation)
                })
                .ok()
                .is_some_and(|index| self.slots.generations[index].4 == slot.generation)
        };
        if !current_generation(source) || !current_generation(builder) {
            reject!();
        }
        let Some(prior_index) = self.slots.last_carrier_event else {
            reject!();
        };
        let (Some(partial), Some(vacancy)) = (
            self.precheck.events.get(prior_index),
            self.precheck.events.get(event_index),
        ) else {
            reject!();
        };
        if partial.sequence != prior_index as u64
            || vacancy.sequence != event_index as u64
            || !fa6_is_next_slot_transition(self.precheck.events, prior_index, event_index)
            || !fa6_vacancy_matches(
                ordinal,
                field,
                child_index,
                builder_index,
                child,
                source,
                builder,
                partial,
                vacancy,
            )
        {
            reject!();
        }
        if !self.occurrences.consume_carrier(
            self.precheck,
            validated,
            event_index,
            constructor_work,
            context,
            &self.slots,
            guards,
        ) {
            reject!();
        }
        let Some(transition) = self.slots.apply_carrier_slot_inner(
            self.precheck,
            validated,
            event_index,
            operation,
            template_index,
            context,
        ) else {
            self.slots.carrier_failed = true;
            reject!();
        };
        Ok(transition)
    }

    /// Necessary-only EV2 normal `compute` work census after the driver has
    /// consumed all work records. No execution-view seal is produced here.
    pub(super) fn check_nominal_compute_completions(
        &self,
        candidate: &super::carrier::N1CarrierV1,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
    ) -> Result<(), LocalOrderError> {
        use super::super::machine::conformance::Incomplete;
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        if !self
            .work
            .nominal_compute_completion_matches(self.precheck, validated)
        {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(
                self.budget.failure().unwrap_or(Incomplete::InvalidState),
            ));
        }
        Ok(())
    }

    /// Necessary-only FA5 guard after the future trap driver has consumed all
    /// carrier work records. This does not finish local replay or create a view.
    pub(super) fn check_nominal_trap_completions(
        &self,
        candidate: &super::carrier::N1CarrierV1,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
    ) -> Result<(), LocalOrderError> {
        use super::super::machine::conformance::Incomplete;
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        if !self.trap_order_checked.get()
            || !self
                .work
                .nominal_trap_completion_matches(self.precheck, validated)
        {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(
                self.budget.failure().unwrap_or(Incomplete::InvalidState),
            ));
        }
        Ok(())
    }

    /// Necessary-only source-derived order check for this exact nominal trap
    /// input. The future driver must still replay linkage, cuts, slots, and
    /// terminal ancestry before either completion validity or a view can seal.
    pub(super) fn check_nominal_trap_work_order(
        &self,
        candidate: &super::carrier::N1CarrierV1,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
    ) -> Result<(), LocalOrderError> {
        use super::super::machine::conformance::Incomplete;
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        if self.trap_order_checked.get()
            || !std::ptr::eq(self.precheck.plan, validated.plan())
            || self.precheck.input.root != 3
            || self.precheck.input.fuel_limit != 18
            || self.precheck.input.storage_limit != 1264
            || self.precheck.input.call_depth_limit != 2
            || self.precheck.input.expression_depth_limit != 2
            || self.precheck.input.event_budget != 16384
            || candidate.header.primary != 3
        {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        }
        let Some(work) = self.precheck.events.len().checked_add(8192) else {
            return Err(LocalOrderError::Incomplete(
                self.budget.required_charge_overflow(),
            ));
        };
        self.budget
            .charge_work(work)
            .map_err(LocalOrderError::Incomplete)?;
        self.budget
            .charge_storage(std::mem::size_of::<[TrapWorkShape; 42]>())
            .map_err(LocalOrderError::Incomplete)?;
        let Some(shapes) = trap_nominal_work_shapes(validated.plan()) else {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        };
        if !trap_nominal_work_shapes_match(&shapes, self.precheck.events) {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        }
        self.trap_order_checked.set(true);
        Ok(())
    }

    /// Named order guard only; successful return does not mean a locally
    /// validated native result. Crossed input returns before work is charged.
    pub(super) fn check_wide_neighbor_order(
        &self,
        candidate: &super::carrier::N1CarrierV1,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
    ) -> Result<(), LocalOrderError> {
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        if self.neighbor_order_checked.replace(true) {
            let error = super::super::machine::conformance::Incomplete::InvalidState;
            self.budget.fail(error);
            return Err(LocalOrderError::Incomplete(error));
        }
        let path = wide_neighbor_event_order_matches(self.precheck, validated, self.budget)
            .map_err(|error| {
                self.budget.fail(error);
                LocalOrderError::Incomplete(self.budget.failure().unwrap_or(error))
            })?;
        self.wide_path.set(Some(path));
        Ok(())
    }

    /// Neighbor publication guard; final scalar/trap consistency and all
    /// other local evidence remain separate. It cannot create a view.
    pub(super) fn check_wide_neighbor_publication(
        &self,
        candidate: &super::carrier::N1CarrierV1,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
    ) -> Result<(), LocalOrderError> {
        use super::super::machine::conformance::Incomplete;
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        if self.neighbor_publication_checked.replace(true)
            || !std::ptr::eq(self.precheck.plan, validated.plan())
        {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        }
        let plan = validated.plan();
        if plan.root.0 != 6 {
            self.budget.fail(Incomplete::Admission);
            return Err(LocalOrderError::Incomplete(Incomplete::Admission));
        }
        let scan =
            plan.operations.len().checked_add(4).ok_or_else(|| {
                LocalOrderError::Incomplete(self.budget.required_charge_overflow())
            })?;
        self.budget
            .charge_work(scan)
            .map_err(LocalOrderError::Incomplete)?;
        let ret = plan.operations.iter().position(|op| {
            op.function == plan.root && op.role == super::plan::PlanRole::Terminator
        });
        let binary = ret
            .and_then(|i| plan.operations.get(i))
            .and_then(|op| op.children.first())
            .copied();
        let right = binary
            .and_then(|i| plan.operations.get(i))
            .and_then(|op| op.children.get(1))
            .copied();
        let (Some(binary), Some(right)) = (
            binary.and_then(|i| u32::try_from(i).ok()),
            right.and_then(|i| u32::try_from(i).ok()),
        ) else {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        };
        if !wide_storage_neighbor_matches(candidate, binary, right, self.budget) {
            return Err(LocalOrderError::Incomplete(
                self.budget.failure().unwrap_or(Incomplete::InvalidState),
            ));
        }
        Ok(())
    }

    /// Consume the actual retained storage CUT records for one wide
    /// invocation. A successful component result is not a queue/occurrence
    /// proof or a view seal; earlier fuel/depth stops remain separate guards.
    pub(super) fn check_wide_storage_cuts(
        &mut self,
        candidate: &super::carrier::N1CarrierV1,
    ) -> Result<(), LocalOrderError> {
        use super::super::machine::conformance::Incomplete;
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        let Some(mut storage) = self.wide_storage.take() else {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        };
        for index in 0..self.precheck.events.len() {
            storage.visit(index).map_err(LocalOrderError::Incomplete)?;
        }
        let high = storage.finish().map_err(LocalOrderError::Incomplete)?;
        self.storage_high = Some(high);
        self.storage_checked = true;
        Ok(())
    }

    /// Necessary-only cut replay for the exact nominal trap storage neighbors.
    /// It never seals a view or establishes complete ordered replay.
    pub(super) fn check_trap_neighbor_storage_cuts(
        &mut self,
        candidate: &super::carrier::N1CarrierV1,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
    ) -> Result<(), LocalOrderError> {
        use super::super::machine::conformance::Incomplete;
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        let input = self.precheck.input;
        if self.storage_checked
            || !std::ptr::eq(self.precheck.plan, validated.plan())
            || input.root != 3
            || input.fuel_limit != 18
            || input.call_depth_limit != 2
            || input.expression_depth_limit != 2
            || input.event_budget != 16384
            || !matches!(input.storage_limit, 1263 | 1264)
        {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        }
        // Fixed MIR shape, at most 18 operations, eleven scans, 21 rows and
        // one complete scan of the retained events; charge before traversal.
        let work = self
            .precheck
            .events
            .len()
            .checked_add(2048)
            .ok_or_else(|| LocalOrderError::Incomplete(self.budget.required_charge_overflow()))?;
        self.budget
            .charge_work(work)
            .map_err(LocalOrderError::Incomplete)?;
        self.budget
            .charge_storage(std::mem::size_of::<[TrapNeighborCut; 21]>())
            .map_err(LocalOrderError::Incomplete)?;
        let Some(rows) = trap_neighbor_cuts(validated.plan()) else {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        };
        if !trap_neighbor_cut_events_match(
            self.precheck.events,
            &rows,
            validated.plan(),
            input.storage_limit,
            candidate.header.primary,
            candidate.header.storage_high_water,
        ) {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        }
        self.storage_high = Some(1264);
        self.storage_checked = true;
        Ok(())
    }

    /// Reconcile actual fuel CUTs and their local failed-fuel/reached/stop
    /// ordering. Selection and identity of the reached work still require
    /// the separate original-MIR occurrence and WorkReplay proof.
    pub(super) fn check_fuel_cuts(
        &mut self,
        candidate: &super::carrier::N1CarrierV1,
    ) -> Result<(), LocalOrderError> {
        use super::super::machine::conformance::Incomplete;
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        if self.fuel_checked {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        }
        self.fuel_checked = true;
        self.budget
            .charge_work(self.precheck.events.len())
            .map_err(LocalOrderError::Incomplete)?;
        for (index, event) in self.precheck.events.iter().enumerate() {
            if event.kind != 1 || event.subject != 1 {
                continue;
            }
            let passed = self.fuel.apply(index).ok_or_else(|| {
                LocalOrderError::Incomplete(
                    self.budget.failure().unwrap_or(Incomplete::InvalidState),
                )
            })?;
            if !passed {
                let reached = index
                    .checked_add(1)
                    .and_then(|next| self.precheck.events.get(next));
                let stopped = index
                    .checked_add(2)
                    .and_then(|next| self.precheck.events.get(next));
                let matches = matches!((reached, stopped), (Some(reached), Some(stop))
                    if reached.kind == 2 && reached.operation == event.operation && reached.function == event.function
                        && reached.block == event.block && reached.activation == event.activation
                        && stop.kind == 13 && stop.subject == 1 && stop.operation == event.operation
                        && stop.function == event.function && stop.block == event.block && stop.activation == event.activation
                        && stop.payload0 == event.payload0 && stop.payload1 == event.payload1);
                if !matches {
                    self.budget.fail(Incomplete::InvalidState);
                    return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
                }
            }
        }
        if !self.fuel.reconcile() {
            return Err(LocalOrderError::Incomplete(
                self.budget.failure().unwrap_or(Incomplete::InvalidState),
            ));
        }
        Ok(())
    }

    /// Replay actual work, depth, activation and scalar slot transitions for
    /// the two fixed wide storage neighbors. This is still only a component:
    /// queue/capacity custody, complete header/outcome/census, full product
    /// inspection and normalized-view construction remain independent gates.
    pub(super) fn check_wide_neighbor_lifecycle(
        &mut self,
        candidate: &super::carrier::N1CarrierV1,
        validated: &super::plan::ValidatedPlan<'p, 'a>,
    ) -> Result<(), LocalOrderError> {
        use super::super::machine::conformance::Incomplete;
        use super::plan::EventOperand as O;
        self.association_gate(candidate)
            .map_err(|_| LocalOrderError::AssociationRejected)?;
        self.check_internal_attempts()?;
        if self.lifecycle_checked
            || !self.fuel_checked
            || !self.storage_checked
            || self.storage_high.is_none()
            || !std::ptr::eq(self.precheck.plan, validated.plan())
        {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        }
        self.lifecycle_checked = true;
        if let Some(error) = self.budget.failure() {
            return Err(LocalOrderError::Incomplete(error));
        }
        let Some(path) = self.wide_path.get() else {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        };
        if path.count != self.precheck.events.len() {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        }
        let scratch = std::mem::size_of::<WideEventPath>()
            .checked_add(std::mem::size_of::<OperandContext>())
            .ok_or_else(|| LocalOrderError::Incomplete(self.budget.required_charge_overflow()))?;
        self.budget
            .charge_storage(scratch)
            .map_err(LocalOrderError::Incomplete)?;
        let Some(mut depth) = self.depth.take() else {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(Incomplete::InvalidState));
        };
        macro_rules! require {
            ($value:expr) => {
                if !$value {
                    self.budget.fail(Incomplete::InvalidState);
                    return Err(LocalOrderError::Incomplete(
                        self.budget.failure().unwrap_or(Incomplete::InvalidState),
                    ));
                }
            };
        }
        let events = self.precheck.events;
        for (index, event) in events.iter().enumerate() {
            self.budget
                .charge_work(128)
                .map_err(LocalOrderError::Incomplete)?;
            let template_index = path.template[index];
            let mut context = OperandContext::default();
            let active = depth
                .count
                .checked_sub(1)
                .map(|i| depth.active[i])
                .unwrap_or(0);
            let parent = depth
                .count
                .checked_sub(2)
                .map(|i| depth.active[i])
                .unwrap_or(0);
            context.activation = Some(u64::from(active));
            context.parent_activation = Some(u64::from(parent));
            context.work = self.work.current_work.map(u64::from);
            context.fuel = Some(self.fuel.fuel);
            context.storage_high_water = self.storage_high;
            match event.kind {
                2 | 3 | 4 => require!(self.work.apply_carrier_work(
                    self.precheck,
                    validated,
                    index,
                    &self.slots
                )),
                5 => {
                    require!(template_index != u16::MAX);
                    context.activation = Some(u64::from(event.subject));
                    context.parent_activation = Some(u64::from(event.activation));
                    require!(template_operands_match(
                        validated.plan(),
                        event.operation as usize,
                        usize::from(template_index),
                        event,
                        &context,
                        &self.slots
                    ));
                    require!(self
                        .work
                        .observe_carrier_entry(self.precheck, validated, index));
                }
                7 | 8 => {
                    require!(template_index != u16::MAX);
                    let work = self.work.current_work.ok_or_else(|| {
                        self.budget.fail(Incomplete::InvalidState);
                        LocalOrderError::Incomplete(Incomplete::InvalidState)
                    })?;
                    let row = self.work.work.get(&work).ok_or_else(|| {
                        self.budget.fail(Incomplete::InvalidState);
                        LocalOrderError::Incomplete(Incomplete::InvalidState)
                    })?;
                    require!(!row.completed && row.reached_event.operation == event.operation);
                    let step = validated
                        .plan()
                        .operations
                        .get(event.operation as usize)
                        .and_then(|op| op.facts.as_ref())
                        .and_then(|facts| facts.template.get(usize::from(template_index)))
                        .ok_or_else(|| {
                            self.budget.fail(Incomplete::InvalidState);
                            LocalOrderError::Incomplete(Incomplete::InvalidState)
                        })?;
                    if matches!(&step.payload0, O::TrapLow | O::TrapHigh | O::ComputedLow)
                        || matches!(&step.payload1, O::TrapLow | O::TrapHigh | O::ComputedLow)
                    {
                        require!(self.work.set_binary_context(validated, work, &mut context));
                    }
                    require!(self.slots.prepare_reserve_generation(
                        validated.plan(),
                        event.operation as usize,
                        usize::from(template_index),
                        &mut context
                    ));
                    require!(self
                        .slots
                        .apply_carrier_slot(
                            self.precheck,
                            validated,
                            index,
                            event.operation as usize,
                            usize::from(template_index),
                            &context
                        )
                        .is_some());
                }
                6 if template_index != u16::MAX => {
                    require!(template_operands_match(
                        validated.plan(),
                        event.operation as usize,
                        usize::from(template_index),
                        event,
                        &context,
                        &self.slots
                    ));
                }
                12 => {
                    let work = self.work.current_work.ok_or_else(|| {
                        self.budget.fail(Incomplete::InvalidState);
                        LocalOrderError::Incomplete(Incomplete::InvalidState)
                    })?;
                    require!(self
                        .work
                        .binary_trap_matches(validated, candidate, work, index));
                }
                14 => {
                    require!(self.work.terminal_record_identity_matches(
                        self.precheck,
                        validated,
                        index
                    ));
                }
                1 if event.subject == 1 => {
                    let reached = events
                        .get(index.checked_add(1).ok_or_else(|| {
                            self.budget.fail(Incomplete::Work);
                            LocalOrderError::Incomplete(Incomplete::Work)
                        })?)
                        .ok_or_else(|| {
                            self.budget.fail(Incomplete::InvalidState);
                            LocalOrderError::Incomplete(Incomplete::InvalidState)
                        })?;
                    require!(fuel_cut_has_live_owner(event, reached, active));
                }
                1 if event.subject == 4 => {
                    let work = self.work.current_work.ok_or_else(|| {
                        self.budget.fail(Incomplete::InvalidState);
                        LocalOrderError::Incomplete(Incomplete::InvalidState)
                    })?;
                    let row = self.work.work.get(&work).ok_or_else(|| {
                        self.budget.fail(Incomplete::InvalidState);
                        LocalOrderError::Incomplete(Incomplete::InvalidState)
                    })?;
                    require!(work_event_has_live_owner(event, row, active));
                    require!(self.work.only_work_and_ancestors_open(work));
                }
                13 => {
                    let work = self.work.current_work.ok_or_else(|| {
                        self.budget.fail(Incomplete::InvalidState);
                        LocalOrderError::Incomplete(Incomplete::InvalidState)
                    })?;
                    let row = self.work.work.get(&work).ok_or_else(|| {
                        self.budget.fail(Incomplete::InvalidState);
                        LocalOrderError::Incomplete(Incomplete::InvalidState)
                    })?;
                    require!(work_event_has_live_owner(event, row, active));
                    require!(self.work.only_work_and_ancestors_open(work));
                }
                1 | 6 => (),
                _ => require!(false),
            }
            depth
                .visit(index, &self.work)
                .map_err(LocalOrderError::Incomplete)?;
        }
        depth.finish().map_err(LocalOrderError::Incomplete)?;
        // The exact FA5 census applies to the source-bound, full-fuel wide
        // 952 range-trap row selected by the preceding neighbor-order guard.
        // It is a component check, not a completed replay or view seal.
        if candidate.input.storage_limit == 952 {
            let stopped = self.work.current_work.ok_or_else(|| {
                self.budget.fail(Incomplete::InvalidState);
                LocalOrderError::Incomplete(Incomplete::InvalidState)
            })?;
            if candidate.header.primary != 3 || !self.work.terminal_completion_census(stopped, 8, 5)
            {
                self.budget.fail(Incomplete::InvalidState);
                return Err(LocalOrderError::Incomplete(
                    self.budget.failure().unwrap_or(Incomplete::InvalidState),
                ));
            }
        }
        if !self.slots.matches_carrier(candidate) {
            self.budget.fail(Incomplete::InvalidState);
            return Err(LocalOrderError::Incomplete(
                self.budget.failure().unwrap_or(Incomplete::InvalidState),
            ));
        }
        Ok(())
    }
}

/// Source-derived accounting trace for the four-operation `short` normal
/// path and its first configured stop. This does not provide semantic carrier
/// state or confer execution authority; complete work/slot replay is still
/// mandatory. The trace is computed from approved MIR and the independent
/// queue geometry, never from an interpreter trace or a native result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShortCut {
    pub operation: usize,
    pub kind: super::plan::CutKind,
    pub current: u64,
    pub attempted: u64,
    pub passed: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ShortCuts {
    pub cuts: Vec<ShortCut>,
    pub stopped: Option<super::plan::CutKind>,
    pub fuel: u64,
    pub reached: Vec<usize>,
}

fn reconcile_short_cuts(
    result: ShortCuts,
    book: &super::geometry::GeometryBook,
    outcome: super::geometry::ShortOutcome,
    consumed: u64,
) -> Option<ShortCuts> {
    use super::{geometry::ShortOutcome, plan::CutKind};
    let stopped = match outcome {
        ShortOutcome::ReturnedFalse => None,
        ShortOutcome::FuelLimit { operation } => Some((CutKind::Fuel, operation)),
        ShortOutcome::ExpressionDepthLimit { operation } => {
            Some((CutKind::ExpressionDepth, operation))
        }
        ShortOutcome::StorageLimit { operation } => Some((CutKind::LogicalStorage, operation)),
    };
    if result.fuel != consumed || result.stopped != stopped.map(|(kind, _)| kind) {
        return None;
    }
    if let Some((kind, operation)) = stopped {
        let last = result.cuts.last()?;
        if last.passed || last.kind != kind || last.operation != operation {
            return None;
        }
    }
    let mut recorded = result
        .cuts
        .iter()
        .filter(|cut| cut.kind == CutKind::LogicalStorage);
    for row in book.rows() {
        let cut = recorded.next()?;
        if cut.operation != row.operation
            || cut.current != row.current_bytes
            || cut.attempted != row.prospective_bytes
            || cut.passed != row.succeeded
        {
            return None;
        }
    }
    if recorded.next().is_some() {
        return None;
    }
    Some(result)
}

pub(super) fn derive_short_cuts(
    plan: &super::plan::NativePlanV1<'_>,
    fuel_limit: u64,
    call_limit: u32,
    expression_limit: u32,
    storage_limit: u64,
) -> Option<ShortCuts> {
    use super::plan::{CutKind, PlanRole};
    use crate::hir::{BinaryOp, ExprKind};
    if fuel_limit == 0 || call_limit == 0 || expression_limit == 0 || storage_limit == 0 {
        return None;
    }
    let (actual_book, actual_outcome, actual_fuel) = super::geometry::short_trace(
        plan,
        super::geometry::ShortLimits {
            fuel: fuel_limit,
            call_depth: call_limit,
            expression_depth: expression_limit,
            storage: storage_limit,
        },
    )
    .ok()?;
    let (book, nominal_published) = super::geometry::short_neighbors(plan, 544).ok()?;
    if !nominal_published || book.rows().len() != 7 {
        return None;
    }
    let mut entry = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == plan.root && matches!(&op.role, PlanRole::Entry));
    let entry = {
        let (i, _) = entry.next()?;
        if entry.next().is_some() {
            return None;
        }
        i
    };
    let mut ret = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == plan.root && matches!(&op.role, PlanRole::Terminator));
    let ret = {
        let (i, _) = ret.next()?;
        if ret.next().is_some() {
            return None;
        }
        i
    };
    let mut binary = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function == plan.root
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let (and, binary_op) = binary.next()?;
    if binary.next().is_some()
        || binary_op.children.len() != 2
        || plan.operations.get(ret)?.children.as_slice() != [and]
    {
        return None;
    }
    let lhs = binary_op.children[0];
    if !matches!(
        plan.operations
            .get(lhs)?
            .expression
            .as_ref()
            .map(|e| &e.kind),
        Some(ExprKind::BoolLiteral(false))
    ) {
        return None;
    }
    let rows = book.rows();
    let owners = [entry, entry, ret, and, lhs, and, ret];
    if rows.iter().map(|r| r.operation).ne(owners) {
        return None;
    }
    let mut result = ShortCuts {
        cuts: Vec::new(),
        stopped: None,
        fuel: 0,
        reached: Vec::new(),
    };
    macro_rules! cut {
        ($owner:expr, $kind:expr, $current:expr, $attempted:expr, $limit:expr) => {{
            let current = $current;
            let attempted = $attempted;
            let passed = attempted <= $limit;
            result.cuts.push(ShortCut {
                operation: $owner,
                kind: $kind,
                current,
                attempted,
                passed,
            });
            if !passed {
                result.stopped = Some($kind);
                return reconcile_short_cuts(result, &actual_book, actual_outcome, actual_fuel);
            }
        }};
    }
    macro_rules! reach {
        ($owner:expr) => {{
            let next = result.fuel.checked_add(1)?;
            // Selection is reached even if its subsequent fuel charge fails.
            result.reached.push($owner);
            cut!($owner, CutKind::Fuel, result.fuel, next, fuel_limit);
            result.fuel = next;
        }};
    }
    macro_rules! storage {
        ($row:expr) => {{
            let row = &rows[$row];
            cut!(
                row.operation,
                CutKind::LogicalStorage,
                row.current_bytes,
                row.prospective_bytes,
                storage_limit
            );
        }};
    }
    reach!(entry);
    cut!(entry, CutKind::CallDepth, 0u64, 1u64, u64::from(call_limit));
    storage!(0);
    storage!(1);
    reach!(ret);
    storage!(2);
    reach!(and);
    cut!(
        and,
        CutKind::ExpressionDepth,
        0u64,
        1u64,
        u64::from(expression_limit)
    );
    storage!(3);
    reach!(lhs);
    cut!(
        lhs,
        CutKind::ExpressionDepth,
        1u64,
        2u64,
        u64::from(expression_limit)
    );
    storage!(4);
    storage!(5);
    storage!(6);
    reconcile_short_cuts(result, &actual_book, actual_outcome, actual_fuel)
}

/// Check all actual CUT events for the complete `short` trace against the
/// independently derived source/geometry trace. The caller must still replay
/// every non-cut event, verify association and terminal/header/slot facts, and
/// reject exhausted evidence as Inconclusive before constructing any view.
pub(super) fn complete_short_cuts_match(
    carrier: &super::carrier::N1CarrierV1,
    expected: &ShortCuts,
) -> bool {
    use super::plan::CutKind;
    if carrier.header.evidence != 1
        || carrier.header.dropped_events != 0
        || carrier.header.event_count as usize > super::carrier::EVENT_CAPACITY
    {
        return false;
    }
    let events = &carrier.events[..carrier.header.event_count as usize];
    if !framing_is_bounded(events, carrier.header.event_capacity as usize) {
        return false;
    }
    let mut actual = events.iter().filter(|event| event.kind == 1);
    for cut in &expected.cuts {
        let Some(event) = actual.next() else {
            return false;
        };
        let kind = match cut.kind {
            CutKind::Fuel => 1,
            CutKind::CallDepth => 2,
            CutKind::ExpressionDepth => 3,
            CutKind::LogicalStorage => 4,
        };
        if event.operation as usize != cut.operation
            || event.subject != kind
            || event.payload0 != cut.current
            || event.payload1 != cut.attempted
        {
            return false;
        }
    }
    actual.next().is_none() && carrier.header.fuel_used == expected.fuel
}

/// Static source relationships for `short`. These are plan-operation IDs,
/// never dynamic work IDs or indices reconstructed from reached-work counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShortWork {
    pub operation: usize,
    pub parent: Option<usize>,
    pub operand: Option<u16>,
    pub parent_arity: Option<u16>,
    pub own_arity: u16,
    pub producer: Option<usize>,
    pub continuation: Option<usize>,
}

pub(super) fn short_work_relationships(
    plan: &super::plan::NativePlanV1<'_>,
) -> Option<[ShortWork; 4]> {
    use super::plan::PlanRole;
    use crate::hir::{BinaryOp, ExprKind};
    super::validate::structural(plan).ok()?;
    let original = plan.executable.function(plan.root).ok()?;
    let mut entries = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == plan.root && op.role == PlanRole::Entry);
    let entry = entries.next()?.0;
    if entries.next().is_some() {
        return None;
    }
    let mut returns = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function == plan.root && op.block == original.entry() && op.role == PlanRole::Terminator
    });
    let ret = returns.next()?.0;
    if returns.next().is_some() {
        return None;
    }
    let return_op = plan.operations.get(ret)?;
    let and = *return_op.children.first()?;
    let and_op = plan.operations.get(and)?;
    let lhs = *and_op.children.first()?;
    if !plan.operations.get(entry)?.children.is_empty()
        || return_op.children.as_slice() != [and]
        || and_op.children.len() != 2
        || and_op.children[0] != lhs
        || !matches!(
            and_op.expression.as_ref().map(|e| &e.kind),
            Some(ExprKind::Binary {
                op: BinaryOp::And,
                ..
            })
        )
        || !matches!(
            plan.operations
                .get(lhs)?
                .expression
                .as_ref()
                .map(|e| &e.kind),
            Some(ExprKind::BoolLiteral(false))
        )
        || !plan.operations.get(lhs)?.children.is_empty()
    {
        return None;
    }
    Some([
        ShortWork {
            operation: entry,
            parent: None,
            operand: None,
            parent_arity: None,
            own_arity: 0,
            producer: None,
            continuation: None,
        },
        ShortWork {
            operation: ret,
            parent: Some(entry),
            operand: None,
            parent_arity: None,
            own_arity: 1,
            producer: Some(entry),
            continuation: Some(entry),
        },
        ShortWork {
            operation: and,
            parent: Some(ret),
            operand: Some(0),
            parent_arity: Some(1),
            own_arity: 2,
            producer: Some(ret),
            continuation: Some(ret),
        },
        ShortWork {
            operation: lhs,
            parent: Some(and),
            operand: Some(0),
            parent_arity: Some(2),
            own_arity: 0,
            producer: Some(and),
            continuation: Some(and),
        },
    ])
}

/// Source-derived terminal ancestry, kept separate from observed evidence.
/// The local validator must still match every abandoned work item and every
/// disposition-specific activation leave against actual retained records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ShortTerminalChain {
    pub stopped_operation: usize,
    pub stopped_was_reached: bool,
    pub ancestors_innermost_first: Vec<usize>,
}

pub(super) fn short_terminal_chain(
    plan: &super::plan::NativePlanV1<'_>,
    trace: &ShortCuts,
) -> Option<Option<ShortTerminalChain>> {
    if trace.stopped.is_none() {
        return Some(None);
    }
    let stopped = trace.cuts.last()?;
    if stopped.passed || Some(stopped.kind) != trace.stopped {
        return None;
    }
    let work = short_work_relationships(plan)?;
    let index = work.iter().position(|w| w.operation == stopped.operation)?;
    let mut parent = work[index].parent;
    let mut ancestors = Vec::new();
    while let Some(id) = parent {
        if ancestors.len() >= work.len() {
            return None;
        }
        let row = work.iter().find(|w| w.operation == id)?;
        if !trace.reached.contains(&row.operation) {
            return None;
        }
        ancestors.push(id);
        parent = row.parent;
    }
    Some(Some(ShortTerminalChain {
        stopped_operation: stopped.operation,
        stopped_was_reached: trace.reached.contains(&stopped.operation),
        ancestors_innermost_first: ancestors,
    }))
}

/// Check `short`'s locally required skipped-RHS guard against complete actual
/// carrier evidence. This is not a semantic comparison or a replay seal.
pub(super) fn short_circuit_guard(
    plan: &super::plan::NativePlanV1<'_>,
    carrier: &super::carrier::N1CarrierV1,
    trace: &ShortCuts,
) -> bool {
    let Some(work) = short_work_relationships(plan) else {
        return false;
    };
    let Some(and) = plan.operations.get(work[2].operation) else {
        return false;
    };
    if and.children.len() != 2
        || carrier.header.evidence != 1
        || carrier.header.dropped_events != 0
        || carrier.header.event_count as usize > super::carrier::EVENT_CAPACITY
    {
        return false;
    }
    let rhs = and.children[1];
    let mut pending = [0usize; 64];
    let mut queued = 1usize;
    let mut subtree = [false; 64];
    pending[0] = rhs;
    while queued != 0 {
        queued -= 1;
        let index = pending[queued];
        if index >= subtree.len() || subtree[index] {
            return false;
        }
        subtree[index] = true;
        let Some(op) = plan.operations.get(index) else {
            return false;
        };
        for &child in &op.children {
            if queued >= pending.len() {
                return false;
            }
            pending[queued] = child;
            queued += 1;
        }
    }
    let events = &carrier.events[..carrier.header.event_count as usize];
    if !framing_is_bounded(events, carrier.header.event_capacity as usize) {
        return false;
    }
    if events.iter().any(|event| {
        subtree
            .get(event.operation as usize)
            .copied()
            .unwrap_or(false)
            || (event.kind == 3
                && event.operation as usize == work[2].operation
                && (event.payload0 >> 32) as usize == rhs)
            || (event.kind == 2 && event.function as usize != plan.root.0)
    }) {
        return false;
    }
    let mut shorts = events.iter().filter(|event| event.kind == 10);
    let lhs = work[3].operation;
    let mut lhs_cuts = trace.cuts.iter().filter(|cut| cut.operation == lhs);
    let lhs_returned = match (
        lhs_cuts.next(),
        lhs_cuts.next(),
        lhs_cuts.next(),
        lhs_cuts.next(),
    ) {
        (Some(fuel), Some(depth), Some(storage), None) => {
            fuel.kind == super::plan::CutKind::Fuel
                && depth.kind == super::plan::CutKind::ExpressionDepth
                && storage.kind == super::plan::CutKind::LogicalStorage
                && fuel.passed
                && depth.passed
                && storage.passed
        }
        _ => false,
    };
    if !lhs_returned {
        return shorts.next().is_none();
    }
    let Some(event) = shorts.next() else {
        return false;
    };
    shorts.next().is_none()
        && event.operation as usize == work[2].operation
        && event.subject as usize == rhs
        && event.payload0 == 0
}

/// Check the complete `short` terminal suffix against its independently
/// derived first failed cut. This does not replace plan-dependent work,
/// slot, activation-association, or final-census replay.
pub(super) fn complete_short_terminal_matches(
    carrier: &super::carrier::N1CarrierV1,
    expected: &ShortCuts,
) -> bool {
    use super::plan::CutKind;
    if !complete_short_cuts_match(carrier, expected) {
        return false;
    }
    let events = &carrier.events[..carrier.header.event_count as usize];
    if check_prefix(events, carrier.header.event_capacity as usize).is_err() {
        return false;
    }
    let Some(last) = events.last() else {
        return false;
    };
    if last.kind != 14
        || last.subject != carrier.header.primary
        || last.payload0 != carrier.header.fuel_used
        || last.payload1 != carrier.header.storage_high_water
        || events.iter().filter(|e| e.kind == 14).count() != 1
    {
        return false;
    }
    let expected_primary = match expected.stopped {
        None => 2,
        Some(CutKind::Fuel) => 4,
        Some(CutKind::CallDepth) => 5,
        Some(CutKind::ExpressionDepth) => 6,
        Some(CutKind::LogicalStorage) => 7,
    };
    if carrier.header.primary != expected_primary {
        return false;
    }
    let stops: Vec<_> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind == 13)
        .collect();
    match expected.stopped {
        None => stops.is_empty(),
        Some(kind) => {
            if stops.len() != 1 {
                return false;
            }
            let (index, stop) = stops[0];
            let Some(failed) = expected.cuts.last() else {
                return false;
            };
            if failed.passed || failed.kind != kind || index == 0 {
                return false;
            }
            let cut = if kind == CutKind::Fuel {
                if index < 2
                    || events[index - 1].kind != 2
                    || events[index - 1].operation as usize != failed.operation
                {
                    return false;
                }
                &events[index - 2]
            } else {
                &events[index - 1]
            };
            if cut.kind != 1
                || cut.operation as usize != failed.operation
                || stop.operation as usize != failed.operation
                || stop.subject != cut.subject
                || stop.payload0 != failed.current
                || stop.payload1 != failed.attempted
            {
                return false;
            }
            events[index + 1..events.len() - 1]
                .iter()
                .all(|e| e.kind == 6)
        }
    }
}

/// Fuel=3 must retain the actually reached false literal, its open parent
/// chain, and the observed limit leave. The replay and exact event identities
/// are bound to this carrier, not inferred from a reached-work counter.
fn short_fuel_three_stop_matches(
    plan: &super::plan::NativePlanV1<'_>,
    carrier: &super::carrier::N1CarrierV1,
    trace: &ShortCuts,
    replay: &WorkReplay,
) -> bool {
    use super::plan::CutKind;
    if replay.carrier_failed
        || !replay
            .carrier
            .is_some_and(|bound| std::ptr::eq(bound, carrier))
        || carrier.input.fuel_limit != 3
        || trace.stopped != Some(CutKind::Fuel)
        || !complete_short_terminal_matches(carrier, trace)
    {
        return false;
    }
    let Some(relationship) = short_work_relationships(plan) else {
        return false;
    };
    let Some(Some(chain)) = short_terminal_chain(plan, trace) else {
        return false;
    };
    if !chain.stopped_was_reached
        || chain.stopped_operation != relationship[3].operation
        || chain.ancestors_innermost_first
            != [
                relationship[2].operation,
                relationship[1].operation,
                relationship[0].operation,
            ]
        || trace.reached.as_slice()
            != [
                relationship[0].operation,
                relationship[1].operation,
                relationship[2].operation,
                relationship[3].operation,
            ]
        || replay.work.len() != 4
    {
        return false;
    }
    let events = &carrier.events[..carrier.header.event_count as usize];
    let mut reached = events.iter().filter(|event| event.kind == 2);
    let mut previous = None;
    let mut stopped = None;
    for relation in &relationship {
        let Some(event) = reached.next() else {
            return false;
        };
        let Some(row) = replay.work.get(&event.subject) else {
            return false;
        };
        if event.operation as usize != relation.operation
            || row.reached_event != *event
            || (event.payload0 as u32) != previous.unwrap_or(0)
        {
            return false;
        }
        previous = Some(event.subject);
        stopped = Some(event.subject);
    }
    if reached.next().is_some() {
        return false;
    }
    let Some(stopped) = stopped else {
        return false;
    };
    replay.terminal_chain_matches(carrier, stopped, relationship[3].operation as u32, 3)
}

/// Semantic site labels, not physical carrier rows. Their canonical coloring
/// and generations must be independently derived before any native entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ShortSlot {
    LeftCondition,
    AndResult,
    RootDelivery,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ShortEventShape {
    Cut(ShortCut),
    Reached(usize),
    Suspend {
        work: usize,
        child: usize,
    },
    Complete(usize),
    EnterRoot,
    LeaveRoot {
        limit: bool,
    },
    Reserve(ShortSlot),
    Available(ShortSlot),
    Vacate(ShortSlot),
    Copy {
        source: ShortSlot,
        destination: ShortSlot,
    },
    ShortCircuit {
        work: usize,
        skipped_operation: usize,
        input: ShortSlot,
    },
    ReturnDelivery(ShortSlot),
    LimitStop(ShortCut),
    Terminal {
        limit: bool,
    },
}

/// Derive a semantic event-shape timeline for the original `short` normal
/// path and first-failure prefixes. This is a pre-entry proposal, not evidence:
/// validate coloring, actual interpreter custody, packed operand identities,
/// terminal payloads, and every actual carrier event before issuing any seal.
pub(super) fn derive_short_timeline(
    plan: &super::plan::NativePlanV1<'_>,
    fuel: u64,
    call_depth: u32,
    expression_depth: u32,
    storage: u64,
) -> Option<Vec<ShortEventShape>> {
    use super::plan::CutKind;
    use ShortEventShape::*;
    let trace = derive_short_cuts(plan, fuel, call_depth, expression_depth, storage)?;
    let work = short_work_relationships(plan)?;
    let rhs = *plan.operations.get(work[2].operation)?.children.get(1)?;
    let mut events = Vec::new();
    let mut at = 0usize;
    let mut active_root = false;
    macro_rules! cut {
        ($operation:expr, $kind:expr) => {{
            let row = *trace.cuts.get(at)?;
            if row.operation != $operation || row.kind != $kind {
                return None;
            }
            at = at.checked_add(1)?;
            events.push(Cut(row));
            if !row.passed {
                events.push(LimitStop(row));
                if active_root {
                    events.push(LeaveRoot { limit: true });
                }
                events.push(Terminal { limit: true });
                if at != trace.cuts.len() {
                    return None;
                }
                return Some(events);
            }
        }};
    }
    macro_rules! fuel_cut {
        ($operation:expr) => {{
            let row = *trace.cuts.get(at)?;
            if row.operation != $operation || row.kind != CutKind::Fuel {
                return None;
            }
            at = at.checked_add(1)?;
            events.push(Cut(row));
            // OP_REACHED denotes selection, including a failed fuel charge.
            events.push(Reached($operation));
            if !row.passed {
                events.push(LimitStop(row));
                if active_root {
                    events.push(LeaveRoot { limit: true });
                }
                events.push(Terminal { limit: true });
                if at != trace.cuts.len() {
                    return None;
                }
                return Some(events);
            }
        }};
    }
    let entry = work[0].operation;
    let ret = work[1].operation;
    let and = work[2].operation;
    let lhs = work[3].operation;
    fuel_cut!(entry);
    cut!(entry, CutKind::CallDepth);
    cut!(entry, CutKind::LogicalStorage);
    events.push(EnterRoot);
    active_root = true;
    cut!(entry, CutKind::LogicalStorage);
    fuel_cut!(ret);
    cut!(ret, CutKind::LogicalStorage);
    events.push(Suspend {
        work: ret,
        child: and,
    });
    fuel_cut!(and);
    cut!(and, CutKind::ExpressionDepth);
    cut!(and, CutKind::LogicalStorage);
    events.push(Suspend {
        work: and,
        child: lhs,
    });
    fuel_cut!(lhs);
    cut!(lhs, CutKind::ExpressionDepth);
    cut!(lhs, CutKind::LogicalStorage);
    events.push(Reserve(ShortSlot::LeftCondition));
    events.push(Available(ShortSlot::LeftCondition));
    events.push(Complete(lhs));
    events.push(Vacate(ShortSlot::LeftCondition));
    events.push(ShortCircuit {
        work: and,
        skipped_operation: rhs,
        input: ShortSlot::LeftCondition,
    });
    cut!(and, CutKind::LogicalStorage);
    events.push(Reserve(ShortSlot::AndResult));
    events.push(Available(ShortSlot::AndResult));
    events.push(Complete(and));
    cut!(ret, CutKind::LogicalStorage);
    events.push(Reserve(ShortSlot::RootDelivery));
    events.push(Copy {
        source: ShortSlot::AndResult,
        destination: ShortSlot::RootDelivery,
    });
    events.push(Vacate(ShortSlot::AndResult));
    events.push(LeaveRoot { limit: false });
    events.push(ReturnDelivery(ShortSlot::RootDelivery));
    events.push(Complete(ret));
    events.push(Complete(entry));
    events.push(Terminal { limit: false });
    if at != trace.cuts.len() || trace.stopped.is_some() || events.len() != 37 {
        return None;
    }
    Some(events)
}

/// Static slot identity derived for the nominal `short` source path. Colors
/// are meaningful only after independent liveness validation; no values or
/// actual runtime states are constructed here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShortSlotFacts {
    pub slot: u16,
    pub role: u16,
    pub subject: u32,
    pub owner: u32,
    pub kind: u16,
    pub nominal: u32,
    pub activation: u32,
    pub generation: u32,
}

pub(super) fn short_slot_facts(
    proof: &super::liveness::ShortLiveness<'_, '_>,
    semantic: ShortSlot,
) -> Option<ShortSlotFacts> {
    use super::liveness::SiteRole;
    let plan = proof.plan();
    let work = short_work_relationships(plan)?;
    let (operation, site_role, role) = match semantic {
        ShortSlot::LeftCondition => (work[3].operation, SiteRole::ControlValue, 9),
        ShortSlot::AndResult => (work[2].operation, SiteRole::Expression, 3),
        ShortSlot::RootDelivery => (work[1].operation, SiteRole::ReturnDelivery, 7),
    };
    let mut candidates = proof
        .sites()
        .iter()
        .enumerate()
        .filter(|(_, site)| site.key.operation as usize == operation && site.role == site_role);
    let (index, site) = candidates.next()?;
    if candidates.next().is_some() || site.key.within_operation != 0 {
        return None;
    }
    let color = *proof.colors().get(index)?;
    if color >= 16 || site.subject as usize != operation {
        return None;
    }
    // Each of these three distinct semantic identities occurs once in the
    // nominal source path, even when a physical color is later reused.
    Some(ShortSlotFacts {
        slot: color,
        role,
        subject: site.subject,
        owner: u32::try_from(plan.root.0).ok()?,
        kind: 1,
        nominal: 0xffff_fffe,
        activation: 1,
        generation: 1,
    })
}
