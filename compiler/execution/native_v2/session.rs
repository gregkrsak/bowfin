//! In-process dlopen native execution session and fail-closed ABI handshake
//! loader for BED-038 Stage N2B-2b.
//!
//! NativeExecutionSessionV2 compiles or loads a hardened position-independent
//! ELF shared object (.so) emitted by either Direct LLVM IR (-O0) or Restricted
//! C17 (-O0), verifies its static runtime ABI handshake and full module
//! metadata association against ValidatedNativePlanV2 before invoking any
//! native code, owns private per-session execution and custody memory with zero
//! shared .bss aliasing across sessions, decodes typed Bowfin outcomes and
//! audit events directly from native memory with zero interpreter execution,
//! and projects borrowed ActualCustodyView snapshots across normal, fuel-cut,
//! and physical-failure runs.
//!
//! Every struct and enum in this module uses concrete types with at most a bare
//! lifetime parameter and zero generic bounds so it satisfies the Rust 1.80.0
//! well-formedness source guard enforced by scripts/verify-rustc-164250.py.

use std::alloc::{alloc_zeroed, handle_alloc_error, Layout};
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
use std::ffi::CString;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::fmt;
use std::fs;
use std::mem::{align_of, offset_of, size_of};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::bounded::START;
use crate::execution::{
    CallTrace, CheckedExecutable, ErrorKind, ExecutionError, ExecutionLimits, ExecutionResult,
    RangeValue, ResultLayer, ResultPayload, RuntimeValue, TrustedEvent,
};
use crate::hir::{FunctionId, RangeTypeId, RecordId, ResultTag, ResultTypeId};
use crate::lexer::Span;
use crate::trusted::Binding;

use super::abi::{
    reconstruct_trap_value, BowfinCustodySessionV2, BowfinExecCtx, BowfinHostOpsV2,
    BowfinModuleMetaV2, BowfinResourceHandleV2, BowfinRuntimeHandshakeV2, BowfinStatus,
    NativeTarget, ObjectFormat, TargetEnvironment, AUDIT_KIND_ATTEMPT, AUDIT_KIND_FINISH_PREFIX,
    AUDIT_KIND_FINISH_PROTECTED, AUDIT_KIND_PUBLISHED, AUDIT_KIND_RECEIVED,
    AUDIT_KIND_RELEASE_ATTEMPT, AUDIT_KIND_RELEASE_COMPLETE, AUDIT_KIND_RELEASE_FAILURE,
    BOWFIN_ABI_V2_VERSION, FINISH_PHASE_ATTEMPTED, FINISH_PHASE_CONSUMED, FINISH_PHASE_DELIVERED,
    FINISH_PHASE_NONE, FINISH_PHASE_OUTCOME_PROTECTED, FINISH_PHASE_RELEASED,
    FINISH_PHASE_RELEASE_PENDING, FINISH_PHASE_RELEASING, FINISH_PHASE_RESERVED,
    HOST_PHASE_AFTER_PROTECTION, HOST_PHASE_BEFORE_ATTEMPT, HOST_PHASE_BEFORE_DELIVERY,
    HOST_PHASE_BEFORE_HANDOFF, HOST_PHASE_HANDOFF_ACCEPTED, MAX_AUDIT_EVENTS, MAX_CUSTODY_SLOTS,
    MAX_ROOT_RET_BYTES, NO_SITE_ID, RET_KIND_VOID, STOP_SUBKIND_HOST_BOUNDARY_FAILURE,
    STOP_SUBKIND_HOST_RELEASE_FAILURE, STOP_SUBKIND_LIVE_SENSOR_COUNT,
};
use super::admit::NativeAdmitError;
use super::custody_view::{
    ActualCustodyView, CustodyCompletionPhase, CustodyCompletionState, CustodyEngineProvenance,
    CustodyHolder, CustodyLiveSensor, CustodyPrimaryState, CustodyProtectedOutcome,
    CustodySlotSnapshot, CustodyViewError,
};
use super::driver::{
    compile_prepared_shared_object, NativeBackend, NativeBuildError, NativeOutputMode,
};
use super::emit_llvm::{plan_type_meta_tag, root_return_metadata};
use super::pe_audit::{audit_pe_coff_dll_bytes_classified, PeDllAuditError};
use super::plan::{NativePlanV2, PlanResultDeclV2, PlanTypeV2};
use super::validate::ValidatedNativePlanV2;
use super::{
    prepare_named_native_module_v2_for_target, NativePrepareErrorV2, PreparedNativeModuleV2,
};

static SESSION_SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);

/// Maximum nesting depth permitted when decoding materialized native Result chains.
const MAX_RESULT_DECODE_DEPTH: usize = 32;

/// Maximum diagnostic byte length copied from POSIX dlerror strings.
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
const MAX_DLERROR_BYTES: usize = 256;

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
const RTLD_NOW: c_int = 0x00002;

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
const RTLD_LOCAL: c_int = 0;

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
    fn dlerror() -> *const c_char;
}

// Win32 dynamic-link library loader bindings from kernel32.dll for Windows
// PE-COFF (.dll) in-process execution sessions on x86_64-pc-windows-gnu hosts.
#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
    fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;
    fn FreeLibrary(h_lib_module: *mut c_void) -> c_int;
    fn GetLastError() -> u32;
}

type FnCtxInitV2 = unsafe extern "C" fn(
    ctx: *mut BowfinExecCtx,
    steps: u64,
    call_depth_limit: u32,
    expr_depth_limit: u32,
    trace_limit: u32,
);

type FnCustodySessionInitV2 = unsafe extern "C" fn(
    session: *mut BowfinCustodySessionV2,
    scenario: u32,
    grants_mask: u32,
    sensor_limit: u32,
) -> c_int;

type FnCtxBindSensorDemoV2 =
    unsafe extern "C" fn(ctx: *mut BowfinExecCtx, session: *mut BowfinCustodySessionV2) -> c_int;

type FnCtxBindHostOpsV2 = unsafe extern "C" fn(
    ctx: *mut BowfinExecCtx,
    session: *mut BowfinCustodySessionV2,
    host_ops: *const BowfinHostOpsV2,
) -> c_int;

type FnSensorDemoHostOpsV2 = unsafe extern "C" fn() -> *const BowfinHostOpsV2;

type FnN2bSlotsAreZeroedV2 = unsafe extern "C" fn(ctx: *const BowfinExecCtx) -> c_int;

type FnInvokeRootV2 = unsafe extern "C" fn(
    ctx: *mut BowfinExecCtx,
    meta: *const BowfinModuleMetaV2,
    out_ret: *mut c_void,
) -> u32;

/// Immutable provenance recorded for the dlopen-loaded native ELF shared object
/// after runtime ABI handshake and BowfinModuleMetaV2 descriptor-table
/// association checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeArtifactProvenanceV2 {
    /// Stage N2 backend identity recorded for the shared object (caller-supplied
    /// on from_shared_object under BowfinAbiV2 version 4 until Stage N3 adds
    /// DSO-authenticated backend and instruction-body digest binding).
    pub backend: NativeBackend,
    /// Verified BowfinAbiV2 version reported by the runtime handshake symbol.
    pub abi_version: u32,
    /// Byte length of the validated ELF shared-object image staged into dlopen.
    pub byte_len: usize,
    /// FIPS 180-4 SHA-256 digest of the exact ELF shared-object bytes staged into dlopen.
    pub artifact_sha256: [u8; 32],
}

/// Configuration for compiling and opening an in-process NativeExecutionSessionV2.
#[derive(Clone, Debug)]
pub struct NativeSessionConfigV2 {
    /// Native backend (Direct LLVM IR -O0 or Restricted C17 -O0) to compile and load.
    pub backend: NativeBackend,
    /// Validated execution fuel, call-depth, expression-depth, and trace limits.
    pub limits: ExecutionLimits,
    /// Optional explicit path override for the pinned llc static compiler.
    pub llc_override: Option<PathBuf>,
    /// Optional explicit path override for authentic GNU gcc.
    pub gcc_override: Option<PathBuf>,
}

impl NativeSessionConfigV2 {
    /// Construct a session configuration for backend and limits using default tool discovery.
    pub fn new(backend: NativeBackend, limits: ExecutionLimits) -> Self {
        Self {
            backend,
            limits,
            llc_override: None,
            gcc_override: None,
        }
    }
}

/// Fail-closed error classification for in-process native shared-object session setup.
#[derive(Debug)]
pub enum NativeSessionError {
    /// Host target is not x86_64-unknown-linux-gnu.
    UnsupportedPlatform(&'static str),
    /// Admission, plan validation, or shared-object compilation failed.
    Build(NativeBuildError),
    /// ExecutionLimits or entry validation failed before session creation.
    InvalidLimits(ExecutionError),
    /// Reading or staging the shared-object file failed.
    ArtifactIo(String),
    /// POSIX dlopen rejected the shared-object image.
    DlopenFailed(String),
    /// Required BowfinAbiV2 symbol was absent or null in the loaded shared object.
    MissingSymbol {
        symbol: &'static str,
        detail: String,
    },
    /// Static BowfinRuntimeHandshakeV2 disagreed with the compiler ABI version or struct layout.
    HandshakeMismatch(String),
    /// Loaded BowfinModuleMetaV2 disagreed with ValidatedNativePlanV2 or CheckedExecutable.
    ModuleAssociationMismatch(String),
    /// Runtime context or fixed-capacity custody table initialization rejected its inputs.
    RuntimeInitFailed(&'static str),
}

impl fmt::Display for NativeSessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedPlatform(msg) => write!(f, "unsupported platform: {msg}"),
            Self::Build(err) => write!(f, "{err}"),
            Self::InvalidLimits(err) => write!(f, "{err}"),
            Self::ArtifactIo(msg) => write!(f, "shared-object I/O failure: {msg}"),
            Self::DlopenFailed(msg) => write!(f, "dlopen failed: {msg}"),
            Self::MissingSymbol { symbol, detail } => {
                write!(f, "missing required native symbol {symbol}: {detail}")
            }
            Self::HandshakeMismatch(msg) => write!(f, "native ABI handshake mismatch: {msg}"),
            Self::ModuleAssociationMismatch(msg) => {
                write!(f, "native module association mismatch: {msg}")
            }
            Self::RuntimeInitFailed(msg) => {
                write!(f, "native runtime initialization failed: {msg}")
            }
        }
    }
}

impl std::error::Error for NativeSessionError {}

/// Internal protocol seam phases for bounded physical-failure injection in
/// controlled 3-way conformance tests.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum NativeHostPhaseV2 {
    BeforeHandoff,
    HandoffAccepted,
    BeforeAttempt,
    AfterProtection,
    BeforeDelivery,
}

impl NativeHostPhaseV2 {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::execution) const fn code(self) -> u32 {
        match self {
            Self::BeforeHandoff => HOST_PHASE_BEFORE_HANDOFF,
            Self::HandoffAccepted => HOST_PHASE_HANDOFF_ACCEPTED,
            Self::BeforeAttempt => HOST_PHASE_BEFORE_ATTEMPT,
            Self::AfterProtection => HOST_PHASE_AFTER_PROTECTION,
            Self::BeforeDelivery => HOST_PHASE_BEFORE_DELIVERY,
        }
    }
}

/// Internal deterministic response item for one trusted invocation in controlled
/// 3-way conformance tests.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum NativeControlledResponseV2 {
    OpenSuccess,
    OpenError(i64),
    ReadOk(i64),
    ReadError(i64),
    FinishOk,
    FinishError { code: i64, prefix_units: u8 },
}

/// Internal controlled host script driving deterministic responses, release
/// outcomes, and bounded physical-failure phase cuts without modifying the
/// public execution API.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Debug, Default)]
pub(in crate::execution) struct NativeHostControlV2 {
    /// When true, every reached trusted operation and release must have an
    /// explicit scripted entry or fail closed with an integrity stop.
    pub(in crate::execution) strict_responses: bool,
    /// Scripted binding responses keyed by zero-based session invocation counter.
    pub(in crate::execution) responses: Vec<(u64, NativeControlledResponseV2)>,
    /// Scripted fixed-release outcomes keyed by session-local Sensor identity.
    pub(in crate::execution) release_outcomes: Vec<(u64, bool)>,
    /// Bounded physical-failure cuts keyed by (ordinal, invocation, phase).
    pub(in crate::execution) phase_cuts: Vec<(u32, u64, NativeHostPhaseV2)>,
}

struct NativeHostControlStateV2 {
    script: NativeHostControlV2,
    used_responses: usize,
    used_releases: usize,
    triggered_phase_cuts: usize,
}

/// Heap-pinned envelope placing BowfinCustodySessionV2 at byte offset 0 so C
/// host-binding callbacks receiving *mut BowfinCustodySessionV2 can recover
/// per-session control state without global variables or thread-local state.
#[repr(C)]
struct HostedCustodyEnvelopeV2 {
    custody: BowfinCustodySessionV2,
    default_ops: *const BowfinHostOpsV2,
    control: Option<NativeHostControlStateV2>,
}

const _: () = {
    assert!(offset_of!(HostedCustodyEnvelopeV2, custody) == 0);
};

impl HostedCustodyEnvelopeV2 {
    /// Allocate HostedCustodyEnvelopeV2 directly on the heap via alloc_zeroed so
    /// unoptimized debug builds never materialize an 82 KB struct temporary on
    /// the Rust call stack.
    fn allocate_boxed(
        default_ops: *const BowfinHostOpsV2,
        control: Option<NativeHostControlV2>,
    ) -> Box<Self> {
        let layout = Layout::new::<Self>();
        // SAFETY: HostedCustodyEnvelopeV2 has non-zero size (over 82 KB).
        // BowfinCustodySessionV2 is a repr(C) plain-old-data aggregate for which
        // all-zero bytes are valid, and default_ops and control are initialized
        // explicitly via ptr::write before Box::from_raw takes ownership.
        unsafe {
            let raw = alloc_zeroed(layout).cast::<Self>();
            if raw.is_null() {
                handle_alloc_error(layout);
            }
            std::ptr::addr_of_mut!((*raw).default_ops).write(default_ops);
            let state = control.map(|script| NativeHostControlStateV2 {
                script,
                used_responses: 0,
                used_releases: 0,
                triggered_phase_cuts: 0,
            });
            std::ptr::addr_of_mut!((*raw).control).write(state);
            Box::from_raw(raw)
        }
    }
}

unsafe extern "C" fn controlled_sensor_open(
    session: *mut BowfinCustodySessionV2,
    expected_sensor: u64,
    out_tag: *mut u8,
    out_err: *mut i64,
) -> c_int {
    if session.is_null() || out_tag.is_null() || out_err.is_null() {
        return 0;
    }
    let env = unsafe { &mut *session.cast::<HostedCustodyEnvelopeV2>() };
    let Some(invocation) = env.custody.next_invocation.checked_sub(1) else {
        return 0;
    };
    if let Some(ctrl) = env.control.as_mut() {
        if let Some((_, resp)) = ctrl
            .script
            .responses
            .iter()
            .find(|(inv, _)| *inv == invocation)
        {
            ctrl.used_responses += 1;
            match *resp {
                NativeControlledResponseV2::OpenSuccess => {
                    unsafe {
                        *out_tag = 0;
                        *out_err = 1;
                    }
                    return 1;
                }
                NativeControlledResponseV2::OpenError(code) => {
                    unsafe {
                        *out_tag = 1;
                        *out_err = code;
                    }
                    return 1;
                }
                _ => return 0,
            }
        }
        if ctrl.script.strict_responses {
            return 0;
        }
    }
    if env.default_ops.is_null() {
        return 0;
    }
    let Some(default_open) = (unsafe { (*env.default_ops).sensor_open }) else {
        return 0;
    };
    unsafe { default_open(session, expected_sensor, out_tag, out_err) }
}

unsafe extern "C" fn controlled_sensor_read(
    session: *mut BowfinCustodySessionV2,
    observed_identity: u64,
    out_tag: *mut u8,
    out_val: *mut i64,
) -> c_int {
    if session.is_null() || out_tag.is_null() || out_val.is_null() {
        return 0;
    }
    let env = unsafe { &mut *session.cast::<HostedCustodyEnvelopeV2>() };
    let Some(invocation) = env.custody.next_invocation.checked_sub(1) else {
        return 0;
    };
    if let Some(ctrl) = env.control.as_mut() {
        if let Some((_, resp)) = ctrl
            .script
            .responses
            .iter()
            .find(|(inv, _)| *inv == invocation)
        {
            ctrl.used_responses += 1;
            match *resp {
                NativeControlledResponseV2::ReadOk(reading) => {
                    unsafe {
                        *out_tag = 0;
                        *out_val = reading;
                    }
                    return 1;
                }
                NativeControlledResponseV2::ReadError(code) => {
                    unsafe {
                        *out_tag = 1;
                        *out_val = code;
                    }
                    return 1;
                }
                _ => return 0,
            }
        }
        if ctrl.script.strict_responses {
            return 0;
        }
    }
    if env.default_ops.is_null() {
        return 0;
    }
    let Some(default_read) = (unsafe { (*env.default_ops).sensor_read }) else {
        return 0;
    };
    unsafe { default_read(session, observed_identity, out_tag, out_val) }
}

unsafe extern "C" fn controlled_sensor_finish(
    session: *mut BowfinCustodySessionV2,
    sensor_identity: u64,
    out_tag: *mut u8,
    out_val: *mut i64,
    out_prefix_units: *mut u8,
) -> c_int {
    if session.is_null() || out_tag.is_null() || out_val.is_null() || out_prefix_units.is_null() {
        return 0;
    }
    let env = unsafe { &mut *session.cast::<HostedCustodyEnvelopeV2>() };
    let Some(invocation) = env.custody.next_invocation.checked_sub(1) else {
        return 0;
    };
    if let Some(ctrl) = env.control.as_mut() {
        if let Some((_, resp)) = ctrl
            .script
            .responses
            .iter()
            .find(|(inv, _)| *inv == invocation)
        {
            ctrl.used_responses += 1;
            match *resp {
                NativeControlledResponseV2::FinishOk => {
                    unsafe {
                        *out_tag = 0;
                        *out_val = 1;
                        *out_prefix_units = 0;
                    }
                    return 1;
                }
                NativeControlledResponseV2::FinishError { code, prefix_units } => {
                    unsafe {
                        *out_tag = 1;
                        *out_val = code;
                        *out_prefix_units = prefix_units;
                    }
                    return 1;
                }
                _ => return 0,
            }
        }
        if ctrl.script.strict_responses {
            return 0;
        }
    }
    if env.default_ops.is_null() {
        return 0;
    }
    let Some(default_finish) = (unsafe { (*env.default_ops).sensor_finish }) else {
        return 0;
    };
    unsafe { default_finish(session, sensor_identity, out_tag, out_val, out_prefix_units) }
}

unsafe extern "C" fn controlled_sensor_release(
    session: *mut BowfinCustodySessionV2,
    sensor_identity: u64,
) -> c_int {
    if session.is_null() {
        return 0;
    }
    let env = unsafe { &mut *session.cast::<HostedCustodyEnvelopeV2>() };
    if let Some(ctrl) = env.control.as_mut() {
        if let Some((_, ok)) = ctrl
            .script
            .release_outcomes
            .iter()
            .find(|(id, _)| *id == sensor_identity)
        {
            ctrl.used_releases += 1;
            return c_int::from(*ok);
        }
        if ctrl.script.strict_responses {
            return 0;
        }
    }
    if env.default_ops.is_null() {
        return 0;
    }
    let Some(default_release) = (unsafe { (*env.default_ops).sensor_release }) else {
        return 0;
    };
    unsafe { default_release(session, sensor_identity) }
}

unsafe extern "C" fn controlled_phase_gate(
    session: *mut BowfinCustodySessionV2,
    ordinal: u32,
    invocation: u64,
    phase: u32,
) -> c_int {
    if session.is_null() {
        return 0;
    }
    let env = unsafe { &mut *session.cast::<HostedCustodyEnvelopeV2>() };
    if let Some(ctrl) = env.control.as_mut() {
        if ctrl
            .script
            .phase_cuts
            .iter()
            .any(|(ord, inv, ph)| *ord == ordinal && *inv == invocation && ph.code() == phase)
        {
            ctrl.triggered_phase_cuts += 1;
            return 0;
        }
    }
    1
}

static HOSTED_CONTROLLED_OPS_V2: BowfinHostOpsV2 = BowfinHostOpsV2 {
    sensor_open: Some(controlled_sensor_open),
    sensor_read: Some(controlled_sensor_read),
    sensor_finish: Some(controlled_sensor_finish),
    sensor_release: Some(controlled_sensor_release),
    phase_gate: Some(controlled_phase_gate),
};

// Enforce that the running host supports in-process shared-library sessions
// (x86_64-unknown-linux-gnu via dlopen or x86_64-pc-windows-gnu via LoadLibraryW).
fn validate_host_session_platform() -> Result<NativeTarget, NativeSessionError> {
    let Some(host_target) = NativeTarget::host() else {
        return Err(NativeSessionError::UnsupportedPlatform(
            "in-process native shared-library sessions require x86_64-unknown-linux-gnu or x86_64-pc-windows-gnu",
        ));
    };
    validate_session_target(host_target)?;
    Ok(host_target)
}

// Validate that target supports in-process dynamic shared-library loading and
// matches the running host platform, failing closed on freestanding bare-metal
// targets, cross-OS targets, or unsupported hosts.
pub(in crate::execution) fn validate_session_target(
    target: NativeTarget,
) -> Result<(), NativeSessionError> {
    if target.environment() == TargetEnvironment::Freestanding {
        return Err(NativeSessionError::UnsupportedPlatform(
            "in-process dynamic shared-library sessions are not supported on freestanding bare-metal targets",
        ));
    }
    if NativeTarget::host() != Some(target) {
        return Err(NativeSessionError::UnsupportedPlatform(match target {
            NativeTarget::X86_64UnknownLinuxGnu => {
                "in-process ELF shared-object sessions require an x86_64-unknown-linux-gnu host"
            }
            NativeTarget::X86_64PcWindowsGnu => {
                "in-process Windows PE-COFF DLL sessions require an x86_64-pc-windows-gnu host"
            }
            NativeTarget::Thumbv7emNoneEabihf => {
                "in-process dynamic shared-library sessions are not supported on freestanding target thumbv7em-none-eabihf"
            }
        }));
    }
    Ok(())
}

// Verify container integrity of shared-object bytes in memory before mapping
// them into the host process, pairing ObjectFormat with TargetEnvironment so
// bare-metal ARM EABI ELF is rejected fail-closed rather than conflated with
// hosted Linux ELF, while enforcing 0x7fELF header presence on hosted Linux ELF
// and full PE32+ DLL hardening, OS-only import allowlist, and 9-symbol
// BowfinAbiV2 Export Directory auditing before LoadLibraryW runs on Windows.
fn validate_shared_object_container_bytes(
    target: NativeTarget,
    so_bytes: &[u8],
) -> Result<(), NativeSessionError> {
    match (target.object_format(), target.environment()) {
        (ObjectFormat::Elf, TargetEnvironment::HostedOs) => {
            if so_bytes.len() < 4 || &so_bytes[..4] != b"\x7fELF" {
                return Err(NativeSessionError::DlopenFailed(
                    "shared-object image lacks valid 0x7fELF magic header".to_owned(),
                ));
            }
            Ok(())
        }
        (ObjectFormat::PeCoff, TargetEnvironment::HostedOs) => {
            match audit_pe_coff_dll_bytes_classified(so_bytes, "staged Windows session DLL") {
                Ok(_) => Ok(()),
                Err(PeDllAuditError::ContainerOrHardening(reason)) => {
                    Err(NativeSessionError::DlopenFailed(format!(
                        "PE-COFF DLL verification failed before LoadLibraryW ({reason})"
                    )))
                }
                Err(PeDllAuditError::MissingRequiredExport { symbol, detail }) => {
                    Err(NativeSessionError::MissingSymbol { symbol, detail })
                }
            }
        }
        (ObjectFormat::Elf, TargetEnvironment::Freestanding)
        | (ObjectFormat::PeCoff, TargetEnvironment::Freestanding) => {
            Err(NativeSessionError::UnsupportedPlatform(
                "freestanding bare-metal targets do not support dynamic shared-object containers",
            ))
        }
    }
}

/// Safe RAII wrapper around an in-process shared-library handle (POSIX dlopen
/// with RTLD_NOW | RTLD_LOCAL on Linux; Win32 LoadLibraryW on Windows).
struct LoadedSharedObject {
    #[cfg_attr(
        not(any(
            all(target_arch = "x86_64", target_os = "linux"),
            all(target_arch = "x86_64", target_os = "windows")
        )),
        allow(dead_code)
    )]
    handle: *mut c_void,
}

impl LoadedSharedObject {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    fn open(path: &Path) -> Result<Self, NativeSessionError> {
        use std::os::unix::ffi::OsStrExt;
        let raw_bytes = path.as_os_str().as_bytes();
        let c_path = CString::new(raw_bytes).map_err(|_| {
            NativeSessionError::ArtifactIo("shared-object path contains interior NUL byte".into())
        })?;
        // SAFETY: dlerror clears thread-local error state; c_path is a valid
        // NUL-terminated path passed with RTLD_NOW | RTLD_LOCAL so all relocations
        // resolve upfront without polluting the global dynamic symbol namespace.
        unsafe {
            let _ = dlerror();
            let handle = dlopen(c_path.as_ptr(), RTLD_NOW | RTLD_LOCAL);
            if handle.is_null() {
                return Err(NativeSessionError::DlopenFailed(read_last_dlerror()));
            }
            Ok(Self { handle })
        }
    }

    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    fn open(path: &Path) -> Result<Self, NativeSessionError> {
        use std::os::windows::ffi::OsStrExt;
        let mut wide_path: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide_path.contains(&0) {
            return Err(NativeSessionError::ArtifactIo(
                "shared-object path contains interior NUL code unit".to_owned(),
            ));
        }
        wide_path.push(0);
        // SAFETY: wide_path is a valid NUL-terminated UTF-16 absolute path to
        // the private staged and pre-audited PE32+ DLL image inside
        // SessionScratchDir. LoadLibraryW returns NULL on failure and sets the
        // calling thread's Win32 error code inspected via GetLastError.
        unsafe {
            let handle = LoadLibraryW(wide_path.as_ptr());
            if handle.is_null() {
                let err_code = GetLastError();
                return Err(NativeSessionError::DlopenFailed(format!(
                    "LoadLibraryW failed with Win32 error code {err_code} (0x{err_code:08x})"
                )));
            }
            Ok(Self { handle })
        }
    }

    #[cfg(not(any(
        all(target_arch = "x86_64", target_os = "linux"),
        all(target_arch = "x86_64", target_os = "windows")
    )))]
    fn open(_path: &Path) -> Result<Self, NativeSessionError> {
        Err(NativeSessionError::UnsupportedPlatform(
            "in-process native shared-library sessions require x86_64-unknown-linux-gnu or x86_64-pc-windows-gnu",
        ))
    }

    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    fn lookup_raw(
        &self,
        symbol: &'static str,
        c_symbol: &CStr,
    ) -> Result<*const c_void, NativeSessionError> {
        // SAFETY: self.handle is a live non-null dlopen handle and c_symbol is a
        // static NUL-terminated symbol name. Clearing dlerror before dlsym and
        // checking both null and dlerror afterwards follows POSIX dlsym rules.
        unsafe {
            let _ = dlerror();
            let ptr = dlsym(self.handle, c_symbol.as_ptr());
            let err_ptr = dlerror();
            if !err_ptr.is_null() {
                return Err(NativeSessionError::MissingSymbol {
                    symbol,
                    detail: sanitize_c_message(err_ptr),
                });
            }
            if ptr.is_null() {
                return Err(NativeSessionError::MissingSymbol {
                    symbol,
                    detail: "resolved symbol address was NULL".to_owned(),
                });
            }
            Ok(ptr.cast_const())
        }
    }

    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    fn lookup_raw(
        &self,
        symbol: &'static str,
        c_symbol: &CStr,
    ) -> Result<*const c_void, NativeSessionError> {
        // SAFETY: self.handle is a live non-null HMODULE returned by LoadLibraryW
        // and c_symbol is a static NUL-terminated ASCII export symbol name.
        unsafe {
            let ptr = GetProcAddress(self.handle, c_symbol.as_ptr());
            if ptr.is_null() {
                let err_code = GetLastError();
                return Err(NativeSessionError::MissingSymbol {
                    symbol,
                    detail: format!(
                        "GetProcAddress failed with Win32 error code {err_code} (0x{err_code:08x})"
                    ),
                });
            }
            Ok(ptr.cast_const())
        }
    }

    #[cfg(not(any(
        all(target_arch = "x86_64", target_os = "linux"),
        all(target_arch = "x86_64", target_os = "windows")
    )))]
    fn lookup_raw(
        &self,
        symbol: &'static str,
        _c_symbol: &CStr,
    ) -> Result<*const c_void, NativeSessionError> {
        Err(NativeSessionError::MissingSymbol {
            symbol,
            detail: "unsupported platform".to_owned(),
        })
    }
}

impl Drop for LoadedSharedObject {
    fn drop(&mut self) {
        #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
        if !self.handle.is_null() {
            // SAFETY: self.handle was returned by a successful dlopen call and
            // is closed once when LoadedSharedObject drops after all dependent
            // session fields declared earlier in NativeExecutionSessionV2 have dropped.
            unsafe {
                let _ = dlclose(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }

        #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
        if !self.handle.is_null() {
            // SAFETY: self.handle was returned by a successful LoadLibraryW call
            // and is released once via FreeLibrary before _staged_scratch
            // (declared after _dso in NativeExecutionSessionV2) deletes the
            // backing DLL directory on Windows.
            unsafe {
                let _ = FreeLibrary(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn read_last_dlerror() -> String {
    // SAFETY: dlerror returns either NULL or a thread-local NUL-terminated C string.
    unsafe {
        let ptr = dlerror();
        if ptr.is_null() {
            "unknown dynamic linker failure".to_owned()
        } else {
            sanitize_c_message(ptr)
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
unsafe fn sanitize_c_message(ptr: *const c_char) -> String {
    let text = unsafe { CStr::from_ptr(ptr) }.to_string_lossy();
    let line = text.lines().next().unwrap_or("dlfcn error").trim();
    if line.len() <= MAX_DLERROR_BYTES {
        return line.to_owned();
    }
    let mut end = MAX_DLERROR_BYTES;
    while end > 0 && !line.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &line[..end])
}

struct SessionScratchDir {
    dir: PathBuf,
}

impl SessionScratchDir {
    fn create() -> Result<Self, NativeSessionError> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        for _ in 0..256 {
            let seq = SESSION_SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("bowfin-n2b2b-dso-{pid}-{seq}"));
            match builder.create(&dir) {
                Ok(()) => return Ok(Self { dir }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(NativeSessionError::ArtifactIo(format!(
                        "failed to create session scratch directory: {e}"
                    )));
                }
            }
        }
        Err(NativeSessionError::ArtifactIo(
            "exhausted exclusive session scratch directory attempts".to_owned(),
        ))
    }

    // Materialize a freshly audited and SHA-256-hashed shared-object byte buffer
    // into an exclusive private file inside this scratch directory using the
    // target's canonical shared-library naming convention (libbowfin_staged_v2.so
    // on Linux, bowfin_staged_v2.dll on Windows) so dlopen / LoadLibraryW maps a
    // unique pathname decoupled from the caller's path.
    fn stage_shared_object_bytes(
        &self,
        so_bytes: &[u8],
        target: NativeTarget,
    ) -> Result<PathBuf, NativeSessionError> {
        use std::io::Write as _;
        if target.environment() == TargetEnvironment::Freestanding {
            return Err(NativeSessionError::UnsupportedPlatform(
                "freestanding bare-metal targets do not support dynamic shared-object staging",
            ));
        }
        let staged_path = self.dir.join(format!(
            "{}bowfin_staged_v2{}",
            target.shared_library_prefix(),
            target.shared_library_suffix()
        ));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o700);
        }
        let mut file = options.open(&staged_path).map_err(|e| {
            NativeSessionError::ArtifactIo(format!(
                "failed to create private staged shared object {}: {e}",
                staged_path.display()
            ))
        })?;
        file.write_all(so_bytes).map_err(|e| {
            NativeSessionError::ArtifactIo(format!(
                "failed to write private staged shared object {}: {e}",
                staged_path.display()
            ))
        })?;
        file.flush().map_err(|e| {
            NativeSessionError::ArtifactIo(format!(
                "failed to flush private staged shared object {}: {e}",
                staged_path.display()
            ))
        })?;
        Ok(staged_path)
    }
}

impl Drop for SessionScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

struct ResolvedDsoSymbolsV2 {
    handshake: BowfinRuntimeHandshakeV2,
    module_meta_ptr: *const BowfinModuleMetaV2,
    module_meta_snapshot: BowfinModuleMetaV2,
    ctx_init: FnCtxInitV2,
    custody_session_init: FnCustodySessionInitV2,
    ctx_bind_sensor_demo: FnCtxBindSensorDemoV2,
    ctx_bind_host_ops: FnCtxBindHostOpsV2,
    sensor_demo_host_ops: FnSensorDemoHostOpsV2,
    n2b_slots_are_zeroed: FnN2bSlotsAreZeroedV2,
    invoke_root: FnInvokeRootV2,
}

/// Persistent in-process native execution session backed by a dlopen-loaded
/// Direct LLVM IR (-O0) or Restricted C17 (-O0) shared object.
///
/// Field declaration order guarantees that all Rust-owned session buffers drop
/// before LoadedSharedObject invokes dlclose. No Drop implementation calls
/// sensor_release or modifies retained custody evidence.
pub struct NativeExecutionSessionV2<'a> {
    executable: &'a CheckedExecutable,
    prepared: PreparedNativeModuleV2<'a>,
    entry: FunctionId,
    provenance: NativeArtifactProvenanceV2,
    ctx: BowfinExecCtx,
    custody_envelope: Option<Box<HostedCustodyEnvelopeV2>>,
    return_buf: Vec<u8>,
    decoded_events: Vec<TrustedEvent>,
    recorded_outcome: Option<Result<ExecutionResult, ExecutionError>>,
    module_meta_ptr: *const BowfinModuleMetaV2,
    module_meta_snapshot: BowfinModuleMetaV2,
    n2b_slots_are_zeroed_fn: FnN2bSlotsAreZeroedV2,
    invoke_root_fn: FnInvokeRootV2,
    // Declared after all session pointers/state and strictly BEFORE
    // _staged_scratch so Rust's top-to-bottom field drop order unmaps the
    // shared library via dlclose / FreeLibrary before _staged_scratch removes
    // the backing staged .dll / .so directory (preventing Windows NT mapped-file
    // delete-lock leaks in %TEMP%).
    _dso: LoadedSharedObject,
    _staged_scratch: SessionScratchDir,
}

impl<'a> NativeExecutionSessionV2<'a> {
    /// Admit, lower, validate, compile, and load a hardened PIC shared object
    /// for entry_name in-process with default deterministic sensor-demo bindings.
    pub fn new(
        executable: &'a CheckedExecutable,
        entry_name: &str,
        config: &NativeSessionConfigV2,
    ) -> Result<Self, NativeSessionError> {
        Self::compile_and_open_inner(executable, entry_name, config, None)
    }

    /// Read and SHA-256-hash an existing compiled shared object from
    /// shared_object_path, stage those exact validated bytes through a private
    /// 0o700 scratch image for dlopen, and verify the runtime ABI handshake and
    /// BowfinModuleMetaV2 descriptor-table association against
    /// ValidatedNativePlanV2 before initializing a fresh private session.
    ///
    /// Under BowfinAbiV2 version 4, backend is caller-supplied for provenance
    /// tagging until Stage N3 introduces DSO-authenticated backend and
    /// instruction-body digest binding.
    pub fn from_shared_object(
        executable: &'a CheckedExecutable,
        entry_name: &str,
        backend: NativeBackend,
        shared_object_path: &Path,
        limits: ExecutionLimits,
    ) -> Result<Self, NativeSessionError> {
        Self::from_shared_object_inner(
            executable,
            entry_name,
            backend,
            shared_object_path,
            limits,
            None,
        )
    }

    /// Internal controlled constructor supporting scripted responses, release
    /// failures, and bounded physical-failure phase gates for 3-way conformance.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::execution) fn new_controlled(
        executable: &'a CheckedExecutable,
        entry_name: &str,
        config: &NativeSessionConfigV2,
        control: NativeHostControlV2,
    ) -> Result<Self, NativeSessionError> {
        Self::compile_and_open_inner(executable, entry_name, config, Some(control))
    }

    /// Internal controlled constructor over a pre-built shared-object path so
    /// fuel-cut and fault-injection sweeps compile the shared object once and
    /// open isolated sessions per cut with zero shared .bss state.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::execution) fn from_shared_object_controlled(
        executable: &'a CheckedExecutable,
        entry_name: &str,
        backend: NativeBackend,
        shared_object_path: &Path,
        limits: ExecutionLimits,
        control: NativeHostControlV2,
    ) -> Result<Self, NativeSessionError> {
        Self::from_shared_object_inner(
            executable,
            entry_name,
            backend,
            shared_object_path,
            limits,
            Some(control),
        )
    }

    fn compile_and_open_inner(
        executable: &'a CheckedExecutable,
        entry_name: &str,
        config: &NativeSessionConfigV2,
        control: Option<NativeHostControlV2>,
    ) -> Result<Self, NativeSessionError> {
        let host_target = validate_host_session_platform()?;
        executable
            .validate()
            .map_err(NativeSessionError::InvalidLimits)?;
        config
            .limits
            .validate()
            .map_err(|f| NativeSessionError::InvalidLimits(ExecutionError::from(f)))?;

        let prepared = map_prepare_error(prepare_named_native_module_v2_for_target(
            executable,
            entry_name,
            host_target,
        ))?;
        let scratch = SessionScratchDir::create()?;
        let so_path = scratch.dir.join(format!(
            "{}bowfin_session_v2{}",
            host_target.shared_library_prefix(),
            host_target.shared_library_suffix()
        ));

        // Ensure NativeOutputMode::SharedObject and compile_prepared_shared_object stay aligned.
        let _mode = NativeOutputMode::SharedObject(config.backend);
        compile_prepared_shared_object(
            &prepared,
            config.backend,
            &so_path,
            config.llc_override.as_deref(),
            config.gcc_override.as_deref(),
        )
        .map_err(NativeSessionError::Build)?;

        // open_prepared_shared_object stages its own private copy inside
        // _staged_scratch, so this build-time scratch directory is never mapped
        // by LoadLibraryW and cleans up cleanly on both Linux and Windows.
        Self::open_prepared_shared_object(
            executable,
            prepared,
            config.backend,
            &so_path,
            config.limits,
            control,
        )
    }

    fn from_shared_object_inner(
        executable: &'a CheckedExecutable,
        entry_name: &str,
        backend: NativeBackend,
        shared_object_path: &Path,
        limits: ExecutionLimits,
        control: Option<NativeHostControlV2>,
    ) -> Result<Self, NativeSessionError> {
        let host_target = validate_host_session_platform()?;
        executable
            .validate()
            .map_err(NativeSessionError::InvalidLimits)?;
        limits
            .validate()
            .map_err(|f| NativeSessionError::InvalidLimits(ExecutionError::from(f)))?;

        let prepared = map_prepare_error(prepare_named_native_module_v2_for_target(
            executable,
            entry_name,
            host_target,
        ))?;
        Self::open_prepared_shared_object(
            executable,
            prepared,
            backend,
            shared_object_path,
            limits,
            control,
        )
    }

    fn open_prepared_shared_object(
        executable: &'a CheckedExecutable,
        prepared: PreparedNativeModuleV2<'a>,
        backend: NativeBackend,
        shared_object_path: &Path,
        limits: ExecutionLimits,
        control: Option<NativeHostControlV2>,
    ) -> Result<Self, NativeSessionError> {
        let target = prepared.target();
        validate_session_target(target)?;
        let so_bytes = fs::read(shared_object_path).map_err(|e| {
            NativeSessionError::ArtifactIo(format!(
                "unable to read shared object {}: {e}",
                shared_object_path.display()
            ))
        })?;
        validate_shared_object_container_bytes(target, &so_bytes)?;
        let artifact_sha256 = sha256_digest(&so_bytes);
        let byte_len = so_bytes.len();

        // Stage the exact validated and SHA-256-hashed byte buffer into a fresh
        // private SessionScratchDir before calling dlopen / LoadLibraryW, and
        // retain staged_scratch inside NativeExecutionSessionV2 AFTER _dso so
        // FreeLibrary / dlclose unmaps the image before the scratch directory is
        // removed on drop. Notice local variable declaration order here as well:
        // staged_scratch is declared BEFORE dso so any early error return drops
        // dso (FreeLibrary / dlclose) first and staged_scratch (remove_dir_all)
        // second, guaranteeing zero leaked temporary directories on Windows.
        let staged_scratch = SessionScratchDir::create()?;
        let staged_so_path = staged_scratch.stage_shared_object_bytes(&so_bytes, target)?;
        drop(so_bytes);

        let dso = LoadedSharedObject::open(&staged_so_path)?;
        let symbols = resolve_and_verify_dso_symbols(&dso)?;

        let validated = prepared
            .validated()
            .map_err(|e| NativeSessionError::Build(NativeBuildError::Internal(e.to_string())))?;
        verify_module_association(
            &validated,
            symbols.module_meta_ptr,
            &symbols.module_meta_snapshot,
        )?;

        let entry = prepared.admitted().entry();
        let mut ctx =
            BowfinExecCtx::for_limits(limits).map_err(NativeSessionError::RuntimeInitFailed)?;

        // Initialize ctx through the DSO's own exported bowfin_rt_v2_ctx_init so
        // both sides agree on initial sentinel state before root invocation.
        unsafe {
            (symbols.ctx_init)(
                &mut ctx,
                limits.steps,
                ctx.call_depth_limit,
                ctx.expr_depth_limit,
                ctx.trace_limit,
            );
        }
        if unsafe { (symbols.n2b_slots_are_zeroed)(&ctx) } == 0 {
            return Err(NativeSessionError::RuntimeInitFailed(
                "bowfin_rt_v2_ctx_init left non-zero Stage N2B custody tail fields",
            ));
        }

        let custody_envelope = if symbols.module_meta_snapshot.has_trusted_profile != 0 {
            let default_ops = unsafe { (symbols.sensor_demo_host_ops)() };
            if default_ops.is_null() {
                return Err(NativeSessionError::RuntimeInitFailed(
                    "bowfin_rt_v2_sensor_demo_host_ops returned NULL",
                ));
            }
            let use_controlled_ops = control.is_some();
            let mut envelope = HostedCustodyEnvelopeV2::allocate_boxed(default_ops, control);
            let init_ok = unsafe {
                (symbols.custody_session_init)(
                    &mut envelope.custody,
                    symbols.module_meta_snapshot.default_scenario,
                    symbols.module_meta_snapshot.default_grants_mask,
                    symbols.module_meta_snapshot.default_sensor_limit,
                )
            };
            if init_ok == 0 {
                return Err(NativeSessionError::RuntimeInitFailed(
                    "bowfin_rt_v2_custody_session_init rejected module trusted profile defaults",
                ));
            }
            let bind_ok = if use_controlled_ops {
                unsafe {
                    (symbols.ctx_bind_host_ops)(
                        &mut ctx,
                        &mut envelope.custody,
                        &HOSTED_CONTROLLED_OPS_V2,
                    )
                }
            } else {
                unsafe { (symbols.ctx_bind_sensor_demo)(&mut ctx, &mut envelope.custody) }
            };
            if bind_ok == 0 {
                return Err(NativeSessionError::RuntimeInitFailed(
                    "failed to bind per-session BowfinCustodySessionV2 into BowfinExecCtx",
                ));
            }
            Some(envelope)
        } else {
            None
        };

        let ret_bytes = symbols.module_meta_snapshot.root_ret_bytes as usize;
        let return_buf = vec![0u8; ret_bytes];

        let provenance = NativeArtifactProvenanceV2 {
            backend,
            abi_version: symbols.handshake.abi_version,
            byte_len,
            artifact_sha256,
        };

        Ok(Self {
            executable,
            prepared,
            entry,
            provenance,
            ctx,
            custody_envelope,
            return_buf,
            decoded_events: Vec::new(),
            recorded_outcome: None,
            module_meta_ptr: symbols.module_meta_ptr,
            module_meta_snapshot: symbols.module_meta_snapshot,
            n2b_slots_are_zeroed_fn: symbols.n2b_slots_are_zeroed,
            invoke_root_fn: symbols.invoke_root,
            _dso: dso,
            _staged_scratch: staged_scratch,
        })
    }

    /// Execute the root entry once in-process and retain the resulting outcome
    /// and custody state. Subsequent calls return the recorded terminal outcome
    /// without re-entering native code, retrying, releasing resources, or
    /// mutating fuel or audit logs.
    pub fn advance(&mut self) -> Result<&ExecutionResult, &ExecutionError> {
        if self.recorded_outcome.is_none() {
            let ret_ptr = if self.module_meta_snapshot.root_ret_kind == RET_KIND_VOID {
                std::ptr::null_mut()
            } else {
                self.return_buf.as_mut_ptr().cast::<c_void>()
            };

            let raw_status =
                unsafe { (self.invoke_root_fn)(&mut self.ctx, self.module_meta_ptr, ret_ptr) };

            let events_res = self.decode_audit_events();
            let outcome = match events_res {
                Ok(events) => {
                    self.decoded_events = events;
                    self.decode_primary_outcome(raw_status)
                }
                Err(err) => Err(err),
            };
            self.recorded_outcome = Some(outcome);
        }

        match self.recorded_outcome.as_ref().unwrap() {
            Ok(res) => Ok(res),
            Err(err) => Err(err),
        }
    }

    /// Project a borrowed, read-only ActualCustodyView over this session's
    /// retained native custody memory.
    pub fn actual_custody_view(&'a self) -> Result<ActualCustodyView<'a>, CustodyViewError> {
        self.project_actual_custody_view()
    }

    /// Immutable provenance of the dlopen-loaded ELF shared object after runtime
    /// ABI handshake and BowfinModuleMetaV2 descriptor-table association checks
    /// (recording caller-supplied backend on from_shared_object until Stage N3).
    pub const fn provenance(&self) -> &NativeArtifactProvenanceV2 {
        &self.provenance
    }

    #[cfg(test)]
    pub(super) fn staged_scratch_dir(&self) -> &Path {
        &self._staged_scratch.dir
    }

    #[cfg(test)]
    pub(super) fn corrupt_custody_for_conservation_test(
        &mut self,
        mutate: impl FnOnce(&mut BowfinCustodySessionV2),
    ) {
        let envelope = self
            .custody_envelope
            .as_mut()
            .expect("trusted session has custody_envelope");
        mutate(&mut envelope.custody);
    }

    /// Selected zero-parameter root entry FunctionId.
    pub const fn entry(&self) -> FunctionId {
        self.entry
    }

    /// Chronological trusted audit events recorded by this session.
    pub fn events(&self) -> &[TrustedEvent] {
        &self.decoded_events
    }

    /// Count of currently live Sensor tokens retained in native custody memory.
    pub fn live_sensors(&self) -> usize {
        self.custody_envelope
            .as_ref()
            .map_or(0, |env| env.custody.live_count as usize)
    }

    /// Exact execution fuel units spent by this native session.
    pub const fn fuel_spent(&self) -> u64 {
        self.ctx.fuel_spent
    }

    /// True once advance() has completed or stopped terminally.
    pub const fn is_finished(&self) -> bool {
        self.recorded_outcome.is_some()
    }

    /// True when advance() stopped terminally with an ExecutionError.
    pub fn is_stopped(&self) -> bool {
        matches!(self.recorded_outcome, Some(Err(_)))
    }

    /// True when all five Stage N2B tail fields in BowfinExecCtx remain zeroed
    /// (verified via the DSO's exported bowfin_rt_v2_n2b_slots_are_zeroed).
    pub fn n2b_slots_are_zeroed(&self) -> bool {
        (unsafe { (self.n2b_slots_are_zeroed_fn)(&self.ctx) }) != 0
    }

    /// Count of scripted responses, release outcomes, and physical-failure phase
    /// cuts consumed during a controlled conformance test run.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::execution) fn controlled_usage_counts(&self) -> Option<(usize, usize, usize)> {
        let env = self.custody_envelope.as_ref()?;
        let ctrl = env.control.as_ref()?;
        Some((
            ctrl.used_responses,
            ctrl.used_releases,
            ctrl.triggered_phase_cuts,
        ))
    }

    pub(in crate::execution) fn project_actual_custody_view(
        &'a self,
    ) -> Result<ActualCustodyView<'a>, CustodyViewError> {
        let Some(envelope) = self.custody_envelope.as_ref() else {
            return Err(CustodyViewError::MissingTrustedSession);
        };
        let Some(approved) = self.executable.trusted.as_ref() else {
            return Err(CustodyViewError::MissingTrustedAuthority);
        };
        let custody = &envelope.custody;

        if custody.audit_truncated != 0 || (custody.audit_len as usize) > MAX_AUDIT_EVENTS {
            return Err(CustodyViewError::AuditTruncated);
        }
        if (custody.entries_high_water as usize) > MAX_CUSTODY_SLOTS {
            return Err(CustodyViewError::ConservationViolation(
                "native entries_high_water exceeds MAX_CUSTODY_SLOTS",
            ));
        }

        // Verify all unused physical slots above entries_high_water remain untouched.
        for tail_slot in &custody.slots[custody.entries_high_water as usize..] {
            if tail_slot.occupied != 0 || tail_slot.generation != 0 || tail_slot.identity != 0 {
                return Err(CustodyViewError::ConservationViolation(
                    "physical slot above entries_high_water is non-zero",
                ));
            }
        }

        let validate_live_handle =
            |handle: BowfinResourceHandleV2| -> Result<(u32, u32, u64), CustodyViewError> {
                if handle == BowfinResourceHandleV2::NULL {
                    return Err(CustodyViewError::ConservationViolation(
                        "expected live BowfinResourceHandleV2 but found NULL",
                    ));
                }
                let slot_idx = handle.slot();
                let gen = handle.generation();
                if gen == 0 || slot_idx >= custody.entries_high_water {
                    return Err(CustodyViewError::ConservationViolation(
                        "BowfinResourceHandleV2 slot or generation out of bounds",
                    ));
                }
                let slot = &custody.slots[slot_idx as usize];
                if slot.occupied != 1 || slot.generation != gen {
                    return Err(CustodyViewError::ConservationViolation(
                        "BowfinResourceHandleV2 references vacated or stale-generation slot",
                    ));
                }
                Ok((slot_idx, gen, slot.identity))
            };

        let pending_open = if custody.pending_open_active != 0 {
            if custody.pending_open_active != 1
                || custody.pending_open_ordinal
                    >= self.module_meta_snapshot.trusted_invocation_count
            {
                return Err(CustodyViewError::ConservationViolation(
                    "invalid pending_open_active or pending_open_ordinal in native session",
                ));
            }
            let (slot_idx, gen, id) = validate_live_handle(custody.pending_open_handle)?;
            Some((
                BowfinResourceHandleV2::from_parts(slot_idx, gen),
                id,
                custody.pending_open_ordinal,
            ))
        } else {
            if custody.pending_open_handle != BowfinResourceHandleV2::NULL
                || custody.pending_open_ordinal != NO_SITE_ID
            {
                return Err(CustodyViewError::ConservationViolation(
                    "inactive pending_open retains stale handle or ordinal",
                ));
            }
            None
        };

        let pending_finish_held = if custody.pending_finish_handle != BowfinResourceHandleV2::NULL {
            if custody.pending_finish_active != 1
                || custody.pending_finish_ordinal
                    >= self.module_meta_snapshot.trusted_invocation_count
            {
                return Err(CustodyViewError::ConservationViolation(
                    "pending_finish_handle set without active completion ordinal",
                ));
            }
            let (slot_idx, gen, id) = validate_live_handle(custody.pending_finish_handle)?;
            Some((
                BowfinResourceHandleV2::from_parts(slot_idx, gen),
                id,
                custody.pending_finish_ordinal,
            ))
        } else {
            None
        };

        let cleanup_cursor = if custody.current_cleanup_handle != BowfinResourceHandleV2::NULL {
            let (slot_idx, gen, id) = validate_live_handle(custody.current_cleanup_handle)?;
            Some((BowfinResourceHandleV2::from_parts(slot_idx, gen), id))
        } else {
            None
        };

        // Ensure singleton protocol handles never alias the same physical handle.
        if let (Some((h1, _, _)), Some((h2, _, _))) = (pending_open, pending_finish_held) {
            if h1 == h2 {
                return Err(CustodyViewError::ConservationViolation(
                    "pending_open_handle aliases pending_finish_handle",
                ));
            }
        }
        if let (Some((h1, _, _)), Some((h2, _))) = (pending_open, cleanup_cursor) {
            if h1 == h2 {
                return Err(CustodyViewError::ConservationViolation(
                    "pending_open_handle aliases current_cleanup_handle",
                ));
            }
        }
        if let (Some((h1, _, _)), Some((h2, _))) = (pending_finish_held, cleanup_cursor) {
            if h1 == h2 {
                return Err(CustodyViewError::ConservationViolation(
                    "pending_finish_handle aliases current_cleanup_handle",
                ));
            }
        }

        let mut slots = Vec::with_capacity(custody.entries_high_water as usize);
        let mut live_sensors = Vec::with_capacity(custody.live_count as usize);

        for idx in 0..custody.entries_high_water {
            let raw_slot = &custody.slots[idx as usize];
            if raw_slot.occupied > 1 {
                return Err(CustodyViewError::ConservationViolation(
                    "native BowfinSensorSlotV2::occupied is neither 0 nor 1",
                ));
            }
            let occupied = raw_slot.occupied == 1;
            if occupied {
                let handle = BowfinResourceHandleV2::from_parts(idx, raw_slot.generation);
                // Match each occupied physical slot handle directly against every
                // singleton protocol holder without short-circuiting non-matching
                // occupied slots when pending_open is active, so any corrupted
                // coexisting protocol holders across distinct slots surface honestly
                // to ActualCustodyView::validate_conservation.
                let holder =
                    if let Some((_, _, ordinal)) = pending_open.filter(|(h, _, _)| *h == handle) {
                        CustodyHolder::PendingOpenReceipt { ordinal }
                    } else if let Some((_, _, ordinal)) =
                        pending_finish_held.filter(|(h, _, _)| *h == handle)
                    {
                        CustodyHolder::PendingCompletion { ordinal }
                    } else if cleanup_cursor.is_some_and(|(ch, _)| ch == handle) {
                        CustodyHolder::ReleasingCursor
                    } else {
                        CustodyHolder::ActiveExecution
                    };

                slots.push(CustodySlotSnapshot {
                    slot_index: idx,
                    occupied: true,
                    generation: raw_slot.generation,
                    sensor_identity: Some(raw_slot.identity),
                });
                live_sensors.push(CustodyLiveSensor {
                    sensor_identity: raw_slot.identity,
                    slot_index: idx,
                    generation: raw_slot.generation,
                    holder,
                });
            } else {
                slots.push(CustodySlotSnapshot {
                    slot_index: idx,
                    occupied: false,
                    generation: raw_slot.generation,
                    sensor_identity: None,
                });
            }
        }

        if live_sensors.len() != custody.live_count as usize {
            return Err(CustodyViewError::ConservationViolation(
                "occupied native slot count disagrees with BowfinCustodySessionV2::live_count",
            ));
        }

        // Sort live Sensors in strictly ascending Sensor identity order before
        // constructing ActualCustodyView. When an earlier lower-indexed physical
        // slot is vacated and reused for a newer Sensor while a higher-indexed
        // slot stays live, physical slot order differs from identity birth order;
        // sorting here preserves canonical ascending identity order while keeping
        // physical slots indexed by slot_index.
        live_sensors.sort_by_key(|sensor| sensor.sensor_identity);

        let completion = if custody.pending_finish_active != 0 {
            if custody.pending_finish_active != 1
                || custody.pending_finish_ordinal
                    >= self.module_meta_snapshot.trusted_invocation_count
            {
                return Err(CustodyViewError::ConservationViolation(
                    "invalid pending_finish_active or pending_finish_ordinal",
                ));
            }
            let phase = match custody.pending_finish_phase {
                FINISH_PHASE_RESERVED => CustodyCompletionPhase::Reserved,
                FINISH_PHASE_CONSUMED => CustodyCompletionPhase::Consumed,
                FINISH_PHASE_ATTEMPTED => CustodyCompletionPhase::Attempted,
                FINISH_PHASE_OUTCOME_PROTECTED => CustodyCompletionPhase::OutcomeProtected,
                FINISH_PHASE_RELEASE_PENDING => CustodyCompletionPhase::ReleasePending,
                FINISH_PHASE_RELEASING => CustodyCompletionPhase::Releasing,
                FINISH_PHASE_RELEASED => CustodyCompletionPhase::Released,
                FINISH_PHASE_DELIVERED => CustodyCompletionPhase::Delivered,
                _ => {
                    return Err(CustodyViewError::ConservationViolation(
                        "unrecognized BowfinFinishPhaseV2 discriminant",
                    ));
                }
            };
            let protected_outcome = if custody.protected_finish_present != 0 {
                if custody.protected_finish_present != 1 {
                    return Err(CustodyViewError::ConservationViolation(
                        "invalid protected_finish_present flag",
                    ));
                }
                let (tag, ty) = match custody.protected_finish_tag {
                    0 => (ResultTag::Ok, approved.catalog.finish_receipt),
                    1 => (ResultTag::Error, approved.catalog.error),
                    _ => {
                        return Err(CustodyViewError::ConservationViolation(
                            "invalid protected_finish_tag in native completion custody",
                        ));
                    }
                };
                Some(CustodyProtectedOutcome {
                    tag,
                    ty,
                    value: custody.protected_finish_val,
                })
            } else {
                None
            };

            Some(CustodyCompletionState {
                ordinal: custody.pending_finish_ordinal,
                phase,
                prefix_units: custody.pending_finish_prefix_units,
                protected_outcome,
                held_sensor_identity: pending_finish_held.map(|(_, id, _)| id),
            })
        } else {
            if custody.pending_finish_phase != FINISH_PHASE_NONE
                || custody.protected_finish_present != 0
                || custody.pending_finish_handle != BowfinResourceHandleV2::NULL
            {
                return Err(CustodyViewError::ConservationViolation(
                    "inactive native completion retains non-zero phase, outcome, or handle",
                ));
            }
            None
        };

        let primary = match &self.recorded_outcome {
            None => CustodyPrimaryState::Pending,
            Some(Ok(res)) => CustodyPrimaryState::Complete(res),
            Some(Err(err)) => CustodyPrimaryState::Stopped(err),
        };

        let events_slice = if self.recorded_outcome.is_none() {
            if custody.audit_len != 0 {
                return Err(CustodyViewError::ConservationViolation(
                    "Pending native session has non-empty audit log",
                ));
            }
            self.decoded_events.as_slice()
        } else {
            if self.decoded_events.len() != custody.audit_len as usize {
                return Err(CustodyViewError::ConservationViolation(
                    "decoded native audit event count disagrees with custody.audit_len",
                ));
            }
            self.decoded_events.as_slice()
        };

        ActualCustodyView::from_parts(
            CustodyEngineProvenance::NativeSharedObject {
                backend: self.provenance.backend,
                entry: self.entry,
                abi_version: self.provenance.abi_version,
                artifact_sha256: &self.provenance.artifact_sha256,
            },
            self.ctx.fuel_spent,
            custody.entries_high_water,
            custody.next_invocation,
            custody.next_sensor,
            slots,
            live_sensors,
            completion,
            events_slice,
            primary,
        )
    }

    fn decode_audit_events(&self) -> Result<Vec<TrustedEvent>, ExecutionError> {
        let Some(envelope) = self.custody_envelope.as_ref() else {
            return Ok(Vec::new());
        };
        let approved = self
            .executable
            .trusted
            .as_ref()
            .ok_or_else(|| ExecutionError::integrity("native trusted audit lacks catalog"))?;
        let custody = &envelope.custody;
        if custody.audit_truncated != 0 || (custody.audit_len as usize) > MAX_AUDIT_EVENTS {
            return Err(ExecutionError::new(
                ErrorKind::ConfiguredLimit("trusted audit event capacity"),
                START,
            ));
        }

        let find_op =
            |binding_code: u32| -> Result<crate::hir::TrustedOperationId, ExecutionError> {
                let target = match binding_code {
                    0 => Binding::SensorOpenV1,
                    1 => Binding::SensorReadV1,
                    2 => Binding::SensorFinishV1,
                    3 => Binding::SensorReleaseV1,
                    _ => return Err(ExecutionError::integrity("native audit binding code")),
                };
                if target == Binding::SensorReleaseV1 {
                    return Ok(approved.catalog.resource.release);
                }
                approved
                    .catalog
                    .operations
                    .iter()
                    .find(|op| op.binding == target)
                    .map(|op| op.id)
                    .ok_or_else(|| ExecutionError::integrity("native audit catalog operation"))
            };

        let decode_tag = |raw: u32| -> Result<ResultTag, ExecutionError> {
            match raw {
                0 => Ok(ResultTag::Ok),
                1 => Ok(ResultTag::Error),
                _ => Err(ExecutionError::integrity("native audit ResultTag")),
            }
        };

        let len = custody.audit_len as usize;
        let mut out = Vec::with_capacity(len);
        for raw in &custody.audit_events[..len] {
            let ev = match raw.kind {
                AUDIT_KIND_ATTEMPT => TrustedEvent::Attempt(raw.subject_id, find_op(raw.aux)?),
                AUDIT_KIND_RECEIVED => {
                    let tag = u8::try_from(raw.aux)
                        .map_err(|_| ExecutionError::integrity("native Received tag overflow"))?;
                    TrustedEvent::Received(raw.subject_id, tag)
                }
                AUDIT_KIND_PUBLISHED => {
                    TrustedEvent::Published(raw.subject_id, decode_tag(raw.aux)?)
                }
                AUDIT_KIND_RELEASE_ATTEMPT => {
                    TrustedEvent::ReleaseAttempt(raw.subject_id, find_op(raw.aux)?)
                }
                AUDIT_KIND_RELEASE_COMPLETE => TrustedEvent::ReleaseComplete(raw.subject_id),
                AUDIT_KIND_RELEASE_FAILURE => TrustedEvent::ReleaseFailure(raw.subject_id),
                AUDIT_KIND_FINISH_PREFIX => {
                    let units = u8::try_from(raw.aux).map_err(|_| {
                        ExecutionError::integrity("native FinishPrefix unit overflow")
                    })?;
                    TrustedEvent::FinishPrefix(raw.subject_id, units)
                }
                AUDIT_KIND_FINISH_PROTECTED => {
                    TrustedEvent::FinishProtected(raw.subject_id, decode_tag(raw.aux)?)
                }
                _ => return Err(ExecutionError::integrity("unknown native audit event kind")),
            };
            out.push(ev);
        }
        Ok(out)
    }

    fn decode_primary_outcome(&self, raw_status: u32) -> Result<ExecutionResult, ExecutionError> {
        let plan = self.prepared.plan();
        let status = BowfinStatus::from_code(raw_status).unwrap_or(BowfinStatus::InternalIntegrity);

        if status == BowfinStatus::Ok {
            return decode_ok_return(self.executable, plan, &self.return_buf);
        }

        let (origin, expression, range_id) = plan
            .stop_sites
            .get(self.ctx.stop_site_id as usize)
            .map(|site| {
                let op_span = Span {
                    start: 0,
                    end: 0,
                    line: site.op_line as usize,
                    column: site.op_col as usize,
                };
                let expr_span = if site.has_expr != 0 {
                    Some(Span {
                        start: 0,
                        end: 0,
                        line: site.expr_line as usize,
                        column: site.expr_col as usize,
                    })
                } else {
                    None
                };
                (op_span, expr_span, site.range_id)
            })
            .unwrap_or((START, None, u32::MAX));

        let kind = match status {
            BowfinStatus::Ok => unreachable!(),
            BowfinStatus::TrapRange => {
                let ty = RangeTypeId(range_id as usize);
                let (min, max) = self
                    .executable
                    .program
                    .ranges()
                    .get(ty.0)
                    .map(|r| (r.min, r.max))
                    .unwrap_or((0, 0));
                let computed =
                    reconstruct_trap_value(self.ctx.trap_value_lo, self.ctx.trap_value_hi);
                ErrorKind::RangeTrap {
                    ty,
                    min,
                    max,
                    computed,
                }
            }
            BowfinStatus::TrapArith => ErrorKind::Integrity("native arithmetic trap"),
            BowfinStatus::LimitFuel => ErrorKind::ConfiguredLimit("steps"),
            BowfinStatus::LimitCallDepth => ErrorKind::ConfiguredLimit("call depth"),
            BowfinStatus::LimitExprDepth => ErrorKind::ConfiguredLimit("expression depth"),
            BowfinStatus::LimitStorage => {
                if self.ctx.stop_subkind == STOP_SUBKIND_LIVE_SENSOR_COUNT {
                    ErrorKind::ConfiguredLimit("live Sensor count")
                } else {
                    ErrorKind::ConfiguredLimit("working storage")
                }
            }
            BowfinStatus::HostFailure => {
                if self.ctx.stop_subkind == STOP_SUBKIND_HOST_RELEASE_FAILURE
                    || self.ctx.stop_subkind == STOP_SUBKIND_HOST_BOUNDARY_FAILURE
                {
                    ErrorKind::Host("modeled abstract Host")
                } else {
                    ErrorKind::Host("native runtime")
                }
            }
            BowfinStatus::InternalIntegrity => ErrorKind::Integrity("native ABI contract"),
        };

        let trace_count = (self.ctx.trace_len as usize).min(self.ctx.trace_call_sites.len());
        let mut trace = Vec::with_capacity(trace_count);
        for &cs_id in &self.ctx.trace_call_sites[..trace_count] {
            if let Some(cs) = plan.call_sites.get(cs_id as usize) {
                trace.push(CallTrace {
                    function: FunctionId(cs.callee_function_id as usize),
                    call_site: Span {
                        start: 0,
                        end: 0,
                        line: cs.call_line as usize,
                        column: cs.call_col as usize,
                    },
                });
            }
        }

        Err(ExecutionError {
            kind,
            origin,
            expression,
            trace,
            trace_truncated: self.ctx.trace_truncated != 0,
        })
    }
}

fn map_prepare_error(
    res: Result<PreparedNativeModuleV2<'_>, NativePrepareErrorV2>,
) -> Result<PreparedNativeModuleV2<'_>, NativeSessionError> {
    match res {
        Ok(prepared) => Ok(prepared),
        Err(NativePrepareErrorV2::Admit(NativeAdmitError::Entry(err)))
        | Err(NativePrepareErrorV2::Admit(NativeAdmitError::Integrity(err)))
        | Err(NativePrepareErrorV2::Lower(err)) => {
            Err(NativeSessionError::Build(NativeBuildError::Execution(err)))
        }
        Err(NativePrepareErrorV2::Admit(NativeAdmitError::Rejected(rep))) => {
            let primary = rep.primary();
            Err(NativeSessionError::Build(NativeBuildError::Internal(
                format!(
                    "Stage N2B-2b native admission rejected at {}:{}: {}",
                    primary.span.line,
                    primary.span.column,
                    primary.reason.label()
                ),
            )))
        }
        Err(NativePrepareErrorV2::Validate(err)) => Err(NativeSessionError::Build(
            NativeBuildError::Internal(err.to_string()),
        )),
    }
}

fn resolve_and_verify_dso_symbols(
    dso: &LoadedSharedObject,
) -> Result<ResolvedDsoSymbolsV2, NativeSessionError> {
    let handshake_ptr = dso.lookup_raw(
        "bowfin_v2_runtime_handshake",
        c"bowfin_v2_runtime_handshake",
    )?;
    if (handshake_ptr as usize) % align_of::<BowfinRuntimeHandshakeV2>() != 0 {
        return Err(NativeSessionError::HandshakeMismatch(
            "bowfin_v2_runtime_handshake pointer is misaligned".to_owned(),
        ));
    }
    let handshake = unsafe { *handshake_ptr.cast::<BowfinRuntimeHandshakeV2>() };
    verify_runtime_handshake(&handshake)?;

    let module_meta_raw = dso.lookup_raw("bowfin_v2_module_meta", c"bowfin_v2_module_meta")?;
    if (module_meta_raw as usize) % align_of::<BowfinModuleMetaV2>() != 0 {
        return Err(NativeSessionError::ModuleAssociationMismatch(
            "bowfin_v2_module_meta pointer is misaligned".to_owned(),
        ));
    }
    let module_meta_ptr = module_meta_raw.cast::<BowfinModuleMetaV2>();
    let module_meta_snapshot = unsafe { *module_meta_ptr };

    // SAFETY: Each symbol was resolved by dlsym from an ELF shared object whose
    // BowfinRuntimeHandshakeV2 just passed exact ABI v4 version, size, and
    // alignment verification against bowfin_rt_v2.h and abi.rs.
    unsafe {
        let ctx_init: FnCtxInitV2 =
            std::mem::transmute(dso.lookup_raw("bowfin_rt_v2_ctx_init", c"bowfin_rt_v2_ctx_init")?);
        let custody_session_init: FnCustodySessionInitV2 = std::mem::transmute(dso.lookup_raw(
            "bowfin_rt_v2_custody_session_init",
            c"bowfin_rt_v2_custody_session_init",
        )?);
        let ctx_bind_sensor_demo: FnCtxBindSensorDemoV2 = std::mem::transmute(dso.lookup_raw(
            "bowfin_rt_v2_ctx_bind_sensor_demo",
            c"bowfin_rt_v2_ctx_bind_sensor_demo",
        )?);
        let ctx_bind_host_ops: FnCtxBindHostOpsV2 = std::mem::transmute(dso.lookup_raw(
            "bowfin_rt_v2_ctx_bind_host_ops",
            c"bowfin_rt_v2_ctx_bind_host_ops",
        )?);
        let sensor_demo_host_ops: FnSensorDemoHostOpsV2 = std::mem::transmute(dso.lookup_raw(
            "bowfin_rt_v2_sensor_demo_host_ops",
            c"bowfin_rt_v2_sensor_demo_host_ops",
        )?);
        let n2b_slots_are_zeroed: FnN2bSlotsAreZeroedV2 = std::mem::transmute(dso.lookup_raw(
            "bowfin_rt_v2_n2b_slots_are_zeroed",
            c"bowfin_rt_v2_n2b_slots_are_zeroed",
        )?);
        let invoke_root: FnInvokeRootV2 = std::mem::transmute(
            dso.lookup_raw("bowfin_rt_v2_invoke_root", c"bowfin_rt_v2_invoke_root")?,
        );

        Ok(ResolvedDsoSymbolsV2 {
            handshake,
            module_meta_ptr,
            module_meta_snapshot,
            ctx_init,
            custody_session_init,
            ctx_bind_sensor_demo,
            ctx_bind_host_ops,
            sensor_demo_host_ops,
            n2b_slots_are_zeroed,
            invoke_root,
        })
    }
}

pub(in crate::execution) fn verify_runtime_handshake(
    hs: &BowfinRuntimeHandshakeV2,
) -> Result<(), NativeSessionError> {
    let expected = BowfinRuntimeHandshakeV2 {
        abi_version: BOWFIN_ABI_V2_VERSION,
        sizeof_exec_ctx: size_of::<BowfinExecCtx>() as u32,
        alignof_exec_ctx: align_of::<BowfinExecCtx>() as u32,
        sizeof_module_meta: size_of::<BowfinModuleMetaV2>() as u32,
        sizeof_custody_session: size_of::<BowfinCustodySessionV2>() as u32,
        alignof_custody_session: align_of::<BowfinCustodySessionV2>() as u32,
        max_custody_slots: MAX_CUSTODY_SLOTS as u32,
        max_audit_events: MAX_AUDIT_EVENTS as u32,
    };
    if *hs != expected {
        return Err(NativeSessionError::HandshakeMismatch(format!(
            "loaded DSO reported {hs:?}, expected {expected:?}"
        )));
    }
    Ok(())
}

/// Verify that every scalar field and rodata descriptor table exported by the
/// loaded shared object's bowfin_v2_module_meta matches ValidatedNativePlanV2
/// byte-for-byte before invoking any native code.
fn verify_module_association(
    validated: &ValidatedNativePlanV2<'_, '_>,
    meta_ptr: *const BowfinModuleMetaV2,
    meta: &BowfinModuleMetaV2,
) -> Result<(), NativeSessionError> {
    if meta_ptr.is_null() {
        return Err(NativeSessionError::ModuleAssociationMismatch(
            "null BowfinModuleMetaV2 pointer".to_owned(),
        ));
    }
    let plan = validated.plan();
    if meta.abi_version != BOWFIN_ABI_V2_VERSION || meta.abi_version != plan.abi_version {
        return Err(NativeSessionError::ModuleAssociationMismatch(format!(
            "module abi_version {} does not match pinned BowfinAbiV2 v{}",
            meta.abi_version, BOWFIN_ABI_V2_VERSION
        )));
    }
    if meta.root_thunk.is_none() {
        return Err(NativeSessionError::ModuleAssociationMismatch(
            "BowfinModuleMetaV2::root_thunk is NULL".to_owned(),
        ));
    }

    let expected_root_fn_id = u32::try_from(plan.root.entry.0).map_err(|_| {
        NativeSessionError::ModuleAssociationMismatch("root FunctionId overflow".to_owned())
    })?;
    if meta.root_function_id != expected_root_fn_id
        || meta.root_fuel_site_id != plan.root.fuel_site.0
        || meta.root_call_depth_site_id != plan.root.call_depth_site.0
        || meta.root_call_site_id != plan.root.call_site.0
    {
        return Err(NativeSessionError::ModuleAssociationMismatch(format!(
            "root entry descriptors ({}, {}, {}, {}) disagree with plan ({}, {}, {}, {})",
            meta.root_function_id,
            meta.root_fuel_site_id,
            meta.root_call_depth_site_id,
            meta.root_call_site_id,
            expected_root_fn_id,
            plan.root.fuel_site.0,
            plan.root.call_depth_site.0,
            plan.root.call_site.0,
        )));
    }

    let root_fn = &plan.functions[0];
    let (exp_ret_kind, exp_ret_type_id, exp_ret_bytes) = root_return_metadata(plan, root_fn)
        .map_err(|e| NativeSessionError::ModuleAssociationMismatch(e.to_string()))?;
    if meta.root_ret_kind != exp_ret_kind
        || meta.root_ret_type_id != exp_ret_type_id
        || meta.root_ret_bytes != exp_ret_bytes
        || meta.root_ret_bytes > MAX_ROOT_RET_BYTES
    {
        return Err(NativeSessionError::ModuleAssociationMismatch(format!(
            "root return ABI ({}, {}, {}) disagrees with plan ({}, {}, {})",
            meta.root_ret_kind,
            meta.root_ret_type_id,
            meta.root_ret_bytes,
            exp_ret_kind,
            exp_ret_type_id,
            exp_ret_bytes,
        )));
    }

    if meta.range_count as usize != plan.ranges.len()
        || meta.record_count as usize != plan.records.len()
        || meta.stop_site_count as usize != plan.stop_sites.len()
        || meta.call_site_count as usize != plan.call_sites.len()
        || meta.function_count as usize != plan.functions.len()
        || meta.result_count as usize != plan.results.len()
    {
        return Err(NativeSessionError::ModuleAssociationMismatch(
            "module rodata table counts disagree with ValidatedNativePlanV2".to_owned(),
        ));
    }

    // Verify range table rows.
    if !plan.ranges.is_empty() {
        if meta.ranges.is_null()
            || (meta.ranges as usize) % align_of::<super::abi::BowfinRangeMetaV2>() != 0
        {
            return Err(NativeSessionError::ModuleAssociationMismatch(
                "null or misaligned BowfinModuleMetaV2::ranges table".to_owned(),
            ));
        }
        let rows = unsafe { std::slice::from_raw_parts(meta.ranges, plan.ranges.len()) };
        for (row, expected) in rows.iter().zip(&plan.ranges) {
            let name = read_rodata_str(row.name, row.name_len, "range name")?;
            if row.range_id as usize != expected.id.0
                || name != expected.name
                || row.min_val != expected.min
                || row.max_val != expected.max
            {
                return Err(NativeSessionError::ModuleAssociationMismatch(
                    "range descriptor row mismatch between DSO and ValidatedNativePlanV2"
                        .to_owned(),
                ));
            }
        }
    }

    // Verify record and field table rows.
    if !plan.records.is_empty() {
        if meta.records.is_null()
            || (meta.records as usize) % align_of::<super::abi::BowfinRecordMetaV2>() != 0
        {
            return Err(NativeSessionError::ModuleAssociationMismatch(
                "null or misaligned BowfinModuleMetaV2::records table".to_owned(),
            ));
        }
        let rows = unsafe { std::slice::from_raw_parts(meta.records, plan.records.len()) };
        for (row, expected) in rows.iter().zip(&plan.records) {
            let name = read_rodata_str(row.name, row.name_len, "record name")?;
            if row.record_id as usize != expected.id.0
                || name != expected.name
                || row.field_count as usize != expected.fields.len()
                || row.fields.is_null()
                || (row.fields as usize) % align_of::<super::abi::BowfinFieldMetaV2>() != 0
            {
                return Err(NativeSessionError::ModuleAssociationMismatch(
                    "record descriptor row mismatch between DSO and ValidatedNativePlanV2"
                        .to_owned(),
                ));
            }
            let fields = unsafe { std::slice::from_raw_parts(row.fields, expected.fields.len()) };
            for (f_row, f_exp) in fields.iter().zip(&expected.fields) {
                let f_name = read_rodata_str(f_row.name, f_row.name_len, "field name")?;
                if f_row.field_id as usize != f_exp.id.0
                    || f_row.decl_index != f_exp.decl_index
                    || f_row.range_id as usize != f_exp.range.0
                    || f_name != f_exp.name
                {
                    return Err(NativeSessionError::ModuleAssociationMismatch(
                        "record field descriptor mismatch between DSO and ValidatedNativePlanV2"
                            .to_owned(),
                    ));
                }
            }
        }
    }

    // Verify stop-site table rows.
    if !plan.stop_sites.is_empty() {
        if meta.stop_sites.is_null()
            || (meta.stop_sites as usize) % align_of::<super::abi::BowfinStopSiteV2>() != 0
        {
            return Err(NativeSessionError::ModuleAssociationMismatch(
                "null or misaligned BowfinModuleMetaV2::stop_sites table".to_owned(),
            ));
        }
        let rows = unsafe { std::slice::from_raw_parts(meta.stop_sites, plan.stop_sites.len()) };
        if rows != plan.stop_sites.as_slice() {
            return Err(NativeSessionError::ModuleAssociationMismatch(
                "stop_sites table disagrees with ValidatedNativePlanV2".to_owned(),
            ));
        }
    }

    // Verify call-site table rows.
    if !plan.call_sites.is_empty() {
        if meta.call_sites.is_null()
            || (meta.call_sites as usize) % align_of::<super::abi::BowfinCallSiteV2>() != 0
        {
            return Err(NativeSessionError::ModuleAssociationMismatch(
                "null or misaligned BowfinModuleMetaV2::call_sites table".to_owned(),
            ));
        }
        let rows = unsafe { std::slice::from_raw_parts(meta.call_sites, plan.call_sites.len()) };
        if rows != plan.call_sites.as_slice() {
            return Err(NativeSessionError::ModuleAssociationMismatch(
                "call_sites table disagrees with ValidatedNativePlanV2".to_owned(),
            ));
        }
    }

    // Verify function table rows (catching program or closure substitution).
    if meta.functions.is_null()
        || (meta.functions as usize) % align_of::<super::abi::BowfinFunctionMetaV2>() != 0
    {
        return Err(NativeSessionError::ModuleAssociationMismatch(
            "null or misaligned BowfinModuleMetaV2::functions table".to_owned(),
        ));
    }
    let fn_rows = unsafe { std::slice::from_raw_parts(meta.functions, plan.functions.len()) };
    for (row, expected) in fn_rows.iter().zip(&plan.functions) {
        let name = read_rodata_str(row.name, row.name_len, "function name")?;
        if row.function_id as usize != expected.id.0 || name != expected.name {
            return Err(NativeSessionError::ModuleAssociationMismatch(format!(
                "function descriptor mismatch: DSO ({}, {name}) vs plan ({}, {})",
                row.function_id, expected.id.0, expected.name
            )));
        }
    }

    // Verify Result layout descriptor rows.
    if !plan.results.is_empty() {
        if meta.results.is_null()
            || (meta.results as usize) % align_of::<super::abi::BowfinResultMetaV2>() != 0
        {
            return Err(NativeSessionError::ModuleAssociationMismatch(
                "null or misaligned BowfinModuleMetaV2::results table".to_owned(),
            ));
        }
        let rows = unsafe { std::slice::from_raw_parts(meta.results, plan.results.len()) };
        for (row, expected) in rows.iter().zip(&plan.results) {
            let (ok_kind, ok_id) = plan_type_meta_tag(expected.ok_ty)
                .map_err(|e| NativeSessionError::ModuleAssociationMismatch(e.to_string()))?;
            let (err_kind, err_id) = plan_type_meta_tag(expected.err_ty)
                .map_err(|e| NativeSessionError::ModuleAssociationMismatch(e.to_string()))?;
            if row.result_id as usize != expected.id.0
                || row.byte_size != expected.byte_size
                || row.ok_kind != ok_kind
                || row.ok_type_id != ok_id
                || row.ok_offset != expected.ok_offset
                || row.err_kind != err_kind
                || row.err_type_id != err_id
                || row.err_offset != expected.err_offset
            {
                return Err(NativeSessionError::ModuleAssociationMismatch(
                    "Result layout row mismatch between DSO and ValidatedNativePlanV2".to_owned(),
                ));
            }
        }
    }

    // Verify trusted profile configuration and trusted invocation rows.
    match &plan.trusted_profile {
        Some(tp) => {
            if meta.has_trusted_profile != 1
                || meta.default_scenario != tp.default_scenario
                || meta.default_grants_mask != tp.default_grants_mask
                || meta.default_sensor_limit != tp.default_sensor_limit
                || meta.program_trusted_invocation_count != tp.program_trusted_invocation_count
                || meta.trusted_invocation_count as usize != tp.invocations.len()
            {
                return Err(NativeSessionError::ModuleAssociationMismatch(
                    "trusted profile header in DSO disagrees with ValidatedNativePlanV2".to_owned(),
                ));
            }
            if !tp.invocations.is_empty() {
                if meta.trusted_invocations.is_null()
                    || (meta.trusted_invocations as usize)
                        % align_of::<super::abi::BowfinTrustedInvocationMetaV2>()
                        != 0
                {
                    return Err(NativeSessionError::ModuleAssociationMismatch(
                        "null or misaligned BowfinModuleMetaV2::trusted_invocations table"
                            .to_owned(),
                    ));
                }
                let rows = unsafe {
                    std::slice::from_raw_parts(meta.trusted_invocations, tp.invocations.len())
                };
                if rows != tp.invocations.as_slice() {
                    return Err(NativeSessionError::ModuleAssociationMismatch(
                        "trusted_invocations table disagrees with ValidatedNativePlanV2".to_owned(),
                    ));
                }
            }
        }
        None => {
            if meta.has_trusted_profile != 0
                || meta.default_scenario != 0
                || meta.default_grants_mask != 0
                || meta.default_sensor_limit != 0
                || meta.program_trusted_invocation_count != 0
                || meta.trusted_invocation_count != 0
                || !meta.trusted_invocations.is_null()
            {
                return Err(NativeSessionError::ModuleAssociationMismatch(
                    "resource-free plan cannot bind to a DSO compiled with a trusted profile"
                        .to_owned(),
                ));
            }
        }
    }

    Ok(())
}

fn read_rodata_str<'a>(
    ptr: *const c_char,
    len: u32,
    label: &'static str,
) -> Result<&'a str, NativeSessionError> {
    if len == 0 {
        return Ok("");
    }
    if ptr.is_null() || len > 65_536 {
        return Err(NativeSessionError::ModuleAssociationMismatch(format!(
            "invalid rodata pointer or length for {label}"
        )));
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len as usize) };
    std::str::from_utf8(bytes).map_err(|_| {
        NativeSessionError::ModuleAssociationMismatch(format!(
            "non-UTF-8 rodata identifier for {label}"
        ))
    })
}

fn decode_ok_return(
    executable: &CheckedExecutable,
    plan: &NativePlanV2,
    bytes: &[u8],
) -> Result<ExecutionResult, ExecutionError> {
    match plan.functions[0].return_type {
        None => Ok(ExecutionResult::NoValue),
        Some(PlanTypeV2::Bool) => {
            let b = decode_bool_byte(bytes)?;
            Ok(ExecutionResult::Value(RuntimeValue::Bool(b)))
        }
        Some(PlanTypeV2::Range(range_id)) => {
            let rv = decode_range_value(executable, range_id, bytes)?;
            Ok(ExecutionResult::Value(RuntimeValue::Range(rv)))
        }
        Some(PlanTypeV2::Record(record_id)) => {
            let fields = decode_record_fields(executable, plan, record_id, bytes)?;
            Ok(ExecutionResult::Value(RuntimeValue::Record {
                record: record_id,
                fields,
            }))
        }
        Some(PlanTypeV2::Result(result_id)) => {
            let layers = decode_result_layers(executable, plan, result_id, bytes)?;
            Ok(ExecutionResult::Value(RuntimeValue::Result(layers)))
        }
        Some(_) => Err(ExecutionError::integrity("native root return type")),
    }
}

fn decode_bool_byte(bytes: &[u8]) -> Result<bool, ExecutionError> {
    let Some(&raw) = bytes.first() else {
        return Err(ExecutionError::integrity("truncated native Bool return"));
    };
    match raw {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(ExecutionError::integrity("non-canonical native Bool byte")),
    }
}

fn decode_range_value(
    executable: &CheckedExecutable,
    range_id: RangeTypeId,
    bytes: &[u8],
) -> Result<RangeValue, ExecutionError> {
    if bytes.len() < 8 {
        return Err(ExecutionError::integrity("truncated native Range return"));
    }
    let mut word = [0u8; 8];
    word.copy_from_slice(&bytes[..8]);
    let value = i64::from_ne_bytes(word);
    let decl = executable
        .program
        .ranges()
        .get(range_id.0)
        .ok_or_else(|| ExecutionError::integrity("unknown native RangeTypeId"))?;
    if value < decl.min || value > decl.max {
        return Err(ExecutionError::integrity(
            "native Range return value outside declared bounds",
        ));
    }
    Ok(RangeValue {
        ty: range_id,
        value,
    })
}

fn decode_record_fields(
    executable: &CheckedExecutable,
    plan: &NativePlanV2,
    record_id: RecordId,
    bytes: &[u8],
) -> Result<Vec<(crate::hir::FieldId, RangeValue)>, ExecutionError> {
    let rec = plan
        .records
        .iter()
        .find(|r| r.id == record_id)
        .ok_or_else(|| ExecutionError::integrity("missing native Record metadata"))?;
    let needed = rec
        .fields
        .len()
        .checked_mul(8)
        .ok_or_else(|| ExecutionError::integrity("native Record byte size overflow"))?;
    if bytes.len() < needed {
        return Err(ExecutionError::integrity("truncated native Record return"));
    }
    let mut fields = Vec::with_capacity(rec.fields.len());
    for (idx, field_decl) in rec.fields.iter().enumerate() {
        let offset = idx * 8;
        let rv = decode_range_value(executable, field_decl.range, &bytes[offset..offset + 8])?;
        fields.push((field_decl.id, rv));
    }
    Ok(fields)
}

fn decode_result_layers(
    executable: &CheckedExecutable,
    plan: &NativePlanV2,
    outer_id: ResultTypeId,
    bytes: &[u8],
) -> Result<Vec<ResultLayer>, ExecutionError> {
    let mut layers = Vec::new();
    let mut current_id = outer_id;
    let mut current_bytes = bytes;

    for _ in 0..MAX_RESULT_DECODE_DEPTH {
        let decl: &PlanResultDeclV2 = plan
            .results
            .iter()
            .find(|r| r.id == current_id)
            .ok_or_else(|| ExecutionError::integrity("missing native Result metadata"))?;
        let size = decl.byte_size as usize;
        if size == 0 || current_bytes.len() < size {
            return Err(ExecutionError::integrity("truncated native Result return"));
        }
        let slice = &current_bytes[..size];
        let (tag, child_ty, offset) = match slice[0] {
            0 => (ResultTag::Ok, decl.ok_ty, decl.ok_offset as usize),
            1 => (ResultTag::Error, decl.err_ty, decl.err_offset as usize),
            _ => {
                return Err(ExecutionError::integrity(
                    "invalid active tag in native Result return",
                ));
            }
        };
        if offset == 0 || offset >= size {
            return Err(ExecutionError::integrity(
                "native Result payload offset OOB",
            ));
        }
        let payload_bytes = &slice[offset..];
        match child_ty {
            PlanTypeV2::Result(inner_id) => {
                layers.push(ResultLayer {
                    ty: current_id,
                    tag,
                    payload: None,
                });
                current_id = inner_id;
                current_bytes = payload_bytes;
            }
            PlanTypeV2::Bool => {
                let b = decode_bool_byte(payload_bytes)?;
                layers.push(ResultLayer {
                    ty: current_id,
                    tag,
                    payload: Some(ResultPayload::Bool(b)),
                });
                return Ok(layers);
            }
            PlanTypeV2::Range(range_id) => {
                let rv = decode_range_value(executable, range_id, payload_bytes)?;
                layers.push(ResultLayer {
                    ty: current_id,
                    tag,
                    payload: Some(ResultPayload::Range(rv)),
                });
                return Ok(layers);
            }
            PlanTypeV2::Record(record_id) => {
                let fields = decode_record_fields(executable, plan, record_id, payload_bytes)?;
                layers.push(ResultLayer {
                    ty: current_id,
                    tag,
                    payload: Some(ResultPayload::Record {
                        record: record_id,
                        fields,
                    }),
                });
                return Ok(layers);
            }
            _ => {
                return Err(ExecutionError::integrity(
                    "live Resource or invalid leaf cannot egress root Result",
                ));
            }
        }
    }

    Err(ExecutionError::integrity(
        "native Result chain exceeded MAX_RESULT_DECODE_DEPTH",
    ))
}

/// Self-contained FIPS 180-4 SHA-256 implementation so artifact provenance
/// verification requires zero external Cargo dependencies.
pub(in crate::execution) fn sha256_digest(input: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let process_block = |state: &mut [u32; 8], block: &[u8; 64]| {
        let mut w = [0u32; 64];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    };

    let mut chunks = input.chunks_exact(64);
    for chunk in &mut chunks {
        let mut block = [0u8; 64];
        block.copy_from_slice(chunk);
        process_block(&mut state, &block);
    }

    let rem = chunks.remainder();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut tail = [0u8; 128];
    tail[..rem.len()].copy_from_slice(rem);
    tail[rem.len()] = 0x80;
    if rem.len() < 56 {
        tail[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let mut b0 = [0u8; 64];
        b0.copy_from_slice(&tail[..64]);
        process_block(&mut state, &b0);
    } else {
        tail[120..128].copy_from_slice(&bit_len.to_be_bytes());
        let mut b0 = [0u8; 64];
        let mut b1 = [0u8; 64];
        b0.copy_from_slice(&tail[..64]);
        b1.copy_from_slice(&tail[64..128]);
        process_block(&mut state, &b0);
        process_block(&mut state, &b1);
    }

    let mut out = [0u8; 32];
    for (i, word) in state.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Formats a 32-byte SHA-256 digest as a lowercase 64-character hexadecimal string.
    fn hex_encode_digest(digest: &[u8; 32]) -> String {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(64);
        for byte in digest {
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }

    #[test]
    fn sha256_digest_matches_standard_fips_180_4_vectors() {
        let empty_hex = hex_encode_digest(&sha256_digest(b""));
        assert_eq!(
            empty_hex,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let abc_hex = hex_encode_digest(&sha256_digest(b"abc"));
        assert_eq!(
            abc_hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn runtime_handshake_verification_fails_closed_on_abi_or_layout_drift() {
        let valid = BowfinRuntimeHandshakeV2 {
            abi_version: BOWFIN_ABI_V2_VERSION,
            sizeof_exec_ctx: size_of::<BowfinExecCtx>() as u32,
            alignof_exec_ctx: align_of::<BowfinExecCtx>() as u32,
            sizeof_module_meta: size_of::<BowfinModuleMetaV2>() as u32,
            sizeof_custody_session: size_of::<BowfinCustodySessionV2>() as u32,
            alignof_custody_session: align_of::<BowfinCustodySessionV2>() as u32,
            max_custody_slots: MAX_CUSTODY_SLOTS as u32,
            max_audit_events: MAX_AUDIT_EVENTS as u32,
        };
        assert!(verify_runtime_handshake(&valid).is_ok());

        let mut wrong_abi = valid;
        wrong_abi.abi_version = 3;
        assert!(matches!(
            verify_runtime_handshake(&wrong_abi),
            Err(NativeSessionError::HandshakeMismatch(_))
        ));

        let mut wrong_ctx_size = valid;
        wrong_ctx_size.sizeof_exec_ctx = 320;
        assert!(matches!(
            verify_runtime_handshake(&wrong_ctx_size),
            Err(NativeSessionError::HandshakeMismatch(_))
        ));

        let mut wrong_custody_size = valid;
        wrong_custody_size.sizeof_custody_session += 8;
        assert!(matches!(
            verify_runtime_handshake(&wrong_custody_size),
            Err(NativeSessionError::HandshakeMismatch(_))
        ));
    }

    // Verify Phase 3 container-byte validation across Elf and PeCoff formats,
    // staged shared-object filename conventions, and top-to-bottom struct drop
    // ordering ensuring LoadedSharedObject unmaps before SessionScratchDir deletes
    // the backing directory on Windows.
    #[test]
    fn pecoff_session_container_gate_and_unmap_before_scratch_cleanup_drop_order() {
        use std::cell::RefCell;

        use super::super::pe_audit::tests::{
            build_synthetic_pe32_plus_dll, default_required_dll_exports_sorted,
        };

        // 1. Elf container gate requires 0x7fELF header.
        assert!(validate_shared_object_container_bytes(
            NativeTarget::X86_64UnknownLinuxGnu,
            b"\x7fELFvalid"
        )
        .is_ok());
        let elf_err = validate_shared_object_container_bytes(
            NativeTarget::X86_64UnknownLinuxGnu,
            b"MZnot_elf",
        )
        .unwrap_err();
        assert!(matches!(elf_err, NativeSessionError::DlopenFailed(_)));
        assert!(!elf_err.to_string().as_bytes().contains(&0x60));
        // Freestanding ARM ELF targets fail closed rather than passing the hosted Linux ELF container check.
        let freestanding_err = validate_shared_object_container_bytes(
            NativeTarget::Thumbv7emNoneEabihf,
            b"\x7fELFvalid",
        )
        .unwrap_err();
        assert!(matches!(
            freestanding_err,
            NativeSessionError::UnsupportedPlatform(_)
        ));
        assert!(!freestanding_err.to_string().as_bytes().contains(&0x60));

        // 2. PeCoff container gate runs full PE32+ DLL hardening, OS-import, and
        //    9-export verification before LoadLibraryW, mapping structural/hardening
        //    failures to DlopenFailed and missing required exports to MissingSymbol.
        let req_exports = default_required_dll_exports_sorted();
        let valid_dll = build_synthetic_pe32_plus_dll(
            0x0002 | 0x2000,
            0x0100 | 0x0040 | 0x0020,
            &["KERNEL32.dll", "msvcrt.dll"],
            &req_exports,
        );
        assert!(validate_shared_object_container_bytes(
            NativeTarget::X86_64PcWindowsGnu,
            &valid_dll
        )
        .is_ok());

        let unhardened_dll = build_synthetic_pe32_plus_dll(
            0x0002 | 0x2000,
            0x0040 | 0x0020,
            &["KERNEL32.dll"],
            &req_exports,
        );
        let unhardened_err = validate_shared_object_container_bytes(
            NativeTarget::X86_64PcWindowsGnu,
            &unhardened_dll,
        )
        .unwrap_err();
        assert!(matches!(
            unhardened_err,
            NativeSessionError::DlopenFailed(_)
        ));
        assert!(unhardened_err.to_string().contains("NX_COMPAT"));
        assert!(!unhardened_err.to_string().as_bytes().contains(&0x60));

        let no_handshake: Vec<(&str, bool)> = req_exports
            .iter()
            .copied()
            .filter(|(name, _)| *name != "bowfin_v2_runtime_handshake")
            .collect();
        let no_handshake_dll = build_synthetic_pe32_plus_dll(
            0x0002 | 0x2000,
            0x0100 | 0x0040 | 0x0020,
            &["KERNEL32.dll"],
            &no_handshake,
        );
        let missing_hs_err = validate_shared_object_container_bytes(
            NativeTarget::X86_64PcWindowsGnu,
            &no_handshake_dll,
        )
        .unwrap_err();
        assert!(matches!(
            missing_hs_err,
            NativeSessionError::MissingSymbol {
                symbol: "bowfin_v2_runtime_handshake",
                ..
            }
        ));
        assert!(!missing_hs_err.to_string().as_bytes().contains(&0x60));

        // 3. Staged shared-object filenames follow target shared-library conventions.
        let scratch_win = SessionScratchDir::create().expect("win scratch");
        let staged_win = scratch_win
            .stage_shared_object_bytes(b"dll-bytes", NativeTarget::X86_64PcWindowsGnu)
            .expect("stage win dll");
        assert_eq!(
            staged_win.file_name().and_then(|s| s.to_str()),
            Some("bowfin_staged_v2.dll")
        );
        let scratch_win_dir = scratch_win.dir.clone();
        assert!(scratch_win_dir.exists());
        drop(scratch_win);
        assert!(!scratch_win_dir.exists());

        let scratch_lin = SessionScratchDir::create().expect("linux scratch");
        let staged_lin = scratch_lin
            .stage_shared_object_bytes(b"so-bytes", NativeTarget::X86_64UnknownLinuxGnu)
            .expect("stage linux so");
        assert_eq!(
            staged_lin.file_name().and_then(|s| s.to_str()),
            Some("libbowfin_staged_v2.so")
        );
        drop(scratch_lin);

        // 4. Confirm Rust struct field drop order (top-to-bottom) and local stack
        //    drop order (reverse declaration) both unmap before removing scratch.
        let log: RefCell<Vec<&'static str>> = RefCell::new(Vec::new());
        struct DropRecorder<'b> {
            tag: &'static str,
            log: &'b RefCell<Vec<&'static str>>,
        }
        impl Drop for DropRecorder<'_> {
            fn drop(&mut self) {
                self.log.borrow_mut().push(self.tag);
            }
        }
        struct SessionDropLayout<'b> {
            _dso: DropRecorder<'b>,
            _staged_scratch: DropRecorder<'b>,
        }
        {
            let layout = SessionDropLayout {
                _dso: DropRecorder {
                    tag: "unmap_dso",
                    log: &log,
                },
                _staged_scratch: DropRecorder {
                    tag: "remove_scratch_dir",
                    log: &log,
                },
            };
            drop(layout);
        }
        assert_eq!(*log.borrow(), vec!["unmap_dso", "remove_scratch_dir"]);
    }
}
