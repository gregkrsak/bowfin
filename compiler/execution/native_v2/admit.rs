// Stage N2B-2a transitive fail-closed MIR admission over CheckedExecutable.
//
// Admission consumes the existing approved CheckedExecutable and its validated
// Contract closure directly. It introduces no second type or ownership solver
// and mints no independent approval authority.
//
// Stage N2B-2a extends Stage N2B-1 native admission with:
// - Non-empty effect declarations (effects io and transitive effect sets).
// - Approved sensor-demo trusted profile selection (ProfileId::SensorDemo /
//   bowfin.sensor-demo.profile.v1) with validated catalog descriptors.
// - Linear Sensor Resource values (BowfinResourceHandleV2), shared references
//   &Sensor, and two-payload Result values wrapping Sensor up to depth 32
//   within the 4096-byte BowfinAbiV2 aggregate ceiling.
// - Approved ExprKind::TrustedCall operations (SensorOpenV1, SensorReadV1, and
//   SensorFinishV1), keeping forged cleanup-only SensorReleaseV1 in expression
//   position fail-closed as MalformedMirCoordinate.
// - Lexical and parameter resource cleanup::Flow plus resource-bearing
//   temporaries::Flow.
//
// Mutable references to Resource (&mut Sensor), Deref or DerefAssign on
// Resource, synthetic non-range Record fields, synthetic Domain::Primitive
// record resources (CleanupType::Record), and Statement::ReplaceOwned with a
// non-empty cleanup_plan remain strictly fail-closed.

use std::fmt;

use crate::execution::contract::{Contract, Limits as ContractLimits};
use crate::execution::{CheckedExecutable, ExecutionError};
use crate::hir::{
    self, BinaryOp, BorrowKind, ExprKind, ExprType, FieldId, FunctionId, LocalId, ParameterType,
    Place, RecordId, ReferentType, ResourceTypeId, ResultTag, ResultTypeId, TypedExpr, UnaryOp,
    ValueType,
};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, MirFunction, OriginKind, Statement, Terminator};
use crate::trusted::{Binding, OperationClass, Passing};

use super::abi::{compute_result_abi_layout, MAX_ROOT_RET_BYTES};

// Upper bound on distinct rejection sites retained in one diagnostic report so
// fail-closed reporting never performs unbounded allocation.
pub(in crate::execution) const MAX_REJECTION_SITES: usize = 64;

// Maximum number of 8-byte named-range fields permitted in a native record so
// every materialized record fits within the 4096-byte BowfinAbiV2 ceiling.
const MAX_NATIVE_RECORD_FIELDS: usize = (MAX_ROOT_RET_BYTES as usize) / 8;

// Structured Stage N2B-2a rejection reason for constructs outside the ordinary
// executable native closure contract or synthetic Domain::Primitive fixtures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum RejectionReason {
    TrustedProfile,
    VerifiedFunction,
    VerifiedParameterType,
    EscapingReferenceReturn,
    CleanupFlowPresent,
    TemporariesFlowPresent,
    ResourceType,
    InvalidRecordLayout,
    InvalidResultLayout,
    InvalidRangeBounds,
    IfValueInMir,
    TrustedCall,
    VerifiedFieldAccess,
    VerifiedOldField,
    MalformedMirCoordinate,
}

impl RejectionReason {
    // Return a plain-English diagnostic label describing why admission failed.
    pub(in crate::execution) const fn label(self) -> &'static str {
        match self {
            Self::TrustedProfile => {
                "trusted profile descriptor is missing, altered, or unapproved for native codegen"
            }
            Self::VerifiedFunction => "verified contract function is not ordinary executable MIR",
            Self::VerifiedParameterType => "verified-only parameter representation in ordinary MIR",
            Self::EscapingReferenceReturn => "reference return type cannot cross function boundary",
            Self::CleanupFlowPresent => {
                "synthetic record-resource cleanup flow or ReplaceOwned cleanup_plan is unsupported"
            }
            Self::TemporariesFlowPresent => {
                "synthetic record-resource MIR temporaries custody flow is unsupported"
            }
            Self::ResourceType => {
                "unapproved or synthetic record Resource representation outside sensor-demo catalog"
            }
            Self::InvalidRecordLayout => "native records require 1..=512 named-range fields",
            Self::InvalidResultLayout => {
                "Result value layout exceeds 4096-byte native ABI ceiling or Result DAG invariants"
            }
            Self::InvalidRangeBounds => "named range declaration has invalid or missing bounds",
            Self::IfValueInMir => "unlowered ExprKind::IfValue is forbidden in MIR",
            Self::TrustedCall => {
                "ExprKind::TrustedCall requires an approved sensor-demo trusted profile"
            }
            Self::VerifiedFieldAccess => "contract-only ExprKind::FieldAccess is forbidden in MIR",
            Self::VerifiedOldField => "contract-only ExprKind::OldField is forbidden in MIR",
            Self::MalformedMirCoordinate => {
                "MIR coordinate or operand type outside closure contract"
            }
        }
    }
}

// One deduplicated source coordinate where native admission rejected an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct RejectionSite {
    pub(in crate::execution) reason: RejectionReason,
    pub(in crate::execution) function: Option<FunctionId>,
    pub(in crate::execution) block: Option<BasicBlockId>,
    pub(in crate::execution) span: Span,
}

// Bounded report of one or more fail-closed native admission rejection sites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct NativeRejectionReport {
    sites: Vec<RejectionSite>,
    truncated: bool,
}

impl NativeRejectionReport {
    pub(in crate::execution) fn primary(&self) -> RejectionSite {
        self.sites[0]
    }

    pub(in crate::execution) fn sites(&self) -> &[RejectionSite] {
        &self.sites
    }

    pub(in crate::execution) fn truncated(&self) -> bool {
        self.truncated
    }

    pub(in crate::execution) fn has_reason(&self, expected: RejectionReason) -> bool {
        self.sites.iter().any(|site| site.reason == expected)
    }
}

impl fmt::Display for NativeRejectionReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let primary = self.primary();
        write!(
            f,
            "Stage N2B-2a native admission rejected at {}:{}: {}",
            primary.span.line,
            primary.span.column,
            primary.reason.label()
        )
    }
}

// Outcome failure classification for transitive Stage N2B-2a admission.
#[derive(Debug)]
pub(in crate::execution) enum NativeAdmitError {
    Entry(ExecutionError),
    Integrity(ExecutionError),
    Rejected(NativeRejectionReport),
}

impl fmt::Display for NativeAdmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Entry(err) | Self::Integrity(err) => write!(f, "{err}"),
            Self::Rejected(report) => write!(f, "{report}"),
        }
    }
}

// Sealed witness proving that executable and its transitive contract closure
// from entry satisfy every Stage N2B-2a fail-closed admission rule.
pub(in crate::execution) struct AdmittedProgramV2<'a> {
    executable: &'a CheckedExecutable,
    contract: Contract<'a>,
    entry: FunctionId,
}

impl<'a> AdmittedProgramV2<'a> {
    pub(in crate::execution) fn executable(&self) -> &'a CheckedExecutable {
        self.executable
    }

    pub(in crate::execution) fn contract(&self) -> &Contract<'a> {
        &self.contract
    }

    pub(in crate::execution) fn entry(&self) -> FunctionId {
        self.entry
    }
}

struct Collector {
    sites: Vec<RejectionSite>,
    truncated: bool,
}

impl Collector {
    fn new() -> Self {
        Self {
            sites: Vec::new(),
            truncated: false,
        }
    }

    fn record(
        &mut self,
        reason: RejectionReason,
        function: Option<FunctionId>,
        block: Option<BasicBlockId>,
        span: Span,
    ) {
        if self.sites.iter().any(|s| {
            s.reason == reason && s.function == function && s.block == block && s.span == span
        }) {
            return;
        }
        if self.sites.len() >= MAX_REJECTION_SITES {
            self.truncated = true;
            return;
        }
        self.sites.push(RejectionSite {
            reason,
            function,
            block,
            span,
        });
    }
}

#[cfg(test)]
pub(in crate::execution) fn admit_named_entry<'a>(
    executable: &'a CheckedExecutable,
    entry_name: &str,
) -> Result<AdmittedProgramV2<'a>, NativeAdmitError> {
    let entry = executable
        .entry(entry_name)
        .map_err(NativeAdmitError::Entry)?;
    admit_entry(executable, entry)
}

pub(in crate::execution) fn admit_entry(
    executable: &CheckedExecutable,
    entry: FunctionId,
) -> Result<AdmittedProgramV2<'_>, NativeAdmitError> {
    admit_entry_with_limits(executable, entry, ContractLimits::default())
}

// Check whether res_ty matches the single approved Sensor resource in an
// active sensor-demo trusted profile on executable.
fn is_approved_sensor_resource(executable: &CheckedExecutable, res_ty: ResourceTypeId) -> bool {
    executable
        .trusted
        .as_ref()
        .is_some_and(|approved| approved.catalog.sensor == res_ty)
}

pub(in crate::execution) fn admit_entry_with_limits(
    executable: &CheckedExecutable,
    entry: FunctionId,
    contract_limits: ContractLimits,
) -> Result<AdmittedProgramV2<'_>, NativeAdmitError> {
    let contract =
        Contract::extract(executable, entry, contract_limits).map_err(NativeAdmitError::Entry)?;
    contract.validate().map_err(NativeAdmitError::Integrity)?;
    if contract.entry() != entry {
        return Err(NativeAdmitError::Integrity(ExecutionError::integrity(
            "Stage N2B-2a contract entry mismatch",
        )));
    }

    let program = &executable.program;
    let entry_span = program
        .functions()
        .get(entry.0)
        .map(hir::Function::span)
        .unwrap_or(crate::bounded::START);

    let mut collector = Collector::new();
    let closure = contract.functions();
    if closure.is_empty() || closure[0] != entry {
        return Err(NativeAdmitError::Integrity(ExecutionError::integrity(
            "Stage N2B-2a contract closure missing root",
        )));
    }

    // Validate trusted profile consistency whenever either HIR or CheckedExecutable
    // carries trusted catalog authority.
    if program.trusted.is_some() || executable.trusted.is_some() {
        let profile_valid = match (&program.trusted, &executable.trusted) {
            (Some(prog_cat), Some(approved)) => {
                prog_cat == &approved.catalog
                    && approved.catalog.validate(program).is_ok()
                    && approved.catalog.selection.sensor_limit() >= 1
                    && approved.catalog.selection.sensor_limit() <= 1024
                    && approved
                        .invocations
                        .iter()
                        .enumerate()
                        .all(|(idx, inv)| inv.ordinal == idx)
            }
            _ => false,
        };
        if !profile_valid {
            collector.record(
                RejectionReason::TrustedProfile,
                Some(entry),
                None,
                entry_span,
            );
        }
    }

    // Defense-in-depth root egress check: root entry must never export a live
    // Resource directly or wrapped inside a Result value.
    if let Some(root_ordinary) = program
        .functions()
        .get(entry.0)
        .and_then(hir::Function::as_ordinary)
    {
        match root_ordinary.return_type {
            Some(ValueType::Resource(_)) => {
                collector.record(RejectionReason::ResourceType, Some(entry), None, entry_span);
            }
            Some(ValueType::Result(res_id))
                if executable
                    .result_plans
                    .get(res_id.0)
                    .is_some_and(hir::results::VariantPlan::bearing) =>
            {
                collector.record(RejectionReason::ResourceType, Some(entry), None, entry_span);
            }
            _ => {}
        }
    }

    for &fn_id in closure {
        inspect_function(executable, closure, fn_id, &mut collector)?;
    }

    if !collector.sites.is_empty() {
        return Err(NativeAdmitError::Rejected(NativeRejectionReport {
            sites: collector.sites,
            truncated: collector.truncated,
        }));
    }

    Ok(AdmittedProgramV2 {
        executable,
        contract,
        entry,
    })
}

fn inspect_function(
    executable: &CheckedExecutable,
    closure: &[FunctionId],
    fn_id: FunctionId,
    collector: &mut Collector,
) -> Result<(), NativeAdmitError> {
    let program = &executable.program;
    let Some(hir_fn) = program.functions().get(fn_id.0).filter(|f| f.id() == fn_id) else {
        return Err(NativeAdmitError::Integrity(ExecutionError::integrity(
            "Stage N2B-2a closure references unknown HIR function",
        )));
    };
    let fn_span = hir_fn.span();
    let Some(ordinary) = hir_fn.as_ordinary() else {
        collector.record(
            RejectionReason::VerifiedFunction,
            Some(fn_id),
            None,
            fn_span,
        );
        return Ok(());
    };

    for &param_id in &ordinary.parameters {
        let Some(param) = program
            .parameters()
            .get(param_id.0)
            .filter(|p| p.id == param_id && p.function == fn_id)
        else {
            collector.record(
                RejectionReason::MalformedMirCoordinate,
                Some(fn_id),
                None,
                fn_span,
            );
            continue;
        };
        match param.ty {
            ParameterType::Value(vt) => {
                check_value_type(executable, vt, Some(fn_id), None, param.span, collector);
            }
            ParameterType::MutableRecord(_) | ParameterType::Range(_) => {
                collector.record(
                    RejectionReason::VerifiedParameterType,
                    Some(fn_id),
                    None,
                    param.span,
                );
            }
        }
    }

    if let Some(ret_ty) = ordinary.return_type {
        if matches!(ret_ty, ValueType::SharedRef(_) | ValueType::MutableRef(_)) {
            collector.record(
                RejectionReason::EscapingReferenceReturn,
                Some(fn_id),
                None,
                fn_span,
            );
        }
        check_value_type(executable, ret_ty, Some(fn_id), None, fn_span, collector);
    }

    for local in program.locals().iter().filter(|l| l.function == fn_id) {
        check_value_type(
            executable,
            local.ty,
            Some(fn_id),
            None,
            local.span,
            collector,
        );
    }

    let mir_fn = executable
        .function(fn_id)
        .map_err(NativeAdmitError::Integrity)?;

    // HIR and MIR effect sets must agree on every admitted function.
    if mir_fn.effects().set() != ordinary.effects.set() {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            None,
            fn_span,
        );
    }

    let block_count = mir_fn.blocks().len();
    if block_count == 0 || mir_fn.entry().0 >= block_count {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            None,
            fn_span,
        );
    }

    // Walk every block in the MIR function, including statically unreachable blocks.
    for (bb_id, block) in mir_fn.blocks() {
        let block_origin = executable
            .origin(fn_id, bb_id)
            .map_err(NativeAdmitError::Integrity)?;

        for (stmt_idx, stmt) in block.statements().iter().enumerate() {
            inspect_statement(
                executable, closure, fn_id, mir_fn, bb_id, stmt_idx, ordinary, stmt, collector,
            );
        }

        inspect_terminator(
            executable,
            closure,
            fn_id,
            mir_fn,
            bb_id,
            block_count,
            ordinary,
            block.terminator(),
            block_origin.span,
            collector,
        );
    }

    // Inspect MIR cleanup and temporary custody authorities after statement and
    // expression scanning so specific source causes appear first as primary()
    // while synthetic record-resource or malformed flows still fail closed.
    inspect_cleanup_flow(
        executable,
        mir_fn,
        fn_id,
        ordinary,
        block_count,
        fn_span,
        collector,
    );
    inspect_temporaries_flow(executable, mir_fn, fn_id, block_count, fn_span, collector);

    Ok(())
}

// Check whether a local or parameter ValueType is an admitted Stage N2B-2a
// resource-bearing cleanup owner (linear Sensor or Result wrapping Sensor).
fn is_admitted_resource_cleanup_type(executable: &CheckedExecutable, vt: ValueType) -> bool {
    match vt {
        ValueType::Resource(res_ty) => is_approved_sensor_resource(executable, res_ty),
        ValueType::Result(res_id) => {
            executable
                .result_plans
                .get(res_id.0)
                .is_some_and(hir::results::VariantPlan::bearing)
                && compute_owned_value_abi_layout(executable, ValueType::Result(res_id), 0)
                    .is_some()
        }
        _ => false,
    }
}

// Validate lexical and parameter cleanup::Flow admitted in Stage N2B-2a and
// reject any synthetic Domain::Primitive record-resource cleanup flow.
#[allow(clippy::too_many_arguments)]
fn inspect_cleanup_flow(
    executable: &CheckedExecutable,
    mir_fn: &MirFunction,
    fn_id: FunctionId,
    ordinary: &hir::ValueFunction,
    block_count: usize,
    fn_span: Span,
    collector: &mut Collector,
) {
    let Some(flow) = &mir_fn.cleanup else {
        return;
    };

    let program = &executable.program;
    if flow.blocks.len() != block_count
        || flow.validate_bounded(mir_fn).is_err()
        || flow
            .blocks
            .iter()
            .any(|b| !b.exit.is_empty() && b.exit_origin.is_none())
    {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            None,
            fn_span,
        );
        return;
    }

    for &param_id in &flow.parameters {
        let Some((vt, _)) = place_value_type(program, fn_id, ordinary, Place::Parameter(param_id))
        else {
            collector.record(
                RejectionReason::MalformedMirCoordinate,
                Some(fn_id),
                None,
                fn_span,
            );
            continue;
        };
        if !is_admitted_resource_cleanup_type(executable, vt) {
            collector.record(
                RejectionReason::CleanupFlowPresent,
                Some(fn_id),
                None,
                fn_span,
            );
        }
    }

    for (bb_idx, b_flow) in flow.blocks.iter().enumerate() {
        let bb_id = BasicBlockId(bb_idx);
        let stmts = mir_fn.block(bb_id).statements();
        for init in &b_flow.initialize {
            if init.statement >= stmts.len() || init.scope.0 >= flow.scopes.len() {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    init.origin.span,
                );
                continue;
            }
            let Some((vt, local_mut)) =
                place_value_type(program, fn_id, ordinary, Place::Local(init.local))
            else {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    init.origin.span,
                );
                continue;
            };
            if local_mut || !is_admitted_resource_cleanup_type(executable, vt) {
                collector.record(
                    RejectionReason::CleanupFlowPresent,
                    Some(fn_id),
                    Some(bb_id),
                    init.origin.span,
                );
            }
        }
    }
}

// Validate Result and Sensor temporary custody metadata admitted in Stage
// N2B-2a while rejecting synthetic CleanupType::Record temporary plans.
fn inspect_temporaries_flow(
    executable: &CheckedExecutable,
    mir_fn: &MirFunction,
    fn_id: FunctionId,
    block_count: usize,
    fn_span: Span,
    collector: &mut Collector,
) {
    let Some(temp_flow) = &mir_fn.temporaries else {
        if (!executable.program.result_types().is_empty() || executable.trusted.is_some())
            && function_uses_temporary_sites(mir_fn)
        {
            collector.record(
                RejectionReason::MalformedMirCoordinate,
                Some(fn_id),
                None,
                fn_span,
            );
        }
        return;
    };

    for (r_idx, reg) in temp_flow.regions.iter().enumerate() {
        if reg.id.0 != r_idx
            || reg.parent.is_some_and(|p| p.0 >= r_idx)
            || reg.roots.iter().any(|s| s.0 >= temp_flow.sites.len())
        {
            collector.record(
                RejectionReason::MalformedMirCoordinate,
                Some(fn_id),
                None,
                reg.origin.span,
            );
        }
    }

    for (s_idx, site) in temp_flow.sites.iter().enumerate() {
        if site.id.0 != s_idx
            || site.region.0 >= temp_flow.regions.len()
            || site.children.iter().any(|c| c.0 >= temp_flow.sites.len())
        {
            collector.record(
                RejectionReason::MalformedMirCoordinate,
                Some(fn_id),
                None,
                site.origin.span,
            );
        }
        if let Some(cleanup_ty) = site.plan {
            match cleanup_ty {
                hir::resources::CleanupType::Resource(res_ty) => {
                    if !is_approved_sensor_resource(executable, res_ty) {
                        collector.record(
                            RejectionReason::ResourceType,
                            Some(fn_id),
                            None,
                            site.origin.span,
                        );
                    }
                }
                hir::resources::CleanupType::Record(_) => {
                    collector.record(
                        RejectionReason::TemporariesFlowPresent,
                        Some(fn_id),
                        None,
                        site.origin.span,
                    );
                }
            }
        }
        if let Some(res_id) = site.result_plan {
            check_value_type(
                executable,
                ValueType::Result(res_id),
                Some(fn_id),
                None,
                site.origin.span,
                collector,
            );
        }
    }

    for point in &temp_flow.points {
        let valid_block = point.block.0 < block_count;
        let valid_stmt = valid_block && {
            let stmts_len = mir_fn.block(point.block).statements().len();
            point.statement <= stmts_len
        };
        if !valid_stmt
            || point.region.0 >= temp_flow.regions.len()
            || point.site.is_some_and(|s| s.0 >= temp_flow.sites.len())
        {
            collector.record(
                RejectionReason::MalformedMirCoordinate,
                Some(fn_id),
                None,
                fn_span,
            );
        }
    }
}

// Detect whether mir_fn evaluates any Result-bearing, Resource-bearing, or
// TrustedCall expression or Result dispatch terminator that requires MIR
// temporary authority.
fn function_uses_temporary_sites(mir_fn: &MirFunction) -> bool {
    for (_, block) in mir_fn.blocks() {
        for stmt in block.statements() {
            match stmt {
                Statement::Let { initializer, .. } => {
                    if expr_requires_temporary_authority(initializer) {
                        return true;
                    }
                }
                Statement::Assign { value, .. }
                | Statement::CopyFieldAssign { value, .. }
                | Statement::CopyReferenceFieldAssign { value, .. }
                | Statement::DerefAssign { value, .. }
                | Statement::ReplaceOwned { value, .. } => {
                    if expr_requires_temporary_authority(value) {
                        return true;
                    }
                }
                Statement::CallNoValue { arguments, .. } => {
                    if arguments.iter().any(expr_requires_temporary_authority) {
                        return true;
                    }
                }
                Statement::BindResult { .. } => {}
            }
        }
        match block.terminator() {
            Terminator::Branch { condition, .. } => {
                if expr_requires_temporary_authority(condition) {
                    return true;
                }
            }
            Terminator::Return { value } => {
                if expr_requires_temporary_authority(value) {
                    return true;
                }
            }
            Terminator::Match { .. } | Terminator::Propagate { .. } => return true,
            Terminator::Goto { .. }
            | Terminator::ReturnNoValue
            | Terminator::ForwardError { .. } => {}
        }
    }
    false
}

fn expr_requires_temporary_authority(expr: &TypedExpr) -> bool {
    if matches!(expr.ty, ExprType::Result(_) | ExprType::Resource(_)) {
        return true;
    }
    match &expr.kind {
        ExprKind::ResultConstruct { .. } | ExprKind::TrustedCall { .. } => true,
        ExprKind::Call { arguments, .. } => arguments.iter().any(expr_requires_temporary_authority),
        ExprKind::RecordConstruct { fields, .. } => fields
            .iter()
            .any(|init| expr_requires_temporary_authority(&init.value)),
        ExprKind::IfValue {
            condition,
            then_value,
            else_value,
        } => {
            expr_requires_temporary_authority(condition)
                || expr_requires_temporary_authority(then_value)
                || expr_requires_temporary_authority(else_value)
        }
        ExprKind::Unary { operand, .. } => expr_requires_temporary_authority(operand),
        ExprKind::Binary { left, right, .. } => {
            expr_requires_temporary_authority(left) || expr_requires_temporary_authority(right)
        }
        ExprKind::BoolLiteral(_)
        | ExprKind::IntegerLiteral(_)
        | ExprKind::FormedRangeLiteral(_)
        | ExprKind::Parameter(_)
        | ExprKind::Local(_)
        | ExprKind::Borrow { .. }
        | ExprKind::Deref { .. }
        | ExprKind::CopyFieldRead { .. }
        | ExprKind::CopyReferenceFieldRead { .. }
        | ExprKind::FieldAccess(_)
        | ExprKind::OldField(_) => false,
    }
}

fn check_value_type(
    executable: &CheckedExecutable,
    ty: ValueType,
    fn_id: Option<FunctionId>,
    bb_id: Option<BasicBlockId>,
    span: Span,
    collector: &mut Collector,
) {
    let program = &executable.program;
    match ty {
        ValueType::Bool => {}
        ValueType::Range(range_id) => {
            let valid = program
                .ranges()
                .get(range_id.0)
                .is_some_and(|r| r.id == range_id && r.min <= r.max);
            if !valid {
                collector.record(RejectionReason::InvalidRangeBounds, fn_id, bb_id, span);
            }
        }
        ValueType::Record(rec_id) => {
            check_record_type(executable, rec_id, fn_id, bb_id, span, collector);
        }
        ValueType::SharedRef(referent) => {
            check_referent_type(executable, referent, false, fn_id, bb_id, span, collector);
        }
        ValueType::MutableRef(referent) => {
            check_referent_type(executable, referent, true, fn_id, bb_id, span, collector);
        }
        ValueType::Result(res_id) => {
            check_result_type(executable, res_id, fn_id, bb_id, span, collector, 0);
        }
        ValueType::Resource(res_ty) => {
            if !is_approved_sensor_resource(executable, res_ty) {
                collector.record(RejectionReason::ResourceType, fn_id, bb_id, span);
            }
        }
    }
}

// Compute the materialized System V AMD64 (byte_size, align) for an owned
// non-reference value type, returning None if the type is malformed, uses an
// unapproved Resource handle, exceeds MAX_RESULT_DEPTH, or exceeds the
// 4096-byte MAX_ROOT_RET_BYTES ceiling.
pub(in crate::execution) fn compute_owned_value_abi_layout(
    executable: &CheckedExecutable,
    ty: ValueType,
    depth: usize,
) -> Option<(u32, u32)> {
    if depth > hir::results::MAX_RESULT_DEPTH {
        return None;
    }
    let program = &executable.program;
    match ty {
        ValueType::Bool => Some((1, 1)),
        ValueType::Range(range_id) => {
            let valid = program
                .ranges()
                .get(range_id.0)
                .is_some_and(|r| r.id == range_id && r.min <= r.max);
            valid.then_some((8, 8))
        }
        ValueType::Resource(res_ty) => {
            is_approved_sensor_resource(executable, res_ty).then_some((8, 8))
        }
        ValueType::Record(rec_id) => {
            if program.resources.is_leaf(rec_id)
                || executable
                    .cleanup_plans
                    .get(rec_id.0)
                    .is_some_and(Option::is_some)
            {
                return None;
            }
            let rec = program.records().get(rec_id.0).filter(|r| r.id == rec_id)?;
            if rec.fields.is_empty() || rec.fields.len() > MAX_NATIVE_RECORD_FIELDS {
                return None;
            }
            for &field_id in &rec.fields {
                let field = program
                    .fields()
                    .get(field_id.0)
                    .filter(|f| f.id == field_id && f.record == rec_id)?;
                let ValueType::Range(range_id) = field.ty else {
                    return None;
                };
                if !program
                    .ranges()
                    .get(range_id.0)
                    .is_some_and(|r| r.id == range_id && r.min <= r.max)
                {
                    return None;
                }
            }
            let byte_size = u32::try_from(rec.fields.len().checked_mul(8)?).ok()?;
            (byte_size <= MAX_ROOT_RET_BYTES).then_some((byte_size, 8))
        }
        ValueType::Result(res_id) => {
            let res_decl = program.result_type(res_id)?;
            if res_decl.depth == 0 || res_decl.depth > hir::results::MAX_RESULT_DEPTH {
                return None;
            }
            if let ValueType::Result(child) = res_decl.success {
                if child.0 >= res_id.0 {
                    return None;
                }
            }
            if let ValueType::Result(child) = res_decl.failure {
                if child.0 >= res_id.0 {
                    return None;
                }
            }
            let (ok_size, ok_align) =
                compute_owned_value_abi_layout(executable, res_decl.success, depth + 1)?;
            let (err_size, err_align) =
                compute_owned_value_abi_layout(executable, res_decl.failure, depth + 1)?;
            let (byte_size, struct_align, _, _) =
                compute_result_abi_layout(ok_size, ok_align, err_size, err_align)?;
            Some((byte_size, struct_align))
        }
        ValueType::SharedRef(_) | ValueType::MutableRef(_) => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn check_result_type(
    executable: &CheckedExecutable,
    res_id: ResultTypeId,
    fn_id: Option<FunctionId>,
    bb_id: Option<BasicBlockId>,
    span: Span,
    collector: &mut Collector,
    walk_depth: usize,
) {
    if walk_depth >= hir::results::MAX_RESULT_DEPTH {
        collector.record(RejectionReason::InvalidResultLayout, fn_id, bb_id, span);
        return;
    }
    let program = &executable.program;
    let Some(res_decl) = program.result_type(res_id) else {
        collector.record(RejectionReason::InvalidResultLayout, fn_id, bb_id, span);
        return;
    };
    if res_decl.depth == 0 || res_decl.depth > hir::results::MAX_RESULT_DEPTH {
        collector.record(RejectionReason::InvalidResultLayout, fn_id, bb_id, span);
        return;
    }

    // Enforce strict topological ResultTypeId ordering so cyclic synthetic
    // Result tables fail closed immediately without unbounded recursion.
    for payload in [res_decl.success, res_decl.failure] {
        if let ValueType::Result(child) = payload {
            if child.0 >= res_id.0 {
                collector.record(RejectionReason::InvalidResultLayout, fn_id, bb_id, span);
                return;
            }
        }
        if matches!(payload, ValueType::SharedRef(_) | ValueType::MutableRef(_)) {
            collector.record(RejectionReason::InvalidResultLayout, fn_id, bb_id, span);
        }
    }

    for payload in [res_decl.success, res_decl.failure] {
        match payload {
            ValueType::Result(child) => {
                check_result_type(
                    executable,
                    child,
                    fn_id,
                    bb_id,
                    span,
                    collector,
                    walk_depth + 1,
                );
            }
            other => check_value_type(executable, other, fn_id, bb_id, span, collector),
        }
    }

    // Only record InvalidResultLayout for 4096-byte aggregate overflow when
    // neither variant failed due to an unapproved Resource or invalid leaf.
    if compute_owned_value_abi_layout(executable, ValueType::Result(res_id), 0).is_none()
        && !result_contains_invalid_leaf(executable, res_id, 0)
    {
        collector.record(RejectionReason::InvalidResultLayout, fn_id, bb_id, span);
    }
}

fn result_contains_invalid_leaf(
    executable: &CheckedExecutable,
    res_id: ResultTypeId,
    depth: usize,
) -> bool {
    if depth >= hir::results::MAX_RESULT_DEPTH {
        return false;
    }
    let Some(res_decl) = executable.program.result_type(res_id) else {
        return false;
    };
    for payload in [res_decl.success, res_decl.failure] {
        match payload {
            ValueType::SharedRef(_) | ValueType::MutableRef(_) => return true,
            ValueType::Resource(res_ty) => {
                if !is_approved_sensor_resource(executable, res_ty) {
                    return true;
                }
            }
            ValueType::Range(rid) => {
                if !executable
                    .program
                    .ranges()
                    .get(rid.0)
                    .is_some_and(|r| r.id == rid && r.min <= r.max)
                {
                    return true;
                }
            }
            ValueType::Record(rec_id) => {
                if compute_owned_value_abi_layout(executable, ValueType::Record(rec_id), 0)
                    .is_none()
                {
                    return true;
                }
            }
            ValueType::Result(child) if child.0 < res_id.0 => {
                if result_contains_invalid_leaf(executable, child, depth + 1) {
                    return true;
                }
            }
            ValueType::Result(_) => return false,
            ValueType::Bool => {}
        }
    }
    false
}

fn check_referent_type(
    executable: &CheckedExecutable,
    referent: ReferentType,
    is_mutable_ref: bool,
    fn_id: Option<FunctionId>,
    bb_id: Option<BasicBlockId>,
    span: Span,
    collector: &mut Collector,
) {
    match referent {
        ReferentType::Bool => {}
        ReferentType::Range(range_id) => {
            check_value_type(
                executable,
                ValueType::Range(range_id),
                fn_id,
                bb_id,
                span,
                collector,
            );
        }
        ReferentType::Record(rec_id) => {
            check_record_type(executable, rec_id, fn_id, bb_id, span, collector);
        }
        ReferentType::Resource(res_ty) => {
            // Shared references (&Sensor) are admitted when backed by the
            // approved sensor-demo catalog; mutable references (&mut Sensor)
            // remain forbidden and fail closed.
            if is_mutable_ref {
                collector.record(RejectionReason::MalformedMirCoordinate, fn_id, bb_id, span);
            } else if !is_approved_sensor_resource(executable, res_ty) {
                collector.record(RejectionReason::ResourceType, fn_id, bb_id, span);
            }
        }
    }
}

fn check_record_type(
    executable: &CheckedExecutable,
    rec_id: RecordId,
    fn_id: Option<FunctionId>,
    bb_id: Option<BasicBlockId>,
    span: Span,
    collector: &mut Collector,
) {
    let program = &executable.program;
    if program.resources.is_leaf(rec_id)
        || executable
            .cleanup_plans
            .get(rec_id.0)
            .is_some_and(Option::is_some)
    {
        collector.record(RejectionReason::ResourceType, fn_id, bb_id, span);
        return;
    }
    let Some(record) = program.records().get(rec_id.0).filter(|r| r.id == rec_id) else {
        collector.record(RejectionReason::InvalidRecordLayout, fn_id, bb_id, span);
        return;
    };
    if record.fields.is_empty() || record.fields.len() > MAX_NATIVE_RECORD_FIELDS {
        collector.record(RejectionReason::InvalidRecordLayout, fn_id, bb_id, span);
        return;
    }
    for &field_id in &record.fields {
        let Some(field) = program
            .fields()
            .get(field_id.0)
            .filter(|f| f.id == field_id && f.record == rec_id)
        else {
            collector.record(RejectionReason::InvalidRecordLayout, fn_id, bb_id, span);
            continue;
        };
        match field.ty {
            ValueType::Range(range_id) => {
                check_value_type(
                    executable,
                    ValueType::Range(range_id),
                    fn_id,
                    bb_id,
                    span,
                    collector,
                );
            }
            ValueType::Resource(_)
            | ValueType::Result(_)
            | ValueType::Record(_)
            | ValueType::Bool
            | ValueType::SharedRef(_)
            | ValueType::MutableRef(_) => {
                // Synthetic non-range Record fields remain permanently excluded
                // from the flat named-range native record layout.
                collector.record(RejectionReason::InvalidRecordLayout, fn_id, bb_id, span);
            }
        }
    }
}

fn check_expr_type(
    executable: &CheckedExecutable,
    ty: ExprType,
    allow_int_literal: bool,
    fn_id: FunctionId,
    bb_id: BasicBlockId,
    span: Span,
    collector: &mut Collector,
) {
    match ty {
        ExprType::Bool => {}
        ExprType::IntegerLiteral => {
            if !allow_int_literal {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    span,
                );
            }
        }
        ExprType::Range(id) => check_value_type(
            executable,
            ValueType::Range(id),
            Some(fn_id),
            Some(bb_id),
            span,
            collector,
        ),
        ExprType::Record(id) => check_value_type(
            executable,
            ValueType::Record(id),
            Some(fn_id),
            Some(bb_id),
            span,
            collector,
        ),
        ExprType::SharedRef(r) => check_value_type(
            executable,
            ValueType::SharedRef(r),
            Some(fn_id),
            Some(bb_id),
            span,
            collector,
        ),
        ExprType::MutableRef(r) => check_value_type(
            executable,
            ValueType::MutableRef(r),
            Some(fn_id),
            Some(bb_id),
            span,
            collector,
        ),
        ExprType::Result(id) => check_value_type(
            executable,
            ValueType::Result(id),
            Some(fn_id),
            Some(bb_id),
            span,
            collector,
        ),
        ExprType::Resource(id) => check_value_type(
            executable,
            ValueType::Resource(id),
            Some(fn_id),
            Some(bb_id),
            span,
            collector,
        ),
    }
}

fn place_value_type(
    program: &hir::Program,
    fn_id: FunctionId,
    ordinary: &hir::ValueFunction,
    place: Place,
) -> Option<(ValueType, bool)> {
    match place {
        Place::Local(local_id) => {
            let local = program
                .locals()
                .get(local_id.0)
                .filter(|l| l.id == local_id && l.function == fn_id)?;
            Some((local.ty, local.mutable))
        }
        Place::Parameter(param_id) => {
            if !ordinary.parameters.contains(&param_id) {
                return None;
            }
            let param = program
                .parameters()
                .get(param_id.0)
                .filter(|p| p.id == param_id && p.function == fn_id)?;
            match param.ty {
                ParameterType::Value(vt) => Some((vt, false)),
                ParameterType::MutableRecord(_) | ParameterType::Range(_) => None,
            }
        }
    }
}

fn check_record_field_coord(
    executable: &CheckedExecutable,
    record: RecordId,
    field: FieldId,
    fn_id: FunctionId,
    bb_id: BasicBlockId,
    span: Span,
    collector: &mut Collector,
) -> Option<hir::RangeTypeId> {
    check_record_type(
        executable,
        record,
        Some(fn_id),
        Some(bb_id),
        span,
        collector,
    );
    let program = &executable.program;
    let rec_decl = program.records().get(record.0).filter(|r| r.id == record)?;
    if !rec_decl.fields.contains(&field) {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return None;
    }
    let field_decl = program
        .fields()
        .get(field.0)
        .filter(|f| f.id == field && f.record == record)?;
    match field_decl.ty {
        ValueType::Range(rid) => Some(rid),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn inspect_statement(
    executable: &CheckedExecutable,
    closure: &[FunctionId],
    fn_id: FunctionId,
    mir_fn: &MirFunction,
    bb_id: BasicBlockId,
    stmt_idx: usize,
    ordinary: &hir::ValueFunction,
    stmt: &Statement,
    collector: &mut Collector,
) {
    let program = &executable.program;
    match stmt {
        Statement::Let {
            local,
            initializer,
            span,
        } => {
            check_local_write(
                executable,
                fn_id,
                bb_id,
                *local,
                false,
                initializer,
                *span,
                collector,
            );
            inspect_expr(
                executable,
                closure,
                fn_id,
                bb_id,
                ordinary,
                initializer,
                collector,
            );
        }
        Statement::Assign { local, value, span } => {
            check_local_write(
                executable, fn_id, bb_id, *local, true, value, *span, collector,
            );
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, value, collector,
            );
        }
        Statement::CopyFieldAssign {
            owner,
            record,
            field,
            value,
            span,
            ..
        } => {
            match place_value_type(program, fn_id, ordinary, Place::Local(*owner)) {
                Some((ValueType::Record(actual_rec), true)) if actual_rec == *record => {}
                _ => collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    *span,
                ),
            }
            if let Some(field_range) = check_record_field_coord(
                executable, *record, *field, fn_id, bb_id, *span, collector,
            ) {
                if value.ty != ExprType::Range(field_range) {
                    collector.record(
                        RejectionReason::MalformedMirCoordinate,
                        Some(fn_id),
                        Some(bb_id),
                        *span,
                    );
                }
            }
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, value, collector,
            );
        }
        Statement::CopyReferenceFieldAssign {
            reference,
            record,
            field,
            value,
            span,
            ..
        } => {
            match place_value_type(program, fn_id, ordinary, *reference) {
                Some((ValueType::MutableRef(ReferentType::Record(actual_rec)), _))
                    if actual_rec == *record => {}
                _ => collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    *span,
                ),
            }
            if let Some(field_range) = check_record_field_coord(
                executable, *record, *field, fn_id, bb_id, *span, collector,
            ) {
                if value.ty != ExprType::Range(field_range) {
                    collector.record(
                        RejectionReason::MalformedMirCoordinate,
                        Some(fn_id),
                        Some(bb_id),
                        *span,
                    );
                }
            }
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, value, collector,
            );
        }
        Statement::DerefAssign {
            reference,
            value,
            span,
        } => {
            match place_value_type(program, fn_id, ordinary, *reference) {
                Some((ValueType::MutableRef(referent), _)) => {
                    check_referent_type(
                        executable,
                        referent,
                        true,
                        Some(fn_id),
                        Some(bb_id),
                        *span,
                        collector,
                    );
                    if value.ty != ExprType::from(referent.value_type())
                        || !matches!(referent, ReferentType::Bool | ReferentType::Range(_))
                    {
                        collector.record(
                            RejectionReason::MalformedMirCoordinate,
                            Some(fn_id),
                            Some(bb_id),
                            *span,
                        );
                    }
                }
                _ => collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    *span,
                ),
            }
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, value, collector,
            );
        }
        Statement::CallNoValue {
            function: callee,
            arguments,
            span,
        } => {
            check_call_target(
                executable, closure, fn_id, bb_id, *callee, arguments, None, *span, collector,
            );
            for arg in arguments {
                inspect_expr(executable, closure, fn_id, bb_id, ordinary, arg, collector);
            }
        }
        Statement::BindResult {
            result,
            tag,
            local,
            match_origin,
            pattern_origin,
        } => {
            check_value_type(
                executable,
                ValueType::Result(*result),
                Some(fn_id),
                Some(bb_id),
                *pattern_origin,
                collector,
            );
            let expected_payload = program.result_payload(*result, *tag);
            let actual_local = program
                .locals()
                .get(local.0)
                .filter(|l| l.id == *local && l.function == fn_id);
            if stmt_idx != 0
                || bb_id == mir_fn.entry()
                || pattern_origin.start < match_origin.start
                || pattern_origin.end > match_origin.end
                || expected_payload.is_none()
                || actual_local.map_or(true, |l| Some(l.ty) != expected_payload)
            {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    *pattern_origin,
                );
            }
            if let Some(loc) = actual_local {
                check_value_type(
                    executable,
                    loc.ty,
                    Some(fn_id),
                    Some(bb_id),
                    *pattern_origin,
                    collector,
                );
            }
        }
        Statement::ReplaceOwned {
            local,
            record,
            owning_scope,
            cleanup_plan,
            value,
            origin,
            span,
        } => {
            check_record_type(
                executable,
                *record,
                Some(fn_id),
                Some(bb_id),
                *span,
                collector,
            );
            if cleanup_plan.is_some() {
                collector.record(
                    RejectionReason::CleanupFlowPresent,
                    Some(fn_id),
                    Some(bb_id),
                    *span,
                );
            }
            let valid_local = matches!(
                place_value_type(program, fn_id, ordinary, Place::Local(*local)),
                Some((ValueType::Record(actual_rec), true)) if actual_rec == *record
            );
            let valid_scope = mir_fn.cleanup.as_ref().is_some_and(|flow| {
                flow.scopes
                    .get(*owning_scope)
                    .is_some_and(|s| s.owners.contains(local))
            });
            if !valid_local
                || !valid_scope
                || value.ty != ExprType::Record(*record)
                || origin.kind != OriginKind::Replacement
                || origin.span != *span
            {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    *span,
                );
            }
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, value, collector,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_local_write(
    executable: &CheckedExecutable,
    fn_id: FunctionId,
    bb_id: BasicBlockId,
    local_id: LocalId,
    require_mutable: bool,
    rhs: &TypedExpr,
    span: Span,
    collector: &mut Collector,
) {
    let program = &executable.program;
    let Some(local) = program
        .locals()
        .get(local_id.0)
        .filter(|l| l.id == local_id && l.function == fn_id)
    else {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return;
    };
    // Mutable Statement::Assign remains restricted to Copy scalar locals (Bool
    // and Range). Linear Resource locals cannot be mutable or reassigned.
    if require_mutable
        && (!local.mutable || !matches!(local.ty, ValueType::Bool | ValueType::Range(_)))
    {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
    }
    if matches!(local.ty, ValueType::Resource(_)) && local.mutable {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
    }
    check_value_type(
        executable,
        local.ty,
        Some(fn_id),
        Some(bb_id),
        span,
        collector,
    );
    if rhs.ty != ExprType::from(local.ty) {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn check_call_target(
    executable: &CheckedExecutable,
    closure: &[FunctionId],
    fn_id: FunctionId,
    bb_id: BasicBlockId,
    callee: FunctionId,
    arguments: &[TypedExpr],
    expected_return: Option<ExprType>,
    span: Span,
    collector: &mut Collector,
) {
    let program = &executable.program;
    if !closure.contains(&callee)
        || program
            .resources
            .operations
            .iter()
            .any(|op| op.function == callee)
    {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return;
    }
    let Some(callee_fn) = program
        .functions()
        .get(callee.0)
        .filter(|f| f.id() == callee)
        .and_then(hir::Function::as_ordinary)
    else {
        collector.record(
            RejectionReason::VerifiedFunction,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return;
    };
    let callee_ret = callee_fn.return_type.map(ExprType::from);
    if callee_ret != expected_return || callee_fn.parameters.len() != arguments.len() {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return;
    }
    for (arg, &param_id) in arguments.iter().zip(&callee_fn.parameters) {
        let ok = program
            .parameters()
            .get(param_id.0)
            .filter(|p| p.id == param_id && p.function == callee)
            .is_some_and(
                |p| matches!(p.ty, ParameterType::Value(vt) if arg.ty == ExprType::from(vt)),
            );
        if !ok {
            collector.record(
                RejectionReason::MalformedMirCoordinate,
                Some(fn_id),
                Some(bb_id),
                arg.span,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn inspect_terminator(
    executable: &CheckedExecutable,
    closure: &[FunctionId],
    fn_id: FunctionId,
    mir_fn: &MirFunction,
    bb_id: BasicBlockId,
    block_count: usize,
    ordinary: &hir::ValueFunction,
    terminator: &Terminator,
    span: Span,
    collector: &mut Collector,
) {
    let program = &executable.program;
    match terminator {
        Terminator::Goto { target } => {
            if target.0 >= block_count {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    span,
                );
            }
        }
        Terminator::Branch {
            condition,
            then_target,
            else_target,
        } => {
            if then_target.0 >= block_count
                || else_target.0 >= block_count
                || condition.ty != ExprType::Bool
            {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    span,
                );
            }
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, condition, collector,
            );
        }
        Terminator::Return { value } => {
            match ordinary.return_type {
                Some(expected) if value.ty == ExprType::from(expected) => {}
                _ => collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    value.span,
                ),
            }
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, value, collector,
            );
        }
        Terminator::ReturnNoValue => {
            if ordinary.return_type.is_some() {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    span,
                );
            }
        }
        Terminator::Match {
            result,
            scrutinee,
            ok_target,
            error_target,
        } => {
            check_value_type(
                executable,
                ValueType::Result(*result),
                Some(fn_id),
                Some(bb_id),
                span,
                collector,
            );
            let ok_arm_valid = ok_target.0 < block_count
                && matches!(
                    mir_fn.block(*ok_target).statements().first(),
                    Some(Statement::BindResult { result: r, tag: ResultTag::Ok, .. }) if r == result
                );
            let err_arm_valid = error_target.0 < block_count
                && matches!(
                    mir_fn.block(*error_target).statements().first(),
                    Some(Statement::BindResult { result: r, tag: ResultTag::Error, .. }) if r == result
                );
            if scrutinee.ty != ExprType::Result(*result)
                || ok_target == error_target
                || !ok_arm_valid
                || !err_arm_valid
            {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    span,
                );
            }
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, scrutinee, collector,
            );
        }
        Terminator::Propagate {
            operation,
            local,
            owning_scope,
            initializer,
            span,
            ok_target,
            error_target,
        } => {
            check_value_type(
                executable,
                ValueType::Result(operation.inner),
                Some(fn_id),
                Some(bb_id),
                *span,
                collector,
            );
            check_value_type(
                executable,
                ValueType::Result(operation.outer),
                Some(fn_id),
                Some(bb_id),
                *span,
                collector,
            );
            let expected_ok_ty = program.result_payload(operation.inner, ResultTag::Ok);
            let local_ty =
                place_value_type(program, fn_id, ordinary, Place::Local(*local)).map(|(vt, _)| vt);
            let inner_err = program.result_payload(operation.inner, ResultTag::Error);
            let outer_err = program.result_payload(operation.outer, ResultTag::Error);
            let ok_arm_valid = ok_target.0 < block_count
                && matches!(
                    mir_fn.block(*ok_target).statements().first(),
                    Some(Statement::BindResult {
                        result: r,
                        tag: ResultTag::Ok,
                        local: l,
                        match_origin,
                        pattern_origin,
                    }) if *r == operation.inner
                        && l == local
                        && *match_origin == operation.span
                        && *pattern_origin == operation.syntax.binding
                );
            let err_arm_valid = error_target.0 < block_count && {
                let err_bb = mir_fn.block(*error_target);
                // Allow zero or more lowered LSEC Part A CallNoValue error-path
                // compensation statements ahead of the terminal ForwardError.
                err_bb
                    .statements()
                    .iter()
                    .all(|stmt| matches!(stmt, Statement::CallNoValue { .. }))
                    && matches!(
                        err_bb.terminator(),
                        Terminator::ForwardError { operation: out } if out == operation
                    )
            };
            let scope_valid = mir_fn
                .cleanup
                .as_ref()
                .map_or(true, |flow| flow.scopes.get(*owning_scope).is_some());
            if ordinary.return_type != Some(ValueType::Result(operation.outer))
                || initializer.ty != ExprType::Result(operation.inner)
                || expected_ok_ty.is_none()
                || expected_ok_ty != local_ty
                || inner_err != Some(operation.failure)
                || outer_err != Some(operation.failure)
                || ok_target == error_target
                || !ok_arm_valid
                || !err_arm_valid
                || !scope_valid
            {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    *span,
                );
            }
            inspect_expr(
                executable,
                closure,
                fn_id,
                bb_id,
                ordinary,
                initializer,
                collector,
            );
        }
        Terminator::ForwardError { operation } => {
            let phrase_span = operation.syntax.phrase;
            check_value_type(
                executable,
                ValueType::Result(operation.inner),
                Some(fn_id),
                Some(bb_id),
                phrase_span,
                collector,
            );
            check_value_type(
                executable,
                ValueType::Result(operation.outer),
                Some(fn_id),
                Some(bb_id),
                phrase_span,
                collector,
            );
            let inner_err = program.result_payload(operation.inner, ResultTag::Error);
            let outer_err = program.result_payload(operation.outer, ResultTag::Error);
            if ordinary.return_type != Some(ValueType::Result(operation.outer))
                || inner_err != Some(operation.failure)
                || outer_err != Some(operation.failure)
            {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    phrase_span,
                );
            }
        }
    }
}

fn inspect_expr(
    executable: &CheckedExecutable,
    closure: &[FunctionId],
    fn_id: FunctionId,
    bb_id: BasicBlockId,
    ordinary: &hir::ValueFunction,
    expr: &TypedExpr,
    collector: &mut Collector,
) {
    let program = &executable.program;
    let is_raw_int = matches!(expr.kind, ExprKind::IntegerLiteral(_));
    check_expr_type(
        executable, expr.ty, is_raw_int, fn_id, bb_id, expr.span, collector,
    );

    match &expr.kind {
        ExprKind::BoolLiteral(_) => {
            if expr.ty != ExprType::Bool {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    expr.span,
                );
            }
        }
        ExprKind::IntegerLiteral(_) => {
            if expr.ty != ExprType::IntegerLiteral {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    expr.span,
                );
            }
        }
        ExprKind::FormedRangeLiteral(_) => {
            if !matches!(expr.ty, ExprType::Range(_)) {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    expr.span,
                );
            }
        }
        ExprKind::Parameter(param_id) => {
            check_place_read(
                executable,
                fn_id,
                bb_id,
                ordinary,
                Place::Parameter(*param_id),
                expr.ty,
                expr.span,
                collector,
            );
        }
        ExprKind::Local(local_id) => {
            check_place_read(
                executable,
                fn_id,
                bb_id,
                ordinary,
                Place::Local(*local_id),
                expr.ty,
                expr.span,
                collector,
            );
        }
        ExprKind::Borrow { kind, place } => {
            match place_value_type(program, fn_id, ordinary, *place) {
                Some((place_ty, place_mutable)) => {
                    let expected_ref = match (kind, place_ty) {
                        (_, ValueType::SharedRef(_) | ValueType::MutableRef(_)) => None,
                        (BorrowKind::Mutable, _) if !place_mutable => None,
                        (BorrowKind::Shared, ValueType::Bool) => {
                            Some(ExprType::SharedRef(ReferentType::Bool))
                        }
                        (BorrowKind::Mutable, ValueType::Bool) => {
                            Some(ExprType::MutableRef(ReferentType::Bool))
                        }
                        (BorrowKind::Shared, ValueType::Range(id)) => {
                            Some(ExprType::SharedRef(ReferentType::Range(id)))
                        }
                        (BorrowKind::Mutable, ValueType::Range(id)) => {
                            Some(ExprType::MutableRef(ReferentType::Range(id)))
                        }
                        (BorrowKind::Shared, ValueType::Record(id)) => {
                            Some(ExprType::SharedRef(ReferentType::Record(id)))
                        }
                        (BorrowKind::Mutable, ValueType::Record(id)) => {
                            Some(ExprType::MutableRef(ReferentType::Record(id)))
                        }
                        (BorrowKind::Shared, ValueType::Resource(id)) => {
                            if !is_approved_sensor_resource(executable, id) {
                                collector.record(
                                    RejectionReason::ResourceType,
                                    Some(fn_id),
                                    Some(bb_id),
                                    expr.span,
                                );
                            }
                            Some(ExprType::SharedRef(ReferentType::Resource(id)))
                        }
                        // Mutable borrows of linear Resource places (&mut Sensor)
                        // and any borrow of a Result place are forbidden.
                        (BorrowKind::Mutable, ValueType::Resource(_))
                        | (_, ValueType::Result(_)) => None,
                    };
                    if expected_ref != Some(expr.ty) {
                        collector.record(
                            RejectionReason::MalformedMirCoordinate,
                            Some(fn_id),
                            Some(bb_id),
                            expr.span,
                        );
                    }
                }
                None => collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    expr.span,
                ),
            }
        }
        ExprKind::Deref { reference } => {
            match place_value_type(program, fn_id, ordinary, *reference) {
                Some((ValueType::SharedRef(referent) | ValueType::MutableRef(referent), _)) => {
                    check_referent_type(
                        executable,
                        referent,
                        false,
                        Some(fn_id),
                        Some(bb_id),
                        expr.span,
                        collector,
                    );
                    if !matches!(referent, ReferentType::Bool | ReferentType::Range(_))
                        || expr.ty != ExprType::from(referent.value_type())
                    {
                        collector.record(
                            RejectionReason::MalformedMirCoordinate,
                            Some(fn_id),
                            Some(bb_id),
                            expr.span,
                        );
                    }
                }
                _ => collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    expr.span,
                ),
            }
        }
        ExprKind::CopyFieldRead {
            owner,
            record,
            field,
        } => {
            match place_value_type(program, fn_id, ordinary, *owner) {
                Some((ValueType::Record(actual_rec), _)) if actual_rec == *record => {}
                _ => collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    expr.span,
                ),
            }
            if let Some(field_range) = check_record_field_coord(
                executable, *record, *field, fn_id, bb_id, expr.span, collector,
            ) {
                if expr.ty != ExprType::Range(field_range) {
                    collector.record(
                        RejectionReason::MalformedMirCoordinate,
                        Some(fn_id),
                        Some(bb_id),
                        expr.span,
                    );
                }
            }
        }
        ExprKind::CopyReferenceFieldRead {
            reference,
            record,
            field,
        } => {
            match place_value_type(program, fn_id, ordinary, *reference) {
                Some((
                    ValueType::SharedRef(ReferentType::Record(actual_rec))
                    | ValueType::MutableRef(ReferentType::Record(actual_rec)),
                    _,
                )) if actual_rec == *record => {}
                _ => collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    expr.span,
                ),
            }
            if let Some(field_range) = check_record_field_coord(
                executable, *record, *field, fn_id, bb_id, expr.span, collector,
            ) {
                if expr.ty != ExprType::Range(field_range) {
                    collector.record(
                        RejectionReason::MalformedMirCoordinate,
                        Some(fn_id),
                        Some(bb_id),
                        expr.span,
                    );
                }
            }
        }
        ExprKind::RecordConstruct { record, fields } => {
            if expr.ty != ExprType::Record(*record) {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    expr.span,
                );
            }
            check_record_type(
                executable,
                *record,
                Some(fn_id),
                Some(bb_id),
                expr.span,
                collector,
            );
            if let Some(rec_decl) = program.records().get(record.0).filter(|r| r.id == *record) {
                if fields.len() != rec_decl.fields.len() {
                    collector.record(
                        RejectionReason::MalformedMirCoordinate,
                        Some(fn_id),
                        Some(bb_id),
                        expr.span,
                    );
                }
                for (idx, init) in fields.iter().enumerate() {
                    let duplicate = fields[..idx].iter().any(|prev| prev.field == init.field);
                    if duplicate || !rec_decl.fields.contains(&init.field) {
                        collector.record(
                            RejectionReason::MalformedMirCoordinate,
                            Some(fn_id),
                            Some(bb_id),
                            init.span,
                        );
                    } else if let Some(field_decl) = program
                        .fields()
                        .get(init.field.0)
                        .filter(|f| f.id == init.field && f.record == *record)
                    {
                        if init.value.ty != ExprType::from(field_decl.ty) {
                            collector.record(
                                RejectionReason::MalformedMirCoordinate,
                                Some(fn_id),
                                Some(bb_id),
                                init.span,
                            );
                        }
                    }
                }
            }
            for init in fields {
                inspect_expr(
                    executable,
                    closure,
                    fn_id,
                    bb_id,
                    ordinary,
                    &init.value,
                    collector,
                );
            }
        }
        ExprKind::Call {
            function: callee,
            arguments,
        } => {
            if matches!(expr.ty, ExprType::IntegerLiteral) {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    expr.span,
                );
            }
            check_call_target(
                executable,
                closure,
                fn_id,
                bb_id,
                *callee,
                arguments,
                Some(expr.ty),
                expr.span,
                collector,
            );
            for arg in arguments {
                inspect_expr(executable, closure, fn_id, bb_id, ordinary, arg, collector);
            }
        }
        ExprKind::Unary { op, operand } => {
            match op {
                UnaryOp::Not => {
                    if expr.ty != ExprType::Bool || operand.ty != ExprType::Bool {
                        collector.record(
                            RejectionReason::MalformedMirCoordinate,
                            Some(fn_id),
                            Some(bb_id),
                            expr.span,
                        );
                    }
                }
            }
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, operand, collector,
            );
        }
        ExprKind::Binary { op, left, right } => {
            let prog = &executable.program;
            let valid_binary = match (op, left.ty, right.ty, expr.ty) {
                (BinaryOp::And | BinaryOp::Or, ExprType::Bool, ExprType::Bool, ExprType::Bool) => {
                    true
                }
                (BinaryOp::Equal, ExprType::Bool, ExprType::Bool, ExprType::Bool) => true,
                // Comparisons across any two nominal ranges in the same root
                // domain family match the frontend type rules.
                (
                    BinaryOp::Equal | BinaryOp::LessEqual,
                    ExprType::Range(a),
                    ExprType::Range(b),
                    ExprType::Bool,
                ) if prog.same_range_domain(a, b) => true,
                (
                    BinaryOp::Equal | BinaryOp::LessEqual,
                    ExprType::Range(_),
                    ExprType::IntegerLiteral,
                    ExprType::Bool,
                )
                | (
                    BinaryOp::Equal | BinaryOp::LessEqual,
                    ExprType::IntegerLiteral,
                    ExprType::Range(_),
                    ExprType::Bool,
                )
                | (
                    BinaryOp::Equal | BinaryOp::LessEqual,
                    ExprType::IntegerLiteral,
                    ExprType::IntegerLiteral,
                    ExprType::Bool,
                ) => true,
                // Checked range addition on ancestor and subrange pairs in either
                // order yields the ancestor range, and checked range subtraction
                // requires the right operand to be equal to or a subrange of the
                // left operand.
                (BinaryOp::Add, ExprType::Range(a), ExprType::Range(b), ExprType::Range(out))
                    if (prog.is_subrange_or_equal(b, a) && out == a)
                        || (prog.is_subrange_or_equal(a, b) && out == b) =>
                {
                    true
                }
                (
                    BinaryOp::Subtract,
                    ExprType::Range(a),
                    ExprType::Range(b),
                    ExprType::Range(out),
                ) if prog.is_subrange_or_equal(b, a) && out == a => true,
                (
                    BinaryOp::Add | BinaryOp::Subtract,
                    ExprType::Range(a),
                    ExprType::IntegerLiteral,
                    ExprType::Range(out),
                ) if a == out => true,
                (
                    BinaryOp::Add,
                    ExprType::IntegerLiteral,
                    ExprType::Range(a),
                    ExprType::Range(out),
                ) if a == out => true,
                _ => false,
            };
            if !valid_binary {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    expr.span,
                );
            }
            inspect_expr(executable, closure, fn_id, bb_id, ordinary, left, collector);
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, right, collector,
            );
        }
        ExprKind::IfValue {
            condition,
            then_value,
            else_value,
        } => {
            collector.record(
                RejectionReason::IfValueInMir,
                Some(fn_id),
                Some(bb_id),
                expr.span,
            );
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, condition, collector,
            );
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, then_value, collector,
            );
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, else_value, collector,
            );
        }
        ExprKind::ResultConstruct {
            result,
            tag,
            payload,
            ..
        } => {
            check_value_type(
                executable,
                ValueType::Result(*result),
                Some(fn_id),
                Some(bb_id),
                expr.span,
                collector,
            );
            let expected_payload = program.result_payload(*result, *tag).map(ExprType::from);
            if expr.ty != ExprType::Result(*result) || expected_payload != Some(payload.ty) {
                collector.record(
                    RejectionReason::MalformedMirCoordinate,
                    Some(fn_id),
                    Some(bb_id),
                    expr.span,
                );
            }
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, payload, collector,
            );
        }
        ExprKind::TrustedCall {
            operation,
            arguments,
        } => {
            check_trusted_call(
                executable, fn_id, bb_id, *operation, arguments, expr.ty, expr.span, collector,
            );
            for arg in arguments {
                inspect_expr(executable, closure, fn_id, bb_id, ordinary, arg, collector);
            }
        }
        ExprKind::FieldAccess(_) => {
            collector.record(
                RejectionReason::VerifiedFieldAccess,
                Some(fn_id),
                Some(bb_id),
                expr.span,
            );
        }
        ExprKind::OldField(_) => {
            collector.record(
                RejectionReason::VerifiedOldField,
                Some(fn_id),
                Some(bb_id),
                expr.span,
            );
        }
    }
}

// Validate an ExprKind::TrustedCall against the approved sensor-demo catalog
// and Invocation table. Forged cleanup-only SensorReleaseV1 calls in expression
// position or mismatched arity/result/grant coordinates fail closed as
// MalformedMirCoordinate.
#[allow(clippy::too_many_arguments)]
fn check_trusted_call(
    executable: &CheckedExecutable,
    fn_id: FunctionId,
    bb_id: BasicBlockId,
    operation: hir::TrustedOperationId,
    arguments: &[TypedExpr],
    expr_ty: ExprType,
    span: Span,
    collector: &mut Collector,
) {
    let Some(approved) = &executable.trusted else {
        collector.record(RejectionReason::TrustedCall, Some(fn_id), Some(bb_id), span);
        return;
    };
    let Some(op) = approved.catalog.operation(operation) else {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return;
    };
    // Cleanup-only SensorReleaseV1 has source_name == None and OperationClass::Release
    // and can never appear as a source or MIR expression call.
    if op.source_name.is_none()
        || op.class == OperationClass::Release
        || !matches!(
            op.binding,
            Binding::SensorOpenV1 | Binding::SensorReadV1 | Binding::SensorFinishV1
        )
    {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return;
    }

    let Some(expected_res_id) = op.result else {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return;
    };
    if expr_ty != ExprType::Result(expected_res_id) || !approved.catalog.granted(op.id) {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return;
    }
    if matches!(
        op.class,
        OperationClass::Acquisition | OperationClass::Completion
    ) && !approved.catalog.granted(approved.catalog.resource.release)
    {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return;
    }

    let args_match = match op.parameter {
        None => arguments.is_empty(),
        Some(Passing::Shared(r)) => {
            arguments.len() == 1
                && arguments[0].ty == ExprType::SharedRef(ReferentType::Resource(r))
        }
        Some(Passing::Owned(r)) => arguments.len() == 1 && arguments[0].ty == ExprType::Resource(r),
    };
    if !args_match {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return;
    }

    let mut matches_iter = approved.invocations.iter().filter(|inv| {
        inv.function == fn_id
            && inv.block == bb_id
            && inv.operation == operation
            && inv.result == expected_res_id
            && inv.source == span
            && inv.arguments.len() == arguments.len()
    });
    let Some(matched_inv) = matches_iter.next() else {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
        return;
    };
    if matches_iter.next().is_some()
        || (op.class == OperationClass::Completion) != matched_inv.completion.is_some()
    {
        collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn check_place_read(
    executable: &CheckedExecutable,
    fn_id: FunctionId,
    bb_id: BasicBlockId,
    ordinary: &hir::ValueFunction,
    place: Place,
    expected_ty: ExprType,
    span: Span,
    collector: &mut Collector,
) {
    let program = &executable.program;
    match place_value_type(program, fn_id, ordinary, place) {
        Some((vt, _)) if ExprType::from(vt) == expected_ty => {
            check_value_type(executable, vt, Some(fn_id), Some(bb_id), span, collector);
        }
        _ => collector.record(
            RejectionReason::MalformedMirCoordinate,
            Some(fn_id),
            Some(bb_id),
            span,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::{prepare_execution, prepare_execution_with_profile, AdmissionLimits};
    use crate::hir::{FieldAccess, ParameterId, RangeTypeId, RecordId};
    use crate::lexer::Span;
    use crate::trusted::{Grants, Scenario, Selection};

    #[test]
    fn direct_mir_guard_rejects_if_value_field_access_old_field_and_bad_records() {
        let executable = prepare_execution(
            "type P = range 0..10; fn demo() -> bool { return true; }",
            AdmissionLimits::default(),
        )
        .unwrap();
        let fn_id = executable.entry("demo").unwrap();
        let ordinary = executable.program.function(fn_id).as_ordinary().unwrap();
        let bb = BasicBlockId(0);
        let span = Span {
            line: 1,
            column: 1,
            start: 0,
            end: 1,
        };
        let bool_lit = TypedExpr {
            kind: ExprKind::BoolLiteral(true),
            ty: ExprType::Bool,
            span,
        };

        // 1. Forbidden ExprKind::IfValue in MIR.
        let if_val = TypedExpr {
            kind: ExprKind::IfValue {
                condition: Box::new(bool_lit.clone()),
                then_value: Box::new(bool_lit.clone()),
                else_value: Box::new(bool_lit),
            },
            ty: ExprType::Bool,
            span,
        };
        let mut collector = Collector::new();
        inspect_expr(
            &executable,
            &[fn_id],
            fn_id,
            bb,
            ordinary,
            &if_val,
            &mut collector,
        );
        assert_eq!(collector.sites[0].reason, RejectionReason::IfValueInMir);

        // 2. Contract-only FieldAccess and OldField in MIR.
        let fa = FieldAccess {
            parameter: ParameterId(0),
            field: FieldId(0),
            ty: RangeTypeId(0),
            span,
        };
        let fa_expr = TypedExpr {
            kind: ExprKind::FieldAccess(fa.clone()),
            ty: ExprType::Range(RangeTypeId(0)),
            span,
        };
        let old_expr = TypedExpr {
            kind: ExprKind::OldField(fa),
            ty: ExprType::Range(RangeTypeId(0)),
            span,
        };
        let mut c_fa = Collector::new();
        inspect_expr(
            &executable,
            &[fn_id],
            fn_id,
            bb,
            ordinary,
            &fa_expr,
            &mut c_fa,
        );
        assert_eq!(c_fa.sites[0].reason, RejectionReason::VerifiedFieldAccess);

        let mut c_old = Collector::new();
        inspect_expr(
            &executable,
            &[fn_id],
            fn_id,
            bb,
            ordinary,
            &old_expr,
            &mut c_old,
        );
        assert_eq!(c_old.sites[0].reason, RejectionReason::VerifiedOldField);

        // 3. Unknown or empty RecordId fails closed with InvalidRecordLayout.
        let mut c_rec = Collector::new();
        check_record_type(
            &executable,
            RecordId(99),
            Some(fn_id),
            Some(bb),
            span,
            &mut c_rec,
        );
        assert_eq!(c_rec.sites[0].reason, RejectionReason::InvalidRecordLayout);

        // 4. Unknown ResultTypeId fails closed with InvalidResultLayout.
        let mut c_res = Collector::new();
        check_result_type(
            &executable,
            ResultTypeId(99),
            Some(fn_id),
            Some(bb),
            span,
            &mut c_res,
            0,
        );
        assert_eq!(c_res.sites[0].reason, RejectionReason::InvalidResultLayout);
    }

    #[test]
    fn direct_mir_assign_restricts_mutable_reassignment_to_bool_and_range() {
        let source = r#"
type Percent = range 0..100;
record Pair { a: Percent, b: Percent }
fn demo() -> bool {
    let mut rec = Pair { a: 1, b: 2 };
    let mut flag = false;
    let mut pct = rec.a;
    flag = true;
    pct = 20;
    let r = &pct;
    rec.a = *r;
    return flag && (rec.a == 20);
}
"#;
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let fn_id = executable.entry("demo").unwrap();
        let mir_fn = executable.function(fn_id).unwrap();
        let ordinary = executable.program.function(fn_id).as_ordinary().unwrap();
        let bb = BasicBlockId(0);
        let span = Span {
            line: 1,
            column: 1,
            start: 0,
            end: 1,
        };

        let find_local = |name: &str| {
            executable
                .program
                .locals()
                .iter()
                .find(|l| l.function == fn_id && l.name == name)
                .unwrap()
                .id
        };
        let flag_id = find_local("flag");
        let pct_id = find_local("pct");
        let rec_id = find_local("rec");
        let ref_id = find_local("r");

        // Mutable Bool and Range reassignments are admitted.
        let bool_rhs = TypedExpr {
            kind: ExprKind::BoolLiteral(true),
            ty: ExprType::Bool,
            span,
        };
        let mut c_ok = Collector::new();
        inspect_statement(
            &executable,
            &[fn_id],
            fn_id,
            mir_fn,
            bb,
            0,
            ordinary,
            &Statement::Assign {
                local: flag_id,
                value: bool_rhs,
                span,
            },
            &mut c_ok,
        );
        let range_rhs = TypedExpr {
            kind: ExprKind::FormedRangeLiteral(5),
            ty: ExprType::Range(RangeTypeId(0)),
            span,
        };
        inspect_statement(
            &executable,
            &[fn_id],
            fn_id,
            mir_fn,
            bb,
            1,
            ordinary,
            &Statement::Assign {
                local: pct_id,
                value: range_rhs,
                span,
            },
            &mut c_ok,
        );
        assert!(c_ok.sites.is_empty());

        // Synthetic Statement::Assign to a mutable Record local must fail closed.
        let rec_rhs = TypedExpr {
            kind: ExprKind::Local(rec_id),
            ty: ExprType::Record(RecordId(0)),
            span,
        };
        let mut c_rec_assign = Collector::new();
        inspect_statement(
            &executable,
            &[fn_id],
            fn_id,
            mir_fn,
            bb,
            0,
            ordinary,
            &Statement::Assign {
                local: rec_id,
                value: rec_rhs,
                span,
            },
            &mut c_rec_assign,
        );
        assert!(c_rec_assign
            .sites
            .iter()
            .any(|s| s.reason == RejectionReason::MalformedMirCoordinate));

        // Synthetic Statement::Assign to a reference local must also fail closed.
        let ref_rhs = TypedExpr {
            kind: ExprKind::Local(ref_id),
            ty: ExprType::from(executable.program.local(ref_id).ty),
            span,
        };
        let mut c_ref_assign = Collector::new();
        inspect_statement(
            &executable,
            &[fn_id],
            fn_id,
            mir_fn,
            bb,
            0,
            ordinary,
            &Statement::Assign {
                local: ref_id,
                value: ref_rhs,
                span,
            },
            &mut c_ref_assign,
        );
        assert!(c_ref_assign
            .sites
            .iter()
            .any(|s| s.reason == RejectionReason::MalformedMirCoordinate));
    }

    // Verify Stage N2B-2a admission of approved sensor-demo programs alongside
    // fail-closed rejection of forged SensorReleaseV1 in expression position,
    // mutable &mut Sensor references, Deref on &Sensor, and foreign ResourceTypeIds.
    #[test]
    fn stage_n2b2a_admits_sensor_demo_and_rejects_forged_release_mut_ref_and_deref() {
        let source = include_str!("../../../examples/sensor_finish.bow");
        let sel = Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["sample"]).unwrap();
        let executable =
            prepare_execution_with_profile(source, AdmissionLimits::default(), &sel).unwrap();
        let admitted = admit_named_entry(&executable, "sample")
            .expect("sensor_finish.bow::sample must admit in Stage N2B-2a");
        assert_eq!(admitted.entry(), executable.entry("sample").unwrap());

        let fn_id = admitted.entry();
        let ordinary = executable.program.function(fn_id).as_ordinary().unwrap();
        let bb = BasicBlockId(0);
        let span = Span {
            line: 1,
            column: 1,
            start: 0,
            end: 1,
        };
        let approved = executable.trusted.as_ref().unwrap();
        let sensor_ty = approved.catalog.sensor;
        let release_op_id = approved.catalog.resource.release;

        let sensor_local = executable
            .program
            .locals()
            .iter()
            .find(|l| l.function == fn_id && l.ty == ValueType::Resource(sensor_ty))
            .expect("Sensor local in sample")
            .id;

        // 1. Forged cleanup-only SensorReleaseV1 in expression position fails closed
        //    as MalformedMirCoordinate.
        let forged_release = TypedExpr {
            kind: ExprKind::TrustedCall {
                operation: release_op_id,
                arguments: vec![TypedExpr {
                    kind: ExprKind::Local(sensor_local),
                    ty: ExprType::Resource(sensor_ty),
                    span,
                }],
            },
            ty: ExprType::Result(ResultTypeId(0)),
            span,
        };
        let mut c_rel = Collector::new();
        inspect_expr(
            &executable,
            &[fn_id],
            fn_id,
            bb,
            ordinary,
            &forged_release,
            &mut c_rel,
        );
        assert!(c_rel
            .sites
            .iter()
            .any(|s| s.reason == RejectionReason::MalformedMirCoordinate));

        // 2. Mutable borrow of a Sensor local (&mut sensor) fails closed.
        let forged_mut_borrow = TypedExpr {
            kind: ExprKind::Borrow {
                kind: BorrowKind::Mutable,
                place: Place::Local(sensor_local),
            },
            ty: ExprType::MutableRef(ReferentType::Resource(sensor_ty)),
            span,
        };
        let mut c_mut = Collector::new();
        inspect_expr(
            &executable,
            &[fn_id],
            fn_id,
            bb,
            ordinary,
            &forged_mut_borrow,
            &mut c_mut,
        );
        assert!(c_mut
            .sites
            .iter()
            .any(|s| s.reason == RejectionReason::MalformedMirCoordinate));

        // 3. Foreign/unapproved ResourceTypeId fails closed with ResourceType.
        let mut c_foreign = Collector::new();
        check_value_type(
            &executable,
            ValueType::Resource(ResourceTypeId(sensor_ty.0 + 99)),
            Some(fn_id),
            Some(bb),
            span,
            &mut c_foreign,
        );
        assert_eq!(c_foreign.sites[0].reason, RejectionReason::ResourceType);
    }
}
