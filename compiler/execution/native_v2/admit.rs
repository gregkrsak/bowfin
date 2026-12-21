//! Stage N2A transitive fail-closed MIR admission over `CheckedExecutable`.
//!
//! Admission consumes the existing approved `CheckedExecutable` and its
//! validated `Contract` closure directly. It introduces no second type/ownership
//! solver and mints no independent approval authority.

use std::fmt;

use crate::effects::EffectSet;
use crate::execution::contract::{Contract, Limits as ContractLimits};
use crate::execution::{CheckedExecutable, ExecutionError};
use crate::hir::{
    self, BinaryOp, BorrowKind, ExprKind, ExprType, FieldId, FunctionId, LocalId, ParameterType,
    Place, RecordId, ReferentType, TypedExpr, UnaryOp, ValueType,
};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Statement, Terminator};

/// Upper bound on distinct rejection sites retained in one diagnostic report so
/// fail-closed reporting never performs unbounded allocation.
pub(in crate::execution) const MAX_REJECTION_SITES: usize = 64;

/// Structured Stage N2A rejection reason for constructs outside the frozen
/// Stage N2.0 resource-free contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum RejectionReason {
    TrustedProfile,
    VerifiedFunction,
    VerifiedParameterType,
    EscapingReferenceReturn,
    NonEmptyEffects,
    CleanupFlowPresent,
    TemporariesFlowPresent,
    ResultType,
    ResourceType,
    InvalidRecordLayout,
    InvalidRangeBounds,
    BindResult,
    ReplaceOwned,
    MatchTerminator,
    PropagateTerminator,
    ForwardErrorTerminator,
    IfValueInMir,
    ResultConstruct,
    TrustedCall,
    VerifiedFieldAccess,
    VerifiedOldField,
    MalformedMirCoordinate,
}

impl RejectionReason {
    pub(in crate::execution) const fn label(self) -> &'static str {
        match self {
            Self::TrustedProfile => "trusted profile / session custody deferred to Stage N2B",
            Self::VerifiedFunction => "verified contract function is not ordinary executable MIR",
            Self::VerifiedParameterType => "verified-only parameter representation in ordinary MIR",
            Self::EscapingReferenceReturn => "reference return type cannot cross function boundary",
            Self::NonEmptyEffects => "non-empty effect set deferred to Stage N2B",
            Self::CleanupFlowPresent => "MIR cleanup flow present (deferred to Stage N2B)",
            Self::TemporariesFlowPresent => {
                "MIR temporaries custody flow present (deferred to Stage N2B)"
            }
            Self::ResultType => "Result type deferred to Stage N2B",
            Self::ResourceType => "Resource / resource-bearing type deferred to Stage N2B",
            Self::InvalidRecordLayout => "Stage N2A records require >= 1 named-range fields",
            Self::InvalidRangeBounds => "named range declaration has invalid or missing bounds",
            Self::BindResult => "MIR Statement::BindResult deferred to Stage N2B",
            Self::ReplaceOwned => "MIR Statement::ReplaceOwned deferred to Stage N2B",
            Self::MatchTerminator => "MIR Terminator::Match deferred to Stage N2B",
            Self::PropagateTerminator => "MIR Terminator::Propagate deferred to Stage N2B",
            Self::ForwardErrorTerminator => "MIR Terminator::ForwardError deferred to Stage N2B",
            Self::IfValueInMir => "unlowered ExprKind::IfValue is forbidden in MIR",
            Self::ResultConstruct => "ExprKind::ResultConstruct deferred to Stage N2B",
            Self::TrustedCall => "ExprKind::TrustedCall deferred to Stage N2B",
            Self::VerifiedFieldAccess => "contract-only ExprKind::FieldAccess is forbidden in MIR",
            Self::VerifiedOldField => "contract-only ExprKind::OldField is forbidden in MIR",
            Self::MalformedMirCoordinate => {
                "MIR coordinate or operand type outside closure contract"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct RejectionSite {
    pub(in crate::execution) reason: RejectionReason,
    pub(in crate::execution) function: Option<FunctionId>,
    pub(in crate::execution) block: Option<BasicBlockId>,
    pub(in crate::execution) span: Span,
}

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
            "Stage N2A native admission rejected at {}:{}: {}",
            primary.span.line,
            primary.span.column,
            primary.reason.label()
        )
    }
}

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

/// Sealed witness that `executable` and its transitive `contract` closure from
/// `entry` satisfy every Stage N2A fail-closed admission rule.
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
            "Stage N2A contract entry mismatch",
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
            "Stage N2A contract closure missing root",
        )));
    }

    for &fn_id in closure {
        inspect_function(executable, closure, fn_id, &mut collector)?;
    }

    if program.trusted.is_some() || executable.trusted.is_some() {
        collector.record(
            RejectionReason::TrustedProfile,
            Some(entry),
            None,
            entry_span,
        );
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
            "Stage N2A closure references unknown HIR function",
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

    if ordinary.effects.set() != EffectSet::EMPTY {
        collector.record(RejectionReason::NonEmptyEffects, Some(fn_id), None, fn_span);
    }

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

    if mir_fn.effects().set() != EffectSet::EMPTY
        || !mir_fn.direct_effects.is_empty()
        || !mir_fn.cleanup_effect_sites.is_empty()
    {
        collector.record(RejectionReason::NonEmptyEffects, Some(fn_id), None, fn_span);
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

    // Walk every block in the MIR function, including statically dead blocks.
    for (bb_id, block) in mir_fn.blocks() {
        let block_origin = executable
            .origin(fn_id, bb_id)
            .map_err(NativeAdmitError::Integrity)?;

        for stmt in block.statements() {
            inspect_statement(executable, closure, fn_id, bb_id, ordinary, stmt, collector);
        }

        inspect_terminator(
            executable,
            closure,
            fn_id,
            bb_id,
            block_count,
            ordinary,
            block.terminator(),
            block_origin.span,
            collector,
        );
    }

    // Backstop closure invariants: recorded after scanning statements/types so
    // specific source causes (such as `Statement::ReplaceOwned` or `Result`)
    // appear first as `report.primary()` while still failing closed on any
    // synthetic MIR carrying `cleanup` or `temporaries`.
    if mir_fn.cleanup.is_some() {
        collector.record(
            RejectionReason::CleanupFlowPresent,
            Some(fn_id),
            None,
            fn_span,
        );
    }
    if mir_fn.temporaries.is_some() {
        collector.record(
            RejectionReason::TemporariesFlowPresent,
            Some(fn_id),
            None,
            fn_span,
        );
    }

    Ok(())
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
        ValueType::SharedRef(referent) | ValueType::MutableRef(referent) => {
            check_referent_type(executable, referent, fn_id, bb_id, span, collector);
        }
        ValueType::Result(_) => {
            collector.record(RejectionReason::ResultType, fn_id, bb_id, span);
        }
        ValueType::Resource(_) => {
            collector.record(RejectionReason::ResourceType, fn_id, bb_id, span);
        }
    }
}

fn check_referent_type(
    executable: &CheckedExecutable,
    referent: ReferentType,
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
        ReferentType::Resource(_) => {
            collector.record(RejectionReason::ResourceType, fn_id, bb_id, span);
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
    if record.fields.is_empty() {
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
            ValueType::Result(_) => {
                collector.record(RejectionReason::ResultType, fn_id, bb_id, span);
            }
            ValueType::Resource(_) => {
                collector.record(RejectionReason::ResourceType, fn_id, bb_id, span);
            }
            ValueType::Record(nested) => {
                if program.resources.is_leaf(nested)
                    || executable
                        .cleanup_plans
                        .get(nested.0)
                        .is_some_and(Option::is_some)
                {
                    collector.record(RejectionReason::ResourceType, fn_id, bb_id, span);
                } else {
                    collector.record(RejectionReason::InvalidRecordLayout, fn_id, bb_id, span);
                }
            }
            ValueType::Bool | ValueType::SharedRef(_) | ValueType::MutableRef(_) => {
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
        ExprType::Result(_) => {
            collector.record(RejectionReason::ResultType, Some(fn_id), Some(bb_id), span);
        }
        ExprType::Resource(_) => {
            collector.record(
                RejectionReason::ResourceType,
                Some(fn_id),
                Some(bb_id),
                span,
            );
        }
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

fn inspect_statement(
    executable: &CheckedExecutable,
    closure: &[FunctionId],
    fn_id: FunctionId,
    bb_id: BasicBlockId,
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
        Statement::BindResult { match_origin, .. } => {
            collector.record(
                RejectionReason::BindResult,
                Some(fn_id),
                Some(bb_id),
                *match_origin,
            );
        }
        Statement::ReplaceOwned { value, span, .. } => {
            collector.record(
                RejectionReason::ReplaceOwned,
                Some(fn_id),
                Some(bb_id),
                *span,
            );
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
    bb_id: BasicBlockId,
    block_count: usize,
    ordinary: &hir::ValueFunction,
    terminator: &Terminator,
    span: Span,
    collector: &mut Collector,
) {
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
        Terminator::Match { scrutinee, .. } => {
            collector.record(
                RejectionReason::MatchTerminator,
                Some(fn_id),
                Some(bb_id),
                span,
            );
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, scrutinee, collector,
            );
        }
        Terminator::Propagate {
            initializer, span, ..
        } => {
            collector.record(
                RejectionReason::PropagateTerminator,
                Some(fn_id),
                Some(bb_id),
                *span,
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
        Terminator::ForwardError { .. } => {
            collector.record(
                RejectionReason::ForwardErrorTerminator,
                Some(fn_id),
                Some(bb_id),
                span,
            );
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
                program,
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
                program,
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
                        (_, ValueType::Resource(_)) => {
                            collector.record(
                                RejectionReason::ResourceType,
                                Some(fn_id),
                                Some(bb_id),
                                expr.span,
                            );
                            None
                        }
                        (_, ValueType::Result(_)) => {
                            collector.record(
                                RejectionReason::ResultType,
                                Some(fn_id),
                                Some(bb_id),
                                expr.span,
                            );
                            None
                        }
                    };
                    if let Some(expected) = expected_ref {
                        if expr.ty != expected {
                            collector.record(
                                RejectionReason::MalformedMirCoordinate,
                                Some(fn_id),
                                Some(bb_id),
                                expr.span,
                            );
                        }
                    } else if !matches!(place_ty, ValueType::Resource(_) | ValueType::Result(_)) {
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
                // Stage N2A admits comparisons across any two nominal ranges in the
                // same root domain family, matching the frontend type rules.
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
                // Stage N2A admits checked range addition on ancestor/subrange pairs
                // in either order (yielding the ancestor range) and checked range
                // subtraction when the right operand is equal to or a subrange of
                // the left operand.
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
            // Suppress a redundant MalformedMirCoordinate if an operand is
            // already a rejected Result/Resource type.
            let has_deferred_ty = matches!(left.ty, ExprType::Result(_) | ExprType::Resource(_))
                || matches!(right.ty, ExprType::Result(_) | ExprType::Resource(_))
                || matches!(expr.ty, ExprType::Result(_) | ExprType::Resource(_));
            if !valid_binary && !has_deferred_ty {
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
        ExprKind::ResultConstruct { payload, .. } => {
            collector.record(
                RejectionReason::ResultConstruct,
                Some(fn_id),
                Some(bb_id),
                expr.span,
            );
            inspect_expr(
                executable, closure, fn_id, bb_id, ordinary, payload, collector,
            );
        }
        ExprKind::TrustedCall { arguments, .. } => {
            collector.record(
                RejectionReason::TrustedCall,
                Some(fn_id),
                Some(bb_id),
                expr.span,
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

#[allow(clippy::too_many_arguments)]
fn check_place_read(
    program: &hir::Program,
    fn_id: FunctionId,
    bb_id: BasicBlockId,
    ordinary: &hir::ValueFunction,
    place: Place,
    expected_ty: ExprType,
    span: Span,
    collector: &mut Collector,
) {
    match place_value_type(program, fn_id, ordinary, place) {
        Some((vt, _)) if ExprType::from(vt) == expected_ty => {}
        Some((ValueType::Result(_), _)) => {
            collector.record(RejectionReason::ResultType, Some(fn_id), Some(bb_id), span);
        }
        Some((ValueType::Resource(_), _)) => {
            collector.record(
                RejectionReason::ResourceType,
                Some(fn_id),
                Some(bb_id),
                span,
            );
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
    use crate::execution::{prepare_execution, AdmissionLimits};
    use crate::hir::{FieldAccess, ParameterId, RangeTypeId, RecordId};
    use crate::lexer::Span;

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

        // 1. Forbidden `ExprKind::IfValue` in MIR.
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

        // 2. Contract-only `FieldAccess` and `OldField` in MIR.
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

        // 3. Unknown / empty RecordId fails closed with `InvalidRecordLayout`.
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
            bb,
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
            bb,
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
            bb,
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
            bb,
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
}
