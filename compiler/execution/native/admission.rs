//! Native invocation custody and replay admission, not a product seal.
//!
//! The authenticated product/entry proof and actual native-call transition are
//! not implemented. Consequently this module has no constructor for either
//! invocation state. In particular, matching nonce and carrier bytes, a
//! planned product, or a partial product observation cannot construct one.
//! Do not make a production constructor until the original synchronous call,
//! inspected callable product, and continuous carrier custody are proved.

use super::super::machine::conformance::n1::{NativeReplayIdentity, ReplayCorrelation};
use super::super::machine::conformance::Incomplete;
use super::{
    carrier::N1CarrierV1,
    events::{CarrierReplayPrecheck, LocalReplay, ReplayClaim},
    plan::{PlannedProduct, ValidatedPlan},
};

// Deliberately uninhabited. It is not constructible from a planned product,
// metadata observations, a pathname, a function pointer, or caller claims.
// A future implementation must replace this with the actual independently
// authenticated linked-entry and continuous product-custody proof.
pub(super) enum AuthenticatedProductCustody {}

/// Uninhabited pre-call skeleton. Its plan and product fields are independent:
/// a future implementation must bind them to the original owner before any
/// constructor or synchronous generated call is provided.
struct PendingNativeInvocation<'g, 'p, 'a> {
    validated: &'g ValidatedPlan<'p, 'a>,
    product: &'g PlannedProduct<'p, 'a>,
    // This uninhabited guard carries no claim, lease, or carrier proof yet.
    activity_guard: AuthenticatedProductCustody,
    product_custody: AuthenticatedProductCustody,
}

/// Uninhabited post-call skeleton. Its independently supplied plan and
/// product are not yet bound to any returned carrier or invocation owner.
pub(super) struct ReturnedNativeInvocation<'g, 'p, 'a> {
    validated: &'g ValidatedPlan<'p, 'a>,
    product: &'g PlannedProduct<'p, 'a>,
    returned: AuthenticatedProductCustody,
    product_custody: AuthenticatedProductCustody,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NativeAdmissionError {
    AssociationRejected,
    Incomplete,
}

/// Borrowed retained evidence and a single fresh local attempt. Neither this
/// object nor the framing precheck seals a view or establishes complete replay.
pub(super) struct NativeReplayAdmission<'c, 'p, 'a> {
    precheck: CarrierReplayPrecheck<'c, 'p, 'a>,
    validated: &'c ValidatedPlan<'p, 'a>,
    claim: ReplayClaim<'c>,
    receiver_attempt: Option<NativeReplayIdentity>,
}

/// One canonical receiver bound to one admission. Only `with_receiver` can
/// construct this private-field object, after creating that receiver's claim.
/// It cannot be cloned, constructed from copied identities or raw parts, or
/// paired by a caller with another claim.
pub(super) struct NativeBoundReceiver<'s, 'c, 'p, 'a> {
    admission: &'s NativeReplayAdmission<'c, 'p, 'a>,
    claim: &'s ReplayClaim<'s>,
}

impl<'s, 'c, 'p, 'a> NativeBoundReceiver<'s, 'c, 'p, 'a> {
    pub(super) fn admission(&self) -> &'s NativeReplayAdmission<'c, 'p, 'a> {
        self.admission
    }
    pub(super) fn claim(&self) -> &'s ReplayClaim<'s> {
        self.claim
    }
}

impl<'c, 'p, 'a> NativeReplayAdmission<'c, 'p, 'a> {
    // These internal borrows do not issue authority. LocalReplay requires the
    // entire admission and its receiver-bound identity, never these parts.
    pub(super) fn precheck(&self) -> &CarrierReplayPrecheck<'c, 'p, 'a> {
        &self.precheck
    }
    pub(super) fn validated(&self) -> &ValidatedPlan<'p, 'a> {
        self.validated
    }
    pub(super) fn receiver_attempt(&self) -> Option<NativeReplayIdentity> {
        self.receiver_attempt
    }

    /// Consume one admission and keep its original-owner borrow alive through
    /// a fresh receiver scope. The callback cannot return a borrow of the
    /// receiver claim or replay. Until predecessor custody and
    /// complete budget gates are implemented, LocalReplay remains hard-closed.
    pub(super) fn with_receiver<R, F>(mut self, use_replay: F) -> Result<R, Incomplete>
    where
        F: for<'scope> FnOnce(&mut LocalReplay<'scope, 'c, 'p, 'a>) -> R,
    {
        // A borrowed account alone does not establish its invocation custody,
        // early charges, or the complete frozen replay budget. Do not bind a
        // claim or invoke a callback until the complete gate is implemented.
        const RECEIVER_BUDGET_VERIFIED: bool = false;
        if !RECEIVER_BUDGET_VERIFIED {
            return Err(Incomplete::Authority);
        }
        self.receiver_attempt = self
            .claim
            .attempt_identity()
            .and_then(ReplayCorrelation::native);
        if self.receiver_attempt.is_none() {
            return Err(Incomplete::Authority);
        }
        let bound = NativeBoundReceiver {
            admission: &self,
            claim: &self.claim,
        };
        let mut replay = LocalReplay::new(bound)?;
        let output = use_replay(&mut replay);
        if let Some(error) = self.claim.failure() {
            return Err(error);
        }
        // A callback value is only a scoped computation result; it is not a
        // complete replay, semantic comparison, or validated-view seal.
        Ok(output)
    }
}

impl<'g, 'p, 'a> ReturnedNativeInvocation<'g, 'p, 'a> {
    /// Replay admission remains closed until the paired owner claim can be
    /// consumed through authenticated precheck and its early and late charges
    /// are reconciled. Do not mint a fresh claim from a separately supplied
    /// budget or expose the bare activity to the old unaccounted precheck.
    pub(super) fn admit<'s>(
        &'s self,
        _candidate: &N1CarrierV1,
        _nonce_work_limit: usize,
    ) -> Result<NativeReplayAdmission<'s, 'p, 'a>, NativeAdmissionError> {
        Err(NativeAdmissionError::Incomplete)
    }
}
