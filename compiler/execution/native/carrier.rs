//! Fixed Stage N1 in-process carrier ABI. The carrier is never a semantic
//! dispatcher: generated code owns its state transitions and event writes.
use std::mem::{align_of, offset_of, size_of};

pub(super) const ABI_VERSION: u32 = 1;
pub(super) const SLOT_CAPACITY: usize = 16;
pub(super) const EVENT_CAPACITY: usize = 16_384;
pub(super) const CARRIER_BYTES: usize = 787_552;
pub(super) const NONE32: u32 = u32::MAX;
pub(super) const NONE16: u16 = u16::MAX;
pub(super) const HEADER_MAGIC: [u8; 8] = *b"BWN1HDR1";
pub(super) const INPUT_MAGIC: [u8; 8] = *b"BWN1INP1";
pub(super) const SCHEDULE_ID: u64 = 1;
pub(super) const SCHEDULE: [u64; 8] = [88, 136, 48, 64, 56, 24, 40, 48];

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct N1HeaderV1 {
    pub magic: [u8; 8],
    pub version: u32,
    pub header_bytes: u32,
    pub total_bytes: u32,
    pub primary: u32,
    pub evidence: u32,
    pub flags: u32,
    pub root: u32,
    pub terminal_function: u32,
    pub terminal_block: u32,
    pub terminal_origin: u32,
    pub fuel_limit: u64,
    pub fuel_used: u64,
    pub storage_limit: u64,
    pub storage_high_water: u64,
    pub call_depth_limit: u32,
    pub call_depth_reached: u32,
    pub expression_depth_limit: u32,
    pub expression_depth_reached: u32,
    pub used_slots: u32,
    pub slot_capacity: u32,
    pub event_count: u32,
    pub event_capacity: u32,
    pub dropped_events: u32,
    pub rejection_reason: u32,
    pub trap_lo: u64,
    pub trap_hi: u64,
    pub run_nonce: u64,
    pub final_frames: u32,
    pub final_values: u32,
    pub schedule_id: u64,
}

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct N1InputV1 {
    pub magic: [u8; 8],
    pub version: u32,
    pub input_bytes: u32,
    pub root: u32,
    pub slot_budget: u32,
    pub event_budget: u32,
    pub reserved: u32,
    pub fuel_limit: u64,
    pub storage_limit: u64,
    pub call_depth_limit: u32,
    pub expression_depth_limit: u32,
    pub run_nonce: u64,
}

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct N1AssociationV1 {
    pub fixture: [u8; 32],
    pub plan: [u8; 32],
    pub product: [u8; 32],
    pub contract: [u8; 32],
}

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct N1SlotV1 {
    pub owner_function: u32,
    pub subject: u32,
    pub role: u16,
    pub state: u16,
    pub kind: u16,
    pub field_mask: u16,
    pub nominal_type: u32,
    pub activation: u32,
    pub generation: u32,
    pub reserved_flags: u32,
    pub payload0: u64,
    pub payload1: u64,
}

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct N1EventV1 {
    pub sequence: u64,
    pub kind: u32,
    pub function: u32,
    pub block: u32,
    pub operation: u32,
    pub activation: u32,
    pub subject: u32,
    pub payload0: u64,
    pub payload1: u64,
}

#[repr(C, align(8))]
pub(in crate::execution) struct N1CarrierV1 {
    pub(super) header: N1HeaderV1,
    pub input: N1InputV1,
    pub association: N1AssociationV1,
    pub(super) slots: [N1SlotV1; SLOT_CAPACITY],
    pub(super) events: [N1EventV1; EVENT_CAPACITY],
}

impl N1CarrierV1 {
    /// Allocate a zeroed carrier without first placing the full ABI object on
    /// the stack. This owns only storage: it is not an admitted input, a
    /// product, an invocation, or returned execution evidence.
    pub(in crate::execution) fn try_zeroed(
    ) -> Result<Box<Self>, super::super::machine::conformance::Incomplete> {
        use super::super::machine::conformance::Incomplete;
        let layout = std::alloc::Layout::new::<Self>();
        // SAFETY: Self has a nonzero fixed layout; every field is an unsigned
        // integer or an array/aggregate of them, so all-zero is a valid Rust
        // value. The global allocator supplies the exact size and alignment
        // required by Box, and a non-null allocation is transferred to one
        // Box exactly once. The pointee is never copied through the stack.
        let raw = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<Self>();
        if raw.is_null() {
            return Err(Incomplete::Allocation);
        }
        Ok(unsafe { Box::from_raw(raw) })
    }
}

// ABI offsets are compile-time invariants, not Rust enum discriminants.
const _: () = {
    assert!(size_of::<N1HeaderV1>() == 160 && align_of::<N1HeaderV1>() == 8);
    assert!(size_of::<N1InputV1>() == 64 && align_of::<N1InputV1>() == 8);
    assert!(size_of::<N1AssociationV1>() == 128 && align_of::<N1AssociationV1>() == 8);
    assert!(size_of::<N1SlotV1>() == 48 && align_of::<N1SlotV1>() == 8);
    assert!(size_of::<N1EventV1>() == 48 && align_of::<N1EventV1>() == 8);
    assert!(size_of::<N1CarrierV1>() == CARRIER_BYTES && align_of::<N1CarrierV1>() == 8);
    assert!(offset_of!(N1CarrierV1, header) == 0);
    assert!(offset_of!(N1CarrierV1, input) == 160);
    assert!(offset_of!(N1CarrierV1, association) == 224);
    assert!(offset_of!(N1CarrierV1, slots) == 352);
    assert!(offset_of!(N1CarrierV1, events) == 1120);
    assert!(offset_of!(N1HeaderV1, magic) == 0);
    assert!(offset_of!(N1HeaderV1, version) == 8);
    assert!(offset_of!(N1HeaderV1, header_bytes) == 12);
    assert!(offset_of!(N1HeaderV1, total_bytes) == 16);
    assert!(offset_of!(N1HeaderV1, primary) == 20);
    assert!(offset_of!(N1HeaderV1, evidence) == 24);
    assert!(offset_of!(N1HeaderV1, flags) == 28);
    assert!(offset_of!(N1HeaderV1, root) == 32);
    assert!(offset_of!(N1HeaderV1, terminal_function) == 36);
    assert!(offset_of!(N1HeaderV1, terminal_block) == 40);
    assert!(offset_of!(N1HeaderV1, terminal_origin) == 44);
    assert!(offset_of!(N1HeaderV1, fuel_limit) == 48);
    assert!(offset_of!(N1HeaderV1, fuel_used) == 56);
    assert!(offset_of!(N1HeaderV1, storage_limit) == 64);
    assert!(offset_of!(N1HeaderV1, storage_high_water) == 72);
    assert!(offset_of!(N1HeaderV1, call_depth_limit) == 80);
    assert!(offset_of!(N1HeaderV1, call_depth_reached) == 84);
    assert!(offset_of!(N1HeaderV1, expression_depth_limit) == 88);
    assert!(offset_of!(N1HeaderV1, expression_depth_reached) == 92);
    assert!(offset_of!(N1HeaderV1, used_slots) == 96);
    assert!(offset_of!(N1HeaderV1, slot_capacity) == 100);
    assert!(offset_of!(N1HeaderV1, event_count) == 104);
    assert!(offset_of!(N1HeaderV1, event_capacity) == 108);
    assert!(offset_of!(N1HeaderV1, dropped_events) == 112);
    assert!(offset_of!(N1HeaderV1, rejection_reason) == 116);
    assert!(offset_of!(N1HeaderV1, trap_lo) == 120);
    assert!(offset_of!(N1HeaderV1, trap_hi) == 128);
    assert!(offset_of!(N1HeaderV1, run_nonce) == 136);
    assert!(offset_of!(N1HeaderV1, final_frames) == 144);
    assert!(offset_of!(N1HeaderV1, final_values) == 148);
    assert!(offset_of!(N1HeaderV1, schedule_id) == 152);
    assert!(offset_of!(N1InputV1, magic) == 0);
    assert!(offset_of!(N1InputV1, version) == 8);
    assert!(offset_of!(N1InputV1, input_bytes) == 12);
    assert!(offset_of!(N1InputV1, root) == 16);
    assert!(offset_of!(N1InputV1, slot_budget) == 20);
    assert!(offset_of!(N1InputV1, event_budget) == 24);
    assert!(offset_of!(N1InputV1, reserved) == 28);
    assert!(offset_of!(N1InputV1, fuel_limit) == 32);
    assert!(offset_of!(N1InputV1, storage_limit) == 40);
    assert!(offset_of!(N1InputV1, call_depth_limit) == 48);
    assert!(offset_of!(N1InputV1, expression_depth_limit) == 52);
    assert!(offset_of!(N1InputV1, run_nonce) == 56);
    assert!(offset_of!(N1AssociationV1, fixture) == 0);
    assert!(offset_of!(N1AssociationV1, plan) == 32);
    assert!(offset_of!(N1AssociationV1, product) == 64);
    assert!(offset_of!(N1AssociationV1, contract) == 96);
    assert!(offset_of!(N1SlotV1, owner_function) == 0);
    assert!(offset_of!(N1SlotV1, subject) == 4);
    assert!(offset_of!(N1SlotV1, role) == 8);
    assert!(offset_of!(N1SlotV1, state) == 10);
    assert!(offset_of!(N1SlotV1, kind) == 12);
    assert!(offset_of!(N1SlotV1, field_mask) == 14);
    assert!(offset_of!(N1SlotV1, nominal_type) == 16);
    assert!(offset_of!(N1SlotV1, activation) == 20);
    assert!(offset_of!(N1SlotV1, generation) == 24);
    assert!(offset_of!(N1SlotV1, reserved_flags) == 28);
    assert!(offset_of!(N1SlotV1, payload0) == 32);
    assert!(offset_of!(N1SlotV1, payload1) == 40);
    assert!(offset_of!(N1EventV1, sequence) == 0);
    assert!(offset_of!(N1EventV1, kind) == 8);
    assert!(offset_of!(N1EventV1, function) == 12);
    assert!(offset_of!(N1EventV1, block) == 16);
    assert!(offset_of!(N1EventV1, operation) == 20);
    assert!(offset_of!(N1EventV1, activation) == 24);
    assert!(offset_of!(N1EventV1, subject) == 28);
    assert!(offset_of!(N1EventV1, payload0) == 32);
    assert!(offset_of!(N1EventV1, payload1) == 40);
};

/// Coordinator-only admission. This never invokes an engine or writes a carrier.
/// The deliberate generated zero-nonce control is a separate explicit test path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InputRejection {
    InvalidLimit,
    InvalidBudget,
    AssociationRejected,
    Malformed,
}

impl N1InputV1 {
    pub(super) fn admit(&self) -> Result<(), InputRejection> {
        self.admit_inner(false, false)
    }

    /// Only the explicitly selected event-exhaustion control may request a
    /// smaller observation log. It never changes the primary execution.
    pub(super) fn admit_event_exhaustion_control(&self) -> Result<(), InputRejection> {
        self.admit_inner(true, false)
    }

    /// This narrowly scoped negative control alone may pass a zero nonce to
    /// generated admission. It does not make the invocation semantically valid.
    pub(super) fn admit_generated_zero_nonce_control(&self) -> Result<(), InputRejection> {
        self.admit_inner(false, true)
    }

    fn admit_inner(
        &self,
        exhaustion_control: bool,
        zero_nonce_control: bool,
    ) -> Result<(), InputRejection> {
        // FC6 coordinator precedence: schema, association, limits, budgets.
        if self.magic != INPUT_MAGIC
            || self.version != ABI_VERSION
            || self.input_bytes != 64
            || self.reserved != 0
        {
            return Err(InputRejection::Malformed);
        }
        if (self.run_nonce == 0) != zero_nonce_control || !matches!(self.root, 2 | 3 | 4 | 6) {
            return Err(InputRejection::AssociationRejected);
        }
        if self.fuel_limit == 0
            || self.storage_limit == 0
            || self.call_depth_limit == 0
            || self.expression_depth_limit == 0
        {
            return Err(InputRejection::InvalidLimit);
        }
        if self.slot_budget != SLOT_CAPACITY as u32
            || self.event_budget == 0
            || self.event_budget > EVENT_CAPACITY as u32
            || (!exhaustion_control && self.event_budget != EVENT_CAPACITY as u32)
        {
            return Err(InputRejection::InvalidBudget);
        }
        Ok(())
    }
}

/// A process-global monotonic source prevents reuse even if a coordinator is
/// reconstructed. Each issuer also retains a bounded record before invocation.
static NEXT_NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum NonceError {
    LogExhausted,
    Allocation,
    Exhausted,
    LogBusy,
    Work,
}

#[derive(Debug)]
pub(in crate::execution) struct NonceIssuer {
    issued: std::cell::RefCell<Vec<u64>>,
    maximum: usize,
}

/// Non-Copy, non-Clone proof that the process-wide issuer already logged the
/// nonce. A consumer must move it into exactly one invocation binding.
#[derive(Debug)]
pub(in crate::execution) struct IssuedNonce<'i> {
    value: u64,
    issuer: &'i NonceIssuer,
}
#[derive(Debug)]
pub(in crate::execution) struct BoundNonce<'i> {
    value: u64,
    issuer: &'i NonceIssuer,
}

/// A synthetic control nonce cannot be supplied to the owner-only native
/// guard. Its inner value is private and can only be bound inside n1.
#[cfg(test)]
pub(in crate::execution) struct SyntheticIssuedNonce<'i> {
    inner: IssuedNonce<'i>,
}
#[cfg(test)]
impl<'i> SyntheticIssuedNonce<'i> {
    pub(in crate::execution) fn value(&self) -> u64 {
        self.inner.value
    }
    pub(in crate::execution) fn bind(
        self,
        _seal: &super::super::machine::conformance::n1::NativeGuardSeal,
    ) -> BoundNonce<'i> {
        self.inner.bind()
    }
}

/// One issued nonce paired with the same exclusive provisional claim that
/// paid the source-level issuance-attempt debit. This is not a complete
/// allocation/cleanup receipt, owner authentication, or invocation authority.
// Retained for native issuance; the authenticated seal is unconstructible.
#[allow(dead_code)]
pub(in crate::execution) struct PartiallyAccountedIssuedNonce<'i, 'b> {
    issued: IssuedNonce<'i>,
    claim: super::events::ProvisionalReplayClaim<'b>,
}

/// Detached accounting controls cannot yield the owner-issued token type.
#[cfg(test)]
pub(in crate::execution) struct SyntheticPartiallyAccountedIssuedNonce<'i, 'b> {
    issued: IssuedNonce<'i>,
    claim: super::events::ProvisionalReplayClaim<'b>,
}

#[cfg(test)]
impl<'i, 'b> SyntheticPartiallyAccountedIssuedNonce<'i, 'b> {
    pub(in crate::execution) fn into_parts(
        self,
        _seal: &super::super::machine::conformance::n1::NativeGuardSeal,
    ) -> (IssuedNonce<'i>, super::events::ProvisionalReplayClaim<'b>) {
        (self.issued, self.claim)
    }
}
impl<'i, 'b> PartiallyAccountedIssuedNonce<'i, 'b> {
    #[allow(dead_code)]
    pub(in crate::execution) fn into_parts(
        self,
        _seal: &super::super::machine::conformance::n1::NativeGuardSeal,
    ) -> (IssuedNonce<'i>, super::events::ProvisionalReplayClaim<'b>) {
        (self.issued, self.claim)
    }
}
impl<'i> IssuedNonce<'i> {
    pub(in crate::execution) fn bind(self) -> BoundNonce<'i> {
        BoundNonce {
            value: self.value,
            issuer: self.issuer,
        }
    }
}
/// Detached accounting errors distinguish a local log/limit result from
/// exhaustion of the provisional claim's shared owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum AccountedNonceError {
    Nonce(NonceError),
    Debit(super::super::machine::conformance::Incomplete),
}
/// Only a matched log returns the same provisional capability. Other
/// outcomes burn that attempt without refunding the owner's debits.
pub(in crate::execution) enum AccountedNonceScan<'b> {
    Matched {
        claim: super::events::ProvisionalReplayClaim<'b>,
        cost: usize,
    },
    NotMatched {
        cost: usize,
    },
}

impl BoundNonce<'_> {
    pub(in crate::execution) fn value(&self) -> u64 {
        self.value
    }
    /// Validate the complete retained issuance log against a caller-supplied
    /// work allowance. Return the actual scan charge for the caller's shared
    /// local-validation budget. A duplicate is never accepted as membership.
    pub(in crate::execution) fn is_recorded(
        &self,
        maximum_work: usize,
    ) -> Result<(bool, usize), NonceError> {
        let issued = self
            .issuer
            .issued
            .try_borrow()
            .map_err(|_| NonceError::LogBusy)?;
        let cost = issued.len();
        if cost > maximum_work {
            return Err(NonceError::Work);
        }
        Ok((
            self.value != 0 && issued.iter().filter(|&&n| n == self.value).count() == 1,
            cost,
        ))
    }
    /// Partial, detached bookkeeping for the retained log scan. This does
    /// not account issuance, construction, cleanup, or every field operation.
    pub(in crate::execution) fn is_recorded_with_claim<'b>(
        &self,
        maximum_work: usize,
        claim: super::events::ProvisionalReplayClaim<'b>,
    ) -> Result<AccountedNonceScan<'b>, AccountedNonceError> {
        claim.charge_work(1).map_err(AccountedNonceError::Debit)?;
        let issued = self
            .issuer
            .issued
            .try_borrow()
            .map_err(|_| AccountedNonceError::Nonce(NonceError::LogBusy))?;
        let cost = issued.len();
        if cost > maximum_work {
            return Err(AccountedNonceError::Nonce(NonceError::Work));
        }
        if self.value == 0 {
            return Ok(AccountedNonceScan::NotMatched { cost });
        }
        claim
            .charge_work(cost)
            .map_err(AccountedNonceError::Debit)?;
        if issued.iter().filter(|&&nonce| nonce == self.value).count() == 1 {
            Ok(AccountedNonceScan::Matched { claim, cost })
        } else {
            Ok(AccountedNonceScan::NotMatched { cost })
        }
    }
}

impl NonceIssuer {
    pub(in crate::execution) fn new(maximum: usize) -> Result<Self, NonceError> {
        if maximum == 0 {
            return Err(NonceError::LogExhausted);
        }
        Ok(Self {
            issued: std::cell::RefCell::new(Vec::new()),
            maximum,
        })
    }

    fn issue_inner(&self) -> Result<IssuedNonce<'_>, NonceError> {
        use std::sync::atomic::Ordering;
        let mut issued = self
            .issued
            .try_borrow_mut()
            .map_err(|_| NonceError::LogBusy)?;
        if issued.len() >= self.maximum {
            return Err(NonceError::LogExhausted);
        }
        issued
            .try_reserve_exact(1)
            .map_err(|_| NonceError::Allocation)?;
        let nonce = NEXT_NONCE
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                if n == 0 {
                    None
                } else {
                    n.checked_add(1)
                }
            })
            .map_err(|_| NonceError::Exhausted)?;
        // Space was reserved before issuance; this push cannot allocate.
        issued.push(nonce);
        Ok(IssuedNonce {
            value: nonce,
            issuer: self,
        })
    }

    // Raw issuance remains available only to synthetic controls. Production
    // native guard creation requires an invocation-owner scope.
    #[cfg(test)]
    pub(in crate::execution) fn issue_synthetic(
        &self,
    ) -> Result<SyntheticIssuedNonce<'_>, NonceError> {
        self.issue_inner()
            .map(|inner| SyntheticIssuedNonce { inner })
    }

    /// Charge one source-level issuance-attempt step before entering issue().
    /// This debit does not price allocation, reallocation, zeroing, log-copy,
    /// cleanup, or prove a complete observer-work bound. Failure consumes the
    /// claim and never restores any shared budget already spent.
    #[allow(dead_code)]
    pub(in crate::execution) fn issue_partially_accounted(
        owner: super::super::machine::conformance::n1::OwnerIssuanceSeal<'_>,
    ) -> Result<PartiallyAccountedIssuedNonce<'_, '_>, AccountedNonceError> {
        let (issuer, claim) = owner.into_parts();
        let (issued, claim) = issuer.issue_with_claim(claim)?;
        Ok(PartiallyAccountedIssuedNonce { issued, claim })
    }

    #[cfg(test)]
    pub(in crate::execution) fn issue_synthetic_owner_partially_accounted(
        owner: super::super::machine::conformance::n1::SyntheticOwnerIssuanceSeal<'_>,
    ) -> Result<SyntheticPartiallyAccountedIssuedNonce<'_, '_>, AccountedNonceError> {
        let (issuer, claim) = owner.into_parts();
        let (issued, claim) = issuer.issue_with_claim(claim)?;
        Ok(SyntheticPartiallyAccountedIssuedNonce { issued, claim })
    }

    fn issue_with_claim<'i, 'b>(
        &'i self,
        claim: super::events::ProvisionalReplayClaim<'b>,
    ) -> Result<(IssuedNonce<'i>, super::events::ProvisionalReplayClaim<'b>), AccountedNonceError>
    {
        claim.charge_work(1).map_err(AccountedNonceError::Debit)?;
        let issued = self.issue_inner().map_err(AccountedNonceError::Nonce)?;
        Ok((issued, claim))
    }

    #[cfg(test)]
    pub(in crate::execution) fn issue_synthetic_partially_accounted<'i, 'b>(
        &'i self,
        claim: super::events::ProvisionalReplayClaim<'b>,
    ) -> Result<SyntheticPartiallyAccountedIssuedNonce<'i, 'b>, AccountedNonceError> {
        let (issued, claim) = self.issue_with_claim(claim)?;
        Ok(SyntheticPartiallyAccountedIssuedNonce { issued, claim })
    }

    pub(in crate::execution) fn issued(&self) -> Result<std::cell::Ref<'_, [u64]>, NonceError> {
        self.issued
            .try_borrow()
            .map(|v| std::cell::Ref::map(v, Vec::as_slice))
            .map_err(|_| NonceError::LogBusy)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoEntry {
    AssociationRejected(u32),
    Malformed,
}

/// Validate a *generated* no-entry header without changing any carrier byte.
/// A digest/nonce is not approval: the coordinator retains original authority.
pub(super) fn validate_no_entry(
    carrier: &N1CarrierV1,
    original_input: &N1InputV1,
    original_association: &N1AssociationV1,
) -> Result<NoEntry, InputRejection> {
    match validate_no_entry_inner(
        carrier,
        original_input,
        original_association,
        &mut || Ok(()),
    ) {
        Ok(value) => Ok(value),
        Err(NoEntryCheckError::Input(error)) => Err(error),
        Err(NoEntryCheckError::Charge) => Err(InputRejection::Malformed),
    }
}

enum NoEntryCheckError {
    Input(InputRejection),
    Charge,
}

// One work unit is charged before each visited, fixed-width Rust field
// comparison. A fixed-size byte-array comparison is one bounded field visit;
// this does not price its individual machine instructions or prove the rest
// of the precheck, allocation, or invocation account.
fn retained_identity_matches(
    carrier: &N1CarrierV1,
    original_input: &N1InputV1,
    original_association: &N1AssociationV1,
    charge: &mut impl FnMut() -> Result<(), ()>,
) -> Result<bool, ()> {
    macro_rules! same {
        ($left:expr, $right:expr) => {{
            charge()?;
            if $left != $right {
                return Ok(false);
            }
        }};
    }
    let input = &carrier.input;
    same!(input.magic, original_input.magic);
    same!(input.version, original_input.version);
    same!(input.input_bytes, original_input.input_bytes);
    same!(input.root, original_input.root);
    same!(input.slot_budget, original_input.slot_budget);
    same!(input.event_budget, original_input.event_budget);
    same!(input.reserved, original_input.reserved);
    same!(input.fuel_limit, original_input.fuel_limit);
    same!(input.storage_limit, original_input.storage_limit);
    same!(input.call_depth_limit, original_input.call_depth_limit);
    same!(
        input.expression_depth_limit,
        original_input.expression_depth_limit
    );
    same!(input.run_nonce, original_input.run_nonce);
    let association = &carrier.association;
    same!(association.fixture, original_association.fixture);
    same!(association.plan, original_association.plan);
    same!(association.product, original_association.product);
    same!(association.contract, original_association.contract);
    Ok(true)
}

fn validate_no_entry_inner(
    carrier: &N1CarrierV1,
    original_input: &N1InputV1,
    original_association: &N1AssociationV1,
    charge: &mut impl FnMut() -> Result<(), ()>,
) -> Result<NoEntry, NoEntryCheckError> {
    if !retained_identity_matches(carrier, original_input, original_association, charge)
        .map_err(|_| NoEntryCheckError::Charge)?
    {
        return Err(NoEntryCheckError::Input(
            InputRejection::AssociationRejected,
        ));
    }
    let h = &carrier.header;
    let common = h.magic == HEADER_MAGIC
        && h.version == ABI_VERSION
        && h.header_bytes == 160
        && h.total_bytes == CARRIER_BYTES as u32
        && h.root == NONE32
        && h.terminal_function == NONE32
        && h.terminal_block == NONE32
        && h.terminal_origin == 0
        && h.fuel_limit == 0
        && h.fuel_used == 0
        && h.storage_limit == 0
        && h.storage_high_water == 0
        && h.call_depth_limit == 0
        && h.call_depth_reached == 0
        && h.expression_depth_limit == 0
        && h.expression_depth_reached == 0
        && h.used_slots == 0
        && h.slot_capacity == 0
        && h.event_count == 0
        && h.event_capacity == 0
        && h.dropped_events == 0
        && h.trap_lo == 0
        && h.trap_hi == 0
        && h.run_nonce == 0
        && h.final_frames == 0
        && h.final_values == 0
        && h.schedule_id == 0;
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
    if !common {
        return Err(NoEntryCheckError::Input(InputRejection::Malformed));
    }
    for slot in &carrier.slots {
        charge().map_err(|_| NoEntryCheckError::Charge)?;
        if *slot != zero_slot {
            return Err(NoEntryCheckError::Input(InputRejection::Malformed));
        }
    }
    for event in &carrier.events {
        charge().map_err(|_| NoEntryCheckError::Charge)?;
        if *event != zero_event {
            return Err(NoEntryCheckError::Input(InputRejection::Malformed));
        }
    }
    if h.primary == 0 && h.evidence == 5 && h.flags == 1 && (1..=7).contains(&h.rejection_reason) {
        Ok(NoEntry::AssociationRejected(h.rejection_reason))
    } else if h.primary == 8 && h.evidence == 3 && h.flags == 0 && h.rejection_reason == 0 {
        Ok(NoEntry::Malformed)
    } else {
        Err(NoEntryCheckError::Input(InputRejection::Malformed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocated_zero_carriers_are_aligned_zeroed_and_distinct() {
        let first = N1CarrierV1::try_zeroed().unwrap();
        let second = N1CarrierV1::try_zeroed().unwrap();
        let first_ptr = std::ptr::from_ref(&*first);
        let second_ptr = std::ptr::from_ref(&*second);
        assert_ne!(first_ptr, second_ptr);
        assert_eq!((first_ptr as usize) % align_of::<N1CarrierV1>(), 0);
        assert_eq!((second_ptr as usize) % align_of::<N1CarrierV1>(), 0);
        // SAFETY: both boxes own initialized allocations of the exact carrier
        // size. The compile-time ABI offset and size assertions above cover
        // every field without padding, so every byte is initialized.
        let first_bytes =
            unsafe { std::slice::from_raw_parts(first_ptr.cast::<u8>(), CARRIER_BYTES) };
        let second_bytes =
            unsafe { std::slice::from_raw_parts(second_ptr.cast::<u8>(), CARRIER_BYTES) };
        assert!(first_bytes.iter().all(|&byte| byte == 0));
        assert!(second_bytes.iter().all(|&byte| byte == 0));
    }

    fn input() -> N1InputV1 {
        N1InputV1 {
            magic: INPUT_MAGIC,
            version: ABI_VERSION,
            input_bytes: 64,
            root: 2,
            slot_budget: 16,
            event_budget: 16_384,
            reserved: 0,
            fuel_limit: 2_000,
            storage_limit: 15_000,
            call_depth_limit: 64,
            expression_depth_limit: 64,
            run_nonce: 1,
        }
    }

    #[test]
    fn coordinator_rejects_invalid_limits_before_entry() {
        let good = input();
        assert_eq!(good.admit(), Ok(()));
        for bad in [
            N1InputV1 {
                fuel_limit: 0,
                ..good
            },
            N1InputV1 {
                storage_limit: 0,
                ..good
            },
            N1InputV1 {
                call_depth_limit: 0,
                ..good
            },
            N1InputV1 {
                expression_depth_limit: 0,
                ..good
            },
        ] {
            assert_eq!(bad.admit(), Err(InputRejection::InvalidLimit));
        }
    }

    #[test]
    fn coordinator_rejects_bad_budgets_association_and_framing() {
        let good = input();
        for bad in [
            N1InputV1 {
                slot_budget: 15,
                ..good
            },
            N1InputV1 {
                slot_budget: 17,
                ..good
            },
            N1InputV1 {
                event_budget: 0,
                ..good
            },
            N1InputV1 {
                event_budget: 1,
                ..good
            },
            N1InputV1 {
                event_budget: 16_385,
                ..good
            },
        ] {
            assert_eq!(bad.admit(), Err(InputRejection::InvalidBudget));
        }
        assert_eq!(
            N1InputV1 {
                event_budget: 1,
                ..good
            }
            .admit_event_exhaustion_control(),
            Ok(())
        );
        for bad in [
            N1InputV1 { root: 0, ..good },
            N1InputV1 {
                run_nonce: 0,
                ..good
            },
        ] {
            assert_eq!(bad.admit(), Err(InputRejection::AssociationRejected));
        }
        for bad in [
            N1InputV1 {
                magic: [0; 8],
                ..good
            },
            N1InputV1 { version: 2, ..good },
            N1InputV1 {
                input_bytes: 63,
                ..good
            },
            N1InputV1 {
                reserved: 1,
                ..good
            },
        ] {
            assert_eq!(bad.admit(), Err(InputRejection::Malformed));
        }
        let zero_nonce = N1InputV1 {
            run_nonce: 0,
            ..good
        };
        assert_eq!(zero_nonce.admit_generated_zero_nonce_control(), Ok(()));
        assert_eq!(
            good.admit_generated_zero_nonce_control(),
            Err(InputRejection::AssociationRejected)
        );
    }

    #[test]
    fn overlapping_invalid_inputs_obey_coordinator_precedence() {
        let good = input();
        assert_eq!(
            N1InputV1 {
                magic: [0; 8],
                run_nonce: 0,
                fuel_limit: 0,
                slot_budget: 0,
                ..good
            }
            .admit(),
            Err(InputRejection::Malformed)
        );
        assert_eq!(
            N1InputV1 {
                run_nonce: 0,
                fuel_limit: 0,
                slot_budget: 0,
                ..good
            }
            .admit(),
            Err(InputRejection::AssociationRejected)
        );
        assert_eq!(
            N1InputV1 {
                fuel_limit: 0,
                slot_budget: 0,
                ..good
            }
            .admit(),
            Err(InputRejection::InvalidLimit)
        );
        assert_eq!(
            N1InputV1 {
                slot_budget: 0,
                event_budget: 0,
                ..good
            }
            .admit(),
            Err(InputRejection::InvalidBudget)
        );
        assert_eq!(
            N1InputV1 {
                magic: [0; 8],
                run_nonce: 0,
                ..good
            }
            .admit_generated_zero_nonce_control(),
            Err(InputRejection::Malformed)
        );
    }

    #[test]
    fn issuers_cannot_reuse_a_nonce_and_log_before_return() {
        let first = NonceIssuer::new(2).unwrap();
        let second = NonceIssuer::new(1).unwrap();
        let a = first.issue_inner().unwrap().bind();
        let b = second.issue_inner().unwrap().bind();
        let c = first.issue_inner().unwrap().bind();
        let (a_value, b_value, c_value) = (a.value(), b.value(), c.value());
        assert!(a_value != 0 && b_value != 0 && c_value != 0);
        assert!(a_value != b_value && b_value != c_value && a_value != c_value);
        assert_eq!(&*first.issued().unwrap(), &[a_value, c_value]);
        assert_eq!(&*second.issued().unwrap(), &[b_value]);
        assert!(
            a.is_recorded(2).unwrap().0
                && b.is_recorded(2).unwrap().0
                && c.is_recorded(2).unwrap().0
        );
        assert_eq!(a.is_recorded(1), Err(NonceError::Work));
        assert!(matches!(first.issue_inner(), Err(NonceError::LogExhausted)));
        assert!(matches!(
            second.issue_inner(),
            Err(NonceError::LogExhausted)
        ));
    }

    #[test]
    fn partial_issuance_failure_keeps_attempt_debit_and_no_token() {
        use super::super::events::SharedReplayBudget;
        let issuer = NonceIssuer::new(1).unwrap();
        let budget = SharedReplayBudget::new(5, 0).unwrap();
        let held = issuer.issued.borrow_mut();
        let claim = budget.begin_provisional_attempt().unwrap();
        assert!(matches!(
            issuer.issue_synthetic_partially_accounted(claim),
            Err(AccountedNonceError::Nonce(NonceError::LogBusy))
        ));
        assert!(held.is_empty());
        drop(held);
        let claim = budget.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (4, 0));
        let issued = issuer.issue_synthetic_partially_accounted(claim).unwrap();
        assert!(matches!(
            budget.begin_provisional_attempt(),
            Err(super::super::super::machine::conformance::Incomplete::Authority)
        ));
        drop(issued);
        let claim = budget.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (3, 0));
        assert!(matches!(
            issuer.issue_synthetic_partially_accounted(claim),
            Err(AccountedNonceError::Nonce(NonceError::LogExhausted))
        ));
        assert_eq!(issuer.issued().unwrap().len(), 1);
        assert_eq!(
            budget.begin_provisional_attempt().unwrap().remaining(),
            (2, 0)
        );
    }

    #[test]
    fn partial_issuance_shared_exhaustion_precedes_issuance() {
        use super::super::super::machine::conformance::Incomplete;
        use super::super::events::SharedReplayBudget;
        let issuer = NonceIssuer::new(2).unwrap();
        let budget = SharedReplayBudget::new(1, 0).unwrap();
        let claim = budget.begin_provisional_attempt().unwrap();
        drop(issuer.issue_synthetic_partially_accounted(claim).unwrap());
        let claim = budget.begin_provisional_attempt().unwrap();
        assert!(matches!(
            issuer.issue_synthetic_partially_accounted(claim),
            Err(AccountedNonceError::Debit(Incomplete::Work))
        ));
        assert_eq!(issuer.issued().unwrap().len(), 1);
        assert!(matches!(
            budget.begin_provisional_attempt(),
            Err(Incomplete::Work)
        ));
    }

    #[test]
    fn issuer_membership_charges_scan_and_rejects_duplicate_record() {
        let issuer = NonceIssuer::new(2).unwrap();
        let bound = issuer.issue_inner().unwrap().bind();
        assert_eq!(bound.is_recorded(0), Err(NonceError::Work));
        assert_eq!(bound.is_recorded(1), Ok((true, 1)));
        // Fault injection into the local record; production issuance never
        // exposes mutable access to it and uses a nonwrapping global counter.
        issuer.issued.borrow_mut().push(bound.value());
        assert_eq!(bound.is_recorded(2), Ok((false, 2)));
    }

    #[test]
    fn provisional_nonce_scan_debits_before_the_log_walk() {
        use super::super::super::machine::conformance::Incomplete;
        use super::super::events::SharedReplayBudget;
        let issuer = NonceIssuer::new(2).unwrap();
        let bound = issuer.issue_inner().unwrap().bind();
        let owner = SharedReplayBudget::new(10, 0).unwrap();
        let claim = owner.begin_provisional_attempt().unwrap();
        let claim = match bound.is_recorded_with_claim(1, claim) {
            Ok(AccountedNonceScan::Matched { claim, cost: 1 }) => claim,
            _ => panic!("synthetic nonce membership did not match"),
        };
        assert_eq!(claim.remaining(), (8, 0));
        assert!(matches!(
            owner.begin_provisional_attempt(),
            Err(Incomplete::Authority)
        ));
        assert!(matches!(
            bound.is_recorded_with_claim(0, claim),
            Err(AccountedNonceError::Nonce(NonceError::Work))
        ));
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (7, 0));
        {
            let _borrow = issuer.issued.borrow_mut();
            assert!(matches!(
                bound.is_recorded_with_claim(1, claim),
                Err(AccountedNonceError::Nonce(NonceError::LogBusy))
            ));
        }
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (6, 0));
        issuer.issued.borrow_mut().clear(); // Synthetic missing-log control.
        assert!(matches!(
            bound.is_recorded_with_claim(1, claim),
            Ok(AccountedNonceScan::NotMatched { cost: 0 })
        ));
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (5, 0));
        issuer.issued.borrow_mut().push(bound.value());
        issuer.issued.borrow_mut().push(bound.value());
        assert!(matches!(
            bound.is_recorded_with_claim(2, claim),
            Ok(AccountedNonceScan::NotMatched { cost: 2 })
        ));
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (2, 0));
        drop(claim);
        let zero = BoundNonce {
            value: 0,
            issuer: &issuer,
        }; // Synthetic malformed binding.
        let zero_owner = SharedReplayBudget::new(5, 0).unwrap();
        let zero_claim = zero_owner.begin_provisional_attempt().unwrap();
        assert!(matches!(
            zero.is_recorded_with_claim(1, zero_claim),
            Err(AccountedNonceError::Nonce(NonceError::Work))
        ));
        let zero_claim = zero_owner.begin_provisional_attempt().unwrap();
        assert!(matches!(
            zero.is_recorded_with_claim(2, zero_claim),
            Ok(AccountedNonceScan::NotMatched { cost: 2 })
        ));
        let zero_claim = zero_owner.begin_provisional_attempt().unwrap();
        assert_eq!(zero_claim.remaining(), (3, 0)); // No log scan on zero.
        drop(zero_claim);
        let short_owner = SharedReplayBudget::new(1, 0).unwrap();
        let short_claim = short_owner.begin_provisional_attempt().unwrap();
        assert!(matches!(
            bound.is_recorded_with_claim(2, short_claim),
            Err(AccountedNonceError::Debit(Incomplete::Work))
        ));
        assert!(matches!(
            short_owner.begin_provisional_attempt(),
            Err(Incomplete::Work)
        ));
    }

    // These synthetic carriers exercise only the coordinator's bounded
    // framing/association guards. They are not generated execution evidence
    // and cannot establish event replay or a sealed semantic view.
    fn envelope() -> Box<N1CarrierV1> {
        let i = input();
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
        // The ABI value is close to 0.8 MiB; avoid depending on the test
        // harness's default thread stack while constructing the synthetic
        // value. Only the resulting Box crosses back to the caller.
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                Box::new(N1CarrierV1 {
                    header: N1HeaderV1 {
                        magic: HEADER_MAGIC,
                        version: ABI_VERSION,
                        header_bytes: 160,
                        total_bytes: CARRIER_BYTES as u32,
                        primary: 2,
                        evidence: 1,
                        flags: 0,
                        root: i.root,
                        terminal_function: NONE32,
                        terminal_block: NONE32,
                        terminal_origin: 0,
                        fuel_limit: i.fuel_limit,
                        fuel_used: 0,
                        storage_limit: i.storage_limit,
                        storage_high_water: 0,
                        call_depth_limit: i.call_depth_limit,
                        call_depth_reached: 0,
                        expression_depth_limit: i.expression_depth_limit,
                        expression_depth_reached: 0,
                        used_slots: 0,
                        slot_capacity: 16,
                        event_count: 0,
                        event_capacity: 16_384,
                        dropped_events: 0,
                        rejection_reason: 0,
                        trap_lo: 0,
                        trap_hi: 0,
                        run_nonce: i.run_nonce,
                        final_frames: 0,
                        final_values: 0,
                        schedule_id: SCHEDULE_ID,
                    },
                    input: i,
                    association: N1AssociationV1 {
                        fixture: [1; 32],
                        plan: [2; 32],
                        product: [3; 32],
                        contract: [4; 32],
                    },
                    slots: [zero_slot; SLOT_CAPACITY],
                    events: [zero_event; EVENT_CAPACITY],
                })
            })
            .unwrap()
            .join()
            .unwrap()
    }

    fn unchanged<R: std::fmt::Debug + PartialEq>(
        carrier: &N1CarrierV1,
        check: impl FnOnce(&N1CarrierV1) -> R,
        expected: R,
    ) {
        let header = carrier.header;
        let input = carrier.input;
        let association = carrier.association;
        let slots = carrier.slots.to_vec();
        let events = carrier.events.to_vec();
        assert_eq!(check(carrier), expected);
        assert_eq!(carrier.header, header);
        assert_eq!(carrier.input, input);
        assert_eq!(carrier.association, association);
        assert_eq!(carrier.slots.as_slice(), slots.as_slice());
        assert_eq!(carrier.events.as_slice(), events.as_slice());
    }

    #[test]
    fn partial_scan_preserves_debits_across_success_rejection_and_drop() {
        use super::super::events::SharedReplayBudget;
        let issuer = NonceIssuer::new(1).unwrap();
        let nonce = issuer.issue_inner().unwrap().bind();
        let mut carrier = envelope();
        carrier.input.run_nonce = nonce.value();
        carrier.header.run_nonce = nonce.value();
        carrier.header.event_count = 2;
        carrier.events[0].kind = 2;
        carrier.events[1].kind = 2;
        carrier.events[1].sequence = 1;
        let input = carrier.input;
        let association = carrier.association;
        // Two complete scans, one association rejection at product, and a
        // final rejected zero-work log scan. 12 input + 4 association fields
        // are visited on complete identity comparisons.
        let complete = 1 + 1 + (12 + 4) + 1 + 2;
        let rejected_product = 1 + 1 + (12 + 3);
        let total = 2 * complete + rejected_product + 1;
        let owner = SharedReplayBudget::new(total, 0).unwrap();
        let remaining = std::cell::Cell::new(0);
        unchanged(
            &carrier,
            |c| {
                let claim = owner.begin_provisional_attempt().unwrap();
                match partial_accounted_envelope_scan(
                    &nonce,
                    1,
                    c,
                    &input,
                    &association,
                    false,
                    claim,
                ) {
                    Ok(claim) => {
                        remaining.set(claim.remaining().0);
                        Ok(())
                    }
                    Err(error) => Err(error),
                }
            },
            Ok(()),
        );
        // One fixed and one log debit, 16 retained identity fields, then one
        // fixed and two visited framing records. Drop refunds none.
        assert_eq!(remaining.get(), total - complete);
        carrier.events[1].sequence = 0;
        unchanged(
            &carrier,
            |c| {
                let claim = owner.begin_provisional_attempt().unwrap();
                partial_accounted_envelope_scan(&nonce, 1, c, &input, &association, false, claim)
                    .map(|_| ())
            },
            Err(PartialEnvelopeScanError::InvalidFraming),
        );
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (total - 2 * complete, 0));
        let mut foreign = association;
        foreign.product[0] ^= 1;
        unchanged(
            &carrier,
            |c| {
                partial_accounted_envelope_scan(&nonce, 1, c, &input, &foreign, false, claim)
                    .map(|_| ())
            },
            Err(PartialEnvelopeScanError::Envelope(
                EnvelopeError::AssociationRejected,
            )),
        );
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (1, 0));
        assert!(matches!(
            partial_accounted_envelope_scan(
                &nonce,
                0,
                &carrier,
                &input,
                &association,
                false,
                claim
            ),
            Err(PartialEnvelopeScanError::Nonce(NonceError::Work))
        ));
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (0, 0));
    }

    #[test]
    fn partial_scan_shared_exhaustion_remains_sticky() {
        use super::super::super::machine::conformance::Incomplete;
        use super::super::events::SharedReplayBudget;
        let issuer = NonceIssuer::new(1).unwrap();
        let nonce = issuer.issue_inner().unwrap().bind();
        let mut carrier = envelope();
        carrier.input.run_nonce = nonce.value();
        carrier.header.run_nonce = nonce.value();
        carrier.header.event_count = 2;
        carrier.events[0].kind = 2;
        carrier.events[1].kind = 2;
        carrier.events[1].sequence = 1;
        let input = carrier.input;
        let association = carrier.association;
        let owner = SharedReplayBudget::new(5, 0).unwrap();
        unchanged(
            &carrier,
            |c| {
                let claim = owner.begin_provisional_attempt().unwrap();
                partial_accounted_envelope_scan(&nonce, 1, c, &input, &association, false, claim)
                    .map(|_| ())
            },
            Err(PartialEnvelopeScanError::Debit(Incomplete::Work)),
        );
        assert!(matches!(
            owner.begin_provisional_attempt(),
            Err(Incomplete::Work)
        ));
    }

    #[test]
    fn partial_scan_burns_exhausted_evidence_and_unrecorded_nonce_attempts() {
        use super::super::events::SharedReplayBudget;
        let issuer = NonceIssuer::new(2).unwrap();
        let nonce = issuer.issue_inner().unwrap().bind();
        let mut carrier = envelope();
        carrier.input.run_nonce = nonce.value();
        carrier.input.event_budget = 1;
        carrier.header.run_nonce = nonce.value();
        carrier.header.event_capacity = 1;
        carrier.header.event_count = 1;
        carrier.header.evidence = 4;
        carrier.header.flags = 2;
        carrier.header.dropped_events = 1;
        let input = carrier.input;
        let association = carrier.association;
        // Fixed/log scan + all 16 retained identity fields, then a separate
        // duplicate-log scan of fixed plus two visits.
        let owner = SharedReplayBudget::new(1 + 1 + 16 + 1 + 2 + 4, 0).unwrap();
        unchanged(
            &carrier,
            |c| {
                let claim = owner.begin_provisional_attempt().unwrap();
                partial_accounted_envelope_scan(&nonce, 1, c, &input, &association, true, claim)
                    .map(|_| ())
            },
            Err(PartialEnvelopeScanError::ExhaustedEvidence),
        );
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (7, 0)); // Nonce scan and all identity fields; no framing.
                                               // An intentionally malformed local issuance log is a detached control.
        issuer.issued.borrow_mut().push(nonce.value());
        unchanged(
            &carrier,
            |c| {
                partial_accounted_envelope_scan(&nonce, 2, c, &input, &association, true, claim)
                    .map(|_| ())
            },
            Err(PartialEnvelopeScanError::NonceNotRecorded),
        );
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (4, 0)); // Fixed debit and both log entries.
    }

    #[test]
    fn retained_identity_fields_charge_only_when_visited() {
        let mut carrier = envelope();
        let input = carrier.input;
        let association = carrier.association;
        let mut visits = 0;
        let matched = retained_identity_matches(&carrier, &input, &association, &mut || {
            visits += 1;
            Ok(())
        })
        .unwrap();
        assert!(matched);
        assert_eq!(visits, 16);

        use super::super::events::SharedReplayBudget;
        for field in 0..16 {
            carrier.input = input;
            carrier.association = association;
            match field {
                0 => carrier.input.magic[0] ^= 1,
                1 => carrier.input.version ^= 1,
                2 => carrier.input.input_bytes ^= 1,
                3 => carrier.input.root ^= 1,
                4 => carrier.input.slot_budget ^= 1,
                5 => carrier.input.event_budget ^= 1,
                6 => carrier.input.reserved ^= 1,
                7 => carrier.input.fuel_limit ^= 1,
                8 => carrier.input.storage_limit ^= 1,
                9 => carrier.input.call_depth_limit ^= 1,
                10 => carrier.input.expression_depth_limit ^= 1,
                11 => carrier.input.run_nonce ^= 1,
                12 => carrier.association.fixture[0] ^= 1,
                13 => carrier.association.plan[0] ^= 1,
                14 => carrier.association.product[0] ^= 1,
                15 => carrier.association.contract[0] ^= 1,
                _ => unreachable!(),
            }
            let mut visits = 0;
            assert!(
                !retained_identity_matches(&carrier, &input, &association, &mut || {
                    visits += 1;
                    Ok(())
                })
                .unwrap()
            );
            assert_eq!(visits, field + 1, "field {field}");
            let budget = SharedReplayBudget::new(17, 0).unwrap();
            let claim = budget.begin_provisional_attempt().unwrap();
            assert!(matches!(
                precheck_carrier_accounted(&carrier, &input, &association, 1, false, claim),
                Err(EnvelopeError::AssociationRejected)
            ));
            let next = budget.begin_provisional_attempt().unwrap();
            assert_eq!(next.remaining(), (17 - visits, 0), "field {field}");
        }

        // Debit failure occurs before the fifteenth comparison, preserving
        // the prior fourteen debits and preventing a later successful claim.
        use super::super::super::machine::conformance::Incomplete;
        let budget = SharedReplayBudget::new(14, 0).unwrap();
        let claim = budget.begin_provisional_attempt().unwrap();
        assert!(
            retained_identity_matches(&carrier, &input, &association, &mut || {
                claim.charge_work(1).map_err(|_| ())
            })
            .is_err()
        );
        assert_eq!(claim.remaining(), (0, 0));
        drop(claim);
        assert!(matches!(
            budget.begin_provisional_attempt(),
            Err(Incomplete::Work)
        ));
    }

    #[test]
    fn provisional_carrier_and_event_scans_share_the_same_debits() {
        use super::super::super::machine::conformance::Incomplete;
        use super::super::events::{
            framing_is_bounded_accounted, AccountedFraming, SharedReplayBudget,
        };
        let carrier = envelope();
        let input = carrier.input;
        let association = carrier.association;
        // Identity fields, two framing scans, and the product-field mismatch.
        let owner = SharedReplayBudget::new(16 + 3 + 3 + 15, 0).unwrap();
        let claim = owner.begin_provisional_attempt().unwrap();
        let claim =
            match precheck_carrier_accounted(&carrier, &input, &association, 1, false, claim) {
                Ok(AccountedCarrier::Complete(claim)) => claim,
                _ => panic!("synthetic carrier precheck failed"),
            };
        assert_eq!(claim.remaining(), (21, 0));
        let mut events = [carrier.events[0]; 2];
        events[0].kind = 2;
        events[1].kind = 2;
        events[1].sequence = 1;
        let claim = match framing_is_bounded_accounted(&events, 2, claim) {
            Ok(AccountedFraming::Valid(claim)) => claim,
            _ => panic!("synthetic framing failed"),
        };
        assert_eq!(claim.remaining(), (18, 0));
        events[1].sequence = 0;
        assert!(matches!(
            framing_is_bounded_accounted(&events, 2, claim),
            Ok(AccountedFraming::Invalid)
        ));
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (15, 0));
        let mut foreign = association;
        foreign.product[0] ^= 1;
        unchanged(
            &carrier,
            |c| {
                precheck_carrier_accounted(c, &input, &foreign, 1, false, claim).map(|state| {
                    match state {
                        AccountedCarrier::Complete(_) => EvidenceState::Complete,
                        AccountedCarrier::Exhausted => EvidenceState::Exhausted,
                    }
                })
            },
            Err(EnvelopeError::AssociationRejected),
        );
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (0, 0));
        assert!(matches!(
            framing_is_bounded_accounted(&events, 2, claim),
            Err(Incomplete::Work)
        ));
        assert!(matches!(
            owner.begin_provisional_attempt(),
            Err(Incomplete::Work)
        ));
    }

    #[test]
    fn provisional_exhausted_carrier_burns_its_attempt() {
        use super::super::events::SharedReplayBudget;
        let mut carrier = envelope();
        carrier.input.event_budget = 1;
        carrier.header.event_capacity = 1;
        carrier.header.event_count = 1;
        carrier.header.evidence = 4;
        carrier.header.flags = 2;
        carrier.header.dropped_events = 1;
        let input = carrier.input;
        let association = carrier.association;
        let owner = SharedReplayBudget::new(16 + 4, 0).unwrap();
        let claim = owner.begin_provisional_attempt().unwrap();
        unchanged(
            &carrier,
            |c| {
                precheck_carrier_accounted(c, &input, &association, 1, true, claim).map(|state| {
                    match state {
                        AccountedCarrier::Complete(_) => EvidenceState::Complete,
                        AccountedCarrier::Exhausted => EvidenceState::Exhausted,
                    }
                })
            },
            Ok(EvidenceState::Exhausted),
        );
        let next = owner.begin_provisional_attempt().unwrap();
        assert_eq!(next.remaining(), (4, 0));
    }

    #[test]
    fn provisional_no_entry_debits_before_each_visited_row() {
        use super::super::super::machine::conformance::Incomplete;
        use super::super::events::SharedReplayBudget;
        let mut carrier = envelope();
        carrier.input.run_nonce = 0;
        carrier.header = N1HeaderV1 {
            magic: HEADER_MAGIC,
            version: ABI_VERSION,
            header_bytes: 160,
            total_bytes: CARRIER_BYTES as u32,
            primary: 0,
            evidence: 5,
            flags: 1,
            root: NONE32,
            terminal_function: NONE32,
            terminal_block: NONE32,
            terminal_origin: 0,
            fuel_limit: 0,
            fuel_used: 0,
            storage_limit: 0,
            storage_high_water: 0,
            call_depth_limit: 0,
            call_depth_reached: 0,
            expression_depth_limit: 0,
            expression_depth_reached: 0,
            used_slots: 0,
            slot_capacity: 0,
            event_count: 0,
            event_capacity: 0,
            dropped_events: 0,
            rejection_reason: 1,
            trap_lo: 0,
            trap_hi: 0,
            run_nonce: 0,
            final_frames: 0,
            final_values: 0,
            schedule_id: 0,
        };
        let input = carrier.input;
        let association = carrier.association;
        // The no-entry route performs a second actual identity check. A
        // 31-unit owner can fund the first scan and only 15 fields of the
        // second; it fails before touching any slot and remains exhausted.
        let identity_short_owner = SharedReplayBudget::new(2 * 16 - 1, 0).unwrap();
        let identity_short_claim = identity_short_owner.begin_provisional_attempt().unwrap();
        unchanged(
            &carrier,
            |c| {
                precheck_carrier_accounted(c, &input, &association, 0, false, identity_short_claim)
                    .map(|state| match state {
                        AccountedCarrier::Complete(_) => EvidenceState::Complete,
                        AccountedCarrier::Exhausted => EvidenceState::Exhausted,
                    })
            },
            Err(EnvelopeError::Incomplete),
        );
        assert!(matches!(
            identity_short_owner.begin_provisional_attempt(),
            Err(Incomplete::Work)
        ));
        let cost = 2 * 16 + SLOT_CAPACITY + EVENT_CAPACITY;
        let owner = SharedReplayBudget::new(cost, 0).unwrap();
        let claim = owner.begin_provisional_attempt().unwrap();
        unchanged(
            &carrier,
            |c| {
                precheck_carrier_accounted(c, &input, &association, 0, false, claim).map(|state| {
                    match state {
                        AccountedCarrier::Complete(_) => EvidenceState::Complete,
                        AccountedCarrier::Exhausted => EvidenceState::Exhausted,
                    }
                })
            },
            Err(EnvelopeError::AssociationRejected),
        );
        let claim = owner.begin_provisional_attempt().unwrap();
        assert_eq!(claim.remaining(), (0, 0));
        drop(claim);
        carrier.slots[1].owner_function = 1;
        let malformed_owner = SharedReplayBudget::new(32 + 8, 0).unwrap();
        let malformed_claim = malformed_owner.begin_provisional_attempt().unwrap();
        unchanged(
            &carrier,
            |c| {
                precheck_carrier_accounted(c, &input, &association, 0, false, malformed_claim).map(
                    |state| match state {
                        AccountedCarrier::Complete(_) => EvidenceState::Complete,
                        AccountedCarrier::Exhausted => EvidenceState::Exhausted,
                    },
                )
            },
            Err(EnvelopeError::Incomplete),
        );
        let malformed_claim = malformed_owner.begin_provisional_attempt().unwrap();
        assert_eq!(malformed_claim.remaining(), (6, 0));
        drop(malformed_claim);
        let short_owner = SharedReplayBudget::new(32 + 1, 0).unwrap();
        let short_claim = short_owner.begin_provisional_attempt().unwrap();
        unchanged(
            &carrier,
            |c| {
                precheck_carrier_accounted(c, &input, &association, 0, false, short_claim).map(
                    |state| match state {
                        AccountedCarrier::Complete(_) => EvidenceState::Complete,
                        AccountedCarrier::Exhausted => EvidenceState::Exhausted,
                    },
                )
            },
            Err(EnvelopeError::Incomplete),
        );
        assert!(matches!(
            short_owner.begin_provisional_attempt(),
            Err(Incomplete::Work)
        ));
        carrier.slots[1].owner_function = 0;
        carrier.events[0].sequence = 1;
        let event_owner = SharedReplayBudget::new(32 + SLOT_CAPACITY + 1, 0).unwrap();
        let event_claim = event_owner.begin_provisional_attempt().unwrap();
        unchanged(
            &carrier,
            |c| {
                precheck_carrier_accounted(c, &input, &association, 0, false, event_claim).map(
                    |state| match state {
                        AccountedCarrier::Complete(_) => EvidenceState::Complete,
                        AccountedCarrier::Exhausted => EvidenceState::Exhausted,
                    },
                )
            },
            Err(EnvelopeError::Incomplete),
        );
        let event_claim = event_owner.begin_provisional_attempt().unwrap();
        assert_eq!(event_claim.remaining(), (0, 0));
        drop(event_claim);
        let transition_owner = SharedReplayBudget::new(32 + SLOT_CAPACITY, 0).unwrap();
        let transition_claim = transition_owner.begin_provisional_attempt().unwrap();
        unchanged(
            &carrier,
            |c| {
                precheck_carrier_accounted(c, &input, &association, 0, false, transition_claim).map(
                    |state| match state {
                        AccountedCarrier::Complete(_) => EvidenceState::Complete,
                        AccountedCarrier::Exhausted => EvidenceState::Exhausted,
                    },
                )
            },
            Err(EnvelopeError::Incomplete),
        );
        assert!(matches!(
            transition_owner.begin_provisional_attempt(),
            Err(Incomplete::Work)
        ));
        carrier.header.fuel_used = 1;
        let common_owner = SharedReplayBudget::new(32 + 8, 0).unwrap();
        let common_claim = common_owner.begin_provisional_attempt().unwrap();
        unchanged(
            &carrier,
            |c| {
                precheck_carrier_accounted(c, &input, &association, 0, false, common_claim).map(
                    |state| match state {
                        AccountedCarrier::Complete(_) => EvidenceState::Complete,
                        AccountedCarrier::Exhausted => EvidenceState::Exhausted,
                    },
                )
            },
            Err(EnvelopeError::Incomplete),
        );
        let common_claim = common_owner.begin_provisional_attempt().unwrap();
        assert_eq!(common_claim.remaining(), (8, 0));
    }

    #[test]
    fn association_crossing_and_framing_do_not_write_carrier() {
        let mut carrier = envelope();
        let original_input = carrier.input;
        let original_association = carrier.association;
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &original_association, 1, false),
            Ok(EvidenceState::Complete),
        );
        // The expected nonce belongs to a different invocation, even though
        // this synthetic carrier otherwise has a plausible envelope.
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &original_association, 2, false),
            Err(EnvelopeError::AssociationRejected),
        );
        for part in 0..4 {
            carrier.association = original_association;
            match part {
                0 => carrier.association.fixture[0] ^= 1,
                1 => carrier.association.plan[0] ^= 1,
                2 => carrier.association.product[0] ^= 1,
                3 => carrier.association.contract[0] ^= 1,
                _ => unreachable!(),
            }
            unchanged(
                &carrier,
                |c| precheck_carrier(c, &original_input, &original_association, 1, false),
                Err(EnvelopeError::AssociationRejected),
            );
        }
        carrier.association = original_association;
        carrier.input.run_nonce = 2;
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &original_association, 1, false),
            Err(EnvelopeError::AssociationRejected),
        );
        carrier.input = original_input;
        carrier.header.run_nonce = 2;
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &original_association, 1, false),
            Err(EnvelopeError::AssociationRejected),
        );
        carrier.header.run_nonce = 1;
        carrier.header.event_count = EVENT_CAPACITY as u32 + 1;
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &original_association, 1, false),
            Err(EnvelopeError::Incomplete),
        );
        // An association failure is not hidden by a simultaneous malformed
        // semantic envelope, and neither field is rewritten by rejection.
        carrier.association.plan[0] ^= 1;
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &original_association, 1, false),
            Err(EnvelopeError::AssociationRejected),
        );
    }

    #[test]
    fn crossed_distinct_issued_nonces_reject_without_rewriting_either_binding() {
        let issuer = NonceIssuer::new(2).unwrap();
        let first = issuer.issue_inner().unwrap().bind();
        let second = issuer.issue_inner().unwrap().bind();
        assert!(first.is_recorded(2).unwrap().0 && second.is_recorded(2).unwrap().0);
        assert_ne!(first.value(), second.value());
        let mut carrier = envelope();
        carrier.input.run_nonce = first.value();
        carrier.header.run_nonce = first.value();
        let original_input = carrier.input;
        let association = carrier.association;
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &association, first.value(), false),
            Ok(EvidenceState::Complete),
        );
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &association, second.value(), false),
            Err(EnvelopeError::AssociationRejected),
        );
        let mut peer = envelope();
        peer.input.run_nonce = second.value();
        peer.header.run_nonce = second.value();
        peer.association.product[0] ^= 1;
        let peer_input = peer.input;
        let peer_association = peer.association;
        unchanged(
            &peer,
            |c| precheck_carrier(c, &peer_input, &peer_association, second.value(), false),
            Ok(EvidenceState::Complete),
        );
        // Both are only plausible envelopes; swapping either invocation's
        // inputs and association rejects before any semantic comparison.
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &peer_input, &peer_association, second.value(), false),
            Err(EnvelopeError::AssociationRejected),
        );
        unchanged(
            &peer,
            |c| precheck_carrier(c, &original_input, &association, first.value(), false),
            Err(EnvelopeError::AssociationRejected),
        );
        assert!(first.is_recorded(2).unwrap().0 && second.is_recorded(2).unwrap().0);
    }

    #[test]
    fn only_bounded_explicit_exhaustion_framing_is_admitted() {
        let mut carrier = envelope();
        carrier.input.event_budget = 1;
        carrier.header.event_capacity = 1;
        carrier.header.event_count = 1;
        carrier.header.evidence = 4;
        carrier.header.flags = 2;
        carrier.header.dropped_events = 1;
        let original_input = carrier.input;
        let association = carrier.association;
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &association, 1, true),
            Ok(EvidenceState::Exhausted),
        );
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &association, 1, false),
            Err(EnvelopeError::Incomplete),
        );
        carrier.header.dropped_events = 0;
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &association, 1, true),
            Err(EnvelopeError::Incomplete),
        );
    }

    #[test]
    fn no_entry_header_rejection_is_associated_and_nonmutating() {
        let mut carrier = envelope();
        carrier.input.run_nonce = 0;
        let original_input = carrier.input;
        let association = carrier.association;
        carrier.header = N1HeaderV1 {
            magic: HEADER_MAGIC,
            version: ABI_VERSION,
            header_bytes: 160,
            total_bytes: CARRIER_BYTES as u32,
            primary: 0,
            evidence: 5,
            flags: 1,
            root: NONE32,
            terminal_function: NONE32,
            terminal_block: NONE32,
            terminal_origin: 0,
            fuel_limit: 0,
            fuel_used: 0,
            storage_limit: 0,
            storage_high_water: 0,
            call_depth_limit: 0,
            call_depth_reached: 0,
            expression_depth_limit: 0,
            expression_depth_reached: 0,
            used_slots: 0,
            slot_capacity: 0,
            event_count: 0,
            event_capacity: 0,
            dropped_events: 0,
            rejection_reason: 1,
            trap_lo: 0,
            trap_hi: 0,
            run_nonce: 0,
            final_frames: 0,
            final_values: 0,
            schedule_id: 0,
        };
        unchanged(
            &carrier,
            |c| validate_no_entry(c, &original_input, &association),
            Ok(NoEntry::AssociationRejected(1)),
        );
        unchanged(
            &carrier,
            |c| precheck_carrier(c, &original_input, &association, 0, false),
            Err(EnvelopeError::AssociationRejected),
        );
        let mut wrong_association = association;
        wrong_association.product[0] ^= 1;
        unchanged(
            &carrier,
            |c| validate_no_entry(c, &original_input, &wrong_association),
            Err(InputRejection::AssociationRejected),
        );
        // FA4: generated no-entry has no successful semantic depth cuts.
        // Each mutated field must reach the no-entry shape guard unchanged.
        carrier.header.call_depth_reached = 1;
        unchanged(
            &carrier,
            |c| validate_no_entry(c, &original_input, &association),
            Err(InputRejection::Malformed),
        );
        carrier.header.call_depth_reached = 0;
        carrier.header.expression_depth_reached = 1;
        unchanged(
            &carrier,
            |c| validate_no_entry(c, &original_input, &association),
            Err(InputRejection::Malformed),
        );
        carrier.header.expression_depth_reached = 0;
        carrier.events[EVENT_CAPACITY - 1].payload1 = 1;
        unchanged(
            &carrier,
            |c| validate_no_entry(c, &original_input, &association),
            Err(InputRejection::Malformed),
        );
        carrier.events[EVENT_CAPACITY - 1].payload1 = 0;
        carrier.slots[SLOT_CAPACITY - 1].generation = 1;
        unchanged(
            &carrier,
            |c| validate_no_entry(c, &original_input, &association),
            Err(InputRejection::Malformed),
        );
    }
}

// Synthetic observations for owner-scope controls only. This cannot construct
// an authenticated native invocation or admission.
#[cfg(test)]
pub(in crate::execution) fn owner_test_prepare(carrier: &mut N1CarrierV1, nonce: u64) {
    carrier.input = N1InputV1 {
        magic: INPUT_MAGIC,
        version: ABI_VERSION,
        input_bytes: 64,
        root: 2,
        slot_budget: 16,
        event_budget: 16_384,
        reserved: 0,
        fuel_limit: 100,
        storage_limit: 10_000,
        call_depth_limit: 8,
        expression_depth_limit: 8,
        run_nonce: nonce,
    };
    carrier.association = N1AssociationV1 {
        fixture: [1; 32],
        plan: [2; 32],
        product: [3; 32],
        contract: [4; 32],
    };
}

#[cfg(test)]
pub(in crate::execution) fn owner_test_finish(carrier: &mut N1CarrierV1, bad_sequence: bool) {
    let input = carrier.input;
    carrier.header = N1HeaderV1 {
        magic: HEADER_MAGIC,
        version: ABI_VERSION,
        header_bytes: 160,
        total_bytes: CARRIER_BYTES as u32,
        primary: 2,
        evidence: 1,
        flags: 0,
        root: input.root,
        terminal_function: NONE32,
        terminal_block: NONE32,
        terminal_origin: 0,
        fuel_limit: input.fuel_limit,
        fuel_used: 0,
        storage_limit: input.storage_limit,
        storage_high_water: 0,
        call_depth_limit: input.call_depth_limit,
        call_depth_reached: 0,
        expression_depth_limit: input.expression_depth_limit,
        expression_depth_reached: 0,
        used_slots: 0,
        slot_capacity: 16,
        event_count: 2,
        event_capacity: input.event_budget,
        dropped_events: 0,
        rejection_reason: 0,
        trap_lo: 0,
        trap_hi: 0,
        run_nonce: input.run_nonce,
        final_frames: 0,
        final_values: 0,
        schedule_id: SCHEDULE_ID,
    };
    carrier.events[0].kind = 2;
    carrier.events[1].kind = 2;
    carrier.events[1].sequence = if bad_sequence { 0 } else { 1 };
}

/// Copy a synthetic carrier into a separately allocated carrier for an
/// identity-rejection control. This does not authenticate either allocation.
#[cfg(test)]
pub(in crate::execution) fn owner_test_copy_carrier(
    source: &N1CarrierV1,
    destination: &mut N1CarrierV1,
) {
    destination.header = source.header;
    destination.input = source.input;
    destination.association = source.association;
    destination.slots.copy_from_slice(&source.slots);
    destination.events.copy_from_slice(&source.events);
}

#[cfg(test)]
pub(in crate::execution) fn owner_test_carrier_fields_equal(
    left: &N1CarrierV1,
    right: &N1CarrierV1,
) -> bool {
    left.header == right.header
        && left.input == right.input
        && left.association == right.association
        && left.slots == right.slots
        && left.events == right.events
}

/// A framing precheck is deliberately not a validated view. The caller must
/// additionally validate original approval, plan/product association, every
/// event and slot transition, and the final census before comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EnvelopeError {
    AssociationRejected,
    Incomplete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EvidenceState {
    Complete,
    Exhausted,
}

pub(super) fn precheck_carrier(
    carrier: &N1CarrierV1,
    original_input: &N1InputV1,
    original_association: &N1AssociationV1,
    expected_nonce: u64,
    exhaustion_control: bool,
) -> Result<EvidenceState, EnvelopeError> {
    precheck_carrier_inner(
        carrier,
        original_input,
        original_association,
        expected_nonce,
        exhaustion_control,
        &mut || Ok(()),
    )
}

/// Detached, provisional partial debit. One unit per fixed check and visited
/// row does not establish the full frozen accounting cost or authority.
pub(super) enum AccountedCarrier<'b> {
    Complete(super::events::ProvisionalReplayClaim<'b>),
    Exhausted,
}
pub(super) fn precheck_carrier_accounted<'b>(
    carrier: &N1CarrierV1,
    original_input: &N1InputV1,
    original_association: &N1AssociationV1,
    expected_nonce: u64,
    exhaustion_control: bool,
    claim: super::events::ProvisionalReplayClaim<'b>,
) -> Result<AccountedCarrier<'b>, EnvelopeError> {
    let state = precheck_carrier_inner(
        carrier,
        original_input,
        original_association,
        expected_nonce,
        exhaustion_control,
        &mut || claim.charge_work(1).map_err(|_| ()),
    )?;
    match state {
        EvidenceState::Complete => Ok(AccountedCarrier::Complete(claim)),
        EvidenceState::Exhausted => Ok(AccountedCarrier::Exhausted),
    }
}

/// Result of a detached, partially metered scan. It proves neither invocation
/// custody nor a complete accounting schedule and cannot authorize replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PartialEnvelopeScanError {
    Nonce(NonceError),
    NonceNotRecorded,
    Envelope(EnvelopeError),
    ExhaustedEvidence,
    InvalidFraming,
    Debit(super::super::machine::conformance::Incomplete),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum OwnerPartialScanError {
    AssociationRejected,
    Incomplete,
    Nonce(NonceError),
    NonceNotRecorded,
    ExhaustedEvidence,
    InvalidFraming,
    Debit(super::super::machine::conformance::Incomplete),
}

/// Non-authorizing borrowed scan for the owner-held diagnostic path.  The
/// original claim remains held on both success and rejection. This accounts
/// only the existing fixed/visited scan steps; it is not a replay receipt.
fn borrowed_partial_envelope_scan(
    nonce: &BoundNonce<'_>,
    nonce_work_limit: usize,
    carrier: &N1CarrierV1,
    original_input: &N1InputV1,
    original_association: &N1AssociationV1,
    exhaustion_control: bool,
    claim: &super::events::ProvisionalReplayClaim<'_>,
) -> Result<(), OwnerPartialScanError> {
    claim.charge_work(1).map_err(OwnerPartialScanError::Debit)?;
    let issued = nonce
        .issuer
        .issued
        .try_borrow()
        .map_err(|_| OwnerPartialScanError::Nonce(NonceError::LogBusy))?;
    let count = issued.len();
    if count > nonce_work_limit {
        return Err(OwnerPartialScanError::Nonce(NonceError::Work));
    }
    if nonce.value == 0 {
        return Err(OwnerPartialScanError::NonceNotRecorded);
    }
    claim
        .charge_work(count)
        .map_err(OwnerPartialScanError::Debit)?;
    let matched = issued.iter().filter(|&&entry| entry == nonce.value).count() == 1;
    drop(issued);
    if !matched {
        return Err(OwnerPartialScanError::NonceNotRecorded);
    }
    let mut debit = None;
    let result = precheck_carrier_inner(
        carrier,
        original_input,
        original_association,
        nonce.value,
        exhaustion_control,
        &mut || match claim.charge_work(1) {
            Ok(()) => Ok(()),
            Err(error) => {
                debit = Some(error);
                Err(())
            }
        },
    );
    if let Some(error) = debit {
        return Err(OwnerPartialScanError::Debit(error));
    }
    match result {
        Ok(EvidenceState::Complete) => (),
        Ok(EvidenceState::Exhausted) => return Err(OwnerPartialScanError::ExhaustedEvidence),
        Err(EnvelopeError::AssociationRejected) => {
            return Err(OwnerPartialScanError::AssociationRejected)
        }
        Err(EnvelopeError::Incomplete) => return Err(OwnerPartialScanError::Incomplete),
    }
    let count = usize::try_from(carrier.header.event_count)
        .map_err(|_| OwnerPartialScanError::Incomplete)?;
    let events = carrier
        .events
        .get(..count)
        .ok_or(OwnerPartialScanError::Incomplete)?;
    if !super::events::owner_partial_framing(events, carrier.header.event_capacity as usize, claim)
        .map_err(OwnerPartialScanError::Debit)?
    {
        return Err(OwnerPartialScanError::InvalidFraming);
    }
    Ok(())
}

/// Accept only a private owner-issued bundle. This is a partial scan and
/// returns no replay authority; the caller retains its original owner scope.
#[cfg(test)]
pub(in crate::execution) fn synthetic_owner_partial_envelope_scan(
    seal: super::super::machine::conformance::n1::SyntheticOwnerPrecheckSeal<'_, '_>,
    nonce_work_limit: usize,
) -> Result<(), OwnerPartialScanError> {
    let (nonce, carrier, input, association, claim) = seal.into_parts();
    borrowed_partial_envelope_scan(
        nonce,
        nonce_work_limit,
        carrier,
        input,
        association,
        false,
        claim,
    )
}

/// Carry one exclusive provisional claim through the three existing partial
/// scans. Their debits are lower-level bookkeeping, not a proof of the cost
/// of issuance, allocation, product inspection, all fixed checks or cleanup.
/// This is deliberately detached from production admission and `precheck.work`.
pub(super) fn partial_accounted_envelope_scan<'b>(
    nonce: &BoundNonce<'_>,
    nonce_work_limit: usize,
    carrier: &N1CarrierV1,
    original_input: &N1InputV1,
    original_association: &N1AssociationV1,
    exhaustion_control: bool,
    claim: super::events::ProvisionalReplayClaim<'b>,
) -> Result<super::events::ProvisionalReplayClaim<'b>, PartialEnvelopeScanError> {
    match borrowed_partial_envelope_scan(
        nonce,
        nonce_work_limit,
        carrier,
        original_input,
        original_association,
        exhaustion_control,
        &claim,
    ) {
        Ok(()) => Ok(claim),
        Err(OwnerPartialScanError::AssociationRejected) => Err(PartialEnvelopeScanError::Envelope(
            EnvelopeError::AssociationRejected,
        )),
        Err(OwnerPartialScanError::Incomplete) => Err(PartialEnvelopeScanError::Envelope(
            EnvelopeError::Incomplete,
        )),
        Err(OwnerPartialScanError::Nonce(error)) => Err(PartialEnvelopeScanError::Nonce(error)),
        Err(OwnerPartialScanError::NonceNotRecorded) => {
            Err(PartialEnvelopeScanError::NonceNotRecorded)
        }
        Err(OwnerPartialScanError::ExhaustedEvidence) => {
            Err(PartialEnvelopeScanError::ExhaustedEvidence)
        }
        Err(OwnerPartialScanError::InvalidFraming) => Err(PartialEnvelopeScanError::InvalidFraming),
        Err(OwnerPartialScanError::Debit(error)) => Err(PartialEnvelopeScanError::Debit(error)),
    }
}

fn precheck_carrier_inner(
    carrier: &N1CarrierV1,
    original_input: &N1InputV1,
    original_association: &N1AssociationV1,
    expected_nonce: u64,
    exhaustion_control: bool,
    charge: &mut impl FnMut() -> Result<(), ()>,
) -> Result<EvidenceState, EnvelopeError> {
    if !retained_identity_matches(carrier, original_input, original_association, charge)
        .map_err(|_| EnvelopeError::Incomplete)?
    {
        return Err(EnvelopeError::AssociationRejected);
    }
    let h = &carrier.header;
    if h.magic != HEADER_MAGIC
        || h.version != ABI_VERSION
        || h.header_bytes != 160
        || h.total_bytes != CARRIER_BYTES as u32
    {
        return Err(EnvelopeError::Incomplete);
    }
    // Exact generated no-entry records have their own shape and never enter
    // semantic comparison. A malformed purported rejection is incomplete.
    if h.flags & 1 != 0 || h.evidence == 5 || (h.primary == 8 && h.evidence == 3) {
        return match validate_no_entry_inner(carrier, original_input, original_association, charge)
        {
            Ok(NoEntry::AssociationRejected(_)) => Err(EnvelopeError::AssociationRejected),
            _ => Err(EnvelopeError::Incomplete),
        };
    }
    // Nonce mismatch precedes semantic-field validation. Nonce is local to
    // this invocation; it is not used for peer semantic equality.
    if expected_nonce == 0
        || original_input.run_nonce != expected_nonce
        || h.run_nonce != expected_nonce
    {
        return Err(EnvelopeError::AssociationRejected);
    }
    if original_input
        .admit_inner(exhaustion_control, false)
        .is_err()
        || h.root != original_input.root
        || h.fuel_limit != original_input.fuel_limit
        || h.storage_limit != original_input.storage_limit
        || h.call_depth_limit != original_input.call_depth_limit
        || h.expression_depth_limit != original_input.expression_depth_limit
        || h.slot_capacity != SLOT_CAPACITY as u32
        || h.event_capacity != original_input.event_budget
        || h.schedule_id != SCHEDULE_ID
        || h.rejection_reason != 0
        || h.used_slots > SLOT_CAPACITY as u32
        || h.event_count > h.event_capacity
        || h.event_count > EVENT_CAPACITY as u32
        || h.flags & !2 != 0
        || !(2..=7).contains(&h.primary)
    {
        return Err(EnvelopeError::Incomplete);
    }
    match (h.evidence, h.flags, h.dropped_events) {
        (1, 0, 0) => Ok(EvidenceState::Complete),
        (4, 2, dropped) if dropped > 0 && h.event_count == h.event_capacity => {
            Ok(EvidenceState::Exhausted)
        }
        _ => Err(EnvelopeError::Incomplete),
    }
}
