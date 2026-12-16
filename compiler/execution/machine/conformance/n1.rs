//! N1-only instrumentation of actual predecessor execution.
//!
//! The guard lives outside the interpreter session and retains the invocation
//! nonce out of band. It admits one capture, whose already-reserved record
//! buffer supplies its stable identity. No part of this module creates a native
//! view or grants permission to emit or execute native code.
pub(in crate::execution) use super::compare::LocallyValidatedSession;
use super::*;
mod physical;
mod slots;
pub(in crate::execution) use physical::{
    PhysicalEvent, PhysicalImage, PhysicalKind, PhysicalValue,
};
pub(in crate::execution) use slots::{LocalAction, LocalState, LocalWitness, ObservedLocalSlot};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{cell::Cell, marker::PhantomData, rc::Rc};

// Test-only process-wide custody of the native invocation interval. The
// instrumentation observes real Machine activity on every thread; it does not
// prevent, create, or advance interpreter work. The packed counts represent
// in-flight operations, while the three separate counters record activity that
// began during a native interval. Overflow makes qualification unavailable.
const COUNT_MASK: u64 = (1 << 20) - 1;
const ACTIVE_NATIVE: u64 = 1 << 60;
const COUNTER_INVALID: u64 = 1 << 61;
// A host bookkeeping bound, not a Bowfin limit. Exhaustion can only make
// the observation incomplete and cannot authorize a native result.
const MAX_COUNTER_RETRIES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct NativeMachineCounts {
    pub(in crate::execution) creations: u64,
    pub(in crate::execution) starts: u64,
    pub(in crate::execution) steps: u64,
}
impl NativeMachineCounts {
    fn since(self, before: Self) -> Option<Self> {
        Some(Self {
            creations: self.creations.checked_sub(before.creations)?,
            starts: self.starts.checked_sub(before.starts)?,
            steps: self.steps.checked_sub(before.steps)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum NativeCounterError {
    Busy,
    Overflow,
    Contended,
    Work,
    Association,
    Unsettled(NativeMachineCounts),
    InterpreterActivity(NativeMachineCounts),
}

struct NativeCounterSet {
    state: AtomicU64,
    creations: AtomicU64,
    starts: AtomicU64,
    steps: AtomicU64,
}
impl NativeCounterSet {
    const fn new() -> Self {
        Self {
            state: AtomicU64::new(0),
            creations: AtomicU64::new(0),
            starts: AtomicU64::new(0),
            steps: AtomicU64::new(0),
        }
    }
    fn snapshot(&self) -> NativeMachineCounts {
        NativeMachineCounts {
            creations: self.creations.load(Ordering::SeqCst),
            starts: self.starts.load(Ordering::SeqCst),
            steps: self.steps.load(Ordering::SeqCst),
        }
    }
    fn enter(&self, kind: MachineActivityKind) -> MachineActivity<'_> {
        let shift = match kind {
            MachineActivityKind::Creation => 0,
            MachineActivityKind::Start => 20,
            MachineActivityKind::Step => 40,
        };
        let increment = 1u64 << shift;
        for _ in 0..MAX_COUNTER_RETRIES {
            let state = self.state.load(Ordering::SeqCst);
            if state & COUNTER_INVALID != 0 {
                return MachineActivity {
                    counters: self,
                    increment: 0,
                };
            }
            if (state >> shift) & COUNT_MASK == COUNT_MASK {
                self.state.fetch_or(COUNTER_INVALID, Ordering::SeqCst);
                return MachineActivity {
                    counters: self,
                    increment: 0,
                };
            }
            if self
                .state
                .compare_exchange_weak(state, state + increment, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                continue;
            }
            if state & ACTIVE_NATIVE != 0 {
                let counter = match kind {
                    MachineActivityKind::Creation => &self.creations,
                    MachineActivityKind::Start => &self.starts,
                    MachineActivityKind::Step => &self.steps,
                };
                if !self.increment(counter) {
                    self.state.fetch_or(COUNTER_INVALID, Ordering::SeqCst);
                }
            }
            return MachineActivity {
                counters: self,
                increment,
            };
        }
        self.state.fetch_or(COUNTER_INVALID, Ordering::SeqCst);
        MachineActivity {
            counters: self,
            increment: 0,
        }
    }
    fn increment(&self, counter: &AtomicU64) -> bool {
        for _ in 0..MAX_COUNTER_RETRIES {
            let value = counter.load(Ordering::SeqCst);
            let Some(next) = value.checked_add(1) else {
                return false;
            };
            if counter
                .compare_exchange_weak(value, next, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return true;
            }
        }
        false
    }
    fn begin<'i>(
        &self,
        binding: crate::execution::native::carrier::BoundNonce<'i>,
        admission_work: usize,
    ) -> Result<NativeCounterGuard<'_, 'i>, NativeCounterError> {
        let before = self.snapshot();
        match self
            .state
            .compare_exchange(0, ACTIVE_NATIVE, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) => Ok(NativeCounterGuard {
                counters: self,
                before,
                open: true,
                binding: Some(binding),
                admission_work,
                owner_scope: None,
            }),
            Err(state) if state & COUNTER_INVALID != 0 => Err(NativeCounterError::Overflow),
            Err(_) => Err(NativeCounterError::Busy),
        }
    }
}

#[derive(Clone, Copy)]
enum MachineActivityKind {
    Creation,
    Start,
    Step,
}
pub(in crate::execution::machine) struct MachineActivity<'a> {
    counters: &'a NativeCounterSet,
    increment: u64,
}
impl Drop for MachineActivity<'_> {
    fn drop(&mut self) {
        if self.increment != 0 {
            self.counters
                .state
                .fetch_sub(self.increment, Ordering::SeqCst);
        }
    }
}
static MACHINE_COUNTERS: NativeCounterSet = NativeCounterSet::new();
pub(in crate::execution::machine) fn machine_creation_activity() -> MachineActivity<'static> {
    MACHINE_COUNTERS.enter(MachineActivityKind::Creation)
}
pub(in crate::execution::machine) fn machine_start_activity() -> MachineActivity<'static> {
    MACHINE_COUNTERS.enter(MachineActivityKind::Start)
}
pub(in crate::execution::machine) fn machine_step_activity() -> MachineActivity<'static> {
    MACHINE_COUNTERS.enter(MachineActivityKind::Step)
}

/// A successful token proves only that this synchronous invocation interval
/// observed no interpreter creation/start/step. Product, carrier and replay
/// validation are independent prerequisites for an N1 view. Its nonzero nonce
/// is the coordinator's issuance, not a claim that generated code admitted
/// the input: the zero-input-nonce no-entry control retains this token while
/// its exact rejected header and generated input both carry zero.
pub(in crate::execution) struct NativeZeroActivity<'i> {
    counts: NativeMachineCounts,
    binding: crate::execution::native::carrier::BoundNonce<'i>,
    admission_work: usize,
    owner_scope: Option<owner_scope::OwnerScopeStamp>,
    // Local validator custody only. This is not a carrier field, event,
    // engine nonce, plan identity, or cross-engine correspondence value.
    replay_attempts: Cell<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum NativeReplayAttemptError {
    AssociationRejected,
    Exhausted,
}
impl NativeZeroActivity<'_> {
    pub(in crate::execution) fn counts(&self) -> NativeMachineCounts {
        self.counts
    }
    pub(in crate::execution) fn nonce(&self) -> u64 {
        self.binding.value()
    }
    pub(in crate::execution) fn admission_work(&self) -> usize {
        self.admission_work
    }
    pub(in crate::execution) fn is_owner_scoped(&self) -> bool {
        self.owner_scope.is_some()
    }
    pub(in crate::execution) fn is_recorded(
        &self,
        maximum_work: usize,
    ) -> Result<(bool, usize), crate::execution::native::carrier::NonceError> {
        self.binding.is_recorded(maximum_work)
    }
}
pub(in crate::execution) struct NativeCounterGuard<'a, 'i> {
    counters: &'a NativeCounterSet,
    before: NativeMachineCounts,
    open: bool,
    binding: Option<crate::execution::native::carrier::BoundNonce<'i>>,
    admission_work: usize,
    owner_scope: Option<owner_scope::OwnerScopeStamp>,
}
/// A nonce scan charged to a single provisional owner before counter entry.
/// This wrapper is not authenticated invocation custody or a replay receipt.
/// It retains the claim while the guard is live, including on abandonment.
pub(in crate::execution) struct AccountedNativeCounterGuard<'a, 'i, 'b> {
    guard: NativeCounterGuard<'a, 'i>,
    claim: crate::execution::native::events::ProvisionalReplayClaim<'b>,
}

/// Deliberately has no accessor to a bare NativeZeroActivity: moving the
/// activity into replay requires authenticating the owner and reconciling
/// the earlier debit with the legacy delayed precheck charge first.
pub(in crate::execution) struct AccountedNativeZeroActivity<'i, 'b> {
    _activity: NativeZeroActivity<'i>,
    _claim: crate::execution::native::events::ProvisionalReplayClaim<'b>,
}

/// Only this module can construct the seal needed to decompose an issued
/// nonce/claim pair. Possession is not product or invocation authority.
pub(in crate::execution) struct NativeGuardSeal {
    _private: (),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum AccountedNativeCounterError {
    Nonce(crate::execution::native::carrier::NonceError),
    NotRecorded,
    Debit(Incomplete),
    Preparation(Incomplete),
    Counter(NativeCounterError),
}

// Intentionally unreachable until an authenticated issuance exists.
#[allow(dead_code)]
fn begin_accounted_native_counter_guard<'a, 'i, 'b>(
    counters: &'a NativeCounterSet,
    issued: crate::execution::native::carrier::PartiallyAccountedIssuedNonce<'i, 'b>,
    maximum_work: usize,
) -> Result<AccountedNativeCounterGuard<'a, 'i, 'b>, AccountedNativeCounterError> {
    let seal = NativeGuardSeal { _private: () };
    let (issued, claim) = issued.into_parts(&seal);
    begin_accounted_counter_parts(counters, issued, claim, maximum_work)
}

// This common internal routine performs only the partial scan and counter
// bookkeeping. It does not add an owner stamp or admit a native invocation.
fn begin_accounted_counter_parts<'a, 'i, 'b>(
    counters: &'a NativeCounterSet,
    issued: crate::execution::native::carrier::IssuedNonce<'i>,
    claim: crate::execution::native::events::ProvisionalReplayClaim<'b>,
    maximum_work: usize,
) -> Result<AccountedNativeCounterGuard<'a, 'i, 'b>, AccountedNativeCounterError> {
    use crate::execution::native::carrier::{AccountedNonceError, AccountedNonceScan};
    let binding = issued.bind();
    let (claim, work) = match binding.is_recorded_with_claim(maximum_work, claim) {
        Ok(AccountedNonceScan::Matched { claim, cost }) => (claim, cost),
        Ok(AccountedNonceScan::NotMatched { .. }) => {
            return Err(AccountedNativeCounterError::NotRecorded)
        }
        Err(AccountedNonceError::Nonce(error)) => {
            return Err(AccountedNativeCounterError::Nonce(error))
        }
        Err(AccountedNonceError::Debit(error)) => {
            return Err(AccountedNativeCounterError::Debit(error))
        }
    };
    let guard = counters
        .begin(binding, work)
        .map_err(AccountedNativeCounterError::Counter)?;
    Ok(AccountedNativeCounterGuard { guard, claim })
}

// Private ownership boundary: the diagnostic owner pairs its own issuer and
// claim. Authenticated owner scope has no constructor until custody is proved.
mod owner_scope {
    use super::*;
    // This owner-issuance capability is unconstructible until authenticated
    // invocation custody exists. No diagnostic owner can mint it.
    #[allow(dead_code)]
    pub(in crate::execution) struct OwnerIssuanceSeal<'o> {
        issuer: &'o crate::execution::native::carrier::NonceIssuer,
        claim: crate::execution::native::events::ProvisionalReplayClaim<'o>,
        _unavailable: OwnerScopeStamp,
    }

    pub(in crate::execution) struct SyntheticOwnerIssuanceSeal<'o> {
        issuer: &'o crate::execution::native::carrier::NonceIssuer,
        claim: crate::execution::native::events::ProvisionalReplayClaim<'o>,
    }
    impl<'o> SyntheticOwnerIssuanceSeal<'o> {
        pub(in crate::execution) fn into_parts(
            self,
        ) -> (
            &'o crate::execution::native::carrier::NonceIssuer,
            crate::execution::native::events::ProvisionalReplayClaim<'o>,
        ) {
            (self.issuer, self.claim)
        }
    }
    // Retained for the future authenticated issuance path; no such seal can
    // currently be constructed.
    impl<'o> OwnerIssuanceSeal<'o> {
        #[allow(dead_code)]
        pub(in crate::execution) fn into_parts(
            self,
        ) -> (
            &'o crate::execution::native::carrier::NonceIssuer,
            crate::execution::native::events::ProvisionalReplayClaim<'o>,
        ) {
            (self.issuer, self.claim)
        }
    }
    // No diagnostic owner can manufacture an authenticated owner scope.
    // Replaced only when actual coordinator custody is implemented.
    pub(super) enum OwnerScopeStamp {}
    /// A local validator's replay-attempt identity. Its fields can only be made
    /// by the activity retaining the issued, recorded invocation binding.
    /// This is neither cryptographic identity nor an engine-invocation nonce.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in crate::execution) struct NativeReplayIdentity {
        nonce: u64,
        ordinal: u64,
    }
    impl NativeReplayIdentity {
        pub(in crate::execution) fn matches_nonce(&self, expected: u64) -> bool {
            expected != 0 && self.ordinal != 0 && self.nonce == expected
        }
    }

    /// Correlation for synthetic component tests only; not native authority.
    #[cfg(test)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in crate::execution) struct SyntheticReplayIdentity {
        nonce: u64,
        ordinal: u64,
    }
    #[cfg(test)]
    impl SyntheticReplayIdentity {
        pub(in crate::execution) fn matches_nonce(&self, expected: u64) -> bool {
            expected != 0 && self.ordinal != 0 && self.nonce == expected
        }
        pub(in crate::execution) fn is_owner_scoped(&self) -> bool {
            false
        }
        #[cfg(test)]
        pub(super) fn ordinal(&self) -> u64 {
            self.ordinal
        }
    }

    /// Component-local correlation, not an admission capability. Its native
    /// and synthetic cases cannot be converted into one another.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in crate::execution) enum ReplayCorrelation {
        // No native correlation can be built until authenticated owner custody exists.
        #[allow(dead_code)]
        Native(NativeReplayIdentity),
        #[cfg(test)]
        Synthetic(SyntheticReplayIdentity),
    }
    impl ReplayCorrelation {
        pub(in crate::execution) fn native(self) -> Option<NativeReplayIdentity> {
            match self {
                Self::Native(identity) => Some(identity),
                #[cfg(test)]
                Self::Synthetic(_) => None,
            }
        }
        #[cfg(test)]
        pub(in crate::execution) fn is_owner_scoped(&self) -> bool {
            matches!(self, Self::Native(_))
        }
        #[cfg(test)]
        pub(in crate::execution) fn matches_nonce(&self, expected: u64) -> bool {
            match self {
                Self::Native(identity) => identity.matches_nonce(expected),
                Self::Synthetic(identity) => identity.matches_nonce(expected),
            }
        }
    }

    /// A fresh attempt must be consumed once when binding its receiver claim.
    /// The bound identity can then be copied to that attempt's own components.
    // Native replay identity cannot be issued until owner custody exists.
    #[allow(dead_code)]
    pub(in crate::execution) struct NativeReplayAttempt {
        identity: NativeReplayIdentity,
    }
    impl NativeReplayAttempt {
        #[allow(dead_code)]
        pub(in crate::execution) fn into_identity(self) -> NativeReplayIdentity {
            self.identity
        }
    }

    /// Synthetic component tests may compare their own replay identities, but
    /// this distinct attempt type cannot be supplied to native admission.
    #[cfg(test)]
    pub(in crate::execution) struct SyntheticReplayAttempt {
        identity: SyntheticReplayIdentity,
    }
    #[cfg(test)]
    impl SyntheticReplayAttempt {
        pub(in crate::execution) fn into_identity(self) -> SyntheticReplayIdentity {
            self.identity
        }
    }

    impl NativeZeroActivity<'_> {
        /// Issue local custody for one replay of this invocation. The caller must
        /// first establish the external carrier and plan association. A retry of
        /// the same invocation uses the same nonce but receives a fresh ordinal.
        pub(in crate::execution) fn fresh_replay_attempt(
            &self,
            expected_nonce: u64,
        ) -> Result<NativeReplayAttempt, NativeReplayAttemptError> {
            if !self.is_owner_scoped() {
                return Err(NativeReplayAttemptError::AssociationRejected);
            }
            let (nonce, ordinal) = self.fresh_identity(expected_nonce)?;
            Ok(NativeReplayAttempt {
                identity: NativeReplayIdentity { nonce, ordinal },
            })
        }

        #[cfg(test)]
        pub(in crate::execution) fn fresh_synthetic_replay_attempt(
            &self,
            expected_nonce: u64,
        ) -> Result<SyntheticReplayAttempt, NativeReplayAttemptError> {
            if self.is_owner_scoped() {
                return Err(NativeReplayAttemptError::AssociationRejected);
            }
            let (nonce, ordinal) = self.fresh_identity(expected_nonce)?;
            Ok(SyntheticReplayAttempt {
                identity: SyntheticReplayIdentity { nonce, ordinal },
            })
        }

        fn fresh_identity(
            &self,
            expected_nonce: u64,
        ) -> Result<(u64, u64), NativeReplayAttemptError> {
            let nonce = self.binding.value();
            if nonce == 0 || expected_nonce != nonce {
                return Err(NativeReplayAttemptError::AssociationRejected);
            }
            let ordinal = self
                .replay_attempts
                .get()
                .checked_add(1)
                .filter(|&value| value != 0)
                .ok_or(NativeReplayAttemptError::Exhausted)?;
            self.replay_attempts.set(ordinal);
            Ok((nonce, ordinal))
        }
    }

    #[cfg(test)]
    pub(super) fn invalid_test_identity(nonce: u64) -> SyntheticReplayIdentity {
        SyntheticReplayIdentity { nonce, ordinal: 0 }
    }

    /// Diagnostic-only owner of one issuer and observation account. It cannot
    /// be cloned or turned into an authenticated invocation owner.
    pub(in crate::execution) struct SyntheticInvocationOwner {
        // Keep the account alive while the retained carrier and issuer drop.
        // This order does not provide accounted or fallible cleanup.
        carrier: std::cell::RefCell<Option<Box<crate::execution::native::carrier::N1CarrierV1>>>,
        issuer: crate::execution::native::carrier::NonceIssuer,
        budget: crate::execution::native::events::SharedReplayBudget,
        active: Cell<bool>,
        next_attempt: Cell<u64>,
        // Once the carrier has been handed to a guarded scope, it cannot be
        // reused until charged cleanup and reconciliation exist. No current
        // transition clears this quarantine.
        carrier_quarantined: Cell<bool>,
    }

    struct SyntheticOwnerLease<'o> {
        owner: &'o SyntheticInvocationOwner,
        attempt: u64,
    }
    impl Drop for SyntheticOwnerLease<'_> {
        fn drop(&mut self) {
            self.owner.active.set(false);
        }
    }

    /// A guard and its single owner lease stay together across counter exit.
    pub(in crate::execution) struct SyntheticOwnedCounterGuard<'a, 'o> {
        guard: AccountedNativeCounterGuard<'a, 'o, 'o>,
        lease: SyntheticOwnerLease<'o>,
    }
    pub(in crate::execution) struct SyntheticOwnedZeroActivity<'o> {
        _activity: AccountedNativeZeroActivity<'o, 'o>,
        _lease: SyntheticOwnerLease<'o>,
    }
    /// A non-authorizing exclusive borrow of the owner's original carrier.
    /// It holds the guard and claim together; it does not permit native entry.
    pub(in crate::execution) struct SyntheticOwnedCarrierGuard<'a, 'o> {
        guard: SyntheticOwnedCounterGuard<'a, 'o>,
        carrier: std::cell::RefMut<'o, crate::execution::native::carrier::N1CarrierV1>,
        original_input: crate::execution::native::carrier::N1InputV1,
        original_association: crate::execution::native::carrier::N1AssociationV1,
        original_nonce: u64,
    }
    /// Same retained owner and carrier after the local guard completes. Full
    /// authentication, replay handoff, and accounted cleanup remain unavailable.
    pub(in crate::execution) struct SyntheticOwnedReturned<'o> {
        _activity: SyntheticOwnedZeroActivity<'o>,
        _carrier: std::cell::Ref<'o, crate::execution::native::carrier::N1CarrierV1>,
        _original_input: crate::execution::native::carrier::N1InputV1,
        _original_association: crate::execution::native::carrier::N1AssociationV1,
        _original_nonce: u64,
        partial_scan_outcome:
            Cell<Option<Result<(), crate::execution::native::carrier::OwnerPartialScanError>>>,
    }

    impl SyntheticInvocationOwner {
        pub(in crate::execution) fn new(
            work: usize,
            storage: usize,
            maximum_nonces: usize,
        ) -> Result<Self, AccountedNativeCounterError> {
            Ok(Self {
                budget: crate::execution::native::events::SharedReplayBudget::new(work, storage)
                    .map_err(AccountedNativeCounterError::Debit)?,
                issuer: crate::execution::native::carrier::NonceIssuer::new(maximum_nonces)
                    .map_err(AccountedNativeCounterError::Nonce)?,
                carrier: std::cell::RefCell::new(None),
                active: Cell::new(false),
                next_attempt: Cell::new(0),
                carrier_quarantined: Cell::new(false),
            })
        }
    }

    fn begin_owned_counter_guard<'a, 'o>(
        counters: &'a NativeCounterSet,
        owner: &'o SyntheticInvocationOwner,
        maximum_work: usize,
    ) -> Result<SyntheticOwnedCounterGuard<'a, 'o>, AccountedNativeCounterError> {
        use crate::execution::native::carrier::AccountedNonceError;
        if owner.active.get() {
            return Err(AccountedNativeCounterError::Counter(
                NativeCounterError::Busy,
            ));
        }
        // Quarantine is local to this owner. Reject before a new attempt,
        // nonce issuance, or account debit; there is no cleanup path yet.
        if owner.carrier_quarantined.get() {
            return Err(AccountedNativeCounterError::Preparation(
                Incomplete::InvalidState,
            ));
        }
        owner.active.set(true);
        let next = match owner.next_attempt.get().checked_add(1) {
            Some(next) => next,
            None => {
                owner.active.set(false);
                return Err(AccountedNativeCounterError::Counter(
                    NativeCounterError::Overflow,
                ));
            }
        };
        owner.next_attempt.set(next);
        // Construct the lease before fallible work, so failure or abandonment
        // ends this attempt without changing the retained owner's balances.
        let lease = SyntheticOwnerLease {
            owner,
            attempt: next,
        };
        let claim = owner
            .budget
            .begin_provisional_attempt()
            .map_err(AccountedNativeCounterError::Debit)?;
        {
            let mut carrier = owner
                .carrier
                .try_borrow_mut()
                .map_err(|_| AccountedNativeCounterError::Counter(NativeCounterError::Busy))?;
            if carrier.is_none() {
                // This is one source-level allocation-attempt debit only. It is
                // not a bound on physical allocation, zeroing, or cleanup.
                claim
                    .charge_work(1)
                    .map_err(AccountedNativeCounterError::Debit)?;
                let value = crate::execution::native::carrier::N1CarrierV1::try_zeroed()
                    .map_err(AccountedNativeCounterError::Preparation)?;
                *carrier = Some(value);
            }
        }
        let issuance = SyntheticOwnerIssuanceSeal {
            issuer: &owner.issuer,
            claim,
        };
        let issued =
            crate::execution::native::carrier::NonceIssuer::issue_synthetic_owner_partially_accounted(issuance)
                .map_err(|error| match error {
                    AccountedNonceError::Nonce(error) => AccountedNativeCounterError::Nonce(error),
                    AccountedNonceError::Debit(error) => AccountedNativeCounterError::Debit(error),
                })?;
        let (issued, claim) = issued.into_parts(&NativeGuardSeal { _private: () });
        let guard = begin_accounted_counter_parts(counters, issued, claim, maximum_work)?;
        Ok(SyntheticOwnedCounterGuard { guard, lease })
    }

    impl<'a, 'o> SyntheticOwnedCounterGuard<'a, 'o> {
        pub(in crate::execution) fn bind_carrier(
            self,
        ) -> Result<SyntheticOwnedCarrierGuard<'a, 'o>, AccountedNativeCounterError> {
            let owner = self.lease.owner;
            let carrier = owner
                .carrier
                .try_borrow_mut()
                .map_err(|_| AccountedNativeCounterError::Counter(NativeCounterError::Busy))?;
            let carrier = std::cell::RefMut::filter_map(carrier, |slot| slot.as_deref_mut())
                .map_err(|_| AccountedNativeCounterError::Preparation(Incomplete::InvalidState))?;
            // Retain these exact pre-entry bytes from the owner-held carrier;
            // they are not independently supplied, validated, or authenticated.
            let original_input = carrier.input;
            let original_association = carrier.association;
            let original_nonce = self
                .guard
                .guard
                .binding
                .as_ref()
                .ok_or(AccountedNativeCounterError::Preparation(
                    Incomplete::InvalidState,
                ))?
                .value();
            // From this point the scope has exclusive carrier access. Even a
            // dropped guard or failed finish leaves that carrier quarantined;
            // ordinary Drop is not accounted cleanup or reconciliation.
            owner.carrier_quarantined.set(true);
            Ok(SyntheticOwnedCarrierGuard {
                guard: self,
                carrier,
                original_input,
                original_association,
                original_nonce,
            })
        }

        fn finish(self) -> Result<SyntheticOwnedZeroActivity<'o>, NativeCounterError> {
            let Self { guard, lease } = self;
            let activity = guard.finish()?;
            Ok(SyntheticOwnedZeroActivity {
                _activity: activity,
                _lease: lease,
            })
        }
    }
    impl<'o> SyntheticOwnedCarrierGuard<'_, 'o> {
        pub(in crate::execution) fn finish(
            self,
        ) -> Result<SyntheticOwnedReturned<'o>, NativeCounterError> {
            let Self {
                guard,
                carrier,
                original_input,
                original_association,
                original_nonce,
            } = self;
            let owner = guard.lease.owner;
            let activity = guard.finish()?;
            // No code runs between releasing the exclusive borrow and retaining
            // the same owner's immutable carrier. This does not authenticate a
            // native product or substitute for continuous physical custody.
            drop(carrier);
            let borrowed = owner
                .carrier
                .try_borrow()
                .map_err(|_| NativeCounterError::Busy)?;
            let carrier = std::cell::Ref::filter_map(borrowed, |slot| slot.as_deref())
                .map_err(|_| NativeCounterError::Association)?;
            Ok(SyntheticOwnedReturned {
                _activity: activity,
                _carrier: carrier,
                _original_input: original_input,
                _original_association: original_association,
                _original_nonce: original_nonce,
                partial_scan_outcome: Cell::new(None),
            })
        }
    }

    /// This seal can only be constructed inside the owner scope. Its pieces
    /// all borrow the same returned owner and cannot outlive it.
    pub(in crate::execution) struct SyntheticOwnerPrecheckSeal<'s, 'o> {
        returned: &'s SyntheticOwnedReturned<'o>,
    }
    impl<'s, 'o> SyntheticOwnerPrecheckSeal<'s, 'o> {
        pub(in crate::execution) fn into_parts(
            self,
        ) -> (
            &'s crate::execution::native::carrier::BoundNonce<'o>,
            &'s crate::execution::native::carrier::N1CarrierV1,
            &'s crate::execution::native::carrier::N1InputV1,
            &'s crate::execution::native::carrier::N1AssociationV1,
            &'s crate::execution::native::events::ProvisionalReplayClaim<'o>,
        ) {
            let accounted = &self.returned._activity._activity;
            (
                &accounted._activity.binding,
                &self.returned._carrier,
                &self.returned._original_input,
                &self.returned._original_association,
                &accounted._claim,
            )
        }
    }

    /// Diagnostic receipt: does not authenticate plan, product or native
    /// entry and cannot be passed to replay. It borrows the original owner.
    pub(in crate::execution) struct PartialSyntheticOwnerPrecheckReceipt<'s, 'o> {
        _owner: &'s SyntheticOwnedReturned<'o>,
    }

    impl<'o> SyntheticOwnedReturned<'o> {
        pub(in crate::execution) fn partial_precheck<'s>(
            &'s self,
            candidate: &crate::execution::native::carrier::N1CarrierV1,
            nonce_work_limit: usize,
        ) -> Result<
            PartialSyntheticOwnerPrecheckReceipt<'s, 'o>,
            crate::execution::native::carrier::OwnerPartialScanError,
        > {
            use crate::execution::native::carrier::OwnerPartialScanError;
            if let Some(outcome) = self.partial_scan_outcome.get() {
                return Err(outcome.err().unwrap_or(OwnerPartialScanError::Incomplete));
            }
            // Account this scope's candidate-association test against the
            // retained claim before observing or comparing candidate identity.
            let claim = &self._activity._activity._claim;
            let result = match claim.charge_work(1) {
                Err(error) => Err(OwnerPartialScanError::Debit(error)),
                Ok(()) if !std::ptr::eq(&*self._carrier, candidate) => {
                    Err(OwnerPartialScanError::AssociationRejected)
                }
                Ok(()) => crate::execution::native::carrier::synthetic_owner_partial_envelope_scan(
                    SyntheticOwnerPrecheckSeal { returned: self },
                    nonce_work_limit,
                ),
            };
            self.partial_scan_outcome.set(Some(result));
            result.map(|()| PartialSyntheticOwnerPrecheckReceipt { _owner: self })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn owned_guard_keeps_one_owner_through_finish_and_distinct_retry() {
            let counters = NativeCounterSet::new();
            let owner = SyntheticInvocationOwner::new(20, 0, 3).unwrap();
            let foreign = SyntheticInvocationOwner::new(20, 0, 3).unwrap();
            let foreign_before = foreign
                .budget
                .begin_provisional_attempt()
                .unwrap()
                .remaining();
            let guard = begin_owned_counter_guard(&counters, &owner, 3).unwrap();
            assert_eq!(guard.lease.attempt, 1);
            let first_nonce = guard.guard.guard.binding.as_ref().unwrap().value();
            assert!(matches!(
                begin_owned_counter_guard(&counters, &owner, 3),
                Err(AccountedNativeCounterError::Counter(
                    NativeCounterError::Busy
                ))
            ));
            assert_eq!(
                foreign
                    .budget
                    .begin_provisional_attempt()
                    .unwrap()
                    .remaining(),
                foreign_before
            );
            let activity = guard.finish().unwrap();
            // A same-owner diagnostic guard must not mint native custody.
            assert!(
                !crate::execution::native::events::owner_scope_precheck_gate(
                    &activity._activity._activity
                )
            );
            assert!(matches!(
                activity
                    ._activity
                    ._activity
                    .fresh_replay_attempt(first_nonce),
                Err(NativeReplayAttemptError::AssociationRejected)
            ));
            let owner_attempt = activity
                ._activity
                ._activity
                .fresh_synthetic_replay_attempt(first_nonce)
                .unwrap();
            assert!(!owner_attempt.into_identity().is_owner_scoped());
            assert!(owner.active.get());
            assert!(matches!(
                owner.budget.begin_provisional_attempt(),
                Err(Incomplete::Authority)
            ));
            drop(activity);
            assert!(!owner.active.get());
            assert_eq!(
                owner
                    .budget
                    .begin_provisional_attempt()
                    .unwrap()
                    .remaining(),
                (16, 0)
            );
            let retry = begin_owned_counter_guard(&counters, &owner, 3).unwrap();
            assert_eq!(retry.lease.attempt, 2);
            let retry_nonce = retry.guard.guard.binding.as_ref().unwrap().value();
            assert_ne!(first_nonce, retry_nonce);
            drop(retry);
            assert_eq!(
                owner
                    .budget
                    .begin_provisional_attempt()
                    .unwrap()
                    .remaining(),
                (12, 0)
            );
            assert_eq!(
                foreign
                    .budget
                    .begin_provisional_attempt()
                    .unwrap()
                    .remaining(),
                foreign_before
            );
        }

        #[test]
        fn owned_guard_rejection_burns_attempt_and_keeps_charged_owner() {
            let counters = NativeCounterSet::new();
            let owner = SyntheticInvocationOwner::new(20, 0, 3).unwrap();
            assert!(matches!(
                begin_owned_counter_guard(&counters, &owner, 0),
                Err(AccountedNativeCounterError::Nonce(
                    crate::execution::native::carrier::NonceError::Work
                ))
            ));
            assert!(!owner.active.get());
            assert_eq!(owner.next_attempt.get(), 1);
            assert_eq!(
                owner
                    .budget
                    .begin_provisional_attempt()
                    .unwrap()
                    .remaining(),
                (17, 0)
            );
            let guard = begin_owned_counter_guard(&counters, &owner, 3).unwrap();
            assert_eq!(guard.lease.attempt, 2);
            let activity = counters.enter(MachineActivityKind::Step);
            drop(activity);
            assert!(matches!(
                guard.finish(),
                Err(NativeCounterError::InterpreterActivity(_))
            ));
            assert!(!owner.active.get());
            assert_eq!(
                owner
                    .budget
                    .begin_provisional_attempt()
                    .unwrap()
                    .remaining(),
                (13, 0)
            );
        }

        #[test]
        fn owned_guard_exhaustion_is_sticky_and_does_not_mint_on_retry() {
            let counters = NativeCounterSet::new();
            let owner = SyntheticInvocationOwner::new(1, 0, 3).unwrap();
            assert!(matches!(
                begin_owned_counter_guard(&counters, &owner, 3),
                Err(AccountedNativeCounterError::Debit(Incomplete::Work))
            ));
            assert!(!owner.active.get());
            assert_eq!(owner.issuer.issued().unwrap().len(), 0);
            assert!(matches!(
                begin_owned_counter_guard(&counters, &owner, 3),
                Err(AccountedNativeCounterError::Debit(Incomplete::Work))
            ));
            assert_eq!(owner.issuer.issued().unwrap().len(), 0);
            assert_eq!(owner.next_attempt.get(), 2);
        }

        #[test]
        fn owned_guard_scope_retains_original_carrier_and_claim() {
            let counters = NativeCounterSet::new();
            let owner = SyntheticInvocationOwner::new(20, 0, 3).unwrap();
            let guard = begin_owned_counter_guard(&counters, &owner, 3).unwrap();
            let original = {
                let carrier = owner.carrier.borrow();
                carrier.as_deref().unwrap() as *const crate::execution::native::carrier::N1CarrierV1
            };
            let mut bound = guard.bind_carrier().unwrap();
            assert!(std::ptr::eq(&*bound.carrier, original));
            let original_input = bound.original_input;
            let original_association = bound.original_association;
            let original_nonce = bound.original_nonce;
            assert_ne!(original_nonce, 0);
            // The freshly zeroed input still has nonce zero. This partial
            // scope has not established either a normal association or the
            // generated zero-nonce rejection control.
            assert_eq!(original_input.run_nonce, 0);
            // Synthetic mutation demonstrates the out-of-band copies are not
            // reconstructed from a later carrier. It is not native evidence.
            bound.carrier.input.fuel_limit = 37;
            assert!(owner.carrier.try_borrow_mut().is_err());
            assert!(matches!(
                owner.budget.begin_provisional_attempt(),
                Err(Incomplete::Authority)
            ));
            let returned = bound.finish().unwrap();
            assert!(std::ptr::eq(&*returned._carrier, original));
            assert_eq!(returned._original_input, original_input);
            assert_eq!(returned._original_association, original_association);
            assert_eq!(returned._original_nonce, original_nonce);
            assert_ne!(returned._carrier.input, returned._original_input);
            assert!(owner.active.get());
            assert!(matches!(
                owner.budget.begin_provisional_attempt(),
                Err(Incomplete::Authority)
            ));
            drop(returned);
            assert!(!owner.active.get());
            assert_eq!(
                owner
                    .budget
                    .begin_provisional_attempt()
                    .unwrap()
                    .remaining(),
                (16, 0)
            );
            let retained = owner.carrier.borrow();
            assert!(std::ptr::eq(retained.as_deref().unwrap(), original));
        }

        #[test]
        fn owner_partial_precheck_retains_same_claim_and_debits_on_success_and_failure() {
            use crate::execution::native::carrier::{
                owner_test_finish, owner_test_prepare, OwnerPartialScanError,
            };
            for malformed in [false, true] {
                let counters = NativeCounterSet::new();
                let owner = SyntheticInvocationOwner::new(40, 0, 3).unwrap();
                let guard = begin_owned_counter_guard(&counters, &owner, 3).unwrap();
                let nonce = guard.guard.guard.binding.as_ref().unwrap().value();
                owner_test_prepare(owner.carrier.borrow_mut().as_deref_mut().unwrap(), nonce);
                let mut bound = guard.bind_carrier().unwrap();
                owner_test_finish(&mut bound.carrier, malformed);
                let returned = bound.finish().unwrap();
                let claim = &returned._activity._activity._claim;
                let before = claim.remaining();
                let result = returned.partial_precheck(&returned._carrier, 3);
                if malformed {
                    assert!(matches!(result, Err(OwnerPartialScanError::InvalidFraming)));
                } else {
                    assert!(result.is_ok());
                }
                // One association check, fixed + one nonce visit, 12 input
                // and four association fields, and fixed + two event visits.
                let spent = 1 + 1 + 1 + (12 + 4) + 1 + 2;
                assert_eq!(claim.remaining(), (before.0 - spent, before.1));
                let retry = returned.partial_precheck(&returned._carrier, 3);
                if malformed {
                    assert!(matches!(retry, Err(OwnerPartialScanError::InvalidFraming)));
                } else {
                    assert!(matches!(retry, Err(OwnerPartialScanError::Incomplete)));
                }
                assert_eq!(claim.remaining(), (before.0 - spent, before.1));
                drop(returned);
                assert!(matches!(
                    begin_owned_counter_guard(&counters, &owner, 3),
                    Err(AccountedNativeCounterError::Preparation(
                        Incomplete::InvalidState
                    ))
                ));
            }
        }

        #[test]
        fn owner_partial_precheck_rejects_foreign_carrier_and_preserves_foreign_account() {
            use crate::execution::native::carrier::{
                owner_test_finish, owner_test_prepare, OwnerPartialScanError,
            };
            let counters = NativeCounterSet::new();
            let other_counters = NativeCounterSet::new();
            let owner = SyntheticInvocationOwner::new(40, 0, 3).unwrap();
            let foreign = SyntheticInvocationOwner::new(40, 0, 3).unwrap();
            let guard = begin_owned_counter_guard(&counters, &owner, 3).unwrap();
            let foreign_guard = begin_owned_counter_guard(&other_counters, &foreign, 3).unwrap();
            let nonce = guard.guard.guard.binding.as_ref().unwrap().value();
            let foreign_nonce = foreign_guard.guard.guard.binding.as_ref().unwrap().value();
            owner_test_prepare(owner.carrier.borrow_mut().as_deref_mut().unwrap(), nonce);
            owner_test_prepare(
                foreign.carrier.borrow_mut().as_deref_mut().unwrap(),
                foreign_nonce,
            );
            let mut bound = guard.bind_carrier().unwrap();
            let mut foreign_bound = foreign_guard.bind_carrier().unwrap();
            owner_test_finish(&mut bound.carrier, false);
            owner_test_finish(&mut foreign_bound.carrier, false);
            let returned = bound.finish().unwrap();
            let foreign_returned = foreign_bound.finish().unwrap();
            let before = returned._activity._activity._claim.remaining();
            let foreign_before = foreign_returned._activity._activity._claim.remaining();
            assert!(matches!(
                returned.partial_precheck(&foreign_returned._carrier, 3),
                Err(OwnerPartialScanError::AssociationRejected)
            ));
            assert_eq!(
                returned._activity._activity._claim.remaining(),
                (before.0 - 1, before.1)
            );
            assert_eq!(
                foreign_returned._activity._activity._claim.remaining(),
                foreign_before
            );
            assert!(matches!(
                returned.partial_precheck(&returned._carrier, 3),
                Err(OwnerPartialScanError::AssociationRejected)
            ));
            assert!(foreign_returned
                .partial_precheck(&foreign_returned._carrier, 3)
                .is_ok());
        }

        #[test]
        fn synthetic_precheck_rejects_field_identical_foreign_allocation() {
            use crate::execution::native::carrier::{
                owner_test_carrier_fields_equal, owner_test_copy_carrier, owner_test_finish,
                owner_test_prepare, OwnerPartialScanError,
            };
            let counters = NativeCounterSet::new();
            let other_counters = NativeCounterSet::new();
            let owner = SyntheticInvocationOwner::new(40, 0, 3).unwrap();
            let foreign = SyntheticInvocationOwner::new(40, 0, 3).unwrap();
            let guard = begin_owned_counter_guard(&counters, &owner, 3).unwrap();
            let foreign_guard = begin_owned_counter_guard(&other_counters, &foreign, 3).unwrap();
            let nonce = guard.guard.guard.binding.as_ref().unwrap().value();
            owner_test_prepare(owner.carrier.borrow_mut().as_deref_mut().unwrap(), nonce);
            let mut bound = guard.bind_carrier().unwrap();
            owner_test_finish(&mut bound.carrier, false);
            let returned = bound.finish().unwrap();
            owner_test_copy_carrier(
                &returned._carrier,
                foreign.carrier.borrow_mut().as_deref_mut().unwrap(),
            );
            let foreign_returned = foreign_guard.bind_carrier().unwrap().finish().unwrap();
            assert!(!std::ptr::eq(
                &*returned._carrier,
                &*foreign_returned._carrier
            ));
            assert!(owner_test_carrier_fields_equal(
                &returned._carrier,
                &foreign_returned._carrier
            ));
            let local_before = returned._activity._activity._claim.remaining();
            let foreign_before = foreign_returned._activity._activity._claim.remaining();
            assert!(matches!(
                returned.partial_precheck(&foreign_returned._carrier, 3),
                Err(OwnerPartialScanError::AssociationRejected)
            ));
            assert_eq!(
                returned._activity._activity._claim.remaining(),
                (local_before.0 - 1, local_before.1)
            );
            assert_eq!(
                foreign_returned._activity._activity._claim.remaining(),
                foreign_before
            );
        }

        fn owner_snapshot(owner: &SyntheticInvocationOwner) -> ((usize, usize), usize, u64) {
            let remaining = owner
                .budget
                .begin_provisional_attempt()
                .unwrap()
                .remaining();
            (
                remaining,
                owner.issuer.issued().unwrap().len(),
                owner.next_attempt.get(),
            )
        }

        #[test]
        fn owner_quarantine_blocks_retry_after_bound_guard_drop_and_preserves_foreign_owner() {
            let counters = NativeCounterSet::new();
            let owner = SyntheticInvocationOwner::new(20, 0, 3).unwrap();
            let foreign = SyntheticInvocationOwner::new(20, 0, 3).unwrap();
            let foreign_before = owner_snapshot(&foreign);
            let guard = begin_owned_counter_guard(&counters, &owner, 3).unwrap();
            let mut bound = guard.bind_carrier().unwrap();
            bound.carrier.input.fuel_limit = 37;
            drop(bound);
            let after_drop = owner_snapshot(&owner);
            assert_eq!(
                owner.carrier.borrow().as_ref().unwrap().input.fuel_limit,
                37
            );
            assert!(matches!(
                begin_owned_counter_guard(&counters, &owner, 3),
                Err(AccountedNativeCounterError::Preparation(
                    Incomplete::InvalidState
                ))
            ));
            assert_eq!(owner_snapshot(&owner), after_drop);
            assert_eq!(owner_snapshot(&foreign), foreign_before);
            let foreign_guard = begin_owned_counter_guard(&counters, &foreign, 3).unwrap();
            drop(foreign_guard);
            assert_eq!(owner_snapshot(&owner), after_drop);
        }

        #[test]
        fn owner_quarantine_survives_failed_and_successful_finish() {
            for fail in [false, true] {
                let counters = NativeCounterSet::new();
                let owner = SyntheticInvocationOwner::new(20, 0, 3).unwrap();
                let guard = begin_owned_counter_guard(&counters, &owner, 3).unwrap();
                let bound = guard.bind_carrier().unwrap();
                if fail {
                    drop(counters.enter(MachineActivityKind::Step));
                    assert!(matches!(
                        bound.finish(),
                        Err(NativeCounterError::InterpreterActivity(_))
                    ));
                } else {
                    let returned = bound.finish().unwrap();
                    assert!(matches!(
                        begin_owned_counter_guard(&counters, &owner, 3),
                        Err(AccountedNativeCounterError::Counter(
                            NativeCounterError::Busy
                        ))
                    ));
                    drop(returned);
                }
                let before_retry = owner_snapshot(&owner);
                assert!(matches!(
                    begin_owned_counter_guard(&counters, &owner, 3),
                    Err(AccountedNativeCounterError::Preparation(
                        Incomplete::InvalidState
                    ))
                ));
                assert_eq!(owner_snapshot(&owner), before_retry);
            }
        }

        #[test]
        fn owner_quarantine_does_not_treat_unbound_guard_drop_as_cleanup() {
            let counters = NativeCounterSet::new();
            let owner = SyntheticInvocationOwner::new(20, 0, 3).unwrap();
            let first = begin_owned_counter_guard(&counters, &owner, 3).unwrap();
            let nonce = first.guard.guard.binding.as_ref().unwrap().value();
            drop(first);
            let after_drop = owner_snapshot(&owner);
            assert_eq!(after_drop, ((16, 0), 1, 1));
            let retry = begin_owned_counter_guard(&counters, &owner, 3).unwrap();
            assert_eq!(retry.lease.attempt, 2);
            assert_ne!(retry.guard.guard.binding.as_ref().unwrap().value(), nonce);
            drop(retry);
            assert_eq!(owner_snapshot(&owner), ((12, 0), 2, 2));
        }
    }
}

#[cfg(test)]
pub(in crate::execution) use owner_scope::SyntheticReplayIdentity;
pub(in crate::execution) use owner_scope::{
    NativeReplayIdentity, OwnerIssuanceSeal, ReplayCorrelation, SyntheticOwnerIssuanceSeal,
    SyntheticOwnerPrecheckSeal,
};

impl<'i, 'b> AccountedNativeCounterGuard<'_, 'i, 'b> {
    pub(in crate::execution) fn finish(
        self,
    ) -> Result<AccountedNativeZeroActivity<'i, 'b>, NativeCounterError> {
        let Self { guard, claim } = self;
        let activity = guard.finish()?;
        Ok(AccountedNativeZeroActivity {
            _activity: activity,
            _claim: claim,
        })
    }
}
impl<'i> NativeCounterGuard<'_, 'i> {
    /// Close only after the synchronous native call has returned. Any overlap,
    /// counter overflow or observed interpreter activity fails closed.
    pub(in crate::execution) fn finish(
        mut self,
    ) -> Result<NativeZeroActivity<'i>, NativeCounterError> {
        for _ in 0..MAX_COUNTER_RETRIES {
            let state = self.counters.state.load(Ordering::SeqCst);
            if state & COUNTER_INVALID != 0 {
                self.counters
                    .state
                    .fetch_and(!ACTIVE_NATIVE, Ordering::SeqCst);
                self.open = false;
                return Err(NativeCounterError::Overflow);
            }
            if state != ACTIVE_NATIVE {
                self.counters
                    .state
                    .fetch_and(!ACTIVE_NATIVE, Ordering::SeqCst);
                self.open = false;
                // This is only a bounded partial observation: a still-running
                // machine activity may not yet have finished incrementing it.
                let partial = self
                    .counters
                    .snapshot()
                    .since(self.before)
                    .ok_or(NativeCounterError::Overflow)?;
                return Err(NativeCounterError::Unsettled(partial));
            }
            if self
                .counters
                .state
                .compare_exchange(ACTIVE_NATIVE, 0, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                continue;
            }
            self.open = false;
            let counts = self
                .counters
                .snapshot()
                .since(self.before)
                .ok_or(NativeCounterError::Overflow)?;
            if counts.creations != 0 || counts.starts != 0 || counts.steps != 0 {
                return Err(NativeCounterError::InterpreterActivity(counts));
            }
            let binding = self.binding.take().ok_or(NativeCounterError::Association)?;
            return Ok(NativeZeroActivity {
                counts,
                binding,
                admission_work: self.admission_work,
                owner_scope: self.owner_scope.take(),
                replay_attempts: Cell::new(0),
            });
        }
        // A changing state could not be reconciled within the bounded host
        // protocol. Invalidate before releasing this invocation's guard.
        self.counters
            .state
            .fetch_or(COUNTER_INVALID, Ordering::SeqCst);
        self.counters
            .state
            .fetch_and(!ACTIVE_NATIVE, Ordering::SeqCst);
        self.open = false;
        Err(NativeCounterError::Contended)
    }
}
impl Drop for NativeCounterGuard<'_, '_> {
    fn drop(&mut self) {
        if self.open {
            self.counters
                .state
                .fetch_and(!ACTIVE_NATIVE, Ordering::SeqCst);
        }
    }
}

/// Isolated synthetic activity for component controls; this is not an
/// authenticated carrier, validated plan, completed replay, or view seal.
#[cfg(test)]
pub(in crate::execution) fn with_test_native_activity<R>(
    f: impl FnOnce(&NativeZeroActivity<'_>) -> R,
) -> R {
    let counters = NativeCounterSet::new();
    let issuer = crate::execution::native::carrier::NonceIssuer::new(1).unwrap();
    let seal = NativeGuardSeal { _private: () };
    let activity = counters
        .begin(issuer.issue_synthetic().unwrap().bind(&seal), 1)
        .unwrap()
        .finish()
        .unwrap();
    f(&activity)
}

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static CAPTURE_ID: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum BindingError {
    AssociationRejected,
    Incomplete(Incomplete),
}

/// Synthetic interpreter-capture control only. This type cannot establish an
/// authenticated interpreter view or act as native invocation authority.
pub(in crate::execution) struct SyntheticCaptureGuard<'i> {
    nonce: crate::execution::native::carrier::BoundNonce<'i>,
    _thread_local: PhantomData<Rc<()>>,
}
/// A synthetic predecessor token for component controls; it cannot outlive
/// its actual session or its synthetic guard. It is not a semantic N1 view.
pub(in crate::execution) struct SyntheticBoundCapture<'s, 'e, 'i> {
    _guard: &'s SyntheticCaptureGuard<'i>,
    _local: LocallyValidatedSession<'s, 'e>,
    validation_work: usize,
    comparison_limits: ComparisonLimits,
}

/// One actual child from the selected invocation's pre-drain snapshot. This
/// borrows the validated capture, rather than retaining a synthetic value or
/// claiming an N1 generation, plan binding, completed replay, or view seal.
#[derive(Clone, Copy)]
pub(in crate::execution) struct ObservedConstructorChild<'b, 's, 'e, 'i> {
    _bound: &'b SyntheticBoundCapture<'s, 'e, 'i>,
    pub(in crate::execution) action_record: usize,
    pub(in crate::execution) cut_record: usize,
    pub(in crate::execution) operand_record: usize,
    pub(in crate::execution) removal_record: usize,
    pub(in crate::execution) builder_record: usize,
    pub(in crate::execution) pending_record: usize,
    pub(in crate::execution) frame: u64,
    pub(in crate::execution) record: hir::RecordId,
    pub(in crate::execution) ordinal: usize,
    pub(in crate::execution) field: hir::FieldId,
    pub(in crate::execution) nominal: hir::RangeTypeId,
    pub(in crate::execution) value: &'b i64,
}

/// Borrowed evidence of one predecessor trap and its own primary error. This
/// is not a complete N1 view: producer, operation, queue, slot and terminal
/// relationships still require the independent N1 projection and replay.
pub(in crate::execution) struct ObservedTrap<'b, 's, 'e, 'i> {
    _bound: &'b SyntheticBoundCapture<'s, 'e, 'i>,
    record: &'b Record,
    error: &'b ExecutionError,
}

/// Value facts borrowed from a verified predecessor capture. Their N1 scalar
/// pairing is fixed here; slot ownership, publication, operation identity,
/// generations and terminal relationships are separate replay obligations.
pub(in crate::execution) enum ObservedValue<'a> {
    Bool(&'a u64),
    Range {
        nominal: u32,
        bits: &'a u64,
    },
    State {
        first: &'a u64,
        second: &'a u64,
        mask: u16,
    },
}

/// An actually observed publication attempt. The referenced payload remains
/// in the bound session capture; this row alone grants no slot or work seal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct ObservedPublication {
    pub(in crate::execution) pending_record: usize,
    pub(in crate::execution) storage_cut_record: usize,
    pub(in crate::execution) result_record: usize,
    pub(in crate::execution) frame: u64,
    pub(in crate::execution) succeeded: bool,
}

pub(in crate::execution) struct ObservedPublications {
    rows: Vec<ObservedPublication>,
    work: usize,
    storage: usize,
}

/// A final predecessor frame slot, as retained in that same capture. Neither
/// a snapshot slot nor its state determines N1 generation or transfer history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum FinalSlotValue {
    None,
    Bool(bool),
    Range(hir::RangeTypeId, i64),
    Raw(i64),
    State(hir::RecordId, i64, i64),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct ObservedFinalSlot {
    pub(in crate::execution) frame: u64,
    pub(in crate::execution) place: hir::Place,
    pub(in crate::execution) state: u8,
    pub(in crate::execution) value: FinalSlotValue,
}
pub(in crate::execution) struct ObservedFinalSlots {
    rows: Vec<ObservedFinalSlot>,
    work: usize,
    storage: usize,
}
impl ObservedFinalSlots {
    pub(in crate::execution) fn rows(&self) -> &[ObservedFinalSlot] {
        &self.rows
    }
    pub(in crate::execution) fn resources(&self) -> (usize, usize) {
        (self.work, self.storage)
    }
}
impl ObservedPublications {
    pub(in crate::execution) fn rows(&self) -> &[ObservedPublication] {
        &self.rows
    }
    pub(in crate::execution) fn resources(&self) -> (usize, usize) {
        (self.work, self.storage)
    }
}

/// A primary result borrowed from this session, never from an expected row or
/// another engine. Its tag is a classification only; required N1 terminal and
/// delivery relationships still need the complete independent local proof.
pub(in crate::execution) enum ObservedPrimary<'a> {
    Returned(&'a RuntimeValue),
    RangeTrap(&'a ExecutionError),
    FuelLimit(&'a ExecutionError),
    CallDepthLimit(&'a ExecutionError),
    ExpressionDepthLimit(&'a ExecutionError),
    StorageLimit(&'a ExecutionError),
}
impl ObservedPrimary<'_> {
    pub(in crate::execution) fn tag(&self) -> u32 {
        match self {
            Self::Returned(_) => 2,
            Self::RangeTrap(_) => 3,
            Self::FuelLimit(_) => 4,
            Self::CallDepthLimit(_) => 5,
            Self::ExpressionDepthLimit(_) => 6,
            Self::StorageLimit(_) => 7,
        }
    }
}
impl ObservedTrap<'_, '_, '_, '_> {
    /// Return only values borrowed from the already checked actual record.
    pub(in crate::execution) fn actual(&self) -> Option<(hir::RangeTypeId, i64, i64, i128)> {
        let Record::Trap(ty, min, max, value) = self.record else {
            return None;
        };
        Some((*ty, *min, *max, *value))
    }
    pub(in crate::execution) fn error(&self) -> &ExecutionError {
        self.error
    }
}
impl<'i> SyntheticCaptureGuard<'i> {
    pub(in crate::execution) fn arm_synthetic(
        issued: crate::execution::native::carrier::SyntheticIssuedNonce<'i>,
        maximum_work: usize,
    ) -> Result<Self, BindingError> {
        let seal = NativeGuardSeal { _private: () };
        let issued_nonce = issued.bind(&seal);
        if issued_nonce.value() == 0 || ARMED.with(Cell::get) {
            return Err(BindingError::AssociationRejected);
        }
        let (recorded, _) = issued_nonce
            .is_recorded(maximum_work)
            .map_err(nonce_error)?;
        if !recorded {
            return Err(BindingError::AssociationRejected);
        }
        CAPTURE_ID.with(|id| id.set(0));
        ARMED.with(|armed| armed.set(true));
        Ok(Self {
            nonce: issued_nonce,
            _thread_local: PhantomData,
        })
    }

    /// Validates the actual retained session/capture with BED-035 first. A
    /// successful result is not yet an N1 projection or execution view.
    pub(in crate::execution) fn validate<'s, 'e>(
        &'s self,
        session: &'s Session<'e>,
        contract: &contract::Contract<'e>,
        expected_nonce: u64,
        limits: ComparisonLimits,
    ) -> Result<SyntheticBoundCapture<'s, 'e, 'i>, BindingError> {
        if expected_nonce == 0 || expected_nonce != self.nonce.value() || !ARMED.with(Cell::get) {
            return Err(BindingError::AssociationRejected);
        }
        if limits.records == 0
            || limits.records > 1_048_576
            || limits.nodes == 0
            || limits.nodes > 1_048_576
            || limits.work == 0
            || limits.work > 100_000_000
            || limits.storage > 268_435_456
        {
            return Err(BindingError::Incomplete(Incomplete::Admission));
        }
        let (recorded, nonce_work) = self.nonce.is_recorded(limits.work).map_err(nonce_error)?;
        if !recorded {
            return Err(BindingError::AssociationRejected);
        }
        {
            let held = session
                .machine()
                .observation
                .try_borrow()
                .map_err(|_| BindingError::Incomplete(Incomplete::UncoveredState))?;
            let capture = std::cell::Ref::filter_map(held, |observation| observation.as_ref())
                .map_err(|_| BindingError::AssociationRejected)?;
            let ptr = capture.records.as_ptr() as usize;
            let bound = CAPTURE_ID.with(Cell::get);
            if ptr == 0 || (bound != 0 && bound != ptr) {
                return Err(BindingError::AssociationRejected);
            }
            if session.machine().n1_observation_failed.get() {
                return Err(BindingError::Incomplete(
                    capture.incomplete.unwrap_or(Incomplete::UncoveredState),
                ));
            }
            if bound == 0 {
                return Err(BindingError::AssociationRejected);
            }
            if !matches!(capture.records.first(), Some(Record::Meta(Part::N1Marker, marker))
                if *marker == [1, 0, 0, 0, 0, 0, 0, 0])
            {
                return Err(BindingError::Incomplete(Incomplete::InvalidState));
            }
        }
        let remaining = limits
            .work
            .checked_sub(nonce_work)
            .filter(|work| *work > 0)
            .ok_or(BindingError::Incomplete(Incomplete::Work))?;
        let local = compare::validate_single(
            session,
            contract,
            ComparisonLimits {
                work: remaining,
                ..limits
            },
        )
        .map_err(BindingError::Incomplete)?;
        let validation_work = nonce_work
            .checked_add(local.n1_validation_work)
            .ok_or(BindingError::Incomplete(Incomplete::Work))?;
        Ok(SyntheticBoundCapture {
            _guard: self,
            _local: local,
            validation_work,
            comparison_limits: limits,
        })
    }
}

fn nonce_error(error: crate::execution::native::carrier::NonceError) -> BindingError {
    use crate::execution::native::carrier::NonceError;
    match error {
        NonceError::Work => BindingError::Incomplete(Incomplete::Work),
        _ => BindingError::Incomplete(Incomplete::Authority),
    }
}
impl Drop for SyntheticCaptureGuard<'_> {
    fn drop(&mut self) {
        ARMED.with(|armed| armed.set(false));
        CAPTURE_ID.with(|id| id.set(0));
    }
}

/// Called once on the freshly allocated real capture, before its first cut.
pub(super) fn mark_capture(capture: &mut Capture) {
    if !ARMED.with(Cell::get) {
        return;
    }
    if capture.incomplete.is_some()
        || capture.records.capacity() == 0
        || CAPTURE_ID.with(Cell::get) != 0
    {
        capture.fail(Incomplete::Authority);
        return;
    }
    CAPTURE_ID.with(|id| id.set(capture.records.as_ptr() as usize));
    capture.row(Part::N1Marker, &[1, 0, 0, 0, 0, 0, 0, 0]);
}

/// Capture a task only after the machine has actually appended it. This
/// test-only evidence never changes the task, its logical charge, or whether
/// the production enqueue succeeds. An incomplete capture stays incomplete.
pub(in crate::execution::machine) fn record_queue_push(
    observation: &std::cell::RefCell<Option<Capture>>,
    failed: &Cell<bool>,
    task: &Task<'_>,
) {
    if !ARMED.with(Cell::get) {
        return;
    }
    let Ok(mut held) = observation.try_borrow_mut() else {
        failed.set(true);
        return;
    };
    let Some(capture) = held.as_mut() else {
        failed.set(true);
        return;
    };
    if CAPTURE_ID.with(Cell::get) != capture.records.as_ptr() as usize
        || capture.records.capacity() == 0
    {
        failed.set(true);
        capture.fail(Incomplete::Authority);
        return;
    }
    capture.row(Part::N1QueuePush, &[1]);
    write_task_origin(capture, task);
    capture.task(task);
    capture.row(Part::N1QueueEnd, &[1]);
    if capture.incomplete.is_some() {
        failed.set(true);
    }
}

/// Record a selected or snapshotted task's real private origin immediately
/// before its existing descriptor. Local validation reconciles both against
/// that task's actual post-push origin before it can issue a local token.
pub(super) fn record_task_origin(capture: &mut Capture, failed: &Cell<bool>, task: &Task<'_>) {
    if !ARMED.with(Cell::get) {
        return;
    }
    if CAPTURE_ID.with(Cell::get) != capture.records.as_ptr() as usize
        || capture.records.capacity() == 0
    {
        failed.set(true);
        capture.fail(Incomplete::Authority);
        return;
    }
    write_task_origin(capture, task);
    if capture.incomplete.is_some() {
        failed.set(true);
    }
}

fn write_task_origin(capture: &mut Capture, task: &Task<'_>) {
    let tag = match task.origin.kind {
        OriginKind::FunctionBoundary => 1,
        OriginKind::Statement => 2,
        OriginKind::If => 3,
        OriginKind::While => 4,
        _ => {
            capture.fail(Incomplete::UncoveredState);
            return;
        }
    };
    let origin = task.origin.span;
    let expression = task.expression;
    capture.row(
        Part::N1TaskOriginA,
        &[
            1,
            tag,
            origin.line as u64,
            origin.column as u64,
            origin.start as u64,
            origin.end as u64,
            u64::from(expression.is_some()),
            0,
        ],
    );
    let (line, column, start, end) = expression.map_or((0, 0, 0, 0), |span| {
        (
            span.line as u64,
            span.column as u64,
            span.start as u64,
            span.end as u64,
        )
    });
    capture.row(Part::N1TaskOriginB, &[1, line, column, start, end, 0, 0, 0]);
}

fn read_task_origin(
    first: Record,
    second: Record,
) -> Result<(OriginKind, Span, Option<Span>), Incomplete> {
    let (Record::Meta(Part::N1TaskOriginA, a), Record::Meta(Part::N1TaskOriginB, b)) =
        (first, second)
    else {
        return Err(Incomplete::InvalidState);
    };
    if a[0] != 1
        || a[6] > 1
        || a[7] != 0
        || b[0] != 1
        || b[5..] != [0, 0, 0]
        || (a[6] == 0 && b[1..5] != [0, 0, 0, 0])
    {
        return Err(Incomplete::InvalidState);
    }
    let kind = match a[1] {
        1 => OriginKind::FunctionBoundary,
        2 => OriginKind::Statement,
        3 => OriginKind::If,
        4 => OriginKind::While,
        _ => return Err(Incomplete::InvalidState),
    };
    let span = |line: u64, column: u64, start: u64, end: u64| -> Result<Span, Incomplete> {
        Ok(Span {
            line: usize::try_from(line).map_err(|_| Incomplete::InvalidState)?,
            column: usize::try_from(column).map_err(|_| Incomplete::InvalidState)?,
            start: usize::try_from(start).map_err(|_| Incomplete::InvalidState)?,
            end: usize::try_from(end).map_err(|_| Incomplete::InvalidState)?,
        })
    };
    Ok((
        kind,
        span(a[2], a[3], a[4], a[5])?,
        if a[6] == 1 {
            Some(span(b[1], b[2], b[3], b[4])?)
        } else {
            None
        },
    ))
}

/// Fixed, allocation-free image of an actual supported predecessor slot or
/// operand. It carries no owned Bowfin payload and grants no replay authority.
#[derive(Clone, Copy)]
pub(in crate::execution::machine) struct SlotImage {
    state: u64,
    value: [u64; 5],
}

pub(in crate::execution::machine) fn absent_slot_image() -> Option<SlotImage> {
    Some(SlotImage {
        state: 255,
        value: [0, u32::MAX as u64, 0, 0, 0],
    })
}

pub(in crate::execution::machine) fn value_slot_image(value: &Value) -> Option<SlotImage> {
    let value = match value {
        Value::Public(RuntimeValue::Bool(value)) => [1, 0xffff_fffe, 0, u64::from(*value), 0],
        Value::Public(RuntimeValue::Range(value)) => {
            [2, value.ty.0 as u64, 0, value.value as u64, 0]
        }
        Value::Raw(value) => [2, 0xffff_fffd, 0, *value as u64, 0],
        Value::Public(RuntimeValue::Record { record, fields })
            if record.0 == 0 && fields.len() == 2 =>
        {
            let mut values = [0u64; 2];
            let mut mask = 0u64;
            for (field, value) in fields {
                if field.0 >= 2 || value.ty.0 != field.0 || mask & (1 << field.0) != 0 {
                    return None;
                }
                values[field.0] = value.value as u64;
                mask |= 1 << field.0;
            }
            if mask != 3 {
                return None;
            }
            [3, 0x8000_0000, mask, values[0], values[1]]
        }
        _ => return None,
    };
    Some(SlotImage { state: 1, value })
}

pub(in crate::execution::machine) fn snapshot_slot(slot: &Slot) -> Option<SlotImage> {
    match slot {
        Slot::Available(value) => value_slot_image(value),
        Slot::Uninitialized => Some(SlotImage {
            state: 0,
            value: [0, u32::MAX as u64, 0, 0, 0],
        }),
        Slot::Vacant => Some(SlotImage {
            state: 2,
            value: [0, u32::MAX as u64, 0, 0, 0],
        }),
        Slot::Transferred => Some(SlotImage {
            state: 3,
            value: [0, u32::MAX as u64, 0, 0, 0],
        }),
        Slot::Cleaned => Some(SlotImage {
            state: 4,
            value: [0, u32::MAX as u64, 0, 0, 0],
        }),
        Slot::Replacing => Some(SlotImage {
            state: 5,
            value: [0, u32::MAX as u64, 0, 0, 0],
        }),
    }
}

/// Write a three-row post-success observation. Errors are evidence-only and
/// never alter the predecessor action. `detail` is tag-specific: a field ID
/// for tag 5, an argument's source value-stack index for tag 6, else ABSENT.
pub(in crate::execution::machine) fn record_slot_transition(
    observation: &std::cell::RefCell<Option<Capture>>,
    failed: &Cell<bool>,
    tag: u64,
    frame: Option<u64>,
    place: Option<Place>,
    operand_index: Option<usize>,
    detail: Option<u64>,
    before: Option<SlotImage>,
    after: Option<SlotImage>,
) {
    if !ARMED.with(Cell::get) {
        return;
    }
    let Ok(mut held) = observation.try_borrow_mut() else {
        failed.set(true);
        return;
    };
    let Some(capture) = held.as_mut() else {
        failed.set(true);
        return;
    };
    if CAPTURE_ID.with(Cell::get) != capture.records.as_ptr() as usize
        || capture.records.capacity() == 0
    {
        failed.set(true);
        capture.fail(Incomplete::Authority);
        return;
    }
    let (Some(before), Some(after)) = (before, after) else {
        failed.set(true);
        capture.fail(Incomplete::UncoveredState);
        return;
    };
    let (place_kind, place_id) = match (place, operand_index) {
        (Some(Place::Parameter(id)), None) => (1, id.0 as u64),
        (Some(Place::Local(id)), None) => (2, id.0 as u64),
        (None, Some(index)) => (0, index as u64),
        _ => {
            failed.set(true);
            capture.fail(Incomplete::InvalidState);
            return;
        }
    };
    capture.row(
        Part::N1SlotTransition,
        &[
            1,
            tag,
            frame.unwrap_or(ABSENT),
            place_kind,
            place_id,
            detail.unwrap_or(ABSENT),
            before.state,
            after.state,
        ],
    );
    capture.row(
        Part::N1SlotBefore,
        &[
            1,
            before.value[0],
            before.value[1],
            before.value[2],
            before.value[3],
            before.value[4],
            0,
            0,
        ],
    );
    capture.row(
        Part::N1SlotAfter,
        &[
            1,
            after.value[0],
            after.value[1],
            after.value[2],
            after.value[3],
            after.value[4],
            0,
            0,
        ],
    );
    if capture.incomplete.is_some() {
        failed.set(true);
    }
}

/// Records the actual just-written builder field while that local exists.
/// Failure affects evidence completeness only, never the interpreter operation.
pub(in crate::execution::machine) fn record_builder(
    observation: &std::cell::RefCell<Option<Capture>>,
    failed: &Cell<bool>,
    frame: u64,
    record: hir::RecordId,
    fields: &[(hir::FieldId, RangeValue)],
) {
    if !ARMED.with(Cell::get) {
        return;
    }
    let Ok(mut held) = observation.try_borrow_mut() else {
        failed.set(true);
        return;
    };
    let Some(capture) = held.as_mut() else {
        failed.set(true);
        return;
    };
    if CAPTURE_ID.with(Cell::get) != capture.records.as_ptr() as usize
        || capture.records.capacity() == 0
        || !(1..=2).contains(&fields.len())
    {
        failed.set(true);
        capture.fail(Incomplete::Authority);
        return;
    }
    let mut mask = 0u64;
    for (id, _) in fields {
        if id.0 >= 2 || mask & (1 << id.0) != 0 {
            capture.fail(Incomplete::InvalidState);
            failed.set(true);
            return;
        }
        mask |= 1 << id.0;
    }
    let (field, value) = &fields[fields.len() - 1];
    capture.row(
        Part::N1Builder,
        &[
            1,
            frame,
            record.0 as u64,
            field.0 as u64,
            value.ty.0 as u64,
            value.value as u64,
            fields.len() as u64,
            mask,
        ],
    );
    if capture.incomplete.is_some() {
        failed.set(true);
    }
}

/// Records an ordinary payload actually held by Machine::value immediately
/// before its fallible storage cut. This is prospective publication evidence,
/// not a claim that the value was retained or delivered after that cut.
pub(in crate::execution::machine) fn record_pending(
    observation: &std::cell::RefCell<Option<Capture>>,
    failed: &Cell<bool>,
    frame: Option<u64>,
    value: Option<&Value>,
) {
    if !ARMED.with(Cell::get) {
        return;
    }
    let Ok(mut held) = observation.try_borrow_mut() else {
        failed.set(true);
        return;
    };
    let Some(capture) = held.as_mut() else {
        failed.set(true);
        return;
    };
    if CAPTURE_ID.with(Cell::get) != capture.records.as_ptr() as usize
        || capture.records.capacity() == 0
    {
        failed.set(true);
        capture.fail(Incomplete::Authority);
        return;
    }
    let (kind, nominal, first, second, mask) = match value {
        Some(Value::Public(RuntimeValue::Bool(value))) => {
            (1, ABSENT, if *value { 1 } else { 0 }, 0, 0)
        }
        Some(Value::Public(RuntimeValue::Range(value))) => {
            (2, value.ty.0 as u64, value.value as u64, 0, 0)
        }
        Some(Value::Raw(value)) => (3, ABSENT, *value as u64, 0, 0),
        Some(Value::Public(RuntimeValue::Record { record, fields })) if fields.len() == 2 => {
            let (mut first, mut second, mut mask) = (0u64, 0u64, 0u64);
            for (field, value) in fields {
                if field.0 >= 2 || mask & (1 << field.0) != 0 || value.ty.0 != field.0 {
                    capture.fail(Incomplete::InvalidState);
                    failed.set(true);
                    return;
                }
                mask |= 1 << field.0;
                if field.0 == 0 {
                    first = value.value as u64;
                } else {
                    second = value.value as u64;
                }
            }
            if mask != 3 {
                capture.fail(Incomplete::InvalidState);
                failed.set(true);
                return;
            }
            (4, record.0 as u64, first, second, mask)
        }
        _ => {
            capture.fail(Incomplete::UncoveredState);
            failed.set(true);
            return;
        }
    };
    capture.row(
        Part::N1Pending,
        &[
            1,
            frame.unwrap_or(ABSENT),
            kind,
            nominal,
            first,
            second,
            mask,
            0,
        ],
    );
    if capture.incomplete.is_some() {
        failed.set(true);
    }
}

/// Records the actual result of the publication reserve before its result is
/// propagated or the payload is published. It never changes that result.
pub(in crate::execution::machine) fn record_value_cut(
    observation: &std::cell::RefCell<Option<Capture>>,
    failed: &Cell<bool>,
    frame: Option<u64>,
    succeeded: bool,
) {
    if !ARMED.with(Cell::get) {
        return;
    }
    let Ok(mut held) = observation.try_borrow_mut() else {
        failed.set(true);
        return;
    };
    let Some(capture) = held.as_mut() else {
        failed.set(true);
        return;
    };
    if CAPTURE_ID.with(Cell::get) != capture.records.as_ptr() as usize
        || capture.records.capacity() == 0
    {
        failed.set(true);
        capture.fail(Incomplete::Authority);
        return;
    }
    capture.row(
        Part::N1ValueCut,
        &[
            1,
            frame.unwrap_or(ABSENT),
            if succeeded { 1 } else { 0 },
            0,
            0,
            0,
            0,
            0,
        ],
    );
    if capture.incomplete.is_some() {
        failed.set(true);
    }
}

/// A directly observed predecessor cut, without assigning it an N1 work,
/// slot, or activation identity. Resolving those relations is a separate
/// mandatory validation; this partial projection cannot construct a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum ObservedCutKind {
    Start,
    Fuel,
    Storage(usize),
    Depth,
    ExpressionDepth(usize),
    Transition,
    Final,
}
#[derive(Clone, Copy, Debug)]
pub(in crate::execution) struct ObservedCut {
    pub(in crate::execution) record_index: usize,
    pub(in crate::execution) kind: ObservedCutKind,
    pub(in crate::execution) fuel_observed: u64,
    pub(in crate::execution) frame_count: usize,
    pub(in crate::execution) value_count: usize,
    pub(in crate::execution) task_count: usize,
    pub(in crate::execution) origin: Span,
    /// Explicit N1 ABI tag taken from this cut's retained `OriginKind`.
    pub(in crate::execution) origin_tag: u32,
    pub(in crate::execution) expression: Option<Span>,
    pub(in crate::execution) terminal: bool,
    pub(in crate::execution) limits: ExecutionLimits,
    pub(in crate::execution) actual_storage: usize,
}
pub(in crate::execution) struct ObservedCuts {
    rows: Vec<ObservedCut>,
    work: usize,
    storage: usize,
}

/// Final facts derived from one retained and already locally validated
/// predecessor capture. This is not an N1 view or a terminal-ancestor proof.
pub(in crate::execution) struct ObservedTerminal<'b, 's, 'e, 'i> {
    _bound: &'b SyntheticBoundCapture<'s, 'e, 'i>,
    pub(in crate::execution) final_cut: ObservedCut,
    /// Innermost frame in the actual final predecessor snapshot. This is a
    /// state fact, not an inferred N1 stopped-operation or header identity.
    pub(in crate::execution) final_frame: Option<ObservedFinalFrame>,
    pub(in crate::execution) primary_tag: u32,
    pub(in crate::execution) failed_cut: Option<ObservedCut>,
    /// Includes the prospective size of a failed reserve, exactly as the
    /// predecessor's max-storage observation is updated before its guard.
    pub(in crate::execution) attempted_storage_high: usize,
    /// FA4 folds only successful same-session depth gates. These fields are
    /// partial observation facts, not a queue, terminal-ancestor or view seal.
    pub(in crate::execution) successful_call_depth_max: u32,
    pub(in crate::execution) successful_expression_depth_max: u32,
    pub(in crate::execution) work: usize,
    pub(in crate::execution) storage: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct ObservedFinalFrame {
    pub(in crate::execution) raw_frame: u64,
    pub(in crate::execution) function: FunctionId,
    pub(in crate::execution) block: BasicBlockId,
    pub(in crate::execution) statement: usize,
    pub(in crate::execution) parent_frame: Option<u64>,
}
impl ObservedCuts {
    pub(in crate::execution) fn rows(&self) -> &[ObservedCut] {
        &self.rows
    }
    pub(in crate::execution) fn resources(&self) -> (usize, usize) {
        (self.work, self.storage)
    }
}

/// An actual selected predecessor task. This is evidence that the task was
/// observed, not evidence that its fuel/depth/storage cut passed or that it
/// produced a value. It does not itself assign an N1 dynamic work ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum ObservedTaskKind {
    Drive,
    Eval {
        expression: usize,
        depth: u64,
    },
    Binary {
        operation: hir::BinaryOp,
        ty: hir::ExprType,
    },
    ShortCircuit {
        operation: hir::BinaryOp,
        right_expression: usize,
        depth: u64,
    },
    Record {
        record: hir::RecordId,
        fields: [(hir::FieldId, usize); 2],
    },
    Invoke {
        function: FunctionId,
        arguments: u64,
        callsite: Span,
    },
    Commit {
        frame: u64,
        place: hir::Place,
        field: Option<(hir::RecordId, hir::FieldId)>,
    },
    Select {
        yes: BasicBlockId,
        no: BasicBlockId,
    },
    Return,
}
/// Scalar operands from the latest actual snapshot, not reconstructed from
/// an expected result. `Other` is retained for values outside this slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum ObservedOperand {
    Bool(bool),
    Range(hir::RangeTypeId, i64),
    Raw(i64),
    Other,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct ObservedTask {
    pub(in crate::execution) record_index: usize,
    /// The actual post-push record for this exact selected descriptor.
    pub(in crate::execution) enqueued_record: usize,
    /// Selected task whose actual execution appended this task; None is the
    /// root-start path before any task selection.
    pub(in crate::execution) enqueued_by_task_record: Option<usize>,
    pub(in crate::execution) origin_kind: OriginKind,
    pub(in crate::execution) origin_span: Span,
    pub(in crate::execution) expression_span: Option<Span>,
    pub(in crate::execution) frame: u64,
    pub(in crate::execution) function: FunctionId,
    pub(in crate::execution) block: BasicBlockId,
    pub(in crate::execution) statement: usize,
    pub(in crate::execution) parent_frame: Option<u64>,
    pub(in crate::execution) kind: ObservedTaskKind,
    pub(in crate::execution) operand_count: usize,
    pub(in crate::execution) top_operands: [Option<ObservedOperand>; 2],
}
pub(in crate::execution) struct ObservedTasks {
    rows: Vec<ObservedTask>,
    work: usize,
    storage: usize,
}
impl ObservedTasks {
    pub(in crate::execution) fn rows(&self) -> &[ObservedTask] {
        &self.rows
    }
    pub(in crate::execution) fn iter(&self) -> std::slice::Iter<'_, ObservedTask> {
        self.rows.iter()
    }
    pub(in crate::execution) fn resources(&self) -> (usize, usize) {
        (self.work, self.storage)
    }
}

/// One successful push from the retained interpreter capture, including
/// pushes that never become selected because the invocation terminates.
/// The frame and origin belong to the actual descriptor at enqueue time.
/// A Drive's future source cursor and N1 work identity require independent
/// correspondence with the admitted plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct ObservedEnqueue {
    pub(in crate::execution) record_index: usize,
    pub(in crate::execution) enqueued_by_task_record: Option<usize>,
    pub(in crate::execution) frame: u64,
    pub(in crate::execution) kind: ObservedTaskKind,
    pub(in crate::execution) origin_kind: OriginKind,
    pub(in crate::execution) origin_span: Span,
    pub(in crate::execution) expression_span: Option<Span>,
}
pub(in crate::execution) struct ObservedEnqueues {
    rows: Vec<ObservedEnqueue>,
    work: usize,
    storage: usize,
}
impl ObservedEnqueues {
    pub(in crate::execution) fn rows(&self) -> &[ObservedEnqueue] {
        &self.rows
    }
    pub(in crate::execution) fn resources(&self) -> (usize, usize) {
        (self.work, self.storage)
    }
}

#[derive(Clone, Copy)]
struct ObservedFrame {
    id: u64,
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
    parent: Option<u64>,
}
#[derive(Clone, Copy)]
struct SnapshotFrame {
    frame: ObservedFrame,
    record: usize,
}

/// Activation correspondence derived only from first-observed actual frame
/// snapshots. This is not by itself an entry/leave or terminal-chain proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct ObservedActivation {
    pub(in crate::execution) raw_frame: u64,
    pub(in crate::execution) parent_frame: Option<u64>,
    pub(in crate::execution) function: FunctionId,
    pub(in crate::execution) activation: u32,
    pub(in crate::execution) first_record: usize,
    /// Actual position in the final retained frame snapshot, if still live.
    /// This does not by itself prove an N1 terminal leave event.
    pub(in crate::execution) final_depth: Option<usize>,
}
pub(in crate::execution) struct ObservedActivations {
    rows: Vec<ObservedActivation>,
    work: usize,
    storage: usize,
}
impl ObservedActivations {
    pub(in crate::execution) fn rows(&self) -> &[ObservedActivation] {
        &self.rows
    }
    pub(in crate::execution) fn resources(&self) -> (usize, usize) {
        (self.work, self.storage)
    }
}

fn task_record(
    records: &[Record],
    cursor: &mut usize,
    work: &mut usize,
) -> Result<Record, Incomplete> {
    *work = work.checked_sub(1).ok_or(Incomplete::Work)?;
    let record = records
        .get(*cursor)
        .copied()
        .ok_or(Incomplete::InvalidState)?;
    *cursor = cursor.checked_add(1).ok_or(Incomplete::Work)?;
    Ok(record)
}
fn task_words_are_shaped(words: &[u64; 8], used: usize) -> bool {
    used <= words.len() && words[used..].iter().all(|word| *word == ABSENT)
}

// The selected task and enqueue evidence use the same raw descriptor grammar.
// This parser preserves all task operands and checks the descriptor end.
fn observed_task_kind(
    records: &[Record],
    cursor: &mut usize,
    work: &mut usize,
) -> Result<ObservedTaskKind, Incomplete> {
    let Record::Meta(Part::Task, words) = task_record(records, cursor, work)? else {
        return Err(Incomplete::InvalidState);
    };
    let kind = match words[0] {
        0 if task_words_are_shaped(&words, 1) => ObservedTaskKind::Drive,
        1 if task_words_are_shaped(&words, 2) => {
            let Record::Expression(expression) = task_record(records, cursor, work)? else {
                return Err(Incomplete::InvalidState);
            };
            ObservedTaskKind::Eval {
                expression,
                depth: words[1],
            }
        }
        7 if task_words_are_shaped(&words, 1) => {
            let Record::Binary(operation) = task_record(records, cursor, work)? else {
                return Err(Incomplete::InvalidState);
            };
            let Record::ExprType(ty) = task_record(records, cursor, work)? else {
                return Err(Incomplete::InvalidState);
            };
            ObservedTaskKind::Binary { operation, ty }
        }
        8 if task_words_are_shaped(&words, 2) => {
            let Record::Binary(operation) = task_record(records, cursor, work)? else {
                return Err(Incomplete::InvalidState);
            };
            let Record::Expression(right_expression) = task_record(records, cursor, work)? else {
                return Err(Incomplete::InvalidState);
            };
            ObservedTaskKind::ShortCircuit {
                operation,
                right_expression,
                depth: words[1],
            }
        }
        9 if task_words_are_shaped(&words, 2) => {
            let record =
                hir::RecordId(usize::try_from(words[1]).map_err(|_| Incomplete::InvalidState)?);
            let mut fields = [(hir::FieldId(0), 0usize); 2];
            for field in &mut fields {
                let Record::Meta(Part::Initializer, field_words) =
                    task_record(records, cursor, work)?
                else {
                    return Err(Incomplete::InvalidState);
                };
                if !task_words_are_shaped(&field_words, 1) {
                    return Err(Incomplete::InvalidState);
                }
                let Record::Expression(expression) = task_record(records, cursor, work)? else {
                    return Err(Incomplete::InvalidState);
                };
                *field = (
                    hir::FieldId(
                        usize::try_from(field_words[0]).map_err(|_| Incomplete::InvalidState)?,
                    ),
                    expression,
                );
            }
            if task_record(records, cursor, work)? != Record::End {
                return Err(Incomplete::InvalidState);
            }
            ObservedTaskKind::Record { record, fields }
        }
        10 if task_words_are_shaped(&words, 3) => {
            let Record::CallSite(callsite) = task_record(records, cursor, work)? else {
                return Err(Incomplete::InvalidState);
            };
            ObservedTaskKind::Invoke {
                function: FunctionId(
                    usize::try_from(words[1]).map_err(|_| Incomplete::InvalidState)?,
                ),
                arguments: words[2],
                callsite,
            }
        }
        11 if task_words_are_shaped(&words, 1) => {
            let Record::Destination(frame, place, field) = task_record(records, cursor, work)?
            else {
                return Err(Incomplete::InvalidState);
            };
            ObservedTaskKind::Commit {
                frame,
                place,
                field,
            }
        }
        13 if task_words_are_shaped(&words, 3) => ObservedTaskKind::Select {
            yes: BasicBlockId(usize::try_from(words[1]).map_err(|_| Incomplete::InvalidState)?),
            no: BasicBlockId(usize::try_from(words[2]).map_err(|_| Incomplete::InvalidState)?),
        },
        14 if task_words_are_shaped(&words, 1) => ObservedTaskKind::Return,
        _ => return Err(Incomplete::UncoveredState),
    };
    if task_record(records, cursor, work)? != Record::End {
        return Err(Incomplete::InvalidState);
    }
    Ok(kind)
}

// This checks indices only; values remain borrowed from the actual capture.
// The caller charges at least records.len() work before calling it.
fn predrain_operands_end(
    records: &[Record],
    cut: usize,
    operands: [usize; 2],
) -> Result<usize, Incomplete> {
    if !matches!(records.get(cut), Some(Record::Cut(Cut::Storage(_), ..))) {
        return Err(Incomplete::InvalidState);
    }
    let start = cut.checked_add(1).ok_or(Incomplete::Work)?;
    let mut tail = [None, None];
    for (index, record) in records.iter().enumerate().skip(start) {
        match record {
            Record::Accounting(_, Some(_)) => {
                if tail != [Some(operands[0]), Some(operands[1])] {
                    return Err(Incomplete::InvalidState);
                }
                return Ok(index);
            }
            Record::Accounting(_, None) | Record::Cut(..) | Record::Executing => {
                return Err(Incomplete::InvalidState)
            }
            Record::Operand => {
                tail[0] = tail[1];
                tail[1] = Some(index);
            }
            _ => {}
        }
    }
    Err(Incomplete::InvalidState)
}

// The actual prospective record is a post-construction cross-check only. It
// cannot supply a missing child or establish successful publication.
fn constructor_pending_matches(record: &Record, frame: u64, nominal: u64, bits: [u64; 2]) -> bool {
    matches!(record, Record::Meta(Part::N1Pending, words)
        if *words == [1, frame, 4, nominal, bits[0], bits[1], 3, 0])
}

impl<'s, 'e, 'i> SyntheticBoundCapture<'s, 'e, 'i> {
    pub(in crate::execution) fn contract(&self) -> &contract::Contract<'e> {
        self._local.session.contract
    }
    /// Cost already charged to produce this local token, including retained
    /// projection-index storage, so later projections share the same budget.
    pub(in crate::execution) fn resources(&self) -> (usize, usize) {
        (self.validation_work, self._local.n1_retained_storage)
    }
    pub(in crate::execution) fn comparison_limits(&self) -> ComparisonLimits {
        self.comparison_limits
    }
    /// Conservative work charge for an `observed_value` index lookup.
    pub(in crate::execution) fn projection_index_len(&self) -> usize {
        self._local.n1_indices.len()
    }

    /// Preserve actual pending/storage/result linkage from one locally checked
    /// capture. Local validation has already checked publication snapshots;
    /// an N1 projection must still bind each row to work and slot transitions.
    pub(in crate::execution) fn project_publications(
        &self,
        maximum_rows: usize,
        maximum_work: usize,
        maximum_storage: usize,
    ) -> Result<ObservedPublications, Incomplete> {
        if maximum_rows == 0
            || maximum_rows > 1_048_576
            || maximum_work == 0
            || maximum_work > 100_000_000
            || maximum_storage > 268_435_456
        {
            return Err(Incomplete::Admission);
        }
        let records = &self._local.capture.records;
        let mut work = maximum_work;
        let mut count = 0usize;
        for record in records {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            if matches!(record, Record::Meta(Part::N1Pending, _)) {
                count = count.checked_add(1).ok_or(Incomplete::Work)?;
                if count > maximum_rows {
                    return Err(Incomplete::Records);
                }
            }
        }
        let needed = count
            .checked_mul(std::mem::size_of::<ObservedPublication>())
            .ok_or(Incomplete::Work)?;
        if needed > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut rows = Vec::new();
        rows.try_reserve_exact(count)
            .map_err(|_| Incomplete::Allocation)?;
        let storage = rows
            .capacity()
            .checked_mul(std::mem::size_of::<ObservedPublication>())
            .ok_or(Incomplete::Work)?;
        if storage > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut pending = None;
        for (index, record) in records.iter().enumerate() {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            match *record {
                Record::Meta(Part::N1Pending, words) => {
                    if pending.is_some() || words[0] != 1 || words[1] == ABSENT || words[7] != 0 {
                        return Err(Incomplete::InvalidState);
                    }
                    let cut = index.checked_add(1).ok_or(Incomplete::Work)?;
                    if !matches!(records.get(cut), Some(Record::Cut(Cut::Storage(_), ..))) {
                        return Err(Incomplete::InvalidState);
                    }
                    pending = Some((index, cut, words[1]));
                }
                Record::Meta(Part::N1ValueCut, words) => {
                    let (pending_record, storage_cut_record, frame) =
                        pending.take().ok_or(Incomplete::InvalidState)?;
                    if words[0] != 1
                        || words[1] != frame
                        || words[2] > 1
                        || words[3..].iter().any(|word| *word != 0)
                        || index <= storage_cut_record
                    {
                        return Err(Incomplete::InvalidState);
                    }
                    rows.push(ObservedPublication {
                        pending_record,
                        storage_cut_record,
                        result_record: index,
                        frame,
                        succeeded: words[2] == 1,
                    });
                }
                Record::Executing if pending.is_some() => return Err(Incomplete::InvalidState),
                _ => (),
            }
        }
        if pending.is_some() || rows.len() != count {
            return Err(Incomplete::InvalidState);
        }
        Ok(ObservedPublications {
            rows,
            work: maximum_work - work,
            storage,
        })
    }

    /// Read the final snapshot's actual frame slots; do not infer a generation,
    /// a previous owner, a transfer, or a successful terminal outcome.
    pub(in crate::execution) fn project_final_slots(
        &self,
        maximum_rows: usize,
        maximum_work: usize,
        maximum_storage: usize,
    ) -> Result<ObservedFinalSlots, Incomplete> {
        if maximum_rows == 0
            || maximum_rows > 1_048_576
            || maximum_work == 0
            || maximum_work > 100_000_000
            || maximum_storage > 268_435_456
        {
            return Err(Incomplete::Admission);
        }
        let records = &self._local.capture.records;
        let mut work = maximum_work;
        let mut start = None;
        let mut end = None;
        let mut count = 0usize;
        for (index, record) in records.iter().enumerate() {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            match *record {
                Record::Cut(Cut::Final, ..) => {
                    if start.replace(index).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
                Record::Slot(..) if start.is_some() && end.is_none() => {
                    count = count.checked_add(1).ok_or(Incomplete::Work)?;
                    if count > maximum_rows {
                        return Err(Incomplete::Records);
                    }
                }
                Record::Accounting(..) if start.is_some() && end.is_none() => end = Some(index),
                _ => (),
            }
        }
        let start = start.ok_or(Incomplete::InvalidState)?;
        let end = end.ok_or(Incomplete::InvalidState)?;
        let needed = count
            .checked_mul(std::mem::size_of::<ObservedFinalSlot>())
            .ok_or(Incomplete::Work)?;
        if needed > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut rows = Vec::new();
        rows.try_reserve_exact(count)
            .map_err(|_| Incomplete::Allocation)?;
        let storage = rows
            .capacity()
            .checked_mul(std::mem::size_of::<ObservedFinalSlot>())
            .ok_or(Incomplete::Work)?;
        if storage > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut cursor = start + 1;
        let mut frame = None;
        let ranges = self.contract().executable.program.ranges();
        let valid_range = |id: hir::RangeTypeId, value: i64| {
            ranges
                .get(id.0)
                .is_some_and(|range| range.id == id && value >= range.min && value <= range.max)
        };
        while cursor < end {
            let record = task_record(records, &mut cursor, &mut work)?;
            match record {
                Record::Frame(id, ..) => frame = Some(id),
                Record::Slot(place, state) => {
                    let frame = frame.ok_or(Incomplete::InvalidState)?;
                    if state > 5 {
                        return Err(Incomplete::InvalidState);
                    }
                    let value = if state != 1 {
                        FinalSlotValue::None
                    } else {
                        match task_record(records, &mut cursor, &mut work)? {
                            Record::Bool(value) => FinalSlotValue::Bool(value),
                            Record::Range(id, value) if id.0 <= 2 && valid_range(id, value) => {
                                FinalSlotValue::Range(id, value)
                            }
                            Record::Raw(value) => FinalSlotValue::Raw(value),
                            Record::Meta(Part::Record, words)
                                if words[0] == 0
                                    && words[2] == 0
                                    && words[3..].iter().all(|word| *word == ABSENT) =>
                            {
                                let mut fields = [0i64; 2];
                                for (ordinal, field) in fields.iter_mut().enumerate() {
                                    let Record::Meta(Part::Field, field_words) =
                                        task_record(records, &mut cursor, &mut work)?
                                    else {
                                        return Err(Incomplete::InvalidState);
                                    };
                                    if field_words[0] != ordinal as u64
                                        || field_words[1..].iter().any(|word| *word != ABSENT)
                                    {
                                        return Err(Incomplete::InvalidState);
                                    }
                                    let Record::Range(id, value) =
                                        task_record(records, &mut cursor, &mut work)?
                                    else {
                                        return Err(Incomplete::InvalidState);
                                    };
                                    if id.0 != ordinal || !valid_range(id, value) {
                                        return Err(Incomplete::InvalidState);
                                    }
                                    *field = value;
                                }
                                if task_record(records, &mut cursor, &mut work)? != Record::End {
                                    return Err(Incomplete::InvalidState);
                                }
                                FinalSlotValue::State(hir::RecordId(0), fields[0], fields[1])
                            }
                            _ => return Err(Incomplete::UncoveredState),
                        }
                    };
                    rows.push(ObservedFinalSlot {
                        frame,
                        place,
                        state,
                        value,
                    });
                }
                _ => (),
            }
        }
        if cursor != end || rows.len() != count {
            return Err(Incomplete::InvalidState);
        }
        Ok(ObservedFinalSlots {
            rows,
            work: maximum_work - work,
            storage,
        })
    }

    /// Derive a stable injective frame-to-activation correspondence from the
    /// complete actual snapshot stream. Birth is the first observed frame row,
    /// not a fabricated native ACTIVATION_ENTER event; separate replay must
    /// prove exact entry/leave, ordering and terminal ancestry.
    pub(in crate::execution) fn project_activations(
        &self,
        maximum_activations: usize,
        maximum_work: usize,
        maximum_storage: usize,
    ) -> Result<ObservedActivations, Incomplete> {
        if maximum_activations == 0
            || maximum_activations > 1_048_576
            || maximum_work == 0
            || maximum_work > 100_000_000
            || maximum_storage > 268_435_456
        {
            return Err(Incomplete::Admission);
        }
        // Reserve for observed frame births rather than the entire caller
        // ceiling. The later snapshot replay still checks chronology and
        // rejects reused or resurrected IDs; this count grants no authority.
        let mut work = maximum_work;
        let mut last_seen = None::<u64>;
        let mut births = 0usize;
        for record in &self._local.capture.records {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            if let Record::Frame(id, ..) = *record {
                if last_seen.map_or(true, |last| id > last) {
                    births = births.checked_add(1).ok_or(Incomplete::Work)?;
                    if births > maximum_activations {
                        return Err(Incomplete::Lineage);
                    }
                    last_seen = Some(id);
                }
            }
        }
        let stacks = std::mem::size_of::<[Option<SnapshotFrame>; 256]>()
            .checked_mul(2)
            .ok_or(Incomplete::Work)?;
        let minimum = births
            .checked_mul(std::mem::size_of::<ObservedActivation>())
            .and_then(|n| n.checked_add(stacks))
            .ok_or(Incomplete::Work)?;
        if minimum > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut rows = Vec::new();
        rows.try_reserve_exact(births)
            .map_err(|_| Incomplete::Allocation)?;
        let storage = rows
            .capacity()
            .checked_mul(std::mem::size_of::<ObservedActivation>())
            .and_then(|n| n.checked_add(stacks))
            .ok_or(Incomplete::Work)?;
        if storage > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut previous = [None::<SnapshotFrame>; 256];
        let mut current = [None::<SnapshotFrame>; 256];
        let mut previous_len = 0usize;
        let mut current_len = 0usize;
        let mut in_snapshot = false;
        let mut saw_final = false;
        let mut last_raw = None::<u64>;
        for (index, record) in self._local.capture.records.iter().enumerate() {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            match *record {
                Record::Cut(cut, ..) => {
                    if in_snapshot || saw_final {
                        return Err(Incomplete::InvalidState);
                    }
                    if cut == Cut::Final {
                        saw_final = true;
                    }
                    in_snapshot = true;
                    current_len = 0;
                }
                Record::Frame(id, function, block, statement, parent, _) => {
                    if !in_snapshot || current_len == current.len() {
                        return Err(Incomplete::InvalidState);
                    }
                    let expected_parent = if current_len == 0 {
                        None
                    } else {
                        Some(
                            current[current_len - 1]
                                .ok_or(Incomplete::InvalidState)?
                                .frame
                                .id,
                        )
                    };
                    if parent != expected_parent {
                        return Err(Incomplete::InvalidState);
                    }
                    current[current_len] = Some(SnapshotFrame {
                        frame: ObservedFrame {
                            id,
                            function,
                            block,
                            statement,
                            parent,
                        },
                        record: index,
                    });
                    current_len += 1;
                }
                Record::Accounting(..) => {
                    if !in_snapshot {
                        return Err(Incomplete::InvalidState);
                    }
                    let mut prefix = 0usize;
                    while prefix < current_len && prefix < previous_len {
                        work = work.checked_sub(1).ok_or(Incomplete::Work)?;
                        let now = current[prefix].ok_or(Incomplete::InvalidState)?.frame;
                        let was = previous[prefix].ok_or(Incomplete::InvalidState)?.frame;
                        if now.id != was.id {
                            break;
                        }
                        if now.function != was.function || now.parent != was.parent {
                            return Err(Incomplete::InvalidState);
                        }
                        prefix += 1;
                    }
                    // One interpreter session has one root; a disappeared root
                    // cannot be replaced by another independently valid root.
                    if !rows.is_empty() && current_len > 0 && prefix == 0 {
                        return Err(Incomplete::InvalidState);
                    }
                    for entry in &current[prefix..current_len] {
                        work = work.checked_sub(1).ok_or(Incomplete::Work)?;
                        let entry = entry.ok_or(Incomplete::InvalidState)?;
                        if last_raw.is_some_and(|last| entry.frame.id <= last) {
                            return Err(Incomplete::InvalidState);
                        }
                        if rows.len() >= births || rows.len() >= maximum_activations {
                            return Err(Incomplete::Records);
                        }
                        let activation =
                            u32::try_from(rows.len().checked_add(1).ok_or(Incomplete::Work)?)
                                .map_err(|_| Incomplete::UncoveredState)?;
                        rows.push(ObservedActivation {
                            raw_frame: entry.frame.id,
                            parent_frame: entry.frame.parent,
                            function: entry.frame.function,
                            activation,
                            first_record: entry.record,
                            final_depth: None,
                        });
                        last_raw = Some(entry.frame.id);
                    }
                    previous[..current_len].copy_from_slice(&current[..current_len]);
                    previous_len = current_len;
                    in_snapshot = false;
                }
                _ => (),
            }
        }
        if in_snapshot || !saw_final {
            return Err(Incomplete::InvalidState);
        }
        for (index, entry) in previous[..previous_len].iter().enumerate() {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            let frame = entry.ok_or(Incomplete::InvalidState)?.frame;
            let mut found = None;
            for row in &mut rows {
                work = work.checked_sub(1).ok_or(Incomplete::Work)?;
                if row.raw_frame == frame.id {
                    if found.replace(row).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
            }
            let row = found.ok_or(Incomplete::InvalidState)?;
            if row.function != frame.function
                || row.parent_frame != frame.parent
                || row.final_depth.is_some()
            {
                return Err(Incomplete::InvalidState);
            }
            row.final_depth = Some(index.checked_add(1).ok_or(Incomplete::Work)?);
        }
        Ok(ObservedActivations {
            rows,
            work: maximum_work - work,
            storage,
        })
    }
    /// Project the actual executed-task stream of this capture. The existing
    /// local BED-035 validator already checked these task rows against the
    /// approved session and queue. N1 still has to derive and validate the
    /// corresponding operation/work/parent/producer relationships.
    pub(in crate::execution) fn project_tasks(
        &self,
        maximum_tasks: usize,
        maximum_work: usize,
        maximum_storage: usize,
    ) -> Result<ObservedTasks, Incomplete> {
        if maximum_tasks == 0
            || maximum_tasks > 1_048_576
            || maximum_work == 0
            || maximum_work > 100_000_000
            || maximum_storage > 268_435_456
        {
            return Err(Incomplete::Admission);
        }
        let records = &self._local.capture.records;
        let mut work = maximum_work;
        let mut count = 0usize;
        let mut push_count = 0usize;
        for record in records {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            if *record == Record::Executing {
                count = count.checked_add(1).ok_or(Incomplete::Work)?;
                if count > maximum_tasks {
                    return Err(Incomplete::Records);
                }
            }
            if matches!(record, Record::Meta(Part::N1QueuePush, _)) {
                push_count = push_count.checked_add(1).ok_or(Incomplete::Work)?;
                if push_count > maximum_tasks {
                    return Err(Incomplete::Records);
                }
            }
        }
        let frame_storage = std::mem::size_of::<[Option<ObservedFrame>; 256]>();
        let bytes = count
            .checked_mul(std::mem::size_of::<ObservedTask>())
            .and_then(|size| size.checked_add(frame_storage))
            .and_then(|size| {
                push_count
                    .checked_mul(std::mem::size_of::<(
                        usize,
                        usize,
                        usize,
                        usize,
                        Option<usize>,
                    )>())
                    .and_then(|queue| size.checked_add(queue))
            })
            .ok_or(Incomplete::Work)?;
        if bytes > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut output = Vec::new();
        output
            .try_reserve_exact(count)
            .map_err(|_| Incomplete::Allocation)?;
        let mut queue: Vec<(usize, usize, usize, usize, Option<usize>)> = Vec::new();
        queue
            .try_reserve_exact(push_count)
            .map_err(|_| Incomplete::Allocation)?;
        let actual_storage = output
            .capacity()
            .checked_mul(std::mem::size_of::<ObservedTask>())
            .and_then(|size| size.checked_add(frame_storage))
            .and_then(|size| {
                queue
                    .capacity()
                    .checked_mul(std::mem::size_of::<(
                        usize,
                        usize,
                        usize,
                        usize,
                        Option<usize>,
                    )>())
                    .and_then(|queue| size.checked_add(queue))
            })
            .ok_or(Incomplete::Work)?;
        if actual_storage > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut cursor = 0usize;
        // Latest validated snapshot supplies the selected task's actual frame
        // context. No plan operation or expected state is inferred here.
        let mut frames = [None::<ObservedFrame>; 256];
        let mut frame_count = 0usize;
        let mut in_snapshot = false;
        let mut expected_operands = None::<usize>;
        let mut operand_count = 0usize;
        let mut top_operands = [None; 2];
        let mut selected_origin = None;
        let mut snapshot_queue_index = 0usize;
        let mut executing = None;
        let mut seen_executing = false;
        let mut root_push_seen = false;
        while cursor < records.len() {
            let index = cursor;
            match task_record(records, &mut cursor, &mut work)? {
                Record::Cut(cut, ..) => {
                    if in_snapshot {
                        return Err(Incomplete::InvalidState);
                    }
                    if cut == Cut::Transition && executing.take().is_none() {
                        return Err(Incomplete::InvalidState);
                    }
                    in_snapshot = true;
                    frame_count = 0;
                    expected_operands = None;
                    operand_count = 0;
                    top_operands = [None; 2];
                    snapshot_queue_index = 0;
                    continue;
                }
                Record::Inventory(_, _, operands, _, _) if in_snapshot => {
                    if expected_operands.replace(operands).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                    continue;
                }
                Record::Operand if in_snapshot => {
                    work = work.checked_sub(1).ok_or(Incomplete::Work)?;
                    let value = match records.get(cursor) {
                        Some(Record::Bool(value)) => ObservedOperand::Bool(*value),
                        Some(Record::Range(ty, value)) => ObservedOperand::Range(*ty, *value),
                        Some(Record::Raw(value)) => ObservedOperand::Raw(*value),
                        Some(_) => ObservedOperand::Other,
                        None => return Err(Incomplete::InvalidState),
                    };
                    operand_count = operand_count.checked_add(1).ok_or(Incomplete::Work)?;
                    top_operands = [top_operands[1], Some(value)];
                    continue;
                }
                Record::Accounting(..) => {
                    if !in_snapshot
                        || expected_operands != Some(operand_count)
                        || snapshot_queue_index != queue.len()
                    {
                        return Err(Incomplete::InvalidState);
                    }
                    in_snapshot = false;
                    continue;
                }
                Record::Frame(id, function, block, statement, parent, _) => {
                    if frame_count == frames.len() {
                        return Err(Incomplete::Lineage);
                    }
                    let expected_parent = if frame_count == 0 {
                        None
                    } else {
                        Some(frames[frame_count - 1].ok_or(Incomplete::InvalidState)?.id)
                    };
                    // Interpreter frame IDs begin at zero; they are factual
                    // predecessor identities, not N1 activation IDs.
                    if parent != expected_parent {
                        return Err(Incomplete::InvalidState);
                    }
                    frames[frame_count] = Some(ObservedFrame {
                        id,
                        function,
                        block,
                        statement,
                        parent,
                    });
                    frame_count += 1;
                    continue;
                }
                Record::Meta(Part::N1QueuePush, words) if !in_snapshot => {
                    if !task_words_are_shaped(&words, 1)
                        || words[0] != 1
                        || queue.len() == push_count
                    {
                        return Err(Incomplete::InvalidState);
                    }
                    if executing.is_none() {
                        if seen_executing || root_push_seen || !queue.is_empty() {
                            return Err(Incomplete::InvalidState);
                        }
                        root_push_seen = true;
                    }
                    let origin = cursor;
                    let first = task_record(records, &mut cursor, &mut work)?;
                    let second = task_record(records, &mut cursor, &mut work)?;
                    read_task_origin(first, second)?;
                    let start = cursor;
                    loop {
                        let item = task_record(records, &mut cursor, &mut work)?;
                        if let Record::Meta(Part::N1QueueEnd, end_words) = item {
                            if end_words != words {
                                return Err(Incomplete::InvalidState);
                            }
                            break;
                        }
                        if matches!(
                            item,
                            Record::Meta(
                                Part::N1QueuePush
                                    | Part::N1Marker
                                    | Part::N1Builder
                                    | Part::N1Pending
                                    | Part::N1ValueCut,
                                _
                            )
                        ) {
                            return Err(Incomplete::InvalidState);
                        }
                    }
                    let end = cursor.checked_sub(1).ok_or(Incomplete::Work)?;
                    if end < start.checked_add(3).ok_or(Incomplete::Work)?
                        || !matches!(records.get(start), Some(Record::Continuation(_)))
                        || records.get(end - 1) != Some(&Record::End)
                    {
                        return Err(Incomplete::InvalidState);
                    }
                    queue.push((index, origin, start, end, executing));
                    continue;
                }
                Record::Meta(Part::N1QueuePush | Part::N1QueueEnd, _) => {
                    return Err(Incomplete::InvalidState)
                }
                origin @ Record::Meta(Part::N1TaskOriginA, _) if in_snapshot => {
                    let second = task_record(records, &mut cursor, &mut work)?;
                    read_task_origin(origin, second)?;
                    let (_, queued_origin, _, _, _) = *queue
                        .get(snapshot_queue_index)
                        .ok_or(Incomplete::InvalidState)?;
                    if records.get(queued_origin).copied() != Some(origin)
                        || records.get(queued_origin + 1).copied() != Some(second)
                        || !matches!(records.get(cursor), Some(Record::Continuation(_)))
                    {
                        return Err(Incomplete::InvalidState);
                    }
                    snapshot_queue_index = snapshot_queue_index
                        .checked_add(1)
                        .ok_or(Incomplete::Work)?;
                    continue;
                }
                origin @ Record::Meta(Part::N1TaskOriginA, _) if !in_snapshot => {
                    let second = task_record(records, &mut cursor, &mut work)?;
                    let decoded = read_task_origin(origin, second)?;
                    if selected_origin.replace((origin, second, decoded)).is_some()
                        || records.get(cursor) != Some(&Record::Executing)
                    {
                        return Err(Incomplete::InvalidState);
                    }
                    continue;
                }
                Record::Meta(Part::N1TaskOriginB, _) => return Err(Incomplete::InvalidState),
                Record::Executing if !in_snapshot && executing.is_none() => {
                    executing = Some(index);
                    seen_executing = true;
                }
                Record::Executing => return Err(Incomplete::InvalidState),
                _ => continue,
            }
            let (enqueued_record, origin, start, end, enqueued_by_task_record) =
                queue.pop().ok_or(Incomplete::InvalidState)?;
            let (selected_a, selected_b, (origin_kind, origin_span, expression_span)) =
                selected_origin.take().ok_or(Incomplete::InvalidState)?;
            if Some(selected_a) != records.get(origin).copied()
                || Some(selected_b) != records.get(origin + 1).copied()
            {
                return Err(Incomplete::InvalidState);
            }
            let length = end.checked_sub(start).ok_or(Incomplete::Work)?;
            let actual_end = cursor.checked_add(length).ok_or(Incomplete::Work)?;
            let pushed = records.get(start..end).ok_or(Incomplete::InvalidState)?;
            let actual = records
                .get(cursor..actual_end)
                .ok_or(Incomplete::InvalidState)?;
            for (expected, actual) in pushed.iter().zip(actual) {
                work = work.checked_sub(1).ok_or(Incomplete::Work)?;
                if expected != actual {
                    return Err(Incomplete::InvalidState);
                }
            }
            let Record::Continuation(frame) = task_record(records, &mut cursor, &mut work)? else {
                return Err(Incomplete::InvalidState);
            };
            let mut context = None;
            for entry in &frames[..frame_count] {
                work = work.checked_sub(1).ok_or(Incomplete::Work)?;
                let item = entry.ok_or(Incomplete::InvalidState)?;
                if item.id == frame {
                    if context.replace(item).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
            }
            let context = context.ok_or(Incomplete::InvalidState)?;
            let kind = observed_task_kind(records, &mut cursor, &mut work)?;
            if output.len() == maximum_tasks {
                return Err(Incomplete::Records);
            }
            output.push(ObservedTask {
                record_index: index,
                enqueued_record,
                enqueued_by_task_record,
                origin_kind,
                origin_span,
                expression_span,
                frame,
                function: context.function,
                block: context.block,
                statement: context.statement,
                parent_frame: context.parent,
                kind,
                operand_count,
                top_operands,
            });
        }
        if in_snapshot || selected_origin.is_some() || executing.is_some() {
            return Err(Incomplete::InvalidState);
        }
        // An admitted root-entry storage rejection can precede every task.
        // Empty is an actual projection, not proof that this is a valid stop;
        // zero-limit controls must instead reject before any Session exists.
        Ok(ObservedTasks {
            rows: output,
            work: maximum_work - work,
            storage: actual_storage,
        })
    }

    /// Own the actual, already locally validated push descriptors in capture
    /// order. The validating bind checks LIFO selection and every snapshot
    /// against the retained raw descriptors. This walk additionally decodes
    /// every push, including a terminally pending task, without assigning a
    /// producer or using an expected count as the observation.
    pub(in crate::execution) fn project_enqueues(
        &self,
        maximum_enqueues: usize,
        maximum_work: usize,
        maximum_storage: usize,
    ) -> Result<ObservedEnqueues, Incomplete> {
        if maximum_enqueues == 0
            || maximum_enqueues > 1_048_576
            || maximum_work == 0
            || maximum_work > 100_000_000
            || maximum_storage > 268_435_456
        {
            return Err(Incomplete::Admission);
        }
        let records = &self._local.capture.records;
        let mut work = maximum_work;
        let mut count = 0usize;
        for record in records {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            if matches!(record, Record::Meta(Part::N1QueuePush, _)) {
                count = count.checked_add(1).ok_or(Incomplete::Work)?;
                if count > maximum_enqueues {
                    return Err(Incomplete::Records);
                }
            }
        }
        let bytes = std::mem::size_of::<ObservedEnqueue>();
        if count.checked_mul(bytes).ok_or(Incomplete::Work)? > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut rows = Vec::new();
        rows.try_reserve_exact(count)
            .map_err(|_| Incomplete::Allocation)?;
        let storage = rows.capacity().checked_mul(bytes).ok_or(Incomplete::Work)?;
        if storage > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }

        let mut cursor = 0usize;
        let mut executing = None;
        let mut seen_executing = false;
        let mut root_push_seen = false;
        let mut in_snapshot = false;
        while cursor < records.len() {
            let index = cursor;
            match task_record(records, &mut cursor, &mut work)? {
                Record::Cut(cut, ..) => {
                    if in_snapshot || (cut == Cut::Transition && executing.take().is_none()) {
                        return Err(Incomplete::InvalidState);
                    }
                    in_snapshot = true;
                }
                Record::Accounting(..) if in_snapshot => in_snapshot = false,
                Record::Executing if !in_snapshot && executing.is_none() => {
                    executing = Some(index);
                    seen_executing = true;
                }
                Record::Meta(Part::N1QueuePush, words) if !in_snapshot => {
                    if !task_words_are_shaped(&words, 1) || words[0] != 1 || rows.len() == count {
                        return Err(Incomplete::InvalidState);
                    }
                    if executing.is_none() {
                        if seen_executing || root_push_seen {
                            return Err(Incomplete::InvalidState);
                        }
                        root_push_seen = true;
                    }
                    let first = task_record(records, &mut cursor, &mut work)?;
                    let second = task_record(records, &mut cursor, &mut work)?;
                    let (origin_kind, origin_span, expression_span) =
                        read_task_origin(first, second)?;
                    let Record::Continuation(frame) = task_record(records, &mut cursor, &mut work)?
                    else {
                        return Err(Incomplete::InvalidState);
                    };
                    let kind = observed_task_kind(records, &mut cursor, &mut work)?;
                    if task_record(records, &mut cursor, &mut work)?
                        != Record::Meta(Part::N1QueueEnd, words)
                    {
                        return Err(Incomplete::InvalidState);
                    }
                    rows.push(ObservedEnqueue {
                        record_index: index,
                        enqueued_by_task_record: executing,
                        frame,
                        kind,
                        origin_kind,
                        origin_span,
                        expression_span,
                    });
                }
                Record::Executing
                | Record::Accounting(..)
                | Record::Meta(Part::N1QueuePush | Part::N1QueueEnd, _) => {
                    return Err(Incomplete::InvalidState);
                }
                _ => (),
            }
        }
        if in_snapshot || executing.is_some() || rows.len() != count {
            return Err(Incomplete::InvalidState);
        }
        Ok(ObservedEnqueues {
            rows,
            work: maximum_work - work,
            storage,
        })
    }

    /// Classify only the already retained primary of this bound invocation.
    /// Unsupported outcomes remain incomplete; no execution is performed.
    pub(in crate::execution) fn observed_primary(&self) -> Result<ObservedPrimary<'_>, Incomplete> {
        match self._local.session.primary() {
            Some(Ok(ExecutionResult::Value(
                value @ (RuntimeValue::Bool(_)
                | RuntimeValue::Range(_)
                | RuntimeValue::Record { .. }),
            ))) => Ok(ObservedPrimary::Returned(value)),
            Some(Err(error)) => match &error.kind {
                ErrorKind::RangeTrap { .. } => Ok(ObservedPrimary::RangeTrap(error)),
                ErrorKind::ConfiguredLimit("steps") => Ok(ObservedPrimary::FuelLimit(error)),
                ErrorKind::ConfiguredLimit("call depth") => {
                    Ok(ObservedPrimary::CallDepthLimit(error))
                }
                ErrorKind::ConfiguredLimit("expression depth") => {
                    Ok(ObservedPrimary::ExpressionDepthLimit(error))
                }
                ErrorKind::ConfiguredLimit("working storage") => {
                    Ok(ObservedPrimary::StorageLimit(error))
                }
                _ => Err(Incomplete::UncoveredState),
            },
            Some(Ok(_)) => Err(Incomplete::UncoveredState),
            None => Err(Incomplete::Pending),
        }
    }

    /// Borrow both operands from the exact locally validated pre-drain
    /// snapshot for one actually selected Record action. The returned indices
    /// identify this same capture's action, storage cut, child removal,
    /// builder observations and later pending record. They do not grant a
    /// plan, coloring, slot-generation, publication, or view seal.
    pub(in crate::execution) fn constructor_children<'b>(
        &'b self,
        action_record: usize,
        maximum_work: usize,
    ) -> Result<([ObservedConstructorChild<'b, 's, 'e, 'i>; 2], usize), Incomplete> {
        if maximum_work == 0 || maximum_work > 100_000_000 {
            return Err(Incomplete::Admission);
        }
        // Charge both complete scans and fixed record/field/range checks
        // before borrowing any value from the capture.
        let cost = self
            ._local
            .n1_constructor_witnesses
            .len()
            .checked_add(128)
            .and_then(|n| n.checked_add(self._local.capture.records.len()))
            .ok_or(Incomplete::Work)?;
        if cost > maximum_work {
            return Err(Incomplete::Work);
        }
        let mut selected = [None, None];
        for witness in &self._local.n1_constructor_witnesses {
            if witness.action != action_record {
                continue;
            }
            if witness.ordinal >= 2 || selected[witness.ordinal].replace(*witness).is_some() {
                return Err(Incomplete::InvalidState);
            }
        }
        let [Some(first), Some(second)] = selected else {
            return Err(Incomplete::InvalidState);
        };
        let records = &self._local.capture.records;
        let get = |base: usize, offset: usize| -> Result<&Record, Incomplete> {
            records
                .get(base.checked_add(offset).ok_or(Incomplete::Work)?)
                .ok_or(Incomplete::InvalidState)
        };
        if !matches!(get(action_record, 0)?, Record::Executing) {
            return Err(Incomplete::InvalidState);
        }
        let Record::Continuation(frame) = *get(action_record, 1)? else {
            return Err(Incomplete::InvalidState);
        };
        let Record::Meta(Part::Task, task) = *get(action_record, 2)? else {
            return Err(Incomplete::InvalidState);
        };
        if task[0] != 9 {
            return Err(Incomplete::InvalidState);
        }
        let Record::Meta(Part::Initializer, a) = *get(action_record, 3)? else {
            return Err(Incomplete::InvalidState);
        };
        let Record::Meta(Part::Initializer, b) = *get(action_record, 5)? else {
            return Err(Incomplete::InvalidState);
        };
        if !matches!(get(action_record, 4)?, Record::Expression(_))
            || !matches!(get(action_record, 6)?, Record::Expression(_))
            || a[0] >= 2
            || b[0] >= 2
            || a[0] == b[0]
            || a[1..].iter().any(|v| *v != ABSENT)
            || b[1..].iter().any(|v| *v != ABSENT)
            || first.cut != second.cut
            || first.pending != second.pending
            || first.operand >= second.operand
            || first.builder >= second.removal
        {
            return Err(Incomplete::InvalidState);
        }
        let snapshot_end =
            predrain_operands_end(records, first.cut, [first.operand, second.operand])?;
        if snapshot_end >= first.removal {
            return Err(Incomplete::InvalidState);
        }
        let record = hir::RecordId(usize::try_from(task[1]).map_err(|_| Incomplete::InvalidState)?);
        let project = |w: super::compare::N1ConstructorWitnessIndex,
                       field: u64|
         -> Result<ObservedConstructorChild<'b, 's, 'e, 'i>, Incomplete> {
            let pending = w.pending.ok_or(Incomplete::InvalidState)?;
            if !(w.action < w.cut
                && w.cut < w.operand
                && w.operand < w.removal
                && w.removal < w.builder
                && w.builder < pending)
                || !matches!(get(w.cut, 0)?, Record::Cut(Cut::Storage(_), ..))
                || !matches!(get(w.operand, 0)?, Record::Operand)
            {
                return Err(Incomplete::InvalidState);
            }
            let Record::Range(nominal, value) = get(w.operand, 1)? else {
                return Err(Incomplete::InvalidState);
            };
            let range = self
                .contract()
                .executable
                .program
                .ranges()
                .get(nominal.0)
                .ok_or(Incomplete::InvalidState)?;
            if range.id != *nominal || *value < range.min || *value > range.max {
                return Err(Incomplete::InvalidState);
            }
            let Record::Meta(Part::N1SlotTransition, removal) = *get(w.removal, 0)? else {
                return Err(Incomplete::InvalidState);
            };
            let Record::Meta(Part::N1SlotBefore, before) = *get(w.removal, 1)? else {
                return Err(Incomplete::InvalidState);
            };
            let Record::Meta(Part::N1SlotAfter, after) = *get(w.removal, 2)? else {
                return Err(Incomplete::InvalidState);
            };
            let Record::Meta(Part::N1Builder, builder) = *get(w.builder, 0)? else {
                return Err(Incomplete::InvalidState);
            };
            if removal[1] != 12
                || removal[2] != frame
                || removal[5] != field
                || before[1] != 2
                || before[2] != nominal.0 as u64
                || before[4] != *value as u64
                || after[1] != 0
                || builder[1] != frame
                || builder[2] != task[1]
                || builder[3] != field
                || builder[4] != nominal.0 as u64
                || builder[5] != *value as u64
                || builder[6] != (w.ordinal + 1) as u64
                || !matches!(get(pending, 0)?, Record::Meta(Part::N1Pending, _))
            {
                return Err(Incomplete::InvalidState);
            }
            Ok(ObservedConstructorChild {
                _bound: self,
                action_record,
                cut_record: w.cut,
                operand_record: w.operand,
                removal_record: w.removal,
                builder_record: w.builder,
                pending_record: pending,
                frame,
                record,
                ordinal: w.ordinal,
                field: hir::FieldId(usize::try_from(field).map_err(|_| Incomplete::InvalidState)?),
                nominal: *nominal,
                value,
            })
        };
        let children = [project(first, a[0])?, project(second, b[0])?];
        let pending = first.pending.ok_or(Incomplete::InvalidState)?;
        // Machine::finish_record observes the second builder immediately
        // before Machine::value observes this prospective record. Requiring
        // this association prevents substituting another action's record.
        if second.builder.checked_add(1) != Some(pending) {
            return Err(Incomplete::InvalidState);
        }
        let mut bits = [0u64; 2];
        for child in &children {
            bits[child.field.0] = *child.value as u64;
        }
        if !constructor_pending_matches(get(pending, 0)?, frame, task[1], bits) {
            return Err(Incomplete::InvalidState);
        }
        Ok((children, cost))
    }

    /// Borrow one actual prospective-value observation by its index in this
    /// invocation's capture. The BED-035 adapter has already checked its
    /// provenance and framing, but this is not proof of value publication or
    /// a complete N1 view. The lookup never examines a peer or ledger.
    pub(in crate::execution) fn observed_value<'b>(
        &'b self,
        record_index: usize,
        maximum_work: usize,
    ) -> Result<ObservedValue<'b>, Incomplete> {
        if maximum_work == 0 || maximum_work > 100_000_000 {
            return Err(Incomplete::Admission);
        }
        let mut remaining = maximum_work;
        let mut found = false;
        for &index in &self._local.n1_indices {
            remaining = remaining.checked_sub(1).ok_or(Incomplete::Work)?;
            if index == record_index {
                found = true;
                break;
            }
        }
        if !found {
            return Err(Incomplete::InvalidState);
        }
        let Some(Record::Meta(Part::N1Pending, words)) =
            self._local.capture.records.get(record_index)
        else {
            return Err(Incomplete::InvalidState);
        };
        if words[0] != 1 || words[7] != 0 {
            return Err(Incomplete::InvalidState);
        }
        // A formed runtime range must be validated against this session's
        // own approved range table, not merely a small nominal integer or a
        // corresponding value supplied by another engine. Casting the exact
        // payload bits back to i64 preserves negative source values.
        let in_range = |nominal: u64, bits: u64| -> bool {
            let Ok(index) = usize::try_from(nominal) else {
                return false;
            };
            let Some(range) = self.contract().executable.program.ranges().get(index) else {
                return false;
            };
            let value = bits as i64;
            range.id.0 == index && value >= range.min && value <= range.max
        };
        match words[2] {
            1 if words[3] == ABSENT && words[4] <= 1 && words[5] == 0 && words[6] == 0 => {
                Ok(ObservedValue::Bool(&words[4]))
            }
            2 if words[3] <= 2
                && words[5] == 0
                && words[6] == 0
                && in_range(words[3], words[4]) =>
            {
                Ok(ObservedValue::Range {
                    nominal: words[3] as u32,
                    bits: &words[4],
                })
            }
            // The predecessor Raw(i64) is the admitted transient literal,
            // represented as RANGE with FA2-R1's reserved nominal identity.
            3 if words[3] == ABSENT && words[5] == 0 && words[6] == 0 => Ok(ObservedValue::Range {
                nominal: 0xffff_fffd,
                bits: &words[4],
            }),
            4 if words[3] == 0
                && words[6] == 3
                && in_range(0, words[4])
                && in_range(1, words[5]) =>
            {
                Ok(ObservedValue::State {
                    first: &words[4],
                    second: &words[5],
                    mask: 3,
                })
            }
            _ => Err(Incomplete::InvalidState),
        }
    }

    /// Reconcile only this invocation's actual trap record, primary error and
    /// canonical range table. A peer or expected outcome is never an input.
    /// A successful token is a partial observation, not a semantic seal.
    pub(in crate::execution) fn observed_trap<'b>(
        &'b self,
        maximum_work: usize,
    ) -> Result<ObservedTrap<'b, 's, 'e, 'i>, Incomplete> {
        if maximum_work == 0 || maximum_work > 100_000_000 {
            return Err(Incomplete::Admission);
        }
        let error = match self._local.session.primary() {
            Some(Err(error)) => error,
            _ => return Err(Incomplete::InvalidState),
        };
        let ErrorKind::RangeTrap {
            ty,
            min,
            max,
            computed,
        } = &error.kind
        else {
            return Err(Incomplete::InvalidState);
        };
        let ranges = self._local.session.contract.executable.program.ranges();
        let range = ranges.get(ty.0).ok_or(Incomplete::InvalidState)?;
        if range.id != *ty
            || range.min != *min
            || range.max != *max
            || (*computed >= i128::from(*min) && *computed <= i128::from(*max))
        {
            return Err(Incomplete::InvalidState);
        }
        let mut found = None;
        let mut work = maximum_work;
        for record in &self._local.capture.records {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            if let Record::Trap(actual_ty, actual_min, actual_max, actual_value) = record {
                if found.is_some()
                    || actual_ty != ty
                    || actual_min != min
                    || actual_max != max
                    || actual_value != computed
                {
                    return Err(Incomplete::InvalidState);
                }
                found = Some(record);
            }
        }
        Ok(ObservedTrap {
            _bound: self,
            record: found.ok_or(Incomplete::InvalidState)?,
            error,
        })
    }

    /// Extract actual cut/accounting observations from the retained capture.
    /// This does not infer queued work, operation ownership, generations,
    /// prospective values, completion, or any missing semantic state.
    pub(in crate::execution) fn project_cuts(
        &self,
        maximum_cuts: usize,
        maximum_work: usize,
        maximum_storage: usize,
    ) -> Result<ObservedCuts, Incomplete> {
        if maximum_cuts == 0
            || maximum_cuts > 1_048_576
            || maximum_work == 0
            || maximum_work > 100_000_000
            || maximum_storage > 268_435_456
        {
            return Err(Incomplete::Admission);
        }
        let records = &self._local.capture.records;
        let mut work = maximum_work;
        let mut count = 0usize;
        for record in records {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            if matches!(record, Record::Cut(..)) {
                count = count.checked_add(1).ok_or(Incomplete::Work)?;
                if count > maximum_cuts {
                    return Err(Incomplete::Records);
                }
            }
        }
        let planned = count
            .checked_mul(std::mem::size_of::<ObservedCut>())
            .ok_or(Incomplete::Work)?;
        if planned > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut output = Vec::new();
        output
            .try_reserve_exact(count)
            .map_err(|_| Incomplete::Allocation)?;
        let actual_storage = output
            .capacity()
            .checked_mul(std::mem::size_of::<ObservedCut>())
            .ok_or(Incomplete::Work)?;
        if actual_storage > maximum_storage {
            return Err(Incomplete::UncoveredState);
        }
        let mut pending: Option<(
            usize,
            Cut,
            u64,
            usize,
            Span,
            Option<Span>,
            bool,
            Option<u32>,
            Option<(usize, usize)>,
        )> = None;
        for (index, record) in records.iter().enumerate() {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            match *record {
                Record::Cut(cut, fuel, frames, origin, expression, terminal) => {
                    if pending.is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                    pending = Some((
                        index, cut, fuel, frames, origin, expression, terminal, None, None,
                    ));
                }
                Record::OriginKind(kind) => {
                    let tag = match kind {
                        OriginKind::FunctionBoundary => 1,
                        OriginKind::Statement => 2,
                        OriginKind::If => 3,
                        OriginKind::While => 4,
                        _ => return Err(Incomplete::UncoveredState),
                    };
                    let Some((_, _, _, _, _, _, _, origin_tag, _)) = pending.as_mut() else {
                        return Err(Incomplete::InvalidState);
                    };
                    if origin_tag.replace(tag).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
                Record::Inventory(_, _, values, tasks, _) => {
                    let Some((_, _, _, _, _, _, _, _, inventory)) = pending.as_mut() else {
                        return Err(Incomplete::InvalidState);
                    };
                    if inventory.replace((values, tasks)).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
                Record::Accounting(limits, storage) => {
                    let (
                        record_index,
                        cut,
                        fuel_observed,
                        frame_count,
                        origin,
                        expression,
                        terminal,
                        origin_tag,
                        inventory,
                    ) = pending.take().ok_or(Incomplete::InvalidState)?;
                    let (value_count, task_count) = inventory.ok_or(Incomplete::InvalidState)?;
                    let kind = match cut {
                        Cut::Start => ObservedCutKind::Start,
                        Cut::Fuel => ObservedCutKind::Fuel,
                        Cut::Storage(bytes) => ObservedCutKind::Storage(bytes),
                        Cut::Depth => ObservedCutKind::Depth,
                        Cut::ExpressionDepth(depth) => ObservedCutKind::ExpressionDepth(depth),
                        Cut::Transition => ObservedCutKind::Transition,
                        Cut::Final => ObservedCutKind::Final,
                    };
                    if output.len() == maximum_cuts {
                        return Err(Incomplete::Records);
                    }
                    output.push(ObservedCut {
                        record_index,
                        kind,
                        fuel_observed,
                        frame_count,
                        value_count,
                        task_count,
                        origin,
                        origin_tag: origin_tag.ok_or(Incomplete::InvalidState)?,
                        expression,
                        terminal,
                        limits,
                        actual_storage: storage.ok_or(Incomplete::UncoveredState)?,
                    });
                }
                _ => (),
            }
        }
        if pending.is_some() || output.is_empty() {
            return Err(Incomplete::InvalidState);
        }
        Ok(ObservedCuts {
            rows: output,
            work: maximum_work - work,
            storage: actual_storage,
        })
    }

    /// Reconcile this session's own final snapshot and primary with its
    /// ordered cut observations. This proves neither N1 operation ownership
    /// nor terminal ancestry: the integrated plan/queue replay must do that.
    /// Zero-limit controls cannot reach this path under N1 admission.
    pub(in crate::execution) fn project_terminal<'b>(
        &'b self,
        maximum_cuts: usize,
        maximum_work: usize,
        maximum_storage: usize,
    ) -> Result<ObservedTerminal<'b, 's, 'e, 'i>, Incomplete> {
        let cuts = self.project_cuts(maximum_cuts, maximum_work, maximum_storage)?;
        let (cut_work, storage) = cuts.resources();
        let mut work = maximum_work.checked_sub(cut_work).ok_or(Incomplete::Work)?;
        let last = *cuts.rows().last().ok_or(Incomplete::InvalidState)?;
        if last.kind != ObservedCutKind::Final || last.limits.validate().is_err() {
            return Err(Incomplete::InvalidState);
        }
        let primary = self.observed_primary()?;
        let tag = primary.tag();
        let mut failed = None;
        let mut attempted_storage_high = 0usize;
        let mut successful_call_depth_max = 0u32;
        let mut successful_expression_depth_max = 0u32;
        let unit = self.contract().schema().fuel_unit();
        if unit == 0 {
            return Err(Incomplete::InvalidState);
        }
        for (index, cut) in cuts.rows().iter().copied().enumerate() {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            if cut.limits != last.limits
                || cut.fuel_observed > cut.limits.steps
                || (cut.kind == ObservedCutKind::Final && index + 1 != cuts.rows().len())
            {
                return Err(Incomplete::InvalidState);
            }
            if let ObservedCutKind::Storage(bytes) = cut.kind {
                let prospective = cut
                    .actual_storage
                    .checked_add(bytes)
                    .ok_or(Incomplete::InvalidState)?;
                attempted_storage_high = attempted_storage_high.max(prospective);
            }
            // Derive both folds independently from this invocation's actual
            // validated depth observations. A reached task, attempted failed
            // gate, input limit or later frame census is not a successful cut.
            match cut.kind {
                ObservedCutKind::Depth => {
                    let attempted = cut
                        .frame_count
                        .checked_add(1)
                        .ok_or(Incomplete::InvalidState)?;
                    let attempted =
                        u32::try_from(attempted).map_err(|_| Incomplete::InvalidState)?;
                    if usize::try_from(attempted).map_err(|_| Incomplete::InvalidState)?
                        <= cut.limits.call_depth
                    {
                        successful_call_depth_max = successful_call_depth_max.max(attempted);
                    }
                }
                ObservedCutKind::ExpressionDepth(depth) => {
                    if depth == 0 {
                        return Err(Incomplete::InvalidState);
                    }
                    let attempted = u32::try_from(depth).map_err(|_| Incomplete::InvalidState)?;
                    if depth <= cut.limits.expression_depth {
                        successful_expression_depth_max =
                            successful_expression_depth_max.max(attempted);
                    }
                }
                _ => (),
            }
            let failure_tag = match cut.kind {
                ObservedCutKind::Fuel
                    if cut
                        .fuel_observed
                        .checked_add(unit)
                        .map_or(true, |n| n > cut.limits.steps) =>
                {
                    Some(4)
                }
                ObservedCutKind::Depth if cut.frame_count >= cut.limits.call_depth => Some(5),
                ObservedCutKind::ExpressionDepth(depth) if depth > cut.limits.expression_depth => {
                    Some(6)
                }
                ObservedCutKind::Storage(bytes)
                    if cut
                        .actual_storage
                        .checked_add(bytes)
                        .map_or(true, |n| n > cut.limits.working_storage) =>
                {
                    Some(7)
                }
                _ => None,
            };
            if let Some(failure_tag) = failure_tag {
                if failed.replace((cut, failure_tag)).is_some() {
                    return Err(Incomplete::InvalidState);
                }
            } else if failed.is_some()
                && matches!(
                    cut.kind,
                    ObservedCutKind::Fuel
                        | ObservedCutKind::Depth
                        | ObservedCutKind::ExpressionDepth(_)
                        | ObservedCutKind::Storage(_)
                )
            {
                return Err(Incomplete::InvalidState);
            }
        }
        match primary {
            ObservedPrimary::Returned(_) => {
                if last.terminal
                    || last.frame_count != 0
                    || last.value_count != 0
                    || last.task_count != 0
                    || failed.is_some()
                {
                    return Err(Incomplete::InvalidState);
                }
            }
            ObservedPrimary::RangeTrap(error) => {
                if !last.terminal
                    || failed.is_some()
                    || error.origin != last.origin
                    || error.expression != last.expression
                {
                    return Err(Incomplete::InvalidState);
                }
                let cost = self._local.capture.records.len();
                if cost == 0 || work < cost {
                    return Err(Incomplete::Work);
                }
                self.observed_trap(work)?;
                work -= cost;
            }
            ObservedPrimary::FuelLimit(error)
            | ObservedPrimary::CallDepthLimit(error)
            | ObservedPrimary::ExpressionDepthLimit(error)
            | ObservedPrimary::StorageLimit(error) => {
                let (cut, actual_tag) = failed.ok_or(Incomplete::InvalidState)?;
                if !last.terminal
                    || actual_tag != tag
                    || error.origin != last.origin
                    || error.expression != last.expression
                    || cut.origin != last.origin
                    || cut.expression != last.expression
                {
                    return Err(Incomplete::InvalidState);
                }
            }
        }
        // The final frame stack is actual same-session evidence. A pre-frame
        // failure has no frame; a failed nested entry retains its existing
        // caller. This does not decide which identity a separate N1 header
        // field is required to contain.
        let mut in_final = false;
        let mut finished_final = false;
        let mut frame_count = 0usize;
        let mut parent = None;
        let mut final_frame = None;
        for record in &self._local.capture.records {
            work = work.checked_sub(1).ok_or(Incomplete::Work)?;
            match *record {
                Record::Cut(Cut::Final, ..) => {
                    if in_final || finished_final {
                        return Err(Incomplete::InvalidState);
                    }
                    in_final = true;
                }
                Record::Frame(raw_frame, function, block, statement, parent_frame, _)
                    if in_final =>
                {
                    if parent_frame != parent {
                        return Err(Incomplete::InvalidState);
                    }
                    frame_count = frame_count.checked_add(1).ok_or(Incomplete::Work)?;
                    parent = Some(raw_frame);
                    final_frame = Some(ObservedFinalFrame {
                        raw_frame,
                        function,
                        block,
                        statement,
                        parent_frame,
                    });
                }
                Record::Accounting(..) if in_final => {
                    in_final = false;
                    finished_final = true;
                }
                _ => (),
            }
        }
        if in_final || !finished_final || frame_count != last.frame_count {
            return Err(Incomplete::InvalidState);
        }
        Ok(ObservedTerminal {
            _bound: self,
            final_cut: last,
            final_frame,
            primary_tag: tag,
            failed_cut: failed.map(|(cut, _)| cut),
            attempted_storage_high,
            successful_call_depth_max,
            successful_expression_depth_max,
            work: maximum_work - work,
            storage,
        })
    }
}

#[cfg(test)]
mod native_counter_tests {
    use super::*;

    // This wrapper deliberately has no conversion to an owner guard or
    // returned invocation. It exercises detached accounting only.
    struct SyntheticAccountedGuard<'a, 'i, 'b>(AccountedNativeCounterGuard<'a, 'i, 'b>);
    struct SyntheticAccountedActivity<'i, 'b> {
        _activity: AccountedNativeZeroActivity<'i, 'b>,
    }

    impl<'i, 'b> SyntheticAccountedGuard<'_, 'i, 'b> {
        fn finish(self) -> Result<SyntheticAccountedActivity<'i, 'b>, NativeCounterError> {
            self.0.finish().map(|activity| SyntheticAccountedActivity {
                _activity: activity,
            })
        }
    }

    fn begin_synthetic_accounted_native_counter_guard<'a, 'i, 'b>(
        counters: &'a NativeCounterSet,
        issued: crate::execution::native::carrier::SyntheticPartiallyAccountedIssuedNonce<'i, 'b>,
        maximum_work: usize,
    ) -> Result<SyntheticAccountedGuard<'a, 'i, 'b>, AccountedNativeCounterError> {
        let (issued, claim) = issued.into_parts(&NativeGuardSeal { _private: () });
        begin_accounted_counter_parts(counters, issued, claim, maximum_work)
            .map(SyntheticAccountedGuard)
    }

    #[test]
    fn synthetic_counter_activity_does_not_claim_owner_scope() {
        with_test_native_activity(|activity| {
            assert!(!crate::execution::native::events::owner_scope_precheck_gate(activity));
            let nonce = activity.nonce();
            assert!(matches!(
                activity.fresh_replay_attempt(nonce),
                Err(NativeReplayAttemptError::AssociationRejected)
            ));
            let identity = activity
                .fresh_synthetic_replay_attempt(nonce)
                .unwrap()
                .into_identity();
            assert!(!identity.is_owner_scoped());
        });
    }

    #[test]
    fn accounted_guard_keeps_the_claim_and_preentry_scan_debit_through_finish() {
        use crate::execution::native::{carrier::NonceIssuer, events::SharedReplayBudget};
        let counters = NativeCounterSet::new();
        let issuer = NonceIssuer::new(1).unwrap();
        let budget = SharedReplayBudget::new(10, 0).unwrap();
        let claim = budget.begin_provisional_attempt().unwrap();
        let issued = issuer.issue_synthetic_partially_accounted(claim).unwrap();
        let guard = begin_synthetic_accounted_native_counter_guard(&counters, issued, 1).unwrap();
        assert!(matches!(
            budget.begin_provisional_attempt(),
            Err(Incomplete::Authority)
        ));
        let activity = guard.finish().unwrap();
        assert!(matches!(
            budget.begin_provisional_attempt(),
            Err(Incomplete::Authority)
        ));
        drop(activity);
        assert_eq!(
            budget.begin_provisional_attempt().unwrap().remaining(),
            (7, 0)
        );
    }

    #[test]
    fn accounted_guard_rejections_and_drop_preserve_preentry_debits() {
        use crate::execution::native::{
            carrier::{NonceError, NonceIssuer},
            events::SharedReplayBudget,
        };
        let counters = NativeCounterSet::new();
        let issuer = NonceIssuer::new(3).unwrap();
        let budget = SharedReplayBudget::new(20, 0).unwrap();
        let claim = budget.begin_provisional_attempt().unwrap();
        let issued = issuer.issue_synthetic_partially_accounted(claim).unwrap();
        assert!(matches!(
            begin_synthetic_accounted_native_counter_guard(&counters, issued, 0),
            Err(AccountedNativeCounterError::Nonce(NonceError::Work))
        ));
        let claim = budget.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (18, 0));

        let existing = counters
            .begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                2,
            )
            .unwrap();
        let issued = issuer.issue_synthetic_partially_accounted(claim).unwrap();
        assert!(matches!(
            begin_synthetic_accounted_native_counter_guard(&counters, issued, 3),
            Err(AccountedNativeCounterError::Counter(
                NativeCounterError::Busy
            ))
        ));
        let claim = budget.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (13, 0));
        drop(existing);
        // A second issuer provides a fresh issued binding without changing
        // the retained three-entry log used by the prior busy rejection.
        let other = NonceIssuer::new(1).unwrap();
        let issued = other.issue_synthetic_partially_accounted(claim).unwrap();
        let guard = begin_synthetic_accounted_native_counter_guard(&counters, issued, 1).unwrap();
        assert!(matches!(
            budget.begin_provisional_attempt(),
            Err(Incomplete::Authority)
        ));
        drop(guard);
        assert_eq!(
            budget.begin_provisional_attempt().unwrap().remaining(),
            (10, 0)
        );
    }

    #[test]
    fn accounted_guard_shared_exhaustion_is_sticky() {
        use crate::execution::native::{carrier::NonceIssuer, events::SharedReplayBudget};
        let counters = NativeCounterSet::new();
        let issuer = NonceIssuer::new(1).unwrap();
        let budget = SharedReplayBudget::new(1, 0).unwrap();
        let claim = budget.begin_provisional_attempt().unwrap();
        let issued = issuer.issue_synthetic_partially_accounted(claim).unwrap();
        assert!(matches!(
            begin_synthetic_accounted_native_counter_guard(&counters, issued, 1),
            Err(AccountedNativeCounterError::Debit(Incomplete::Work))
        ));
        assert!(matches!(
            budget.begin_provisional_attempt(),
            Err(Incomplete::Work)
        ));
    }

    #[test]
    fn accounted_guard_finish_failure_releases_claim_without_refund() {
        use crate::execution::native::{carrier::NonceIssuer, events::SharedReplayBudget};
        let counters = NativeCounterSet::new();
        let issuer = NonceIssuer::new(1).unwrap();
        let budget = SharedReplayBudget::new(10, 0).unwrap();
        let claim = budget.begin_provisional_attempt().unwrap();
        let issued = issuer.issue_synthetic_partially_accounted(claim).unwrap();
        let guard = begin_synthetic_accounted_native_counter_guard(&counters, issued, 1).unwrap();
        drop(counters.enter(MachineActivityKind::Step));
        assert!(matches!(
            guard.finish(),
            Err(NativeCounterError::InterpreterActivity(
                NativeMachineCounts {
                    creations: 0,
                    starts: 0,
                    steps: 1
                }
            ))
        ));
        assert_eq!(
            budget.begin_provisional_attempt().unwrap().remaining(),
            (7, 0)
        );
    }

    #[test]
    fn replay_attempts_are_fresh_within_unchanged_invocation_binding() {
        let counters = NativeCounterSet::new();
        let issuer = crate::execution::native::carrier::NonceIssuer::new(2).unwrap();
        let proof = counters
            .begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                1,
            )
            .unwrap()
            .finish()
            .unwrap();
        let nonce = proof.nonce();
        assert!(matches!(
            proof.fresh_synthetic_replay_attempt(0),
            Err(NativeReplayAttemptError::AssociationRejected)
        ));
        assert_eq!(proof.replay_attempts.get(), 0);
        let first = proof
            .fresh_synthetic_replay_attempt(nonce)
            .unwrap()
            .into_identity();
        let second = proof
            .fresh_synthetic_replay_attempt(nonce)
            .unwrap()
            .into_identity();
        let correlation = owner_scope::ReplayCorrelation::Synthetic(first);
        assert!(!correlation.is_owner_scoped());
        assert!(correlation.matches_nonce(nonce));
        assert!(correlation.native().is_none());
        assert!(first.matches_nonce(nonce) && second.matches_nonce(nonce));
        assert!(!first.matches_nonce(0));
        assert_ne!(first, second);
        assert_eq!((first.ordinal(), second.ordinal()), (1, 2));
        assert_eq!(proof.nonce(), nonce);

        let other = counters
            .begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                2,
            )
            .unwrap()
            .finish()
            .unwrap();
        let other_id = other
            .fresh_synthetic_replay_attempt(other.nonce())
            .unwrap()
            .into_identity();
        assert_ne!(first, other_id);
        assert_ne!(nonce, other.nonce());
        assert!(matches!(
            proof.fresh_synthetic_replay_attempt(other.nonce()),
            Err(NativeReplayAttemptError::AssociationRejected)
        ));
        assert_eq!(proof.replay_attempts.get(), 2);
        let invalid = owner_scope::invalid_test_identity(nonce);
        assert!(!invalid.matches_nonce(nonce));
    }

    #[test]
    fn replay_attempt_counter_exhaustion_is_sticky_and_does_not_wrap() {
        let counters = NativeCounterSet::new();
        let issuer = crate::execution::native::carrier::NonceIssuer::new(1).unwrap();
        let proof = counters
            .begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                1,
            )
            .unwrap()
            .finish()
            .unwrap();
        let nonce = proof.nonce();
        proof.replay_attempts.set(u64::MAX - 1);
        let last = proof
            .fresh_synthetic_replay_attempt(nonce)
            .unwrap()
            .into_identity();
        assert_eq!(last.ordinal(), u64::MAX);
        for _ in 0..2 {
            assert!(matches!(
                proof.fresh_synthetic_replay_attempt(nonce),
                Err(NativeReplayAttemptError::Exhausted)
            ));
            assert_eq!(proof.replay_attempts.get(), u64::MAX);
        }
        assert_eq!(proof.nonce(), nonce);
    }

    #[test]
    fn clean_interval_yields_only_zero_activity() {
        let counters = NativeCounterSet::new();
        let issuer = crate::execution::native::carrier::NonceIssuer::new(2).unwrap();
        let guard = counters
            .begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                1,
            )
            .unwrap();
        assert!(matches!(
            counters.begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                2
            ),
            Err(NativeCounterError::Busy)
        ));
        let proof = guard.finish().unwrap();
        assert_eq!(
            proof.counts(),
            NativeMachineCounts {
                creations: 0,
                starts: 0,
                steps: 0
            }
        );
    }

    #[test]
    fn zero_input_control_retains_separate_nonzero_coordinator_binding() {
        let counters = NativeCounterSet::new();
        let issuer = crate::execution::native::carrier::NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let coordinator_nonce = issued.value();
        let generated_input_nonce = 0u64;
        let proof = counters
            .begin(issued.bind(&NativeGuardSeal { _private: () }), 1)
            .unwrap()
            .finish()
            .unwrap();
        assert_ne!(coordinator_nonce, generated_input_nonce);
        assert_eq!(proof.nonce(), coordinator_nonce);
        assert_eq!(proof.is_recorded(1), Ok((true, 1)));
        // No generated function is invoked by this isolated bookkeeping test.
    }

    #[test]
    fn prior_inflight_or_overlapping_activity_never_qualifies() {
        let counters = NativeCounterSet::new();
        let issuer = crate::execution::native::carrier::NonceIssuer::new(2).unwrap();
        let prior = counters.enter(MachineActivityKind::Step);
        assert!(matches!(
            counters.begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                1
            ),
            Err(NativeCounterError::Busy)
        ));
        drop(prior);
        let guard = counters
            .begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                2,
            )
            .unwrap();
        let creation = counters.enter(MachineActivityKind::Creation);
        let start = counters.enter(MachineActivityKind::Start);
        let step = counters.enter(MachineActivityKind::Step);
        drop((creation, start, step));
        assert!(matches!(
            guard.finish(),
            Err(NativeCounterError::InterpreterActivity(
                NativeMachineCounts {
                    creations: 1,
                    starts: 1,
                    steps: 1
                }
            ))
        ));
    }

    #[test]
    fn still_running_activity_is_incomplete_and_drop_releases_its_count() {
        let counters = NativeCounterSet::new();
        let issuer = crate::execution::native::carrier::NonceIssuer::new(3).unwrap();
        let guard = counters
            .begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                1,
            )
            .unwrap();
        let step = counters.enter(MachineActivityKind::Step);
        assert!(matches!(
            guard.finish(),
            Err(NativeCounterError::Unsettled(_))
        ));
        assert!(matches!(
            counters.begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                2
            ),
            Err(NativeCounterError::Busy)
        ));
        drop(step);
        assert!(counters
            .begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                3
            )
            .unwrap()
            .finish()
            .is_ok());
    }

    #[test]
    fn abandoned_guard_cannot_create_a_success_proof() {
        let counters = NativeCounterSet::new();
        let issuer = crate::execution::native::carrier::NonceIssuer::new(2).unwrap();
        drop(
            counters
                .begin(
                    issuer
                        .issue_synthetic()
                        .unwrap()
                        .bind(&NativeGuardSeal { _private: () }),
                    1,
                )
                .unwrap(),
        );
        assert!(counters
            .begin(
                issuer
                    .issue_synthetic()
                    .unwrap()
                    .bind(&NativeGuardSeal { _private: () }),
                2
            )
            .unwrap()
            .finish()
            .is_ok());
    }
}

#[cfg(test)]
mod constructor_witness_tests {
    use super::*;

    #[test]
    fn missing_predrain_witness_reaches_local_binding_guard() {
        use crate::execution::native::carrier::NonceIssuer;
        let source = "type A=range 0..10;type B=range 0..10;record R{x:A,y:B}fn demo()->R{return R{y:1,x:2};}";
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("demo").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits::default(),
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        session.advance().unwrap();
        let mut bound = guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .unwrap();
        let tasks = bound.project_tasks(4096, 10_000_000, 67_108_864).unwrap();
        let action = tasks
            .iter()
            .find(|task| matches!(task.kind, ObservedTaskKind::Record { .. }))
            .unwrap()
            .record_index;
        let pending = {
            let (children, _) = bound.constructor_children(action, 10_000_000).unwrap();
            assert_eq!((*children[0].value, *children[1].value), (1, 2));
            let cut = children[0].cut_record;
            let first = children[0].operand_record;
            let second = children[1].operand_record;
            let original = &bound._local.capture.records;
            let pending_record = children[0].pending_record;
            let mut expected_bits = [0u64; 2];
            for child in &children {
                expected_bits[child.field.0] = *child.value as u64;
            }
            assert!(constructor_pending_matches(
                &original[pending_record],
                children[0].frame,
                children[0].record.0 as u64,
                expected_bits
            ));
            let Record::Meta(Part::N1Pending, mut changed) = original[pending_record] else {
                panic!()
            };
            changed[4] ^= 1;
            assert!(!constructor_pending_matches(
                &Record::Meta(Part::N1Pending, changed),
                children[0].frame,
                children[0].record.0 as u64,
                expected_bits
            ));
            assert!(predrain_operands_end(original, cut, [first, second]).is_ok());
            // A same-valued earlier operand is not the selected live child.
            // Exercise the index guard on raw test data, without making a
            // locally validated capture or plan from the altered records.
            let mut altered = original.clone();
            altered.insert(first, original[first + 1]);
            altered.insert(first, Record::Operand);
            assert!(predrain_operands_end(&altered, cut, [first + 2, second + 2]).is_ok());
            assert!(matches!(
                predrain_operands_end(&altered, cut, [first, second + 2]),
                Err(Incomplete::InvalidState)
            ));
            children[0].pending_record
        };
        assert!(matches!(
            bound.observed_value(pending, 10_000_000),
            Ok(ObservedValue::State { .. })
        ));
        // Fault injection targets only provenance, leaving the original
        // validated capture and completed-record observation untouched.
        let position = bound
            ._local
            .n1_constructor_witnesses
            .iter()
            .position(|entry| entry.action == action && entry.ordinal == 0)
            .unwrap();
        let other = bound
            ._local
            .n1_constructor_witnesses
            .iter()
            .find(|entry| entry.action == action && entry.ordinal == 1)
            .copied()
            .unwrap();
        let original = bound._local.n1_constructor_witnesses[position];
        for mutation in 0..6 {
            let mut changed = original;
            match mutation {
                0 => changed.action = action.checked_add(1).unwrap(),
                1 => changed.ordinal = 1,
                2 => changed.operand = other.operand,
                3 => changed.cut = changed.cut.checked_add(1).unwrap(),
                4 => changed.removal = other.removal,
                5 => changed.pending = None,
                _ => unreachable!(),
            }
            bound._local.n1_constructor_witnesses[position] = changed;
            assert!(matches!(
                bound.constructor_children(action, 10_000_000),
                Err(Incomplete::InvalidState)
            ));
            // No alteration is made to the captured prospective record.
            assert!(matches!(
                bound.observed_value(pending, 10_000_000),
                Ok(ObservedValue::State { .. })
            ));
        }
        bound._local.n1_constructor_witnesses[position] = original;
        assert!(bound.constructor_children(action, 10_000_000).is_ok());
        bound._local.n1_constructor_witnesses.remove(position);
        assert!(matches!(
            bound.constructor_children(action, 10_000_000),
            Err(Incomplete::InvalidState)
        ));
        assert!(matches!(
            bound.observed_value(pending, 10_000_000),
            Ok(ObservedValue::State { .. })
        ));
        // This reaches the witness accessor, not a fabricated ValidatedPlan
        // or a complete interpreter-view seal, neither of which exists yet.
    }
}
