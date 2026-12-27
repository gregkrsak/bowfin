//! Independent 1-to-1 structural and semantic validator for NativePlanV2
//! against the original approved CheckedExecutable and MirFunction closure.
//!
//! Only validate_plan can mint a ValidatedNativePlanV2 seal. Validation
//! performs two distinct passes:
//! 1. Low-level ABI, metadata-table, trusted sensor-demo profile and
//!    invocation-table, topological Result layout, 4096-byte root-return
//!    ceiling, lexical and parameter cleanup scope table, SSA single-definition
//!    and dominance checks across TempId, ShortCircuitSlotId,
//!    ResultScrutineeSlotId, and TempRegionCounterId, plus instruction and
//!    terminator type soundness.
//! 2. An independent 1-to-1 cursor walk over the original approved MIR
//!    verifying exact operation order, written argument and field-initializer
//!    evaluation order, fuel, depth, and range-trap sites, Stage N2B-2a linear
//!    Resource moves, lexical and parameter cleanup::Flow schedules, temporary
//!    region accounting, sensor-demo TrustedCall operations, short-circuit
//!    diamonds, Result dispatch and propagation, and zero orphaned or injected
//!    ANF blocks or instructions (Issue #117 Section 4.3 and Section 5.2).

use std::fmt;

use crate::execution::{CheckedExecutable, ExecutionError};
use crate::hir::{
    self, BinaryOp, BorrowKind, ExprKind, ExprType, FieldId, FunctionId, LocalId, ParameterType,
    Place, RangeTypeId, RecordId, ReferentType, ResultTag, ResultTypeId, TypedExpr, UnaryOp,
    ValueType,
};
use crate::lexer::Span;
use crate::mir::temporaries::{Destination as TempDestination, Flow as TempFlow, Point, SiteId};
use crate::mir::{BasicBlockId, MirFunction, Statement, Terminator};
use crate::trusted::{Binding, PROFILE as SENSOR_DEMO_PROFILE_V1};

use super::abi::{
    args_type_symbol, compute_result_abi_layout, encode_grants_mask, encode_sensor_scenario,
    encode_trusted_binding, function_symbol, result_type_symbol, ret_type_symbol, BowfinCallSiteV2,
    BowfinStopSiteV2, NativeTarget, BOWFIN_ABI_V2_VERSION, MAX_ROOT_RET_BYTES, NO_RANGE_ID,
    NO_SITE_ID,
};
use super::admit::AdmittedProgramV2;
use super::plan::{
    plan_type_is_resource_bearing, CallSiteId, NativePlanV2, NumericCmpOp, PlanBlockId,
    PlanFunctionV2, PlanOpV2, PlanTerminatorV2, PlanTypeV2, ResultScrutineeSlotId,
    ShortCircuitSlotId, StopSiteId, TempId, TempRegionCounterId,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanValidationError {
    pub(in crate::execution) function: Option<FunctionId>,
    pub(in crate::execution) block: Option<PlanBlockId>,
    pub(in crate::execution) message: &'static str,
}

impl PlanValidationError {
    fn new(
        function: Option<FunctionId>,
        block: Option<PlanBlockId>,
        message: &'static str,
    ) -> Self {
        Self {
            function,
            block,
            message,
        }
    }
}

impl fmt::Display for PlanValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.function, self.block) {
            (Some(fn_id), Some(bb_id)) => write!(
                f,
                "NativePlanV2 validation failed in fn {} plan_bb {}: {}",
                fn_id.0, bb_id.0, self.message
            ),
            (Some(fn_id), None) => write!(
                f,
                "NativePlanV2 validation failed in fn {}: {}",
                fn_id.0, self.message
            ),
            _ => write!(f, "NativePlanV2 validation failed: {}", self.message),
        }
    }
}

impl From<ExecutionError> for PlanValidationError {
    fn from(_: ExecutionError) -> Self {
        Self::new(
            None,
            None,
            "underlying CheckedExecutable approval validation failed",
        )
    }
}

/// Sealed witness proving plan has been verified 1-to-1 against admitted.
pub(in crate::execution) struct ValidatedNativePlanV2<'p, 'a> {
    executable: &'a CheckedExecutable,
    plan: &'p NativePlanV2,
}

impl<'p, 'a> ValidatedNativePlanV2<'p, 'a> {
    pub(in crate::execution) fn executable(&self) -> &'a CheckedExecutable {
        self.executable
    }

    pub(in crate::execution) fn plan(&self) -> &'p NativePlanV2 {
        self.plan
    }

    #[cfg(test)]
    pub(super) fn forge_for_emitter_test(
        executable: &'a CheckedExecutable,
        plan: &'p NativePlanV2,
    ) -> Self {
        Self { executable, plan }
    }
}

pub(in crate::execution) fn validate_plan<'p, 'a>(
    admitted: &AdmittedProgramV2<'a>,
    plan: &'p NativePlanV2,
) -> Result<ValidatedNativePlanV2<'p, 'a>, PlanValidationError> {
    let executable = admitted.executable();
    executable.validate()?;
    admitted.contract().validate()?;

    if plan.abi_version != BOWFIN_ABI_V2_VERSION {
        return Err(PlanValidationError::new(
            None,
            None,
            "mismatched BowfinAbiV2 version",
        ));
    }
    // Resolve plan.target_triple through the closed NativeTarget descriptor and
    // require plan.llvm_datalayout to match that exact target's verified LLVM
    // 18.1.7 datalayout string so unknown triples and cross-wired pairs fail closed.
    let Some(target) = NativeTarget::from_triple(&plan.target_triple) else {
        return Err(PlanValidationError::new(
            None,
            None,
            "mismatched target triple",
        ));
    };
    if plan.llvm_datalayout != target.llvm_datalayout() {
        return Err(PlanValidationError::new(
            None,
            None,
            "mismatched LLVM datalayout",
        ));
    }

    let closure = admitted.contract().functions();
    if plan.root.entry != admitted.entry() || closure.first().copied() != Some(plan.root.entry) {
        return Err(PlanValidationError::new(
            None,
            None,
            "mismatched root entry FunctionId",
        ));
    }

    if plan.functions.len() != closure.len() {
        return Err(PlanValidationError::new(
            None,
            None,
            "plan function count does not match Contract closure",
        ));
    }

    validate_schema_tables(executable, closure, plan)?;
    validate_root_preflight(executable, plan)?;

    let mut used_stop_sites = vec![false; plan.stop_sites.len()];
    let mut used_call_sites = vec![false; plan.call_sites.len()];
    used_stop_sites[plan.root.fuel_site.0 as usize] = true;
    used_stop_sites[plan.root.call_depth_site.0 as usize] = true;
    used_call_sites[plan.root.call_site.0 as usize] = true;

    for (plan_fn, &expected_id) in plan.functions.iter().zip(closure.iter()) {
        if plan_fn.id != expected_id {
            return Err(PlanValidationError::new(
                Some(plan_fn.id),
                None,
                "plan function ordering differs from Contract closure",
            ));
        }
        validate_function_soundness(executable, closure, plan, plan_fn)?;
        let mir_fn = executable.function(expected_id)?;
        validate_function_mir_correspondence(
            executable,
            plan,
            plan_fn,
            mir_fn,
            &mut used_stop_sites,
            &mut used_call_sites,
        )?;
    }

    if used_stop_sites.contains(&false) {
        return Err(PlanValidationError::new(
            None,
            None,
            "unreferenced row in plan.stop_sites",
        ));
    }
    if used_call_sites.contains(&false) {
        return Err(PlanValidationError::new(
            None,
            None,
            "unreferenced row in plan.call_sites",
        ));
    }

    Ok(ValidatedNativePlanV2 { executable, plan })
}

// Compute the BowfinAbiV2 x86_64 (byte_size, align) of an owned non-reference
// PlanTypeV2 (identical across SysV LP64 and Win64 LLP64 fixed-width types)
// using already-validated plan.trusted_profile, plan.ranges, plan.records, and
// earlier topological entries in plan.results[..before_res_idx].
fn compute_plan_owned_layout(
    plan: &NativePlanV2,
    ty: PlanTypeV2,
    before_res_idx: usize,
) -> Option<(u32, u32)> {
    match ty {
        PlanTypeV2::Bool => Some((1, 1)),
        PlanTypeV2::Range(rid) => plan.ranges.iter().any(|r| r.id == rid).then_some((8, 8)),
        PlanTypeV2::Record(rec_id) => {
            let rec = plan.records.iter().find(|r| r.id == rec_id)?;
            let bytes = u32::try_from(rec.fields.len().checked_mul(8)?).ok()?;
            (bytes > 0 && bytes <= MAX_ROOT_RET_BYTES).then_some((bytes, 8))
        }
        PlanTypeV2::Resource(res_ty) => plan
            .trusted_profile
            .as_ref()
            .is_some_and(|tp| tp.sensor_type == res_ty)
            .then_some((8, 8)),
        PlanTypeV2::Result(res_id) => {
            let decl = plan.results[..before_res_idx]
                .iter()
                .find(|r| r.id == res_id)?;
            Some((decl.byte_size, decl.align))
        }
        PlanTypeV2::IntLiteral | PlanTypeV2::SharedRef(_) | PlanTypeV2::MutableRef(_) => None,
    }
}

fn validate_trusted_profile_table(
    executable: &CheckedExecutable,
    closure: &[FunctionId],
    plan: &NativePlanV2,
) -> Result<(), PlanValidationError> {
    match (&executable.trusted, &plan.trusted_profile) {
        (None, None) => Ok(()),
        (Some(_), None) | (None, Some(_)) => Err(PlanValidationError::new(
            None,
            None,
            "plan.trusted_profile presence disagrees with CheckedExecutable",
        )),
        (Some(approved), Some(tp)) => {
            if SENSOR_DEMO_PROFILE_V1 != "bowfin.sensor-demo.profile.v1"
                || executable.program.trusted.as_ref() != Some(&approved.catalog)
                || approved.catalog.validate(&executable.program).is_err()
            {
                return Err(PlanValidationError::new(
                    None,
                    None,
                    "unsupported trusted profile in plan.trusted_profile",
                ));
            }
            if tp.sensor_type != approved.catalog.sensor
                || tp.default_scenario
                    != encode_sensor_scenario(approved.catalog.selection.scenario())
                || tp.default_grants_mask != encode_grants_mask(approved.catalog.selection.grants())
                || tp.default_sensor_limit as usize != approved.catalog.selection.sensor_limit()
                || !(1..=1024).contains(&tp.default_sensor_limit)
                || tp.program_trusted_invocation_count as usize != approved.invocations.len()
                || tp.invocations.len() != approved.invocations.len()
            {
                return Err(PlanValidationError::new(
                    None,
                    None,
                    "plan.trusted_profile header fields disagree with approved catalog",
                ));
            }

            for (idx, (row, inv)) in tp
                .invocations
                .iter()
                .zip(approved.invocations.iter())
                .enumerate()
            {
                let Some(op_desc) = approved.catalog.operation(inv.operation) else {
                    return Err(PlanValidationError::new(
                        None,
                        None,
                        "unknown TrustedOperationId in approved invocation",
                    ));
                };
                if op_desc.binding == Binding::SensorReleaseV1 {
                    return Err(PlanValidationError::new(
                        None,
                        None,
                        "cleanup-only SensorReleaseV1 present in trusted_invocations table",
                    ));
                }
                if inv.ordinal != idx
                    || row.ordinal as usize != idx
                    || row.function_id as usize != inv.function.0
                    || row.op_binding != encode_trusted_binding(op_desc.binding)
                    || row.result_id as usize != inv.result.0
                    || row.reserved_pad != 0
                {
                    return Err(PlanValidationError::new(
                        None,
                        None,
                        "BowfinTrustedInvocationMetaV2 row disagrees with approved invocation",
                    ));
                }

                if closure.contains(&inv.function) {
                    if !plan.results.iter().any(|r| r.id == inv.result) {
                        return Err(PlanValidationError::new(
                            Some(inv.function),
                            None,
                            "trusted invocation ResultTypeId missing from plan.results",
                        ));
                    }
                    let mir_fn = executable.function(inv.function)?;
                    let Some(tf) = mir_fn.temporaries.as_ref() else {
                        return Err(PlanValidationError::new(
                            Some(inv.function),
                            None,
                            "trusted invocation function lacks MIR temporary flow",
                        ));
                    };
                    let Some(site_meta) = tf.sites.get(inv.site.0) else {
                        return Err(PlanValidationError::new(
                            Some(inv.function),
                            None,
                            "trusted invocation SiteId OOB in MIR temporary flow",
                        ));
                    };
                    let expected_call =
                        BowfinStopSiteV2::expression(site_meta.origin.span, inv.source, None)
                            .map_err(|m| PlanValidationError::new(Some(inv.function), None, m))?;
                    if plan.stop_sites.get(row.call_stop_site_id as usize) != Some(&expected_call) {
                        return Err(PlanValidationError::new(
                            Some(inv.function),
                            None,
                            "trusted invocation call_stop_site_id disagrees with MIR coordinates",
                        ));
                    }
                    if op_desc.binding == Binding::SensorFinishV1 {
                        let Some(comp) = inv.completion.as_ref() else {
                            return Err(PlanValidationError::new(
                                Some(inv.function),
                                None,
                                "SensorFinishV1 invocation lacks CompletionPlan",
                            ));
                        };
                        let expected_clean =
                            BowfinStopSiteV2::expression(comp.cleanup.span, inv.source, None)
                                .map_err(|m| {
                                    PlanValidationError::new(Some(inv.function), None, m)
                                })?;
                        let expected_deliver =
                            BowfinStopSiteV2::expression(comp.delivery.span, inv.source, None)
                                .map_err(|m| {
                                    PlanValidationError::new(Some(inv.function), None, m)
                                })?;
                        if plan.stop_sites.get(row.cleanup_stop_site_id as usize)
                            != Some(&expected_clean)
                            || plan.stop_sites.get(row.deliver_stop_site_id as usize)
                                != Some(&expected_deliver)
                        {
                            return Err(PlanValidationError::new(
                                Some(inv.function),
                                None,
                                "SensorFinishV1 completion stop-site coordinates mismatch",
                            ));
                        }
                    } else if inv.completion.is_some()
                        || row.cleanup_stop_site_id != NO_SITE_ID
                        || row.deliver_stop_site_id != NO_SITE_ID
                    {
                        return Err(PlanValidationError::new(
                            Some(inv.function),
                            None,
                            "non-finish trusted invocation carries unexpected completion sites",
                        ));
                    }
                } else if row.call_stop_site_id != NO_SITE_ID
                    || row.cleanup_stop_site_id != NO_SITE_ID
                    || row.deliver_stop_site_id != NO_SITE_ID
                {
                    return Err(PlanValidationError::new(
                        None,
                        None,
                        "outside-closure trusted invocation row must carry NO_SITE_ID sentinels",
                    ));
                }
            }
            Ok(())
        }
    }
}

fn validate_schema_tables(
    executable: &CheckedExecutable,
    closure: &[FunctionId],
    plan: &NativePlanV2,
) -> Result<(), PlanValidationError> {
    let program = &executable.program;

    for (idx, r) in plan.ranges.iter().enumerate() {
        if idx > 0 && plan.ranges[idx - 1].id.0 >= r.id.0 {
            return Err(PlanValidationError::new(
                None,
                None,
                "plan.ranges must be strictly sorted and deduplicated",
            ));
        }
        let orig = program
            .ranges()
            .get(r.id.0)
            .filter(|orig| orig.id == r.id)
            .ok_or_else(|| {
                PlanValidationError::new(None, None, "unknown RangeTypeId in plan.ranges")
            })?;
        if r.name != orig.name || r.min != orig.min || r.max != orig.max || r.min > r.max {
            return Err(PlanValidationError::new(
                None,
                None,
                "plan.ranges entry disagrees with HIR RangeType",
            ));
        }
    }

    for (idx, rec) in plan.records.iter().enumerate() {
        if idx > 0 && plan.records[idx - 1].id.0 >= rec.id.0 {
            return Err(PlanValidationError::new(
                None,
                None,
                "plan.records must be strictly sorted and deduplicated",
            ));
        }
        if program.resources.is_leaf(rec.id)
            || executable
                .cleanup_plans
                .get(rec.id.0)
                .is_some_and(Option::is_some)
        {
            return Err(PlanValidationError::new(
                None,
                None,
                "resource-bearing record present in Stage N2B-2a plan.records",
            ));
        }
        let orig = program
            .records()
            .get(rec.id.0)
            .filter(|orig| orig.id == rec.id)
            .ok_or_else(|| {
                PlanValidationError::new(None, None, "unknown RecordId in plan.records")
            })?;
        let byte_size = rec
            .fields
            .len()
            .checked_mul(8)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(u32::MAX);
        if rec.name != orig.name
            || rec.fields.is_empty()
            || rec.fields.len() != orig.fields.len()
            || byte_size > MAX_ROOT_RET_BYTES
        {
            return Err(PlanValidationError::new(
                None,
                None,
                "plan.records layout disagrees with HIR Record or exceeds 4096-byte ceiling",
            ));
        }
        for (f_idx, (pf, &orig_fid)) in rec.fields.iter().zip(orig.fields.iter()).enumerate() {
            let orig_field = program
                .fields()
                .get(orig_fid.0)
                .filter(|f| f.id == orig_fid && f.record == rec.id)
                .ok_or_else(|| {
                    PlanValidationError::new(None, None, "unknown FieldId in plan.records")
                })?;
            if pf.id != orig_fid
                || pf.decl_index as usize != f_idx
                || pf.name != orig_field.name
                || orig_field.ty != ValueType::Range(pf.range)
                || !plan.ranges.iter().any(|r| r.id == pf.range)
            {
                return Err(PlanValidationError::new(
                    None,
                    None,
                    "plan.records field disagrees with HIR Field",
                ));
            }
        }
    }

    // Validate trusted profile header fields before plan.results so Resource
    // payloads inside Result types verify against the approved sensor_type,
    // then complete stop-site and Result cross-checks right after plan.stop_sites.
    if plan.trusted_profile.is_some() != executable.trusted.is_some() {
        return Err(PlanValidationError::new(
            None,
            None,
            "plan.trusted_profile presence disagrees with CheckedExecutable",
        ));
    }

    for (idx, res) in plan.results.iter().enumerate() {
        if idx > 0 && plan.results[idx - 1].id.0 >= res.id.0 {
            return Err(PlanValidationError::new(
                None,
                None,
                "plan.results must be strictly sorted and deduplicated in topological order",
            ));
        }
        if executable
            .result_plans
            .get(res.id.0)
            .is_some_and(hir::results::VariantPlan::bearing)
            && plan.trusted_profile.is_none()
        {
            return Err(PlanValidationError::new(
                None,
                None,
                "resource-bearing Result present without approved trusted profile",
            ));
        }
        let orig = program.result_type(res.id).ok_or_else(|| {
            PlanValidationError::new(None, None, "unknown ResultTypeId in plan.results")
        })?;
        let expected_ok = PlanTypeV2::from_value_type(orig.success)
            .map_err(|m| PlanValidationError::new(None, None, m))?;
        let expected_err = PlanTypeV2::from_value_type(orig.failure)
            .map_err(|m| PlanValidationError::new(None, None, m))?;
        if res.symbol != result_type_symbol(res.id)
            || res.ok_ty != expected_ok
            || res.err_ty != expected_err
        {
            return Err(PlanValidationError::new(
                None,
                None,
                "plan.results variant types or symbol disagree with HIR ResultType",
            ));
        }
        // Require strict topological declaration order so nested Result fields
        // are already defined before any enclosing Result struct in C17 and LLVM.
        let Some((ok_size, ok_align)) = compute_plan_owned_layout(plan, res.ok_ty, idx) else {
            return Err(PlanValidationError::new(
                None,
                None,
                "plan.results ok_ty missing from preceding schema declarations",
            ));
        };
        let Some((err_size, err_align)) = compute_plan_owned_layout(plan, res.err_ty, idx) else {
            return Err(PlanValidationError::new(
                None,
                None,
                "plan.results err_ty missing from preceding schema declarations",
            ));
        };
        let Some((exp_size, exp_align, exp_ok_off, exp_err_off)) =
            compute_result_abi_layout(ok_size, ok_align, err_size, err_align)
        else {
            return Err(PlanValidationError::new(
                None,
                None,
                "plan.results entry exceeds 4096-byte BowfinAbiV2 aggregate ceiling",
            ));
        };
        if res.byte_size != exp_size
            || res.align != exp_align
            || res.ok_offset != exp_ok_off
            || res.err_offset != exp_err_off
        {
            return Err(PlanValidationError::new(
                None,
                None,
                "plan.results byte offsets or alignment disagree with BowfinAbiV2 x86_64 layout",
            ));
        }
    }

    for (idx, site) in plan.stop_sites.iter().enumerate() {
        if plan.stop_sites[..idx].contains(site) {
            return Err(PlanValidationError::new(
                None,
                None,
                "duplicate stop site in plan.stop_sites",
            ));
        }
        if site.has_expr > 1 || (site.has_expr == 0 && (site.expr_line != 0 || site.expr_col != 0))
        {
            return Err(PlanValidationError::new(
                None,
                None,
                "malformed has_expr flags in BowfinStopSiteV2",
            ));
        }
        if site.range_id != NO_RANGE_ID
            && !plan
                .ranges
                .iter()
                .any(|r| r.id == RangeTypeId(site.range_id as usize))
        {
            return Err(PlanValidationError::new(
                None,
                None,
                "stop site references unindexed RangeTypeId",
            ));
        }
    }

    for (idx, cs) in plan.call_sites.iter().enumerate() {
        if plan.call_sites[..idx].contains(cs) {
            return Err(PlanValidationError::new(
                None,
                None,
                "duplicate call site in plan.call_sites",
            ));
        }
        let callee = FunctionId(cs.callee_function_id as usize);
        if !closure.contains(&callee) {
            return Err(PlanValidationError::new(
                None,
                None,
                "call site references callee outside Contract closure",
            ));
        }
    }

    validate_trusted_profile_table(executable, closure, plan)?;

    Ok(())
}

fn validate_root_preflight(
    executable: &CheckedExecutable,
    plan: &NativePlanV2,
) -> Result<(), PlanValidationError> {
    let root_span = executable.program.function(plan.root.entry).span();
    let expected_stop = BowfinStopSiteV2::operation_only(root_span)
        .map_err(|m| PlanValidationError::new(Some(plan.root.entry), None, m))?;
    let expected_call = BowfinCallSiteV2::new(plan.root.entry, root_span)
        .map_err(|m| PlanValidationError::new(Some(plan.root.entry), None, m))?;

    let fuel_row = plan
        .stop_sites
        .get(plan.root.fuel_site.0 as usize)
        .ok_or_else(|| {
            PlanValidationError::new(Some(plan.root.entry), None, "root fuel_site OOB")
        })?;
    let depth_row = plan
        .stop_sites
        .get(plan.root.call_depth_site.0 as usize)
        .ok_or_else(|| {
            PlanValidationError::new(Some(plan.root.entry), None, "root call_depth_site OOB")
        })?;
    let call_row = plan
        .call_sites
        .get(plan.root.call_site.0 as usize)
        .ok_or_else(|| {
            PlanValidationError::new(Some(plan.root.entry), None, "root call_site OOB")
        })?;

    if *fuel_row != expected_stop || *depth_row != expected_stop || *call_row != expected_call {
        return Err(PlanValidationError::new(
            Some(plan.root.entry),
            None,
            "root preflight site rows disagree with entry function span",
        ));
    }

    if let Some(root_fn) = plan.functions.first() {
        if let Some(ret_ty) = root_fn.return_type {
            if matches!(ret_ty, PlanTypeV2::Resource(_)) {
                return Err(PlanValidationError::new(
                    Some(plan.root.entry),
                    None,
                    "root entry cannot return a live Resource",
                ));
            }
            let Some((ret_bytes, _)) = compute_plan_owned_layout(plan, ret_ty, plan.results.len())
            else {
                return Err(PlanValidationError::new(
                    Some(plan.root.entry),
                    None,
                    "root return type lacks valid owned ABI layout",
                ));
            };
            if ret_bytes == 0 || ret_bytes > MAX_ROOT_RET_BYTES {
                return Err(PlanValidationError::new(
                    Some(plan.root.entry),
                    None,
                    "root return byte width exceeds 4096-byte BowfinAbiV2 ceiling",
                ));
            }
        }
    }

    Ok(())
}

fn check_plan_type_registered(plan: &NativePlanV2, ty: PlanTypeV2) -> bool {
    match ty {
        PlanTypeV2::Bool | PlanTypeV2::IntLiteral => true,
        PlanTypeV2::Range(id) => plan.ranges.iter().any(|r| r.id == id),
        PlanTypeV2::Record(id) => plan.records.iter().any(|r| r.id == id),
        PlanTypeV2::Result(id) => plan.results.iter().any(|r| r.id == id),
        PlanTypeV2::Resource(id) => plan
            .trusted_profile
            .as_ref()
            .is_some_and(|tp| tp.sensor_type == id),
        PlanTypeV2::SharedRef(r) => match r {
            ReferentType::Bool => true,
            ReferentType::Range(id) => plan.ranges.iter().any(|x| x.id == id),
            ReferentType::Record(id) => plan.records.iter().any(|x| x.id == id),
            ReferentType::Resource(id) => plan
                .trusted_profile
                .as_ref()
                .is_some_and(|tp| tp.sensor_type == id),
        },
        PlanTypeV2::MutableRef(r) => match r {
            ReferentType::Bool => true,
            ReferentType::Range(id) => plan.ranges.iter().any(|x| x.id == id),
            ReferentType::Record(id) => plan.records.iter().any(|x| x.id == id),
            ReferentType::Resource(_) => false,
        },
    }
}

fn lookup_result_payload_type(
    plan: &NativePlanV2,
    result: ResultTypeId,
    tag: ResultTag,
) -> Option<PlanTypeV2> {
    let decl = plan.results.iter().find(|r| r.id == result)?;
    Some(match tag {
        ResultTag::Ok => decl.ok_ty,
        ResultTag::Error => decl.err_ty,
    })
}

fn lookup_place_in_fn(plan_fn: &PlanFunctionV2, place: Place) -> Option<(PlanTypeV2, bool)> {
    match place {
        Place::Local(lid) => plan_fn
            .locals
            .iter()
            .find(|l| l.id == lid)
            .map(|l| (l.ty, l.mutable)),
        Place::Parameter(pid) => plan_fn
            .parameters
            .iter()
            .find(|p| p.id == pid)
            .map(|p| (p.ty, false)),
    }
}

fn validate_function_cleanup_tables(
    executable: &CheckedExecutable,
    plan: &NativePlanV2,
    plan_fn: &PlanFunctionV2,
    mir_fn: &MirFunction,
) -> Result<(), PlanValidationError> {
    let fn_id = plan_fn.id;
    let Some(flow) = &mir_fn.cleanup else {
        if !plan_fn.cleanup_scopes.is_empty()
            || !plan_fn.cleanup_params_lifo.is_empty()
            || plan_fn.has_resource_custody_frame
        {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "unexpected cleanup metadata on function without MIR cleanup::Flow",
            ));
        }
        return Ok(());
    };

    if plan_fn.cleanup_scopes.len() != flow.scopes.len() {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "cleanup_scopes length disagrees with MIR cleanup::Flow",
        ));
    }

    let mut expected_has_custody = false;
    for (s_idx, (ps, ms)) in plan_fn
        .cleanup_scopes
        .iter()
        .zip(flow.scopes.iter())
        .enumerate()
    {
        if ps.scope_id as usize != s_idx {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "cleanup_scopes scope_id sequence invalid",
            ));
        }
        let mut expected_owners = Vec::new();
        for &owner_lid in ms.owners.iter().rev() {
            let Some(loc_decl) = plan_fn.locals.iter().find(|l| l.id == owner_lid) else {
                return Err(PlanValidationError::new(
                    Some(fn_id),
                    None,
                    "MIR cleanup owner missing from plan_fn.locals",
                ));
            };
            if plan_type_is_resource_bearing(executable, loc_decl.ty) {
                expected_owners.push(owner_lid);
            }
        }
        if ps.owners_lifo != expected_owners {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "cleanup_scopes owners_lifo order disagrees with reverse MIR initialization order",
            ));
        }
        if !ps.owners_lifo.is_empty() {
            expected_has_custody = true;
        }
    }

    if plan_fn.cleanup_params_lifo != flow.parameters {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "cleanup_params_lifo disagrees with MIR cleanup::Flow::parameters",
        ));
    }
    for &pid in &plan_fn.cleanup_params_lifo {
        let Some((pty, _)) = lookup_place_in_fn(plan_fn, Place::Parameter(pid)) else {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "cleanup_params_lifo references unknown ParameterId",
            ));
        };
        if !plan_type_is_resource_bearing(executable, pty) {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "cleanup_params_lifo references non-resource parameter",
            ));
        }
    }

    if !plan_fn.cleanup_params_lifo.is_empty() || flow.protected_return {
        expected_has_custody = true;
    }
    if plan_fn.has_resource_custody_frame != expected_has_custody {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "has_resource_custody_frame flag disagrees with MIR cleanup custody requirements",
        ));
    }
    if plan_fn.has_resource_custody_frame && plan.trusted_profile.is_none() {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "has_resource_custody_frame requires approved trusted profile",
        ));
    }

    Ok(())
}

fn validate_function_soundness(
    executable: &CheckedExecutable,
    closure: &[FunctionId],
    plan: &NativePlanV2,
    plan_fn: &PlanFunctionV2,
) -> Result<(), PlanValidationError> {
    let fn_id = plan_fn.id;
    let program = &executable.program;
    let ordinary = program.function(fn_id).as_ordinary().ok_or_else(|| {
        PlanValidationError::new(Some(fn_id), None, "not an ordinary HIR function")
    })?;
    let mir_fn = executable.function(fn_id)?;

    if plan_fn.name != ordinary.name
        || plan_fn.symbol != function_symbol(fn_id)
        || plan_fn.args_symbol != args_type_symbol(fn_id)
        || plan_fn.ret_symbol != ret_type_symbol(fn_id)
        || plan_fn.span != ordinary.span
    {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "function symbol or header metadata mismatch",
        ));
    }

    let expected_ret = match ordinary.return_type {
        Some(vt) => Some(
            PlanTypeV2::from_value_type(vt)
                .map_err(|m| PlanValidationError::new(Some(fn_id), None, m))?,
        ),
        None => None,
    };
    if plan_fn.return_type != expected_ret
        || plan_fn.return_type.is_some_and(|t| {
            matches!(
                t,
                PlanTypeV2::IntLiteral | PlanTypeV2::SharedRef(_) | PlanTypeV2::MutableRef(_)
            ) || !check_plan_type_registered(plan, t)
        })
    {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "function return_type mismatch",
        ));
    }

    if plan_fn.parameters.len() != ordinary.parameters.len() {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "parameter arity mismatch",
        ));
    }
    for (idx, (pp, &pid)) in plan_fn
        .parameters
        .iter()
        .zip(ordinary.parameters.iter())
        .enumerate()
    {
        let orig = program.parameter(pid);
        let ParameterType::Value(vt) = orig.ty else {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "verified parameter in ordinary function",
            ));
        };
        let expected_ty = PlanTypeV2::from_value_type(vt)
            .map_err(|m| PlanValidationError::new(Some(fn_id), None, m))?;
        if pp.id != pid
            || pp.index as usize != idx
            || pp.name != orig.name
            || pp.ty != expected_ty
            || pp.ty == PlanTypeV2::IntLiteral
            || !check_plan_type_registered(plan, pp.ty)
        {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "parameter declaration mismatch",
            ));
        }
    }

    let orig_locals: Vec<_> = program
        .locals()
        .iter()
        .filter(|l| l.function == fn_id)
        .collect();
    if plan_fn.locals.len() != orig_locals.len() {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "local count mismatch",
        ));
    }
    for (pl, orig) in plan_fn.locals.iter().zip(orig_locals.iter()) {
        let expected_ty = PlanTypeV2::from_value_type(orig.ty)
            .map_err(|m| PlanValidationError::new(Some(fn_id), None, m))?;
        if pl.id != orig.id
            || pl.name != orig.name
            || pl.mutable != orig.mutable
            || pl.ty != expected_ty
            || pl.ty == PlanTypeV2::IntLiteral
            || !check_plan_type_registered(plan, pl.ty)
        {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "local declaration mismatch",
            ));
        }
    }

    validate_function_cleanup_tables(executable, plan, plan_fn, mir_fn)?;

    for (idx, t) in plan_fn.temps.iter().enumerate() {
        if t.id.0 as usize != idx || !check_plan_type_registered(plan, t.ty) {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "malformed temp declaration table",
            ));
        }
    }
    for (idx, sc) in plan_fn.short_circuit_slots.iter().enumerate() {
        if sc.id.0 as usize != idx {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "malformed short_circuit_slots table",
            ));
        }
    }
    for (idx, rs) in plan_fn.result_scrutinee_slots.iter().enumerate() {
        if rs.id.0 as usize != idx
            || !check_plan_type_registered(plan, PlanTypeV2::Result(rs.result))
        {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "malformed result_scrutinee_slots table",
            ));
        }
    }
    let expected_treg_count = mir_fn.temporaries.as_ref().map_or(0, |tf| tf.regions.len());
    if plan_fn.temp_region_counters.len() != expected_treg_count {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "temp_region_counters count disagrees with MIR temporary regions",
        ));
    }
    for (idx, tc) in plan_fn.temp_region_counters.iter().enumerate() {
        if tc.id.0 as usize != idx {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "malformed temp_region_counters table",
            ));
        }
    }

    let mir_block_count = mir_fn.blocks().len();
    if plan_fn.blocks.is_empty() || plan_fn.mir_block_entries.len() != mir_block_count {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "mir_block_entries count mismatch",
        ));
    }

    for (idx, block) in plan_fn.blocks.iter().enumerate() {
        if block.id.0 as usize != idx || block.mir_block.0 >= mir_block_count {
            return Err(PlanValidationError::new(
                Some(fn_id),
                Some(block.id),
                "plan block id or mir_block coordinate invalid",
            ));
        }
        let expected_entry = plan_fn.mir_block_entries[block.mir_block.0] == block.id;
        if block.is_mir_entry != expected_entry {
            return Err(PlanValidationError::new(
                Some(fn_id),
                Some(block.id),
                "is_mir_entry flag disagrees with mir_block_entries",
            ));
        }
    }
    for (b_idx, &entry_pid) in plan_fn.mir_block_entries.iter().enumerate() {
        let Some(block) = plan_fn.blocks.get(entry_pid.0 as usize) else {
            return Err(PlanValidationError::new(
                Some(fn_id),
                None,
                "mir_block_entries target OOB",
            ));
        };
        if block.mir_block != BasicBlockId(b_idx) || !block.is_mir_entry {
            return Err(PlanValidationError::new(
                Some(fn_id),
                Some(entry_pid),
                "mir_block_entries target owns wrong BasicBlockId",
            ));
        }
    }
    if plan_fn.entry_block != plan_fn.mir_block_entries[mir_fn.entry().0] {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "entry_block disagrees with MIR entry block",
        ));
    }

    // Compute CFG reachability and must-definition availability (dominance) at
    // block entries across SSA TempId, ShortCircuitSlotId,
    // ResultScrutineeSlotId, and TempRegionCounterId.
    let block_len = plan_fn.blocks.len();
    let temp_len = plan_fn.temps.len();
    let sc_len = plan_fn.short_circuit_slots.len();
    let rs_len = plan_fn.result_scrutinee_slots.len();
    let tc_len = plan_fn.temp_region_counters.len();

    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); block_len];
    let mut block_gen_temps: Vec<Vec<bool>> = vec![vec![false; temp_len]; block_len];
    let mut block_gen_sc: Vec<Vec<bool>> = vec![vec![false; sc_len]; block_len];
    let mut block_gen_rs: Vec<Vec<bool>> = vec![vec![false; rs_len]; block_len];
    let mut block_gen_tc: Vec<Vec<bool>> = vec![vec![false; tc_len]; block_len];

    for (b_idx, block) in plan_fn.blocks.iter().enumerate() {
        let err = |msg: &'static str| PlanValidationError::new(Some(fn_id), Some(block.id), msg);
        for op in &block.ops {
            let defined_tid = match op {
                PlanOpV2::ConstBool { dst, .. }
                | PlanOpV2::ConstInt { dst, .. }
                | PlanOpV2::CheckedRangeConst { dst, .. }
                | PlanOpV2::ReadPlace { dst, .. }
                | PlanOpV2::MovePlace { dst, .. }
                | PlanOpV2::BorrowPlace { dst, .. }
                | PlanOpV2::DerefRead { dst, .. }
                | PlanOpV2::ReadField { dst, .. }
                | PlanOpV2::ReadRefField { dst, .. }
                | PlanOpV2::UnaryNot { dst, .. }
                | PlanOpV2::CheckedAdd { dst, .. }
                | PlanOpV2::CheckedSub { dst, .. }
                | PlanOpV2::CompareNumeric { dst, .. }
                | PlanOpV2::CompareBoolEq { dst, .. }
                | PlanOpV2::ConstructRecord { dst, .. }
                | PlanOpV2::ConstructResult { dst, .. }
                | PlanOpV2::CallValue { dst, .. }
                | PlanOpV2::TrustedOpen { dst, .. }
                | PlanOpV2::TrustedRead { dst, .. }
                | PlanOpV2::TrustedFinish { dst, .. }
                | PlanOpV2::ReadShortCircuitSlot { dst, .. }
                | PlanOpV2::ForwardResultError { dst, .. } => Some(*dst),
                PlanOpV2::WriteShortCircuitSlot { slot, .. } => {
                    let s_idx = slot.0 as usize;
                    if s_idx >= sc_len {
                        return Err(err("WriteShortCircuitSlot OOB"));
                    }
                    block_gen_sc[b_idx][s_idx] = true;
                    None
                }
                PlanOpV2::WriteResultScrutineeSlot { slot, .. } => {
                    let s_idx = slot.0 as usize;
                    if s_idx >= rs_len {
                        return Err(err("WriteResultScrutineeSlot OOB"));
                    }
                    block_gen_rs[b_idx][s_idx] = true;
                    None
                }
                PlanOpV2::ResetTempRegionCounter { counter } => {
                    let c_idx = counter.0 as usize;
                    if c_idx >= tc_len {
                        return Err(err("ResetTempRegionCounter OOB"));
                    }
                    block_gen_tc[b_idx][c_idx] = true;
                    None
                }
                PlanOpV2::ChargeFuel { .. }
                | PlanOpV2::CheckExprDepth { .. }
                | PlanOpV2::CheckCallDepth { .. }
                | PlanOpV2::CallVoid { .. }
                | PlanOpV2::WriteLocal { .. }
                | PlanOpV2::ReplaceOwnedRecord { .. }
                | PlanOpV2::WriteField { .. }
                | PlanOpV2::WriteRefField { .. }
                | PlanOpV2::DerefWrite { .. }
                | PlanOpV2::BindResultPayload { .. }
                | PlanOpV2::EnterCleanupScope { .. }
                | PlanOpV2::MarkCleanupOwnerInit { .. }
                | PlanOpV2::CleanupLocalOwner { .. }
                | PlanOpV2::CleanupParamOwner { .. }
                | PlanOpV2::IncrementTempRegionCounter { .. }
                | PlanOpV2::RetireTempRegionOwners { .. } => None,
            };
            if let Some(tid) = defined_tid {
                let t_idx = tid.0 as usize;
                if t_idx >= temp_len {
                    return Err(err("defined TempId out of bounds"));
                }
                block_gen_temps[b_idx][t_idx] = true;
            }
        }
        match block.terminator {
            PlanTerminatorV2::Goto { target } => {
                let t = target.0 as usize;
                if t >= block_len {
                    return Err(err("Goto target OOB"));
                }
                if !preds[t].contains(&b_idx) {
                    preds[t].push(b_idx);
                }
            }
            PlanTerminatorV2::Branch {
                then_target,
                else_target,
                ..
            }
            | PlanTerminatorV2::BranchResult {
                ok_target: then_target,
                error_target: else_target,
                ..
            } => {
                let tt = then_target.0 as usize;
                let et = else_target.0 as usize;
                if tt >= block_len || et >= block_len {
                    return Err(err("Branch or BranchResult target OOB"));
                }
                if !preds[tt].contains(&b_idx) {
                    preds[tt].push(b_idx);
                }
                if !preds[et].contains(&b_idx) {
                    preds[et].push(b_idx);
                }
            }
            PlanTerminatorV2::ReturnValue { .. } | PlanTerminatorV2::ReturnVoid => {}
        }
    }

    let entry_idx = plan_fn.entry_block.0 as usize;
    let mut reachable = vec![false; block_len];
    let mut stack = vec![entry_idx];
    reachable[entry_idx] = true;
    while let Some(b_idx) = stack.pop() {
        match plan_fn.blocks[b_idx].terminator {
            PlanTerminatorV2::Goto { target } => {
                let t = target.0 as usize;
                if !reachable[t] {
                    reachable[t] = true;
                    stack.push(t);
                }
            }
            PlanTerminatorV2::Branch {
                then_target,
                else_target,
                ..
            }
            | PlanTerminatorV2::BranchResult {
                ok_target: then_target,
                error_target: else_target,
                ..
            } => {
                for t in [then_target.0 as usize, else_target.0 as usize] {
                    if !reachable[t] {
                        reachable[t] = true;
                        stack.push(t);
                    }
                }
            }
            PlanTerminatorV2::ReturnValue { .. } | PlanTerminatorV2::ReturnVoid => {}
        }
    }

    if reachable.contains(&false) {
        let dead_block = reachable
            .iter()
            .position(|&r| !r)
            .map(|idx| plan_fn.blocks[idx].id);
        return Err(PlanValidationError::new(
            Some(fn_id),
            dead_block,
            "unreachable PlanBlockV2 in function CFG",
        ));
    }

    let mut avail_temps_in = vec![vec![true; temp_len]; block_len];
    let mut avail_temps_out = vec![vec![true; temp_len]; block_len];
    let mut avail_sc_in = vec![vec![true; sc_len]; block_len];
    let mut avail_sc_out = vec![vec![true; sc_len]; block_len];
    let mut avail_rs_in = vec![vec![true; rs_len]; block_len];
    let mut avail_rs_out = vec![vec![true; rs_len]; block_len];
    let mut avail_tc_in = vec![vec![true; tc_len]; block_len];
    let mut avail_tc_out = vec![vec![true; tc_len]; block_len];

    for b_idx in 0..block_len {
        if b_idx == entry_idx || !reachable[b_idx] {
            avail_temps_in[b_idx].fill(false);
            avail_sc_in[b_idx].fill(false);
            avail_rs_in[b_idx].fill(false);
            avail_tc_in[b_idx].fill(false);
            avail_temps_out[b_idx].clone_from(&block_gen_temps[b_idx]);
            avail_sc_out[b_idx].clone_from(&block_gen_sc[b_idx]);
            avail_rs_out[b_idx].clone_from(&block_gen_rs[b_idx]);
            avail_tc_out[b_idx].clone_from(&block_gen_tc[b_idx]);
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for b_idx in 0..block_len {
            if b_idx == entry_idx || !reachable[b_idx] {
                continue;
            }
            let mut next_t_in = vec![true; temp_len];
            let mut next_sc_in = vec![true; sc_len];
            let mut next_rs_in = vec![true; rs_len];
            let mut next_tc_in = vec![true; tc_len];
            let mut saw_pred = false;
            for &p in &preds[b_idx] {
                if !reachable[p] {
                    continue;
                }
                saw_pred = true;
                for (dst, &src) in next_t_in.iter_mut().zip(&avail_temps_out[p]) {
                    *dst &= src;
                }
                for (dst, &src) in next_sc_in.iter_mut().zip(&avail_sc_out[p]) {
                    *dst &= src;
                }
                for (dst, &src) in next_rs_in.iter_mut().zip(&avail_rs_out[p]) {
                    *dst &= src;
                }
                for (dst, &src) in next_tc_in.iter_mut().zip(&avail_tc_out[p]) {
                    *dst &= src;
                }
            }
            if !saw_pred {
                next_t_in.fill(false);
                next_sc_in.fill(false);
                next_rs_in.fill(false);
                next_tc_in.fill(false);
            }
            let mut next_t_out = next_t_in.clone();
            for (dst, &gen_t) in next_t_out.iter_mut().zip(&block_gen_temps[b_idx]) {
                *dst |= gen_t;
            }
            let mut next_sc_out = next_sc_in.clone();
            for (dst, &gen_sc) in next_sc_out.iter_mut().zip(&block_gen_sc[b_idx]) {
                *dst |= gen_sc;
            }
            let mut next_rs_out = next_rs_in.clone();
            for (dst, &gen_rs) in next_rs_out.iter_mut().zip(&block_gen_rs[b_idx]) {
                *dst |= gen_rs;
            }
            let mut next_tc_out = next_tc_in.clone();
            for (dst, &gen_tc) in next_tc_out.iter_mut().zip(&block_gen_tc[b_idx]) {
                *dst |= gen_tc;
            }
            if next_t_in != avail_temps_in[b_idx]
                || next_t_out != avail_temps_out[b_idx]
                || next_sc_in != avail_sc_in[b_idx]
                || next_sc_out != avail_sc_out[b_idx]
                || next_rs_in != avail_rs_in[b_idx]
                || next_rs_out != avail_rs_out[b_idx]
                || next_tc_in != avail_tc_in[b_idx]
                || next_tc_out != avail_tc_out[b_idx]
            {
                avail_temps_in[b_idx] = next_t_in;
                avail_temps_out[b_idx] = next_t_out;
                avail_sc_in[b_idx] = next_sc_in;
                avail_sc_out[b_idx] = next_sc_out;
                avail_rs_in[b_idx] = next_rs_in;
                avail_rs_out[b_idx] = next_rs_out;
                avail_tc_in[b_idx] = next_tc_in;
                avail_tc_out[b_idx] = next_tc_out;
                changed = true;
            }
        }
    }

    let mut temp_def_block: Vec<Option<PlanBlockId>> = vec![None; temp_len];
    let mut sc_written_anywhere = vec![false; sc_len];
    let mut rs_written_anywhere = vec![false; rs_len];
    let mut tc_reset_anywhere = vec![false; tc_len];

    for block in &plan_fn.blocks {
        let b_idx = block.id.0 as usize;
        let mut live_in_block = avail_temps_in[b_idx].clone();
        let mut sc_live_in_block = avail_sc_in[b_idx].clone();
        let mut rs_live_in_block = avail_rs_in[b_idx].clone();
        let mut tc_live_in_block = avail_tc_in[b_idx].clone();
        let err = |msg: &'static str| PlanValidationError::new(Some(fn_id), Some(block.id), msg);
        let temp_ty = |tid: TempId, live: &[bool]| -> Result<PlanTypeV2, PlanValidationError> {
            let idx = tid.0 as usize;
            if idx >= plan_fn.temps.len() || !live[idx] {
                return Err(err("use of undefined or non-dominating TempId"));
            }
            Ok(plan_fn.temps[idx].ty)
        };
        let def_temp = |tid: TempId,
                        expected: PlanTypeV2,
                        defs: &mut [Option<PlanBlockId>],
                        live: &mut [bool]|
         -> Result<(), PlanValidationError> {
            let idx = tid.0 as usize;
            if idx >= plan_fn.temps.len() {
                return Err(err("defined TempId out of bounds"));
            }
            if defs[idx].is_some() {
                return Err(err("TempId defined more than once"));
            }
            if plan_fn.temps[idx].ty != expected {
                return Err(err("TempId static type disagrees with producing PlanOpV2"));
            }
            defs[idx] = Some(block.id);
            live[idx] = true;
            Ok(())
        };

        for op in &block.ops {
            match op {
                PlanOpV2::ChargeFuel { units, site } => {
                    // Every logical fuel charge must be an atomic 1-unit debit
                    // so partial N - 1 fuel exhaustion matches Machine::charge.
                    if *units != 1 || (site.0 as usize) >= plan.stop_sites.len() {
                        return Err(err("invalid ChargeFuel units or site"));
                    }
                }
                PlanOpV2::CheckExprDepth { depth, site } => {
                    if *depth == 0 || (site.0 as usize) >= plan.stop_sites.len() {
                        return Err(err("invalid CheckExprDepth depth or site"));
                    }
                }
                PlanOpV2::CheckCallDepth { site } => {
                    if (site.0 as usize) >= plan.stop_sites.len() {
                        return Err(err("invalid CheckCallDepth site"));
                    }
                }
                PlanOpV2::ConstBool { dst, .. } => {
                    def_temp(
                        *dst,
                        PlanTypeV2::Bool,
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::ConstInt { dst, .. } => {
                    def_temp(
                        *dst,
                        PlanTypeV2::IntLiteral,
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::CheckedRangeConst {
                    dst, range, site, ..
                } => {
                    let Some(s) = plan.stop_sites.get(site.0 as usize) else {
                        return Err(err("CheckedRangeConst site OOB"));
                    };
                    if s.range_id as usize != range.0 {
                        return Err(err("CheckedRangeConst stop site range_id mismatch"));
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Range(*range),
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::ReadPlace { dst, place } => {
                    let (pty, _) = lookup_place_in_fn(plan_fn, *place)
                        .ok_or_else(|| err("invalid ReadPlace"))?;
                    if plan_type_is_resource_bearing(executable, pty) {
                        return Err(err("ReadPlace cannot read a resource-bearing place"));
                    }
                    def_temp(*dst, pty, &mut temp_def_block, &mut live_in_block)?;
                }
                PlanOpV2::MovePlace { dst, place } => {
                    let (pty, _) = lookup_place_in_fn(plan_fn, *place)
                        .ok_or_else(|| err("invalid MovePlace"))?;
                    if !plan_type_is_resource_bearing(executable, pty) {
                        return Err(err("MovePlace requires a resource-bearing place"));
                    }
                    def_temp(*dst, pty, &mut temp_def_block, &mut live_in_block)?;
                }
                PlanOpV2::BorrowPlace {
                    dst,
                    kind,
                    referent,
                    place,
                } => {
                    let (pty, mutable) = lookup_place_in_fn(plan_fn, *place)
                        .ok_or_else(|| err("invalid BorrowPlace"))?;
                    let expected_place_ty =
                        PlanTypeV2::from_value_type(referent.value_type()).map_err(err)?;
                    if pty != expected_place_ty || (*kind == BorrowKind::Mutable && !mutable) {
                        return Err(err("BorrowPlace type or mutability mismatch"));
                    }
                    let ref_ty = match kind {
                        BorrowKind::Shared => PlanTypeV2::SharedRef(*referent),
                        BorrowKind::Mutable => PlanTypeV2::MutableRef(*referent),
                    };
                    if !check_plan_type_registered(plan, ref_ty) {
                        return Err(err("BorrowPlace produces unregistered reference type"));
                    }
                    def_temp(*dst, ref_ty, &mut temp_def_block, &mut live_in_block)?;
                }
                PlanOpV2::DerefRead {
                    dst,
                    reference,
                    referent,
                } => {
                    let (pty, _) = lookup_place_in_fn(plan_fn, *reference)
                        .ok_or_else(|| err("invalid DerefRead place"))?;
                    if !matches!(
                        pty,
                        PlanTypeV2::SharedRef(r) | PlanTypeV2::MutableRef(r) if r == *referent
                    ) || !matches!(referent, ReferentType::Bool | ReferentType::Range(_))
                    {
                        return Err(err("DerefRead reference type mismatch"));
                    }
                    let val_ty = PlanTypeV2::from_value_type(referent.value_type()).map_err(err)?;
                    def_temp(*dst, val_ty, &mut temp_def_block, &mut live_in_block)?;
                }
                PlanOpV2::ReadField {
                    dst,
                    owner,
                    record,
                    field,
                } => {
                    let (pty, _) = lookup_place_in_fn(plan_fn, *owner)
                        .ok_or_else(|| err("invalid ReadField owner"))?;
                    if pty != PlanTypeV2::Record(*record) {
                        return Err(err("ReadField owner record mismatch"));
                    }
                    let f_range = lookup_record_field_range(plan, *record, *field)
                        .ok_or_else(|| err("ReadField unknown field"))?;
                    def_temp(
                        *dst,
                        PlanTypeV2::Range(f_range),
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::ReadRefField {
                    dst,
                    reference,
                    record,
                    field,
                } => {
                    let (pty, _) = lookup_place_in_fn(plan_fn, *reference)
                        .ok_or_else(|| err("invalid ReadRefField reference"))?;
                    if !matches!(
                        pty,
                        PlanTypeV2::SharedRef(ReferentType::Record(r))
                            | PlanTypeV2::MutableRef(ReferentType::Record(r))
                            if r == *record
                    ) {
                        return Err(err("ReadRefField reference record mismatch"));
                    }
                    let f_range = lookup_record_field_range(plan, *record, *field)
                        .ok_or_else(|| err("ReadRefField unknown field"))?;
                    def_temp(
                        *dst,
                        PlanTypeV2::Range(f_range),
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::UnaryNot { dst, operand } => {
                    if temp_ty(*operand, &live_in_block)? != PlanTypeV2::Bool {
                        return Err(err("UnaryNot requires Bool operand"));
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Bool,
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::CheckedAdd {
                    dst,
                    left,
                    right,
                    range,
                    site,
                } => {
                    let lt = temp_ty(*left, &live_in_block)?;
                    let rt = temp_ty(*right, &live_in_block)?;
                    let r_ty = PlanTypeV2::Range(*range);
                    let valid_operands = match (lt, rt) {
                        (PlanTypeV2::Range(a), PlanTypeV2::Range(b)) => {
                            (program.is_subrange_or_equal(b, a) && a == *range)
                                || (program.is_subrange_or_equal(a, b) && b == *range)
                        }
                        (PlanTypeV2::Range(a), PlanTypeV2::IntLiteral)
                        | (PlanTypeV2::IntLiteral, PlanTypeV2::Range(a)) => a == *range,
                        _ => false,
                    };
                    if !valid_operands {
                        return Err(err("CheckedAdd operand types invalid"));
                    }
                    let Some(s) = plan.stop_sites.get(site.0 as usize) else {
                        return Err(err("CheckedAdd stop site OOB"));
                    };
                    if s.range_id as usize != range.0 {
                        return Err(err("CheckedAdd stop site range_id mismatch"));
                    }
                    def_temp(*dst, r_ty, &mut temp_def_block, &mut live_in_block)?;
                }
                PlanOpV2::CheckedSub {
                    dst,
                    left,
                    right,
                    range,
                    site,
                } => {
                    let lt = temp_ty(*left, &live_in_block)?;
                    let rt = temp_ty(*right, &live_in_block)?;
                    let valid_operands = match (lt, rt) {
                        (PlanTypeV2::Range(a), PlanTypeV2::Range(b)) => {
                            a == *range && program.is_subrange_or_equal(b, a)
                        }
                        (PlanTypeV2::Range(a), PlanTypeV2::IntLiteral) => a == *range,
                        _ => false,
                    };
                    if !valid_operands {
                        return Err(err("CheckedSub operand types invalid"));
                    }
                    let Some(s) = plan.stop_sites.get(site.0 as usize) else {
                        return Err(err("CheckedSub stop site OOB"));
                    };
                    if s.range_id as usize != range.0 {
                        return Err(err("CheckedSub stop site range_id mismatch"));
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Range(*range),
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::CompareNumeric {
                    dst, left, right, ..
                } => {
                    let lt = temp_ty(*left, &live_in_block)?;
                    let rt = temp_ty(*right, &live_in_block)?;
                    let valid = match (lt, rt) {
                        (PlanTypeV2::Range(a), PlanTypeV2::Range(b)) => {
                            program.same_range_domain(a, b)
                        }
                        (PlanTypeV2::Range(_), PlanTypeV2::IntLiteral)
                        | (PlanTypeV2::IntLiteral, PlanTypeV2::Range(_))
                        | (PlanTypeV2::IntLiteral, PlanTypeV2::IntLiteral) => true,
                        _ => false,
                    };
                    if !valid {
                        return Err(err("CompareNumeric operand types invalid"));
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Bool,
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::CompareBoolEq { dst, left, right } => {
                    if temp_ty(*left, &live_in_block)? != PlanTypeV2::Bool
                        || temp_ty(*right, &live_in_block)? != PlanTypeV2::Bool
                    {
                        return Err(err("CompareBoolEq operand types invalid"));
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Bool,
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::ConstructRecord {
                    dst,
                    record,
                    fields_in_decl_order,
                } => {
                    let rec_decl = plan
                        .records
                        .iter()
                        .find(|r| r.id == *record)
                        .ok_or_else(|| err("ConstructRecord unknown RecordId"))?;
                    if fields_in_decl_order.len() != rec_decl.fields.len() {
                        return Err(err("ConstructRecord field count mismatch"));
                    }
                    for ((fid, tid), decl_f) in
                        fields_in_decl_order.iter().zip(rec_decl.fields.iter())
                    {
                        if *fid != decl_f.id
                            || temp_ty(*tid, &live_in_block)? != PlanTypeV2::Range(decl_f.range)
                        {
                            return Err(err("ConstructRecord field order or temp type mismatch"));
                        }
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Record(*record),
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::ConstructResult {
                    dst,
                    result,
                    tag,
                    payload,
                } => {
                    let expected_payload = lookup_result_payload_type(plan, *result, *tag)
                        .ok_or_else(|| err("ConstructResult unknown ResultTypeId"))?;
                    if temp_ty(*payload, &live_in_block)? != expected_payload {
                        return Err(err("ConstructResult payload type mismatch"));
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Result(*result),
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::CallValue {
                    dst,
                    callee,
                    args,
                    call_site,
                    invoke_site,
                } => {
                    if !closure.contains(callee) {
                        return Err(err("CallValue callee outside closure"));
                    }
                    if (invoke_site.0 as usize) >= plan.stop_sites.len() {
                        return Err(err("CallValue invoke_site OOB"));
                    }
                    let cs = plan
                        .call_sites
                        .get(call_site.0 as usize)
                        .ok_or_else(|| err("CallValue call_site OOB"))?;
                    if cs.callee_function_id as usize != callee.0 {
                        return Err(err("CallValue call_site callee mismatch"));
                    }
                    let callee_plan = plan
                        .functions
                        .iter()
                        .find(|f| f.id == *callee)
                        .ok_or_else(|| err("CallValue callee missing from plan.functions"))?;
                    let Some(ret_ty) = callee_plan.return_type else {
                        return Err(err("CallValue targets void callee"));
                    };
                    if args.len() != callee_plan.parameters.len() {
                        return Err(err("CallValue argument arity mismatch"));
                    }
                    for (&arg_t, param) in args.iter().zip(callee_plan.parameters.iter()) {
                        if temp_ty(arg_t, &live_in_block)? != param.ty {
                            return Err(err("CallValue argument type mismatch"));
                        }
                    }
                    def_temp(*dst, ret_ty, &mut temp_def_block, &mut live_in_block)?;
                }
                PlanOpV2::CallVoid {
                    callee,
                    args,
                    call_site,
                    invoke_site,
                } => {
                    if !closure.contains(callee) {
                        return Err(err("CallVoid callee outside closure"));
                    }
                    if (invoke_site.0 as usize) >= plan.stop_sites.len() {
                        return Err(err("CallVoid invoke_site OOB"));
                    }
                    let cs = plan
                        .call_sites
                        .get(call_site.0 as usize)
                        .ok_or_else(|| err("CallVoid call_site OOB"))?;
                    if cs.callee_function_id as usize != callee.0 {
                        return Err(err("CallVoid call_site callee mismatch"));
                    }
                    let callee_plan = plan
                        .functions
                        .iter()
                        .find(|f| f.id == *callee)
                        .ok_or_else(|| err("CallVoid callee missing from plan.functions"))?;
                    if callee_plan.return_type.is_some()
                        || args.len() != callee_plan.parameters.len()
                    {
                        return Err(err("CallVoid return type or arity mismatch"));
                    }
                    for (&arg_t, param) in args.iter().zip(callee_plan.parameters.iter()) {
                        if temp_ty(arg_t, &live_in_block)? != param.ty {
                            return Err(err("CallVoid argument type mismatch"));
                        }
                    }
                }
                PlanOpV2::TrustedOpen {
                    dst,
                    ordinal,
                    result,
                    call_site,
                } => {
                    let tp = plan
                        .trusted_profile
                        .as_ref()
                        .ok_or_else(|| err("TrustedOpen without plan.trusted_profile"))?;
                    let row = tp
                        .invocations
                        .get(*ordinal as usize)
                        .ok_or_else(|| err("TrustedOpen ordinal OOB"))?;
                    if row.ordinal != *ordinal
                        || row.function_id as usize != fn_id.0
                        || row.op_binding != encode_trusted_binding(Binding::SensorOpenV1)
                        || row.result_id as usize != result.0
                        || row.call_stop_site_id != call_site.0
                        || (call_site.0 as usize) >= plan.stop_sites.len()
                    {
                        return Err(err("TrustedOpen metadata row mismatch"));
                    }
                    if lookup_result_payload_type(plan, *result, ResultTag::Ok)
                        != Some(PlanTypeV2::Resource(tp.sensor_type))
                        || !matches!(
                            lookup_result_payload_type(plan, *result, ResultTag::Error),
                            Some(PlanTypeV2::Range(_))
                        )
                    {
                        return Err(err("TrustedOpen Result payload types invalid"));
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Result(*result),
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::TrustedRead {
                    dst,
                    ordinal,
                    result,
                    sensor_ref,
                    call_site,
                } => {
                    let tp = plan
                        .trusted_profile
                        .as_ref()
                        .ok_or_else(|| err("TrustedRead without plan.trusted_profile"))?;
                    let row = tp
                        .invocations
                        .get(*ordinal as usize)
                        .ok_or_else(|| err("TrustedRead ordinal OOB"))?;
                    if row.ordinal != *ordinal
                        || row.function_id as usize != fn_id.0
                        || row.op_binding != encode_trusted_binding(Binding::SensorReadV1)
                        || row.result_id as usize != result.0
                        || row.call_stop_site_id != call_site.0
                        || (call_site.0 as usize) >= plan.stop_sites.len()
                    {
                        return Err(err("TrustedRead metadata row mismatch"));
                    }
                    if temp_ty(*sensor_ref, &live_in_block)?
                        != PlanTypeV2::SharedRef(ReferentType::Resource(tp.sensor_type))
                    {
                        return Err(err("TrustedRead sensor_ref must be &Sensor"));
                    }
                    if !matches!(
                        lookup_result_payload_type(plan, *result, ResultTag::Ok),
                        Some(PlanTypeV2::Range(_))
                    ) || !matches!(
                        lookup_result_payload_type(plan, *result, ResultTag::Error),
                        Some(PlanTypeV2::Range(_))
                    ) {
                        return Err(err("TrustedRead Result payload types invalid"));
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Result(*result),
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::TrustedFinish {
                    dst,
                    ordinal,
                    result,
                    sensor,
                    call_site,
                    cleanup_site,
                    deliver_site,
                } => {
                    let tp = plan
                        .trusted_profile
                        .as_ref()
                        .ok_or_else(|| err("TrustedFinish without plan.trusted_profile"))?;
                    let row = tp
                        .invocations
                        .get(*ordinal as usize)
                        .ok_or_else(|| err("TrustedFinish ordinal OOB"))?;
                    if row.ordinal != *ordinal
                        || row.function_id as usize != fn_id.0
                        || row.op_binding != encode_trusted_binding(Binding::SensorFinishV1)
                        || row.result_id as usize != result.0
                        || row.call_stop_site_id != call_site.0
                        || row.cleanup_stop_site_id != cleanup_site.0
                        || row.deliver_stop_site_id != deliver_site.0
                        || (call_site.0 as usize) >= plan.stop_sites.len()
                        || (cleanup_site.0 as usize) >= plan.stop_sites.len()
                        || (deliver_site.0 as usize) >= plan.stop_sites.len()
                    {
                        return Err(err("TrustedFinish metadata row mismatch"));
                    }
                    if temp_ty(*sensor, &live_in_block)? != PlanTypeV2::Resource(tp.sensor_type) {
                        return Err(err("TrustedFinish sensor must be owned Sensor"));
                    }
                    if !matches!(
                        lookup_result_payload_type(plan, *result, ResultTag::Ok),
                        Some(PlanTypeV2::Range(_))
                    ) || !matches!(
                        lookup_result_payload_type(plan, *result, ResultTag::Error),
                        Some(PlanTypeV2::Range(_))
                    ) {
                        return Err(err("TrustedFinish Result payload types invalid"));
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Result(*result),
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::WriteLocal {
                    local,
                    src,
                    is_init,
                } => {
                    let (lty, mutable) = lookup_place_in_fn(plan_fn, Place::Local(*local))
                        .ok_or_else(|| err("WriteLocal unknown local"))?;
                    if !*is_init {
                        if !mutable {
                            return Err(err("WriteLocal assignment to immutable local"));
                        }
                        if !matches!(lty, PlanTypeV2::Bool | PlanTypeV2::Range(_)) {
                            return Err(err(
                                "WriteLocal reassignment requires Bool or Range local",
                            ));
                        }
                    }
                    if temp_ty(*src, &live_in_block)? != lty {
                        return Err(err("WriteLocal RHS type mismatch"));
                    }
                }
                PlanOpV2::ReplaceOwnedRecord { local, record, src } => {
                    let (lty, mutable) = lookup_place_in_fn(plan_fn, Place::Local(*local))
                        .ok_or_else(|| err("ReplaceOwnedRecord unknown local"))?;
                    if !mutable
                        || lty != PlanTypeV2::Record(*record)
                        || !plan.records.iter().any(|r| r.id == *record)
                    {
                        return Err(err(
                            "ReplaceOwnedRecord requires mutable registered Record local",
                        ));
                    }
                    if temp_ty(*src, &live_in_block)? != PlanTypeV2::Record(*record) {
                        return Err(err("ReplaceOwnedRecord RHS type mismatch"));
                    }
                }
                PlanOpV2::WriteField {
                    owner,
                    record,
                    field,
                    src,
                } => {
                    let (lty, mutable) = lookup_place_in_fn(plan_fn, Place::Local(*owner))
                        .ok_or_else(|| err("WriteField unknown local"))?;
                    if !mutable || lty != PlanTypeV2::Record(*record) {
                        return Err(err("WriteField owner type or mutability mismatch"));
                    }
                    let f_range = lookup_record_field_range(plan, *record, *field)
                        .ok_or_else(|| err("WriteField unknown field"))?;
                    if temp_ty(*src, &live_in_block)? != PlanTypeV2::Range(f_range) {
                        return Err(err("WriteField RHS type mismatch"));
                    }
                }
                PlanOpV2::WriteRefField {
                    reference,
                    record,
                    field,
                    src,
                } => {
                    let (pty, _) = lookup_place_in_fn(plan_fn, *reference)
                        .ok_or_else(|| err("WriteRefField unknown reference"))?;
                    if pty != PlanTypeV2::MutableRef(ReferentType::Record(*record)) {
                        return Err(err("WriteRefField requires mutable Record reference"));
                    }
                    let f_range = lookup_record_field_range(plan, *record, *field)
                        .ok_or_else(|| err("WriteRefField unknown field"))?;
                    if temp_ty(*src, &live_in_block)? != PlanTypeV2::Range(f_range) {
                        return Err(err("WriteRefField RHS type mismatch"));
                    }
                }
                PlanOpV2::DerefWrite {
                    reference,
                    referent,
                    src,
                } => {
                    let (pty, _) = lookup_place_in_fn(plan_fn, *reference)
                        .ok_or_else(|| err("DerefWrite unknown reference"))?;
                    if pty != PlanTypeV2::MutableRef(*referent)
                        || !matches!(referent, ReferentType::Bool | ReferentType::Range(_))
                    {
                        return Err(err("DerefWrite requires mutable Bool or Range reference"));
                    }
                    let expected =
                        PlanTypeV2::from_value_type(referent.value_type()).map_err(err)?;
                    if temp_ty(*src, &live_in_block)? != expected {
                        return Err(err("DerefWrite RHS type mismatch"));
                    }
                }
                PlanOpV2::WriteShortCircuitSlot { slot, src } => {
                    let idx = slot.0 as usize;
                    if idx >= plan_fn.short_circuit_slots.len() {
                        return Err(err("WriteShortCircuitSlot OOB"));
                    }
                    if temp_ty(*src, &live_in_block)? != PlanTypeV2::Bool {
                        return Err(err("WriteShortCircuitSlot requires Bool temp"));
                    }
                    sc_live_in_block[idx] = true;
                    sc_written_anywhere[idx] = true;
                }
                PlanOpV2::ReadShortCircuitSlot { dst, slot } => {
                    let idx = slot.0 as usize;
                    if idx >= plan_fn.short_circuit_slots.len() || !sc_live_in_block[idx] {
                        return Err(err(
                            "ReadShortCircuitSlot OOB or not written on all incoming paths",
                        ));
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Bool,
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::WriteResultScrutineeSlot { slot, result, src } => {
                    let idx = slot.0 as usize;
                    let Some(decl) = plan_fn.result_scrutinee_slots.get(idx) else {
                        return Err(err("WriteResultScrutineeSlot OOB"));
                    };
                    if decl.result != *result
                        || temp_ty(*src, &live_in_block)? != PlanTypeV2::Result(*result)
                    {
                        return Err(err("WriteResultScrutineeSlot Result type mismatch"));
                    }
                    rs_live_in_block[idx] = true;
                    rs_written_anywhere[idx] = true;
                }
                PlanOpV2::BindResultPayload {
                    local,
                    slot,
                    result,
                    tag,
                } => {
                    let idx = slot.0 as usize;
                    let Some(decl) = plan_fn.result_scrutinee_slots.get(idx) else {
                        return Err(err("BindResultPayload slot OOB"));
                    };
                    if !rs_live_in_block[idx] || decl.result != *result {
                        return Err(err(
                            "BindResultPayload slot type mismatch or not written on all incoming paths",
                        ));
                    }
                    let expected_payload = lookup_result_payload_type(plan, *result, *tag)
                        .ok_or_else(|| err("BindResultPayload unknown ResultTypeId"))?;
                    let (lty, _) = lookup_place_in_fn(plan_fn, Place::Local(*local))
                        .ok_or_else(|| err("BindResultPayload unknown local"))?;
                    if lty != expected_payload {
                        return Err(err("BindResultPayload local type mismatch"));
                    }
                }
                PlanOpV2::ForwardResultError {
                    dst,
                    slot,
                    inner,
                    outer,
                } => {
                    let idx = slot.0 as usize;
                    let Some(decl) = plan_fn.result_scrutinee_slots.get(idx) else {
                        return Err(err("ForwardResultError slot OOB"));
                    };
                    if !rs_live_in_block[idx] || decl.result != *inner {
                        return Err(err(
                            "ForwardResultError slot type mismatch or not written on all incoming paths",
                        ));
                    }
                    let inner_err = lookup_result_payload_type(plan, *inner, ResultTag::Error)
                        .ok_or_else(|| err("ForwardResultError unknown inner ResultTypeId"))?;
                    let outer_err = lookup_result_payload_type(plan, *outer, ResultTag::Error)
                        .ok_or_else(|| err("ForwardResultError unknown outer ResultTypeId"))?;
                    if inner_err != outer_err
                        || plan_fn.return_type != Some(PlanTypeV2::Result(*outer))
                    {
                        return Err(err(
                            "ForwardResultError inner/outer failure type or return_type mismatch",
                        ));
                    }
                    def_temp(
                        *dst,
                        PlanTypeV2::Result(*outer),
                        &mut temp_def_block,
                        &mut live_in_block,
                    )?;
                }
                PlanOpV2::EnterCleanupScope { scope_id } => {
                    let valid = plan_fn.has_resource_custody_frame
                        && plan_fn
                            .cleanup_scopes
                            .get(*scope_id as usize)
                            .is_some_and(|s| s.scope_id == *scope_id && !s.owners_lifo.is_empty());
                    if !valid {
                        return Err(err("EnterCleanupScope invalid scope_id or custody frame"));
                    }
                }
                PlanOpV2::MarkCleanupOwnerInit { local } => {
                    let Some((lty, _)) = lookup_place_in_fn(plan_fn, Place::Local(*local)) else {
                        return Err(err("MarkCleanupOwnerInit unknown local"));
                    };
                    if !plan_fn.has_resource_custody_frame
                        || !plan_type_is_resource_bearing(executable, lty)
                        || !plan_fn
                            .cleanup_scopes
                            .iter()
                            .any(|s| s.owners_lifo.contains(local))
                    {
                        return Err(err(
                            "MarkCleanupOwnerInit local not a registered cleanup owner",
                        ));
                    }
                }
                PlanOpV2::CleanupLocalOwner { local, site } => {
                    let Some((lty, _)) = lookup_place_in_fn(plan_fn, Place::Local(*local)) else {
                        return Err(err("CleanupLocalOwner unknown local"));
                    };
                    if !plan_fn.has_resource_custody_frame
                        || (site.0 as usize) >= plan.stop_sites.len()
                        || !plan_type_is_resource_bearing(executable, lty)
                        || !plan_fn
                            .cleanup_scopes
                            .iter()
                            .any(|s| s.owners_lifo.contains(local))
                    {
                        return Err(err("CleanupLocalOwner local or stop site invalid"));
                    }
                }
                PlanOpV2::CleanupParamOwner { param, site } => {
                    let Some((pty, _)) = lookup_place_in_fn(plan_fn, Place::Parameter(*param))
                    else {
                        return Err(err("CleanupParamOwner unknown parameter"));
                    };
                    if !plan_fn.has_resource_custody_frame
                        || (site.0 as usize) >= plan.stop_sites.len()
                        || !plan_type_is_resource_bearing(executable, pty)
                        || !plan_fn.cleanup_params_lifo.contains(param)
                    {
                        return Err(err("CleanupParamOwner parameter or stop site invalid"));
                    }
                }
                PlanOpV2::ResetTempRegionCounter { counter } => {
                    let idx = counter.0 as usize;
                    if idx >= plan_fn.temp_region_counters.len() {
                        return Err(err("ResetTempRegionCounter OOB"));
                    }
                    tc_live_in_block[idx] = true;
                    tc_reset_anywhere[idx] = true;
                }
                PlanOpV2::IncrementTempRegionCounter { counter } => {
                    let idx = counter.0 as usize;
                    if idx >= plan_fn.temp_region_counters.len() || !tc_live_in_block[idx] {
                        return Err(err(
                            "IncrementTempRegionCounter OOB or not reset on all incoming paths",
                        ));
                    }
                }
                PlanOpV2::RetireTempRegionOwners { counter, site } => {
                    let idx = counter.0 as usize;
                    if idx >= plan_fn.temp_region_counters.len()
                        || !tc_live_in_block[idx]
                        || (site.0 as usize) >= plan.stop_sites.len()
                    {
                        return Err(err(
                            "RetireTempRegionOwners OOB, uninitialized counter, or invalid stop site",
                        ));
                    }
                }
            }
        }

        match block.terminator {
            PlanTerminatorV2::Goto { target } => {
                if (target.0 as usize) >= plan_fn.blocks.len() {
                    return Err(err("Goto target OOB"));
                }
            }
            PlanTerminatorV2::Branch {
                cond,
                then_target,
                else_target,
            } => {
                if temp_ty(cond, &live_in_block)? != PlanTypeV2::Bool {
                    return Err(err("Branch condition must be Bool"));
                }
                if (then_target.0 as usize) >= plan_fn.blocks.len()
                    || (else_target.0 as usize) >= plan_fn.blocks.len()
                {
                    return Err(err("Branch target OOB"));
                }
            }
            PlanTerminatorV2::BranchResult {
                slot,
                result,
                ok_target,
                error_target,
            } => {
                let idx = slot.0 as usize;
                let Some(decl) = plan_fn.result_scrutinee_slots.get(idx) else {
                    return Err(err("BranchResult slot OOB"));
                };
                if !rs_live_in_block[idx] || decl.result != result {
                    return Err(err(
                        "BranchResult slot type mismatch or not written before dispatch",
                    ));
                }
                if ok_target == error_target
                    || (ok_target.0 as usize) >= plan_fn.blocks.len()
                    || (error_target.0 as usize) >= plan_fn.blocks.len()
                {
                    return Err(err("BranchResult targets invalid or identical"));
                }
            }
            PlanTerminatorV2::ReturnValue { value, site } => {
                if (site.0 as usize) >= plan.stop_sites.len() {
                    return Err(err("ReturnValue stop site OOB"));
                }
                let Some(expected) = plan_fn.return_type else {
                    return Err(err("ReturnValue in void function"));
                };
                if temp_ty(value, &live_in_block)? != expected {
                    return Err(err("ReturnValue type mismatch"));
                }
            }
            PlanTerminatorV2::ReturnVoid => {
                if plan_fn.return_type.is_some() {
                    return Err(err("ReturnVoid in value-returning function"));
                }
            }
        }
    }

    if temp_def_block.iter().any(Option::is_none) {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "unused or undefined TempId declaration in plan_fn.temps",
        ));
    }
    if sc_written_anywhere.contains(&false) {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "unwritten ShortCircuitSlotId in plan_fn.short_circuit_slots",
        ));
    }
    if rs_written_anywhere.contains(&false) {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "unwritten ResultScrutineeSlotId in plan_fn.result_scrutinee_slots",
        ));
    }
    if tc_reset_anywhere.contains(&false) {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "unreset TempRegionCounterId in plan_fn.temp_region_counters",
        ));
    }

    Ok(())
}

fn lookup_record_field_range(
    plan: &NativePlanV2,
    record: RecordId,
    field: FieldId,
) -> Option<RangeTypeId> {
    let rec = plan.records.iter().find(|r| r.id == record)?;
    rec.fields.iter().find(|f| f.id == field).map(|f| f.range)
}

fn find_temp_point(
    temp_flow: Option<&TempFlow>,
    block: BasicBlockId,
    stmt: usize,
) -> Option<&Point> {
    temp_flow.and_then(|tf| {
        tf.points
            .iter()
            .find(|p| p.block == block && p.statement == stmt)
    })
}

struct MirReplayCursor<'p> {
    executable: &'p CheckedExecutable,
    plan: &'p NativePlanV2,
    plan_fn: &'p PlanFunctionV2,
    visited_blocks: Vec<bool>,
    visited_ops: Vec<Vec<bool>>,
    used_stop_sites: &'p mut [bool],
    used_call_sites: &'p mut [bool],
    cur_block: PlanBlockId,
    cur_op: usize,
}

impl<'p> MirReplayCursor<'p> {
    fn err(&self, message: &'static str) -> PlanValidationError {
        PlanValidationError::new(Some(self.plan_fn.id), Some(self.cur_block), message)
    }

    fn enter_block(
        &mut self,
        block: PlanBlockId,
        expected_mir_block: BasicBlockId,
        expect_mir_entry: bool,
    ) -> Result<(), PlanValidationError> {
        let idx = block.0 as usize;
        let Some(pb) = self.plan_fn.blocks.get(idx) else {
            return Err(PlanValidationError::new(
                Some(self.plan_fn.id),
                Some(block),
                "cursor target block OOB",
            ));
        };
        if self.visited_blocks[idx] {
            return Err(PlanValidationError::new(
                Some(self.plan_fn.id),
                Some(block),
                "plan block visited more than once during 1-to-1 MIR replay",
            ));
        }
        if pb.mir_block != expected_mir_block || pb.is_mir_entry != expect_mir_entry {
            return Err(PlanValidationError::new(
                Some(self.plan_fn.id),
                Some(block),
                "plan block MIR ownership mismatch",
            ));
        }
        self.visited_blocks[idx] = true;
        self.cur_block = block;
        self.cur_op = 0;
        Ok(())
    }

    fn next_op(&mut self) -> Result<&'p PlanOpV2, PlanValidationError> {
        let b_idx = self.cur_block.0 as usize;
        let pb = &self.plan_fn.blocks[b_idx];
        let Some(op) = pb.ops.get(self.cur_op) else {
            return Err(self.err("missing expected ANF PlanOpV2 in block"));
        };
        self.visited_ops[b_idx][self.cur_op] = true;
        self.cur_op += 1;
        Ok(op)
    }

    fn expect_end_of_ops(&self) -> Result<PlanTerminatorV2, PlanValidationError> {
        let b_idx = self.cur_block.0 as usize;
        let pb = &self.plan_fn.blocks[b_idx];
        if self.cur_op != pb.ops.len() {
            return Err(self.err("unexpected trailing ANF PlanOpV2 in block"));
        }
        Ok(pb.terminator)
    }

    fn check_stop_site(
        &mut self,
        site: StopSiteId,
        op_span: Span,
        expr_span: Option<Span>,
        range: Option<RangeTypeId>,
    ) -> Result<(), PlanValidationError> {
        let idx = site.0 as usize;
        let Some(actual) = self.plan.stop_sites.get(idx) else {
            return Err(self.err("StopSiteId OOB"));
        };
        let expected = match expr_span {
            Some(es) => BowfinStopSiteV2::expression(op_span, es, range),
            None => BowfinStopSiteV2::operation_only(op_span),
        }
        .map_err(|m| self.err(m))?;
        if *actual != expected {
            return Err(self.err("BowfinStopSiteV2 coordinates disagree with MIR span"));
        }
        self.used_stop_sites[idx] = true;
        Ok(())
    }

    fn check_call_site(
        &mut self,
        call_site: CallSiteId,
        callee: FunctionId,
        span: Span,
    ) -> Result<(), PlanValidationError> {
        let idx = call_site.0 as usize;
        let Some(actual) = self.plan.call_sites.get(idx) else {
            return Err(self.err("CallSiteId OOB"));
        };
        let expected = BowfinCallSiteV2::new(callee, span).map_err(|m| self.err(m))?;
        if *actual != expected {
            return Err(self.err("BowfinCallSiteV2 coordinates disagree with MIR call"));
        }
        self.used_call_sites[idx] = true;
        Ok(())
    }

    fn expect_op_fuel(&mut self, op_span: Span) -> Result<(), PlanValidationError> {
        match self.next_op()? {
            PlanOpV2::ChargeFuel { units: 1, site } => {
                self.check_stop_site(*site, op_span, None, None)
            }
            _ => Err(self.err("expected 1-unit operation ChargeFuel at MIR boundary")),
        }
    }

    fn expect_expr_fuel(
        &mut self,
        op_span: Span,
        expr_span: Span,
    ) -> Result<(), PlanValidationError> {
        match self.next_op()? {
            PlanOpV2::ChargeFuel { units: 1, site } => {
                self.check_stop_site(*site, op_span, Some(expr_span), None)
            }
            _ => Err(self.err("expected 1-unit expression ChargeFuel")),
        }
    }

    fn replay_cleanup_owner_init(
        &mut self,
        mir_fn: &MirFunction,
        bb_id: BasicBlockId,
        stmt_idx: usize,
        expected_local: LocalId,
    ) -> Result<(), PlanValidationError> {
        let Some(flow) = &mir_fn.cleanup else {
            return Ok(());
        };
        let block_flow = flow
            .blocks
            .get(bb_id.0)
            .ok_or_else(|| self.err("missing cleanup block row in MIR"))?;
        let Some(init) = block_flow
            .initialize
            .iter()
            .find(|i| i.statement == stmt_idx)
        else {
            return Ok(());
        };
        if init.local != expected_local {
            return Err(self.err("MIR cleanup Initialization local mismatch"));
        }
        self.expect_op_fuel(init.origin.span)?;
        match self.next_op()? {
            PlanOpV2::MarkCleanupOwnerInit { local } if *local == expected_local => Ok(()),
            _ => Err(self.err("MarkCleanupOwnerInit mismatch after Let or BindResult")),
        }
    }

    fn replay_cleanup_exit(
        &mut self,
        mir_fn: &MirFunction,
        bb_id: BasicBlockId,
    ) -> Result<Option<Span>, PlanValidationError> {
        let Some(flow) = &mir_fn.cleanup else {
            return Ok(None);
        };
        let block_flow = flow
            .blocks
            .get(bb_id.0)
            .ok_or_else(|| self.err("missing cleanup block row in MIR"))?;
        if block_flow.exit.is_empty() {
            return Ok(None);
        }
        let exit_span = block_flow
            .exit_origin
            .ok_or_else(|| self.err("missing cleanup exit_origin in MIR"))?
            .span;
        for scope_id in &block_flow.exit {
            self.expect_op_fuel(exit_span)?;
            let scope_decl = self
                .plan_fn
                .cleanup_scopes
                .get(scope_id.0)
                .ok_or_else(|| self.err("cleanup ScopeId OOB in replay"))?;
            for &expected_local in &scope_decl.owners_lifo {
                match self.next_op()? {
                    PlanOpV2::CleanupLocalOwner { local, site } if *local == expected_local => {
                        self.check_stop_site(*site, exit_span, None, None)?;
                    }
                    _ => return Err(self.err("CleanupLocalOwner LIFO correspondence mismatch")),
                }
            }
        }
        Ok(Some(exit_span))
    }

    fn replay_return_cleanup(
        &mut self,
        mir_fn: &MirFunction,
        bb_id: BasicBlockId,
        default_term_span: Span,
    ) -> Result<Span, PlanValidationError> {
        let active_span = self
            .replay_cleanup_exit(mir_fn, bb_id)?
            .unwrap_or(default_term_span);
        for &expected_param in &self.plan_fn.cleanup_params_lifo {
            match self.next_op()? {
                PlanOpV2::CleanupParamOwner { param, site } if *param == expected_param => {
                    self.check_stop_site(*site, active_span, None, None)?;
                }
                _ => return Err(self.err("CleanupParamOwner correspondence mismatch")),
            }
        }
        Ok(active_span)
    }

    fn replay_finish_temporary(
        &mut self,
        temp_flow: &TempFlow,
        point: &Point,
        push_op_span: Span,
        root_is_registered_temp: bool,
    ) -> Result<(), PlanValidationError> {
        if !point.complete {
            return Ok(());
        }
        let reg = temp_flow
            .regions
            .get(point.region.0)
            .ok_or_else(|| self.err("temporary region OOB in replay"))?;
        let expected_counter = TempRegionCounterId(reg.id.0 as u32);
        self.expect_op_fuel(push_op_span)?;
        if !matches!(reg.destination, TempDestination::NoValue(_)) && root_is_registered_temp {
            self.expect_op_fuel(push_op_span)?;
        }
        self.expect_op_fuel(push_op_span)?;
        match self.next_op()? {
            PlanOpV2::RetireTempRegionOwners { counter, site } if *counter == expected_counter => {
                self.check_stop_site(*site, reg.retirement.span, None, None)?;
            }
            _ => return Err(self.err("RetireTempRegionOwners mismatch in FinishTemporary")),
        }
        self.expect_op_fuel(reg.retirement.span)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn replay_point_expr(
        &mut self,
        program: &hir::Program,
        mir_block: BasicBlockId,
        expr: &TypedExpr,
        base_op_span: Span,
        temp_flow: Option<&TempFlow>,
        point: Option<&Point>,
    ) -> Result<TempId, PlanValidationError> {
        if let (Some(tf), Some(p)) = (temp_flow, point) {
            let reg = tf
                .regions
                .get(p.region.0)
                .ok_or_else(|| self.err("temporary region OOB in replay"))?;
            let expected_counter = TempRegionCounterId(reg.id.0 as u32);
            if p.begin {
                self.expect_op_fuel(base_op_span)?;
                match self.next_op()? {
                    PlanOpV2::ResetTempRegionCounter { counter }
                        if *counter == expected_counter => {}
                    _ => return Err(self.err("ResetTempRegionCounter mismatch at point begin")),
                }
            }
            let push_op_span = if p.begin {
                reg.origin.span
            } else {
                base_op_span
            };
            let site_id = p
                .site
                .ok_or_else(|| self.err("missing root SiteId in temporary Point"))?;
            let val =
                self.replay_expr_at_site(program, mir_block, expr, 1, push_op_span, tf, site_id)?;
            let site_meta = tf
                .sites
                .get(site_id.0)
                .ok_or_else(|| self.err("temporary SiteId OOB"))?;
            let root_is_registered_temp =
                site_meta.result_plan.is_some() || site_meta.plan.is_some();
            self.replay_finish_temporary(tf, p, push_op_span, root_is_registered_temp)?;
            Ok(val)
        } else {
            self.replay_expr_plain(program, mir_block, expr, 1, base_op_span)
        }
    }

    fn replay_expr_plain(
        &mut self,
        program: &hir::Program,
        mir_block: BasicBlockId,
        expr: &TypedExpr,
        depth: u32,
        op_span: Span,
    ) -> Result<TempId, PlanValidationError> {
        self.replay_expr_core(program, mir_block, expr, depth, op_span, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn replay_expr_at_site(
        &mut self,
        program: &hir::Program,
        mir_block: BasicBlockId,
        expr: &TypedExpr,
        depth: u32,
        parent_op_span: Span,
        temp_flow: &TempFlow,
        site_id: SiteId,
    ) -> Result<TempId, PlanValidationError> {
        let site_meta = temp_flow
            .sites
            .get(site_id.0)
            .ok_or_else(|| self.err("temporary SiteId OOB in replay"))?;
        let active_op_span = site_meta.origin.span;
        let dst = self.replay_expr_core(
            program,
            mir_block,
            expr,
            depth,
            active_op_span,
            Some(temp_flow),
            Some(site_id),
        )?;
        if site_meta.result_plan.is_some() || site_meta.plan.is_some() {
            self.expect_expr_fuel(parent_op_span, expr.span)?;
            let expected_counter = TempRegionCounterId(site_meta.region.0 as u32);
            match self.next_op()? {
                PlanOpV2::IncrementTempRegionCounter { counter }
                    if *counter == expected_counter => {}
                _ => return Err(self.err("IncrementTempRegionCounter mismatch after SiteEval")),
            }
        }
        Ok(dst)
    }

    #[allow(clippy::too_many_arguments)]
    fn replay_child_expr(
        &mut self,
        program: &hir::Program,
        mir_block: BasicBlockId,
        child_expr: &TypedExpr,
        depth: u32,
        active_op_span: Span,
        temp_flow: Option<&TempFlow>,
        parent_site: Option<SiteId>,
        child_idx: usize,
    ) -> Result<TempId, PlanValidationError> {
        if let (Some(tf), Some(ps)) = (temp_flow, parent_site) {
            let child_site = tf
                .sites
                .get(ps.0)
                .and_then(|s| s.children.get(child_idx))
                .copied()
                .ok_or_else(|| self.err("missing child SiteId in replay"))?;
            self.replay_expr_at_site(
                program,
                mir_block,
                child_expr,
                depth,
                active_op_span,
                tf,
                child_site,
            )
        } else {
            self.replay_expr_plain(program, mir_block, child_expr, depth, active_op_span)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn replay_expr_core(
        &mut self,
        program: &hir::Program,
        mir_block: BasicBlockId,
        expr: &TypedExpr,
        depth: u32,
        op_span: Span,
        temp_flow: Option<&TempFlow>,
        site_id: Option<SiteId>,
    ) -> Result<TempId, PlanValidationError> {
        let expr_ty = PlanTypeV2::from_expr_type(expr.ty).map_err(|m| self.err(m))?;
        self.expect_expr_fuel(op_span, expr.span)?;
        match self.next_op()? {
            PlanOpV2::CheckExprDepth {
                depth: actual_d,
                site,
            } if *actual_d == depth => {
                self.check_stop_site(*site, op_span, Some(expr.span), None)?;
            }
            _ => return Err(self.err("expected matching CheckExprDepth after ChargeFuel")),
        }

        let next_depth = depth
            .checked_add(1)
            .ok_or_else(|| self.err("expression depth overflow"))?;

        match &expr.kind {
            ExprKind::BoolLiteral(expected) => match self.next_op()? {
                PlanOpV2::ConstBool { dst, value } if value == expected => Ok(*dst),
                _ => Err(self.err("ConstBool mismatch")),
            },
            ExprKind::IntegerLiteral(expected) => match self.next_op()? {
                PlanOpV2::ConstInt { dst, value } if value == expected => Ok(*dst),
                _ => Err(self.err("ConstInt mismatch")),
            },
            ExprKind::FormedRangeLiteral(expected) => {
                let ExprType::Range(expected_range) = expr.ty else {
                    return Err(self.err("FormedRangeLiteral type mismatch"));
                };
                match self.next_op()? {
                    PlanOpV2::CheckedRangeConst {
                        dst,
                        range,
                        value,
                        site,
                    } if *range == expected_range && value == expected => {
                        self.check_stop_site(
                            *site,
                            op_span,
                            Some(expr.span),
                            Some(expected_range),
                        )?;
                        Ok(*dst)
                    }
                    _ => Err(self.err("CheckedRangeConst mismatch")),
                }
            }
            ExprKind::Parameter(pid) => {
                let expected_place = Place::Parameter(*pid);
                if plan_type_is_resource_bearing(self.executable, expr_ty) {
                    match self.next_op()? {
                        PlanOpV2::MovePlace { dst, place } if *place == expected_place => Ok(*dst),
                        _ => Err(self.err("Parameter MovePlace mismatch")),
                    }
                } else {
                    match self.next_op()? {
                        PlanOpV2::ReadPlace { dst, place } if *place == expected_place => Ok(*dst),
                        _ => Err(self.err("Parameter ReadPlace mismatch")),
                    }
                }
            }
            ExprKind::Local(lid) => {
                let expected_place = Place::Local(*lid);
                if plan_type_is_resource_bearing(self.executable, expr_ty) {
                    match self.next_op()? {
                        PlanOpV2::MovePlace { dst, place } if *place == expected_place => Ok(*dst),
                        _ => Err(self.err("Local MovePlace mismatch")),
                    }
                } else {
                    match self.next_op()? {
                        PlanOpV2::ReadPlace { dst, place } if *place == expected_place => Ok(*dst),
                        _ => Err(self.err("Local ReadPlace mismatch")),
                    }
                }
            }
            ExprKind::Borrow { kind, place } => match self.next_op()? {
                PlanOpV2::BorrowPlace {
                    dst,
                    kind: actual_k,
                    place: actual_p,
                    ..
                } if actual_k == kind && actual_p == place => Ok(*dst),
                _ => Err(self.err("BorrowPlace mismatch")),
            },
            ExprKind::Deref { reference } => match self.next_op()? {
                PlanOpV2::DerefRead {
                    dst,
                    reference: actual_r,
                    ..
                } if actual_r == reference => Ok(*dst),
                _ => Err(self.err("DerefRead mismatch")),
            },
            ExprKind::CopyFieldRead {
                owner,
                record,
                field,
            } => match self.next_op()? {
                PlanOpV2::ReadField {
                    dst,
                    owner: ao,
                    record: ar,
                    field: af,
                } if ao == owner && ar == record && af == field => Ok(*dst),
                _ => Err(self.err("ReadField mismatch")),
            },
            ExprKind::CopyReferenceFieldRead {
                reference,
                record,
                field,
            } => match self.next_op()? {
                PlanOpV2::ReadRefField {
                    dst,
                    reference: aref,
                    record: ar,
                    field: af,
                } if aref == reference && ar == record && af == field => Ok(*dst),
                _ => Err(self.err("ReadRefField mismatch")),
            },
            ExprKind::RecordConstruct { record, fields } => {
                let mut written = Vec::with_capacity(fields.len());
                if let (Some(tf), Some(ps)) = (temp_flow, site_id) {
                    let parent_meta = tf
                        .sites
                        .get(ps.0)
                        .ok_or_else(|| self.err("RecordConstruct parent site OOB"))?;
                    for (f_idx, init) in fields.iter().enumerate() {
                        let check_step_fuel = |c: &mut Self| -> Result<(), PlanValidationError> {
                            if f_idx == 0 {
                                c.expect_expr_fuel(op_span, expr.span)
                            } else {
                                c.expect_op_fuel(fields[f_idx - 1].span)
                            }
                        };
                        let child_site = *parent_meta
                            .children
                            .get(f_idx)
                            .ok_or_else(|| self.err("RecordConstruct missing child SiteId"))?;
                        let child_meta = tf
                            .sites
                            .get(child_site.0)
                            .ok_or_else(|| self.err("RecordConstruct child site OOB"))?;
                        let expected_counter = TempRegionCounterId(child_meta.region.0 as u32);
                        check_step_fuel(self)?;
                        check_step_fuel(self)?;
                        match self.next_op()? {
                            PlanOpV2::ResetTempRegionCounter { counter }
                                if *counter == expected_counter => {}
                            _ => {
                                return Err(self
                                    .err("RecordConstruct child ResetTempRegionCounter mismatch"));
                            }
                        }
                        let t = self.replay_expr_at_site(
                            program,
                            mir_block,
                            &init.value,
                            next_depth,
                            init.span,
                            tf,
                            child_site,
                        )?;
                        check_step_fuel(self)?;
                        match self.next_op()? {
                            PlanOpV2::RetireTempRegionOwners { counter, site }
                                if *counter == expected_counter =>
                            {
                                self.check_stop_site(*site, init.span, None, None)?;
                            }
                            _ => {
                                return Err(self
                                    .err("RecordConstruct child RetireTempRegionOwners mismatch"));
                            }
                        }
                        self.expect_op_fuel(init.span)?;
                        written.push((init.field, t));
                    }
                    if let Some(last) = fields.last() {
                        self.expect_op_fuel(last.span)?;
                    } else {
                        self.expect_expr_fuel(op_span, expr.span)?;
                    }
                } else {
                    for init in fields {
                        let t = self.replay_expr_plain(
                            program,
                            mir_block,
                            &init.value,
                            next_depth,
                            op_span,
                        )?;
                        written.push((init.field, t));
                    }
                }
                let rec_decl = program.record(*record);
                let mut expected_decl_order = Vec::with_capacity(rec_decl.fields.len());
                for &fid in &rec_decl.fields {
                    let &(_, temp) = written
                        .iter()
                        .find(|&&(f, _)| f == fid)
                        .ok_or_else(|| self.err("missing written field in RecordConstruct"))?;
                    expected_decl_order.push((fid, temp));
                }
                match self.next_op()? {
                    PlanOpV2::ConstructRecord {
                        dst,
                        record: ar,
                        fields_in_decl_order,
                    } if ar == record && *fields_in_decl_order == expected_decl_order => Ok(*dst),
                    _ => Err(self.err("ConstructRecord mismatch or wrong evaluation order")),
                }
            }
            ExprKind::ResultConstruct {
                result,
                tag,
                payload,
                ..
            } => {
                let payload_t = self.replay_child_expr(
                    program, mir_block, payload, next_depth, op_span, temp_flow, site_id, 0,
                )?;
                self.expect_expr_fuel(op_span, expr.span)?;
                if matches!(payload.ty, ExprType::Result(_) | ExprType::Resource(_)) {
                    self.expect_expr_fuel(op_span, expr.span)?;
                }
                match self.next_op()? {
                    PlanOpV2::ConstructResult {
                        dst,
                        result: ar,
                        tag: at,
                        payload: ap,
                    } if ar == result && at == tag && *ap == payload_t => Ok(*dst),
                    _ => Err(self.err("ConstructResult mismatch")),
                }
            }
            ExprKind::TrustedCall {
                operation,
                arguments,
            } => {
                let Some(active_site) = site_id else {
                    return Err(self.err("TrustedCall missing temporary SiteId in replay"));
                };
                let Some(approved) = self.executable.trusted.as_ref() else {
                    return Err(self.err("TrustedCall without approved trusted profile in replay"));
                };
                for _ in 0..approved.invocations.len() {
                    self.expect_expr_fuel(op_span, expr.span)?;
                }
                let inv = approved
                    .invocations
                    .iter()
                    .find(|p| {
                        p.function == self.plan_fn.id
                            && p.site == active_site
                            && p.operation == *operation
                            && p.source == expr.span
                    })
                    .ok_or_else(|| {
                        self.err("TrustedCall missing matching approved Invocation in replay")
                    })?;
                let op_desc = approved
                    .catalog
                    .operation(*operation)
                    .ok_or_else(|| self.err("TrustedCall unknown catalog operation in replay"))?;
                let mut expected_args = Vec::with_capacity(arguments.len());
                for (a_idx, arg) in arguments.iter().enumerate() {
                    expected_args.push(self.replay_child_expr(
                        program, mir_block, arg, next_depth, op_span, temp_flow, site_id, a_idx,
                    )?);
                }
                match op_desc.binding {
                    Binding::SensorOpenV1 => {
                        if !expected_args.is_empty() {
                            return Err(self.err("SensorOpenV1 unexpected argument count"));
                        }
                        match self.next_op()? {
                            PlanOpV2::TrustedOpen {
                                dst,
                                ordinal,
                                result,
                                call_site,
                            } if *ordinal as usize == inv.ordinal && *result == inv.result => {
                                self.check_stop_site(*call_site, op_span, Some(expr.span), None)?;
                                Ok(*dst)
                            }
                            _ => Err(self.err("TrustedOpen correspondence mismatch")),
                        }
                    }
                    Binding::SensorReadV1 => {
                        if expected_args.len() != 1 {
                            return Err(self.err("SensorReadV1 unexpected argument count"));
                        }
                        match self.next_op()? {
                            PlanOpV2::TrustedRead {
                                dst,
                                ordinal,
                                result,
                                sensor_ref,
                                call_site,
                            } if *ordinal as usize == inv.ordinal
                                && *result == inv.result
                                && *sensor_ref == expected_args[0] =>
                            {
                                self.check_stop_site(*call_site, op_span, Some(expr.span), None)?;
                                Ok(*dst)
                            }
                            _ => Err(self.err("TrustedRead correspondence mismatch")),
                        }
                    }
                    Binding::SensorFinishV1 => {
                        if expected_args.len() != 1 {
                            return Err(self.err("SensorFinishV1 unexpected argument count"));
                        }
                        let comp = inv
                            .completion
                            .as_ref()
                            .ok_or_else(|| self.err("SensorFinishV1 lacks CompletionPlan"))?;
                        match self.next_op()? {
                            PlanOpV2::TrustedFinish {
                                dst,
                                ordinal,
                                result,
                                sensor,
                                call_site,
                                cleanup_site,
                                deliver_site,
                            } if *ordinal as usize == inv.ordinal
                                && *result == inv.result
                                && *sensor == expected_args[0] =>
                            {
                                self.check_stop_site(*call_site, op_span, Some(expr.span), None)?;
                                self.check_stop_site(
                                    *cleanup_site,
                                    comp.cleanup.span,
                                    Some(inv.source),
                                    None,
                                )?;
                                self.check_stop_site(
                                    *deliver_site,
                                    comp.delivery.span,
                                    Some(inv.source),
                                    None,
                                )?;
                                Ok(*dst)
                            }
                            _ => Err(self.err("TrustedFinish correspondence mismatch")),
                        }
                    }
                    Binding::SensorReleaseV1 => {
                        Err(self.err("cleanup-only SensorReleaseV1 in expression replay"))
                    }
                }
            }
            ExprKind::Call {
                function: callee,
                arguments,
            } => {
                let mut expected_args = Vec::with_capacity(arguments.len());
                for (a_idx, arg) in arguments.iter().enumerate() {
                    expected_args.push(self.replay_child_expr(
                        program, mir_block, arg, next_depth, op_span, temp_flow, site_id, a_idx,
                    )?);
                }
                self.expect_expr_fuel(op_span, expr.span)?;
                match self.next_op()? {
                    PlanOpV2::CheckCallDepth { site } => {
                        self.check_stop_site(*site, op_span, Some(expr.span), None)?;
                    }
                    _ => return Err(self.err("expected Call Invoke CheckCallDepth")),
                }
                match self.next_op()? {
                    PlanOpV2::CallValue {
                        dst,
                        callee: ac,
                        args,
                        call_site,
                        invoke_site,
                    } if ac == callee && *args == expected_args => {
                        self.check_call_site(*call_site, *callee, expr.span)?;
                        self.check_stop_site(*invoke_site, op_span, Some(expr.span), None)?;
                        Ok(*dst)
                    }
                    _ => Err(self.err("CallValue mismatch or reordered arguments")),
                }
            }
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => {
                let op_t = self.replay_child_expr(
                    program, mir_block, operand, next_depth, op_span, temp_flow, site_id, 0,
                )?;
                match self.next_op()? {
                    PlanOpV2::UnaryNot { dst, operand: ao } if *ao == op_t => Ok(*dst),
                    _ => Err(self.err("UnaryNot mismatch")),
                }
            }
            ExprKind::Binary {
                op: op @ (BinaryOp::And | BinaryOp::Or),
                left,
                right,
            } => {
                let left_t = self.replay_child_expr(
                    program, mir_block, left, next_depth, op_span, temp_flow, site_id, 0,
                )?;
                let PlanTerminatorV2::Branch {
                    cond,
                    then_target,
                    else_target,
                } = self.expect_end_of_ops()?
                else {
                    return Err(self.err("expected short-circuit Branch terminator"));
                };
                if cond != left_t {
                    return Err(self.err("short-circuit Branch condition mismatch"));
                }
                let (short_block, rhs_block, expected_short_val) = if *op == BinaryOp::And {
                    (else_target, then_target, false)
                } else {
                    (then_target, else_target, true)
                };

                // Validate short-circuit arm (must contain zero fuel charges).
                self.enter_block(short_block, mir_block, false)?;
                let short_const_t = match self.next_op()? {
                    PlanOpV2::ConstBool { dst, value } if *value == expected_short_val => *dst,
                    _ => return Err(self.err("short-circuit arm ConstBool mismatch")),
                };
                let sc_slot: ShortCircuitSlotId = match self.next_op()? {
                    PlanOpV2::WriteShortCircuitSlot { slot, src } if *src == short_const_t => *slot,
                    _ => return Err(self.err("short-circuit arm WriteShortCircuitSlot mismatch")),
                };
                let PlanTerminatorV2::Goto {
                    target: join_from_short,
                } = self.expect_end_of_ops()?
                else {
                    return Err(self.err("short-circuit arm must end with Goto join"));
                };

                // Validate evaluated-RHS arm.
                self.enter_block(rhs_block, mir_block, false)?;
                let right_t = self.replay_child_expr(
                    program, mir_block, right, next_depth, op_span, temp_flow, site_id, 1,
                )?;
                match self.next_op()? {
                    PlanOpV2::WriteShortCircuitSlot { slot, src }
                        if *slot == sc_slot && *src == right_t => {}
                    _ => return Err(self.err("RHS arm WriteShortCircuitSlot mismatch")),
                }
                let PlanTerminatorV2::Goto {
                    target: join_from_rhs,
                } = self.expect_end_of_ops()?
                else {
                    return Err(self.err("RHS arm must end with Goto join"));
                };
                if join_from_short != join_from_rhs {
                    return Err(self.err("short-circuit diamond join target mismatch"));
                }

                // Enter join block and read slot.
                self.enter_block(join_from_short, mir_block, false)?;
                match self.next_op()? {
                    PlanOpV2::ReadShortCircuitSlot { dst, slot } if *slot == sc_slot => Ok(*dst),
                    _ => Err(self.err("join block ReadShortCircuitSlot mismatch")),
                }
            }
            ExprKind::Binary {
                op: BinaryOp::Add,
                left,
                right,
            } => {
                let left_t = self.replay_child_expr(
                    program, mir_block, left, next_depth, op_span, temp_flow, site_id, 0,
                )?;
                let right_t = self.replay_child_expr(
                    program, mir_block, right, next_depth, op_span, temp_flow, site_id, 1,
                )?;
                let ExprType::Range(expected_range) = expr.ty else {
                    return Err(self.err("Add expression lacks Range type"));
                };
                match self.next_op()? {
                    PlanOpV2::CheckedAdd {
                        dst,
                        left: al,
                        right: ar,
                        range,
                        site,
                    } if *al == left_t && *ar == right_t && *range == expected_range => {
                        self.check_stop_site(
                            *site,
                            op_span,
                            Some(expr.span),
                            Some(expected_range),
                        )?;
                        Ok(*dst)
                    }
                    _ => Err(self.err("CheckedAdd mismatch or reordered operands")),
                }
            }
            ExprKind::Binary {
                op: BinaryOp::Subtract,
                left,
                right,
            } => {
                let left_t = self.replay_child_expr(
                    program, mir_block, left, next_depth, op_span, temp_flow, site_id, 0,
                )?;
                let right_t = self.replay_child_expr(
                    program, mir_block, right, next_depth, op_span, temp_flow, site_id, 1,
                )?;
                let ExprType::Range(expected_range) = expr.ty else {
                    return Err(self.err("Subtract expression lacks Range type"));
                };
                match self.next_op()? {
                    PlanOpV2::CheckedSub {
                        dst,
                        left: al,
                        right: ar,
                        range,
                        site,
                    } if *al == left_t && *ar == right_t && *range == expected_range => {
                        self.check_stop_site(
                            *site,
                            op_span,
                            Some(expr.span),
                            Some(expected_range),
                        )?;
                        Ok(*dst)
                    }
                    _ => Err(self.err("CheckedSub mismatch or reordered operands")),
                }
            }
            ExprKind::Binary {
                op: op @ (BinaryOp::LessEqual | BinaryOp::Equal),
                left,
                right,
            } => {
                let left_t = self.replay_child_expr(
                    program, mir_block, left, next_depth, op_span, temp_flow, site_id, 0,
                )?;
                let right_t = self.replay_child_expr(
                    program, mir_block, right, next_depth, op_span, temp_flow, site_id, 1,
                )?;
                if *op == BinaryOp::Equal && left.ty == ExprType::Bool {
                    match self.next_op()? {
                        PlanOpV2::CompareBoolEq {
                            dst,
                            left: al,
                            right: ar,
                        } if *al == left_t && *ar == right_t => Ok(*dst),
                        _ => Err(self.err("CompareBoolEq mismatch")),
                    }
                } else {
                    let expected_cmp = if *op == BinaryOp::LessEqual {
                        NumericCmpOp::LessEqual
                    } else {
                        NumericCmpOp::Equal
                    };
                    match self.next_op()? {
                        PlanOpV2::CompareNumeric {
                            dst,
                            op: actual_cmp,
                            left: al,
                            right: ar,
                        } if *actual_cmp == expected_cmp && *al == left_t && *ar == right_t => {
                            Ok(*dst)
                        }
                        _ => Err(self.err("CompareNumeric mismatch")),
                    }
                }
            }
            ExprKind::IfValue { .. } | ExprKind::FieldAccess(_) | ExprKind::OldField(_) => {
                Err(self.err("inadmissible MIR expression in replay"))
            }
        }
    }
}

fn validate_function_mir_correspondence(
    executable: &CheckedExecutable,
    plan: &NativePlanV2,
    plan_fn: &PlanFunctionV2,
    mir_fn: &MirFunction,
    used_stop_sites: &mut [bool],
    used_call_sites: &mut [bool],
) -> Result<(), PlanValidationError> {
    let program = &executable.program;
    let temp_flow = mir_fn.temporaries.as_ref();
    let visited_ops: Vec<Vec<bool>> = plan_fn
        .blocks
        .iter()
        .map(|b| vec![false; b.ops.len()])
        .collect();
    let mut cursor = MirReplayCursor {
        executable,
        plan,
        plan_fn,
        visited_blocks: vec![false; plan_fn.blocks.len()],
        visited_ops,
        used_stop_sites,
        used_call_sites,
        cur_block: plan_fn.entry_block,
        cur_op: 0,
    };

    // Track which ResultScrutineeSlotId each Match or Propagate dispatch block
    // assigns to its ok_target and error_target blocks so Pass 2 enforces exact
    // 1-to-1 slot correspondence at BindResult and ForwardError.
    let mir_block_count = mir_fn.blocks().len();
    let mut expected_incoming_slot: Vec<Option<ResultScrutineeSlotId>> =
        vec![None; mir_block_count];
    let mut observed_bind_or_forward_slot: Vec<Option<ResultScrutineeSlotId>> =
        vec![None; mir_block_count];

    for (bb_id, mir_block) in mir_fn.blocks() {
        let entry_pid = plan_fn.mir_block_entries[bb_id.0];
        cursor.enter_block(entry_pid, bb_id, true)?;

        if let Some(cleanup_flow) = &mir_fn.cleanup {
            let block_cleanup = cleanup_flow
                .blocks
                .get(bb_id.0)
                .ok_or_else(|| cursor.err("missing cleanup block row"))?;
            if let Some((scope, enter_origin)) = block_cleanup.enter {
                cursor.expect_op_fuel(enter_origin.span)?;
                let has_owners = plan_fn
                    .cleanup_scopes
                    .get(scope.0)
                    .is_some_and(|s| !s.owners_lifo.is_empty());
                if has_owners {
                    match cursor.next_op()? {
                        PlanOpV2::EnterCleanupScope { scope_id }
                            if *scope_id as usize == scope.0 => {}
                        _ => return Err(cursor.err("EnterCleanupScope correspondence mismatch")),
                    }
                }
            }
        }

        let stmts = mir_block.statements();
        for (stmt_idx, stmt) in stmts.iter().enumerate() {
            let point = find_temp_point(temp_flow, bb_id, stmt_idx);
            match stmt {
                Statement::Let {
                    local,
                    initializer,
                    span,
                } => {
                    cursor.expect_op_fuel(*span)?;
                    let val = cursor.replay_point_expr(
                        program,
                        bb_id,
                        initializer,
                        *span,
                        temp_flow,
                        point,
                    )?;
                    match cursor.next_op()? {
                        PlanOpV2::WriteLocal {
                            local: al,
                            src,
                            is_init: true,
                        } if al == local && *src == val => {}
                        _ => return Err(cursor.err("Let WriteLocal correspondence mismatch")),
                    }
                    cursor.replay_cleanup_owner_init(mir_fn, bb_id, stmt_idx, *local)?;
                }
                Statement::Assign { local, value, span } => {
                    cursor.expect_op_fuel(*span)?;
                    let val =
                        cursor.replay_point_expr(program, bb_id, value, *span, temp_flow, point)?;
                    match cursor.next_op()? {
                        PlanOpV2::WriteLocal {
                            local: al,
                            src,
                            is_init: false,
                        } if al == local && *src == val => {}
                        _ => return Err(cursor.err("Assign WriteLocal correspondence mismatch")),
                    }
                }
                Statement::ReplaceOwned {
                    local,
                    record,
                    value,
                    origin,
                    span,
                    ..
                } => {
                    cursor.expect_op_fuel(*span)?;
                    let val = if let (Some(tf), Some(p)) = (temp_flow, point) {
                        let reg = tf
                            .regions
                            .get(p.region.0)
                            .ok_or_else(|| cursor.err("ReplaceOwned region OOB"))?;
                        let expected_counter = TempRegionCounterId(reg.id.0 as u32);
                        if p.begin {
                            cursor.expect_op_fuel(*span)?;
                            match cursor.next_op()? {
                                PlanOpV2::ResetTempRegionCounter { counter }
                                    if *counter == expected_counter => {}
                                _ => {
                                    return Err(
                                        cursor.err("ReplaceOwned ResetTempRegionCounter mismatch")
                                    );
                                }
                            }
                        }
                        cursor.expect_op_fuel(origin.span)?;
                        let site_id = p
                            .site
                            .ok_or_else(|| cursor.err("ReplaceOwned missing SiteId"))?;
                        let v = cursor.replay_expr_at_site(
                            program,
                            bb_id,
                            value,
                            1,
                            origin.span,
                            tf,
                            site_id,
                        )?;
                        let site_meta = tf
                            .sites
                            .get(site_id.0)
                            .ok_or_else(|| cursor.err("ReplaceOwned site OOB"))?;
                        let root_is_reg =
                            site_meta.result_plan.is_some() || site_meta.plan.is_some();
                        cursor.replay_finish_temporary(tf, p, origin.span, root_is_reg)?;
                        v
                    } else {
                        cursor.expect_op_fuel(origin.span)?;
                        cursor.replay_expr_plain(program, bb_id, value, 1, origin.span)?
                    };
                    for _ in 0..5 {
                        cursor.expect_op_fuel(origin.span)?;
                    }
                    match cursor.next_op()? {
                        PlanOpV2::ReplaceOwnedRecord {
                            local: al,
                            record: ar,
                            src,
                        } if al == local && ar == record && *src == val => {}
                        _ => return Err(cursor.err("ReplaceOwnedRecord correspondence mismatch")),
                    }
                }
                Statement::CopyFieldAssign {
                    owner,
                    record,
                    field,
                    value,
                    span,
                    ..
                } => {
                    cursor.expect_op_fuel(*span)?;
                    let val =
                        cursor.replay_point_expr(program, bb_id, value, *span, temp_flow, point)?;
                    match cursor.next_op()? {
                        PlanOpV2::WriteField {
                            owner: ao,
                            record: ar,
                            field: af,
                            src,
                        } if ao == owner && ar == record && af == field && *src == val => {}
                        _ => return Err(cursor.err("CopyFieldAssign WriteField mismatch")),
                    }
                }
                Statement::CopyReferenceFieldAssign {
                    reference,
                    record,
                    field,
                    value,
                    span,
                    ..
                } => {
                    cursor.expect_op_fuel(*span)?;
                    let val =
                        cursor.replay_point_expr(program, bb_id, value, *span, temp_flow, point)?;
                    match cursor.next_op()? {
                        PlanOpV2::WriteRefField {
                            reference: aref,
                            record: ar,
                            field: af,
                            src,
                        } if aref == reference && ar == record && af == field && *src == val => {}
                        _ => {
                            return Err(
                                cursor.err("CopyReferenceFieldAssign WriteRefField mismatch")
                            )
                        }
                    }
                }
                Statement::DerefAssign {
                    reference,
                    value,
                    span,
                } => {
                    cursor.expect_op_fuel(*span)?;
                    let val =
                        cursor.replay_point_expr(program, bb_id, value, *span, temp_flow, point)?;
                    match cursor.next_op()? {
                        PlanOpV2::DerefWrite {
                            reference: aref,
                            src,
                            ..
                        } if aref == reference && *src == val => {}
                        _ => return Err(cursor.err("DerefAssign DerefWrite mismatch")),
                    }
                }
                Statement::CallNoValue {
                    function: callee,
                    arguments,
                    span,
                } => {
                    cursor.expect_op_fuel(*span)?;
                    let mut expected_args = Vec::with_capacity(arguments.len());
                    if let (Some(tf), Some(p)) = (temp_flow, point) {
                        let reg = tf
                            .regions
                            .get(p.region.0)
                            .ok_or_else(|| cursor.err("CallNoValue region OOB"))?;
                        let expected_counter = TempRegionCounterId(reg.id.0 as u32);
                        if p.begin {
                            cursor.expect_op_fuel(*span)?;
                            match cursor.next_op()? {
                                PlanOpV2::ResetTempRegionCounter { counter }
                                    if *counter == expected_counter => {}
                                _ => {
                                    return Err(
                                        cursor.err("CallNoValue ResetTempRegionCounter mismatch")
                                    );
                                }
                            }
                        }
                        let invoke_op_span = if p.begin { reg.origin.span } else { *span };
                        if reg.roots.len() != arguments.len() {
                            return Err(cursor.err("CallNoValue temporary root arity mismatch"));
                        }
                        for (pos, arg) in arguments.iter().enumerate() {
                            expected_args.push(cursor.replay_expr_at_site(
                                program,
                                bb_id,
                                arg,
                                1,
                                invoke_op_span,
                                tf,
                                reg.roots[pos],
                            )?);
                        }
                        cursor.expect_op_fuel(invoke_op_span)?;
                        match cursor.next_op()? {
                            PlanOpV2::CheckCallDepth { site } => {
                                cursor.check_stop_site(*site, invoke_op_span, None, None)?;
                            }
                            _ => {
                                return Err(
                                    cursor.err("CallNoValue Invoke CheckCallDepth mismatch")
                                );
                            }
                        }
                        match cursor.next_op()? {
                            PlanOpV2::CallVoid {
                                callee: ac,
                                args,
                                call_site,
                                invoke_site,
                            } if ac == callee && *args == expected_args => {
                                cursor.check_call_site(*call_site, *callee, *span)?;
                                cursor.check_stop_site(*invoke_site, invoke_op_span, None, None)?;
                            }
                            _ => {
                                return Err(cursor.err("CallVoid mismatch or reordered arguments"));
                            }
                        }
                        cursor.replay_finish_temporary(tf, p, invoke_op_span, false)?;
                    } else {
                        for arg in arguments {
                            expected_args
                                .push(cursor.replay_expr_plain(program, bb_id, arg, 1, *span)?);
                        }
                        cursor.expect_op_fuel(*span)?;
                        match cursor.next_op()? {
                            PlanOpV2::CheckCallDepth { site } => {
                                cursor.check_stop_site(*site, *span, None, None)?;
                            }
                            _ => {
                                return Err(
                                    cursor.err("CallNoValue Invoke CheckCallDepth mismatch")
                                );
                            }
                        }
                        match cursor.next_op()? {
                            PlanOpV2::CallVoid {
                                callee: ac,
                                args,
                                call_site,
                                invoke_site,
                            } if ac == callee && *args == expected_args => {
                                cursor.check_call_site(*call_site, *callee, *span)?;
                                cursor.check_stop_site(*invoke_site, *span, None, None)?;
                            }
                            _ => {
                                return Err(cursor.err("CallVoid mismatch or reordered arguments"));
                            }
                        }
                    }
                }
                Statement::BindResult {
                    result,
                    tag,
                    local,
                    pattern_origin,
                    ..
                } => {
                    cursor.expect_op_fuel(*pattern_origin)?;
                    cursor.expect_op_fuel(*pattern_origin)?;
                    let bound_slot = match cursor.next_op()? {
                        PlanOpV2::BindResultPayload {
                            local: al,
                            slot,
                            result: ar,
                            tag: at,
                        } if al == local && ar == result && at == tag => *slot,
                        _ => return Err(cursor.err("BindResultPayload correspondence mismatch")),
                    };
                    cursor.replay_cleanup_owner_init(mir_fn, bb_id, stmt_idx, *local)?;
                    cursor.expect_op_fuel(*pattern_origin)?;
                    observed_bind_or_forward_slot[bb_id.0] = Some(bound_slot);
                }
            }
        }

        let term_span = executable.origin(plan_fn.id, bb_id)?.span;
        let term_point = find_temp_point(temp_flow, bb_id, stmts.len());
        cursor.expect_op_fuel(term_span)?;

        match mir_block.terminator() {
            Terminator::Goto { target } => {
                let _ = cursor.replay_cleanup_exit(mir_fn, bb_id)?;
                let expected_target = plan_fn.mir_block_entries[target.0];
                match cursor.expect_end_of_ops()? {
                    PlanTerminatorV2::Goto { target: actual } if actual == expected_target => {}
                    _ => return Err(cursor.err("Goto terminator correspondence mismatch")),
                }
            }
            Terminator::Branch {
                condition,
                then_target,
                else_target,
            } => {
                let cond_t = cursor.replay_point_expr(
                    program, bb_id, condition, term_span, temp_flow, term_point,
                )?;
                let _ = cursor.replay_cleanup_exit(mir_fn, bb_id)?;
                let expected_then = plan_fn.mir_block_entries[then_target.0];
                let expected_else = plan_fn.mir_block_entries[else_target.0];
                match cursor.expect_end_of_ops()? {
                    PlanTerminatorV2::Branch {
                        cond,
                        then_target: at,
                        else_target: ae,
                    } if cond == cond_t && at == expected_then && ae == expected_else => {}
                    _ => return Err(cursor.err("Branch terminator correspondence mismatch")),
                }
            }
            Terminator::Match {
                result,
                scrutinee,
                ok_target,
                error_target,
            } => {
                let scrut_t = cursor.replay_point_expr(
                    program, bb_id, scrutinee, term_span, temp_flow, term_point,
                )?;
                cursor.expect_op_fuel(term_span)?;
                let written_slot = match cursor.next_op()? {
                    PlanOpV2::WriteResultScrutineeSlot {
                        slot,
                        result: ar,
                        src,
                    } if ar == result && *src == scrut_t => *slot,
                    _ => return Err(cursor.err("Match WriteResultScrutineeSlot mismatch")),
                };
                let _ = cursor.replay_cleanup_exit(mir_fn, bb_id)?;
                let expected_ok = plan_fn.mir_block_entries[ok_target.0];
                let expected_err = plan_fn.mir_block_entries[error_target.0];
                match cursor.expect_end_of_ops()? {
                    PlanTerminatorV2::BranchResult {
                        slot,
                        result: ar,
                        ok_target: ao,
                        error_target: ae,
                    } if slot == written_slot
                        && ar == *result
                        && ao == expected_ok
                        && ae == expected_err => {}
                    _ => return Err(cursor.err("Match BranchResult terminator mismatch")),
                }
                if expected_incoming_slot[ok_target.0]
                    .replace(written_slot)
                    .is_some()
                    || expected_incoming_slot[error_target.0]
                        .replace(written_slot)
                        .is_some()
                {
                    return Err(cursor.err("duplicate incoming Match target scrutinee slot"));
                }
            }
            Terminator::Propagate {
                operation,
                initializer,
                ok_target,
                error_target,
                ..
            } => {
                let init_t = cursor.replay_point_expr(
                    program,
                    bb_id,
                    initializer,
                    term_span,
                    temp_flow,
                    term_point,
                )?;
                cursor.expect_op_fuel(term_span)?;
                let written_slot = match cursor.next_op()? {
                    PlanOpV2::WriteResultScrutineeSlot {
                        slot,
                        result: ar,
                        src,
                    } if *ar == operation.inner && *src == init_t => *slot,
                    _ => return Err(cursor.err("Propagate WriteResultScrutineeSlot mismatch")),
                };
                let _ = cursor.replay_cleanup_exit(mir_fn, bb_id)?;
                let expected_ok = plan_fn.mir_block_entries[ok_target.0];
                let expected_err = plan_fn.mir_block_entries[error_target.0];
                match cursor.expect_end_of_ops()? {
                    PlanTerminatorV2::BranchResult {
                        slot,
                        result: ar,
                        ok_target: ao,
                        error_target: ae,
                    } if slot == written_slot
                        && ar == operation.inner
                        && ao == expected_ok
                        && ae == expected_err => {}
                    _ => return Err(cursor.err("Propagate BranchResult terminator mismatch")),
                }
                if expected_incoming_slot[ok_target.0]
                    .replace(written_slot)
                    .is_some()
                    || expected_incoming_slot[error_target.0]
                        .replace(written_slot)
                        .is_some()
                {
                    return Err(cursor.err("duplicate incoming Propagate target scrutinee slot"));
                }
            }
            Terminator::ForwardError { operation } => {
                cursor.expect_op_fuel(term_span)?;
                cursor.expect_op_fuel(term_span)?;
                let (fwd_dst, fwd_slot) = match cursor.next_op()? {
                    PlanOpV2::ForwardResultError {
                        dst,
                        slot,
                        inner,
                        outer,
                    } if *inner == operation.inner && *outer == operation.outer => (*dst, *slot),
                    _ => return Err(cursor.err("ForwardResultError correspondence mismatch")),
                };
                let active_span = cursor.replay_return_cleanup(mir_fn, bb_id, term_span)?;
                match cursor.expect_end_of_ops()? {
                    PlanTerminatorV2::ReturnValue { value, site } if value == fwd_dst => {
                        cursor.check_stop_site(site, active_span, None, None)?;
                    }
                    _ => return Err(cursor.err("ForwardError ReturnValue terminator mismatch")),
                }
                observed_bind_or_forward_slot[bb_id.0] = Some(fwd_slot);
            }
            Terminator::Return { value } => {
                let val_t = cursor
                    .replay_point_expr(program, bb_id, value, term_span, temp_flow, term_point)?;
                let active_span = cursor.replay_return_cleanup(mir_fn, bb_id, term_span)?;
                match cursor.expect_end_of_ops()? {
                    PlanTerminatorV2::ReturnValue { value: av, site } if av == val_t => {
                        cursor.check_stop_site(site, active_span, None, None)?;
                    }
                    _ => return Err(cursor.err("ReturnValue terminator correspondence mismatch")),
                }
            }
            Terminator::ReturnNoValue => {
                let _ = cursor.replay_return_cleanup(mir_fn, bb_id, term_span)?;
                match cursor.expect_end_of_ops()? {
                    PlanTerminatorV2::ReturnVoid => {}
                    _ => return Err(cursor.err("ReturnVoid terminator correspondence mismatch")),
                }
            }
        }
    }

    if expected_incoming_slot != observed_bind_or_forward_slot {
        return Err(PlanValidationError::new(
            Some(plan_fn.id),
            None,
            "ResultScrutineeSlotId handoff mismatch between Match/Propagate and BindResult/ForwardError",
        ));
    }

    if cursor.visited_blocks.contains(&false) {
        return Err(PlanValidationError::new(
            Some(plan_fn.id),
            None,
            "unvisited or injected PlanBlockV2 in function",
        ));
    }
    if cursor
        .visited_ops
        .iter()
        .any(|block_ops| block_ops.contains(&false))
    {
        return Err(PlanValidationError::new(
            Some(plan_fn.id),
            None,
            "unvisited or injected PlanOpV2 in function",
        ));
    }

    Ok(())
}
