//! BED-038 Stage N2A production native lowering and codegen (`native_v2`).
//!
//! - [`abi`]: Frozen Stage N2.0 `BowfinAbiV2` status codes, custody-ready
//!   `BowfinExecCtx`, static stop/call-site descriptors, and opaque Stage N2B
//!   `BowfinResourceHandleV2`.
//! - [`admit`]: Transitive fail-closed Stage N2A MIR admission over approved
//!   [`CheckedExecutable`] closures.
//! - [`plan`]: Concrete ANF [`NativePlanV2`] lowering with explicit written
//!   evaluation order, short-circuit diamonds, and fuel/depth/range-trap sites.
//! - [`validate`]: Two-pass SSA-dominance/type-soundness and 1-to-1 MIR cursor
//!   correspondence validator minting [`ValidatedNativePlanV2`].
//! - [`emit_llvm`]: Program-specific Direct LLVM IR (`-O0`) emitter over
//!   [`ValidatedNativePlanV2`] (`x86_64-unknown-linux-gnu`, `.note.GNU-stack`,
//!   zero raw `libc` symbols).
//! - [`emit_c`]: Program-specific Restricted C17 (`-O0`) emitter over
//!   [`ValidatedNativePlanV2`] (authentic `gcc`, zero raw `libc` symbols).
//!
//! Stage N1 (`compiler/execution/native/`) remains untouched alongside this
//! module tree as an immutable regression witness.

pub(in crate::execution) mod abi;
pub(in crate::execution) mod admit;
pub(in crate::execution) mod driver;
pub(in crate::execution) mod emit_c;
pub(in crate::execution) mod emit_llvm;
pub(in crate::execution) mod plan;
pub(in crate::execution) mod validate;

use std::fmt;

use crate::execution::{CheckedExecutable, ExecutionError};
use crate::hir::FunctionId;

use self::admit::{admit_entry, AdmittedProgramV2, NativeAdmitError};
use self::emit_c::{emit_c17, CEmitErrorV2};
use self::emit_llvm::{emit_llvm_ir, LlvmEmitErrorV2};
use self::plan::{lower_plan, NativePlanV2};
use self::validate::{validate_plan, PlanValidationError, ValidatedNativePlanV2};

/// Embedded `bowfin_rt_v2.h` freestanding ABI header staged by the Stage N2A
/// native toolchain driver and 3-way differential verification harness.
pub(in crate::execution) const BOWFIN_RT_V2_H: &str = include_str!("bowfin_rt_v2.h");

/// Embedded `bowfin_rt_v2.c` replaceable host runtime adapter staged by the
/// Stage N2A native toolchain driver and 3-way differential verification harness.
pub(in crate::execution) const BOWFIN_RT_V2_C: &str = include_str!("bowfin_rt_v2.c");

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

/// Owned bundle pairing an `AdmittedProgramV2` and its lowered `NativePlanV2`
/// after passing 1-to-1 MIR validation. Consumed by `driver` and CLI `bowfin build`.
pub(in crate::execution) struct PreparedNativeModuleV2<'a> {
    admitted: AdmittedProgramV2<'a>,
    plan: NativePlanV2,
}

impl<'a> PreparedNativeModuleV2<'a> {
    pub(in crate::execution) fn admitted(&self) -> &AdmittedProgramV2<'a> {
        &self.admitted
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

pub(in crate::execution) fn prepare_native_module_v2(
    executable: &CheckedExecutable,
    entry: FunctionId,
) -> Result<PreparedNativeModuleV2<'_>, NativePrepareErrorV2> {
    let admitted = admit_entry(executable, entry).map_err(NativePrepareErrorV2::Admit)?;
    let plan = lower_plan(&admitted).map_err(NativePrepareErrorV2::Lower)?;
    let _ = validate_plan(&admitted, &plan).map_err(NativePrepareErrorV2::Validate)?;
    Ok(PreparedNativeModuleV2 { admitted, plan })
}

pub(in crate::execution) fn prepare_named_native_module_v2<'a>(
    executable: &'a CheckedExecutable,
    entry_name: &str,
) -> Result<PreparedNativeModuleV2<'a>, NativePrepareErrorV2> {
    let entry = executable
        .entry(entry_name)
        .map_err(|e| NativePrepareErrorV2::Admit(NativeAdmitError::Entry(e)))?;
    prepare_native_module_v2(executable, entry)
}

#[cfg(test)]
mod differential_tests;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::mem::{align_of, offset_of, size_of};
    use std::path::Path;

    use crate::execution::{
        prepare_execution, prepare_execution_with_profile, AdmissionLimits, ExecutionLimits,
    };
    use crate::hir::RangeTypeId;
    use crate::trusted::{Grants, Scenario, Selection};

    use super::abi::{
        args_type_symbol, function_symbol, reconstruct_trap_value, ret_type_symbol,
        split_trap_value, BowfinCallSiteV2, BowfinExecCtx, BowfinResourceHandleV2, BowfinStatus,
        BowfinStopSiteV2, BOWFIN_ABI_V2_VERSION, LLVM_DATALAYOUT_X86_64_LINUX_GNU, NO_RANGE_ID,
        NO_SITE_ID, TARGET_TRIPLE_X86_64_LINUX_GNU, TRACE_CALL_SITES_CAPACITY,
    };
    use super::admit::{admit_named_entry, NativeAdmitError, RejectionReason};
    use super::plan::{lower_plan, PlanBlockV2, PlanOpV2, PlanTerminatorV2, StopSiteId, TempId};
    use super::validate::validate_plan;
    use super::{prepare_named_native_module_v2, prepare_native_module_v2, NativePrepareErrorV2};

    const STAGE_N1_FIXTURE: &str = include_str!("../../tests/bed_038_n1_data/computational.bow");

    #[test]
    fn abi_status_codes_and_roundtrip_match_frozen_n2_0_contract() {
        assert_eq!(BOWFIN_ABI_V2_VERSION, 2);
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
            assert_eq!(offset_of!(BowfinExecCtx, reserved_flags), 348);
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
                .unwrap_or_else(|e| panic!("prepare_native_module_v2 `{root_name}`: {e}"));
            let prepared = prepare_named_native_module_v2(&executable, root_name)
                .unwrap_or_else(|e| panic!("failed on Stage N1 root `{root_name}`: {e}"));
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
                // `seed()` constructs `State { left: 64, x: 10 }` while `State` declares `{ x, left }`.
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
                    "written initializer order must evaluate `left: 64` before `x: 10`"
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
                // Declaration order puts `x` (second evaluated temp) before `left` (first evaluated temp).
                assert!(construct[0].1 .0 > construct[1].1 .0);
            }

            if root_name == "short" {
                // `short()` lowers `false && (step(999) == 0)` into a 4-block short-circuit diamond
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

    // (filename, direct_zero_arg_roots, driver_exercising_all_ordinary_fns, expected_total_ordinary_fns)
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

    #[test]
    fn all_31_eligible_examples_admit_lower_and_validate_with_complete_filesystem_census() {
        let examples_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root")
            .join("examples");
        let eligible_specs = ELIGIBLE_EXAMPLE_SPECS;

        assert_eq!(eligible_specs.len(), 31);

        // Verify exact filesystem partition of `examples/*.bow` so no eligible file can be missed.
        let known_verified_only: BTreeSet<&str> =
            ["battery.bow", "battery_ok.bow"].into_iter().collect();
        let known_deferred_n2b: BTreeSet<&str> = [
            "effects.bow",
            "explicit_effects.bow",
            "owned_replacement.bow",
            "result_handling.bow",
            "result_propagation.bow",
            "sensor_finish.bow",
            "sentinel.bow",
            "trusted_sensor.bow",
        ]
        .into_iter()
        .collect();
        let eligible_names: BTreeSet<&str> =
            eligible_specs.iter().map(|(name, ..)| *name).collect();
        assert_eq!(eligible_names.len(), 31);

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
                || known_deferred_n2b.contains(file_name.as_str())
            {
                continue;
            }
            actual_eligible_on_disk.insert(file_name);
        }
        let expected_on_disk: BTreeSet<String> =
            eligible_names.iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(
            actual_eligible_on_disk, expected_on_disk,
            "examples/ directory partition drifted from the 31-file Stage N2A census"
        );

        // Execute full admission + ANF lowering + 1-to-1 validation on all 31 eligible files.
        for &(file_name, direct_roots, driver_suffix, expected_closure_fns) in eligible_specs {
            let source = fs::read_to_string(examples_dir.join(file_name))
                .unwrap_or_else(|e| panic!("read {file_name}: {e}"));

            if !direct_roots.is_empty() {
                let executable = prepare_execution(&source, AdmissionLimits::default())
                    .unwrap_or_else(|e| panic!("prepare direct {file_name}: {e}"));
                for &root_name in direct_roots {
                    let prepared = prepare_named_native_module_v2(&executable, root_name)
                        .unwrap_or_else(|e| {
                            panic!("direct root `{root_name}` in {file_name} failed: {e}")
                        });
                    prepared
                        .validated()
                        .unwrap_or_else(|e| panic!("re-validate {file_name}::{root_name}: {e}"));
                }
            }

            let wrapped = format!("{source}\n{driver_suffix}\n");
            let executable = prepare_execution(&wrapped, AdmissionLimits::default())
                .unwrap_or_else(|e| panic!("prepare wrapped {file_name}: {e}"));
            let prepared = prepare_named_native_module_v2(&executable, "__n2a_driver")
                .unwrap_or_else(|e| panic!("wrapped `{file_name}` failed N2A-1 pipeline: {e}"));
            let validated = prepared.validated().expect("validated");
            assert_eq!(
                validated.plan().functions.len(),
                expected_closure_fns,
                "wrapped `{file_name}` closure must cover every ordinary function in the file"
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
            prepare_named_native_module_v2(&executable, "entry").expect("N2A-1 pipeline");
        let validated = prepared.validated().expect("1-to-1 validation");
        assert_eq!(validated.plan().functions.len(), 4);
    }

    #[test]
    fn negative_owned_replacement_example_fails_closed_with_replace_owned() {
        let source = include_str!("../../../examples/owned_replacement.bow");
        let executable =
            prepare_execution(source, AdmissionLimits::default()).expect("owned_replacement HIR");
        let Err(NativePrepareErrorV2::Admit(NativeAdmitError::Rejected(report))) =
            prepare_named_native_module_v2(&executable, "demo")
        else {
            panic!("examples/owned_replacement.bow must fail closed in Stage N2A");
        };
        assert_eq!(report.primary().reason, RejectionReason::ReplaceOwned);
        assert!(!report.sites().is_empty());
        assert!(!report.truncated());
        assert!(report.has_reason(RejectionReason::ReplaceOwned));
        assert!(report.has_reason(RejectionReason::CleanupFlowPresent));
    }

    #[test]
    fn negative_result_examples_fail_closed_with_result_reasons() {
        let handling = include_str!("../../../examples/result_handling.bow");
        let exec_handling =
            prepare_execution(handling, AdmissionLimits::default()).expect("result_handling");
        let Err(NativeAdmitError::Rejected(rep_handling)) =
            admit_named_entry(&exec_handling, "demo")
        else {
            panic!("result_handling.bow must reject");
        };
        assert!(rep_handling.has_reason(RejectionReason::ResultType));
        assert!(rep_handling.has_reason(RejectionReason::ResultConstruct));
        assert!(rep_handling.has_reason(RejectionReason::MatchTerminator));
        assert!(rep_handling.has_reason(RejectionReason::BindResult));

        let propagation = include_str!("../../../examples/result_propagation.bow");
        let exec_prop =
            prepare_execution(propagation, AdmissionLimits::default()).expect("result_propagation");
        let Err(NativeAdmitError::Rejected(rep_prop)) = admit_named_entry(&exec_prop, "demo")
        else {
            panic!("result_propagation.bow must reject");
        };
        assert!(rep_prop.has_reason(RejectionReason::ResultType));
        assert!(rep_prop.has_reason(RejectionReason::ResultConstruct));
        assert!(rep_prop.has_reason(RejectionReason::PropagateTerminator));
        assert!(rep_prop.has_reason(RejectionReason::ForwardErrorTerminator));
    }

    #[test]
    fn negative_effectful_and_resource_sensor_examples_fail_closed() {
        // 1. `examples/explicit_effects.bow` (pure effectful ordinary functions).
        let explicit_effects = include_str!("../../../examples/explicit_effects.bow");
        let exec_eff = prepare_execution(explicit_effects, AdmissionLimits::default())
            .expect("explicit_effects");
        let Err(NativeAdmitError::Rejected(rep_eff)) = admit_named_entry(&exec_eff, "demo") else {
            panic!("explicit_effects.bow must reject");
        };
        assert_eq!(rep_eff.primary().reason, RejectionReason::NonEmptyEffects);

        // 2. `examples/trusted_sensor.bow` (Resource `Sensor` + `TrustedCall` + `Result` + `effects io`).
        let trusted_sensor = include_str!("../../../examples/trusted_sensor.bow");
        let sel_sample =
            Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["sample"]).unwrap();
        let exec_sensor =
            prepare_execution_with_profile(trusted_sensor, AdmissionLimits::default(), &sel_sample)
                .expect("trusted_sensor");
        let Err(NativeAdmitError::Rejected(rep_sensor)) = admit_named_entry(&exec_sensor, "sample")
        else {
            panic!("trusted_sensor.bow must reject");
        };
        assert!(rep_sensor.has_reason(RejectionReason::NonEmptyEffects));
        assert!(rep_sensor.has_reason(RejectionReason::ResourceType));
        assert!(rep_sensor.has_reason(RejectionReason::ResultType));
        assert!(rep_sensor.has_reason(RejectionReason::TrustedCall));
        assert!(rep_sensor.has_reason(RejectionReason::PropagateTerminator));
        assert!(rep_sensor.has_reason(RejectionReason::TrustedProfile));
        assert!(rep_sensor.has_reason(RejectionReason::CleanupFlowPresent));
        assert!(rep_sensor.has_reason(RejectionReason::TemporariesFlowPresent));

        // 3. `examples/sensor_finish.bow`.
        let sensor_finish = include_str!("../../../examples/sensor_finish.bow");
        let exec_finish =
            prepare_execution_with_profile(sensor_finish, AdmissionLimits::default(), &sel_sample)
                .expect("sensor_finish");
        let Err(NativeAdmitError::Rejected(rep_finish)) = admit_named_entry(&exec_finish, "sample")
        else {
            panic!("sensor_finish.bow must reject");
        };
        assert!(rep_finish.has_reason(RejectionReason::ResourceType));
        assert!(rep_finish.has_reason(RejectionReason::TrustedCall));

        // 4. `examples/sentinel.bow` (full Sentinel 0 application).
        let sentinel = include_str!("../../../examples/sentinel.bow");
        let sentinel_limits = AdmissionLimits {
            tokens: 2048,
            frontend_work: 10_000_000_000_000_000,
            working_storage: 1_073_741_824,
            diagnostic_storage: 4_194_304,
            ..AdmissionLimits::default()
        };
        let sel_monitor = Selection::sensor_demo(Scenario::Warning, Grants::ALL, &["monitor"])
            .unwrap()
            .with_sensor_limit(2)
            .unwrap();
        let exec_sentinel = prepare_execution_with_profile(sentinel, sentinel_limits, &sel_monitor)
            .expect("sentinel");
        let Err(NativeAdmitError::Rejected(rep_sentinel)) =
            admit_named_entry(&exec_sentinel, "monitor")
        else {
            panic!("sentinel.bow must reject");
        };
        assert!(rep_sentinel.has_reason(RejectionReason::NonEmptyEffects));
        assert!(rep_sentinel.has_reason(RejectionReason::ResourceType));
        assert!(rep_sentinel.has_reason(RejectionReason::ResultType));
        assert!(rep_sentinel.has_reason(RejectionReason::TrustedCall));
        assert!(rep_sentinel.has_reason(RejectionReason::MatchTerminator));
        assert!(rep_sentinel.has_reason(RejectionReason::BindResult));
        assert!(rep_sentinel.has_reason(RejectionReason::TrustedProfile));
    }

    #[test]
    fn negative_unreached_dead_branch_callee_still_fails_closed() {
        // Dead branch calling a function that performs `ReplaceOwned` must reject
        // even though the callee is dynamically unreachable at runtime.
        let dead_replace = r#"
type Percent = range 0..100;
record Boxed { v: Percent }
fn dead_callee() -> Boxed {
    let mut b = Boxed { v: 1 };
    b = Boxed { v: 2 };
    return b;
}
fn root() -> bool {
    if false {
        let unused = dead_callee();
        return unused.v == 2;
    }
    return true;
}
"#;
        let exec = prepare_execution(dead_replace, AdmissionLimits::default()).unwrap();
        let Err(NativeAdmitError::Rejected(rep)) = admit_named_entry(&exec, "root") else {
            panic!("unreached ReplaceOwned callee must still fail closed");
        };
        assert!(rep.has_reason(RejectionReason::ReplaceOwned));
        assert!(rep.has_reason(RejectionReason::CleanupFlowPresent));

        // Verified root or parameterized root fails closed at `Entry`.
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
        bad_abi.abi_version = 1;
        assert!(validate_plan(&admitted, &bad_abi).is_err());

        // 2. Target triple mismatch.
        let mut bad_triple = clean_plan.clone();
        bad_triple.target_triple = "x86_64-pc-linux-gnu".to_owned();
        assert!(validate_plan(&admitted, &bad_triple).is_err());

        // 3. Altered fuel charge units (`1 -> 2`).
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

        // 5. Altered expression depth (`depth + 1`).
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

        // 6. Swapped `CheckedSub` operands in `step`.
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

        // 7. Swapped `ConstructRecord` field values in `seed`.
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
            terminator: PlanTerminatorV2::ReturnValue { value: TempId(0) },
        });
        let dead_err = validate_plan(&admitted, &injected_block)
            .err()
            .expect("Pass 1 must reject unreachable PlanBlockV2");
        assert_eq!(dead_err.message, "unreachable PlanBlockV2 in function CFG");

        // 10. Unreferenced extra row in `stop_sites` and corrupted coordinate in `stop_sites`.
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

        // 1. N2A1-M02 Pass 1: mutating a mutable Record local's initializer WriteLocal to
        // `is_init: false` must be rejected in Pass 1 because Stage N2A allows non-init
        // WriteLocal reassignment strictly on `Bool | Range(_)`.
        let mut bad_record_reassign = clean_plan.clone();
        let rec_local_id = bad_record_reassign.functions[0]
            .locals
            .iter()
            .find(|l| matches!(l.ty, super::plan::PlanTypeV2::Record(_)))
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
            "WriteLocal reassignment requires Bool or Range local in Stage N2A"
        );

        // 2. N2A1-M03 `call_sites` bounds and table integrity mutations.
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

        // 3a. Injecting fuel charge into short-circuit bypass arm must fail Pass 2.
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

        // 3b. Out-of-bounds ShortCircuitSlotId in WriteShortCircuitSlot must fail Pass 1.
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

        // 3c. Omitting WriteShortCircuitSlot on one arm of the diamond breaks must-def at join.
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

        // 3d. Writing the wrong ShortCircuitSlotId on the RHS arm while keeping the bypass arm's
        // slot id breaks both join dominance and Pass 2 diamond correspondence.
        assert!(clean_plan.functions[0].short_circuit_slots.len() >= 2);
        let mut sc_mismatched_slot = clean_plan.clone();
        if let PlanOpV2::WriteShortCircuitSlot { slot, .. } =
            &mut sc_mismatched_slot.functions[0].blocks[sc_arm_idx].ops[1]
        {
            *slot = super::plan::ShortCircuitSlotId(if slot.0 == 0 { 1 } else { 0 });
        }
        assert!(validate_plan(&admitted, &sc_mismatched_slot).is_err());

        // 4. N2A1-M03 intra-loop TempId use-before-def and back-edge non-dominance.
        // Locate the `c = bump(c)` block inside the while-loop latch (`CallValue` to `bump`
        // followed by `WriteLocal` to `c` and `Goto` back to the while header).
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

        // 4a. Same-block lexical use-before-def inside the loop latch: pass `call_dst_temp`
        // as an argument to `CallValue` before `CallValue` defines `call_dst_temp`.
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

        // 4b. Loop-carried back-edge use-before-def: make a CompareNumeric in the loop header
        // read `call_dst_temp` (defined only in the loop latch across the back-edge).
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
}
