//! Frozen Stage N2.0 private native ABI (`BowfinAbiV2`).
//!
//! Every compiled Bowfin function in Direct LLVM (`-O0`) and Restricted C17
//! (`-O0`) uses the uniform three-pointer entry signature:
//!
//! ```c
//! BowfinStatus bowfin_fn_<id>(
//!     BowfinExecCtx *ctx,
//!     const BowfinArgs_<id> *args,   // NULL for 0-arg functions
//!     BowfinRet_<id> *out_ret        // NULL for ReturnNoValue; write-on-OK only
//! );
//! ```
//!
//! Recoverable Stage N2B `Result::Error` values travel through `*out_ret` with
//! `BowfinStatus::Ok`. Non-`Ok` status codes denote unrecoverable traps,
//! configured execution-limit stops, host failures, or internal integrity stops.

use std::ffi::c_void;
use std::mem::{align_of, offset_of, size_of};

use crate::execution::ExecutionLimits;
use crate::hir::{FunctionId, RangeTypeId};
use crate::lexer::Span;

pub(in crate::execution) const BOWFIN_ABI_V2_VERSION: u32 = 2;
pub(in crate::execution) const TARGET_TRIPLE_X86_64_LINUX_GNU: &str = "x86_64-unknown-linux-gnu";
pub(in crate::execution) const LLVM_DATALAYOUT_X86_64_LINUX_GNU: &str =
    "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128";

/// Maximum call-trace frames retained in `BowfinExecCtx`, matching
/// `ExecutionLimits::MAX.trace_depth`.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::execution) const TRACE_CALL_SITES_CAPACITY: usize = 64;

/// Sentinel stored in `BowfinExecCtx::stop_site_id` before a trap or limit stop.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::execution) const NO_SITE_ID: u32 = u32::MAX;

/// Sentinel stored in `BowfinStopSiteV2::range_id` for non-range-trap sites.
pub(in crate::execution) const NO_RANGE_ID: u32 = u32::MAX;

pub(in crate::execution) fn function_symbol(id: FunctionId) -> String {
    format!("bowfin_fn_{}", id.0)
}

pub(in crate::execution) fn args_type_symbol(id: FunctionId) -> String {
    format!("BowfinArgs_{}", id.0)
}

pub(in crate::execution) fn ret_type_symbol(id: FunctionId) -> String {
    format!("BowfinRet_{}", id.0)
}

/// Fixed 32-bit status tag returned by every generated `bowfin_fn_<id>` entry.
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

/// Stage N2.0 pinned representation for Stage N2B linear `Resource` values:
/// an opaque 64-bit custody-table handle (`slot_index` in low 32 bits,
/// `generation` in high 32 bits). Passing opaque handles keeps
/// `const BowfinArgs_<id> *` invariant across Stage N2A and Stage N2B.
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

/// One row of the generated static `rodata` stop-site table indexed by
/// `BowfinExecCtx::stop_site_id`. Captures the enclosing statement/terminator
/// span, optional failing subexpression span, and optional `RangeTypeId`.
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

/// One row of the generated static `rodata` call-site table indexed by entries
/// in `BowfinExecCtx::trace_call_sites`.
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

/// Split a signed 128-bit mathematical trap witness into `(lo, hi)` 64-bit
/// scalars without putting a 16-byte-aligned `__int128` field in `BowfinExecCtx`.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::execution) const fn split_trap_value(computed: i128) -> (u64, i64) {
    let bits = computed as u128;
    let lo = bits as u64;
    let hi = (bits >> 64) as u64 as i64;
    (lo, hi)
}

/// Reconstruct the signed 128-bit mathematical trap witness from `(lo, hi)`.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::execution) const fn reconstruct_trap_value(lo: u64, hi: i64) -> i128 {
    let bits = (lo as u128) | (((hi as u64) as u128) << 64);
    bits as i128
}

/// Custody-ready Stage N2.0 execution context passed as the first pointer to
/// every generated `bowfin_fn_<id>`.
///
/// Alignment is pinned to 8 bytes across both 32-bit and 64-bit targets by
/// avoiding raw 128-bit fields and making every internal alignment boundary
/// explicit.
#[cfg_attr(not(test), allow(dead_code))]
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug)]
pub(in crate::execution) struct BowfinExecCtx {
    // --- Active Stage N2A accounting, trap, and call-trace fields ---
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

    // --- Zeroed/inert Stage N2B custody slots (activated in Stage N2B) ---
    pub(in crate::execution) cleanup_frame_head: *mut c_void,
    pub(in crate::execution) custody_table: *mut c_void,
    pub(in crate::execution) host_ops: *mut c_void,
    pub(in crate::execution) terminal_state_tag: u32,
    pub(in crate::execution) reserved_flags: u32,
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
            reserved_flags: 0,
        }
    }

    /// Initialize an execution context from validated `ExecutionLimits`,
    /// keeping all Stage N2B custody fields explicitly zeroed/null.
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
            && self.reserved_flags == 0
    }
}

// Compile-time layout invariants for BowfinAbiV2.
const _: () = {
    assert!(size_of::<BowfinStatus>() == 4);
    assert!(align_of::<BowfinStatus>() == 4);
    assert!(size_of::<BowfinResourceHandleV2>() == 8);
    assert!(align_of::<BowfinResourceHandleV2>() == 8);
    assert!(size_of::<BowfinStopSiteV2>() == 24);
    assert!(align_of::<BowfinStopSiteV2>() == 4);
    assert!(size_of::<BowfinCallSiteV2>() == 12);
    assert!(align_of::<BowfinCallSiteV2>() == 4);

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
    assert!(offset_of!(BowfinExecCtx, reserved_flags) == 348);
    assert!(size_of::<BowfinExecCtx>() == 352);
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
}
