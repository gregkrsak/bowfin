//! Independent 1-to-1 structural and semantic validator for `NativePlanV2`
//! against the original approved `CheckedExecutable` and `MirFunction` closure.
//!
//! Only `validate_plan` can mint a `ValidatedNativePlanV2` seal. Validation
//! performs two distinct passes:
//! 1. Low-level ABI, metadata-table, SSA single-definition/def-before-use,
//!    short-circuit slot initialization, and instruction type-soundness checks.
//! 2. An independent 1-to-1 cursor walk over the original approved MIR verifying
//!    exact operation order, written argument/initializer evaluation order,
//!    fuel/depth/range-trap sites, short-circuit diamonds, and zero orphaned or
//!    injected ANF blocks or instructions (`#117` Section 4.3).

use std::fmt;

use crate::execution::{CheckedExecutable, ExecutionError};
use crate::hir::{
    self, BinaryOp, BorrowKind, ExprKind, ExprType, FieldId, FunctionId, ParameterType, Place,
    RangeTypeId, RecordId, ReferentType, TypedExpr, UnaryOp, ValueType,
};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, MirFunction, Statement, Terminator};

use super::abi::{
    args_type_symbol, function_symbol, ret_type_symbol, BowfinCallSiteV2, BowfinStopSiteV2,
    BOWFIN_ABI_V2_VERSION, LLVM_DATALAYOUT_X86_64_LINUX_GNU, NO_RANGE_ID,
    TARGET_TRIPLE_X86_64_LINUX_GNU,
};
use super::admit::AdmittedProgramV2;
use super::plan::{
    CallSiteId, NativePlanV2, NumericCmpOp, PlanBlockId, PlanFunctionV2, PlanOpV2,
    PlanTerminatorV2, PlanTypeV2, ShortCircuitSlotId, StopSiteId, TempId,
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

/// Sealed witness proving `plan` has been verified 1-to-1 against `admitted`.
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
    if plan.target_triple != TARGET_TRIPLE_X86_64_LINUX_GNU {
        return Err(PlanValidationError::new(
            None,
            None,
            "mismatched target triple",
        ));
    }
    if plan.llvm_datalayout != LLVM_DATALAYOUT_X86_64_LINUX_GNU {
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

    validate_schema_tables(executable, closure, plan)?;
    validate_root_preflight(executable, plan)?;

    if plan.functions.len() != closure.len() {
        return Err(PlanValidationError::new(
            None,
            None,
            "plan function count does not match Contract closure",
        ));
    }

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
                "resource-bearing record present in Stage N2A plan.records",
            ));
        }
        let orig = program
            .records()
            .get(rec.id.0)
            .filter(|orig| orig.id == rec.id)
            .ok_or_else(|| {
                PlanValidationError::new(None, None, "unknown RecordId in plan.records")
            })?;
        if rec.name != orig.name || rec.fields.is_empty() || rec.fields.len() != orig.fields.len() {
            return Err(PlanValidationError::new(
                None,
                None,
                "plan.records layout disagrees with HIR Record",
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
    Ok(())
}

fn check_plan_type_registered(plan: &NativePlanV2, ty: PlanTypeV2) -> bool {
    match ty {
        PlanTypeV2::Bool | PlanTypeV2::IntLiteral => true,
        PlanTypeV2::Range(id) => plan.ranges.iter().any(|r| r.id == id),
        PlanTypeV2::Record(id) => plan.records.iter().any(|r| r.id == id),
        PlanTypeV2::SharedRef(r) | PlanTypeV2::MutableRef(r) => match r {
            ReferentType::Bool => true,
            ReferentType::Range(id) => plan.ranges.iter().any(|x| x.id == id),
            ReferentType::Record(id) => plan.records.iter().any(|x| x.id == id),
            ReferentType::Resource(_) => false,
        },
    }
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
    // block entries for both SSA `TempId`s and `ShortCircuitSlotId`s.
    let block_len = plan_fn.blocks.len();
    let temp_len = plan_fn.temps.len();
    let sc_len = plan_fn.short_circuit_slots.len();

    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); block_len];
    let mut block_gen_temps: Vec<Vec<bool>> = vec![vec![false; temp_len]; block_len];
    let mut block_gen_sc: Vec<Vec<bool>> = vec![vec![false; sc_len]; block_len];

    for (b_idx, block) in plan_fn.blocks.iter().enumerate() {
        let err = |msg: &'static str| PlanValidationError::new(Some(fn_id), Some(block.id), msg);
        for op in &block.ops {
            let defined_tid = match op {
                PlanOpV2::ConstBool { dst, .. }
                | PlanOpV2::ConstInt { dst, .. }
                | PlanOpV2::CheckedRangeConst { dst, .. }
                | PlanOpV2::ReadPlace { dst, .. }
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
                | PlanOpV2::CallValue { dst, .. }
                | PlanOpV2::ReadShortCircuitSlot { dst, .. } => Some(*dst),
                PlanOpV2::WriteShortCircuitSlot { slot, .. } => {
                    let s_idx = slot.0 as usize;
                    if s_idx >= sc_len {
                        return Err(err("WriteShortCircuitSlot OOB"));
                    }
                    block_gen_sc[b_idx][s_idx] = true;
                    None
                }
                PlanOpV2::ChargeFuel { .. }
                | PlanOpV2::CheckExprDepth { .. }
                | PlanOpV2::CheckCallDepth { .. }
                | PlanOpV2::CallVoid { .. }
                | PlanOpV2::WriteLocal { .. }
                | PlanOpV2::WriteField { .. }
                | PlanOpV2::WriteRefField { .. }
                | PlanOpV2::DerefWrite { .. } => None,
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
            } => {
                let tt = then_target.0 as usize;
                let et = else_target.0 as usize;
                if tt >= block_len || et >= block_len {
                    return Err(err("Branch target OOB"));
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
    for b_idx in 0..block_len {
        if b_idx == entry_idx || !reachable[b_idx] {
            avail_temps_in[b_idx].fill(false);
            avail_sc_in[b_idx].fill(false);
            avail_temps_out[b_idx].clone_from(&block_gen_temps[b_idx]);
            avail_sc_out[b_idx].clone_from(&block_gen_sc[b_idx]);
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
            }
            if !saw_pred {
                next_t_in.fill(false);
                next_sc_in.fill(false);
            }
            let mut next_t_out = next_t_in.clone();
            for (dst, &gen_t) in next_t_out.iter_mut().zip(&block_gen_temps[b_idx]) {
                *dst |= gen_t;
            }
            let mut next_sc_out = next_sc_in.clone();
            for (dst, &gen_sc) in next_sc_out.iter_mut().zip(&block_gen_sc[b_idx]) {
                *dst |= gen_sc;
            }
            if next_t_in != avail_temps_in[b_idx]
                || next_t_out != avail_temps_out[b_idx]
                || next_sc_in != avail_sc_in[b_idx]
                || next_sc_out != avail_sc_out[b_idx]
            {
                avail_temps_in[b_idx] = next_t_in;
                avail_temps_out[b_idx] = next_t_out;
                avail_sc_in[b_idx] = next_sc_in;
                avail_sc_out[b_idx] = next_sc_out;
                changed = true;
            }
        }
    }

    let mut temp_def_block: Vec<Option<PlanBlockId>> = vec![None; temp_len];
    let mut sc_written_anywhere = vec![false; sc_len];

    for block in &plan_fn.blocks {
        let b_idx = block.id.0 as usize;
        let mut live_in_block = avail_temps_in[b_idx].clone();
        let mut sc_live_in_block = avail_sc_in[b_idx].clone();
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
                    if *units == 0 || (site.0 as usize) >= plan.stop_sites.len() {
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
                    // Validate SSA dominance, ancestor/subrange or integer-literal
                    // operand pairings, and stop-site range metadata for addition.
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
                    // Validate that subtraction produces the left nominal range and
                    // subtracts that range, a declared subrange of it, or a literal.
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
                PlanOpV2::CallValue {
                    dst,
                    callee,
                    args,
                    call_site,
                } => {
                    if !closure.contains(callee) {
                        return Err(err("CallValue callee outside closure"));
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
                } => {
                    if !closure.contains(callee) {
                        return Err(err("CallVoid callee outside closure"));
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
                                "WriteLocal reassignment requires Bool or Range local in Stage N2A",
                            ));
                        }
                    }
                    if temp_ty(*src, &live_in_block)? != lty {
                        return Err(err("WriteLocal RHS type mismatch"));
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
                        return Err(err("WriteRefField requires &mut Record"));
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
                        return Err(err("DerefWrite requires &mut Bool or &mut Range"));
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
            PlanTerminatorV2::ReturnValue { value } => {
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
            "unused/undefined TempId declaration in plan_fn.temps",
        ));
    }
    if sc_written_anywhere.contains(&false) {
        return Err(PlanValidationError::new(
            Some(fn_id),
            None,
            "unwritten ShortCircuitSlotId in plan_fn.short_circuit_slots",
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

struct MirReplayCursor<'p> {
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

    fn replay_expr(
        &mut self,
        program: &hir::Program,
        mir_block: BasicBlockId,
        expr: &TypedExpr,
        depth: u32,
        op_span: Span,
    ) -> Result<TempId, PlanValidationError> {
        match self.next_op()? {
            PlanOpV2::ChargeFuel { units: 1, site } => {
                self.check_stop_site(*site, op_span, Some(expr.span), None)?;
            }
            _ => return Err(self.err("expected 1-unit expression ChargeFuel")),
        }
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
            ExprKind::Parameter(pid) => match self.next_op()? {
                PlanOpV2::ReadPlace { dst, place } if *place == Place::Parameter(*pid) => Ok(*dst),
                _ => Err(self.err("Parameter ReadPlace mismatch")),
            },
            ExprKind::Local(lid) => match self.next_op()? {
                PlanOpV2::ReadPlace { dst, place } if *place == Place::Local(*lid) => Ok(*dst),
                _ => Err(self.err("Local ReadPlace mismatch")),
            },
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
                for init in fields {
                    let t =
                        self.replay_expr(program, mir_block, &init.value, next_depth, op_span)?;
                    written.push((init.field, t));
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
            ExprKind::Call {
                function: callee,
                arguments,
            } => {
                let mut expected_args = Vec::with_capacity(arguments.len());
                for arg in arguments {
                    expected_args
                        .push(self.replay_expr(program, mir_block, arg, next_depth, op_span)?);
                }
                match self.next_op()? {
                    PlanOpV2::ChargeFuel { units: 1, site } => {
                        self.check_stop_site(*site, op_span, Some(expr.span), None)?;
                    }
                    _ => return Err(self.err("expected Call Invoke entry ChargeFuel")),
                }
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
                    } if ac == callee && *args == expected_args => {
                        self.check_call_site(*call_site, *callee, expr.span)?;
                        Ok(*dst)
                    }
                    _ => Err(self.err("CallValue mismatch or reordered arguments")),
                }
            }
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => {
                let op_t = self.replay_expr(program, mir_block, operand, next_depth, op_span)?;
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
                let left_t = self.replay_expr(program, mir_block, left, next_depth, op_span)?;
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
                let right_t = self.replay_expr(program, mir_block, right, next_depth, op_span)?;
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
                // Verify 1-to-1 correspondence between MIR binary addition and
                // left-then-right ANF evaluation followed by CheckedAdd.
                let left_t = self.replay_expr(program, mir_block, left, next_depth, op_span)?;
                let right_t = self.replay_expr(program, mir_block, right, next_depth, op_span)?;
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
                let left_t = self.replay_expr(program, mir_block, left, next_depth, op_span)?;
                let right_t = self.replay_expr(program, mir_block, right, next_depth, op_span)?;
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
                let left_t = self.replay_expr(program, mir_block, left, next_depth, op_span)?;
                let right_t = self.replay_expr(program, mir_block, right, next_depth, op_span)?;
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
            ExprKind::IfValue { .. }
            | ExprKind::ResultConstruct { .. }
            | ExprKind::TrustedCall { .. }
            | ExprKind::FieldAccess(_)
            | ExprKind::OldField(_) => Err(self.err("inadmissible MIR expression in replay")),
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
    let visited_ops: Vec<Vec<bool>> = plan_fn
        .blocks
        .iter()
        .map(|b| vec![false; b.ops.len()])
        .collect();
    let mut cursor = MirReplayCursor {
        plan,
        plan_fn,
        visited_blocks: vec![false; plan_fn.blocks.len()],
        visited_ops,
        used_stop_sites,
        used_call_sites,
        cur_block: plan_fn.entry_block,
        cur_op: 0,
    };

    for (bb_id, mir_block) in mir_fn.blocks() {
        let entry_pid = plan_fn.mir_block_entries[bb_id.0];
        cursor.enter_block(entry_pid, bb_id, true)?;

        for stmt in mir_block.statements() {
            match stmt {
                Statement::Let {
                    local,
                    initializer,
                    span,
                } => {
                    cursor.expect_op_fuel(*span)?;
                    let val = cursor.replay_expr(program, bb_id, initializer, 1, *span)?;
                    match cursor.next_op()? {
                        PlanOpV2::WriteLocal {
                            local: al,
                            src,
                            is_init: true,
                        } if al == local && *src == val => {}
                        _ => return Err(cursor.err("Let WriteLocal correspondence mismatch")),
                    }
                }
                Statement::Assign { local, value, span } => {
                    cursor.expect_op_fuel(*span)?;
                    let val = cursor.replay_expr(program, bb_id, value, 1, *span)?;
                    match cursor.next_op()? {
                        PlanOpV2::WriteLocal {
                            local: al,
                            src,
                            is_init: false,
                        } if al == local && *src == val => {}
                        _ => return Err(cursor.err("Assign WriteLocal correspondence mismatch")),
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
                    let val = cursor.replay_expr(program, bb_id, value, 1, *span)?;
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
                    let val = cursor.replay_expr(program, bb_id, value, 1, *span)?;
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
                    let val = cursor.replay_expr(program, bb_id, value, 1, *span)?;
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
                    for arg in arguments {
                        expected_args.push(cursor.replay_expr(program, bb_id, arg, 1, *span)?);
                    }
                    match cursor.next_op()? {
                        PlanOpV2::ChargeFuel { units: 1, site } => {
                            cursor.check_stop_site(*site, *span, None, None)?;
                        }
                        _ => return Err(cursor.err("CallNoValue Invoke ChargeFuel mismatch")),
                    }
                    match cursor.next_op()? {
                        PlanOpV2::CheckCallDepth { site } => {
                            cursor.check_stop_site(*site, *span, None, None)?;
                        }
                        _ => return Err(cursor.err("CallNoValue Invoke CheckCallDepth mismatch")),
                    }
                    match cursor.next_op()? {
                        PlanOpV2::CallVoid {
                            callee: ac,
                            args,
                            call_site,
                        } if ac == callee && *args == expected_args => {
                            cursor.check_call_site(*call_site, *callee, *span)?;
                        }
                        _ => return Err(cursor.err("CallVoid mismatch or reordered arguments")),
                    }
                }
                Statement::BindResult { .. } | Statement::ReplaceOwned { .. } => {
                    return Err(cursor.err("inadmissible MIR statement in replay"));
                }
            }
        }

        let term_span = executable.origin(plan_fn.id, bb_id)?.span;
        cursor.expect_op_fuel(term_span)?;

        match mir_block.terminator() {
            Terminator::Goto { target } => {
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
                let cond_t = cursor.replay_expr(program, bb_id, condition, 1, term_span)?;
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
            Terminator::Return { value } => {
                let val_t = cursor.replay_expr(program, bb_id, value, 1, term_span)?;
                match cursor.expect_end_of_ops()? {
                    PlanTerminatorV2::ReturnValue { value: av } if av == val_t => {}
                    _ => return Err(cursor.err("ReturnValue terminator correspondence mismatch")),
                }
            }
            Terminator::ReturnNoValue => match cursor.expect_end_of_ops()? {
                PlanTerminatorV2::ReturnVoid => {}
                _ => return Err(cursor.err("ReturnVoid terminator correspondence mismatch")),
            },
            Terminator::Match { .. }
            | Terminator::Propagate { .. }
            | Terminator::ForwardError { .. } => {
                return Err(cursor.err("inadmissible MIR terminator in replay"));
            }
        }
    }

    if cursor.visited_blocks.contains(&false) {
        return Err(PlanValidationError::new(
            Some(plan_fn.id),
            None,
            "unvisited / injected PlanBlockV2 in function",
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
            "unvisited / injected PlanOpV2 in function",
        ));
    }

    Ok(())
}
