//! Engine-neutral borrowed actual-state custody projection for BED-038 Stage N2B-2b.
//!
//! ActualCustodyView projects live retained session state from either the
//! reference interpreter session or an in-process native shared-object session
//! without owning resource tokens, advancing execution, invoking cleanup,
//! instantiating an interpreter, or inferring missing evidence.
//!
//! Every struct and enum in this module uses concrete types with at most a bare
//! lifetime parameter and zero generic bounds so it satisfies the Rust 1.80.0
//! well-formedness source guard enforced by scripts/verify-rustc-164250.py.

use std::fmt;

use crate::execution::{ExecutionError, ExecutionResult, ExecutionSession, TrustedEvent};
use crate::hir::{FunctionId, RangeTypeId, ResultTag};

use super::driver::NativeBackend;
use super::session::NativeExecutionSessionV2;

/// Execution engine classification recorded in ActualCustodyView provenance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustodyEngineKind {
    /// Reference MIR interpreter persistent session.
    ReferenceInterpreter,
    /// Direct LLVM IR (-O0) position-independent shared object loaded via dlopen.
    DirectLlvmSharedObject,
    /// Restricted C17 (-O0) position-independent shared object loaded via dlopen.
    RestrictedC17SharedObject,
}

/// Engine-specific provenance borrowed directly from the underlying session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustodyEngineProvenance<'a> {
    /// Reference interpreter session realm identifier and selected entry root.
    Interpreter { realm: u64, entry: FunctionId },
    /// In-process native shared-object backend, selected entry root, verified
    /// BowfinAbiV2 version, and borrowed 32-byte SHA-256 digest of the ELF image.
    NativeSharedObject {
        backend: NativeBackend,
        entry: FunctionId,
        abi_version: u32,
        artifact_sha256: &'a [u8; 32],
    },
}

impl<'a> CustodyEngineProvenance<'a> {
    /// Classify the execution engine without losing backend identity.
    pub const fn engine_kind(&self) -> CustodyEngineKind {
        match self {
            Self::Interpreter { .. } => CustodyEngineKind::ReferenceInterpreter,
            Self::NativeSharedObject {
                backend: NativeBackend::Llvm,
                ..
            } => CustodyEngineKind::DirectLlvmSharedObject,
            Self::NativeSharedObject {
                backend: NativeBackend::C,
                ..
            } => CustodyEngineKind::RestrictedC17SharedObject,
        }
    }

    /// Return the selected zero-parameter root entry function identifier.
    pub const fn entry(&self) -> FunctionId {
        match self {
            Self::Interpreter { entry, .. } | Self::NativeSharedObject { entry, .. } => *entry,
        }
    }
}

/// Sole authoritative holder of a live Sensor token at an execution cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustodyHolder {
    /// Owned by an active execution local, parameter, operand, temporary, or
    /// internal Result payload slot.
    ActiveExecution,
    /// Acquired by sensor_open into the runtime acquisition receipt prior to
    /// ordinary Result publication at the given trusted invocation ordinal.
    PendingOpenReceipt { ordinal: u32 },
    /// Consumed into persistent sensor_finish completion custody prior to
    /// fixed-release cursor handoff at the given trusted invocation ordinal.
    PendingCompletion { ordinal: u32 },
    /// Detached into the fixed cleanup release cursor during lexical cleanup or
    /// consuming completion release.
    ReleasingCursor,
}

/// Read-only snapshot of one physical slot in the session custody table up to
/// the historical high-water mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustodySlotSnapshot {
    /// Zero-based physical custody slot index.
    pub slot_index: u32,
    /// True when the physical slot currently retains a live Sensor token.
    pub occupied: bool,
    /// Monotonic one-based acquisition generation assigned to this physical slot.
    pub generation: u32,
    /// Monotonic session-local Sensor identity when occupied, or None when vacated.
    pub sensor_identity: Option<u64>,
}

/// Read-only projection of one live Sensor token and its sole authoritative holder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustodyLiveSensor {
    /// Monotonic session-local Sensor identity assigned at acquisition.
    pub sensor_identity: u64,
    /// Physical custody slot index currently holding the token.
    pub slot_index: u32,
    /// Non-zero physical slot generation preventing stale-handle aliasing.
    pub generation: u32,
    /// Sole authoritative holder responsible for the live Sensor token.
    pub holder: CustodyHolder,
}

/// Explicit lifecycle phase of an active or retained consuming completion protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustodyCompletionPhase {
    /// Envelope reserved before taking ownership from the input temporary.
    Reserved,
    /// Input Sensor atomically moved into persistent completion custody.
    Consumed,
    /// Underlying finish binding invoked and Attempt event recorded.
    Attempted,
    /// Validated ordinary outcome sealed into a protected Result cell.
    OutcomeProtected,
    /// Outcome protected and fixed Sensor release scheduled next.
    ReleasePending,
    /// Live Sensor handed off to the fixed cleanup release cursor.
    Releasing,
    /// Fixed Sensor release succeeded; ordinary delivery not yet published.
    Released,
    /// Protected ordinary Result delivered and Published event recorded.
    Delivered,
}

/// Protected ordinary Result payload retained by consuming completion custody
/// across fixed release and pre-delivery cuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustodyProtectedOutcome {
    /// Ordinary Result variant tag (Ok or Error).
    pub tag: ResultTag,
    /// Approved named-range type identifier (FinishReceipt or SensorError).
    pub ty: RangeTypeId,
    /// Validated range integer payload (1 for FinishReceipt, 3 for SensorError).
    pub value: i64,
}

/// Retained consuming-completion protocol state projected directly from session memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustodyCompletionState {
    /// Approved trusted invocation ordinal of the sensor_finish site.
    pub ordinal: u32,
    /// Exact protocol phase retained in session memory at the current cut.
    pub phase: CustodyCompletionPhase,
    /// Committed irreversible prefix units recorded before a partial finish Error.
    pub prefix_units: u8,
    /// Protected ordinary outcome retained before and across fixed release.
    pub protected_outcome: Option<CustodyProtectedOutcome>,
    /// Live Sensor identity currently held inside completion custody, if not yet
    /// handed off to the fixed cleanup release cursor.
    pub held_sensor_identity: Option<u64>,
}

/// Borrowed primary execution outcome state of the underlying session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustodyPrimaryState<'a> {
    /// Session has been initialized and has not yet executed its root entry.
    Pending,
    /// Root execution completed cleanly with zero retained live resources.
    Complete(&'a ExecutionResult),
    /// Root execution stopped terminally and retained surviving custody state.
    Stopped(&'a ExecutionError),
}

/// Fail-closed projection errors returned when constructing ActualCustodyView.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustodyViewError {
    /// Session was not prepared with an approved trusted profile.
    MissingTrustedSession,
    /// CheckedExecutable lacks approved trusted runtime catalog metadata.
    MissingTrustedAuthority,
    /// Native fixed-capacity audit buffer truncated events and cannot certify completeness.
    AuditTruncated,
    /// Retained session memory violated a conservation, generation, or phase invariant.
    ConservationViolation(&'static str),
}

impl fmt::Display for CustodyViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingTrustedSession => {
                write!(
                    f,
                    "custody view requires an active trusted execution session"
                )
            }
            Self::MissingTrustedAuthority => {
                write!(f, "custody view lacks approved trusted catalog authority")
            }
            Self::AuditTruncated => {
                write!(
                    f,
                    "native custody session audit log truncated fixed capacity"
                )
            }
            Self::ConservationViolation(msg) => {
                write!(f, "custody conservation violation: {msg}")
            }
        }
    }
}

impl std::error::Error for CustodyViewError {}

/// Engine-neutral comparison verdict between two ActualCustodyView projections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustodyCorrespondence {
    /// All engine-neutral custody, fuel, slot, holder, completion, audit, and
    /// primary outcome facts match one-to-one.
    Equal,
    /// Specific first detected discrepancy between the two projected views.
    Mismatch(String),
}

/// Non-owning, read-only borrowed projection of live session custody state.
///
/// ActualCustodyView owns no resource handles, performs zero cleanup on Drop,
/// never advances execution, and validates internal conservation on construction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActualCustodyView<'a> {
    provenance: CustodyEngineProvenance<'a>,
    fuel_spent: u64,
    entries_high_water: u32,
    next_invocation: u64,
    next_sensor_identity: u64,
    slots: Vec<CustodySlotSnapshot>,
    live_sensors: Vec<CustodyLiveSensor>,
    completion: Option<CustodyCompletionState>,
    events: &'a [TrustedEvent],
    primary: CustodyPrimaryState<'a>,
}

impl<'a> ActualCustodyView<'a> {
    /// Construct and validate a read-only custody view from projected session parts.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::execution) fn from_parts(
        provenance: CustodyEngineProvenance<'a>,
        fuel_spent: u64,
        entries_high_water: u32,
        next_invocation: u64,
        next_sensor_identity: u64,
        slots: Vec<CustodySlotSnapshot>,
        mut live_sensors: Vec<CustodyLiveSensor>,
        completion: Option<CustodyCompletionState>,
        events: &'a [TrustedEvent],
        primary: CustodyPrimaryState<'a>,
    ) -> Result<Self, CustodyViewError> {
        // Sort live sensor descriptors by monotonic Sensor identity so view
        // comparison is canonical and independent of physical slot index order.
        live_sensors.sort_by_key(|item| item.sensor_identity);

        let view = Self {
            provenance,
            fuel_spent,
            entries_high_water,
            next_invocation,
            next_sensor_identity,
            slots,
            live_sensors,
            completion,
            events,
            primary,
        };
        view.validate_conservation()?;
        Ok(view)
    }

    /// Project a borrowed ActualCustodyView from a reference interpreter ExecutionSession.
    pub fn from_interpreter_session(
        session: &'a ExecutionSession<'a>,
    ) -> Result<Self, CustodyViewError> {
        session.project_actual_custody_view()
    }

    /// Project a borrowed ActualCustodyView from an internal conformance Session
    /// (including controlled replay and bounded physical-failure runs).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::execution) fn from_conformance_session(
        session: &'a crate::execution::conformance::Session<'a>,
    ) -> Result<Self, CustodyViewError> {
        session.project_actual_custody_view()
    }

    /// Project a borrowed ActualCustodyView from an in-process NativeExecutionSessionV2.
    pub fn from_native_session(
        session: &'a NativeExecutionSessionV2<'a>,
    ) -> Result<Self, CustodyViewError> {
        session.project_actual_custody_view()
    }

    /// Verify internal slot, generation, holder, completion, and primary-state
    /// conservation invariants without modifying or repairing any state.
    fn validate_conservation(&self) -> Result<(), CustodyViewError> {
        if u32::try_from(self.slots.len()).ok() != Some(self.entries_high_water) {
            return Err(CustodyViewError::ConservationViolation(
                "slot snapshot count does not match entries_high_water",
            ));
        }

        let mut occupied_slots = 0usize;
        for (idx, slot) in self.slots.iter().enumerate() {
            if u32::try_from(idx).ok() != Some(slot.slot_index) {
                return Err(CustodyViewError::ConservationViolation(
                    "non-contiguous physical slot_index in custody snapshot",
                ));
            }
            if slot.generation == 0 {
                return Err(CustodyViewError::ConservationViolation(
                    "physical slot below entries_high_water has zero generation",
                ));
            }
            if slot.occupied {
                occupied_slots += 1;
                let Some(id) = slot.sensor_identity else {
                    return Err(CustodyViewError::ConservationViolation(
                        "occupied custody slot lacks Sensor identity",
                    ));
                };
                if id >= self.next_sensor_identity {
                    return Err(CustodyViewError::ConservationViolation(
                        "occupied custody slot Sensor identity exceeds next_sensor_identity",
                    ));
                }
            } else if slot.sensor_identity.is_some() {
                return Err(CustodyViewError::ConservationViolation(
                    "vacated custody slot retains stale Sensor identity",
                ));
            }
        }

        if occupied_slots != self.live_sensors.len() {
            return Err(CustodyViewError::ConservationViolation(
                "occupied physical slot count disagrees with live_sensors count",
            ));
        }

        for pair in self.live_sensors.windows(2) {
            if pair[0].sensor_identity >= pair[1].sensor_identity {
                return Err(CustodyViewError::ConservationViolation(
                    "duplicate or unsorted live Sensor identity",
                ));
            }
        }

        let mut pending_open_holders = 0usize;
        let mut pending_completion_holders = 0usize;
        let mut releasing_holders = 0usize;

        for live in &self.live_sensors {
            let Some(slot) = self.slots.get(live.slot_index as usize) else {
                return Err(CustodyViewError::ConservationViolation(
                    "live Sensor references out-of-range physical slot_index",
                ));
            };
            if !slot.occupied
                || slot.generation != live.generation
                || slot.sensor_identity != Some(live.sensor_identity)
            {
                return Err(CustodyViewError::ConservationViolation(
                    "live Sensor descriptor disagrees with physical slot table",
                ));
            }
            match live.holder {
                CustodyHolder::ActiveExecution => {}
                CustodyHolder::PendingOpenReceipt { .. } => pending_open_holders += 1,
                CustodyHolder::PendingCompletion { .. } => pending_completion_holders += 1,
                CustodyHolder::ReleasingCursor => releasing_holders += 1,
            }
        }

        if pending_open_holders > 1 || pending_completion_holders > 1 || releasing_holders > 1 {
            return Err(CustodyViewError::ConservationViolation(
                "multiple live Sensors claim the same singleton protocol holder",
            ));
        }
        // A pending open receipt is mutually exclusive with any active completion
        // record (including Reserved, Released, and Delivered phases that hold
        // zero PendingCompletion or ReleasingCursor tokens) as well as any live
        // PendingCompletion or ReleasingCursor holder.
        if pending_open_holders != 0
            && (self.completion.is_some()
                || pending_completion_holders != 0
                || releasing_holders != 0)
        {
            return Err(CustodyViewError::ConservationViolation(
                "pending open receipt cannot coexist with completion or release cursor",
            ));
        }

        if let Some(comp) = &self.completion {
            match comp.phase {
                CustodyCompletionPhase::Reserved => {
                    if comp.held_sensor_identity.is_some()
                        || comp.protected_outcome.is_some()
                        || pending_completion_holders != 0
                    {
                        return Err(CustodyViewError::ConservationViolation(
                            "Reserved completion cannot own Sensor or protected outcome yet",
                        ));
                    }
                }
                CustodyCompletionPhase::Consumed | CustodyCompletionPhase::Attempted => {
                    let Some(held_id) = comp.held_sensor_identity else {
                        return Err(CustodyViewError::ConservationViolation(
                            "Consumed/Attempted completion lacks held_sensor_identity",
                        ));
                    };
                    if comp.protected_outcome.is_some()
                        || !self.live_sensors.iter().any(|s| {
                            s.sensor_identity == held_id
                                && s.holder
                                    == (CustodyHolder::PendingCompletion {
                                        ordinal: comp.ordinal,
                                    })
                        })
                    {
                        return Err(CustodyViewError::ConservationViolation(
                            "Consumed/Attempted completion holder mismatch",
                        ));
                    }
                }
                CustodyCompletionPhase::OutcomeProtected
                | CustodyCompletionPhase::ReleasePending => {
                    let Some(held_id) = comp.held_sensor_identity else {
                        return Err(CustodyViewError::ConservationViolation(
                            "OutcomeProtected/ReleasePending completion lacks held_sensor_identity",
                        ));
                    };
                    if comp.protected_outcome.is_none()
                        || !self.live_sensors.iter().any(|s| {
                            s.sensor_identity == held_id
                                && s.holder
                                    == (CustodyHolder::PendingCompletion {
                                        ordinal: comp.ordinal,
                                    })
                        })
                    {
                        return Err(CustodyViewError::ConservationViolation(
                            "OutcomeProtected/ReleasePending completion lacks protected outcome or holder",
                        ));
                    }
                }
                CustodyCompletionPhase::Releasing => {
                    if comp.held_sensor_identity.is_some()
                        || comp.protected_outcome.is_none()
                        || releasing_holders != 1
                    {
                        return Err(CustodyViewError::ConservationViolation(
                            "Releasing completion requires protected outcome and sole ReleasingCursor holder",
                        ));
                    }
                }
                CustodyCompletionPhase::Released | CustodyCompletionPhase::Delivered => {
                    if comp.held_sensor_identity.is_some()
                        || comp.protected_outcome.is_none()
                        || pending_completion_holders != 0
                        || releasing_holders != 0
                    {
                        return Err(CustodyViewError::ConservationViolation(
                            "Released/Delivered completion cannot retain live completion or release holder",
                        ));
                    }
                }
            }
        } else if pending_completion_holders != 0 {
            return Err(CustodyViewError::ConservationViolation(
                "PendingCompletion holder present without active completion state",
            ));
        }

        match self.primary {
            CustodyPrimaryState::Pending => {
                if self.fuel_spent != 0
                    || !self.slots.is_empty()
                    || !self.live_sensors.is_empty()
                    || self.completion.is_some()
                    || !self.events.is_empty()
                {
                    return Err(CustodyViewError::ConservationViolation(
                        "Pending session has non-initial fuel, slots, completion, or audit events",
                    ));
                }
            }
            CustodyPrimaryState::Complete(_) => {
                if !self.live_sensors.is_empty() || self.completion.is_some() {
                    return Err(CustodyViewError::ConservationViolation(
                        "Complete session cannot retain live Sensors or active completion state",
                    ));
                }
            }
            CustodyPrimaryState::Stopped(_) => {}
        }

        Ok(())
    }

    /// Borrowed engine provenance (interpreter realm or native shared-object SHA-256).
    pub const fn provenance(&self) -> CustodyEngineProvenance<'a> {
        self.provenance
    }

    /// Engine kind classification of the projected session.
    pub const fn engine_kind(&self) -> CustodyEngineKind {
        self.provenance.engine_kind()
    }

    /// Selected zero-parameter root entry function identifier.
    pub const fn entry(&self) -> FunctionId {
        self.provenance.entry()
    }

    /// True once root execution has either completed or stopped terminally.
    pub const fn is_finished(&self) -> bool {
        !matches!(self.primary, CustodyPrimaryState::Pending)
    }

    /// True when the session stopped terminally on a trap, configured limit,
    /// host failure, or integrity check.
    pub const fn is_stopped(&self) -> bool {
        matches!(self.primary, CustodyPrimaryState::Stopped(_))
    }

    /// Exact execution step fuel spent by the session up to the current cut.
    pub const fn fuel_spent(&self) -> u64 {
        self.fuel_spent
    }

    /// Count of currently live, un-released Sensor tokens retained by the session.
    pub fn live_sensor_count(&self) -> usize {
        self.live_sensors.len()
    }

    /// Historical peak physical custody-slot count reached during the session.
    pub const fn entries_high_water(&self) -> u32 {
        self.entries_high_water
    }

    /// Monotonic counter of accepted trusted invocations in this session.
    pub const fn next_invocation(&self) -> u64 {
        self.next_invocation
    }

    /// Monotonic counter of minted session-local Sensor identities.
    pub const fn next_sensor_identity(&self) -> u64 {
        self.next_sensor_identity
    }

    /// Read-only slice of physical custody slots from 0 up to entries_high_water.
    pub fn slots(&self) -> &[CustodySlotSnapshot] {
        &self.slots
    }

    /// Read-only slice of currently live Sensor tokens sorted by Sensor identity.
    pub fn live_sensors(&self) -> &[CustodyLiveSensor] {
        &self.live_sensors
    }

    /// Retained consuming-completion protocol state, if a sensor_finish invocation
    /// is active or stopped mid-protocol before delivery cleared it.
    pub fn completion(&self) -> Option<&CustodyCompletionState> {
        self.completion.as_ref()
    }

    /// Borrowed slice of chronological trusted audit events recorded by the session.
    pub const fn events(&self) -> &'a [TrustedEvent] {
        self.events
    }

    /// Borrowed primary outcome state (Pending, Complete, or Stopped).
    pub const fn primary(&self) -> CustodyPrimaryState<'a> {
        self.primary
    }

    /// Compare all engine-neutral custody, slot, generation, sole-holder,
    /// completion-phase, committed-prefix, protected-outcome, audit-event, fuel,
    /// and primary-outcome facts against another ActualCustodyView.
    pub fn corresponds_to(&self, other: &ActualCustodyView<'_>) -> CustodyCorrespondence {
        if self.entry() != other.entry() {
            return CustodyCorrespondence::Mismatch(format!(
                "entry mismatch: {:?} vs {:?}",
                self.entry(),
                other.entry()
            ));
        }
        if self.is_finished() != other.is_finished() || self.is_stopped() != other.is_stopped() {
            return CustodyCorrespondence::Mismatch(format!(
                "terminal status mismatch: (finished={}, stopped={}) vs (finished={}, stopped={})",
                self.is_finished(),
                self.is_stopped(),
                other.is_finished(),
                other.is_stopped()
            ));
        }
        if self.fuel_spent != other.fuel_spent {
            return CustodyCorrespondence::Mismatch(format!(
                "fuel_spent mismatch: {} vs {}",
                self.fuel_spent, other.fuel_spent
            ));
        }
        if self.entries_high_water != other.entries_high_water {
            return CustodyCorrespondence::Mismatch(format!(
                "entries_high_water mismatch: {} vs {}",
                self.entries_high_water, other.entries_high_water
            ));
        }
        if self.next_invocation != other.next_invocation {
            return CustodyCorrespondence::Mismatch(format!(
                "next_invocation mismatch: {} vs {}",
                self.next_invocation, other.next_invocation
            ));
        }
        if self.next_sensor_identity != other.next_sensor_identity {
            return CustodyCorrespondence::Mismatch(format!(
                "next_sensor_identity mismatch: {} vs {}",
                self.next_sensor_identity, other.next_sensor_identity
            ));
        }
        if self.slots != other.slots {
            return CustodyCorrespondence::Mismatch(format!(
                "physical slots mismatch: {:?} vs {:?}",
                self.slots, other.slots
            ));
        }
        if self.live_sensors != other.live_sensors {
            return CustodyCorrespondence::Mismatch(format!(
                "live_sensors mismatch: {:?} vs {:?}",
                self.live_sensors, other.live_sensors
            ));
        }
        if self.completion != other.completion {
            return CustodyCorrespondence::Mismatch(format!(
                "completion custody mismatch: {:?} vs {:?}",
                self.completion, other.completion
            ));
        }
        if self.events != other.events {
            return CustodyCorrespondence::Mismatch(format!(
                "trusted audit events mismatch: {:?} vs {:?}",
                self.events, other.events
            ));
        }
        if !primary_states_correspond(self.primary, other.primary) {
            return CustodyCorrespondence::Mismatch(format!(
                "primary outcome mismatch: {:?} vs {:?}",
                self.primary, other.primary
            ));
        }
        CustodyCorrespondence::Equal
    }
}

// Compare two borrowed primary outcome states across engines, comparing
// ExecutionError spans by their authoritative line and column coordinates and
// call-trace function identities rather than AST byte-offset fields not carried
// in static native rodata stop tables.
fn primary_states_correspond(a: CustodyPrimaryState<'_>, b: CustodyPrimaryState<'_>) -> bool {
    match (a, b) {
        (CustodyPrimaryState::Pending, CustodyPrimaryState::Pending) => true,
        (CustodyPrimaryState::Complete(ra), CustodyPrimaryState::Complete(rb)) => ra == rb,
        (CustodyPrimaryState::Stopped(ea), CustodyPrimaryState::Stopped(eb)) => {
            ea.kind == eb.kind
                && ea.origin.line == eb.origin.line
                && ea.origin.column == eb.origin.column
                && ea.expression.map(|s| (s.line, s.column))
                    == eb.expression.map(|s| (s.line, s.column))
                && ea.trace_truncated == eb.trace_truncated
                && ea.trace.len() == eb.trace.len()
                && ea.trace.iter().zip(eb.trace.iter()).all(|(ta, tb)| {
                    ta.function == tb.function
                        && ta.call_site.line == tb.call_site.line
                        && ta.call_site.column == tb.call_site.column
                })
        }
        _ => false,
    }
}

#[cfg(test)]
mod issue_226_coverage_tests {
    use std::process::Command;

    use crate::execution::native_v2::{
        abi::{
            compute_result_abi_layout, NativeTarget, BOWFIN_ABI_V2_VERSION,
            LLVM_DATALAYOUT_X86_64_LINUX_GNU, TARGET_TRIPLE_X86_64_LINUX_GNU,
        },
        admit::{admit_entry, admit_named_entry, NativeAdmitError, RejectionReason},
        custody_view::{ActualCustodyView, CustodyCorrespondence, CustodyViewError},
        driver::{
            admit_native_build_for_target, resolve_authentic_gcc_for_target, resolve_pinned_llc,
            NativeBackend, NativeBuildError, NativeBuildRequest, NativeOutputMode,
        },
        emit_c::emit_c17,
        emit_llvm::emit_llvm_ir,
        plan::{PlanCleanupScopeDeclV2, PlanOpV2, PlanTypeV2, StopSiteId, TempId},
        prepare_named_native_module_v2,
        session::{NativeExecutionSessionV2, NativeSessionConfigV2, NativeSessionError},
        validate::{PlanValidationError, ValidatedNativePlanV2},
        NativeEmitErrorV2, NativePrepareErrorV2,
    };
    use crate::execution::{
        execute, prepare_execution, prepare_execution_with_profile, AdmissionLimits,
        ExecutionError, ExecutionLimits, ExecutionResult, ExecutionSession,
    };
    use crate::hir::{BorrowKind, FunctionId, Place, ReferentType};
    use crate::trusted::{Grants, Scenario, Selection};

    const ISSUE_226_ORDINARY_NATIVE_FIXTURE: &str = "
type Val = range 0..100;
type ErrCode = range 1..5;
record Boxed { v: Val }

function echo_bool(v: bool) -> bool {
    return v;
}

function mk_val(v: Val) -> Val {
    return v;
}

function mk_err(e: ErrCode) -> ErrCode {
    return e;
}

function unpack_or_fallback(r: Result<success: Val, failure: ErrCode>, fallback: Val) -> Boxed {
    match r {
        Ok(v) => { return Boxed { v: v }; }
        Error(_e) => { return Boxed { v: fallback }; }
    }
}

function discard_two_results(
    first: Result<success: Val, failure: ErrCode>,
    second: Result<success: Val, failure: ErrCode>
) {
    match first {
        Ok(_a) => {}
        Error(_ea) => {}
    }
    match second {
        Ok(_b) => {}
        Error(_eb) => {}
    }
}

function root_bool_eq_sc_and_temps() -> Val {
    let eq_true = echo_bool(true) == echo_bool(true);
    let eq_false = echo_bool(true) == echo_bool(false);
    let combined = (eq_true == !eq_false)
        && (false || echo_bool(true))
        && !(true && echo_bool(false));

    let mut holder = Boxed { v: 10 };
    holder = unpack_or_fallback(Ok(mk_val(25)), 5);
    discard_two_results(Ok(holder.v), Error(mk_err(2)));

    if combined == true {
        holder = unpack_or_fallback(Error(mk_err(3)), 42);
        return holder.v;
    }
    return 0;
}

function root_void() {
    discard_two_results(Ok(mk_val(7)), Error(mk_err(1)));
}

function root_bool() -> bool {
    return (echo_bool(false) == echo_bool(false)) && (false || echo_bool(true));
}

function root_nested_res() -> Result<
    success: Result<success: Val, failure: ErrCode>,
    failure: ErrCode
> {
    if echo_bool(true) == true {
        return Ok(Ok(mk_val(33)));
    }
    return Error(mk_err(4));
}
";

    const ISSUE_226_RESOURCE_RESULT_CLEANUP_FIXTURE: &str = "
function mk_reading(v: Reading) -> Reading {
    return v;
}

function read_then_drop_open_result_param(
    param_res: Result<success: Sensor, failure: SensorError>
) -> Result<success: Reading, failure: SensorError> effects io {
    match param_res {
        Ok(s) => {
            let val = sensor_read(&s) or return;
            return Ok(val);
        }
        Error(e) => {
            return Error(e);
        }
    }
}

function finish_open_result_param(
    moved_param: Result<success: Sensor, failure: SensorError>
) -> Result<success: FinishReceipt, failure: SensorError> effects io {
    match moved_param {
        Ok(s) => { return sensor_finish(s); }
        Error(e) => { return Error(e); }
    }
}

function root_resource_result_cleanup() -> Result<success: Reading, failure: SensorError> effects io {
    let first_open = sensor_open();
    let sample_val = read_then_drop_open_result_param(first_open) or return;
    let second_open = sensor_open();
    let active_open = second_open;
    let _receipt = finish_open_result_param(active_open) or return;
    return Ok(mk_reading(11) + sample_val - sample_val);
}
";

    // Verify offline emission of CompareBoolEq, short-circuit && and || diamonds,
    // ReplaceOwned and CallNoValue Result temporary regions, void/bool/nested-Result
    // roots, and Stage N2B-2 resource-bearing Result<Sensor, SensorError> local and
    // parameter lexical cleanup across NativePlanV2, MIR replay validation, Direct
    // LLVM IR emission, and zero-backtick Restricted C17 emission.
    #[test]
    fn issue_226_bool_eq_short_circuit_resource_results_and_temp_regions_emit_valid_code() {
        let wide_limits = AdmissionLimits {
            tokens: 2048,
            frontend_work: 10_000_000_000_000_000,
            working_storage: 1_073_741_824,
            diagnostic_storage: 4_194_304,
            ..AdmissionLimits::default()
        };
        let ord_exec = prepare_execution(ISSUE_226_ORDINARY_NATIVE_FIXTURE, wide_limits)
            .expect("prepare Issue 226 ordinary native fixture");

        for (root, expected) in [
            ("root_bool_eq_sc_and_temps", "Val(42)"),
            ("root_void", "()"),
            ("root_bool", "Bool(true)"),
            ("root_nested_res", "Ok(Ok(Val(33)))"),
        ] {
            let entry = ord_exec.entry(root).expect(root);
            let val = execute(&ord_exec, entry, ExecutionLimits::default()).expect(root);
            if root == "root_void" {
                assert_eq!(val, ExecutionResult::NoValue);
            } else {
                assert_eq!(
                    ord_exec.render_result(&val, 4096).unwrap(),
                    expected,
                    "{root}"
                );
            }

            let prepared = prepare_named_native_module_v2(&ord_exec, root).expect(root);
            let ir_a = prepared.emit_llvm_ir().expect("emit llvm A");
            let ir_b = prepared.emit_llvm_ir().expect("emit llvm B");
            assert_eq!(ir_a, ir_b, "{root}: LLVM IR must be deterministic");

            let c_a = prepared.emit_c17().expect("emit c17 A");
            let c_b = prepared.emit_c17().expect("emit c17 B");
            assert_eq!(c_a, c_b, "{root}: C17 must be deterministic");
            assert!(
                !c_a.contains('\x60'),
                "{root}: C17 must contain zero backticks"
            );

            if root == "root_bool_eq_sc_and_temps" {
                assert!(
                    prepared.plan().functions.iter().any(|f| {
                        f.blocks.iter().any(|b| {
                            b.ops
                                .iter()
                                .any(|op| matches!(op, PlanOpV2::CompareBoolEq { .. }))
                        })
                    }),
                    "expected CompareBoolEq in lowered NativePlanV2"
                );
                assert!(ir_a.contains("icmp eq i8"));
            }
        }

        for (scenario, expected_render) in [
            (Scenario::Sample, "Ok(Reading(11))"),
            (Scenario::NoSensor, "Error(SensorError(1))"),
        ] {
            let sel =
                Selection::sensor_demo(scenario, Grants::ALL, &["root_resource_result_cleanup"])
                    .unwrap()
                    .with_sensor_limit(3)
                    .unwrap();
            let res_exec = prepare_execution_with_profile(
                ISSUE_226_RESOURCE_RESULT_CLEANUP_FIXTURE,
                wide_limits,
                &sel,
            )
            .expect("prepare resource-bearing Result cleanup fixture");

            let entry = res_exec.entry("root_resource_result_cleanup").unwrap();
            let mut interp_sess =
                ExecutionSession::new(&res_exec, entry, ExecutionLimits::default()).unwrap();
            let val = interp_sess.advance().expect("interpreter run").clone();
            assert_eq!(res_exec.render_result(&val, 4096).unwrap(), expected_render);

            let prepared =
                prepare_named_native_module_v2(&res_exec, "root_resource_result_cleanup")
                    .expect("admit, lower, and validate resource-bearing Result cleanup");
            let ir = prepared.emit_llvm_ir().expect("emit llvm");
            let c17 = prepared.emit_c17().expect("emit c17");
            assert!(ir.contains("@bowfin_rt_v2_cleanup_transferred_result_slot"));
            assert!(ir.contains("%cleanup_moved_local_"));
            assert!(ir.contains("%cleanup_moved_param_"));
            assert!(c17.contains("bowfin_rt_v2_cleanup_transferred_result_slot"));
            assert!(c17.contains("cleanup_moved_local_"));
            assert!(c17.contains("cleanup_moved_param_"));
            assert!(!c17.contains('\x60'));
        }
    }

    // Live 3-way native differential parity (Interpreter == Direct LLVM -O0 ==
    // Restricted C17 -O0) across linked native executables and in-process dlopen
    // NativeExecutionSessionV2 instances, including step-by-step fuel sweeps and
    // ActualCustodyView::from_native_session on resource-bearing Result cleanup.
    #[test]
    #[ignore = "requires authentic llc (BOWFIN_LLC / llc-18 / llc) and gcc (BOWFIN_GCC / gcc); run with --ignored"]
    fn three_way_issue_226_bool_eq_temp_regions_resource_results_and_session_roots() {
        let host_target =
            NativeTarget::host().expect("Issue 226 3-way test requires a supported host target");
        let llc = resolve_pinned_llc(None).expect("resolve pinned llc");
        let gcc =
            resolve_authentic_gcc_for_target(None, host_target).expect("resolve authentic gcc");
        let wide_limits = AdmissionLimits {
            tokens: 2048,
            frontend_work: 10_000_000_000_000_000,
            working_storage: 1_073_741_824,
            diagnostic_storage: 4_194_304,
            ..AdmissionLimits::default()
        };
        let ord_exec = prepare_execution(ISSUE_226_ORDINARY_NATIVE_FIXTURE, wide_limits)
            .expect("prepare Issue 226 ordinary fixture");

        let scratch_dir =
            std::env::temp_dir().join(format!("bowfin-issue226-3way-{}", std::process::id()));
        std::fs::create_dir_all(&scratch_dir).expect("create scratch dir");

        for root in [
            "root_bool_eq_sc_and_temps",
            "root_void",
            "root_bool",
            "root_nested_res",
        ] {
            let entry = ord_exec.entry(root).unwrap();
            let interp_full = execute(&ord_exec, entry, ExecutionLimits::default()).unwrap();

            // Verify linked native executables on both LLVM and C17 backends.
            for (backend, tag) in [(NativeBackend::Llvm, "llvm"), (NativeBackend::C, "c17")] {
                let exe_path = scratch_dir.join(format!(
                    "{root}_{tag}_exe{}",
                    host_target.executable_suffix()
                ));
                admit_native_build_for_target(&ord_exec, root, host_target)
                    .expect("admit native executable")
                    .finish(&NativeBuildRequest {
                        mode: NativeOutputMode::Executable(backend),
                        output_path: exe_path.clone(),
                        llc_override: Some(llc.clone()),
                        gcc_override: Some(gcc.clone()),
                    })
                    .expect("link native executable");
                let out = Command::new(&exe_path).output().expect("run native exe");
                assert!(out.status.success(), "{root} {tag} failed");
                let stdout_str = String::from_utf8_lossy(&out.stdout);
                let expected_line =
                    format!("{}\n", ord_exec.render_result(&interp_full, 4096).unwrap());
                assert_eq!(stdout_str, expected_line, "{root} {tag}");
                let _ = std::fs::remove_file(&exe_path);

                // Verify in-process dlopen NativeExecutionSessionV2 parity.
                let mut cfg = NativeSessionConfigV2::new(backend, ExecutionLimits::default());
                cfg.llc_override = Some(llc.clone());
                cfg.gcc_override = Some(gcc.clone());
                let mut sess =
                    NativeExecutionSessionV2::new(&ord_exec, root, &cfg).expect("open DSO session");
                assert_eq!(sess.entry(), entry);
                assert!(sess.events().is_empty());
                let native_res = sess.advance().expect("advance DSO root").clone();
                assert_eq!(native_res, interp_full, "{root} {backend:?}");
                assert!(sess.fuel_spent() > 0);
            }
        }

        // Full 3-way dlopen session + step-by-step fuel sweep on resource-bearing
        // Result<Sensor, SensorError> local and parameter cleanup.
        for scenario in [Scenario::Sample, Scenario::NoSensor] {
            let sel =
                Selection::sensor_demo(scenario, Grants::ALL, &["root_resource_result_cleanup"])
                    .unwrap()
                    .with_sensor_limit(3)
                    .unwrap();
            let res_exec = prepare_execution_with_profile(
                ISSUE_226_RESOURCE_RESULT_CLEANUP_FIXTURE,
                wide_limits,
                &sel,
            )
            .unwrap();
            let root = "root_resource_result_cleanup";
            let entry = res_exec.entry(root).unwrap();

            let mut full_interp =
                ExecutionSession::new(&res_exec, entry, ExecutionLimits::default()).unwrap();
            let _ = full_interp.advance();
            let full_iv = ActualCustodyView::from_interpreter_session(&full_interp).unwrap();
            let exact_fuel = full_iv.fuel_spent();

            let prefix = host_target.shared_library_prefix();
            let suffix = host_target.shared_library_suffix();
            let llvm_so =
                scratch_dir.join(format!("{prefix}res_cleanup_{scenario:?}_llvm{suffix}"));
            let c17_so = scratch_dir.join(format!("{prefix}res_cleanup_{scenario:?}_c17{suffix}"));
            for (backend, so_path) in [(NativeBackend::Llvm, &llvm_so), (NativeBackend::C, &c17_so)]
            {
                admit_native_build_for_target(&res_exec, root, host_target)
                    .unwrap()
                    .finish(&NativeBuildRequest {
                        mode: NativeOutputMode::SharedObject(backend),
                        output_path: so_path.clone(),
                        llc_override: Some(llc.clone()),
                        gcc_override: Some(gcc.clone()),
                    })
                    .expect("link shared object");
            }

            for step_budget in 1..=exact_fuel {
                let lim = ExecutionLimits {
                    steps: step_budget,
                    ..ExecutionLimits::default()
                };
                let mut si = ExecutionSession::new(&res_exec, entry, lim).unwrap();
                let mut sl = NativeExecutionSessionV2::from_shared_object(
                    &res_exec,
                    root,
                    NativeBackend::Llvm,
                    &llvm_so,
                    lim,
                )
                .unwrap();
                let mut sc = NativeExecutionSessionV2::from_shared_object(
                    &res_exec,
                    root,
                    NativeBackend::C,
                    &c17_so,
                    lim,
                )
                .unwrap();
                let oi = si.advance().cloned();
                let ol = sl.advance().cloned();
                let oc = sc.advance().cloned();
                match (&oi, &ol, &oc) {
                    (Ok(vi), Ok(vl), Ok(vc)) => {
                        assert_eq!(vi, vl, "{scenario:?} step {step_budget} llvm ok");
                        assert_eq!(vi, vc, "{scenario:?} step {step_budget} c17 ok");
                    }
                    (Err(ei), Err(el), Err(ec)) => {
                        let ri = res_exec.render_error(ei, 4096);
                        assert_eq!(
                            ri,
                            res_exec.render_error(el, 4096),
                            "{scenario:?} step {step_budget} llvm err"
                        );
                        assert_eq!(
                            ri,
                            res_exec.render_error(ec, 4096),
                            "{scenario:?} step {step_budget} c17 err"
                        );
                    }
                    _ => panic!(
                        "3-way outcome kind mismatch at {scenario:?} step {step_budget}: {oi:?} vs {ol:?} vs {oc:?}"
                    ),
                }

                let iv = ActualCustodyView::from_interpreter_session(&si).unwrap();
                let lv = ActualCustodyView::from_native_session(&sl).unwrap();
                let cv = ActualCustodyView::from_native_session(&sc).unwrap();
                assert_eq!(sl.events(), lv.events());
                assert_eq!(sc.events(), cv.events());
                assert_eq!(iv.corresponds_to(&lv), CustodyCorrespondence::Equal);
                assert_eq!(iv.corresponds_to(&cv), CustodyCorrespondence::Equal);
            }
            let _ = std::fs::remove_file(&llvm_so);
            let _ = std::fs::remove_file(&c17_so);
        }
        let _ = std::fs::remove_dir_all(&scratch_dir);
    }

    // Verify offline fail-closed unit guards across ABI arithmetic overflow,
    // all RejectionReason labels, error Display implementations across admit,
    // driver, custody_view, session, emit_c, emit_llvm, and native_v2, root
    // resource egress admission rejections, nonexistent shared-object paths
    // exercising NativeSessionError::ArtifactIo (shared-object I/O failure),
    // ActualCustodyView correspondence mismatch reporting, and emitter plan
    // header and scalar/cleanup invariant guards.
    #[test]
    fn issue_226_native_v2_display_abi_admit_custody_and_emitter_fail_closed_guards() {
        // 1. Overflow guards in compute_result_abi_layout across u32 boundaries.
        assert_eq!(compute_result_abi_layout(u32::MAX, 8, 8, 8), None);
        assert_eq!(compute_result_abi_layout(u32::MAX - 7, 8, 8, 8), None);
        assert_eq!(compute_result_abi_layout(8, 8, u32::MAX - 8, 8), None);

        // 2. RejectionReason labels and error Display formatting across native_v2.
        let all_reasons = [
            RejectionReason::TrustedProfile,
            RejectionReason::VerifiedFunction,
            RejectionReason::VerifiedParameterType,
            RejectionReason::EscapingReferenceReturn,
            RejectionReason::CleanupFlowPresent,
            RejectionReason::TemporariesFlowPresent,
            RejectionReason::InvalidRecordLayout,
            RejectionReason::InvalidResultLayout,
            RejectionReason::ResourceType,
            RejectionReason::InvalidRangeBounds,
            RejectionReason::IfValueInMir,
            RejectionReason::TrustedCall,
            RejectionReason::VerifiedFieldAccess,
            RejectionReason::VerifiedOldField,
            RejectionReason::MalformedMirCoordinate,
        ];
        for reason in all_reasons {
            assert!(!reason.label().is_empty());
        }

        // Verified function entry rejection and Display formatting on NativeAdmitError
        // and NativePrepareErrorV2.
        let ver_exec = prepare_execution(
            include_str!("../../../examples/battery_ok.bow"),
            AdmissionLimits::default(),
        )
        .unwrap();
        let ver_id = FunctionId(0);
        let Err(NativeAdmitError::Entry(ver_entry_err)) = admit_entry(&ver_exec, ver_id) else {
            panic!("verified function must fail closed at native_v2 entry extraction");
        };
        assert!(!NativeAdmitError::Entry(ver_entry_err)
            .to_string()
            .is_empty());
        let entry_err_disp =
            NativePrepareErrorV2::Admit(admit_named_entry(&ver_exec, "missing").err().unwrap())
                .to_string();
        assert!(!entry_err_disp.is_empty());
        let lower_err_disp =
            NativePrepareErrorV2::Lower(ExecutionError::integrity("lower guard")).to_string();
        assert!(lower_err_disp.contains("lower guard"));
        let val_err = PlanValidationError {
            function: None,
            block: None,
            message: "plan guard",
        };
        assert!(NativePrepareErrorV2::Validate(val_err.clone())
            .to_string()
            .contains("plan guard"));
        assert!(NativeEmitErrorV2::Validate(val_err)
            .to_string()
            .contains("plan guard"));

        // Root resource-bearing Result egress fails closed, and tampering with
        // the approved trusted catalog on an otherwise valid sensor-demo root
        // produces RejectionReason::TrustedProfile and exercises Display formatting
        // on NativeRejectionReport and NativeAdmitError::Rejected.
        let egress_src = "
fn return_sensor_root() -> Result<success: Sensor, failure: SensorError> effects io {
    return sensor_open();
}
fn valid_sensor_root() -> Result<success: FinishReceipt, failure: SensorError> effects io {
    let s = sensor_open() or return;
    return sensor_finish(s);
}
";
        let sensor_sel = Selection::sensor_demo(
            Scenario::Sample,
            Grants::ALL,
            &["return_sensor_root", "valid_sensor_root"],
        )
        .unwrap();
        let mut sensor_exec =
            prepare_execution_with_profile(egress_src, AdmissionLimits::default(), &sensor_sel)
                .unwrap();
        assert!(admit_named_entry(&sensor_exec, "return_sensor_root").is_err());

        sensor_exec.trusted.as_mut().unwrap().invocations[0].ordinal = 99;
        assert!(admit_named_entry(&sensor_exec, "valid_sensor_root").is_err());

        let unapproved_exec = crate::execution::prepare_synthetic(
            crate::hir::resources::fixture_with("fn sample(){let a=acquire();}"),
            AdmissionLimits::default(),
        )
        .unwrap();
        let Err(NativeAdmitError::Rejected(synth_rep)) =
            admit_named_entry(&unapproved_exec, "sample")
        else {
            panic!("synthetic record-resource cleanup must reject at native_v2 admission");
        };
        assert!(synth_rep.has_reason(RejectionReason::CleanupFlowPresent));
        assert!(synth_rep.to_string().contains("native admission rejected"));
        assert!(NativeAdmitError::Rejected(synth_rep)
            .to_string()
            .contains("native admission rejected"));

        // 3. Display coverage for NativeBuildError, CustodyViewError, and NativeSessionError,
        // plus passing a nonexistent shared-object path to exercise
        // NativeSessionError::ArtifactIo (shared-object I/O failure).
        assert!(
            NativeBuildError::Execution(ExecutionError::integrity("exec err"))
                .to_string()
                .contains("exec err")
        );
        assert!(NativeBuildError::Internal("int err".into())
            .to_string()
            .contains("native codegen internal failure: int err"));
        assert!(NativeBuildError::Toolchain("tool err".into())
            .to_string()
            .contains("detected host/tool failure: tool err"));

        for cv_err in [
            CustodyViewError::MissingTrustedSession,
            CustodyViewError::MissingTrustedAuthority,
            CustodyViewError::AuditTruncated,
            CustodyViewError::ConservationViolation("slot drift"),
        ] {
            assert!(!cv_err.to_string().is_empty());
        }

        for sess_err in [
            NativeSessionError::UnsupportedPlatform("non-linux"),
            NativeSessionError::Build(NativeBuildError::Toolchain("gcc missing".into())),
            NativeSessionError::InvalidLimits(ExecutionError::integrity("bad limits")),
            NativeSessionError::ArtifactIo("io fail".into()),
            NativeSessionError::DlopenFailed("dlopen fail".into()),
            NativeSessionError::MissingSymbol {
                symbol: "sym",
                detail: "null".into(),
            },
            NativeSessionError::HandshakeMismatch("abi mismatch".into()),
            NativeSessionError::ModuleAssociationMismatch("sha mismatch".into()),
            NativeSessionError::RuntimeInitFailed("init fail"),
        ] {
            assert!(!sess_err.to_string().is_empty());
        }

        let ord_exec = prepare_execution(
            "type P = range 0..10; record Boxed { v: P } fn helper(x: P) -> P { return x; } fn demo() -> P { let b = Boxed { v: 3 }; return helper(b.v); }",
            AdmissionLimits::default(),
        )
        .unwrap();
        let missing_so =
            std::env::temp_dir().join("bowfin-issue226-nonexistent-shared-artifact.dll");
        let missing_err = NativeExecutionSessionV2::from_shared_object(
            &ord_exec,
            "demo",
            NativeBackend::C,
            &missing_so,
            ExecutionLimits::default(),
        )
        .err()
        .expect("missing shared-object path must fail closed");
        if NativeTarget::host().is_some() {
            assert!(matches!(missing_err, NativeSessionError::ArtifactIo(_)));
            assert!(missing_err
                .to_string()
                .contains("shared-object I/O failure"));
        } else {
            assert!(matches!(
                missing_err,
                NativeSessionError::UnsupportedPlatform(_)
            ));
        }

        // 4. CustodyCorrespondence::Mismatch diagnostics between two distinct
        // interpreter sessions (pending vs completed, and different entries).
        let dual_sensor_src = "
fn first_entry() -> Result<success: Reading, failure: SensorError> effects io {
    let s = sensor_open() or return;
    let r = sensor_read(&s) or return;
    let _d = sensor_finish(s) or return;
    return Ok(r);
}
fn second_entry() -> Result<success: FinishReceipt, failure: SensorError> effects io {
    let s = sensor_open() or return;
    return sensor_finish(s);
}
";
        let dual_sel = Selection::sensor_demo(
            Scenario::Sample,
            Grants::ALL,
            &["first_entry", "second_entry"],
        )
        .unwrap();
        let dual_exec =
            prepare_execution_with_profile(dual_sensor_src, AdmissionLimits::default(), &dual_sel)
                .unwrap();
        let s_pending = ExecutionSession::new(
            &dual_exec,
            dual_exec.entry("first_entry").unwrap(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut s_done = ExecutionSession::new(
            &dual_exec,
            dual_exec.entry("first_entry").unwrap(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let _ = s_done.advance();
        let s_other = ExecutionSession::new(
            &dual_exec,
            dual_exec.entry("second_entry").unwrap(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let v_pending = ActualCustodyView::from_interpreter_session(&s_pending).unwrap();
        let v_done = ActualCustodyView::from_interpreter_session(&s_done).unwrap();
        let v_other = ActualCustodyView::from_interpreter_session(&s_other).unwrap();
        assert!(matches!(
            v_pending.corresponds_to(&v_done),
            CustodyCorrespondence::Mismatch(msg) if msg.contains("terminal status mismatch")
        ));
        assert!(matches!(
            v_pending.corresponds_to(&v_other),
            CustodyCorrespondence::Mismatch(msg) if msg.contains("entry mismatch")
        ));

        // 5. Direct emitter fail-closed invariant guards on forged plans across
        // both emit_c17 and emit_llvm_ir, plus NativeEmitErrorV2 Display arms.
        let prepared = prepare_named_native_module_v2(&ord_exec, "demo").unwrap();
        let base_plan = prepared.plan().clone();

        let mut bad_abi = base_plan.clone();
        bad_abi.abi_version = BOWFIN_ABI_V2_VERSION + 1;
        let v_abi = ValidatedNativePlanV2::forge_for_emitter_test(&ord_exec, &bad_abi);
        let c_abi_err = NativeEmitErrorV2::C17(emit_c17(&v_abi).unwrap_err());
        let l_abi_err = NativeEmitErrorV2::Llvm(emit_llvm_ir(&v_abi).unwrap_err());
        assert!(c_abi_err
            .to_string()
            .contains("unsupported BowfinAbiV2 version"));
        assert!(l_abi_err
            .to_string()
            .contains("unsupported BowfinAbiV2 version"));
        let _ = TARGET_TRIPLE_X86_64_LINUX_GNU;
        let _ = LLVM_DATALAYOUT_X86_64_LINUX_GNU;

        let mut bad_triple = base_plan.clone();
        bad_triple.target_triple = "aarch64-unknown-none".to_string();
        let v_triple = ValidatedNativePlanV2::forge_for_emitter_test(&ord_exec, &bad_triple);
        assert!(emit_c17(&v_triple)
            .unwrap_err()
            .to_string()
            .contains("unsupported target triple"));
        assert!(emit_llvm_ir(&v_triple)
            .unwrap_err()
            .to_string()
            .contains("unsupported target triple"));

        let mut bad_dl = base_plan.clone();
        bad_dl.llvm_datalayout = "e-p:32:32".to_string();
        let v_dl = ValidatedNativePlanV2::forge_for_emitter_test(&ord_exec, &bad_dl);
        assert!(emit_llvm_ir(&v_dl)
            .unwrap_err()
            .message()
            .contains("unsupported LLVM datalayout"));

        let mut empty_rec_plan = base_plan.clone();
        empty_rec_plan.records[0].fields.clear();
        let v_empty_rec = ValidatedNativePlanV2::forge_for_emitter_test(&ord_exec, &empty_rec_plan);
        assert!(emit_c17(&v_empty_rec).is_err());
        assert!(emit_llvm_ir(&v_empty_rec).is_err());

        let mut param_root_plan = base_plan.clone();
        param_root_plan.root.entry = base_plan
            .functions
            .iter()
            .find(|f| f.name == "helper")
            .unwrap()
            .id;
        let v_param_root =
            ValidatedNativePlanV2::forge_for_emitter_test(&ord_exec, &param_root_plan);
        assert!(emit_c17(&v_param_root)
            .unwrap_err()
            .to_string()
            .contains("zero parameters"));
        assert!(emit_llvm_ir(&v_param_root)
            .unwrap_err()
            .to_string()
            .contains("zero parameters"));

        // Forged non-scalar DerefRead and CleanupLocalOwner targeting a non-resource local.
        let rec_id = base_plan.records[0].id;
        let local0 = base_plan.functions[0].locals[0].id;
        let mut bad_deref = base_plan.clone();
        bad_deref.functions[0].temps[0].ty = PlanTypeV2::SharedRef(ReferentType::Record(rec_id));
        bad_deref.functions[0].blocks[0].ops.insert(
            0,
            PlanOpV2::DerefRead {
                dst: TempId(0),
                reference: Place::Local(local0),
                referent: ReferentType::Record(rec_id),
            },
        );
        let v_deref = ValidatedNativePlanV2::forge_for_emitter_test(&ord_exec, &bad_deref);
        assert!(emit_c17(&v_deref).is_err());
        assert!(emit_llvm_ir(&v_deref).is_err());

        let mut bad_cleanup_local = base_plan;
        bad_cleanup_local.functions[0].has_resource_custody_frame = true;
        bad_cleanup_local.functions[0]
            .cleanup_scopes
            .push(PlanCleanupScopeDeclV2 {
                scope_id: 0,
                owners_lifo: vec![local0],
            });
        bad_cleanup_local.functions[0].blocks[0].ops.insert(
            0,
            PlanOpV2::CleanupLocalOwner {
                local: local0,
                site: StopSiteId(0),
            },
        );
        let v_clean = ValidatedNativePlanV2::forge_for_emitter_test(&ord_exec, &bad_cleanup_local);
        assert!(emit_c17(&v_clean)
            .unwrap_err()
            .to_string()
            .contains("CleanupLocalOwner targets non-resource local"));
        assert!(emit_llvm_ir(&v_clean)
            .unwrap_err()
            .to_string()
            .contains("CleanupLocalOwner targets non-resource local"));
        let _ = BorrowKind::Shared;
    }
}
