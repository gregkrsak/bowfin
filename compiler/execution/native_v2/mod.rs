//! BED-038 Stage N2B-2a production native lowering and codegen (native_v2).
//!
//! - [abi]: Frozen Stage N2B-2a BowfinAbiV2 (v4) status codes, 352-byte
//!   custody-active BowfinExecCtx, static stop, call-site, Result layout, and
//!   trusted invocation descriptors, and generation-tagged BowfinResourceHandleV2.
//! - [admit]: Transitive fail-closed Stage N2B-2a MIR admission over approved
//!   [CheckedExecutable] closures (admitting explicit effects, sensor-demo
//!   linear Sensor custody, TrustedCall, Result, match, or-return propagation,
//!   BindResult, and resource-free ReplaceOwned).
//! - [plan]: Concrete ANF [NativePlanV2] lowering with explicit written
//!   evaluation order, short-circuit diamonds, tagged Result scrutinee slots,
//!   temporary-region counters, LIFO lexical Sensor cleanup scopes, return
//!   resource staging, and fuel/depth/range-trap sites.
//! - [validate]: Two-pass SSA-dominance/type-soundness and 1-to-1 MIR cursor
//!   correspondence validator minting [ValidatedNativePlanV2].
//! - [emit_llvm]: Program-specific Direct LLVM IR (-O0) emitter over
//!   [ValidatedNativePlanV2] across closed NativeTarget x86_64 descriptors
//!   (ELF .note.GNU-stack gating, recursive scalar aggregate transfers, zero
//!   raw libc symbols).
//! - [emit_c]: Program-specific Restricted C17 (-O0) emitter over
//!   [ValidatedNativePlanV2] (authentic gcc, explicit two-payload Result
//!   structs without unions, zero raw libc symbols).
//!
//! Stage N1 (compiler/execution/native/) remains untouched alongside this
//! module tree as an immutable regression witness.

pub(in crate::execution) mod abi;
pub(in crate::execution) mod admit;
pub(in crate::execution) mod custody_view;
pub(in crate::execution) mod driver;
pub(in crate::execution) mod elf_arm_audit;
pub(in crate::execution) mod emit_c;
pub(in crate::execution) mod emit_llvm;
pub(in crate::execution) mod firmware;
pub(in crate::execution) mod pe_audit;
pub(in crate::execution) mod plan;
pub(in crate::execution) mod session;
pub(in crate::execution) mod validate;

use std::fmt;

use crate::execution::{CheckedExecutable, ExecutionError};
use crate::hir::FunctionId;

use self::abi::NativeTarget;
use self::admit::{admit_entry, AdmittedProgramV2, NativeAdmitError};
use self::emit_c::{emit_c17, CEmitErrorV2};
use self::emit_llvm::{emit_llvm_ir, LlvmEmitErrorV2};
use self::plan::{lower_plan_for_target, NativePlanV2};
use self::validate::{validate_plan, PlanValidationError, ValidatedNativePlanV2};

/// Embedded bowfin_rt_v2.h freestanding ABI header staged by the Stage N2B-2a
/// native toolchain driver and 3-way differential verification harness.
pub(in crate::execution) const BOWFIN_RT_V2_H: &str = include_str!("bowfin_rt_v2.h");

/// Embedded bowfin_rt_v2.c lean core runtime adapter staged by the native
/// toolchain driver and 3-way differential verification harness across all targets.
pub(in crate::execution) const BOWFIN_RT_V2_C: &str = include_str!("bowfin_rt_v2.c");

/// Embedded bowfin_rt_v2_sensor_demo.c custody session and sensor-demo host
/// bindings staged ONLY when --profile sensor-demo or shared-object session
/// testing is explicitly selected.
pub(in crate::execution) const BOWFIN_RT_V2_SENSOR_DEMO_C: &str =
    include_str!("bowfin_rt_v2_sensor_demo.c");

/// Embedded freestanding ARM Cortex-M4F linker script (512 KiB Flash at
/// 0x00000000, 192 KiB SRAM at 0x20000000, strict W^X PHDRS).
pub(in crate::execution) const BOWFIN_CM4F_LD: &str = include_str!("bowfin_cm4f.ld");

/// Embedded freestanding ARM Cortex-M4F startup, 16-entry architectural vector
/// table, SCB->CPACR VFPv4-SP-D16 reset enablement, and minimal RTABI helpers.
pub(in crate::execution) const BOWFIN_CM4F_STARTUP_C: &str = include_str!("bowfin_cm4f_startup.c");

/// Embedded test-only Layer-A QEMU ARM Cortex-M4F semihosting entrypoint shim
/// overriding the weak production bowfin_cm4f_entry hook during QEMU CI parity.
pub(in crate::execution) const BOWFIN_CM4F_QEMU_SEMIHOST_C: &str =
    include_str!("bowfin_cm4f_qemu_semihost.c");

#[derive(Debug)]
pub(in crate::execution) enum NativePrepareErrorV2 {
    Admit(NativeAdmitError),
    Lower(ExecutionError),
    Validate(PlanValidationError),
}

impl fmt::Display for NativePrepareErrorV2 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Admit(err) => write!(f, "{err}"),
            Self::Lower(err) => write!(f, "{err}"),
            Self::Validate(err) => write!(f, "{err}"),
        }
    }
}

#[derive(Debug)]
pub(in crate::execution) enum NativeEmitErrorV2 {
    Validate(PlanValidationError),
    Llvm(LlvmEmitErrorV2),
    C17(CEmitErrorV2),
}

impl fmt::Display for NativeEmitErrorV2 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validate(err) => write!(f, "{err}"),
            Self::Llvm(err) => write!(f, "{err}"),
            Self::C17(err) => write!(f, "{err}"),
        }
    }
}

/// Owned bundle pairing an AdmittedProgramV2, its closed NativeTarget, and its
/// lowered NativePlanV2 after passing 1-to-1 MIR validation. Consumed by driver
/// and CLI bowfin build.
pub(in crate::execution) struct PreparedNativeModuleV2<'a> {
    admitted: AdmittedProgramV2<'a>,
    target: NativeTarget,
    plan: NativePlanV2,
}

impl<'a> PreparedNativeModuleV2<'a> {
    pub(in crate::execution) fn admitted(&self) -> &AdmittedProgramV2<'a> {
        &self.admitted
    }

    // Closed NativeTarget stamped into this prepared module's validated plan.
    pub(in crate::execution) const fn target(&self) -> NativeTarget {
        self.target
    }

    pub(in crate::execution) fn validated(
        &self,
    ) -> Result<ValidatedNativePlanV2<'_, 'a>, PlanValidationError> {
        validate_plan(&self.admitted, &self.plan)
    }

    pub(in crate::execution) fn plan(&self) -> &NativePlanV2 {
        &self.plan
    }

    pub(in crate::execution) fn emit_llvm_ir(&self) -> Result<String, NativeEmitErrorV2> {
        let validated = self.validated().map_err(NativeEmitErrorV2::Validate)?;
        emit_llvm_ir(&validated).map_err(NativeEmitErrorV2::Llvm)
    }

    pub(in crate::execution) fn emit_c17(&self) -> Result<String, NativeEmitErrorV2> {
        let validated = self.validated().map_err(NativeEmitErrorV2::Validate)?;
        emit_c17(&validated).map_err(NativeEmitErrorV2::C17)
    }
}

// Prepare an admitted and 1-to-1 MIR-validated native module for the default
// Target #1 x86_64-unknown-linux-gnu descriptor.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::execution) fn prepare_native_module_v2(
    executable: &CheckedExecutable,
    entry: FunctionId,
) -> Result<PreparedNativeModuleV2<'_>, NativePrepareErrorV2> {
    prepare_native_module_v2_for_target(executable, entry, NativeTarget::X86_64UnknownLinuxGnu)
}

// Prepare an admitted and 1-to-1 MIR-validated native module for an explicit
// closed NativeTarget descriptor.
pub(in crate::execution) fn prepare_native_module_v2_for_target(
    executable: &CheckedExecutable,
    entry: FunctionId,
    target: NativeTarget,
) -> Result<PreparedNativeModuleV2<'_>, NativePrepareErrorV2> {
    let admitted = admit_entry(executable, entry).map_err(NativePrepareErrorV2::Admit)?;
    let plan = lower_plan_for_target(&admitted, target).map_err(NativePrepareErrorV2::Lower)?;
    let _ = validate_plan(&admitted, &plan).map_err(NativePrepareErrorV2::Validate)?;
    Ok(PreparedNativeModuleV2 {
        admitted,
        target,
        plan,
    })
}

#[cfg(test)]
pub(in crate::execution) fn prepare_named_native_module_v2<'a>(
    executable: &'a CheckedExecutable,
    entry_name: &str,
) -> Result<PreparedNativeModuleV2<'a>, NativePrepareErrorV2> {
    prepare_named_native_module_v2_for_target(
        executable,
        entry_name,
        NativeTarget::X86_64UnknownLinuxGnu,
    )
}

// Prepare a named root entry for an explicit closed NativeTarget descriptor.
pub(in crate::execution) fn prepare_named_native_module_v2_for_target<'a>(
    executable: &'a CheckedExecutable,
    entry_name: &str,
    target: NativeTarget,
) -> Result<PreparedNativeModuleV2<'a>, NativePrepareErrorV2> {
    let entry = executable
        .entry(entry_name)
        .map_err(|e| NativePrepareErrorV2::Admit(NativeAdmitError::Entry(e)))?;
    prepare_native_module_v2_for_target(executable, entry, target)
}

#[cfg(test)]
mod differential_fuzz_tests;
#[cfg(test)]
mod differential_tests;
#[cfg(test)]
mod stage_n2b2b_tests;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::mem::{align_of, offset_of, size_of};
    use std::path::Path;

    use crate::execution::{
        prepare_execution, prepare_execution_with_profile, AdmissionLimits, ExecutionLimits,
    };
    use crate::hir::{RangeTypeId, ResultTypeId, ValueType};
    use crate::trusted::{Grants, Scenario, Selection};

    use super::abi::{
        args_type_symbol, compute_result_abi_layout, function_symbol, reconstruct_trap_value,
        result_type_symbol, ret_type_symbol, split_trap_value, BowfinCallSiteV2, BowfinExecCtx,
        BowfinResourceHandleV2, BowfinResultMetaV2, BowfinStatus, BowfinStopSiteV2,
        BOWFIN_ABI_V2_VERSION, LLVM_DATALAYOUT_X86_64_LINUX_GNU, MAX_ROOT_RET_BYTES, NO_RANGE_ID,
        NO_SITE_ID, TARGET_TRIPLE_X86_64_LINUX_GNU, TRACE_CALL_SITES_CAPACITY,
    };
    use super::admit::{admit_named_entry, NativeAdmitError, RejectionReason};
    use super::plan::{
        lower_plan, PlanBlockV2, PlanOpV2, PlanTerminatorV2, PlanTypeV2, ResultScrutineeSlotId,
        StopSiteId, TempId, TempRegionCounterId,
    };
    use super::validate::validate_plan;
    use super::{prepare_named_native_module_v2, prepare_native_module_v2};

    const STAGE_N1_FIXTURE: &str = include_str!("../../tests/bed_038_n1_data/computational.bow");

    #[test]
    fn abi_status_codes_and_roundtrip_match_frozen_n2_0_contract() {
        assert_eq!(BOWFIN_ABI_V2_VERSION, 4);
        assert_eq!(MAX_ROOT_RET_BYTES, 4096);
        assert_eq!(size_of::<BowfinResultMetaV2>(), 32);
        assert_eq!(align_of::<BowfinResultMetaV2>(), 4);
        assert_eq!(result_type_symbol(ResultTypeId(5)), "BowfinRes_5");
        assert_eq!(compute_result_abi_layout(1, 1, 8, 8), Some((16, 8, 1, 8)));
        assert_eq!(compute_result_abi_layout(8, 8, 1, 1), Some((24, 8, 8, 16)));
        assert_eq!(compute_result_abi_layout(1, 1, 1, 1), Some((3, 1, 1, 2)));
        assert_eq!(TARGET_TRIPLE_X86_64_LINUX_GNU, "x86_64-unknown-linux-gnu");
        assert!(LLVM_DATALAYOUT_X86_64_LINUX_GNU.ends_with("-S128"));
        assert_eq!(size_of::<BowfinStatus>(), 4);
        assert_eq!(align_of::<BowfinStatus>(), 4);

        let expected = [
            (0, BowfinStatus::Ok),
            (1, BowfinStatus::TrapRange),
            (2, BowfinStatus::TrapArith),
            (3, BowfinStatus::LimitFuel),
            (4, BowfinStatus::LimitCallDepth),
            (5, BowfinStatus::LimitExprDepth),
            (6, BowfinStatus::LimitStorage),
            (7, BowfinStatus::HostFailure),
            (8, BowfinStatus::InternalIntegrity),
        ];
        for (code, status) in expected {
            assert_eq!(status.code(), code);
            assert_eq!(BowfinStatus::from_code(code), Some(status));
        }
        assert_eq!(BowfinStatus::from_code(9), None);
        assert_eq!(BowfinStatus::from_code(u32::MAX), None);
    }

    #[test]
    fn abi_exec_ctx_layout_alignment_offsets_and_zeroed_n2b_slots() {
        assert_eq!(align_of::<BowfinExecCtx>(), 8);
        assert_eq!(offset_of!(BowfinExecCtx, fuel_remaining), 0);
        assert_eq!(offset_of!(BowfinExecCtx, fuel_spent), 8);
        assert_eq!(offset_of!(BowfinExecCtx, call_depth), 16);
        assert_eq!(offset_of!(BowfinExecCtx, call_depth_limit), 20);
        assert_eq!(offset_of!(BowfinExecCtx, expr_depth_limit), 24);
        assert_eq!(offset_of!(BowfinExecCtx, stop_site_id), 28);
        assert_eq!(offset_of!(BowfinExecCtx, trap_value_lo), 32);
        assert_eq!(offset_of!(BowfinExecCtx, trap_value_hi), 40);
        assert_eq!(offset_of!(BowfinExecCtx, trace_limit), 48);
        assert_eq!(offset_of!(BowfinExecCtx, trace_len), 52);
        assert_eq!(offset_of!(BowfinExecCtx, trace_truncated), 56);
        assert_eq!(offset_of!(BowfinExecCtx, trace_pad), 57);
        assert_eq!(offset_of!(BowfinExecCtx, trace_align_pad), 60);
        assert_eq!(offset_of!(BowfinExecCtx, trace_call_sites), 64);
        assert_eq!(offset_of!(BowfinExecCtx, cleanup_frame_head), 320);

        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(offset_of!(BowfinExecCtx, custody_table), 328);
            assert_eq!(offset_of!(BowfinExecCtx, host_ops), 336);
            assert_eq!(offset_of!(BowfinExecCtx, terminal_state_tag), 344);
            assert_eq!(offset_of!(BowfinExecCtx, stop_subkind), 348);
            assert_eq!(size_of::<BowfinExecCtx>(), 352);
        }

        let zeroed = BowfinExecCtx::zeroed();
        assert!(zeroed.n2b_slots_are_zeroed());
        assert_eq!(zeroed.stop_site_id, NO_SITE_ID);
        assert_eq!(zeroed.trace_pad, [0; 3]);
        assert_eq!(zeroed.trace_align_pad, 0);
        assert!(zeroed.trace_call_sites.iter().all(|&id| id == NO_SITE_ID));

        let limits = ExecutionLimits::default();
        let ctx = BowfinExecCtx::for_limits(limits).expect("default ExecutionLimits fit u32");
        assert_eq!(ctx.fuel_remaining, limits.steps);
        assert_eq!(ctx.fuel_spent, 0);
        assert_eq!(ctx.call_depth, 0);
        assert_eq!(ctx.call_depth_limit, limits.call_depth as u32);
        assert_eq!(ctx.expr_depth_limit, limits.expression_depth as u32);
        assert_eq!(ctx.trace_limit, limits.trace_depth as u32);
        assert_eq!(ctx.trace_len, 0);
        assert_eq!(ctx.trace_truncated, 0);
        assert_eq!(ctx.stop_site_id, NO_SITE_ID);
        assert!(ctx.n2b_slots_are_zeroed());
        assert_eq!(ctx.trace_call_sites.len(), TRACE_CALL_SITES_CAPACITY);
    }

    #[test]
    fn abi_resource_handle_and_site_descriptors_match_frozen_contract() {
        assert_eq!(size_of::<BowfinResourceHandleV2>(), 8);
        assert_eq!(align_of::<BowfinResourceHandleV2>(), 8);
        assert_eq!(BowfinResourceHandleV2::NULL.raw(), 0);

        let handle = BowfinResourceHandleV2::from_parts(0x1234_5678, 0x9abc_def0);
        assert_eq!(handle.slot(), 0x1234_5678);
        assert_eq!(handle.generation(), 0x9abc_def0);

        assert_eq!(size_of::<BowfinStopSiteV2>(), 24);
        assert_eq!(align_of::<BowfinStopSiteV2>(), 4);
        assert_eq!(size_of::<BowfinCallSiteV2>(), 12);
        assert_eq!(align_of::<BowfinCallSiteV2>(), 4);

        let fn_id = crate::hir::FunctionId(7);
        assert_eq!(function_symbol(fn_id), "bowfin_fn_7");
        assert_eq!(args_type_symbol(fn_id), "BowfinArgs_7");
        assert_eq!(ret_type_symbol(fn_id), "BowfinRet_7");
    }

    #[test]
    fn abi_split_and_reconstruct_128_bit_trap_witness_extremes() {
        let samples = [
            0_i128,
            1,
            -1,
            1002,
            i128::from(i64::MIN),
            i128::from(i64::MAX),
            i128::from(i64::MIN) - 1, // -9223372036854775809 (Stage N1 wide_trap)
            i128::from(i64::MAX) - i128::from(i64::MIN),
            i128::MIN,
            i128::MAX,
        ];
        for expected in samples {
            let (lo, hi) = split_trap_value(expected);
            assert_eq!(reconstruct_trap_value(lo, hi), expected);
        }
    }

    #[test]
    fn stage_n1_computational_fixture_all_four_roots_admit_lower_and_validate() {
        assert_eq!(STAGE_N1_FIXTURE.len(), 947);
        let executable =
            prepare_execution(STAGE_N1_FIXTURE, AdmissionLimits::default()).expect("N1 fixture");

        let cases = [
            ("compute", 3_usize),
            ("trap", 3),
            ("short", 2),
            ("wide_trap", 2),
        ];
        for (root_name, expected_closure_len) in cases {
            let entry_id = executable.entry(root_name).expect("entry id");
            let by_id = prepare_native_module_v2(&executable, entry_id)
                .unwrap_or_else(|e| panic!("prepare_native_module_v2 {root_name}: {e}"));
            let prepared = prepare_named_native_module_v2(&executable, root_name)
                .unwrap_or_else(|e| panic!("failed on Stage N1 root {root_name}: {e}"));
            assert_eq!(by_id.admitted().entry(), entry_id);
            assert_eq!(by_id.plan(), prepared.plan());
            let validated = prepared.validated().expect("re-validation must pass");
            assert_eq!(
                validated.executable().program.functions().len(),
                executable.program.functions().len()
            );
            let plan = validated.plan();
            assert_eq!(plan.functions.len(), expected_closure_len);
            assert_eq!(plan.functions[0].name, root_name);

            if root_name == "compute" {
                // seed() constructs State { left: 64, x: 10 } while State declares { x, left }.
                let seed_fn = plan
                    .functions
                    .iter()
                    .find(|f| f.name == "seed")
                    .expect("seed in compute closure");
                let ops = &seed_fn.blocks[0].ops;
                let const_vals: Vec<i64> = ops
                    .iter()
                    .filter_map(|op| match op {
                        PlanOpV2::CheckedRangeConst { value, .. } => Some(*value),
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    const_vals,
                    vec![64, 10],
                    "written initializer order must evaluate left: 64 before x: 10"
                );
                let construct = ops
                    .iter()
                    .find_map(|op| match op {
                        PlanOpV2::ConstructRecord {
                            fields_in_decl_order,
                            ..
                        } => Some(fields_in_decl_order),
                        _ => None,
                    })
                    .expect("ConstructRecord in seed");
                assert_eq!(construct.len(), 2);
                // Declaration order puts x (second evaluated temp) before left (first evaluated temp).
                assert!(construct[0].1 .0 > construct[1].1 .0);
            }

            if root_name == "short" {
                // short() lowers false && (step(999) == 0) into a 4-block short-circuit diamond
                // whose skipped-RHS arm charges zero fuel.
                let short_fn = &plan.functions[0];
                assert_eq!(short_fn.blocks.len(), 4);
                assert_eq!(short_fn.short_circuit_slots.len(), 1);
                let short_arm = &short_fn.blocks[1];
                assert!(
                    !short_arm
                        .ops
                        .iter()
                        .any(|op| matches!(op, PlanOpV2::ChargeFuel { .. })),
                    "short-circuit skipped arm must charge zero fuel"
                );
            }
        }
    }

    pub(super) const STAGE_N1_FIXTURE_SOURCE: &str = STAGE_N1_FIXTURE;

    // Tuple layout: (filename, direct_zero_arg_roots, driver_exercising_all_ordinary_fns, expected_total_ordinary_fns)
    pub(super) const ELIGIBLE_EXAMPLE_SPECS: &[(&str, &[&str], &str, usize)] = &[
        (
            "borrow_values.bow",
            &[],
            "fn __n2a_driver() -> Ticket { let mut t = Ticket { value: 10 }; let a = inspect(&t); let b = exclusive(&mut t); if a && b { return borrow_values(t); } return borrow_values(t); }",
            4,
        ),
        (
            "conditional_value.bow",
            &[],
            "fn __n2a_driver() -> Ticket { let p = choose_copy(true, false, 10, 20); return choose(true, Ticket { value: p }, Ticket { value: 30 }); }",
            3,
        ),
        (
            "contextual_range_literals.bow",
            &["full"],
            "fn __n2a_driver() -> Battery { let mut p = identity(50); accept(p); let q = revise(&mut p); let b = full(); if q == b.charge { return b; } return b; }",
            5,
        ),
        (
            "copy_field_assignment.bow",
            &[],
            "fn __n2a_driver() -> Battery { return refresh(Battery { charge: 10, voltage: 3700, health: 80 }); }",
            2,
        ),
        (
            "deref_mutation.bow",
            &[],
            "fn __n2a_driver() -> Percent { let mut p = recover(40, 50); let r1 = shared_read(&p); return update(&mut p, r1); }",
            4,
        ),
        (
            "early_return.bow",
            &[],
            "fn __n2a_driver() -> Percent { return choose(true, 25); }",
            2,
        ),
        (
            "early_return_move.bow",
            &[],
            "fn __n2a_driver() -> Ticket { let t = take(Ticket { value: 15 }); return forward(false, t); }",
            3,
        ),
        (
            "explicit_effects.bow",
            &["observe", "sample", "demo"],
            "fn __n2a_driver() -> bool effects clock, io, unsafe { return demo(); }",
            4,
        ),
        (
            "if_control_flow.bow",
            &[],
            "fn __n2a_driver() -> Percent { return update(true, 30, 60); }",
            2,
        ),
        (
            "local_reassignment.bow",
            &[],
            "fn __n2a_driver() -> Percent { let p = next(10); return update(true, p, 20); }",
            3,
        ),
        (
            "move_values.bow",
            &[],
            "fn __n2a_driver() -> bool { let t1 = identity(Ticket { value: 1 }); let t2 = forward(t1); let t3 = through_call(t2); let t4 = direct(t3); let t5 = nested(t4); let p = repeat(10); let b = both(p == 10); return b && ignore(t5); }",
            9,
        ),
        (
            "multiple_field_records.bow",
            &[],
            "fn __n2a_driver() -> Battery { return forward(80, 4100); }",
            2,
        ),
        (
            "no_value_functions.bow",
            &[],
            "fn __n2a_driver() -> bool { let mut f = true; reset(&mut f); reset_if_needed(&mut f, false); process(true, false); return prepare(&mut f); }",
            5,
        ),
        (
            "ordinary_records.bow",
            &[],
            "fn __n2a_driver() -> Percent { let b1 = make_battery(70); let b2 = inspect_and_forward(b1); inspect_percent(50); let p = observe_until(b2, 40); consume(make_battery(p)); prepare(true, p); return p; }",
            7,
        ),
        (
            "ordinary_run.bow",
            &["demo", "loop_demo", "trap_demo"],
            "fn __n2a_driver() -> Pair { let a = loop_demo(); let b = trap_demo(); if a <= b { return demo(); } return demo(); }",
            6,
        ),
        (
            "owned_replacement.bow",
            &["demo"],
            "fn __n2a_driver() -> Reading { let r = demo(); return rebuild(&r); }",
            3,
        ),
        (
            "path_sensitive_borrowing.bow",
            &[],
            "fn __n2a_driver() -> Percent { return update(true, 20, 40); }",
            2,
        ),
        (
            "reference_field_assignment.bow",
            &[],
            "fn __n2a_driver() -> Battery { let mut b = repair(Battery { charge: 10, health: 90 }); set_charge(&mut b, 50); maintain(false, &mut b, 80); return b; }",
            4,
        ),
        (
            "reference_field_reads.bow",
            &[],
            "fn __n2a_driver() -> Battery { let mut b = Battery { charge: 55, health: 95 }; let a = inspect(&b); let c = inspect_exclusive(&mut b); if a == c { return refresh(b); } return refresh(b); }",
            4,
        ),
        (
            "result_handling.bow",
            &["demo", "success_demo"],
            "fn __n2a_driver() -> Reading { match demo() { Ok(v) => { return v; } Error(e) => { return success_demo(); } } }",
            7,
        ),
        (
            "result_propagation.bow",
            &["demo", "failure_demo"],
            "fn __n2a_driver() -> Result<success: Reading, failure: ReadError> { let ok_reading = demo() or return; return failure_demo(); }",
            7,
        ),
        (
            "sensor_finish.bow",
            &["sample"],
            "fn __n2a_driver() -> Result<success: Sample, failure: SensorError> effects io { return sample(); }",
            2,
        ),
        (
            "sentinel.bow",
            &["monitor"],
            "fn __n2a_driver() -> Result<success: Report, failure: Failure> effects io { return monitor(); }",
            4,
        ),
        (
            "trusted_sensor.bow",
            &["sample"],
            "fn __n2a_driver() -> Result<success: Reading, failure: SensorError> effects io { return sample(); }",
            2,
        ),
        (
            "value_flow.bow",
            &["enabled"],
            "fn __n2a_driver() -> bool { let a = remaining(90, 20); let b = wrapped(a, 10); let c = first(b); let d = second(c); return enabled() && can_use(d, 5); }",
            7,
        ),
        (
            "while_break.bow",
            &[],
            "fn __n2a_driver() -> bool { return update(true, true); }",
            2,
        ),
        (
            "while_break_nested.bow",
            &[],
            "fn __n2a_driver() -> bool { return update(true, true); }",
            2,
        ),
        (
            "while_carried_mutable.bow",
            &[],
            "fn __n2a_driver() -> bool { return update(false, true); }",
            2,
        ),
        (
            "while_carried_nested.bow",
            &[],
            "fn __n2a_driver() -> bool { return observe(false, true); }",
            2,
        ),
        (
            "while_carried_shared.bow",
            &[],
            "fn __n2a_driver() -> Percent { return observe(false, 42); }",
            2,
        ),
        (
            "while_continue.bow",
            &[],
            "fn __n2a_driver() -> bool { return update(false, true); }",
            2,
        ),
        (
            "while_continue_nested.bow",
            &[],
            "fn __n2a_driver() -> bool { return nested(false, true); }",
            2,
        ),
        (
            "while_copy.bow",
            &[],
            "fn __n2a_driver() -> Percent { return update(false, 10, 20); }",
            2,
        ),
        (
            "while_iteration_borrow.bow",
            &[],
            "fn __n2a_driver() -> Percent { return observe(false, 33); }",
            2,
        ),
        (
            "while_iteration_move.bow",
            &["make_ticket"],
            "fn __n2a_driver() -> bool { let t = make_ticket(); return consume(t) && run(false); }",
            4,
        ),
        (
            "while_iteration_move_borrow.bow",
            &["fresh_ticket"],
            "fn __n2a_driver() -> bool { let t = fresh_ticket(); let flag = inspect(&t); return flag && consume(t) && run(false); }",
            5,
        ),
        (
            "while_iteration_mut_borrow.bow",
            &[],
            "fn __n2a_driver() -> Percent { return update(false, 15, 25); }",
            2,
        ),
        (
            "while_nested.bow",
            &[],
            "fn __n2a_driver() -> Percent { return update(false, 10, 20); }",
            2,
        ),
    ];

    // Prepare an example file with its required AdmissionLimits and optional
    // sensor-demo Selection so both mod.rs and differential_tests.rs evaluate
    // all 38 positive repository examples identically.
    pub(super) fn prepare_example_executable(
        file_name: &str,
        source: &str,
        roots: &[&str],
    ) -> crate::execution::CheckedExecutable {
        let limits = if file_name == "sentinel.bow" {
            AdmissionLimits {
                tokens: 2048,
                frontend_work: 10_000_000_000_000_000,
                working_storage: 1_073_741_824,
                diagnostic_storage: 4_194_304,
                ..AdmissionLimits::default()
            }
        } else {
            AdmissionLimits::default()
        };

        if matches!(
            file_name,
            "sensor_finish.bow" | "sentinel.bow" | "trusted_sensor.bow"
        ) {
            let mut sel = Selection::sensor_demo(Scenario::Sample, Grants::ALL, roots)
                .expect("sensor-demo Selection");
            if file_name == "sentinel.bow" {
                sel = sel.with_sensor_limit(1).expect("sentinel sensor_limit 1");
            }
            prepare_execution_with_profile(source, limits, &sel)
                .unwrap_or_else(|e| panic!("prepare profile example {file_name}: {e}"))
        } else {
            prepare_execution(source, limits)
                .unwrap_or_else(|e| panic!("prepare ordinary example {file_name}: {e}"))
        }
    }

    #[test]
    fn all_38_eligible_examples_admit_lower_and_validate_with_complete_filesystem_census() {
        let examples_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root")
            .join("examples");
        let eligible_specs = ELIGIBLE_EXAMPLE_SPECS;

        assert_eq!(eligible_specs.len(), 38);

        // Verify exact filesystem partition of examples/*.bow so no eligible file can be missed.
        let known_verified_only: BTreeSet<&str> =
            ["battery.bow", "battery_ok.bow"].into_iter().collect();
        let known_future_syntax_sketch: BTreeSet<&str> = ["effects.bow"].into_iter().collect();
        let known_deferred_n2b2: BTreeSet<&str> = BTreeSet::new();
        assert!(known_deferred_n2b2.is_empty());
        let eligible_names: BTreeSet<&str> =
            eligible_specs.iter().map(|(name, ..)| *name).collect();
        assert_eq!(eligible_names.len(), 38);

        let mut actual_eligible_on_disk = BTreeSet::new();
        for entry in fs::read_dir(&examples_dir).expect("read examples/") {
            let path = entry.expect("dir entry").path();
            if path.extension().and_then(|s| s.to_str()) != Some("bow") {
                continue;
            }
            let file_name = path
                .file_name()
                .and_then(|s| s.to_str())
                .expect("utf8 filename")
                .to_owned();
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap();
            if stem.ends_with("_fail") || stem.ends_with("_mismatch") {
                continue;
            }
            if known_verified_only.contains(file_name.as_str())
                || known_future_syntax_sketch.contains(file_name.as_str())
                || known_deferred_n2b2.contains(file_name.as_str())
            {
                continue;
            }
            actual_eligible_on_disk.insert(file_name);
        }
        let expected_on_disk: BTreeSet<String> =
            eligible_names.iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(
            actual_eligible_on_disk, expected_on_disk,
            "examples/ directory partition drifted from the 38-file Stage N2B-2a census"
        );

        // Execute full admission + ANF lowering + 1-to-1 validation on all 38 eligible files.
        for &(file_name, direct_roots, driver_suffix, expected_closure_fns) in eligible_specs {
            let source = fs::read_to_string(examples_dir.join(file_name))
                .unwrap_or_else(|e| panic!("read {file_name}: {e}"));

            if !direct_roots.is_empty() {
                let executable = prepare_example_executable(file_name, &source, direct_roots);
                for &root_name in direct_roots {
                    let prepared = prepare_named_native_module_v2(&executable, root_name)
                        .unwrap_or_else(|e| {
                            panic!("direct root {root_name} in {file_name} failed: {e}")
                        });
                    prepared
                        .validated()
                        .unwrap_or_else(|e| panic!("re-validate {file_name}::{root_name}: {e}"));
                }
            }

            let wrapped = format!("{source}\n{driver_suffix}\n");
            let executable = prepare_example_executable(file_name, &wrapped, &["__n2a_driver"]);
            let prepared = prepare_named_native_module_v2(&executable, "__n2a_driver")
                .unwrap_or_else(|e| panic!("wrapped {file_name} failed N2B-2a pipeline: {e}"));
            let validated = prepared.validated().expect("validated");
            assert_eq!(
                validated.plan().functions.len(),
                expected_closure_fns,
                "wrapped {file_name} closure must cover every ordinary function in the file"
            );
        }
    }

    #[test]
    fn anf_plan_supports_dominance_across_short_circuit_and_boolean_unary_or() {
        let source = r#"
type Percent = range 0..100;
fn pct(v: Percent) -> Percent {
    return v;
}
fn side(v: &mut Percent) -> bool {
    *v = *v - 1;
    return *v <= 50;
}
fn combine(a: bool, b: Percent) -> bool {
    return a && (b <= 80);
}
fn entry() -> bool {
    let mut x = pct(60);
    let left_first = true == (false || !side(&mut x));
    return combine(left_first, x);
}
"#;
        let executable =
            prepare_execution(source, AdmissionLimits::default()).expect("compile source");
        let prepared =
            prepare_named_native_module_v2(&executable, "entry").expect("N2B-1 pipeline");
        let validated = prepared.validated().expect("1-to-1 validation");
        assert_eq!(validated.plan().functions.len(), 4);
    }

    #[test]
    fn positive_owned_replacement_example_admits_lowers_and_validates_while_resource_replacement_fails_closed(
    ) {
        // Resource-free owned record replacement (with inert cleanup scopes) is
        // admitted in Stage N2B-1 and passes full ANF lowering and 1-to-1 MIR validation.
        let source = include_str!("../../../examples/owned_replacement.bow");
        let executable =
            prepare_execution(source, AdmissionLimits::default()).expect("owned_replacement HIR");
        let prepared = prepare_named_native_module_v2(&executable, "demo")
            .expect("examples/owned_replacement.bow must admit in Stage N2B-1");
        let validated = prepared.validated().expect("1-to-1 validation");
        assert_eq!(validated.plan().functions.len(), 2);
        assert!(validated.plan().functions[0]
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .any(|op| matches!(op, PlanOpV2::ReplaceOwnedRecord { .. })));

        // A resource-bearing ReplaceOwned (carrying a non-empty cleanup_plan) must
        // continue failing closed for Stage N2B-2.
        let exec_res = crate::execution::prepare_synthetic(
            crate::hir::resources::fixture_with("fn demo(){let mut a=acquire();a=acquire();}"),
            AdmissionLimits::default(),
        )
        .expect("resource-bearing ReplaceOwned fixture");
        let Err(NativeAdmitError::Rejected(rep)) = admit_named_entry(&exec_res, "demo") else {
            panic!("resource-bearing ReplaceOwned must fail closed in Stage N2B-1");
        };
        assert!(rep.has_reason(RejectionReason::CleanupFlowPresent));
    }

    #[test]
    fn positive_result_and_resource_result_examples_admit_lower_and_validate_while_root_resource_egress_fails_closed(
    ) {
        // Both resource-free and internal resource-bearing Result values (such
        // as Result<Sensor, SensorError> inside trusted_sensor.bow) admit,
        // lower, and validate cleanly in Stage N2B-2a, while root functions
        // attempting to export a live Sensor across the root ABI boundary
        // continue failing closed.
        let handling = include_str!("../../../examples/result_handling.bow");
        let exec_handling =
            prepare_execution(handling, AdmissionLimits::default()).expect("result_handling");
        for root in ["demo", "success_demo"] {
            let prep = prepare_named_native_module_v2(&exec_handling, root)
                .unwrap_or_else(|e| panic!("result_handling::{root} must admit: {e}"));
            let validated = prep.validated().expect("validate result_handling");
            assert_eq!(validated.plan().results.len(), 1);
        }

        let propagation = include_str!("../../../examples/result_propagation.bow");
        let exec_prop =
            prepare_execution(propagation, AdmissionLimits::default()).expect("result_propagation");
        for root in ["demo", "failure_demo"] {
            let prep = prepare_named_native_module_v2(&exec_prop, root)
                .unwrap_or_else(|e| panic!("result_propagation::{root} must admit: {e}"));
            let validated = prep.validated().expect("validate result_propagation");
            assert_eq!(validated.plan().results.len(), 2);
        }

        let trusted_sensor = include_str!("../../../examples/trusted_sensor.bow");
        let sel_sample =
            Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["sample"]).unwrap();
        let exec_sensor =
            prepare_execution_with_profile(trusted_sensor, AdmissionLimits::default(), &sel_sample)
                .expect("trusted_sensor");
        let prep_sensor = prepare_named_native_module_v2(&exec_sensor, "sample")
            .expect("trusted_sensor::sample must admit in Stage N2B-2a");
        let validated_sensor = prep_sensor.validated().expect("validate trusted_sensor");
        assert!(validated_sensor.plan().trusted_profile.is_some());

        // Root entry attempting to return Result<Sensor, SensorError> directly
        // out of the module must fail closed.
        let leak_src = "// Root exporting live Sensor inside Result must fail closed.\n                        fn leak() -> Result<success: Sensor, failure: SensorError> effects io {\n                            return sensor_open();\n                        }\n";
        let sel_leak = Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["leak"]).unwrap();
        let exec_leak =
            prepare_execution_with_profile(leak_src, AdmissionLimits::default(), &sel_leak)
                .expect("prepare leak");
        assert!(
            admit_named_entry(&exec_leak, "leak").is_err(),
            "root returning Result<Sensor, SensorError> must fail closed"
        );
    }

    #[test]
    fn positive_effectful_and_sensor_demo_examples_admit_while_unapproved_resources_fail_closed() {
        // 1. examples/explicit_effects.bow admits cleanly.
        let explicit_effects = include_str!("../../../examples/explicit_effects.bow");
        let exec_eff = prepare_execution(explicit_effects, AdmissionLimits::default())
            .expect("explicit_effects");
        for root in ["observe", "sample", "demo"] {
            let prep = prepare_named_native_module_v2(&exec_eff, root)
                .unwrap_or_else(|e| panic!("explicit_effects::{root}: {e}"));
            prep.validated().expect("validate explicit_effects");
        }

        // 2. examples/trusted_sensor.bow and examples/sensor_finish.bow admit cleanly.
        let sel_sample =
            Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["sample"]).unwrap();
        for (label, src) in [
            (
                "trusted_sensor.bow",
                include_str!("../../../examples/trusted_sensor.bow"),
            ),
            (
                "sensor_finish.bow",
                include_str!("../../../examples/sensor_finish.bow"),
            ),
        ] {
            let exec = prepare_execution_with_profile(src, AdmissionLimits::default(), &sel_sample)
                .expect(label);
            let prep = prepare_named_native_module_v2(&exec, "sample").expect(label);
            assert!(prep
                .validated()
                .expect("validate")
                .plan()
                .trusted_profile
                .is_some());
        }

        // 3. examples/sentinel.bow admits cleanly across sensor_limit 1 and 2.
        let sentinel = include_str!("../../../examples/sentinel.bow");
        let sentinel_limits = AdmissionLimits {
            tokens: 2048,
            frontend_work: 10_000_000_000_000_000,
            working_storage: 1_073_741_824,
            diagnostic_storage: 4_194_304,
            ..AdmissionLimits::default()
        };
        for limit in [1usize, 2usize] {
            let sel_monitor = Selection::sensor_demo(Scenario::Warning, Grants::ALL, &["monitor"])
                .unwrap()
                .with_sensor_limit(limit)
                .unwrap();
            let exec_sentinel =
                prepare_execution_with_profile(sentinel, sentinel_limits, &sel_monitor)
                    .expect("sentinel");
            let prep = prepare_named_native_module_v2(&exec_sentinel, "monitor")
                .expect("sentinel::monitor must admit in Stage N2B-2a");
            let val = prep.validated().expect("validate sentinel");
            assert_eq!(val.plan().functions.len(), 3);
            assert_eq!(
                val.plan()
                    .trusted_profile
                    .as_ref()
                    .unwrap()
                    .default_sensor_limit,
                limit as u32
            );
        }

        // 4. Synthetic unapproved Domain::Primitive resource fixtures still fail closed.
        let exec_unapproved = crate::execution::prepare_synthetic(
            crate::hir::resources::fixture_with("fn demo(){let a=acquire();}"),
            AdmissionLimits::default(),
        )
        .expect("synthetic unapproved resource fixture");
        let Err(NativeAdmitError::Rejected(rep)) = admit_named_entry(&exec_unapproved, "demo")
        else {
            panic!("synthetic unapproved resource fixture must fail closed");
        };
        assert!(rep.has_reason(RejectionReason::ResourceType));
    }

    #[test]
    fn negative_unreached_dead_branch_callee_still_fails_closed() {
        // Dead branch calling a Stage N2B-2 effectful function must still reject
        // transitively even though the callee is dynamically unreachable at runtime,
        // provided the caller also declares an outer effect or calls an unreached
        // effectful helper. Here root itself is pure except through a dead call when
        // effects are declared on both, or we forge an unreached effectful callee in HIR.
        let dead_replace_src = r#"
// Unreached dead-branch ReplaceOwned callee now admits cleanly in Stage N2B-1.
type Percent = range 0..100;
record Boxed { v: Percent }
fn dead_replace() -> Boxed {
    let mut b = Boxed { v: 1 };
    b = Boxed { v: 2 };
    return b;
}
fn root() -> bool {
    if false {
        let unused = dead_replace();
        return unused.v == 2;
    }
    return true;
}
"#;
        let exec_ok = prepare_execution(dead_replace_src, AdmissionLimits::default()).unwrap();
        assert!(admit_named_entry(&exec_ok, "root").is_ok());

        // Dynamically unreachable dead-branch callee returning a 4216-byte nested
        // Result (> MAX_ROOT_RET_BYTES) must still fail closed transitively even
        // though root() itself returns bool and never executes the dead branch.
        let dead_oversized_src = r#"
// Unreached dead-branch 4344-byte Result callee must fail closed under 2048-token cap.
type Small = range 0..10;
record Row16 {
    f0: Small, f1: Small, f2: Small, f3: Small,
    f4: Small, f5: Small, f6: Small, f7: Small,
    f8: Small, f9: Small, f10: Small, f11: Small,
    f12: Small, f13: Small, f14: Small, f15: Small
}
fn mk_row() -> Row16 {
    return Row16 {
        f0: 1, f1: 1, f2: 1, f3: 1,
        f4: 1, f5: 1, f6: 1, f7: 1,
        f8: 1, f9: 1, f10: 1, f11: 1,
        f12: 1, f13: 1, f14: 1, f15: 1
    };
}
fn drop_l1(x: Result<success: Row16, failure: Row16>) -> bool {
    match x { Ok(a) => { return a.f0 == 1; } Error(b) => { return b.f0 == 1; } }
}
fn drop_l2(x: Result<
    success: Result<success: Row16, failure: Row16>,
    failure: Result<success: Row16, failure: Row16>
>) -> bool {
    match x { Ok(a) => { return drop_l1(a); } Error(b) => { return drop_l1(b); } }
}
fn drop_l3(x: Result<
    success: Result<
        success: Result<success: Row16, failure: Row16>,
        failure: Result<success: Row16, failure: Row16>
    >,
    failure: Result<
        success: Result<success: Row16, failure: Row16>,
        failure: Result<success: Row16, failure: Row16>
    >
>) -> bool {
    match x { Ok(a) => { return drop_l2(a); } Error(b) => { return drop_l2(b); } }
}
fn drop_l4(x: Result<
    success: Result<
        success: Result<
            success: Result<success: Row16, failure: Row16>,
            failure: Result<success: Row16, failure: Row16>
        >,
        failure: Result<
            success: Result<success: Row16, failure: Row16>,
            failure: Result<success: Row16, failure: Row16>
        >
    >,
    failure: Result<
        success: Result<
            success: Result<success: Row16, failure: Row16>,
            failure: Result<success: Row16, failure: Row16>
        >,
        failure: Result<
            success: Result<success: Row16, failure: Row16>,
            failure: Result<success: Row16, failure: Row16>
        >
    >
>) -> bool {
    match x { Ok(a) => { return drop_l3(a); } Error(b) => { return drop_l3(b); } }
}
fn dead_oversized() -> Result<
    success: Result<
        success: Result<
            success: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >,
            failure: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >
        >,
        failure: Result<
            success: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >,
            failure: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >
        >
    >,
    failure: Result<
        success: Result<
            success: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >,
            failure: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >
        >,
        failure: Result<
            success: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >,
            failure: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >
        >
    >
> {
    return Ok(Ok(Ok(Ok(Ok(mk_row())))));
}
fn root() -> bool {
    if false {
        match dead_oversized() {
            Ok(a) => { return drop_l4(a); }
            Error(b) => { return drop_l4(b); }
        }
    }
    return true;
}
"#;
        let wide_limits = AdmissionLimits {
            tokens: 2048,
            frontend_work: 10_000_000_000_000_000,
            working_storage: 1_073_741_824,
            diagnostic_storage: 4_194_304,
            ..AdmissionLimits::default()
        };
        let exec_dead = prepare_execution(dead_oversized_src, wide_limits).expect("dead HIR");
        let dead_fn_id = exec_dead
            .program
            .functions()
            .iter()
            .find(|f| f.name() == "dead_oversized")
            .unwrap()
            .id();
        let Err(NativeAdmitError::Rejected(rep)) = admit_named_entry(&exec_dead, "root") else {
            panic!("unreached oversized-Result callee must still fail closed");
        };
        assert!(rep.has_reason(RejectionReason::InvalidResultLayout));
        assert!(rep.sites().iter().any(|s| s.function == Some(dead_fn_id)));

        // Verified root or parameterized root fails closed at Entry.
        let battery_ok = include_str!("../../../examples/battery_ok.bow");
        let exec_ver = prepare_execution(battery_ok, AdmissionLimits::default()).unwrap();
        assert!(matches!(
            admit_named_entry(&exec_ver, "consume"),
            Err(NativeAdmitError::Entry(_))
        ));
        let while_copy = include_str!("../../../examples/while_copy.bow");
        let exec_param = prepare_execution(while_copy, AdmissionLimits::default()).unwrap();
        assert!(matches!(
            admit_named_entry(&exec_param, "update"),
            Err(NativeAdmitError::Entry(_))
        ));
    }

    #[test]
    fn validator_rejects_adversarial_plan_mutations() {
        let executable =
            prepare_execution(STAGE_N1_FIXTURE, AdmissionLimits::default()).expect("N1 fixture");
        let admitted = admit_named_entry(&executable, "compute").expect("admit compute");
        let clean_plan = lower_plan(&admitted).expect("lower compute");
        assert!(validate_plan(&admitted, &clean_plan).is_ok());

        // 1. ABI version mismatch.
        let mut bad_abi = clean_plan.clone();
        bad_abi.abi_version = 2;
        assert!(validate_plan(&admitted, &bad_abi).is_err());

        // 2. Target triple mismatch.
        let mut bad_triple = clean_plan.clone();
        bad_triple.target_triple = "x86_64-pc-linux-gnu".to_owned();
        assert!(validate_plan(&admitted, &bad_triple).is_err());

        // 3. Altered fuel charge units (1 -> 2).
        let mut bad_fuel_units = clean_plan.clone();
        let first_fuel = bad_fuel_units.functions[0].blocks[0]
            .ops
            .iter_mut()
            .find_map(|op| match op {
                PlanOpV2::ChargeFuel { units, .. } => Some(units),
                _ => None,
            })
            .unwrap();
        *first_fuel = 2;
        assert!(validate_plan(&admitted, &bad_fuel_units).is_err());

        // 4. Omitted fuel charge instruction.
        let mut missing_fuel = clean_plan.clone();
        missing_fuel.functions[0].blocks[0].ops.remove(0);
        assert!(validate_plan(&admitted, &missing_fuel).is_err());

        // 5. Altered expression depth (depth + 1).
        let mut bad_depth = clean_plan.clone();
        let first_depth = bad_depth.functions[0].blocks[0]
            .ops
            .iter_mut()
            .find_map(|op| match op {
                PlanOpV2::CheckExprDepth { depth, .. } => Some(depth),
                _ => None,
            })
            .unwrap();
        *first_depth += 1;
        assert!(validate_plan(&admitted, &bad_depth).is_err());

        // 6. Swapped CheckedSub operands in step.
        let mut swapped_sub = clean_plan.clone();
        let step_fn = swapped_sub
            .functions
            .iter_mut()
            .find(|f| f.name == "step")
            .unwrap();
        for op in &mut step_fn.blocks[0].ops {
            if let PlanOpV2::CheckedSub { left, right, .. } = op {
                std::mem::swap(left, right);
            }
        }
        assert!(validate_plan(&admitted, &swapped_sub).is_err());

        // 7. Swapped ConstructRecord field values in seed.
        let mut swapped_rec = clean_plan.clone();
        let seed_fn = swapped_rec
            .functions
            .iter_mut()
            .find(|f| f.name == "seed")
            .unwrap();
        for op in &mut seed_fn.blocks[0].ops {
            if let PlanOpV2::ConstructRecord {
                fields_in_decl_order,
                ..
            } = op
            {
                let t0 = fields_in_decl_order[0].1;
                let t1 = fields_in_decl_order[1].1;
                fields_in_decl_order[0].1 = t1;
                fields_in_decl_order[1].1 = t0;
            }
        }
        assert!(validate_plan(&admitted, &swapped_rec).is_err());

        // 8. Injected extra instruction at end of block.
        let mut injected_op = clean_plan.clone();
        injected_op.functions[0].blocks[0]
            .ops
            .push(PlanOpV2::ChargeFuel {
                units: 1,
                site: StopSiteId(0),
            });
        assert!(validate_plan(&admitted, &injected_op).is_err());

        // 9. Injected unreachable extra ANF block (rejected directly in Pass 1).
        let mut injected_block = clean_plan.clone();
        let next_bid = u32::try_from(injected_block.functions[0].blocks.len()).unwrap();
        injected_block.functions[0].blocks.push(PlanBlockV2 {
            id: super::plan::PlanBlockId(next_bid),
            mir_block: crate::mir::BasicBlockId(0),
            is_mir_entry: false,
            ops: Vec::new(),
            terminator: PlanTerminatorV2::ReturnValue {
                value: TempId(0),
                site: StopSiteId(0),
            },
        });
        let dead_err = validate_plan(&admitted, &injected_block)
            .err()
            .expect("Pass 1 must reject unreachable PlanBlockV2");
        assert_eq!(dead_err.message, "unreachable PlanBlockV2 in function CFG");

        // 10. Unreferenced extra row in stop_sites and corrupted coordinate in stop_sites.
        let mut extra_site = clean_plan.clone();
        extra_site.stop_sites.push(BowfinStopSiteV2 {
            op_line: 9999,
            op_col: 1,
            expr_line: 0,
            expr_col: 0,
            has_expr: 0,
            range_id: NO_RANGE_ID,
        });
        assert!(validate_plan(&admitted, &extra_site).is_err());

        let mut wrong_range_site = clean_plan.clone();
        for site in &mut wrong_range_site.stop_sites {
            if site.range_id == 0 {
                site.range_id = RangeTypeId(1).0 as u32;
                break;
            }
        }
        assert!(validate_plan(&admitted, &wrong_range_site).is_err());
    }

    #[test]
    fn validator_rejects_non_scalar_reassignment_call_sites_short_circuit_and_loop_temp_mutations()
    {
        let source = r#"
type Count = range 0..20;
record Pair { a: Count, b: Count }
fn ping() {}
fn bump(v: Count) -> Count {
    return v - 1;
}
fn root() -> bool {
    ping();
    let mut rec = Pair { a: 8, b: 3 };
    let mut c = rec.a;
    while (c <= 10) && !(c == 2) {
        if (c == 5) || (rec.b == 3) {
            rec.a = bump(c);
        } else {
            rec.b = 2;
        }
        c = bump(c);
    }
    return rec.a <= 10;
}
"#;
        let executable = prepare_execution(source, AdmissionLimits::default()).expect("fixture");
        let admitted = admit_named_entry(&executable, "root").expect("admit root");
        let clean_plan = lower_plan(&admitted).expect("lower root");
        assert!(validate_plan(&admitted, &clean_plan).is_ok());

        // 1. N2A1-M02 Pass 1: mutating a mutable Record local initializer WriteLocal to
        // is_init: false must be rejected in Pass 1 because WriteLocal reassignment stays
        // restricted to Bool | Range(_); whole-record replacement uses ReplaceOwnedRecord.
        let mut bad_record_reassign = clean_plan.clone();
        let rec_local_id = bad_record_reassign.functions[0]
            .locals
            .iter()
            .find(|l| matches!(l.ty, PlanTypeV2::Record(_)))
            .expect("mutable Record local")
            .id;
        let mut flipped = false;
        for block in &mut bad_record_reassign.functions[0].blocks {
            for op in &mut block.ops {
                if let PlanOpV2::WriteLocal { local, is_init, .. } = op {
                    if *local == rec_local_id {
                        *is_init = false;
                        flipped = true;
                    }
                }
            }
        }
        assert!(flipped);
        let rec_err = validate_plan(&admitted, &bad_record_reassign)
            .err()
            .expect("non-scalar WriteLocal reassignment must fail");
        assert_eq!(
            rec_err.message,
            "WriteLocal reassignment requires Bool or Range local"
        );

        // 2. N2A1-M03 call_sites bounds and table integrity mutations.
        let oob_cs = super::plan::CallSiteId(u32::try_from(clean_plan.call_sites.len()).unwrap());
        let mut bad_call_value_cs = clean_plan.clone();
        let mut mutated_cv = false;
        for block in &mut bad_call_value_cs.functions[0].blocks {
            for op in &mut block.ops {
                if let PlanOpV2::CallValue { call_site, .. } = op {
                    *call_site = oob_cs;
                    mutated_cv = true;
                    break;
                }
            }
            if mutated_cv {
                break;
            }
        }
        assert!(mutated_cv);
        assert_eq!(
            validate_plan(&admitted, &bad_call_value_cs)
                .err()
                .unwrap()
                .message,
            "CallValue call_site OOB"
        );

        let mut bad_call_void_cs = clean_plan.clone();
        let mut mutated_cvoid = false;
        for block in &mut bad_call_void_cs.functions[0].blocks {
            for op in &mut block.ops {
                if let PlanOpV2::CallVoid { call_site, .. } = op {
                    *call_site = oob_cs;
                    mutated_cvoid = true;
                    break;
                }
            }
            if mutated_cvoid {
                break;
            }
        }
        assert!(mutated_cvoid);
        assert_eq!(
            validate_plan(&admitted, &bad_call_void_cs)
                .err()
                .unwrap()
                .message,
            "CallVoid call_site OOB"
        );

        let mut extra_call_site = clean_plan.clone();
        extra_call_site.call_sites.push(BowfinCallSiteV2 {
            callee_function_id: clean_plan.root.entry.0 as u32,
            call_line: 999,
            call_col: 1,
        });
        assert_eq!(
            validate_plan(&admitted, &extra_call_site)
                .err()
                .unwrap()
                .message,
            "unreferenced row in plan.call_sites"
        );

        let mut tampered_call_coord = clean_plan.clone();
        tampered_call_coord.call_sites[1].call_line += 100;
        assert_eq!(
            validate_plan(&admitted, &tampered_call_coord)
                .err()
                .unwrap()
                .message,
            "BowfinCallSiteV2 coordinates disagree with MIR call"
        );

        // 3. N2A1-M03 short-circuit diamond fuel and slot tampering.
        let sc_arm_idx = clean_plan.functions[0]
            .blocks
            .iter()
            .position(|b| {
                !b.is_mir_entry
                    && b.ops.len() == 2
                    && matches!(b.ops[0], PlanOpV2::ConstBool { .. })
                    && matches!(b.ops[1], PlanOpV2::WriteShortCircuitSlot { .. })
            })
            .expect("short-circuit bypass arm block");

        let mut sc_injected_fuel = clean_plan.clone();
        sc_injected_fuel.functions[0].blocks[sc_arm_idx].ops.insert(
            0,
            PlanOpV2::ChargeFuel {
                units: 1,
                site: StopSiteId(0),
            },
        );
        assert_eq!(
            validate_plan(&admitted, &sc_injected_fuel)
                .err()
                .unwrap()
                .message,
            "short-circuit arm ConstBool mismatch"
        );

        let mut sc_oob_slot = clean_plan.clone();
        if let PlanOpV2::WriteShortCircuitSlot { slot, .. } =
            &mut sc_oob_slot.functions[0].blocks[sc_arm_idx].ops[1]
        {
            *slot = super::plan::ShortCircuitSlotId(99);
        }
        assert_eq!(
            validate_plan(&admitted, &sc_oob_slot)
                .err()
                .unwrap()
                .message,
            "WriteShortCircuitSlot OOB"
        );

        let mut sc_missing_arm_write = clean_plan.clone();
        sc_missing_arm_write.functions[0].blocks[sc_arm_idx]
            .ops
            .pop();
        assert_eq!(
            validate_plan(&admitted, &sc_missing_arm_write)
                .err()
                .unwrap()
                .message,
            "ReadShortCircuitSlot OOB or not written on all incoming paths"
        );

        assert!(clean_plan.functions[0].short_circuit_slots.len() >= 2);
        let mut sc_mismatched_slot = clean_plan.clone();
        if let PlanOpV2::WriteShortCircuitSlot { slot, .. } =
            &mut sc_mismatched_slot.functions[0].blocks[sc_arm_idx].ops[1]
        {
            *slot = super::plan::ShortCircuitSlotId(if slot.0 == 0 { 1 } else { 0 });
        }
        assert!(validate_plan(&admitted, &sc_mismatched_slot).is_err());

        // 4. N2A1-M03 intra-loop TempId use-before-def and back-edge non-dominance.
        let bump_id = clean_plan
            .functions
            .iter()
            .find(|f| f.name == "bump")
            .expect("bump fn")
            .id;
        let (latch_b_idx, header_b_idx, arg_temp, call_dst_temp) = clean_plan.functions[0]
            .blocks
            .iter()
            .enumerate()
            .find_map(|(b_idx, b)| {
                let PlanTerminatorV2::Goto { target } = b.terminator else {
                    return None;
                };
                if (target.0 as usize) >= b_idx {
                    return None;
                }
                for op in &b.ops {
                    if let PlanOpV2::CallValue {
                        dst, callee, args, ..
                    } = op
                    {
                        if *callee == bump_id {
                            return Some((b_idx, target.0 as usize, args[0], *dst));
                        }
                    }
                }
                None
            })
            .expect("while-loop latch block with back-edge Goto");
        assert_ne!(arg_temp, call_dst_temp);

        let mut loop_same_block_ubd = clean_plan.clone();
        for op in &mut loop_same_block_ubd.functions[0].blocks[latch_b_idx].ops {
            if let PlanOpV2::CallValue { callee, args, .. } = op {
                if *callee == bump_id {
                    args[0] = call_dst_temp;
                    break;
                }
            }
        }
        assert_eq!(
            validate_plan(&admitted, &loop_same_block_ubd)
                .err()
                .unwrap()
                .message,
            "use of undefined or non-dominating TempId"
        );

        let mut loop_backedge_ubd = clean_plan.clone();
        let mut rewrote_header = false;
        for op in &mut loop_backedge_ubd.functions[0].blocks[header_b_idx].ops {
            if let PlanOpV2::CompareNumeric { left, .. } = op {
                *left = call_dst_temp;
                rewrote_header = true;
                break;
            }
        }
        assert!(rewrote_header);
        assert_eq!(
            validate_plan(&admitted, &loop_backedge_ubd)
                .err()
                .unwrap()
                .message,
            "use of undefined or non-dominating TempId"
        );
    }

    #[test]
    fn stage_n2b1_admission_enforces_result_depth_and_4096_byte_abi_layout_ceilings() {
        // 1. A 16-field record occupies 128 bytes. Five symmetric Result nesting
        // levels grow as: L1=264B, L2=536B, L3=1080B, L4=2168B (<= 4096B, admitted),
        // L5=4344B (> 4096B MAX_ROOT_RET_BYTES, rejected fail-closed at admission).
        let src = r#"
// ABI v3 4096-byte Result layout ceiling check.
type Small = range 0..10;
record Row16 {
    f0: Small, f1: Small, f2: Small, f3: Small,
    f4: Small, f5: Small, f6: Small, f7: Small,
    f8: Small, f9: Small, f10: Small, f11: Small,
    f12: Small, f13: Small, f14: Small, f15: Small
}
fn make_big() -> Row16 {
    return Row16 {
        f0: 1, f1: 1, f2: 1, f3: 1,
        f4: 1, f5: 1, f6: 1, f7: 1,
        f8: 1, f9: 1, f10: 1, f11: 1,
        f12: 1, f13: 1, f14: 1, f15: 1
    };
}
fn fits_2168_bytes() -> Result<
    success: Result<
        success: Result<
            success: Result<success: Row16, failure: Row16>,
            failure: Result<success: Row16, failure: Row16>
        >,
        failure: Result<
            success: Result<success: Row16, failure: Row16>,
            failure: Result<success: Row16, failure: Row16>
        >
    >,
    failure: Result<
        success: Result<
            success: Result<success: Row16, failure: Row16>,
            failure: Result<success: Row16, failure: Row16>
        >,
        failure: Result<
            success: Result<success: Row16, failure: Row16>,
            failure: Result<success: Row16, failure: Row16>
        >
    >
> {
    return Ok(Ok(Ok(Ok(make_big()))));
}
fn too_wide_result() -> Result<
    success: Result<
        success: Result<
            success: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >,
            failure: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >
        >,
        failure: Result<
            success: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >,
            failure: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >
        >
    >,
    failure: Result<
        success: Result<
            success: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >,
            failure: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >
        >,
        failure: Result<
            success: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >,
            failure: Result<
                success: Result<success: Row16, failure: Row16>,
                failure: Result<success: Row16, failure: Row16>
            >
        >
    >
> {
    return Ok(fits_2168_bytes());
}
"#;
        let wide_limits = AdmissionLimits {
            tokens: 2048,
            frontend_work: 10_000_000_000_000_000,
            working_storage: 1_073_741_824,
            diagnostic_storage: 4_194_304,
            ..AdmissionLimits::default()
        };
        let mut exec = prepare_execution(src, wide_limits).expect("Row16 HIR");

        // 2168-byte nested Result root admits, lowers, and validates cleanly.
        let prep_fits = prepare_named_native_module_v2(&exec, "fits_2168_bytes")
            .expect("2168-byte nested Result root must admit");
        assert_eq!(prep_fits.plan().results.last().unwrap().byte_size, 2168);

        // 4112-byte Result<Big512, Small> root fails closed with MalformedMirCoordinate.
        let Err(NativeAdmitError::Rejected(rep_wide)) = admit_named_entry(&exec, "too_wide_result")
        else {
            panic!("4112-byte Result exceeding MAX_ROOT_RET_BYTES must reject");
        };
        assert!(rep_wide.has_reason(RejectionReason::InvalidResultLayout));

        // 2. Forging a Record field to carry a Result payload must fail closed
        // (rejected either by Contract::extract integrity or by native_v2 admission).
        exec.program.fields[0].ty = ValueType::Result(ResultTypeId(0));
        assert!(
            admit_named_entry(&exec, "make_big").is_err(),
            "Record containing Result field must fail closed"
        );

        // 3. Forging a cyclic Result table entry (violating topological order / MAX_RESULT_DEPTH)
        // must fail closed at admission without recursing indefinitely.
        let simple_res_src = r#"
// Cyclic Result table fail-closed guard.
type Code = range 0..5;
fn mk_code() -> Code { return 1; }
fn root() -> Result<success: Code, failure: Code> {
    return Ok(mk_code());
}
"#;
        let mut exec_cycle =
            prepare_execution(simple_res_src, AdmissionLimits::default()).expect("simple_res");
        exec_cycle.program.results[0].success = ValueType::Result(ResultTypeId(0));
        assert!(
            admit_named_entry(&exec_cycle, "root").is_err(),
            "cyclic ResultTypeId must fail closed"
        );
    }

    #[test]
    fn stage_n2b1_validator_rejects_adversarial_result_cleanup_temp_region_and_replace_owned_mutations(
    ) {
        let source = r#"
// Combined Stage N2B-1 adversarial validation fixture.
type Val = range 0..100;
type ErrCode = range 1..5;
record Boxed { v: Val }

fn take_res(input: Result<success: Val, failure: ErrCode>) -> Result<success: bool, failure: ErrCode> {
    match input {
        Ok(n) => { return Ok(n <= 50); }
        Error(e) => { return Error(e); }
    }
}

fn mk_err(c: ErrCode) -> ErrCode { return c; }
fn root() -> Result<success: Val, failure: ErrCode> {
    let mut b = Boxed { v: 20 };
    b = Boxed { v: b.v + 5 };
    let flag = take_res(Ok(b.v)) or return;
    if flag {
        return Ok(b.v);
    }
    return Error(mk_err(2));
}
"#;
        let executable = prepare_execution(source, AdmissionLimits::default()).expect("compile");
        let admitted = admit_named_entry(&executable, "root").expect("admit root");
        let clean_plan = lower_plan(&admitted).expect("lower root");
        assert!(validate_plan(&admitted, &clean_plan).is_ok());

        // 1. Corrupting plan.results byte_size metadata fails structural table validation.
        let mut bad_res_meta = clean_plan.clone();
        bad_res_meta.results[0].byte_size += 8;
        assert!(validate_plan(&admitted, &bad_res_meta).is_err());

        // 2. Out-of-bounds ResultScrutineeSlotId on BranchResult fails Pass 1.
        let mut bad_branch_slot = clean_plan.clone();
        let mut mutated_br = false;
        for block in &mut bad_branch_slot.functions[0].blocks {
            if let PlanTerminatorV2::BranchResult { slot, .. } = &mut block.terminator {
                *slot = ResultScrutineeSlotId(99);
                mutated_br = true;
                break;
            }
        }
        assert!(mutated_br);
        assert_eq!(
            validate_plan(&admitted, &bad_branch_slot)
                .err()
                .unwrap()
                .message,
            "BranchResult slot OOB"
        );

        // 3. Removing WriteResultScrutineeSlot before BranchResult breaks Pass 1 must-def dominance.
        let mut missing_scrutinee_write = clean_plan.clone();
        for block in &mut missing_scrutinee_write.functions[0].blocks {
            if matches!(block.terminator, PlanTerminatorV2::BranchResult { .. }) {
                block
                    .ops
                    .retain(|op| !matches!(op, PlanOpV2::WriteResultScrutineeSlot { .. }));
                break;
            }
        }
        assert_eq!(
            validate_plan(&admitted, &missing_scrutinee_write)
                .err()
                .unwrap()
                .message,
            "BranchResult slot type mismatch or not written before dispatch"
        );

        // 4. Forging ForwardResultError to use an outer ResultTypeId with a different failure
        // type must fail Pass 1 type soundness.
        let mismatch_src = r#"
// Distinct failure types in plan.results for ForwardResultError tampering check.
type Val = range 0..100;
type ErrA = range 1..3;
type ErrB = range 1..3;
fn val(v: Val) -> Val { return v; }
fn err_a(e: ErrA) -> ErrA { return e; }
fn err_b(e: ErrB) -> ErrB { return e; }
fn mk_b() -> Result<success: Val, failure: ErrB> { return Error(err_b(1)); }
fn mk_a(flag: bool) -> Result<success: bool, failure: ErrA> {
    if flag { return Ok(true); }
    return Error(err_a(2));
}
fn root() -> Result<success: Val, failure: ErrA> {
    let other = mk_b();
    match other {
        Ok(v) => {
            let ok_flag = mk_a(v == 1) or return;
            if ok_flag { return Ok(v); }
            return Error(err_a(1));
        }
        Error(eb) => { return Ok(val(10)); }
    }
}
"#;
        let exec_mm = prepare_execution(mismatch_src, AdmissionLimits::default()).unwrap();
        let adm_mm = admit_named_entry(&exec_mm, "root").unwrap();
        let plan_mm = lower_plan(&adm_mm).unwrap();
        assert!(validate_plan(&adm_mm, &plan_mm).is_ok());

        let err_b_res = plan_mm
            .results
            .iter()
            .find(|r| {
                exec_mm.program.result_type(r.id).unwrap().failure
                    != exec_mm
                        .program
                        .result_type(ResultTypeId(1))
                        .unwrap()
                        .failure
                    || r.id == ResultTypeId(0)
            })
            .unwrap()
            .id;
        let mut bad_forward = plan_mm.clone();
        let mut mutated_fwd = false;
        for block in &mut bad_forward.functions[0].blocks {
            for op in &mut block.ops {
                if let PlanOpV2::ForwardResultError { inner, outer, .. } = op {
                    // Point outer at ResultTypeId(0) (ErrB) while inner has ErrA.
                    if *outer != err_b_res {
                        *outer = err_b_res;
                    } else {
                        *inner = ResultTypeId(1);
                    }
                    mutated_fwd = true;
                    break;
                }
            }
        }
        assert!(mutated_fwd);
        let fwd_err = validate_plan(&adm_mm, &bad_forward).err().unwrap();
        assert_eq!(
            fwd_err.message,
            "ForwardResultError inner/outer failure type or return_type mismatch"
        );

        // 5. Out-of-bounds TempRegionCounterId on BumpTempRegion fails Pass 1.
        let mut bad_counter = clean_plan.clone();
        let mut mutated_ctr = false;
        for block in &mut bad_counter.functions[0].blocks {
            for op in &mut block.ops {
                if let PlanOpV2::IncrementTempRegionCounter { counter } = op {
                    *counter = TempRegionCounterId(99);
                    mutated_ctr = true;
                    break;
                }
            }
            if mutated_ctr {
                break;
            }
        }
        assert!(mutated_ctr);
        assert_eq!(
            validate_plan(&admitted, &bad_counter)
                .err()
                .unwrap()
                .message,
            "IncrementTempRegionCounter OOB or not reset on all incoming paths"
        );

        // 6. Removing one of the 5 ReplaceOwned commit fuel charges fails Pass 2 MIR replay.
        let mut missing_replace_commit = clean_plan.clone();
        let rep_pos = missing_replace_commit.functions[0].blocks[0]
            .ops
            .iter()
            .position(|op| matches!(op, PlanOpV2::ReplaceOwnedRecord { .. }))
            .expect("ReplaceOwnedRecord in root bb0");
        // Immediately preceding ReplaceOwnedRecord are the Rhs/Protected/Prepared/Detached fuel charges.
        assert!(matches!(
            missing_replace_commit.functions[0].blocks[0].ops[rep_pos - 1],
            PlanOpV2::ChargeFuel { .. }
        ));
        missing_replace_commit.functions[0].blocks[0]
            .ops
            .remove(rep_pos - 1);
        assert!(validate_plan(&admitted, &missing_replace_commit).is_err());

        // 7. Removing callee Result-parameter temporary_take fuel charge in take_res fails Pass 2.
        let mut missing_param_take = clean_plan.clone();
        let take_fn = missing_param_take
            .functions
            .iter_mut()
            .find(|f| f.name == "take_res")
            .expect("take_res fn");
        take_fn.blocks[0].ops.remove(0);
        assert!(validate_plan(&admitted, &missing_param_take).is_err());

        // 8. Corrupting ReturnValue stop site on a Result-returning root fails Pass 2 MIR replay.
        let mut bad_return_site = clean_plan;
        for block in &mut bad_return_site.functions[0].blocks {
            if let PlanTerminatorV2::ReturnValue { site, .. } = &mut block.terminator {
                *site = StopSiteId(9999);
                break;
            }
        }
        assert_eq!(
            validate_plan(&admitted, &bad_return_site)
                .err()
                .unwrap()
                .message,
            "ReturnValue stop site OOB"
        );
    }
    #[test]
    fn stage_n2b2a_validator_rejects_adversarial_custody_trusted_call_and_cleanup_mutations() {
        // Build a Stage N2B-2a sensor-demo fixture exercising sensor_open,
        // sensor_read, sensor_finish, helper Sensor relay, resource-bearing
        // BindResult, and lexical Sensor scope cleanup, then verify that two-pass
        // validate_plan rejects adversarial mutations across every custody op.
        let source = r#"
// Stage N2B-2a adversarial custody validator fixture.
fn relay(s: Sensor) -> Sensor effects io {
    return s;
}

fn finish_after_read(s: Sensor) -> Result<success: Reading, failure: SensorError> effects io {
    let forwarded = relay(s);
    let r = sensor_read(&forwarded) or return;
    let done = sensor_finish(forwarded) or return;
    if done == 1 {
        return Ok(r);
    }
    return Ok(r);
}

fn demo() -> Result<success: Reading, failure: SensorError> effects io {
    let s1 = sensor_open() or return;
    let s2 = sensor_open() or return;
    let first = sensor_read(&s1) or return;
    if first <= 4095 {
        return finish_after_read(s2);
    }
    return finish_after_read(s2);
}
"#;
        let sel = Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["demo"])
            .unwrap()
            .with_sensor_limit(4)
            .unwrap();
        let executable = prepare_execution_with_profile(source, AdmissionLimits::default(), &sel)
            .expect("prepare N2B-2a validator fixture");
        let admitted = admit_named_entry(&executable, "demo").expect("admit demo");
        let clean_plan = lower_plan(&admitted).expect("lower demo");
        assert!(validate_plan(&admitted, &clean_plan).is_ok());

        // 1. Corrupting default_sensor_limit in plan.trusted_profile fails table validation.
        let mut bad_tp = clean_plan.clone();
        bad_tp
            .trusted_profile
            .as_mut()
            .unwrap()
            .default_sensor_limit = 999;
        assert!(validate_plan(&admitted, &bad_tp).is_err());

        // 2. Corrupting TrustedOpen ordinal fails Pass 1 / Pass 2 correspondence.
        let mut bad_ordinal = clean_plan.clone();
        let mut mutated_ord = false;
        for f in &mut bad_ordinal.functions {
            for b in &mut f.blocks {
                for op in &mut b.ops {
                    if let PlanOpV2::TrustedOpen { ordinal, .. } = op {
                        *ordinal = 99;
                        mutated_ord = true;
                        break;
                    }
                }
            }
        }
        assert!(mutated_ord);
        assert!(validate_plan(&admitted, &bad_ordinal).is_err());

        // 3. Removing MarkCleanupOwnerInit after resource-bearing BindResult fails Pass 2.
        let mut missing_mark_init = clean_plan.clone();
        let mut removed_mark = false;
        for f in &mut missing_mark_init.functions {
            for b in &mut f.blocks {
                let prev = b.ops.len();
                b.ops
                    .retain(|op| !matches!(op, PlanOpV2::MarkCleanupOwnerInit { .. }));
                if b.ops.len() < prev {
                    removed_mark = true;
                    break;
                }
            }
            if removed_mark {
                break;
            }
        }
        assert!(removed_mark);
        assert!(validate_plan(&admitted, &missing_mark_init).is_err());

        // 4. Removing CleanupParamOwner in relay(s: Sensor) -> Sensor fails Pass 2.
        let mut missing_param_cleanup = clean_plan.clone();
        let relay_fn = missing_param_cleanup
            .functions
            .iter_mut()
            .find(|f| f.name == "relay")
            .expect("relay function");
        let before_len = relay_fn.blocks[0].ops.len();
        relay_fn.blocks[0]
            .ops
            .retain(|op| !matches!(op, PlanOpV2::CleanupParamOwner { .. }));
        assert!(relay_fn.blocks[0].ops.len() < before_len);
        assert!(validate_plan(&admitted, &missing_param_cleanup).is_err());

        // 5. Removing CleanupLocalOwner from demo fails Pass 2 MIR correspondence.
        let mut missing_cleanup = clean_plan;
        let demo_fn = &mut missing_cleanup.functions[0];
        let mut removed_cleanup = false;
        for b in &mut demo_fn.blocks {
            let prev = b.ops.len();
            b.ops
                .retain(|op| !matches!(op, PlanOpV2::CleanupLocalOwner { .. }));
            if b.ops.len() < prev {
                removed_cleanup = true;
                break;
            }
        }
        assert!(removed_cleanup);
        assert!(validate_plan(&admitted, &missing_cleanup).is_err());
    }

    // Verify Phase 1 of Issue #255: offline dual-backend (.ll and .c) emission
    // for NativeTarget::X86_64PcWindowsGnu across ordinary and linear Sensor
    // programs, byte-for-byte preservation of Linux defaults, strict ELF gating
    // of .note.GNU-stack and .previous, and fail-closed rejection of cross-wired
    // or unsupported target triples and LLVM datalayouts.
    #[test]
    fn win64_target_lowers_validates_emits_offline_llvm_and_c17_and_preserves_linux_byte_identity()
    {
        use super::abi::{
            NativeTarget, LLVM_DATALAYOUT_X86_64_LINUX_GNU, LLVM_DATALAYOUT_X86_64_WINDOWS_GNU,
            TARGET_TRIPLE_X86_64_LINUX_GNU, TARGET_TRIPLE_X86_64_WINDOWS_GNU,
        };
        use super::emit_c::emit_c17;
        use super::emit_llvm::emit_llvm_ir;
        use super::plan::lower_plan_for_target;
        use super::validate::ValidatedNativePlanV2;
        use super::{
            prepare_named_native_module_v2_for_target, prepare_native_module_v2_for_target,
        };

        let sentinel_src = include_str!("../../../examples/sentinel.bow");
        let sentinel_limits = AdmissionLimits {
            tokens: 2048,
            frontend_work: 10_000_000_000_000_000,
            working_storage: 1_073_741_824,
            diagnostic_storage: 4_194_304,
            ..AdmissionLimits::default()
        };
        let selection = Selection::sensor_demo(Scenario::Warning, Grants::ALL, &["monitor"])
            .expect("selection");
        let sentinel_exec =
            prepare_execution_with_profile(sentinel_src, sentinel_limits, &selection)
                .expect("prepare sentinel.bow");

        // 1. Default Linux preparation remains byte-identical to explicit Linux target.
        let default_mod =
            prepare_named_native_module_v2(&sentinel_exec, "monitor").expect("default linux");
        let explicit_linux = prepare_named_native_module_v2_for_target(
            &sentinel_exec,
            "monitor",
            NativeTarget::X86_64UnknownLinuxGnu,
        )
        .expect("explicit linux");
        assert_eq!(default_mod.target(), NativeTarget::X86_64UnknownLinuxGnu);
        assert_eq!(explicit_linux.target(), NativeTarget::X86_64UnknownLinuxGnu);
        assert_eq!(default_mod.plan(), explicit_linux.plan());

        let linux_ll = default_mod.emit_llvm_ir().expect("linux llvm ir");
        let linux_c = default_mod.emit_c17().expect("linux c17");
        assert_eq!(
            linux_ll,
            explicit_linux.emit_llvm_ir().expect("explicit linux ll")
        );
        assert_eq!(
            linux_c,
            explicit_linux.emit_c17().expect("explicit linux c")
        );
        assert!(linux_ll.contains(&format!(
            "target datalayout = \"{LLVM_DATALAYOUT_X86_64_LINUX_GNU}\""
        )));
        assert!(linux_ll.contains(&format!(
            "target triple = \"{TARGET_TRIPLE_X86_64_LINUX_GNU}\""
        )));
        assert!(
            linux_ll.contains("module asm \".section \\22.note.GNU-stack\\22,\\22\\22,@progbits\"")
        );
        assert!(linux_ll.contains("module asm \".previous\""));

        // 2. Win64 preparation stamps m:w datalayout and x86_64-pc-windows-gnu triple,
        //    omits BOTH ELF-only module asm lines, and emits valid zero-backtick C17.
        let monitor_id = sentinel_exec.entry("monitor").expect("monitor id");
        let win_by_id = prepare_native_module_v2_for_target(
            &sentinel_exec,
            monitor_id,
            NativeTarget::X86_64PcWindowsGnu,
        )
        .expect("win64 by id");
        let win_mod = prepare_named_native_module_v2_for_target(
            &sentinel_exec,
            "monitor",
            NativeTarget::X86_64PcWindowsGnu,
        )
        .expect("win64 by name");
        assert_eq!(win_mod.target(), NativeTarget::X86_64PcWindowsGnu);
        assert_eq!(win_by_id.plan(), win_mod.plan());
        assert_eq!(
            win_mod.plan().target_triple,
            TARGET_TRIPLE_X86_64_WINDOWS_GNU
        );
        assert_eq!(
            win_mod.plan().llvm_datalayout,
            LLVM_DATALAYOUT_X86_64_WINDOWS_GNU
        );

        let win_ll = win_mod.emit_llvm_ir().expect("win64 llvm ir");
        assert!(!win_ll.as_bytes().contains(&0x60));
        assert!(win_ll.contains(&format!(
            "target datalayout = \"{LLVM_DATALAYOUT_X86_64_WINDOWS_GNU}\""
        )));
        assert!(win_ll.contains(&format!(
            "target triple = \"{TARGET_TRIPLE_X86_64_WINDOWS_GNU}\""
        )));
        assert!(!win_ll.contains(".note.GNU-stack"));
        assert!(!win_ll.contains(".previous"));
        assert!(!win_ll.contains("module asm"));
        assert!(win_ll.contains("@bowfin_v2_module_meta = dllexport constant %BowfinModuleMetaV2"));

        let win_c = win_mod.emit_c17().expect("win64 c17");
        assert!(!win_c.as_bytes().contains(&0x60));
        assert!(win_c.contains("Target Triple  : x86_64-pc-windows-gnu"));
        assert!(win_c
            .contains("__declspec(dllexport) const BowfinModuleMetaV2 bowfin_v2_module_meta = {"));
        assert!(!win_c.contains("Target Triple  : x86_64-unknown-linux-gnu"));
        assert!(win_c.contains("Section 5: Root Invocation Thunk & Static Rodata Metadata Tables"));

        // Every plan table outside target_triple and llvm_datalayout matches Linux 1-to-1.
        assert_eq!(win_mod.plan().results, default_mod.plan().results);
        assert_eq!(win_mod.plan().records, default_mod.plan().records);
        assert_eq!(win_mod.plan().functions, default_mod.plan().functions);

        // 3. Cross-wired triple/datalayout pairs and unsupported triples fail closed
        //    across validate_plan, emit_llvm_ir, and emit_c17 with zero backticks.
        let admitted = admit_named_entry(&sentinel_exec, "monitor").expect("admit monitor");
        let base_win_plan =
            lower_plan_for_target(&admitted, NativeTarget::X86_64PcWindowsGnu).expect("lower win");
        assert!(validate_plan(&admitted, &base_win_plan).is_ok());

        let mut win_triple_linux_dl = base_win_plan.clone();
        win_triple_linux_dl.llvm_datalayout = LLVM_DATALAYOUT_X86_64_LINUX_GNU.to_owned();
        let val_err_1 = validate_plan(&admitted, &win_triple_linux_dl)
            .err()
            .expect("reject cross-wired Win64 triple with Linux datalayout");
        assert!(!val_err_1.to_string().as_bytes().contains(&0x60));
        let forged_1 =
            ValidatedNativePlanV2::forge_for_emitter_test(&sentinel_exec, &win_triple_linux_dl);
        let llvm_err_1 = emit_llvm_ir(&forged_1).unwrap_err();
        let c_err_1 = emit_c17(&forged_1).unwrap_err();
        assert!(llvm_err_1
            .to_string()
            .contains("unsupported LLVM datalayout"));
        assert!(c_err_1.to_string().contains("unsupported LLVM datalayout"));
        assert!(!llvm_err_1.to_string().as_bytes().contains(&0x60));
        assert!(!c_err_1.to_string().as_bytes().contains(&0x60));

        let mut linux_triple_win_dl = default_mod.plan().clone();
        linux_triple_win_dl.llvm_datalayout = LLVM_DATALAYOUT_X86_64_WINDOWS_GNU.to_owned();
        assert!(validate_plan(&admitted, &linux_triple_win_dl).is_err());
        let forged_2 =
            ValidatedNativePlanV2::forge_for_emitter_test(&sentinel_exec, &linux_triple_win_dl);
        assert!(emit_llvm_ir(&forged_2).is_err());
        assert!(emit_c17(&forged_2).is_err());

        let mut msvc_triple = base_win_plan;
        msvc_triple.target_triple = "x86_64-pc-windows-msvc".to_owned();
        assert!(validate_plan(&admitted, &msvc_triple).is_err());
        let forged_3 = ValidatedNativePlanV2::forge_for_emitter_test(&sentinel_exec, &msvc_triple);
        assert!(emit_llvm_ir(&forged_3)
            .unwrap_err()
            .to_string()
            .contains("unsupported target triple"));
        assert!(emit_c17(&forged_3)
            .unwrap_err()
            .to_string()
            .contains("unsupported target triple"));
    }

    // Audit every line of an emitted Direct LLVM IR module to verify that
    // pointer allocas, pointer loads, pointer stores, stack cleanup-frame
    // allocas, and pointer-only metadata global tables use the target's exact
    // pointer alignment (4 on 32-bit ARM AAPCS, 8 on 64-bit x86_64) while
    // 64-bit integer operations and BowfinRangeMetaV2 tables stay align 8.
    fn assert_llvm_ir_pointer_alignment(ir: &str, expected_ptr_align: u32, label: &str) {
        let forbidden_ptr_align = if expected_ptr_align == 4 { 8 } else { 4 };
        let mut saw_ptr_mem_op = false;
        for (line_no, raw_line) in ir.lines().enumerate() {
            let line = raw_line.trim();
            let is_ptr_mem_op = line.contains("= alloca ptr,")
                || line.contains("= load ptr,")
                || line.starts_with("store ptr ")
                || line.contains("= alloca %BowfinCleanupFrameV2,");
            let is_ptr_meta_global = line.starts_with("@bowfin_v2_rec_fields_")
                || line.starts_with("@bowfin_v2_records =")
                || line.starts_with("@bowfin_v2_functions =")
                || line.starts_with("@bowfin_v2_module_meta =");

            if is_ptr_mem_op || is_ptr_meta_global {
                if is_ptr_mem_op {
                    saw_ptr_mem_op = true;
                }
                let want_suffix = format!(", align {expected_ptr_align}");
                let bad_suffix = format!(", align {forbidden_ptr_align}");
                assert!(
                    line.ends_with(&want_suffix),
                    "{label} line {}: expected pointer alignment {expected_ptr_align}, got: {line}",
                    line_no + 1
                );
                assert!(
                    !line.ends_with(&bad_suffix),
                    "{label} line {}: forbidden pointer alignment {forbidden_ptr_align} in: {line}",
                    line_no + 1
                );
            }

            if line.starts_with("@bowfin_v2_ranges =")
                || line.contains("= alloca i64,")
                || line.contains("= load i64,")
                || line.starts_with("store i64 ")
            {
                assert!(
                    line.ends_with(", align 8"),
                    "{label} line {}: 64-bit integer storage must keep align 8 on AAPCS and x86_64: {line}",
                    line_no + 1
                );
            }
        }
        assert!(
            saw_ptr_mem_op || !ir.contains("alloca ptr"),
            "{label}: pointer operation scan invariant check"
        );
    }

    // Verify Target #3 Phase 1 offline Direct LLVM IR and Restricted C17
    // emission for NativeTarget::Thumbv7emNoneEabihf across all 38 eligible
    // corpus examples, a multi-reference parameter fixture, and sentinel.bow,
    // enforcing 4-byte AAPCS pointer alignment, freestanding .note.GNU-stack
    // omission, cross-wired triple/datalayout rejection, and x86_64 parity.
    #[test]
    fn cortex_m4f_target_emits_all_38_examples_enforces_4_byte_ptr_alignment_and_preserves_x86_64_parity(
    ) {
        use super::abi::{
            NativeTarget, LLVM_DATALAYOUT_THUMBV7EM_NONE_EABIHF, LLVM_DATALAYOUT_X86_64_LINUX_GNU,
            LLVM_DATALAYOUT_X86_64_WINDOWS_GNU, TARGET_TRIPLE_THUMBV7EM_NONE_EABIHF,
        };
        use super::driver::{admit_native_build_for_target, NativeBuildRequest, NativeOutputMode};
        use super::emit_c::emit_c17;
        use super::emit_llvm::emit_llvm_ir;
        use super::plan::lower_plan_for_target;
        use super::prepare_named_native_module_v2_for_target;
        use super::validate::ValidatedNativePlanV2;

        let examples_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root")
            .join("examples");
        assert_eq!(ELIGIBLE_EXAMPLE_SPECS.len(), 38);

        let scratch_dir = std::env::temp_dir().join(format!(
            "bowfin-cm4f-corpus-{}-{}",
            std::process::id(),
            ELIGIBLE_EXAMPLE_SPECS.len()
        ));
        let _ = fs::create_dir_all(&scratch_dir);
        let missing_llc = scratch_dir.join("missing-llc-18");
        let missing_gcc = scratch_dir.join("missing-arm-none-eabi-gcc");

        // 1. Emit offline --target thumbv7em-none-eabihf LLVM IR and C17 across
        //    all 38 eligible corpus examples (direct roots + full ordinary closures).
        let mut emitted_example_count = 0usize;
        for &(file_name, direct_roots, driver_suffix, expected_closure_fns) in
            ELIGIBLE_EXAMPLE_SPECS
        {
            let source = fs::read_to_string(examples_dir.join(file_name))
                .unwrap_or_else(|e| panic!("read {file_name}: {e}"));

            if !direct_roots.is_empty() {
                let direct_exec = prepare_example_executable(file_name, &source, direct_roots);
                for &root_name in direct_roots {
                    let prep = prepare_named_native_module_v2_for_target(
                        &direct_exec,
                        root_name,
                        NativeTarget::Thumbv7emNoneEabihf,
                    )
                    .unwrap_or_else(|e| panic!("{file_name}::{root_name} arm prepare: {e}"));
                    let ir = prep
                        .emit_llvm_ir()
                        .unwrap_or_else(|e| panic!("{file_name}::{root_name} arm llvm: {e}"));
                    let c17 = prep
                        .emit_c17()
                        .unwrap_or_else(|e| panic!("{file_name}::{root_name} arm c17: {e}"));
                    assert!(!ir.as_bytes().contains(&0x60));
                    assert!(!c17.as_bytes().contains(&0x60));
                    assert!(!c17.contains("__int128"));
                    assert!(!ir.contains(".note.GNU-stack"));
                    assert!(!ir.contains(".previous"));
                    assert_llvm_ir_pointer_alignment(
                        &ir,
                        4,
                        &format!("{file_name}::{root_name} (thumbv7em)"),
                    );
                }
            }

            let wrapped = format!("{source}\n{driver_suffix}\n");
            let executable = prepare_example_executable(file_name, &wrapped, &["__n2a_driver"]);
            let ll_out = scratch_dir.join(format!("{file_name}.ll"));
            let c_out = scratch_dir.join(format!("{file_name}.c"));

            let s_ll = admit_native_build_for_target(
                &executable,
                "__n2a_driver",
                NativeTarget::Thumbv7emNoneEabihf,
            )
            .unwrap_or_else(|e| panic!("admit {file_name} arm llvm: {e}"));
            assert_eq!(s_ll.target(), NativeTarget::Thumbv7emNoneEabihf);
            s_ll.finish(&NativeBuildRequest {
                mode: NativeOutputMode::EmitLlvmIr,
                output_path: ll_out.clone(),
                llc_override: Some(missing_llc.clone()),
                gcc_override: Some(missing_gcc.clone()),
            })
            .unwrap_or_else(|e| panic!("emit-llvm {file_name} arm: {e}"));

            let s_c = admit_native_build_for_target(
                &executable,
                "__n2a_driver",
                NativeTarget::Thumbv7emNoneEabihf,
            )
            .unwrap_or_else(|e| panic!("admit {file_name} arm c17: {e}"));
            s_c.finish(&NativeBuildRequest {
                mode: NativeOutputMode::EmitC17,
                output_path: c_out.clone(),
                llc_override: Some(missing_llc.clone()),
                gcc_override: Some(missing_gcc.clone()),
            })
            .unwrap_or_else(|e| panic!("emit-c {file_name} arm: {e}"));

            let ir_text = fs::read_to_string(&ll_out).expect("read arm .ll");
            let c_text = fs::read_to_string(&c_out).expect("read arm .c");
            assert!(!ir_text.as_bytes().contains(&0x60));
            assert!(!c_text.as_bytes().contains(&0x60));
            assert!(!c_text.contains("__int128"));
            assert!(ir_text.contains(&format!(
                "target datalayout = \"{LLVM_DATALAYOUT_THUMBV7EM_NONE_EABIHF}\""
            )));
            assert!(ir_text.contains(&format!(
                "target triple = \"{TARGET_TRIPLE_THUMBV7EM_NONE_EABIHF}\""
            )));
            assert!(!ir_text.contains(".note.GNU-stack"));
            assert!(!ir_text.contains(".previous"));
            assert!(!ir_text.contains("module asm"));
            assert!(!ir_text.contains("dllexport"));
            assert!(c_text.contains("Target Triple  : thumbv7em-none-eabihf"));
            assert_llvm_ir_pointer_alignment(&ir_text, 4, file_name);

            let prep_check = prepare_named_native_module_v2_for_target(
                &executable,
                "__n2a_driver",
                NativeTarget::Thumbv7emNoneEabihf,
            )
            .expect("prepare check");
            assert_eq!(prep_check.plan().functions.len(), expected_closure_fns);
            emitted_example_count += 1;
        }
        let _ = fs::remove_dir_all(&scratch_dir);
        assert_eq!(emitted_example_count, 38);

        // 2. Multi-reference parameter fixture exercising consecutive 4-byte ptr
        //    slots inside BowfinArgs_N (offsets 0, 4, 8 on 32-bit AAPCS vs 0, 8, 16
        //    on 64-bit x86_64) plus DerefRead, DerefWrite, ReadRefField, WriteRefField,
        //    and CheckedAdd/CheckedSub range math.
        let multi_ref_src = "// Multi-reference alignment and range math regression fixture.\n            type Small = range -50..150;\n            record Pair { left: Small, right: Small }\n            fn mk_small(v: Small) -> Small { return v; }\n            fn combine_refs(a: &Small, b: &mut Small, p: &mut Pair, flag: &mut bool) -> Small {\n                *flag = !(*flag);\n                p.right = p.left + *a;\n                *b = p.right - 5;\n                return *b;\n            }\n            fn demo() -> Small {\n                let a = mk_small(20);\n                let mut b = mk_small(10);\n                let mut p = Pair { left: 30, right: 0 };\n                let mut flag = false;\n                let out = combine_refs(&a, &mut b, &mut p, &mut flag);\n                if flag { return out; }\n                return b;\n            }\n";
        let multi_exec = prepare_execution(multi_ref_src, AdmissionLimits::default())
            .expect("prepare multi_ref");

        let linux_multi = prepare_named_native_module_v2_for_target(
            &multi_exec,
            "demo",
            NativeTarget::X86_64UnknownLinuxGnu,
        )
        .expect("linux multi_ref");
        let win_multi = prepare_named_native_module_v2_for_target(
            &multi_exec,
            "demo",
            NativeTarget::X86_64PcWindowsGnu,
        )
        .expect("win64 multi_ref");
        let arm_multi = prepare_named_native_module_v2_for_target(
            &multi_exec,
            "demo",
            NativeTarget::Thumbv7emNoneEabihf,
        )
        .expect("arm multi_ref");

        let linux_ir = linux_multi.emit_llvm_ir().expect("linux ir");
        let win_ir = win_multi.emit_llvm_ir().expect("win64 ir");
        let arm_ir = arm_multi.emit_llvm_ir().expect("arm ir");

        // Confirm x86_64 Linux and Win64 keep align 8 on every pointer op and
        // pointer metadata table, while 32-bit Cortex-M4F uses align 4 throughout.
        assert_llvm_ir_pointer_alignment(&linux_ir, 8, "multi_ref linux x86_64");
        assert_llvm_ir_pointer_alignment(&win_ir, 8, "multi_ref win64 x86_64");
        assert_llvm_ir_pointer_alignment(&arm_ir, 4, "multi_ref thumbv7em");
        assert!(arm_ir.contains("alloca ptr, align 4"));
        assert!(arm_ir.contains("load ptr, ptr"));
        assert!(!arm_ir.contains("alloca ptr, align 8"));
        assert!(linux_ir.contains("alloca ptr, align 8"));
        assert!(win_ir.contains("alloca ptr, align 8"));

        // Confirm x86_64 Linux and Win64 LLVM IR remain byte-identical outside
        // target header, hosted ELF .note.GNU-stack lines, and PE-COFF dllexport.
        let normalized_win_to_linux = win_ir
            .replacen(
                &format!("target datalayout = \"{LLVM_DATALAYOUT_X86_64_WINDOWS_GNU}\""),
                &format!("target datalayout = \"{LLVM_DATALAYOUT_X86_64_LINUX_GNU}\""),
                1,
            )
            .replacen(
                "target triple = \"x86_64-pc-windows-gnu\"\n\n",
                "target triple = \"x86_64-unknown-linux-gnu\"\n\nmodule asm \".section \\22.note.GNU-stack\\22,\\22\\22,@progbits\"\nmodule asm \".previous\"\n\n",
                1,
            )
            .replacen(
                "@bowfin_v2_module_meta = dllexport constant %BowfinModuleMetaV2",
                "@bowfin_v2_module_meta = constant %BowfinModuleMetaV2",
                1,
            );
        assert_eq!(normalized_win_to_linux, linux_ir);

        // Confirm C17 emission routes range ops through portable bowfin_i128_*
        // helpers and keeps Linux ELF and ARM freestanding ELF C17 identical
        // outside the Target Triple header banner line.
        let linux_c = linux_multi.emit_c17().expect("linux c17");
        let win_c = win_multi.emit_c17().expect("win64 c17");
        let arm_c = arm_multi.emit_c17().expect("arm c17");
        for (lbl, c_src) in [("linux", &linux_c), ("win64", &win_c), ("arm", &arm_c)] {
            assert!(!c_src.as_bytes().contains(&0x60), "{lbl} backtick check");
            assert!(!c_src.contains("__int128"), "{lbl} raw __int128 check");
            assert!(c_src.contains("bowfin_i128_from_i64("), "{lbl} from_i64");
            assert!(c_src.contains("bowfin_i128_add("), "{lbl} add");
            assert!(c_src.contains("bowfin_i128_sub("), "{lbl} sub");
            assert!(c_src.contains("bowfin_i128_cmp("), "{lbl} cmp");
            assert!(c_src.contains("bowfin_i128_lo("), "{lbl} lo");
            assert!(c_src.contains("bowfin_i128_hi("), "{lbl} hi");
            assert!(c_src.contains("bowfin_i128_to_i64("), "{lbl} to_i64");
        }
        assert_eq!(
            arm_c.replacen(
                "Target Triple  : thumbv7em-none-eabihf",
                "Target Triple  : x86_64-unknown-linux-gnu",
                1
            ),
            linux_c
        );
        assert!(win_c.contains("#define BOWFIN_V2_DEFINING_MODULE_META 1"));
        assert!(win_c
            .contains("__declspec(dllexport) const BowfinModuleMetaV2 bowfin_v2_module_meta = {"));

        // 3. Sentinel custody frames (cleanup_frame + TrustedRead ptr load) also
        //    use align 4 on Cortex-M4F and align 8 on Linux/Win64.
        let sentinel_src = include_str!("../../../examples/sentinel.bow");
        let sentinel_limits = AdmissionLimits {
            tokens: 2048,
            frontend_work: 10_000_000_000_000_000,
            working_storage: 1_073_741_824,
            diagnostic_storage: 4_194_304,
            ..AdmissionLimits::default()
        };
        let selection = Selection::sensor_demo(Scenario::Warning, Grants::ALL, &["monitor"])
            .expect("selection");
        let sentinel_exec =
            prepare_execution_with_profile(sentinel_src, sentinel_limits, &selection)
                .expect("prepare sentinel");
        let arm_sentinel = prepare_named_native_module_v2_for_target(
            &sentinel_exec,
            "monitor",
            NativeTarget::Thumbv7emNoneEabihf,
        )
        .expect("arm sentinel");
        let arm_sentinel_ir = arm_sentinel.emit_llvm_ir().expect("arm sentinel ir");
        assert!(arm_sentinel_ir.contains("%cleanup_frame = alloca %BowfinCleanupFrameV2, align 4"));
        assert_llvm_ir_pointer_alignment(&arm_sentinel_ir, 4, "sentinel.bow thumbv7em");

        // 4. Cross-wired Cortex-M4F triple / datalayout combinations fail closed.
        let admitted = admit_named_entry(&multi_exec, "demo").expect("admit multi_ref");
        let mut bad_arm_dl =
            lower_plan_for_target(&admitted, NativeTarget::Thumbv7emNoneEabihf).expect("lower arm");
        bad_arm_dl.llvm_datalayout = LLVM_DATALAYOUT_X86_64_LINUX_GNU.to_owned();
        assert!(validate_plan(&admitted, &bad_arm_dl).is_err());
        let forged = ValidatedNativePlanV2::forge_for_emitter_test(&multi_exec, &bad_arm_dl);
        assert!(emit_llvm_ir(&forged).is_err());
        assert!(emit_c17(&forged).is_err());
    }
}
