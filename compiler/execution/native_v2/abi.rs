// Frozen Stage N2 private native ABI (BowfinAbiV2, version 4).
//
// Every compiled Bowfin function in Direct LLVM (-O0) and Restricted C17 (-O0)
// uses the uniform three-pointer entry signature:
//
//   BowfinStatus bowfin_fn_N(
//       BowfinExecCtx *ctx,
//       const BowfinArgs_N *args,   // NULL for 0-arg functions
//       BowfinRet_N *out_ret        // NULL for ReturnNoValue; write-on-OK only
//   );
//
// Recoverable Result::Error values travel through *out_ret with BowfinStatus::Ok
// inside explicit two-payload tagged structs BowfinRes_N. Linear Stage N2B-2
// Resource values travel as opaque 64-bit BowfinResourceHandleV2 tokens
// (slot_index in the low 32 bits, non-zero generation in the high 32 bits)
// backed by fixed-capacity session custody in BowfinExecCtx. Non-Ok status codes
// denote unrecoverable traps, configured execution-limit stops, host failures,
// or internal integrity stops.

use std::ffi::{c_char, c_int, c_void};
use std::mem::{align_of, offset_of, size_of};

use crate::execution::ExecutionLimits;
use crate::hir::{FunctionId, RangeTypeId, ResultTypeId};
use crate::lexer::Span;
use crate::trusted::{Binding, Grants, Scenario};

// Version 4 activates the 32-byte Stage N2B-2 custody tail in BowfinExecCtx
// (preserving its exact 352-byte size and field offsets), adds
// BOWFIN_RET_KIND_RESOURCE (5), and extends BowfinModuleMetaV2 (112 -> 144 bytes
// on 64-bit targets) with static trusted profile configuration and
// BowfinTrustedInvocationMetaV2 tables.
pub(in crate::execution) const BOWFIN_ABI_V2_VERSION: u32 = 4;
pub(in crate::execution) const TARGET_TRIPLE_X86_64_LINUX_GNU: &str = "x86_64-unknown-linux-gnu";
pub(in crate::execution) const LLVM_DATALAYOUT_X86_64_LINUX_GNU: &str =
    "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128";

// Canonical target triple and pinned LLVM 18.1.7 datalayout for 64-bit Windows
// MinGW-w64 PE-COFF native codegen (Target #2 in docs/TARGET_ROADMAP.md).
// Every pointer width, scalar alignment (i64:64, i128:128), f80:128 width,
// native integer register set, and 128-bit stack alignment (S128) matches
// x86_64-unknown-linux-gnu; only the symbol-mangling token changes from ELF
// (m:e) to 64-bit Windows PE-COFF (m:w, zero leading underscore on x86_64).
pub(in crate::execution) const TARGET_TRIPLE_X86_64_WINDOWS_GNU: &str = "x86_64-pc-windows-gnu";
pub(in crate::execution) const LLVM_DATALAYOUT_X86_64_WINDOWS_GNU: &str =
    "e-m:w-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128";

// Canonical target triple and pinned LLVM 18.1.7 datalayout for 32-bit
// bare-metal ARM Cortex-M4F hard-float native codegen (Target #3 in
// docs/TARGET_ROADMAP.md). Under AAPCS (ARM EABI), pointers and function
// pointers are 32-bit and 4-byte aligned (p:32:32, Fi8), 64-bit integers keep
// 8-byte natural alignment (i64:64), aggregates align up to 32 bits (a:0:32)
// unless promoted by an 8-byte member, native registers are 32-bit (n32), and
// the call stack maintains 64-bit alignment (S64).
pub(in crate::execution) const TARGET_TRIPLE_THUMBV7EM_NONE_EABIHF: &str =
    "thumbv7em-none-eabihf";
pub(in crate::execution) const LLVM_DATALAYOUT_THUMBV7EM_NONE_EABIHF: &str =
    "e-m:e-p:32:32-Fi8-i64:64-v128:64:128-a:0:32-n32-S64";

// Binary container and object-file format targeted by Stage N2B-2 codegen.
// Always pair ObjectFormat checks with TargetEnvironment so bare-metal ARM
// EABI ELF is never conflated with hosted 64-bit Linux GNU ELF.
// Kept concrete and zero-generic to satisfy TC-001 (scripts/verify-rustc-164250.py).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectFormat {
    // Executable and Linkable Format used on Linux GNU and bare-metal ARM EABI.
    Elf,
    // Portable Executable / Common Object File Format used on x86_64-pc-windows-gnu.
    PeCoff,
}

// Operating environment classification distinguishing hosted OS targets (which
// provide an OS process entry, dynamic shared-library loader, and GNU stack
// notes on ELF) from freestanding bare-metal microcontroller targets (zero OS,
// zero dynamic loader, and zero hosted GNU stack note directives).
// Kept concrete and zero-generic to satisfy TC-001 (scripts/verify-rustc-164250.py).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetEnvironment {
    // Hosted operating-system process and dynamic-loader environment.
    HostedOs,
    // Bare-metal freestanding execution environment with no OS or libc.
    Freestanding,
}

// Closed descriptor for supported Stage N2B-2 native compilation targets.
// Owns target triple, verified LLVM 18.1.7 datalayout, binary object format,
// execution environment, pointer width and alignment, standalone executable
// suffix, and hosted dynamic shared-library naming conventions.
// Kept concrete and zero-generic to satisfy TC-001 (scripts/verify-rustc-164250.py).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeTarget {
    // Target #1: 64-bit Linux GNU System V AMD64 hosted ELF.
    X86_64UnknownLinuxGnu,
    // Target #2: 64-bit Windows MinGW-w64 Win64 hosted PE-COFF.
    X86_64PcWindowsGnu,
    // Target #3: 32-bit bare-metal ARM Cortex-M4F hard-float freestanding ELF.
    Thumbv7emNoneEabihf,
}

impl NativeTarget {
    // Complete closed list of supported Stage N2B-2 native compilation targets.
    pub const ALL: [Self; 3] = [
        Self::X86_64UnknownLinuxGnu,
        Self::X86_64PcWindowsGnu,
        Self::Thumbv7emNoneEabihf,
    ];

    // Canonical LLVM and toolchain target triple string for this target.
    pub const fn triple(self) -> &'static str {
        match self {
            Self::X86_64UnknownLinuxGnu => TARGET_TRIPLE_X86_64_LINUX_GNU,
            Self::X86_64PcWindowsGnu => TARGET_TRIPLE_X86_64_WINDOWS_GNU,
            Self::Thumbv7emNoneEabihf => TARGET_TRIPLE_THUMBV7EM_NONE_EABIHF,
        }
    }

    // Verified LLVM 18.1.7 target datalayout string for this target.
    pub const fn llvm_datalayout(self) -> &'static str {
        match self {
            Self::X86_64UnknownLinuxGnu => LLVM_DATALAYOUT_X86_64_LINUX_GNU,
            Self::X86_64PcWindowsGnu => LLVM_DATALAYOUT_X86_64_WINDOWS_GNU,
            Self::Thumbv7emNoneEabihf => LLVM_DATALAYOUT_THUMBV7EM_NONE_EABIHF,
        }
    }

    // Binary object-file and executable container format for this target.
    pub const fn object_format(self) -> ObjectFormat {
        match self {
            Self::X86_64UnknownLinuxGnu | Self::Thumbv7emNoneEabihf => ObjectFormat::Elf,
            Self::X86_64PcWindowsGnu => ObjectFormat::PeCoff,
        }
    }

    // Execution environment classification (HostedOs vs Freestanding) for this target.
    pub const fn environment(self) -> TargetEnvironment {
        match self {
            Self::X86_64UnknownLinuxGnu | Self::X86_64PcWindowsGnu => TargetEnvironment::HostedOs,
            Self::Thumbv7emNoneEabihf => TargetEnvironment::Freestanding,
        }
    }

    // Native data and function pointer byte width on this target (8 on x86_64, 4 on Cortex-M4F).
    pub const fn pointer_byte_size(self) -> u32 {
        match self {
            Self::X86_64UnknownLinuxGnu | Self::X86_64PcWindowsGnu => 8,
            Self::Thumbv7emNoneEabihf => 4,
        }
    }

    // Required natural byte alignment for pointer loads, stores, allocas, and
    // pointer-only metadata aggregates on this target (8 on x86_64, 4 on AAPCS).
    pub const fn pointer_align(self) -> u32 {
        match self {
            Self::X86_64UnknownLinuxGnu | Self::X86_64PcWindowsGnu => 8,
            Self::Thumbv7emNoneEabihf => 4,
        }
    }

    // Default filename suffix appended to linked standalone executables or firmware ELF images.
    pub const fn executable_suffix(self) -> &'static str {
        match self {
            Self::X86_64UnknownLinuxGnu => "",
            Self::X86_64PcWindowsGnu => ".exe",
            Self::Thumbv7emNoneEabihf => ".elf",
        }
    }

    // Default filename prefix prepended to linked dynamic shared libraries on
    // hosted targets (empty on freestanding targets, which reject SharedObject).
    pub const fn shared_library_prefix(self) -> &'static str {
        match self {
            Self::X86_64UnknownLinuxGnu => "lib",
            Self::X86_64PcWindowsGnu | Self::Thumbv7emNoneEabihf => "",
        }
    }

    // Default filename suffix appended to linked dynamic shared libraries on
    // hosted targets (empty on freestanding targets, which reject SharedObject).
    pub const fn shared_library_suffix(self) -> &'static str {
        match self {
            Self::X86_64UnknownLinuxGnu => ".so",
            Self::X86_64PcWindowsGnu => ".dll",
            Self::Thumbv7emNoneEabihf => "",
        }
    }

    // Parse an exact canonical target triple into a closed NativeTarget,
    // returning None fail-closed for any unknown or unimplemented target.
    pub fn from_triple(triple: &str) -> Option<Self> {
        match triple {
            TARGET_TRIPLE_X86_64_LINUX_GNU => Some(Self::X86_64UnknownLinuxGnu),
            TARGET_TRIPLE_X86_64_WINDOWS_GNU => Some(Self::X86_64PcWindowsGnu),
            TARGET_TRIPLE_THUMBV7EM_NONE_EABIHF => Some(Self::Thumbv7emNoneEabihf),
            _ => None,
        }
    }

    // Resolve a host (target_arch, target_os) pair to its hosted native codegen
    // target. Freestanding bare-metal targets never run the host compiler binary
    // and therefore never resolve as a host target. On 64-bit Windows hosts, both
    // MSVC-built bowfin.exe release binaries and GNU-built developer binaries map
    // directly to X86_64PcWindowsGnu because both toolchains share the Microsoft
    // x64 calling convention and BowfinAbiV2 passes only fixed-width integer
    // scalars and pointers across boundaries.
    pub fn resolve_host_target(arch: &str, os: &str) -> Option<Self> {
        match (arch, os) {
            ("x86_64", "linux") => Some(Self::X86_64UnknownLinuxGnu),
            ("x86_64", "windows") => Some(Self::X86_64PcWindowsGnu),
            _ => None,
        }
    }

    // Detect the NativeTarget corresponding to the running compiler host binary,
    // returning None on hosts without a supported native linking target.
    pub const fn host() -> Option<Self> {
        if cfg!(all(target_arch = "x86_64", target_os = "linux")) {
            Some(Self::X86_64UnknownLinuxGnu)
        } else if cfg!(all(target_arch = "x86_64", target_os = "windows")) {
            Some(Self::X86_64PcWindowsGnu)
        } else {
            None
        }
    }
}

// Maximum materialized byte width permitted for any root return value or
// BowfinAbiV2 aggregate slot, matching BOWFIN_V2_MAX_ROOT_RET_BYTES (4096) in
// bowfin_rt_v2.h so admitted roots never exceed the fixed stack return buffer.
pub(in crate::execution) const MAX_ROOT_RET_BYTES: u32 = 4096;

// Maximum call-trace frames retained in BowfinExecCtx, matching
// ExecutionLimits::MAX.trace_depth.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::execution) const TRACE_CALL_SITES_CAPACITY: usize = 64;

// Fixed physical Sensor token slot capacity in BowfinCustodySessionV2.
pub(in crate::execution) const MAX_CUSTODY_SLOTS: usize = 1024;

// Fixed trusted audit event ring/array capacity in BowfinCustodySessionV2.
pub(in crate::execution) const MAX_AUDIT_EVENTS: usize = 4096;

// Sentinel stored in BowfinExecCtx::stop_site_id before a trap or limit stop,
// and in BowfinTrustedInvocationMetaV2 phase stop-site fields when unused.
pub(in crate::execution) const NO_SITE_ID: u32 = u32::MAX;

// Sentinel stored in BowfinStopSiteV2::range_id for non-range-trap sites.
pub(in crate::execution) const NO_RANGE_ID: u32 = u32::MAX;

// Stop subkind codes stored in BowfinExecCtx::stop_subkind to distinguish
// specific configured-limit or host-failure stop reasons without altering the
// frozen BowfinStatus 0..=8 enum encoding.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::execution) const STOP_SUBKIND_NONE: u32 = 0;
pub(in crate::execution) const STOP_SUBKIND_LIVE_SENSOR_COUNT: u32 = 1;
pub(in crate::execution) const STOP_SUBKIND_HOST_RELEASE_FAILURE: u32 = 2;
pub(in crate::execution) const STOP_SUBKIND_HOST_BOUNDARY_FAILURE: u32 = 3;

// Return kind discriminants stored in BowfinModuleMetaV2::root_ret_kind and
// BowfinResultMetaV2 ok_kind and err_kind fields.
pub(in crate::execution) const RET_KIND_VOID: u32 = 0;
#[allow(dead_code)]
pub(in crate::execution) const RET_KIND_BOOL: u32 = 1;
#[allow(dead_code)]
pub(in crate::execution) const RET_KIND_RANGE: u32 = 2;
#[allow(dead_code)]
pub(in crate::execution) const RET_KIND_RECORD: u32 = 3;
#[allow(dead_code)]
pub(in crate::execution) const RET_KIND_RESULT: u32 = 4;
#[allow(dead_code)]
pub(in crate::execution) const RET_KIND_RESOURCE: u32 = 5;

// Audit event discriminants stored in BowfinAuditEventV2::kind.
pub(in crate::execution) const AUDIT_KIND_ATTEMPT: u32 = 0;
pub(in crate::execution) const AUDIT_KIND_RECEIVED: u32 = 1;
pub(in crate::execution) const AUDIT_KIND_PUBLISHED: u32 = 2;
pub(in crate::execution) const AUDIT_KIND_RELEASE_ATTEMPT: u32 = 3;
pub(in crate::execution) const AUDIT_KIND_RELEASE_COMPLETE: u32 = 4;
pub(in crate::execution) const AUDIT_KIND_RELEASE_FAILURE: u32 = 5;
pub(in crate::execution) const AUDIT_KIND_FINISH_PREFIX: u32 = 6;
pub(in crate::execution) const AUDIT_KIND_FINISH_PROTECTED: u32 = 7;

// Explicit completion-custody phase codes stored in
// BowfinCustodySessionV2::pending_finish_phase.
pub(in crate::execution) const FINISH_PHASE_NONE: u8 = 0;
pub(in crate::execution) const FINISH_PHASE_RESERVED: u8 = 1;
pub(in crate::execution) const FINISH_PHASE_CONSUMED: u8 = 2;
pub(in crate::execution) const FINISH_PHASE_ATTEMPTED: u8 = 3;
pub(in crate::execution) const FINISH_PHASE_OUTCOME_PROTECTED: u8 = 4;
pub(in crate::execution) const FINISH_PHASE_RELEASE_PENDING: u8 = 5;
pub(in crate::execution) const FINISH_PHASE_RELEASING: u8 = 6;
pub(in crate::execution) const FINISH_PHASE_RELEASED: u8 = 7;
pub(in crate::execution) const FINISH_PHASE_DELIVERED: u8 = 8;

// Bounded physical-failure seam phase codes passed to BowfinHostOpsV2::phase_gate.
pub(in crate::execution) const HOST_PHASE_BEFORE_HANDOFF: u32 = 0;
pub(in crate::execution) const HOST_PHASE_HANDOFF_ACCEPTED: u32 = 1;
pub(in crate::execution) const HOST_PHASE_BEFORE_ATTEMPT: u32 = 2;
pub(in crate::execution) const HOST_PHASE_AFTER_PROTECTION: u32 = 3;
pub(in crate::execution) const HOST_PHASE_BEFORE_DELIVERY: u32 = 4;

// Grant bitmask flags encoded into BowfinModuleMetaV2::default_grants_mask and
// BowfinCustodySessionV2::grants_mask.
pub(in crate::execution) const GRANT_BIT_OPEN: u32 = 1 << 0;
pub(in crate::execution) const GRANT_BIT_READ: u32 = 1 << 1;
pub(in crate::execution) const GRANT_BIT_RELEASE: u32 = 1 << 2;
pub(in crate::execution) const GRANT_BIT_FINISH: u32 = 1 << 3;

// Encode a compiler-selected sensor-demo Grants struct into the 4-bit ABI mask.
pub(in crate::execution) const fn encode_grants_mask(grants: Grants) -> u32 {
    let mut mask = 0u32;
    if grants.open {
        mask |= GRANT_BIT_OPEN;
    }
    if grants.read {
        mask |= GRANT_BIT_READ;
    }
    if grants.release {
        mask |= GRANT_BIT_RELEASE;
    }
    if grants.finish {
        mask |= GRANT_BIT_FINISH;
    }
    mask
}

// Encode a compiler-selected sensor-demo Scenario into its deterministic ABI tag.
pub(in crate::execution) const fn encode_sensor_scenario(scenario: Scenario) -> u32 {
    match scenario {
        Scenario::Sample => 0,
        Scenario::NoSensor => 1,
        Scenario::OpenIoFailure => 2,
        Scenario::NoSample => 3,
        Scenario::ReadIoFailure => 4,
        Scenario::FinishIoFailure => 5,
        Scenario::FinishPartialIoFailure => 6,
        Scenario::Warning => 7,
        Scenario::Critical => 8,
    }
}

// Encode an approved trusted catalog Binding into its BowfinTrustedOpBindingV2 tag.
pub(in crate::execution) const fn encode_trusted_binding(binding: Binding) -> u32 {
    match binding {
        Binding::SensorOpenV1 => 0,
        Binding::SensorReadV1 => 1,
        Binding::SensorFinishV1 => 2,
        Binding::SensorReleaseV1 => 3,
    }
}

pub(in crate::execution) fn function_symbol(id: FunctionId) -> String {
    format!("bowfin_fn_{}", id.0)
}

pub(in crate::execution) fn args_type_symbol(id: FunctionId) -> String {
    format!("BowfinArgs_{}", id.0)
}

pub(in crate::execution) fn ret_type_symbol(id: FunctionId) -> String {
    format!("BowfinRet_{}", id.0)
}

// Return the canonical C17 typedef and LLVM struct stem for a ResultTypeId.
pub(in crate::execution) fn result_type_symbol(id: ResultTypeId) -> String {
    format!("BowfinRes_{}", id.0)
}

// Round offset upward to the next multiple of align (where align is 1 or 8),
// returning None on arithmetic overflow or invalid alignment.
pub(in crate::execution) const fn align_up_u32(offset: u32, align: u32) -> Option<u32> {
    if align != 1 && align != 8 {
        return None;
    }
    let rem = offset % align;
    if rem == 0 {
        Some(offset)
    } else {
        offset.checked_add(align - rem)
    }
}

// Compute the BowfinAbiV2 x86_64 C17 and Direct LLVM IR layout (byte_size,
// align, ok_offset, err_offset) for a two-payload tagged Result struct:
//   struct BowfinRes_N { uint8_t tag; ok_type ok_val; err_type err_val; }
// Because every BowfinAbiV2 aggregate member uses fixed-width uint8_t, int64_t,
// uint64_t, or 64-bit pointer storage (never C long or bitfields), C17 struct
// alignment and padding are byte-identical across SysV AMD64 (LP64) and Win64
// MinGW-w64 (LLP64). Returns None if any offset or total size overflows u32 or
// exceeds the 4096-byte MAX_ROOT_RET_BYTES ceiling.
pub(in crate::execution) const fn compute_result_abi_layout(
    ok_size: u32,
    ok_align: u32,
    err_size: u32,
    err_align: u32,
) -> Option<(u32, u32, u32, u32)> {
    if ok_size == 0 || err_size == 0 {
        return None;
    }
    let Some(ok_offset) = align_up_u32(1, ok_align) else {
        return None;
    };
    let Some(after_ok) = ok_offset.checked_add(ok_size) else {
        return None;
    };
    let Some(err_offset) = align_up_u32(after_ok, err_align) else {
        return None;
    };
    let Some(after_err) = err_offset.checked_add(err_size) else {
        return None;
    };
    let struct_align = if ok_align >= err_align {
        ok_align
    } else {
        err_align
    };
    let Some(byte_size) = align_up_u32(after_err, struct_align) else {
        return None;
    };
    if byte_size > MAX_ROOT_RET_BYTES {
        return None;
    }
    Some((byte_size, struct_align, ok_offset, err_offset))
}

// Fixed 32-bit status tag returned by every generated bowfin_fn_N entry.
#[cfg_attr(not(test), allow(dead_code))]
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum BowfinStatus {
    Ok = 0,
    TrapRange = 1,
    TrapArith = 2,
    LimitFuel = 3,
    LimitCallDepth = 4,
    LimitExprDepth = 5,
    LimitStorage = 6,
    HostFailure = 7,
    InternalIntegrity = 8,
}

#[cfg_attr(not(test), allow(dead_code))]
impl BowfinStatus {
    pub(in crate::execution) const fn code(self) -> u32 {
        self as u32
    }

    pub(in crate::execution) const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Ok),
            1 => Some(Self::TrapRange),
            2 => Some(Self::TrapArith),
            3 => Some(Self::LimitFuel),
            4 => Some(Self::LimitCallDepth),
            5 => Some(Self::LimitExprDepth),
            6 => Some(Self::LimitStorage),
            7 => Some(Self::HostFailure),
            8 => Some(Self::InternalIntegrity),
            _ => None,
        }
    }
}

// Pinned representation for Stage N2B-2 linear Resource values: an opaque
// 64-bit custody-table handle (slot_index in low 32 bits, non-zero generation
// in high 32 bits; 0 denotes moved/vacant custody). Passing opaque handles
// keeps const BowfinArgs_N * invariant across Stage N2A and Stage N2B.
#[cfg_attr(not(test), allow(dead_code))]
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct BowfinResourceHandleV2(pub(in crate::execution) u64);

#[cfg_attr(not(test), allow(dead_code))]
impl BowfinResourceHandleV2 {
    pub(in crate::execution) const NULL: Self = Self(0);

    pub(in crate::execution) const fn from_parts(slot: u32, generation: u32) -> Self {
        Self((slot as u64) | ((generation as u64) << 32))
    }

    pub(in crate::execution) const fn slot(self) -> u32 {
        self.0 as u32
    }

    pub(in crate::execution) const fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }

    pub(in crate::execution) const fn raw(self) -> u64 {
        self.0
    }
}

// Stack-allocated intrusive cleanup frame node linked through
// BowfinExecCtx::cleanup_frame_head across active resource-bearing frames,
// mirroring BowfinCleanupFrameV2 in bowfin_rt_v2.h byte-for-byte (16 bytes on
// 64-bit targets, 12 bytes on 32-bit AAPCS targets).
#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(in crate::execution) struct BowfinCleanupFrameV2 {
    pub(in crate::execution) prev: *mut BowfinCleanupFrameV2,
    pub(in crate::execution) function_id: u32,
    pub(in crate::execution) reserved_pad: u32,
}

// Fixed-capacity physical Sensor token slot inside BowfinCustodySessionV2.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct BowfinSensorSlotV2 {
    pub(in crate::execution) occupied: u32,
    pub(in crate::execution) generation: u32,
    pub(in crate::execution) identity: u64,
}

// Fixed-capacity trusted audit event record inside BowfinCustodySessionV2.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct BowfinAuditEventV2 {
    pub(in crate::execution) kind: u32,
    pub(in crate::execution) aux: u32,
    pub(in crate::execution) subject_id: u64,
}

// Pluggable deterministic host binding dispatch table bound into
// BowfinExecCtx::host_ops for trusted profile executions.
#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::execution) struct BowfinHostOpsV2 {
    pub(in crate::execution) sensor_open: Option<
        unsafe extern "C" fn(
            session: *mut BowfinCustodySessionV2,
            expected_sensor: u64,
            out_tag: *mut u8,
            out_err: *mut i64,
        ) -> c_int,
    >,
    pub(in crate::execution) sensor_read: Option<
        unsafe extern "C" fn(
            session: *mut BowfinCustodySessionV2,
            observed_identity: u64,
            out_tag: *mut u8,
            out_val: *mut i64,
        ) -> c_int,
    >,
    pub(in crate::execution) sensor_finish: Option<
        unsafe extern "C" fn(
            session: *mut BowfinCustodySessionV2,
            sensor_identity: u64,
            out_tag: *mut u8,
            out_val: *mut i64,
            out_prefix_units: *mut u8,
        ) -> c_int,
    >,
    pub(in crate::execution) sensor_release: Option<
        unsafe extern "C" fn(session: *mut BowfinCustodySessionV2, sensor_identity: u64) -> c_int,
    >,
    pub(in crate::execution) phase_gate: Option<
        unsafe extern "C" fn(
            session: *mut BowfinCustodySessionV2,
            ordinal: u32,
            invocation: u64,
            phase: u32,
        ) -> c_int,
    >,
}

// Fixed-capacity retained native custody table (82,016 bytes, 8-byte aligned)
// mirroring BowfinCustodySessionV2 in bowfin_rt_v2.h byte-for-byte.
#[repr(C, align(8))]
pub(in crate::execution) struct BowfinCustodySessionV2 {
    pub(in crate::execution) scenario: u32,
    pub(in crate::execution) grants_mask: u32,
    pub(in crate::execution) sensor_limit: u32,
    pub(in crate::execution) live_count: u32,
    pub(in crate::execution) entries_high_water: u32,
    pub(in crate::execution) pending_finish_active: u32,
    pub(in crate::execution) protected_finish_tag: u8,
    pub(in crate::execution) pending_finish_phase: u8,
    pub(in crate::execution) protected_finish_present: u8,
    pub(in crate::execution) pending_finish_prefix_units: u8,
    pub(in crate::execution) pending_finish_ordinal: u32,
    pub(in crate::execution) protected_finish_val: i64,
    pub(in crate::execution) next_invocation: u64,
    pub(in crate::execution) next_sensor: u64,
    pub(in crate::execution) current_cleanup_handle: BowfinResourceHandleV2,
    pub(in crate::execution) pending_finish_handle: BowfinResourceHandleV2,
    pub(in crate::execution) pending_open_handle: BowfinResourceHandleV2,
    pub(in crate::execution) pending_open_ordinal: u32,
    pub(in crate::execution) pending_open_active: u32,
    pub(in crate::execution) audit_len: u32,
    pub(in crate::execution) audit_truncated: u32,
    pub(in crate::execution) slots: [BowfinSensorSlotV2; MAX_CUSTODY_SLOTS],
    pub(in crate::execution) audit_events: [BowfinAuditEventV2; MAX_AUDIT_EVENTS],
}

// Static read-only runtime ABI and layout handshake descriptor exported by
// bowfin_rt_v2.c as bowfin_v2_runtime_handshake.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct BowfinRuntimeHandshakeV2 {
    pub(in crate::execution) abi_version: u32,
    pub(in crate::execution) sizeof_exec_ctx: u32,
    pub(in crate::execution) alignof_exec_ctx: u32,
    pub(in crate::execution) sizeof_module_meta: u32,
    pub(in crate::execution) sizeof_custody_session: u32,
    pub(in crate::execution) alignof_custody_session: u32,
    pub(in crate::execution) max_custody_slots: u32,
    pub(in crate::execution) max_audit_events: u32,
}

// Static range descriptor row exported inside BowfinModuleMetaV2::ranges.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(in crate::execution) struct BowfinRangeMetaV2 {
    pub(in crate::execution) range_id: u32,
    pub(in crate::execution) name_len: u32,
    pub(in crate::execution) name: *const c_char,
    pub(in crate::execution) min_val: i64,
    pub(in crate::execution) max_val: i64,
}

// Static record field descriptor row exported inside BowfinRecordMetaV2::fields.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(in crate::execution) struct BowfinFieldMetaV2 {
    pub(in crate::execution) field_id: u32,
    pub(in crate::execution) decl_index: u32,
    pub(in crate::execution) range_id: u32,
    pub(in crate::execution) name_len: u32,
    pub(in crate::execution) name: *const c_char,
}

// Static nominal record descriptor row exported inside BowfinModuleMetaV2::records.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(in crate::execution) struct BowfinRecordMetaV2 {
    pub(in crate::execution) record_id: u32,
    pub(in crate::execution) field_count: u32,
    pub(in crate::execution) name_len: u32,
    pub(in crate::execution) reserved_pad: u32,
    pub(in crate::execution) name: *const c_char,
    pub(in crate::execution) fields: *const BowfinFieldMetaV2,
}

// Static function descriptor row exported inside BowfinModuleMetaV2::functions.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(in crate::execution) struct BowfinFunctionMetaV2 {
    pub(in crate::execution) function_id: u32,
    pub(in crate::execution) name_len: u32,
    pub(in crate::execution) name: *const c_char,
}

// Root invocation thunk function-pointer type stored in BowfinModuleMetaV2::root_thunk.
pub(in crate::execution) type BowfinRootThunkV2 =
    unsafe extern "C" fn(ctx: *mut BowfinExecCtx, out_ret: *mut c_void) -> u32;

// Static module metadata manifest exported as bowfin_v2_module_meta by every
// emitted Direct LLVM IR and Restricted C17 translation unit (144 bytes on
// 64-bit targets, 8-byte aligned).
#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::execution) struct BowfinModuleMetaV2 {
    pub(in crate::execution) abi_version: u32,
    pub(in crate::execution) root_function_id: u32,
    pub(in crate::execution) root_fuel_site_id: u32,
    pub(in crate::execution) root_call_depth_site_id: u32,
    pub(in crate::execution) root_call_site_id: u32,
    pub(in crate::execution) root_ret_kind: u32,
    pub(in crate::execution) root_ret_type_id: u32,
    pub(in crate::execution) root_ret_bytes: u32,
    pub(in crate::execution) range_count: u32,
    pub(in crate::execution) record_count: u32,
    pub(in crate::execution) stop_site_count: u32,
    pub(in crate::execution) call_site_count: u32,
    pub(in crate::execution) function_count: u32,
    pub(in crate::execution) result_count: u32,
    pub(in crate::execution) has_trusted_profile: u32,
    pub(in crate::execution) default_scenario: u32,
    pub(in crate::execution) default_grants_mask: u32,
    pub(in crate::execution) default_sensor_limit: u32,
    pub(in crate::execution) program_trusted_invocation_count: u32,
    pub(in crate::execution) trusted_invocation_count: u32,
    pub(in crate::execution) root_thunk: Option<BowfinRootThunkV2>,
    pub(in crate::execution) ranges: *const BowfinRangeMetaV2,
    pub(in crate::execution) records: *const BowfinRecordMetaV2,
    pub(in crate::execution) stop_sites: *const BowfinStopSiteV2,
    pub(in crate::execution) call_sites: *const BowfinCallSiteV2,
    pub(in crate::execution) functions: *const BowfinFunctionMetaV2,
    pub(in crate::execution) results: *const BowfinResultMetaV2,
    pub(in crate::execution) trusted_invocations: *const BowfinTrustedInvocationMetaV2,
}

// One row of the generated static rodata stop-site table indexed by
// BowfinExecCtx::stop_site_id. Captures the enclosing statement or terminator
// span, optional failing subexpression span, and optional RangeTypeId.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct BowfinStopSiteV2 {
    pub(in crate::execution) op_line: u32,
    pub(in crate::execution) op_col: u32,
    pub(in crate::execution) expr_line: u32,
    pub(in crate::execution) expr_col: u32,
    pub(in crate::execution) has_expr: u32,
    pub(in crate::execution) range_id: u32,
}

impl BowfinStopSiteV2 {
    pub(in crate::execution) fn operation_only(op: Span) -> Result<Self, &'static str> {
        Ok(Self {
            op_line: u32::try_from(op.line).map_err(|_| "stop-site op_line overflow")?,
            op_col: u32::try_from(op.column).map_err(|_| "stop-site op_col overflow")?,
            expr_line: 0,
            expr_col: 0,
            has_expr: 0,
            range_id: NO_RANGE_ID,
        })
    }

    pub(in crate::execution) fn expression(
        op: Span,
        expr: Span,
        range: Option<RangeTypeId>,
    ) -> Result<Self, &'static str> {
        let range_id = match range {
            Some(id) => u32::try_from(id.0).map_err(|_| "stop-site range_id overflow")?,
            None => NO_RANGE_ID,
        };
        Ok(Self {
            op_line: u32::try_from(op.line).map_err(|_| "stop-site op_line overflow")?,
            op_col: u32::try_from(op.column).map_err(|_| "stop-site op_col overflow")?,
            expr_line: u32::try_from(expr.line).map_err(|_| "stop-site expr_line overflow")?,
            expr_col: u32::try_from(expr.column).map_err(|_| "stop-site expr_col overflow")?,
            has_expr: 1,
            range_id,
        })
    }
}

// One row of the generated static rodata call-site table indexed by entries
// in BowfinExecCtx::trace_call_sites.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct BowfinCallSiteV2 {
    pub(in crate::execution) callee_function_id: u32,
    pub(in crate::execution) call_line: u32,
    pub(in crate::execution) call_col: u32,
}

impl BowfinCallSiteV2 {
    pub(in crate::execution) fn new(
        callee: FunctionId,
        call_span: Span,
    ) -> Result<Self, &'static str> {
        Ok(Self {
            callee_function_id: u32::try_from(callee.0)
                .map_err(|_| "call-site function_id overflow")?,
            call_line: u32::try_from(call_span.line).map_err(|_| "call-site line overflow")?,
            call_col: u32::try_from(call_span.column).map_err(|_| "call-site col overflow")?,
        })
    }
}

// One row of the generated static rodata Result descriptor table consumed by
// bowfin_rt_v2_render_ok to format arbitrarily nested Ok(...) and Error(...)
// root values without dynamic allocation or C17 unions. Also records
// BOWFIN_RET_KIND_RESOURCE payloads for internal Result layouts while rejecting
// live Resource rendering at root egress.
#[cfg_attr(not(test), allow(dead_code))]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct BowfinResultMetaV2 {
    pub(in crate::execution) result_id: u32,
    pub(in crate::execution) byte_size: u32,
    pub(in crate::execution) ok_kind: u32,
    pub(in crate::execution) ok_type_id: u32,
    pub(in crate::execution) ok_offset: u32,
    pub(in crate::execution) err_kind: u32,
    pub(in crate::execution) err_type_id: u32,
    pub(in crate::execution) err_offset: u32,
}

// One row of the generated static rodata trusted-invocation descriptor table
// indexed by approved Invocation::ordinal. Records the enclosing FunctionId,
// exact BowfinTrustedOpBindingV2 code, produced ResultTypeId, and stop-site IDs
// for call dispatch and consuming completion release/delivery phases.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct BowfinTrustedInvocationMetaV2 {
    pub(in crate::execution) ordinal: u32,
    pub(in crate::execution) function_id: u32,
    pub(in crate::execution) op_binding: u32,
    pub(in crate::execution) result_id: u32,
    pub(in crate::execution) call_stop_site_id: u32,
    pub(in crate::execution) cleanup_stop_site_id: u32,
    pub(in crate::execution) deliver_stop_site_id: u32,
    pub(in crate::execution) reserved_pad: u32,
}

// Split a signed 128-bit mathematical trap witness into (lo, hi) 64-bit
// scalars without putting a 16-byte-aligned 128-bit integer field in BowfinExecCtx.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::execution) const fn split_trap_value(computed: i128) -> (u64, i64) {
    let bits = computed as u128;
    let lo = bits as u64;
    let hi = (bits >> 64) as u64 as i64;
    (lo, hi)
}

// Reconstruct the signed 128-bit mathematical trap witness from (lo, hi).
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::execution) const fn reconstruct_trap_value(lo: u64, hi: i64) -> i128 {
    let bits = (lo as u128) | (((hi as u64) as u128) << 64);
    bits as i128
}

// Custody-capable Stage N2 execution context passed as the first pointer to
// every generated bowfin_fn_N (352 bytes on 64-bit targets, 344 bytes on
// 32-bit AAPCS targets, 8-byte aligned on all targets).
//
// Resource-free modules (has_trusted_profile == 0) keep all five Stage N2B-2
// tail fields zeroed/null throughout execution. Modules compiled with an
// approved trusted profile bind custody_table and host_ops before root entry,
// maintain an intrusive stack-allocated cleanup_frame_head chain during active
// resource frames, record terminal non-Ok stops in terminal_state_tag without
// releasing retained live resources, and encode stop subkinds in stop_subkind.
#[cfg_attr(not(test), allow(dead_code))]
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug)]
pub(in crate::execution) struct BowfinExecCtx {
    // Active accounting, trap witness, and call-trace fields (offsets 0..320).
    pub(in crate::execution) fuel_remaining: u64,
    pub(in crate::execution) fuel_spent: u64,
    pub(in crate::execution) call_depth: u32,
    pub(in crate::execution) call_depth_limit: u32,
    pub(in crate::execution) expr_depth_limit: u32,
    pub(in crate::execution) stop_site_id: u32,
    pub(in crate::execution) trap_value_lo: u64,
    pub(in crate::execution) trap_value_hi: i64,
    pub(in crate::execution) trace_limit: u32,
    pub(in crate::execution) trace_len: u32,
    pub(in crate::execution) trace_truncated: u8,
    pub(in crate::execution) trace_pad: [u8; 3],
    pub(in crate::execution) trace_align_pad: u32,
    pub(in crate::execution) trace_call_sites: [u32; TRACE_CALL_SITES_CAPACITY],

    // Stage N2B-2 native custody and stop-subkind tail (offsets 320..352 on
    // 64-bit targets; offsets 320..340 plus 4 bytes trailing align-8 padding
    // to 344 bytes on 32-bit AAPCS targets).
    pub(in crate::execution) cleanup_frame_head: *mut c_void,
    pub(in crate::execution) custody_table: *mut c_void,
    pub(in crate::execution) host_ops: *mut c_void,
    pub(in crate::execution) terminal_state_tag: u32,
    pub(in crate::execution) stop_subkind: u32,
}

#[cfg_attr(not(test), allow(dead_code))]
impl BowfinExecCtx {
    pub(in crate::execution) const fn zeroed() -> Self {
        Self {
            fuel_remaining: 0,
            fuel_spent: 0,
            call_depth: 0,
            call_depth_limit: 0,
            expr_depth_limit: 0,
            stop_site_id: NO_SITE_ID,
            trap_value_lo: 0,
            trap_value_hi: 0,
            trace_limit: 0,
            trace_len: 0,
            trace_truncated: 0,
            trace_pad: [0; 3],
            trace_align_pad: 0,
            trace_call_sites: [NO_SITE_ID; TRACE_CALL_SITES_CAPACITY],
            cleanup_frame_head: std::ptr::null_mut(),
            custody_table: std::ptr::null_mut(),
            host_ops: std::ptr::null_mut(),
            terminal_state_tag: 0,
            stop_subkind: 0,
        }
    }

    // Initialize an execution context from validated ExecutionLimits, keeping
    // all Stage N2B-2 custody fields explicitly zeroed and null until bound to
    // a trusted custody session.
    pub(in crate::execution) fn for_limits(limits: ExecutionLimits) -> Result<Self, &'static str> {
        limits
            .validate()
            .map_err(|_| "unvalidated ExecutionLimits")?;
        if limits.trace_depth > TRACE_CALL_SITES_CAPACITY {
            return Err("trace_depth exceeds TRACE_CALL_SITES_CAPACITY");
        }
        let call_depth_limit =
            u32::try_from(limits.call_depth).map_err(|_| "call_depth_limit u32 overflow")?;
        let expr_depth_limit =
            u32::try_from(limits.expression_depth).map_err(|_| "expr_depth_limit u32 overflow")?;
        let trace_limit =
            u32::try_from(limits.trace_depth).map_err(|_| "trace_limit u32 overflow")?;
        Ok(Self {
            fuel_remaining: limits.steps,
            call_depth_limit,
            expr_depth_limit,
            trace_limit,
            ..Self::zeroed()
        })
    }

    pub(in crate::execution) fn n2b_slots_are_zeroed(&self) -> bool {
        self.cleanup_frame_head.is_null()
            && self.custody_table.is_null()
            && self.host_ops.is_null()
            && self.terminal_state_tag == 0
            && self.stop_subkind == 0
    }
}

// Compile-time layout invariants for BowfinAbiV2 v4.
const _: [(); 4] = [(); BOWFIN_ABI_V2_VERSION as usize];
const _: () = {
    assert!(size_of::<BowfinStatus>() == 4);
    assert!(align_of::<BowfinStatus>() == 4);
    assert!(size_of::<BowfinResourceHandleV2>() == 8);
    assert!(align_of::<BowfinResourceHandleV2>() == 8);
    assert!(size_of::<BowfinSensorSlotV2>() == 16);
    assert!(align_of::<BowfinSensorSlotV2>() == 8);
    assert!(size_of::<BowfinAuditEventV2>() == 16);
    assert!(align_of::<BowfinAuditEventV2>() == 8);
    assert!(size_of::<BowfinRuntimeHandshakeV2>() == 32);
    assert!(align_of::<BowfinRuntimeHandshakeV2>() == 4);
    assert!(align_of::<BowfinCustodySessionV2>() == 8);
    assert!(offset_of!(BowfinCustodySessionV2, protected_finish_tag) == 24);
    assert!(offset_of!(BowfinCustodySessionV2, pending_finish_phase) == 25);
    assert!(offset_of!(BowfinCustodySessionV2, protected_finish_present) == 26);
    assert!(offset_of!(BowfinCustodySessionV2, pending_finish_prefix_units) == 27);
    assert!(offset_of!(BowfinCustodySessionV2, pending_finish_ordinal) == 28);
    assert!(offset_of!(BowfinCustodySessionV2, protected_finish_val) == 32);
    assert!(offset_of!(BowfinCustodySessionV2, current_cleanup_handle) == 56);
    assert!(offset_of!(BowfinCustodySessionV2, pending_finish_handle) == 64);
    assert!(offset_of!(BowfinCustodySessionV2, pending_open_handle) == 72);
    assert!(offset_of!(BowfinCustodySessionV2, audit_len) == 88);
    assert!(offset_of!(BowfinCustodySessionV2, slots) == 96);
    assert!(offset_of!(BowfinCustodySessionV2, audit_events) == 16_480);
    assert!(size_of::<BowfinCustodySessionV2>() == 82_016);
    assert!(size_of::<BowfinStopSiteV2>() == 24);
    assert!(align_of::<BowfinStopSiteV2>() == 4);
    assert!(size_of::<BowfinCallSiteV2>() == 12);
    assert!(align_of::<BowfinCallSiteV2>() == 4);
    assert!(size_of::<BowfinResultMetaV2>() == 32);
    assert!(align_of::<BowfinResultMetaV2>() == 4);
    assert!(size_of::<BowfinTrustedInvocationMetaV2>() == 32);
    assert!(align_of::<BowfinTrustedInvocationMetaV2>() == 4);

    assert!(align_of::<BowfinExecCtx>() == 8);
    assert!(offset_of!(BowfinExecCtx, fuel_remaining) == 0);
    assert!(offset_of!(BowfinExecCtx, fuel_spent) == 8);
    assert!(offset_of!(BowfinExecCtx, call_depth) == 16);
    assert!(offset_of!(BowfinExecCtx, call_depth_limit) == 20);
    assert!(offset_of!(BowfinExecCtx, expr_depth_limit) == 24);
    assert!(offset_of!(BowfinExecCtx, stop_site_id) == 28);
    assert!(offset_of!(BowfinExecCtx, trap_value_lo) == 32);
    assert!(offset_of!(BowfinExecCtx, trap_value_hi) == 40);
    assert!(offset_of!(BowfinExecCtx, trace_limit) == 48);
    assert!(offset_of!(BowfinExecCtx, trace_len) == 52);
    assert!(offset_of!(BowfinExecCtx, trace_truncated) == 56);
    assert!(offset_of!(BowfinExecCtx, trace_pad) == 57);
    assert!(offset_of!(BowfinExecCtx, trace_align_pad) == 60);
    assert!(offset_of!(BowfinExecCtx, trace_call_sites) == 64);
    assert!(offset_of!(BowfinExecCtx, cleanup_frame_head) == 320);
};

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(offset_of!(BowfinExecCtx, custody_table) == 328);
    assert!(offset_of!(BowfinExecCtx, host_ops) == 336);
    assert!(offset_of!(BowfinExecCtx, terminal_state_tag) == 344);
    assert!(offset_of!(BowfinExecCtx, stop_subkind) == 348);
    assert!(size_of::<BowfinExecCtx>() == 352);

    assert!(size_of::<BowfinCleanupFrameV2>() == 16);
    assert!(align_of::<BowfinCleanupFrameV2>() == 8);
    assert!(size_of::<BowfinHostOpsV2>() == 40);
    assert!(size_of::<BowfinRangeMetaV2>() == 32);
    assert!(offset_of!(BowfinRangeMetaV2, min_val) == 16);
    assert!(size_of::<BowfinFieldMetaV2>() == 24);
    assert!(size_of::<BowfinRecordMetaV2>() == 32);
    assert!(size_of::<BowfinFunctionMetaV2>() == 16);
    assert!(offset_of!(BowfinModuleMetaV2, root_thunk) == 80);
    assert!(size_of::<BowfinModuleMetaV2>() == 144);
};

// Compile-time 32-bit AAPCS layout and field-offset invariants matching the
// INTPTR_MAX == INT32_MAX static assertions in bowfin_rt_v2.h. On 32-bit ARM
// EABI, pointers are 4 bytes (align 4) while i64/u64 retain 8-byte alignment,
// placing 4 bytes of padding after BowfinRangeMetaV2::name (min_val @ 16) and
// 4 bytes of trailing padding at the end of BowfinExecCtx (340 -> 344 bytes).
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(offset_of!(BowfinExecCtx, custody_table) == 324);
    assert!(offset_of!(BowfinExecCtx, host_ops) == 328);
    assert!(offset_of!(BowfinExecCtx, terminal_state_tag) == 332);
    assert!(offset_of!(BowfinExecCtx, stop_subkind) == 336);
    assert!(size_of::<BowfinExecCtx>() == 344);

    assert!(size_of::<BowfinCleanupFrameV2>() == 12);
    assert!(align_of::<BowfinCleanupFrameV2>() == 4);
    assert!(size_of::<BowfinHostOpsV2>() == 20);
    assert!(size_of::<BowfinRangeMetaV2>() == 32);
    assert!(offset_of!(BowfinRangeMetaV2, min_val) == 16);
    assert!(size_of::<BowfinFieldMetaV2>() == 20);
    assert!(size_of::<BowfinRecordMetaV2>() == 24);
    assert!(size_of::<BowfinFunctionMetaV2>() == 12);
    assert!(offset_of!(BowfinModuleMetaV2, root_thunk) == 80);
    assert!(size_of::<BowfinModuleMetaV2>() == 112);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn for_limits_validates_execution_limits_and_rejects_oversized_trace_depth() {
        let ok_default =
            BowfinExecCtx::for_limits(ExecutionLimits::default()).expect("default limits valid");
        assert_eq!(
            ok_default.trace_limit,
            ExecutionLimits::default().trace_depth as u32
        );
        assert!(ok_default.n2b_slots_are_zeroed());

        let ok_max = BowfinExecCtx::for_limits(ExecutionLimits::MAX).expect("MAX limits valid");
        assert_eq!(ok_max.trace_limit, TRACE_CALL_SITES_CAPACITY as u32);
        assert!(ok_max.n2b_slots_are_zeroed());

        let zero_steps = ExecutionLimits {
            steps: 0,
            ..ExecutionLimits::default()
        };
        assert_eq!(
            BowfinExecCtx::for_limits(zero_steps).unwrap_err(),
            "unvalidated ExecutionLimits"
        );

        let excessive_steps = ExecutionLimits {
            steps: ExecutionLimits::MAX.steps + 1,
            ..ExecutionLimits::default()
        };
        assert_eq!(
            BowfinExecCtx::for_limits(excessive_steps).unwrap_err(),
            "unvalidated ExecutionLimits"
        );

        let zero_call_depth = ExecutionLimits {
            call_depth: 0,
            ..ExecutionLimits::default()
        };
        assert_eq!(
            BowfinExecCtx::for_limits(zero_call_depth).unwrap_err(),
            "unvalidated ExecutionLimits"
        );

        let zero_trace_depth = ExecutionLimits {
            trace_depth: 0,
            ..ExecutionLimits::default()
        };
        assert_eq!(
            BowfinExecCtx::for_limits(zero_trace_depth).unwrap_err(),
            "unvalidated ExecutionLimits"
        );

        let oversized_trace_depth = ExecutionLimits {
            trace_depth: TRACE_CALL_SITES_CAPACITY + 1,
            ..ExecutionLimits::default()
        };
        assert!(BowfinExecCtx::for_limits(oversized_trace_depth).is_err());
    }

    // Verify BowfinAbiV2 x86_64 layout computation (identical across SysV LP64
    // and Win64 LLP64 fixed-width types) across pure-Bool, mixed Bool/Range,
    // multi-field Record, Resource-bearing Result, nested Result, and 4096-byte
    // ceiling overflow cases.
    #[test]
    fn result_abi_layout_matches_sysv_amd64_alignment_and_enforces_4096_byte_ceiling() {
        assert_eq!(result_type_symbol(ResultTypeId(3)), "BowfinRes_3");

        // Result<Bool, Bool>: { u8 tag @ 0, u8 ok @ 1, u8 err @ 2 } -> size 3, align 1.
        assert_eq!(compute_result_abi_layout(1, 1, 1, 1), Some((3, 1, 1, 2)));

        // Result<Bool, Range>: { u8 tag @ 0, u8 ok @ 1, [6B pad], i64 err @ 8 } -> size 16, align 8.
        assert_eq!(compute_result_abi_layout(1, 1, 8, 8), Some((16, 8, 1, 8)));

        // Result<Range, Bool>: { u8 tag @ 0, [7B pad], i64 ok @ 8, u8 err @ 16, [7B pad] } -> size 24, align 8.
        assert_eq!(compute_result_abi_layout(8, 8, 1, 1), Some((24, 8, 8, 16)));

        // Result<Sensor(8B), SensorError(8B)>: { u8 tag @ 0, [7B pad], u64 ok @ 8, i64 err @ 16 } -> size 24, align 8.
        assert_eq!(compute_result_abi_layout(8, 8, 8, 8), Some((24, 8, 8, 16)));

        // Result<Record(16B), Range(8B)>: { u8 tag @ 0, [7B pad], 16B ok @ 8, 8B err @ 24 } -> size 32, align 8.
        assert_eq!(compute_result_abi_layout(16, 8, 8, 8), Some((32, 8, 8, 24)));

        // Exact 4096-byte ceiling succeeds (8 + 2040 + 2048 = 4096), while 4104 fails closed.
        assert_eq!(
            compute_result_abi_layout(2040, 8, 2048, 8),
            Some((MAX_ROOT_RET_BYTES, 8, 8, 2048))
        );
        assert_eq!(compute_result_abi_layout(2048, 8, 2048, 8), None);
        assert_eq!(compute_result_abi_layout(0, 8, 8, 8), None);
        assert_eq!(compute_result_abi_layout(8, 4, 8, 8), None);
    }

    // Verify BowfinAbiV2 v4 handle packing, grant bitmask encoding, and
    // deterministic sensor-demo scenario and binding ordinals.
    #[test]
    fn abi_v4_handle_grants_scenario_and_binding_encodings_round_trip() {
        assert_eq!(BOWFIN_ABI_V2_VERSION, 4);
        assert_eq!(super::STOP_SUBKIND_NONE, 0);
        assert_eq!(super::STOP_SUBKIND_LIVE_SENSOR_COUNT, 1);
        assert_eq!(super::STOP_SUBKIND_HOST_RELEASE_FAILURE, 2);
        assert_eq!(super::STOP_SUBKIND_HOST_BOUNDARY_FAILURE, 3);

        let handle = BowfinResourceHandleV2::from_parts(7, 3);
        assert_ne!(handle, BowfinResourceHandleV2::NULL);
        assert_eq!(handle.slot(), 7);
        assert_eq!(handle.generation(), 3);
        assert_eq!(handle.raw(), 7u64 | (3u64 << 32));

        assert_eq!(encode_grants_mask(Grants::NONE), 0);
        assert_eq!(
            encode_grants_mask(Grants::ALL),
            GRANT_BIT_OPEN | GRANT_BIT_READ | GRANT_BIT_RELEASE | GRANT_BIT_FINISH
        );
        assert_eq!(
            encode_grants_mask(Grants {
                open: true,
                read: false,
                release: true,
                finish: false,
            }),
            GRANT_BIT_OPEN | GRANT_BIT_RELEASE
        );

        let scenarios = [
            (Scenario::Sample, 0),
            (Scenario::NoSensor, 1),
            (Scenario::OpenIoFailure, 2),
            (Scenario::NoSample, 3),
            (Scenario::ReadIoFailure, 4),
            (Scenario::FinishIoFailure, 5),
            (Scenario::FinishPartialIoFailure, 6),
            (Scenario::Warning, 7),
            (Scenario::Critical, 8),
        ];
        for (sc, expected) in scenarios {
            assert_eq!(encode_sensor_scenario(sc), expected);
        }

        assert_eq!(encode_trusted_binding(Binding::SensorOpenV1), 0);
        assert_eq!(encode_trusted_binding(Binding::SensorReadV1), 1);
        assert_eq!(encode_trusted_binding(Binding::SensorFinishV1), 2);
        assert_eq!(encode_trusted_binding(Binding::SensorReleaseV1), 3);
    }

    // Verify closed NativeTarget, ObjectFormat, and TargetEnvironment descriptor
    // properties across Target #1 (Linux x86_64), Target #2 (Win64 PE-COFF), and
    // Target #3 (ARM Cortex-M4F freestanding ELF), including pointer width and
    // alignment, fail-closed triple parsing, and hosted-only host resolution.
    #[test]
    fn native_target_and_object_format_descriptors_and_host_resolution() {
        let linux = super::NativeTarget::X86_64UnknownLinuxGnu;
        let win64 = super::NativeTarget::X86_64PcWindowsGnu;
        let cm4f = super::NativeTarget::Thumbv7emNoneEabihf;
        assert_eq!(super::NativeTarget::ALL, [linux, win64, cm4f]);

        assert_eq!(linux.triple(), "x86_64-unknown-linux-gnu");
        assert_eq!(
            linux.llvm_datalayout(),
            "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
        );
        assert_eq!(linux.object_format(), super::ObjectFormat::Elf);
        assert_eq!(linux.environment(), super::TargetEnvironment::HostedOs);
        assert_eq!(linux.pointer_byte_size(), 8);
        assert_eq!(linux.pointer_align(), 8);
        assert_eq!(linux.executable_suffix(), "");
        assert_eq!(linux.shared_library_prefix(), "lib");
        assert_eq!(linux.shared_library_suffix(), ".so");

        assert_eq!(win64.triple(), "x86_64-pc-windows-gnu");
        assert_eq!(
            win64.llvm_datalayout(),
            "e-m:w-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
        );
        assert_eq!(win64.object_format(), super::ObjectFormat::PeCoff);
        assert_eq!(win64.environment(), super::TargetEnvironment::HostedOs);
        assert_eq!(win64.pointer_byte_size(), 8);
        assert_eq!(win64.pointer_align(), 8);
        assert_eq!(win64.executable_suffix(), ".exe");
        assert_eq!(win64.shared_library_prefix(), "");
        assert_eq!(win64.shared_library_suffix(), ".dll");

        assert_eq!(cm4f.triple(), "thumbv7em-none-eabihf");
        assert_eq!(
            cm4f.llvm_datalayout(),
            "e-m:e-p:32:32-Fi8-i64:64-v128:64:128-a:0:32-n32-S64"
        );
        assert_eq!(cm4f.object_format(), super::ObjectFormat::Elf);
        assert_eq!(cm4f.environment(), super::TargetEnvironment::Freestanding);
        assert_eq!(cm4f.pointer_byte_size(), 4);
        assert_eq!(cm4f.pointer_align(), 4);
        assert_eq!(cm4f.executable_suffix(), ".elf");
        assert_eq!(cm4f.shared_library_prefix(), "");
        assert_eq!(cm4f.shared_library_suffix(), "");

        // Confirm every datalayout field outside the mangling token (m:e vs m:w)
        // is character-for-character identical across both x86_64 targets.
        assert_eq!(
            linux.llvm_datalayout().replacen("m:e", "m:w", 1),
            win64.llvm_datalayout()
        );

        assert_eq!(
            super::NativeTarget::from_triple("x86_64-unknown-linux-gnu"),
            Some(linux)
        );
        assert_eq!(
            super::NativeTarget::from_triple("x86_64-pc-windows-gnu"),
            Some(win64)
        );
        assert_eq!(
            super::NativeTarget::from_triple("thumbv7em-none-eabihf"),
            Some(cm4f)
        );
        for unsupported in [
            "",
            "x86_64-pc-windows-msvc",
            "x86_64-w64-mingw32",
            "x86_64-pc-linux-gnu",
            "i686-pc-windows-gnu",
            "aarch64-unknown-linux-gnu",
            "thumbv7em-none-eabi",
            "thumbv6m-none-eabi",
            "arm-none-eabihf",
        ] {
            assert_eq!(super::NativeTarget::from_triple(unsupported), None);
        }

        // Verify arch and OS host mapping treats 64-bit Windows hosts identically
        // regardless of whether bowfin.exe itself was compiled by MSVC or MinGW,
        // and never maps freestanding ARM triples as a compiler host.
        assert_eq!(
            super::NativeTarget::resolve_host_target("x86_64", "linux"),
            Some(linux)
        );
        assert_eq!(
            super::NativeTarget::resolve_host_target("x86_64", "windows"),
            Some(win64)
        );
        assert_eq!(
            super::NativeTarget::resolve_host_target("arm", "none"),
            None
        );
        assert_eq!(
            super::NativeTarget::resolve_host_target("aarch64", "linux"),
            None
        );
        assert_eq!(
            super::NativeTarget::resolve_host_target("x86", "windows"),
            None
        );
        assert_eq!(
            super::NativeTarget::resolve_host_target("aarch64", "macos"),
            None
        );
        assert_eq!(
            super::NativeTarget::host(),
            super::NativeTarget::resolve_host_target(std::env::consts::ARCH, std::env::consts::OS,)
        );
    }
}
