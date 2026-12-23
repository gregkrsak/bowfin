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
