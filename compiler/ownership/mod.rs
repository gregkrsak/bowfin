//! Owned moves, acyclic loans, and stable structured-loop references in ordinary HIR.
//! Availability and active loans are orthogonal private state; no runtime behavior.
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
pub(crate) mod outcomes;
use outcomes::Outcome;

use crate::{
    diagnostics::Diagnostic,
    hir,
    hir::{
        BorrowKind, ExprKind, ExprType, FieldId, FunctionId, LocalId, ParameterId, ParameterType,
        Place, Program, RecordId, ReferentType, TypedExpr, ValueFunction, ValueStatement,
        ValueType,
    },
    lexer::Span,
};

fn statement_span(statement: &ValueStatement) -> Span {
    match statement {
        ValueStatement::Let { span, .. }
        | ValueStatement::RecordDestructure { span, .. }
        | ValueStatement::Assign { span, .. }
        | ValueStatement::DerefAssign { span, .. }
        | ValueStatement::CopyFieldAssign { span, .. }
        | ValueStatement::CopyReferenceFieldAssign { span, .. }
        | ValueStatement::CallNoValue { span, .. }
        | ValueStatement::OnError { span, .. }
        | ValueStatement::If { span, .. }
        | ValueStatement::Match { span, .. }
        | ValueStatement::While { span, .. }
        | ValueStatement::Return { span, .. }
        | ValueStatement::ReturnNoValue { span }
        | ValueStatement::Break { span }
        | ValueStatement::Continue { span } => *span,
    }
}

type OwnershipResult<T = ()> = Result<T, Box<Diagnostic>>;

// A count is consumed only by analysis of its own path. At a conditional the
// suffix is shared, but sibling-only counts are removed before edge expiry.
type FutureUses = BTreeMap<Place, usize>;
fn future_uses(statements: &[ValueStatement]) -> FutureUses {
    let mut uses = FutureUses::new();
    count_statements(statements, &mut uses);
    uses
}
fn count_statements(statements: &[ValueStatement], uses: &mut FutureUses) {
    for statement in statements {
        match statement {
            ValueStatement::Continue { .. }
            | ValueStatement::Break { .. }
            | ValueStatement::ReturnNoValue { .. } => {}
            ValueStatement::While {
                condition, body, ..
            } => {
                // Finite traversal/suffix bookkeeping only. Recurrent loan
                // obligations are discovered and retained separately, not counted.
                count_expression(condition, uses);
                count_statements(body, uses);
            }
            ValueStatement::If {
                condition,
                then_body,
                else_body,
                ..
            } => {
                count_expression(condition, uses);
                count_statements(then_body, uses);
                count_statements(else_body, uses);
            }
            ValueStatement::Match {
                scrutinee, arms, ..
            } => {
                count_expression(scrutinee, uses);
                for arm in arms {
                    count_statements(&arm.body, uses);
                }
            }
            ValueStatement::CallNoValue { arguments, .. }
            | ValueStatement::OnError { arguments, .. } => {
                for argument in arguments {
                    count_expression(argument, uses);
                }
            }
            ValueStatement::Let { initializer, .. }
            | ValueStatement::RecordDestructure { initializer, .. } => {
                count_expression(initializer, uses)
            }
            ValueStatement::CopyFieldAssign { value, .. }
            | ValueStatement::Return { value, .. }
            | ValueStatement::Assign { value, .. } => count_expression(value, uses),
            ValueStatement::CopyReferenceFieldAssign {
                reference, value, ..
            }
            | ValueStatement::DerefAssign {
                reference, value, ..
            } => {
                *uses.entry(*reference).or_default() += 1;
                count_expression(value, uses);
            }
        }
    }
}
fn count_expression(expression: &TypedExpr, uses: &mut FutureUses) {
    match &expression.kind {
        ExprKind::ResultConstruct { payload, .. } => count_expression(payload, uses),
        ExprKind::IfValue {
            condition,
            then_value,
            else_value,
        } => {
            count_expression(condition, uses);
            count_expression(then_value, uses);
            count_expression(else_value, uses);
        }
        ExprKind::RecordConstruct { fields, .. } => {
            for entry in fields {
                count_expression(&entry.value, uses);
            }
        }
        ExprKind::CopyFieldRead { owner, .. } => *uses.entry(*owner).or_default() += 1,
        ExprKind::Deref { reference } | ExprKind::CopyReferenceFieldRead { reference, .. } => {
            *uses.entry(*reference).or_default() += 1
        }
        ExprKind::Parameter(id) => *uses.entry(Place::Parameter(*id)).or_default() += 1,
        ExprKind::Local(id) => *uses.entry(Place::Local(*id)).or_default() += 1,
        ExprKind::Call { arguments, .. } | ExprKind::TrustedCall { arguments, .. } => {
            for argument in arguments {
                count_expression(argument, uses);
            }
        }
        ExprKind::Unary { operand, .. } => count_expression(operand, uses),
        ExprKind::Binary { left, right, .. } => {
            count_expression(left, uses);
            count_expression(right, uses);
        }
        ExprKind::IntegerLiteral(_)
        | ExprKind::FormedRangeLiteral(_)
        | ExprKind::BoolLiteral(_)
        | ExprKind::Borrow { .. }
        | ExprKind::FieldAccess(_)
        | ExprKind::OldField(_) => {}
    }
}
fn subtract_uses(future: &mut FutureUses, uses: &FutureUses) {
    for (place, count) in uses {
        let remaining = future.get_mut(place).expect("counted branch use");
        *remaining = remaining
            .checked_sub(*count)
            .expect("branch uses belong to suffix");
    }
}
fn with_branch_uses(continuation: &FutureUses, branch: &FutureUses) -> FutureUses {
    let mut future = continuation.clone();
    for (place, count) in branch {
        *future.entry(*place).or_default() += count;
    }
    future
}

// Finite, syntax-directed summaries. Break/continue replace the same-iteration
// suffix with the target loop's outside continuation. Recurrence is NOT encoded
// here: the independently scoped LoanId obligations remain authoritative.
fn block_future(
    body: &[ValueStatement],
    after: &FutureUses,
    continuing: &FutureUses,
) -> FutureUses {
    let mut future = after.clone();
    for statement in body.iter().rev() {
        future = statement_future(statement, &future, continuing);
    }
    future
}
fn statement_future(
    statement: &ValueStatement,
    after: &FutureUses,
    continuing: &FutureUses,
) -> FutureUses {
    match statement {
        ValueStatement::Match {
            scrutinee, arms, ..
        } => {
            let mut future = FutureUses::new();
            for arm in arms {
                for (place, count) in block_future(&arm.body, after, continuing) {
                    let entry = future.entry(place).or_default();
                    *entry = (*entry).max(count);
                }
            }
            count_expression(scrutinee, &mut future);
            future
        }
        ValueStatement::ReturnNoValue { .. } => FutureUses::new(),
        ValueStatement::Return { value, .. } => {
            let mut uses = FutureUses::new();
            count_expression(value, &mut uses);
            uses
        }
        ValueStatement::Continue { .. } | ValueStatement::Break { .. } => continuing.clone(),
        ValueStatement::If {
            condition,
            then_body,
            else_body,
            ..
        } => {
            let mut future = block_future(then_body, after, continuing);
            for (place, count) in block_future(else_body, after, continuing) {
                let entry = future.entry(place).or_default();
                *entry = (*entry).max(count);
            }
            count_expression(condition, &mut future);
            future
        }
        _ => {
            let mut future = after.clone();
            count_statements(std::slice::from_ref(statement), &mut future);
            future
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Fallthrough,
    Continue,
    Break,
    NoFallthrough,
    Return,
}

// Discover syntactic reference-place uses on all checked paths, including nested
// loops. This set creates scoped recurrent obligations; it is not FutureUses.
fn reference_uses(body: &[ValueStatement]) -> BTreeSet<Place> {
    fn expression(expr: &TypedExpr, uses: &mut BTreeSet<Place>) {
        match &expr.kind {
            ExprKind::ResultConstruct { payload, .. } => expression(payload, uses),
            ExprKind::Parameter(id) => {
                uses.insert(Place::Parameter(*id));
            }
            ExprKind::Local(id) => {
                uses.insert(Place::Local(*id));
            }
            ExprKind::RecordConstruct { fields, .. } => {
                for entry in fields {
                    expression(&entry.value, uses);
                }
            }
            ExprKind::CopyFieldRead { .. } => {} // Named owned root, never a reference handle.
            ExprKind::Deref { reference } | ExprKind::CopyReferenceFieldRead { reference, .. } => {
                uses.insert(*reference);
            }
            ExprKind::Call { arguments, .. } | ExprKind::TrustedCall { arguments, .. } => {
                for argument in arguments {
                    expression(argument, uses);
                }
            }
            ExprKind::IfValue {
                condition,
                then_value,
                else_value,
            } => {
                expression(condition, uses);
                expression(then_value, uses);
                expression(else_value, uses);
            }
            ExprKind::Unary { operand, .. } => expression(operand, uses),
            ExprKind::Binary { left, right, .. } => {
                expression(left, uses);
                expression(right, uses);
            }
            ExprKind::IntegerLiteral(_)
            | ExprKind::FormedRangeLiteral(_)
            | ExprKind::BoolLiteral(_)
            | ExprKind::Borrow { .. }
            | ExprKind::FieldAccess(_)
            | ExprKind::OldField(_) => {}
        }
    }
    fn statements(body: &[ValueStatement], uses: &mut BTreeSet<Place>) {
        for statement in body {
            match statement {
                ValueStatement::Match {
                    scrutinee, arms, ..
                } => {
                    expression(scrutinee, uses);
                    for arm in arms {
                        statements(&arm.body, uses);
                    }
                }
                ValueStatement::Continue { .. }
                | ValueStatement::Break { .. }
                | ValueStatement::ReturnNoValue { .. } => {}
                ValueStatement::While {
                    condition, body, ..
                } => {
                    expression(condition, uses);
                    statements(body, uses);
                }
                ValueStatement::If {
                    condition,
                    then_body,
                    else_body,
                    ..
                } => {
                    expression(condition, uses);
                    statements(then_body, uses);
                    statements(else_body, uses);
                }
                ValueStatement::CallNoValue { arguments, .. }
                | ValueStatement::OnError { arguments, .. } => {
                    for argument in arguments {
                        expression(argument, uses);
                    }
                }
                ValueStatement::Let { initializer, .. }
                | ValueStatement::RecordDestructure { initializer, .. } => {
                    expression(initializer, uses)
                }
                ValueStatement::CopyFieldAssign { value, .. }
                | ValueStatement::Assign { value, .. }
                | ValueStatement::Return { value, .. } => expression(value, uses),
                ValueStatement::CopyReferenceFieldAssign {
                    reference, value, ..
                }
                | ValueStatement::DerefAssign {
                    reference, value, ..
                } => {
                    uses.insert(*reference);
                    expression(value, uses);
                }
            }
        }
    }
    let mut uses = BTreeSet::new();
    statements(body, &mut uses);
    uses
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OwnershipKind {
    Copy,
    Move,
}
fn ownership_kind(ty: ValueType) -> OwnershipKind {
    match ty {
        ValueType::Bool | ValueType::Range(_) | ValueType::SharedRef(_) => OwnershipKind::Copy,
        ValueType::Record(_)
        | ValueType::Resource(_)
        | ValueType::MutableRef(_)
        | ValueType::Result(_) => OwnershipKind::Move,
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transfer {
    Match,
    RecordDestructure(RecordId),
    Propagate(LocalId),
    ResultPayload(hir::ResultTypeId, hir::ResultTag),
    Local(LocalId),
    Argument(ParameterId),
    TrustedArgument(hir::TrustedOperationId, usize),
    Return(FunctionId),
    WriteThrough(Place),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Available,
    Moved { span: Span, transfer: Transfer },
    ConditionalMove { span: Span },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct LoanId(usize);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoanOrigin {
    ExternalParameter(ParameterId),
    LocalBinding(LocalId),
    Unbound, // A direct borrow argument has no stored handle lineage.
}
#[derive(Clone)]
struct Loan {
    // External reference parameters have no owner identity in this function.
    owner: Option<Place>,
    // Binding origin distinguishes compatible loans without a second LoanId map.
    origin: LoanOrigin,
    kind: BorrowKind,
    span: Span,
    held: usize,
}

/// Inspect canonical typed HIR; report the first substantive move/loan error.
/// compile_source runs resolution and typing before this phase.
pub fn check(program: &Program) -> Result<(), Vec<Diagnostic>> {
    analyze(program).map(|_| ())
}

pub(crate) fn analyze(
    program: &Program,
) -> Result<Vec<crate::effects::custody::Site>, Vec<Diagnostic>> {
    analyze_with(program, None).map(|a| a.0)
}

pub(crate) fn evidence_bounded(
    program: &Program,
    context: &crate::bounded::Context,
) -> Result<(Vec<crate::effects::custody::Site>, Vec<outcomes::Witness>), Vec<Diagnostic>> {
    analyze_with(program, Some(context))
}

fn effect_analysis_error(
    error: crate::hir::resources::PlanError,
    context: Option<&crate::bounded::Context>,
) -> Vec<Diagnostic> {
    use crate::hir::resources::PlanError;
    if let Some(context) = context {
        let kind = match error {
            PlanError::Limit(_) => Some(crate::bounded::ResourceKind::Limit),
            PlanError::Host(_) => Some(crate::bounded::ResourceKind::Host),
            PlanError::Integrity(_) => None,
        };
        if let Some(kind) = kind {
            context.fail(crate::bounded::ResourceFailure {
                kind,
                resource: error.message(),
                span: crate::bounded::START,
            });
        }
    }
    vec![Diagnostic::semantic(
        crate::bounded::START,
        error.message(),
        "canonical bounded cleanup effect evidence is required",
    )]
}

fn analyze_with(
    program: &Program,
    context: Option<&crate::bounded::Context>,
) -> Result<(Vec<crate::effects::custody::Site>, Vec<outcomes::Witness>), Vec<Diagnostic>> {
    use crate::effects::{custody::Custody, EffectSet};
    use crate::hir::resources::PlanError;
    let active = program
        .resources
        .leaves
        .iter()
        .any(|l| l.cleanup_effects != EffectSet::EMPTY)
        || program
            .resources
            .operations
            .iter()
            .any(|o| o.effects != EffectSet::EMPTY);
    let summaries = if active {
        program
            .resources
            .validate(program)
            .map_err(|e| effect_analysis_error(e, context))?;
        let plans = program
            .resources
            .plans(program)
            .map_err(|e| effect_analysis_error(e, context))?;
        program
            .resources
            .summaries(program, &plans)
            .map_err(|e| effect_analysis_error(e, context))?
    } else {
        Vec::new()
    };
    if !summaries.is_empty() || program.trusted.is_some() {
        if let Some(context) = context {
            let site_nodes = crate::effects::custody::site_bound(program, &summaries);
            let max_holders = crate::effects::custody::holder_bound(program, &summaries);
            context
                .reserve_cleanup_effects(site_nodes, max_holders)
                .map_err(|e| {
                    effect_analysis_error(
                        match e.kind {
                            crate::bounded::ResourceKind::Limit => PlanError::Limit(e.resource),
                            crate::bounded::ResourceKind::Host => PlanError::Host(e.resource),
                        },
                        Some(context),
                    )
                })?;
        }
    }
    let trail =
        (!program.result_types().is_empty()).then(|| Rc::new(std::cell::RefCell::new(Vec::new())));
    if trail.is_some() {
        if let Some(c) = context {
            c.reserve_outcomes(outcomes::reservation_bounds(program))
                .map_err(|e| effect_analysis_error(PlanError::Limit(e.resource), Some(c)))?;
        }
    }
    let summaries = Rc::new(summaries);
    let mut sites = Vec::new();
    for function in program.functions().iter().filter_map(|f| f.as_ordinary()) {
        let mut checker = Checker::new(program, function);
        checker.context = context;
        checker.outcome_trail = trail.clone();
        for (place, fact) in checker.outcomes.clone() {
            checker
                .witness(
                    fact.origin,
                    outcomes::Action::Initialize(place, fact.result),
                )
                .map_err(|e| vec![*e])?;
        }
        // Registered stubs are fixed primitive boundaries, never callback bodies.
        if (!summaries.is_empty() || program.trusted.is_some())
            && !program
                .resources
                .operations
                .iter()
                .any(|o| o.function == function.id)
        {
            let mut custody = Custody::new(
                function.id,
                summaries.clone(),
                program
                    .trusted
                    .as_ref()
                    .map(|c| (c.sensor, c.resource.effects)),
            );
            for parameter in &function.parameters {
                if let ParameterType::Value(ty) = program.parameter(*parameter).ty {
                    custody.initialize(Place::Parameter(*parameter), ty);
                }
            }
            checker.cleanup_custody = Some(custody);
        }
        checker.body(function).map_err(|e| vec![*e])?;
        if let Some(custody) = checker.cleanup_custody {
            let new_sites = custody.into_sites();
            crate::effects::custody::reserve_output(&mut sites, new_sites.len())
                .map_err(|e| effect_analysis_error(e, context))?;
            sites.extend(new_sites);
        }
    }
    let witnesses = trail
        .map(|t| {
            Rc::try_unwrap(t)
                .expect("ownership trail retained after analysis")
                .into_inner()
        })
        .unwrap_or_default();
    Ok((sites, witnesses))
}
fn checked_place_type(program: &Program, function: FunctionId, place: Place) -> Option<ValueType> {
    match place {
        Place::Parameter(id) => program
            .parameters()
            .get(id.0)
            .filter(|p| p.id == id && p.function == function)
            .and_then(|p| match p.ty {
                ParameterType::Value(ty) => Some(ty),
                _ => None,
            }),
        Place::Local(id) => program
            .locals()
            .get(id.0)
            .filter(|l| l.id == id && l.function == function)
            .map(|l| l.ty),
    }
}
/// Immutable location metadata only; never caches state-dependent lineage.
/// Borrow canonical expressions and share this once-built index across snapshots.
struct Initializers<'a> {
    function: FunctionId,
    entries: BTreeMap<LocalId, &'a TypedExpr>,
    arm_bindings: BTreeSet<LocalId>,
    invalid: Option<Span>,
}
impl<'a> Initializers<'a> {
    fn new(program: &'a Program, function: &'a ValueFunction) -> Self {
        let mut index = Self {
            function: function.id,
            entries: BTreeMap::new(),
            arm_bindings: BTreeSet::new(),
            invalid: None,
        };
        let result = (|| {
            if !program
                .functions()
                .get(function.id.0)
                .and_then(|f| f.as_ordinary())
                .is_some_and(|canonical| std::ptr::eq(canonical, function))
            {
                return Err(function.span);
            }
            index.statements(program, &function.body)?;
            // Require the complete reciprocal table/statement relationship,
            // including locals not reached by an actual reference use.
            for (position, local) in program.locals().iter().enumerate() {
                if local.function == function.id
                    && (local.id != LocalId(position)
                        || (!index.entries.contains_key(&local.id)
                            && !index.arm_bindings.contains(&local.id)))
                {
                    return Err(local.span);
                }
            }
            Ok(())
        })();
        index.invalid = result.err();
        index
    }
    fn statements(&mut self, program: &Program, body: &'a [ValueStatement]) -> Result<(), Span> {
        for statement in body {
            #[cfg(test)]
            initializer_probe::update(|c| c.construction_visits += 1);
            match statement {
                ValueStatement::Match {
                    scrutinee,
                    arms,
                    span,
                } => {
                    let ExprType::Result(result) = scrutinee.ty else {
                        return Err(*span);
                    };
                    if arms.len() != 2 || arms[0].tag == arms[1].tag {
                        return Err(*span);
                    };
                    for arm in arms {
                        let local = program
                            .locals()
                            .get(arm.binding.0)
                            .ok_or(arm.pattern_span)?;
                        if local.id != arm.binding
                            || local.function != self.function
                            || local.mutable
                            || Some(local.ty) != program.result_payload(result, arm.tag)
                            || self.entries.contains_key(&arm.binding)
                            || !self.arm_bindings.insert(arm.binding)
                        {
                            return Err(arm.pattern_span);
                        }
                        self.statements(program, &arm.body)?;
                    }
                }
                ValueStatement::Let {
                    local,
                    initializer,
                    span,
                    propagation,
                } => {
                    let declaration = program
                        .locals()
                        .get(local.0)
                        .filter(|l| l.id == *local && l.function == self.function)
                        .ok_or(*span)?;
                    // Check structural source identity before traversal can index
                    // a forged root. No availability/loan/transfer fact is cached.
                    if matches!(
                        declaration.ty,
                        ValueType::SharedRef(_) | ValueType::MutableRef(_)
                    ) {
                        let source = match initializer.kind {
                            ExprKind::Parameter(id) => Some(Place::Parameter(id)),
                            ExprKind::Local(id) => Some(Place::Local(id)),
                            ExprKind::Borrow { place, .. } => Some(place),
                            _ => None,
                        };
                        if source.is_some_and(|place| {
                            checked_place_type(program, self.function, place).is_none()
                        }) {
                            return Err(*span);
                        }
                    }
                    if propagation.map_or(
                        initializer.ty != ExprType::from(declaration.ty),
                        |mode| {
                            mode.validate(program, self.function, *local, initializer, *span)
                                .is_err()
                        },
                    ) || self.entries.insert(*local, initializer).is_some()
                    {
                        return Err(*span);
                    }
                }
                ValueStatement::RecordDestructure {
                    record,
                    scrutinee_local,
                    initializer,
                    fields,
                    span,
                } => {
                    let Some(record_decl) =
                        program.records().get(record.0).filter(|r| r.id == *record)
                    else {
                        return Err(*span);
                    };
                    if program
                        .resources
                        .leaves
                        .iter()
                        .any(|leaf| leaf.record == *record)
                        || fields.len() != record_decl.fields.len()
                    {
                        return Err(*span);
                    }
                    let scrutinee_decl = program
                        .locals()
                        .get(scrutinee_local.0)
                        .filter(|l| {
                            l.id == *scrutinee_local
                                && l.function == self.function
                                && !l.mutable
                                && l.ty == ValueType::Record(*record)
                        })
                        .ok_or(*span)?;
                    if initializer.ty != ExprType::from(scrutinee_decl.ty)
                        || self.arm_bindings.contains(scrutinee_local)
                        || self.entries.insert(*scrutinee_local, initializer).is_some()
                    {
                        return Err(*span);
                    }
                    for (index, entry) in fields.iter().enumerate() {
                        if !record_decl.fields.contains(&entry.field)
                            || fields[..index]
                                .iter()
                                .any(|prev| prev.field == entry.field || prev.local == entry.local)
                        {
                            return Err(entry.span);
                        }
                        let expected_ty = program.field(entry.field).ty;
                        let bound_decl = program
                            .locals()
                            .get(entry.local.0)
                            .filter(|l| {
                                l.id == entry.local
                                    && l.function == self.function
                                    && l.ty == expected_ty
                                    && entry.ty == expected_ty
                                    && matches!(expected_ty, ValueType::Range(_))
                            })
                            .ok_or(entry.span)?;
                        if self.entries.contains_key(&bound_decl.id)
                            || !self.arm_bindings.insert(bound_decl.id)
                        {
                            return Err(entry.span);
                        }
                    }
                }
                ValueStatement::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    self.statements(program, then_body)?;
                    self.statements(program, else_body)?;
                }
                ValueStatement::While { body, .. } => self.statements(program, body)?,
                ValueStatement::ReturnNoValue { .. }
                | ValueStatement::CallNoValue { .. }
                | ValueStatement::OnError { .. }
                | ValueStatement::Break { .. }
                | ValueStatement::Continue { .. }
                | ValueStatement::CopyFieldAssign { .. }
                | ValueStatement::CopyReferenceFieldAssign { .. }
                | ValueStatement::Assign { .. }
                | ValueStatement::DerefAssign { .. }
                | ValueStatement::Return { .. } => {}
            }
        }
        Ok(())
    }
    fn get(&self, function: FunctionId, local: LocalId) -> Option<&'a TypedExpr> {
        #[cfg(test)]
        initializer_probe::update(|c| c.lookups += 1);
        if self.invalid.is_some() || function != self.function {
            return None;
        }
        self.entries.get(&local).copied()
    }
}
// Test-only actual operation counts, separate from ownership transaction state.
#[cfg(test)]
mod initializer_probe {
    use std::cell::Cell;
    #[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
    pub(super) struct Counts {
        pub construction_visits: usize,
        pub lookups: usize,
        pub origin_calls: usize,
        pub max_depth: usize,
    }
    std::thread_local! { static COUNTS: Cell<Counts> = Cell::new(Counts::default()); }
    pub(super) fn reset() {
        COUNTS.with(|c| c.set(Counts::default()));
    }
    pub(super) fn counts() -> Counts {
        COUNTS.with(Cell::get)
    }
    pub(super) fn update(f: impl FnOnce(&mut Counts)) {
        COUNTS.with(|c| {
            let mut value = c.get();
            f(&mut value);
            c.set(value);
        });
    }
}
// Each nested loop owns a distinct header boundary. Branch snapshots inherit it;
// locals introduced in an outer iteration are pre-existing at an inner header.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LoopScope {
    header_places: BTreeSet<Place>,
    header_handles: BTreeSet<Place>,
    header_loans: BTreeSet<LoanId>,
    condition: bool,
}
impl LoopScope {
    fn new(header: &Checker<'_>, condition: bool) -> Self {
        Self {
            header_places: header.states.keys().copied().collect(),
            header_handles: header.handles.keys().copied().collect(),
            header_loans: header.loans.keys().copied().collect(),
            condition,
        }
    }
}
// Each saved header predates pushing its own target. Rc shares immutable
// snapshots among branch copies; nesting is a finite stack, never a CFG solver.
#[derive(Clone)]
struct LoopTarget<'a> {
    header: Rc<Checker<'a>>,
    exit: Rc<Checker<'a>>,
    outside: FutureUses,
}
#[derive(Clone)]
struct Checker<'a> {
    program: &'a Program,
    context: Option<&'a crate::bounded::Context>,
    function: FunctionId,
    initializers: Rc<Initializers<'a>>,
    states: BTreeMap<Place, State>,
    loans: BTreeMap<LoanId, Loan>,
    handles: BTreeMap<Place, LoanId>,
    remaining: FutureUses,
    next_loan: usize,
    loop_scope: Option<LoopScope>,
    // One frame per structured loop; branches inherit all enclosing obligations.
    recurrent: Vec<BTreeSet<LoanId>>,
    targets: Vec<LoopTarget<'a>>,
    // Scoped ONLY to an actual return operand, not Transfer::Return (which also
    // labels non-terminal conditions). Nested argument evaluation inherits it.
    terminal_return: bool,
    // Operation-local continuity restriction, never a synthetic loan.
    replacement_target: Option<Place>,
    cleanup_custody: Option<crate::effects::custody::Custody>,
    outcomes: BTreeMap<Place, Outcome>,
    // Active must-consume obligations for live linear parameters and locals.
    // Every obligation must be discharged by an explicit whole-value move on
    // every reachable control-flow path before scope exit, return, or propagation.
    linear: BTreeMap<Place, LinearObligation>,
    // LIFO stack of armed liveness-scoped error compensation handlers pushed in
    // arming order. Consuming a linear place statically removes its entry here,
    // and every or return exit edge simulates active entries in reverse order.
    compensations: Vec<ArmedCompensation>,
    // Set of parameters and lexically visible local bindings currently in scope,
    // preventing armed compensations on outer bindings from escaping a nested
    // conditional or match arm while referencing block-local bindings.
    in_scope_places: BTreeSet<Place>,
    outcome_trail: Option<Rc<std::cell::RefCell<Vec<outcomes::Witness>>>>,
}

// Tracks a live must-consume obligation for a linear parameter or local place
// inside an ordinary function, recording its value type and introduction span
// for dual-span diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LinearObligation {
    ty: ValueType,
    origin: Span,
}

// Records an active on error compensation handler bound to a live linear place.
// Direct borrow expressions inside arguments do not create loans at arming time
// (L3); named reference handles in referenced_places keep their provenance live
// until target is statically de-armed on move (L4).
#[derive(Debug, Clone, PartialEq, Eq)]
struct ArmedCompensation {
    target: Place,
    function: FunctionId,
    arguments: Vec<TypedExpr>,
    referenced_places: BTreeSet<Place>,
    arming_loop_scope: Option<LoopScope>,
    span: Span,
}
impl<'a> Checker<'a> {
    fn new(program: &'a Program, function: &'a ValueFunction) -> Self {
        let mut checker = Self {
            program,
            context: None,
            function: function.id,
            initializers: Rc::new(Initializers::new(program, function)),
            states: BTreeMap::new(),
            loans: BTreeMap::new(),
            handles: BTreeMap::new(),
            remaining: future_uses(&function.body),
            next_loan: 0,
            loop_scope: None,
            recurrent: Vec::new(),
            targets: Vec::new(),
            terminal_return: false,
            replacement_target: None,
            cleanup_custody: None,
            outcomes: BTreeMap::new(),
            linear: BTreeMap::new(),
            compensations: Vec::new(),
            in_scope_places: BTreeSet::new(),
            outcome_trail: None,
        };
        if checker.initializers.invalid.is_some() {
            return checker;
        }
        let is_primitive_release = program.resources.operations.iter().any(|op| {
            op.function == function.id
                && matches!(op.kind, crate::hir::resources::OperationKind::Release(_))
        });
        for id in &function.parameters {
            if let ParameterType::Value(ty) = program.parameter(*id).ty {
                let place = Place::Parameter(*id);
                checker.in_scope_places.insert(place);
                checker.initialize_outcome(place, ty, program.parameter(*id).span);
                if !is_primitive_release {
                    checker.initialize_linear(place, ty, program.parameter(*id).span);
                }
                if ownership_kind(ty) == OwnershipKind::Move {
                    checker.states.insert(place, State::Available);
                }
                let kind = match ty {
                    ValueType::SharedRef(_) => Some(BorrowKind::Shared),
                    ValueType::MutableRef(_) => Some(BorrowKind::Mutable),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let loan = checker.add_loan(None, kind, program.parameter(*id).span);
                    checker.loans.get_mut(&loan).unwrap().origin =
                        LoanOrigin::ExternalParameter(*id);
                    checker.handles.insert(place, loan);
                }
            }
        }
        checker
    }
    fn body(&mut self, function: &ValueFunction) -> OwnershipResult {
        if let Some(span) = self.initializers.invalid {
            return Err(self.diagnostic(span, "invalid canonical local initializer index".into(),
                "each current-function LocalId must have exactly one canonical, exact-typed initializer in its statement tree", None));
        }
        let flow = self.statements_with(&function.body, function.id, &FutureUses::new())?;
        if function.return_type.is_some() {
            assert_eq!(flow, Flow::Return);
        } else {
            assert!(matches!(flow, Flow::Return | Flow::Fallthrough));
            if flow == Flow::Fallthrough {
                self.check_outcome_exit(|_| true, function.span)?;
                self.check_linear_exit(|_| true, function.span, "at function fallthrough")?;
            }
            self.complete_no_value(function.span)?;
            if flow == Flow::Fallthrough {
                if let Some(custody) = &mut self.cleanup_custody {
                    custody.retire(
                        |_| true,
                        function.span,
                        crate::effects::custody::Kind::Completion,
                    );
                }
            }
        }
        Ok(())
    }
    #[cfg(test)]
    fn statements(
        &mut self,
        statements: &[ValueStatement],
        function: FunctionId,
    ) -> OwnershipResult {
        let mut after = self.remaining.clone();
        subtract_uses(&mut after, &future_uses(statements));
        self.statements_with(statements, function, &after)
            .map(|_| ())
    }
    fn statements_with(
        &mut self,
        statements: &[ValueStatement],
        function: FunctionId,
        after: &FutureUses,
    ) -> OwnershipResult<Flow> {
        let call_before = self.clone();
        let continuing = self
            .targets
            .last()
            .map(|t| t.outside.clone())
            .unwrap_or_default();
        let mut suffix = after.clone();
        let mut summaries = Vec::with_capacity(statements.len());
        for statement in statements.iter().rev() {
            let before = statement_future(statement, &suffix, &continuing);
            summaries.push((before.clone(), suffix));
            suffix = before;
        }
        summaries.reverse();
        self.remaining = suffix;
        self.expire();
        for (statement, (before_uses, after_uses)) in statements.iter().zip(summaries) {
            self.remaining = before_uses;
            self.expire();
            match self.statement(statement, function, &after_uses) {
                Ok(Flow::Fallthrough) => {
                    self.remaining = after_uses;
                    self.expire();
                }
                Ok(flow) => return Ok(flow),
                Err(error) => {
                    // Return owns a narrower transaction: its static operand-only
                    // continuation and pre-operation expiry must NOT be undone.
                    // Enclosing compound operations still retain their own atomicity.
                    if !matches!(
                        statement,
                        ValueStatement::Return { .. } | ValueStatement::ReturnNoValue { .. }
                    ) {
                        *self = call_before;
                    }
                    return Err(error);
                }
            }
        }
        self.remaining = after.clone();
        self.expire();
        Ok(Flow::Fallthrough)
    }
    fn statement(
        &mut self,
        statement: &ValueStatement,
        function: FunctionId,
        after: &FutureUses,
    ) -> OwnershipResult<Flow> {
        match statement {
            ValueStatement::Match {
                scrutinee,
                arms,
                span,
            } => return self.match_result(scrutinee, arms, *span, function, after),
            ValueStatement::ReturnNoValue { span } => return self.bare_return(*span),
            ValueStatement::CallNoValue {
                function,
                arguments,
                span,
            } => {
                self.call_statement(*function, arguments, *span)?;
            }
            ValueStatement::OnError {
                target,
                function,
                arguments,
                span,
            } => {
                self.arm_on_error(*target, *function, arguments, *span)?;
            }
            ValueStatement::Continue { span } => return self.continue_edge(*span),
            ValueStatement::Break { span } => return self.break_edge(*span),
            ValueStatement::While {
                condition,
                body,
                span,
            } => {
                self.while_loop(condition, body, *span, function)?;
            }
            ValueStatement::If {
                condition,
                then_body,
                else_body,
                ..
            } => {
                return self.conditional(condition, then_body, else_body, function, after);
            }
            ValueStatement::Let {
                local,
                initializer,
                propagation,
                span,
            } => {
                let loan = if let Some(mode) = propagation {
                    self.propagating_local(*local, initializer, *mode)?;
                    None
                } else {
                    self.expression(initializer, Transfer::Local(*local))?
                };
                let place = Place::Local(*local);
                self.in_scope_places.insert(place);
                let local_ty = self.program.local(*local).ty;
                self.initialize_outcome(place, local_ty, initializer.span);
                let linear_origin = propagation.map_or(*span, |mode| mode.syntax.binding);
                self.initialize_linear(place, local_ty, linear_origin);
                if let ValueType::Result(ty) = self.program.local(*local).ty {
                    self.witness(initializer.span, outcomes::Action::Initialize(place, ty))?;
                }
                if let Some(custody) = &mut self.cleanup_custody {
                    custody.initialize(place, self.program.local(*local).ty);
                }
                if ownership_kind(self.program.local(*local).ty) == OwnershipKind::Move {
                    self.states.insert(place, State::Available);
                }
                if let Some(loan) = loan {
                    if matches!(initializer.kind, ExprKind::Borrow { .. }) {
                        self.loans.get_mut(&loan).expect("new borrow loan").origin =
                            LoanOrigin::LocalBinding(*local);
                    }
                    self.handles.insert(place, loan);
                }
            }
            ValueStatement::RecordDestructure {
                record,
                initializer,
                fields,
                ..
            } => {
                // Consume the whole record or linear record RHS using dedicated
                // record-destructuring provenance so use-after-move diagnostics
                // report the unpacked record type rather than the private
                // scrutinee carrier local, discharging its LinearObligation and
                // any armed on error handler before introducing unpacked fields.
                self.expression(initializer, Transfer::RecordDestructure(*record))?;
                for entry in fields {
                    let field_place = Place::Local(entry.local);
                    self.in_scope_places.insert(field_place);
                    let field_ty = self.program.local(entry.local).ty;
                    self.initialize_outcome(field_place, field_ty, entry.span);
                    self.initialize_linear(field_place, field_ty, entry.span);
                    if ownership_kind(field_ty) == OwnershipKind::Move {
                        self.states.insert(field_place, State::Available);
                    }
                }
            }
            ValueStatement::CopyReferenceFieldAssign {
                reference,
                record,
                field,
                value,
                reference_span,
                span,
                ..
            } => {
                self.copy_reference_field_assign(
                    *reference,
                    *record,
                    *field,
                    value,
                    *reference_span,
                    *span,
                )?;
            }
            ValueStatement::CopyFieldAssign {
                owner,
                record,
                field,
                value,
                owner_span,
                span,
                ..
            } => {
                self.copy_field_assign(*owner, *record, *field, value, *owner_span, *span)?;
            }
            ValueStatement::Assign { local, value, span } => {
                let place = Place::Local(*local);
                if ownership_kind(self.program.local(*local).ty) != OwnershipKind::Copy {
                    self.replace_owned(*local, value, *span)?;
                    return Ok(Flow::Fallthrough);
                }
                // The RHS sees the old value. Unlike write-through, direct
                // assignment does not hold a target loan during RHS evaluation.
                self.expression(value, Transfer::Local(*local))?;
                self.expire();
                self.available(place, *span)?;
                if let Some(loan) = self.conflict(place, Some(BorrowKind::Mutable)) {
                    return Err(self.diagnostic(*span, format!("cannot assign {} while it is borrowed", self.metadata(place).0), "direct assignment requires exclusive mutation access; any active shared or exclusive borrow conflicts with the write", Some(loan.span)));
                }
                // Copy replacement leaves the existing owner available and
                // creates neither a new identity nor loan provenance.
            }
            ValueStatement::DerefAssign {
                reference,
                value,
                span,
            } => {
                let loan = self.borrowed_access(*reference, *span, true)?;
                // A final target use must still protect the whole write statement,
                // including RHS dereferences and nested calls that trigger expiry.
                self.loans
                    .get_mut(&loan)
                    .expect("live write provenance")
                    .held += 1;
                self.expression(value, Transfer::WriteThrough(*reference))?;
                // RHS calls may transfer this move-only handle. That must not
                // leave an apparently valid write through a now-moved handle.
                self.available(*reference, *span)?;
                self.loans.get_mut(&loan).expect("write-held loan").held -= 1;
            }
            ValueStatement::Return { value, span } => {
                return self.return_edge(value, function, *span);
            }
        }
        self.expire();
        Ok(Flow::Fallthrough)
    }
    fn replace_owned(&mut self, local: LocalId, value: &TypedExpr, span: Span) -> OwnershipResult {
        let before = self.clone();
        let result = (|| {
            let place = Place::Local(local);
            let declaration = self.program.local(local);
            if !declaration.mutable
                || !matches!(declaration.ty, ValueType::Record(_))
                || value.ty != ExprType::from(declaration.ty)
            {
                return Err(self.provenance_error(span));
            }
            if let Some(&obligation) = self.linear.get(&place) {
                return Err(self.linear_overwrite_diagnostic(span, place, obligation));
            }
            self.available(place, span)?;
            if self.program.is_linear_type(declaration.ty) {
                return Err(self.linear_overwrite_diagnostic(
                    span,
                    place,
                    LinearObligation {
                        ty: declaration.ty,
                        origin: declaration.span,
                    },
                ));
            }
            if self
                .loop_scope
                .as_ref()
                .is_some_and(|scope| scope.header_places.contains(&place))
            {
                return Err(self.diagnostic(span, format!("cannot replace pre-existing non-Copy local {} in while loop", declaration.name), "only an iteration-local owner may be replaced; a later return, break or continue does not relax the current loop header boundary", None));
            }
            self.replacement_target = Some(place);
            self.expression(value, Transfer::Local(local))?;
            self.expire();
            self.available(place, span)?;
            if let Some(loan) = self.conflict(place, Some(BorrowKind::Mutable)) {
                return Err(self.diagnostic(span, format!("cannot replace {} while it is borrowed", declaration.name), "replacement displaces this whole owner and requires all shared and exclusive target loans to have ended", Some(loan.span)));
            }
            self.replacement_target = before.replacement_target;
            if let Some(custody) = &mut self.cleanup_custody {
                custody.retire(
                    |p| p == place,
                    span,
                    crate::effects::custody::Kind::Replacement,
                );
                custody.initialize(place, declaration.ty);
            }
            Ok(())
        })();
        if result.is_err() {
            *self = before;
        }
        result
    }
    // Snapshot the prepared operation entry, not the broader statement-list entry.
    // No target reservation: all lawful RHS effects commit only on success.
    fn copy_field_assign(
        &mut self,
        owner: LocalId,
        record: RecordId,
        field: FieldId,
        value: &TypedExpr,
        owner_span: Span,
        span: Span,
    ) -> OwnershipResult {
        let before = self.clone();
        let result = (|| {
            self.expression(value, Transfer::Local(owner))?;
            self.expire();
            let place = Place::Local(owner);
            self.available(place, owner_span)?;
            if let Some(loan) = self.conflict(place, Some(BorrowKind::Mutable)) {
                // Destination IDs were validated at HIR publication; they are
                // diagnostic metadata only. Conflict checking remains whole-root.
                let root = self.metadata(place).0;
                let record = self.program.record(record);
                let field = self.program.field(field);
                let range = self
                    .program
                    .range(field.range_type().expect("Copy-field is range"));
                let kind = match loan.kind {
                    BorrowKind::Shared => "shared",
                    BorrowKind::Mutable => "exclusive",
                };
                return Err(self.diagnostic(
                    span,
                    format!("cannot assign {root}.{} while it is borrowed", field.name),
                    &format!("field {}.{} has declared named-range type {}; writing {root}.{} requires whole-record mutable access, but an active {kind} whole-record loan conflicts", record.name, field.name, range.name, field.name),
                    Some(loan.span),
                ));
            }
            Ok(())
        })();
        if result.is_err() {
            *self = before;
        }
        result
    }
    /// Read-only authorization; never accounts a use, expires, or reconstructs authority.
    fn exclusive_record_handle(
        &self,
        reference: Place,
        record: RecordId,
        span: Span,
    ) -> OwnershipResult<LoanId> {
        self.loop_handle(reference, span)?;
        if self.checked_type(reference) != Some(ValueType::MutableRef(ReferentType::Record(record)))
            || self
                .program
                .records()
                .get(record.0)
                .filter(|r| r.id == record)
                .is_none()
        {
            return Err(self.provenance_error(span));
        }
        self.available(reference, span)?;
        self.live_handle(reference, span)
    }
    /// The captured ID is operation-local continuity evidence, not an identity map.
    fn validate_reference_write_completion(
        &self,
        reference: Place,
        record: RecordId,
        original: LoanId,
        span: Span,
    ) -> OwnershipResult {
        if self.exclusive_record_handle(reference, record, span)? != original
            || !self.loans.get(&original).is_some_and(|loan| loan.held > 0)
        {
            return Err(self.provenance_error(span));
        }
        Ok(())
    }
    /// BED-025: snapshot after caller liveness/expiry, before target accounting.
    /// Retain existing authority continuously; successful RHS effects stay committed.
    fn copy_reference_field_assign(
        &mut self,
        reference: Place,
        record: RecordId,
        field: FieldId,
        value: &TypedExpr,
        reference_span: Span,
        span: Span,
    ) -> OwnershipResult {
        let before = self.clone();
        let result = (|| {
            let id = self.exclusive_record_handle(reference, record, reference_span)?;
            let declaration = self
                .program
                .fields()
                .get(field.0)
                .filter(|f| f.id == field && f.record == record)
                .filter(|_| self.program.record(record).fields.contains(&field))
                .ok_or_else(|| self.provenance_error(span))?;
            let range = declaration
                .range_type()
                .ok_or_else(|| self.provenance_error(span))?;
            if value.ty != ExprType::Range(range)
                || self
                    .program
                    .ranges()
                    .get(range.0)
                    .filter(|r| r.id == range && r.min <= r.max)
                    .is_none()
            {
                return Err(self.provenance_error(span));
            }
            let remaining = self
                .remaining
                .get_mut(&reference)
                .ok_or_else(|| before.provenance_error(reference_span))?;
            *remaining = remaining
                .checked_sub(1)
                .ok_or_else(|| before.provenance_error(reference_span))?;
            // No expiry between the target's final finite use and this retention.
            let loan = self.loans.get_mut(&id).expect("validated live target loan");
            loan.held = loan
                .held
                .checked_add(1)
                .ok_or_else(|| before.provenance_error(reference_span))?;
            self.expression(value, Transfer::WriteThrough(reference))?;
            // Availability is independent of a held loan. No additional finite use.
            self.validate_reference_write_completion(reference, record, id, reference_span)?;
            // Only now is the distinct Copy-field write authorized. No runtime
            // field state, target transfer, allocation or provenance is created.
            self.loans
                .get_mut(&id)
                .expect("revalidated retained target loan")
                .held -= 1;
            self.expire();
            Ok(())
        })();
        if result.is_err() {
            *self = before;
        }
        result
    }
    fn loop_reference_error(&self, span: Span) -> Box<Diagnostic> {
        self.diagnostic(span, "reference activity is unsupported in while conditions".into(), "recurring condition reference activity requires future cyclic loan/lifetime analysis; reference access is permitted only in the body", None)
    }
    fn complete_no_value(&self, span: Span) -> OwnershipResult {
        if self.loans.values().any(|loan| loan.held != 0) {
            return Err(self.diagnostic(span, "no-value function completion requires balanced operation holds".into(), "receiving calls and borrowed writes must complete their holds; completion never clears holds or repairs ownership", None));
        }
        Ok(())
    }
    fn bare_return(&mut self, span: Span) -> OwnershipResult<Flow> {
        self.remaining.clear();
        self.expire();
        let before = self.clone(); // Empty summary/expiry precede this snapshot.
                                   // No operand, no terminal-expression permission, no local normalization.
        let completed = self
            .check_outcome_exit(|_| true, span)
            .and_then(|_| self.check_linear_exit(|_| true, span, "at early return"))
            .and_then(|_| self.complete_no_value(span));
        match completed {
            Ok(()) => {
                if let Some(custody) = &mut self.cleanup_custody {
                    custody.retire(|_| true, span, crate::effects::custody::Kind::BareReturn);
                }
                Ok(Flow::Return)
            }
            Err(error) => {
                *self = before;
                Err(error)
            }
        }
    }
    fn call_statement(
        &mut self,
        function: FunctionId,
        arguments: &[TypedExpr],
        span: Span,
    ) -> OwnershipResult {
        let before = self.clone(); // Caller prepared finite liveness and expiry.
        self.terminal_return = false;
        let result = (|| {
            self.call_arguments(function, arguments)?;
            // Unlike nested expression calls, the entire statement must balance.
            self.complete_no_value(span)
        })();
        match result {
            Ok(()) => {
                self.terminal_return = before.terminal_return;
                Ok(())
            }
            Err(error) => {
                *self = before;
                Err(error)
            }
        }
    }
    fn call_arguments(&mut self, function: FunctionId, arguments: &[TypedExpr]) -> OwnershipResult {
        let program = self.program;
        let callee = program
            .function(function)
            .as_ordinary()
            .expect("typed ordinary calls");
        self.held_arguments(arguments, |index| {
            Transfer::Argument(callee.parameters[index])
        })
    }
    fn held_arguments(
        &mut self,
        arguments: &[TypedExpr],
        destination: impl Fn(usize) -> Transfer,
    ) -> OwnershipResult {
        let mut held = Vec::new();
        for (index, argument) in arguments.iter().enumerate() {
            if let Some(loan) = self.expression(argument, destination(index))? {
                self.loans
                    .get_mut(&loan)
                    .expect("live reference provenance")
                    .held += 1;
                held.push(loan);
            }
            self.expire();
        }
        // Nested calls release only their own holds, never the receiving call's.
        for id in held {
            self.loans.get_mut(&id).expect("call-held loan").held -= 1;
        }
        self.expire();
        Ok(())
    }
    fn return_edge(
        &mut self,
        value: &TypedExpr,
        function: FunctionId,
        span: Span,
    ) -> OwnershipResult<Flow> {
        // Exact typing already happened. This finite context is static input,
        // not an operand side effect: install/expire BEFORE taking the snapshot.
        let mut uses = FutureUses::new();
        count_expression(value, &mut uses);
        self.remaining = uses;
        self.expire();
        let before = self.clone();
        self.terminal_return = true;
        let result = (|| {
            self.expression(value, Transfer::Return(function))?;
            self.check_outcome_exit(|_| true, span)?;
            self.check_linear_exit(|_| true, span, "at return")?;
            // Fallible final validation belongs in the same transaction. Never
            // discharge recurrence, reset provenance/allocator or clear holds.
            if self.loans.values().any(|loan| loan.held != 0) {
                return Err(self.diagnostic(span,
                    "return cannot complete with active reference operation holds".into(),
                    "receiving calls and borrowed writes must complete their holds before return; terminal permission does not bypass loan protection", None));
            }
            Ok(Flow::Return)
        })();
        match result {
            Ok(flow) => {
                self.terminal_return = before.terminal_return;
                if let Some(custody) = &mut self.cleanup_custody {
                    custody.retire(|_| true, span, crate::effects::custody::Kind::Return);
                }
                Ok(flow) // No local successor normalization or ownership-state join.
            }
            Err(error) => {
                *self = before;
                Err(error)
            }
        }
    }
    fn loop_handle(&self, _reference: Place, span: Span) -> OwnershipResult {
        if self
            .loop_scope
            .as_ref()
            .is_some_and(|scope| scope.condition)
        {
            return Err(self.loop_reference_error(span));
        }
        Ok(())
    }
    fn loop_type(&self, ty: ExprType, span: Span) -> OwnershipResult {
        if self
            .loop_scope
            .as_ref()
            .is_some_and(|scope| scope.condition)
        {
            match ty {
                ExprType::SharedRef(_) | ExprType::MutableRef(_) => return Err(self.loop_reference_error(span)),
                ExprType::Record(_) | ExprType::Resource(_) | ExprType::Result(_) => return Err(self.diagnostic(span, "non-Copy ownership activity is unsupported in while conditions".into(), "recurring condition ownership requires future generalized cyclic ownership analysis; only the loop body permits iteration-local Move values", None)),
                _ => {}
            }
        }
        Ok(())
    }
    fn same_loop_state(&self, header: &Self) -> bool {
        // Compare availability here, not diagnostic move sites. Semantic origin
        // spans and exclusive-transfer payloads are checked by live_handle before
        // edge cleanup; display names and finite FutureUses are not loop state.
        let availability = |state: &State| std::mem::discriminant(state);
        self.function == header.function
            && self.outcomes == header.outcomes
            && self.linear == header.linear
            && self.compensations == header.compensations
            && self
                .states
                .iter()
                .map(|(p, s)| (p, availability(s)))
                .eq(header.states.iter().map(|(p, s)| (p, availability(s))))
            && self.handles == header.handles
            && self
                .loans
                .iter()
                .map(|(id, l)| (id, l.owner, l.origin, l.kind, l.held))
                .eq(header
                    .loans
                    .iter()
                    .map(|(id, l)| (id, l.owner, l.origin, l.kind, l.held)))
            && self.next_loan == header.next_loan
            && self.recurrent == header.recurrent
    }
    fn while_loop(
        &mut self,
        condition: &TypedExpr,
        body: &[ValueStatement],
        span: Span,
        function: FunctionId,
    ) -> OwnershipResult {
        self.assert_no_holds();
        let mut outside = self.remaining.clone();
        let mut loop_uses = future_uses(body);
        count_expression(condition, &mut loop_uses);
        subtract_uses(&mut outside, &loop_uses);
        // Establish obligations before any expiry or body operation. No missing
        // provenance may be reconstructed, even on a path skipping its body use.
        let mut iteration = self.clone();
        let mut obligations = BTreeSet::new();
        for place in reference_uses(body) {
            if let Some(id) = iteration.handles.get(&place) {
                if !iteration.loans.contains_key(id) {
                    return Err(self.diagnostic(span, "required loop-carried loan is no longer active".into(), "a carried reference must retain its original continuously active provenance; expired loans cannot be reconstructed", None));
                }
                iteration.available(place, span)?;
                iteration.live_handle(place, span)?;
                obligations.insert(*id);
            }
        }
        iteration.recurrent.push(obligations);
        iteration.expire();
        let header = Rc::new(iteration.clone());
        iteration.loop_scope = Some(LoopScope::new(&header, true));
        iteration.expression(condition, Transfer::Return(function))?;
        iteration.expire();
        iteration
            .loop_scope
            .as_mut()
            .expect("current loop")
            .condition = false;
        // Capture the normalized canonical false exit BEFORE inspecting any
        // candidate. A break can validate against it but can never define it.
        let false_exit = Rc::new(iteration.false_exit(&outside, self.loop_scope.clone()));
        iteration.targets.push(LoopTarget {
            header: header.clone(),
            exit: false_exit.clone(),
            outside: outside.clone(),
        });
        if iteration.statements_with(body, function, &outside)? == Flow::Fallthrough {
            iteration.validate_loop_backedge_with(&header, span, "at while loop body end")?;
            if let Some(custody) = &mut iteration.cleanup_custody {
                custody.retire(
                    |p| !header.states.contains_key(&p),
                    span,
                    crate::effects::custody::Kind::Iteration,
                );
            }
        }
        // Every terminal edge was independently checked. No arbitrary exit join:
        // the independently checked false state is the one canonical successor.
        let mut exit = (*false_exit).clone();
        if let (Some(exit_custody), Some(iteration_custody)) =
            (&mut exit.cleanup_custody, &iteration.cleanup_custody)
        {
            exit_custody.merge_sites(iteration_custody);
        }
        *self = exit;
        Ok(())
    }
    fn false_exit(&self, outside: &FutureUses, enclosing_scope: Option<LoopScope>) -> Self {
        let mut exit = self.clone();
        // Install finite outside uses before any post-discharge expiry.
        exit.remaining = outside.clone();
        exit.recurrent.pop().expect("current loop obligation frame");
        exit.loop_scope = enclosing_scope;
        exit.expire();
        exit
    }
    fn break_edge(&mut self, span: Span) -> OwnershipResult<Flow> {
        let before = self.clone();
        let target = self
            .targets
            .last()
            .expect("resolved break inside while")
            .clone();
        let result = (|| {
            self.break_integrity(&target, span)?;
            self.project_break_exit(&target, span)?;
            if !self.same_loop_state(&target.exit) {
                return Err(self.diagnostic(span, "break exit does not match canonical loop-exit ownership and loan state".into(), "break may clean target-iteration locals and end only its own recurrence; carried availability and surviving provenance cannot be repaired or replaced", None));
            }
            if let Some(custody) = &mut self.cleanup_custody {
                custody.retire(
                    |p| !target.header.states.contains_key(&p),
                    span,
                    crate::effects::custody::Kind::Break,
                );
            }
            Ok(Flow::Break)
        })();
        if result.is_err() {
            *self = before;
        }
        result
    }
    fn break_integrity(&self, target: &LoopTarget<'a>, span: Span) -> OwnershipResult {
        let header = &target.header;
        // Frame evidence would disappear at pop; validate its exact position and
        // membership (including an empty target frame) and every enclosing frame.
        if self.function != header.function
            || self.recurrent != header.recurrent
            || self.recurrent.is_empty()
        {
            return Err(self.diagnostic(span, "break exit recurrent-obligation integrity check failed".into(), "the exact target frame and every enclosing obligation must remain unchanged until break normalization", None));
        }
        let enclosing_targets_match = self.targets.len() == header.targets.len() + 1
            && self.targets.iter().zip(&header.targets).all(|(a, b)| {
                Rc::ptr_eq(&a.header, &b.header)
                    && Rc::ptr_eq(&a.exit, &b.exit)
                    && a.outside == b.outside
            });
        if !enclosing_targets_match
            || self.loop_scope != Some(LoopScope::new(header, false))
            || target.outside != target.exit.remaining
        {
            return Err(self.diagnostic(span, "break exit target-scope integrity check failed".into(), "break must retain its saved innermost target and canonical outside continuation without changing enclosing loop context", None));
        }
        if self.loans.values().any(|loan| loan.held != 0) {
            return Err(self.diagnostic(span, "break exit has unbalanced operation holds".into(), "call and write holds must complete before loop exit; normalization never clears holds to manufacture equality", None));
        }
        // Carried provenance must be continuously valid BEFORE recurrence-only
        // loans can expire. This is not whole-state header equality: fresh locals,
        // their availability, handles and loans may still exist before cleanup.
        for (place, id) in &header.handles {
            if self.handles.get(place) != Some(id) {
                return Err(self.diagnostic(span, "break exit changed carried reference provenance".into(), "a carried handle cannot be removed, refreshed or replaced, even if exit expiry would hide the change", None));
            }
        }
        for (id, original) in &header.loans {
            if !self.loans.get(id).is_some_and(|loan| {
                loan.owner == original.owner
                    && loan.origin == original.origin
                    && loan.kind == original.kind
            }) {
                return Err(self.diagnostic(span, "break exit carried-loan integrity check failed".into(), "original carried loan identity, owner, kind and active status must remain continuously valid before target-frame discharge", None));
            }
        }
        if self
            .loans
            .keys()
            .any(|id| id.0 < header.next_loan && !header.loans.contains_key(id))
        {
            return Err(self.diagnostic(
                span,
                "break exit contains resurrected carried provenance".into(),
                "expired loans may not be recreated and then erased by exit normalization",
                None,
            ));
        }
        if self.next_loan < header.next_loan {
            return Err(self.diagnostic(
                span,
                "while loop does not preserve loan allocation state".into(),
                "loan allocation must remain monotonic before break discharge",
                None,
            ));
        }
        self.validate_incoming_lineage(header, span)?;
        Ok(())
    }
    fn project_break_exit(&mut self, target: &LoopTarget<'a>, span: Span) -> OwnershipResult {
        // Restricted, non-repairing projection of THIS candidate, never a copy of
        // the canonical exit. The integrity gate must precede these reductions.
        self.check_outcome_exit(|p| !target.header.states.contains_key(&p), span)?;
        self.check_linear_exit(
            |p| !target.header.states.contains_key(&p),
            span,
            "at loop break",
        )?;
        self.remaining = target.outside.clone();
        self.scope_loop_locals(&target.header);
        self.recurrent.pop().expect("validated exact target frame");
        self.targets.pop().expect("validated innermost target");
        self.loop_scope = target.header.loop_scope.clone();
        self.expire();
        self.normalize_loop_allocator(&target.header, span, "break exit")
    }
    fn continue_edge(&mut self, span: Span) -> OwnershipResult<Flow> {
        let before = self.clone();
        let target = self
            .targets
            .last()
            .expect("resolved continue inside while")
            .clone();
        // Cleanup and comparison precede (and never perform) frame discharge.
        match self.validate_loop_backedge_with(&target.header, span, "at loop continue") {
            Ok(()) => {
                if let Some(custody) = &mut self.cleanup_custody {
                    custody.retire(
                        |p| !target.header.states.contains_key(&p),
                        span,
                        crate::effects::custody::Kind::Continue,
                    );
                }
                Ok(Flow::Continue)
            }
            Err(mut error) => {
                error.message = format!("continue backedge rejected: {}", error.message);
                *self = before;
                Err(error)
            }
        }
    }
    #[cfg(test)]
    fn validate_loop_backedge(&mut self, header: &Self, span: Span) -> OwnershipResult {
        self.validate_loop_backedge_with(header, span, "at while loop body end")
    }
    fn validate_loop_backedge_with(
        &mut self,
        header: &Self,
        span: Span,
        linear_exit_context: &str,
    ) -> OwnershipResult {
        if header.handles.keys().any(|place| {
            self.handles
                .get(place)
                .is_some_and(|id| id.0 >= header.next_loan)
        }) {
            return Err(self.diagnostic(
                span,
                "iteration-created reference state survives while backedge".into(),
                "carried handles cannot be refreshed before allocator normalization",
                None,
            ));
        }
        self.validate_incoming_lineage(header, span)?;
        self.finish_loop_provenance_with(header, span, linear_exit_context)?;
        self.assert_no_holds();
        // This check precedes discharge of the current recurrent frame.
        if !self.same_loop_state(header) {
            return Err(self.diagnostic(span, "while loop does not preserve ownership and loan state".into(), "every accepted backedge must preserve carried availability and exact continuously active loan identity/owner/kind; general cyclic ownership/lifetime analysis remains future work", None));
        }
        Ok(())
    }
    #[cfg(test)]
    fn finish_loop_provenance(&mut self, header: &Self, span: Span) -> OwnershipResult {
        self.finish_loop_provenance_with(header, span, "at while loop body end")
    }
    fn finish_loop_provenance_with(
        &mut self,
        header: &Self,
        span: Span,
        linear_exit_context: &str,
    ) -> OwnershipResult {
        self.check_outcome_exit(|p| !header.states.contains_key(&p), span)?;
        self.check_linear_exit(
            |p| !header.states.contains_key(&p),
            span,
            linear_exit_context,
        )?;
        self.scope_loop_locals(header);
        self.expire();
        self.normalize_loop_allocator(header, span, "while backedge")
    }
    fn normalize_loop_allocator(
        &mut self,
        header: &Self,
        span: Span,
        edge: &str,
    ) -> OwnershipResult {
        // Never roll the allocator back until every new loan and every surviving
        // handle referring to newly allocated provenance is proven absent.
        if self.loans.keys().any(|id| !header.loans.contains_key(id))
            || self.handles.values().any(|id| id.0 >= header.next_loan)
        {
            return Err(self.diagnostic(span, format!("iteration-created reference state survives {edge}"), "all newly created provenance must be discharged before allocator normalization; allocator reuse cannot hide surviving handles or loans", None));
        }
        if self.next_loan < header.next_loan {
            return Err(self.diagnostic(span, "while loop does not preserve loan allocation state".into(), "loan allocation must remain monotonic during an iteration; normalization is permitted only after proving newly allocated provenance absent", None));
        }
        self.next_loan = header.next_loan;
        Ok(())
    }
    fn scope_loop_locals(&mut self, header: &Self) {
        // Static body-local IDs may evolve within this iteration, but do not
        // become header state. Any block-local linear bindings have already
        // been verified discharged before this lexical projection runs.
        self.states
            .retain(|place, _| header.states.contains_key(place));
        self.handles
            .retain(|place, _| header.handles.contains_key(place));
        self.linear
            .retain(|place, _| header.states.contains_key(place));
        self.in_scope_places
            .retain(|place| header.in_scope_places.contains(place));
        self.compensations
            .retain(|comp| header.in_scope_places.contains(&comp.target));
    }
    fn conditional(
        &mut self,
        condition: &TypedExpr,
        then_body: &[ValueStatement],
        else_body: &[ValueStatement],
        function: FunctionId,
        after: &FutureUses,
    ) -> OwnershipResult<Flow> {
        self.expression(condition, Transfer::Return(function))?;
        self.expire();
        self.assert_no_holds();
        let mut yes = self.clone();
        let mut no = self.clone();
        let yes_flow = yes.statements_with(then_body, function, after)?;
        let no_flow = no.statements_with(else_body, function, after)?;
        self.finish_branches(
            yes,
            no,
            yes_flow,
            no_flow,
            then_body,
            else_body,
            after,
            condition.span,
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn finish_branches(
        &mut self,
        mut yes: Self,
        mut no: Self,
        yes_flow: Flow,
        no_flow: Flow,
        then_body: &[ValueStatement],
        else_body: &[ValueStatement],
        after: &FutureUses,
        span: Span,
    ) -> OwnershipResult<Flow> {
        for (branch, flow, body) in [
            (&mut yes, yes_flow, then_body),
            (&mut no, no_flow, else_body),
        ] {
            if flow == Flow::Fallthrough {
                let branch_end = body.last().map(statement_span).unwrap_or(span);
                branch.check_outcome_exit(|p| !self.states.contains_key(&p), branch_end)?;
                branch.check_linear_exit(
                    |p| !self.states.contains_key(&p),
                    branch_end,
                    "at block exit",
                )?;
                branch.check_compensation_block_exit(&self.in_scope_places, branch_end)?;
                if let Some(custody) = &mut branch.cleanup_custody {
                    let origin = body.last().map(statement_span).unwrap_or(span);
                    custody.retire(
                        |p| !self.states.contains_key(&p),
                        origin,
                        crate::effects::custody::Kind::Fallthrough,
                    );
                }
            }
        }
        let mut merged_custody = self.cleanup_custody.clone();
        if let (Some(merged), Some(a), Some(b)) = (
            &mut merged_custody,
            &yes.cleanup_custody,
            &no.cleanup_custody,
        ) {
            merged.branches(
                a,
                b,
                yes_flow == Flow::Fallthrough,
                no_flow == Flow::Fallthrough,
            );
        }
        match (yes_flow, no_flow) {
            (a, b) if a != Flow::Fallthrough && b != Flow::Fallthrough => {
                self.cleanup_custody = merged_custody;
                return Ok(if a == b { a } else { Flow::NoFallthrough });
            }
            (Flow::Fallthrough, Flow::Fallthrough) => {
                let then_end = then_body.last().map(statement_span).unwrap_or(span);
                let else_end = else_body.last().map(statement_span).unwrap_or(span);
                self.join_branches(yes, no, then_end, else_end, after.clone(), span)?;
            }
            _ => {
                let mut survivor = if yes_flow == Flow::Fallthrough {
                    yes
                } else {
                    no
                };
                survivor.assert_no_holds();
                survivor.scope_loop_locals(self);
                survivor.expire();
                *self = survivor;
            }
        }
        self.cleanup_custody = merged_custody;
        Ok(Flow::Fallthrough)
    }
    fn split(&self, then_uses: &FutureUses, else_uses: &FutureUses) -> (Self, Self, FutureUses) {
        let mut continuation = self.remaining.clone();
        subtract_uses(&mut continuation, then_uses);
        subtract_uses(&mut continuation, else_uses);
        self.assert_no_holds();
        let mut then_state = self.clone();
        let mut else_state = self.clone();
        then_state.remaining = with_branch_uses(&continuation, then_uses);
        else_state.remaining = with_branch_uses(&continuation, else_uses);
        then_state.expire();
        else_state.expire();
        (then_state, else_state, continuation)
    }
    #[cfg(test)]
    fn join(
        &mut self,
        then_state: Self,
        else_state: Self,
        continuation: FutureUses,
        span: Span,
    ) -> OwnershipResult {
        self.join_branches(then_state, else_state, span, span, continuation, span)
    }
    fn join_branches(
        &mut self,
        then_state: Self,
        else_state: Self,
        then_span: Span,
        else_span: Span,
        continuation: FutureUses,
        span: Span,
    ) -> OwnershipResult {
        // Both falling-through arms must agree on every pre-existing linear
        // obligation: if one arm consumes a linear value and its sibling arm
        // leaves it unconsumed, reject immediately at the unconsumed arm.
        for (&place, &obligation) in &self.linear {
            let in_then = then_state.linear.contains_key(&place);
            let in_else = else_state.linear.contains_key(&place);
            if in_then != in_else {
                let (unconsumed_span, consumed_state) = if in_then {
                    (then_span, &else_state)
                } else {
                    (else_span, &then_state)
                };
                let sibling_move = match consumed_state.states.get(&place) {
                    Some(
                        State::Moved { span: moved, .. } | State::ConditionalMove { span: moved },
                    ) => Some(*moved),
                    _ => None,
                };
                return Err(self.linear_branch_divergence_diagnostic(
                    unconsumed_span,
                    place,
                    obligation,
                    sibling_move,
                ));
            }
        }
        self.linear
            .retain(|place, _| then_state.linear.contains_key(place));
        // All falling-through arms must leave identical active compensation stacks
        // so downstream or return sites lower statically with zero runtime drop flags.
        if then_state.compensations != else_state.compensations {
            return Err(self.compensation_branch_divergence_diagnostic(
                &then_state.compensations,
                &else_state.compensations,
                then_span,
                else_span,
                span,
            ));
        }
        self.compensations = then_state.compensations.clone();
        // Merge unresolved Result outcomes commutatively across both incoming
        // branches: if only one branch retains the outcome, mark divergence at
        // the join span; if both branches retain it, preserve any pre-existing
        // conditional divergence symmetrically regardless of branch order.
        let outcome_places: BTreeSet<Place> = then_state
            .outcomes
            .keys()
            .chain(else_state.outcomes.keys())
            .copied()
            .filter(|p| self.states.contains_key(p))
            .collect();
        let mut merged_outcomes = BTreeMap::new();
        for place in outcome_places {
            let merged = match (
                then_state.outcomes.get(&place),
                else_state.outcomes.get(&place),
            ) {
                (Some(only), None) | (None, Some(only)) => Outcome {
                    conditional: Some(span),
                    ..*only
                },
                (Some(then_fact), Some(else_fact)) => Outcome {
                    conditional: match (then_fact.conditional, else_fact.conditional) {
                        (None, None) => None,
                        (Some(c), None) | (None, Some(c)) => Some(c),
                        (Some(a), Some(b)) if a == b => Some(a),
                        (Some(_), Some(_)) => Some(span),
                    },
                    ..*then_fact
                },
                (None, None) => unreachable!("collected from branch outcome keys"),
            };
            merged_outcomes.insert(place, merged);
        }
        self.outcomes = merged_outcomes;
        then_state.validate_incoming_lineage(self, span)?;
        else_state.validate_incoming_lineage(self, span)?;
        then_state.assert_no_holds();
        else_state.assert_no_holds();
        if let (Some(merged), Some(a), Some(b)) = (
            &mut self.cleanup_custody,
            &then_state.cleanup_custody,
            &else_state.cleanup_custody,
        ) {
            merged.branches(a, b, true, true);
        }
        // Branch-created loans are scoped away, never merged. An incoming
        // loan's canonical origin/authority must not change on either survivor.
        for (id, original) in &self.loans {
            for incoming in [&then_state, &else_state] {
                if incoming.loans.get(id).is_some_and(|loan| {
                    loan.owner != original.owner
                        || loan.origin != original.origin
                        || loan.kind != original.kind
                }) {
                    return Err(self.provenance_error(span));
                }
            }
        }
        for (place, state) in &mut self.states {
            if *state == State::Available {
                let moved = [then_state.states.get(place), else_state.states.get(place)]
                    .into_iter()
                    .flatten()
                    .find_map(|state| match state {
                        State::Moved { span, .. } | State::ConditionalMove { span } => Some(*span),
                        State::Available => None,
                    });
                if let Some(span) = moved {
                    *state = State::ConditionalMove { span };
                }
            }
        }
        // Only provenance present before the split may survive. Sibling-created
        // loan IDs can overlap privately, but are never merged or allowed to
        // escape through branch-local handles. Activity is a union, not an
        // intersection: a loan required on any incoming path protects the join.
        self.loans
            .retain(|id, _| then_state.loans.contains_key(id) || else_state.loans.contains_key(id));
        self.remaining = continuation;
        self.next_loan = then_state.next_loan.max(else_state.next_loan);
        self.assert_no_holds();
        self.expire();
        Ok(())
    }
    fn assert_no_holds(&self) {
        assert!(
            self.loans.values().all(|loan| loan.held == 0),
            "operation holds cannot escape a statement or branch"
        );
    }
    fn expression(
        &mut self,
        expression: &TypedExpr,
        transfer: Transfer,
    ) -> OwnershipResult<Option<LoanId>> {
        let before = self.clone();
        match self.expression_inner(expression, transfer) {
            Ok(loan) => Ok(loan),
            Err(error) => {
                *self = before;
                Err(error)
            }
        }
    }
    fn expression_inner(
        &mut self,
        expression: &TypedExpr,
        transfer: Transfer,
    ) -> OwnershipResult<Option<LoanId>> {
        if self.loop_scope.as_ref().is_some_and(|s| s.condition)
            && matches!(
                expression.kind,
                ExprKind::RecordConstruct { .. } | ExprKind::ResultConstruct { .. }
            )
        {
            return Err(self.diagnostic(expression.span, "record construction is unsupported in recurring while conditions".into(), "construction produces a non-Copy record; use construction only outside the recurring condition", None));
        }
        if self.loop_scope.as_ref().is_some_and(|s| s.condition) {
            let cond_place = match &expression.kind {
                ExprKind::Parameter(id) => Some(Place::Parameter(*id)),
                ExprKind::Local(id) => Some(Place::Local(*id)),
                _ => None,
            };
            if let Some(place) = cond_place {
                if let Some(&obligation) = self.linear.get(&place) {
                    return Err(self.linear_loop_consume_diagnostic(
                        expression.span,
                        place,
                        obligation,
                        true,
                    ));
                }
            }
        }
        if self.loop_scope.is_some() {
            self.loop_type(expression.ty, expression.span)?;
        }
        match &expression.kind {
            ExprKind::ResultConstruct {
                result,
                tag,
                payload,
                ..
            } => {
                self.witness(
                    expression.span,
                    outcomes::Action::Construct {
                        result: *result,
                        tag: *tag,
                        payload: payload.span,
                    },
                )?;
                self.expression(payload, Transfer::ResultPayload(*result, *tag))?;
                Ok(None)
            }
            ExprKind::RecordConstruct { fields, .. } => {
                for entry in fields {
                    self.expression(&entry.value, transfer)?;
                }
                Ok(None) // Fresh record; no loan, harness binding or anonymous local.
            }
            ExprKind::CopyReferenceFieldRead {
                reference, record, ..
            } => {
                self.reference_field_read(*reference, *record, expression.span)?;
                Ok(None) // Copied range, never a reference-related receiving hold.
            }
            ExprKind::CopyFieldRead { owner, .. } => {
                self.copy_field_read(*owner, expression.span)?;
                Ok(None)
            }
            ExprKind::IfValue {
                condition,
                then_value,
                else_value,
            } => {
                self.expression(condition, transfer)?;
                self.expire();
                let mut then_uses = FutureUses::new();
                let mut else_uses = FutureUses::new();
                count_expression(then_value, &mut then_uses);
                count_expression(else_value, &mut else_uses);
                let (mut then_state, mut else_state, continuation) =
                    self.split(&then_uses, &else_uses);
                // Every leaf transfers into the same source local. Reference
                // results have already been rejected by typing.
                assert!(then_state.expression(then_value, transfer)?.is_none());
                then_state.expire();
                assert!(else_state.expression(else_value, transfer)?.is_none());
                else_state.expire();
                self.join_branches(
                    then_state,
                    else_state,
                    then_value.span,
                    else_value.span,
                    continuation,
                    expression.span,
                )?;
                Ok(None)
            }
            ExprKind::Parameter(id) => {
                self.consume(Place::Parameter(*id), expression.span, transfer)
            }
            ExprKind::Local(id) => self.consume(Place::Local(*id), expression.span, transfer),
            ExprKind::Deref { reference } => {
                self.borrowed_access(*reference, expression.span, false)?;
                self.expire();
                // The result is a Copy referent, not a reference argument/handle.
                Ok(None)
            }
            ExprKind::Borrow { kind, place } => {
                self.borrow(*place, *kind, expression.span).map(Some)
            }
            ExprKind::Call {
                function,
                arguments,
            } => {
                self.call_arguments(*function, arguments)?;
                // Reference returns are forbidden: call results are fresh owned values.
                Ok(None)
            }
            ExprKind::TrustedCall {
                operation,
                arguments,
            } => {
                self.held_arguments(arguments, |index| {
                    Transfer::TrustedArgument(*operation, index)
                })?;
                if self
                    .program
                    .trusted
                    .as_ref()
                    .and_then(|c| c.operation(*operation))
                    .is_some_and(|op| op.class == crate::trusted::OperationClass::Completion)
                {
                    if let Some(custody) = &mut self.cleanup_custody {
                        custody.completion(*operation, expression.span);
                    }
                }
                Ok(None)
            }
            ExprKind::Unary { operand, .. } => {
                self.expression(operand, transfer)?;
                Ok(None)
            }
            ExprKind::Binary { op, left, right } => {
                self.expression(left, transfer)?;
                let skip_outcomes = self.outcomes.clone();
                let skip_linear = self.linear.clone();
                let skip = self.cleanup_custody.clone();
                self.expression(right, transfer)?;
                if matches!(op, crate::hir::BinaryOp::And | crate::hir::BinaryOp::Or) {
                    if let Some((&place, &obligation)) = skip_linear
                        .iter()
                        .find(|(place, _)| !self.linear.contains_key(place))
                    {
                        let right_move = match self.states.get(&place) {
                            Some(
                                State::Moved { span: moved, .. }
                                | State::ConditionalMove { span: moved },
                            ) => Some(*moved),
                            _ => None,
                        };
                        return Err(self.linear_short_circuit_diagnostic(
                            right.span, place, obligation, right_move,
                        ));
                    }
                    for (place, mut fact) in skip_outcomes {
                        if let Some(after_right) = self.outcomes.get(&place) {
                            fact.conditional = match (fact.conditional, after_right.conditional) {
                                (None, None) => None,
                                (Some(c), None) | (None, Some(c)) => Some(c),
                                (Some(a), Some(b)) if a == b => Some(a),
                                (Some(_), Some(_)) => Some(expression.span),
                            };
                        } else {
                            fact.conditional = Some(expression.span);
                        }
                        self.outcomes.insert(place, fact);
                    }
                    if let (Some(custody), Some(skip)) = (&mut self.cleanup_custody, &skip) {
                        custody.retain_skip(skip);
                    }
                }
                Ok(None)
            }
            ExprKind::BoolLiteral(_)
            | ExprKind::IntegerLiteral(_)
            | ExprKind::FormedRangeLiteral(_)
            | ExprKind::FieldAccess(_)
            | ExprKind::OldField(_) => Ok(None),
        }
    }
    fn copy_field_read(&mut self, owner: Place, span: Span) -> OwnershipResult {
        self.available(owner, span)?;
        // Unlike whole-record consume, immutable Copy access permits shared loans.
        if let Some(loan) = self.conflict(owner, Some(BorrowKind::Shared)) {
            return Err(self.diagnostic(span, format!("cannot read field of {} while it is exclusively borrowed", self.metadata(owner).0), "a Copy-field read requires an available owned root with no active exclusive whole-record loan", Some(loan.span)));
        }
        if let Some(remaining) = self.remaining.get_mut(&owner) {
            *remaining -= 1;
        }
        Ok(())
    }
    fn borrowed_access(
        &mut self,
        reference: Place,
        span: Span,
        write: bool,
    ) -> OwnershipResult<LoanId> {
        self.loop_handle(reference, span)?;
        self.available(reference, span)?;
        let referent = match self.metadata(reference).1 {
            ValueType::SharedRef(ty) | ValueType::MutableRef(ty) => ty.value_type(),
            _ => unreachable!("typed borrowed access uses reference values"),
        };
        if ownership_kind(referent) == OwnershipKind::Move {
            let ValueType::Record(id) = referent else {
                unreachable!("non-Copy referents are records")
            };
            let name = &self.program.record(id).name;
            let message = if write {
                format!("cannot replace non-Copy value {name} through mutable reference before destruction semantics are defined")
            } else {
                format!("cannot move non-Copy value {name} out through borrowed reference")
            };
            return Err(self.diagnostic(span, message, "only Copy referents may be materialized or replaced through references; no cloning, displacement, or destruction is implicit", None));
        }
        let id = self.live_handle(reference, span)?;
        if let Some(remaining) = self.remaining.get_mut(&reference) {
            *remaining -= 1;
        }
        Ok(id)
    }
    fn reference_field_read(
        &mut self,
        reference: Place,
        record: RecordId,
        span: Span,
    ) -> OwnershipResult {
        self.loop_handle(reference, span)?;
        let ty = self
            .checked_type(reference)
            .ok_or_else(|| self.provenance_error(span))?;
        if !matches!(ty, ValueType::SharedRef(ReferentType::Record(id)) | ValueType::MutableRef(ReferentType::Record(id)) if id == record)
        {
            return Err(self.provenance_error(span));
        }
        if self
            .program
            .records()
            .get(record.0)
            .filter(|r| r.id == record)
            .is_none()
        {
            return Err(self.provenance_error(span));
        }
        self.available(reference, span)?;
        self.live_handle(reference, span)?;
        if let Some(remaining) = self.remaining.get_mut(&reference) {
            *remaining -= 1;
        }
        self.expire();
        Ok(())
    }
    fn checked_type(&self, place: Place) -> Option<ValueType> {
        checked_place_type(self.program, self.function, place)
    }
    fn provenance_error(&self, span: Span) -> Box<Diagnostic> {
        self.diagnostic(span, "reference access has invalid loan provenance or lineage".into(),
            "the canonical handle must retain its original referent, shared/exclusive permission and borrow origin; compatible loans are not interchangeable", None)
    }
    /// Validate usable incoming references before convergence erases evidence.
    /// The entry mapping selects relevant historical handles only; it never
    /// supplies or replaces the candidate's authoritative active LoanId.
    fn validate_incoming_lineage(&self, entry: &Self, span: Span) -> OwnershipResult {
        let places: BTreeSet<_> = self
            .handles
            .keys()
            .chain(entry.handles.keys())
            .copied()
            .collect();
        for place in places {
            // Copy handles have no availability entry. Moved/conditional handles
            // remain historical lineage, not independently usable references.
            if matches!(
                self.states.get(&place),
                Some(State::Moved { .. } | State::ConditionalMove { .. })
            ) {
                continue;
            }
            let active = |id: &LoanId| self.loans.contains_key(id);
            if self.handles.get(&place).is_some_and(active)
                || entry.handles.get(&place).is_some_and(active)
                || self.remaining.get(&place).copied().unwrap_or(0) > 0
            {
                self.live_handle(place, span)?;
            }
        }
        Ok(())
    }
    fn live_handle(&self, place: Place, span: Span) -> OwnershipResult<LoanId> {
        let id = self.handles.get(&place).copied().filter(|id| id.0 < self.next_loan && self.loans.contains_key(id))
            .ok_or_else(|| self.diagnostic(span, format!("reference {} no longer has an active loan", match place { Place::Parameter(id) => self.program.parameters().get(id.0).map(|p| p.name.as_str()), Place::Local(id) => self.program.locals().get(id.0).map(|p| p.name.as_str()) }.unwrap_or("invalid reference")), "reference access requires continuously active original provenance; loans cannot resurrect", None))?;
        let loan = &self.loans[&id];
        let (kind, referent) = match self.checked_type(place) {
            Some(ValueType::SharedRef(ty)) => (BorrowKind::Shared, ty),
            Some(ValueType::MutableRef(ty)) => (BorrowKind::Mutable, ty),
            _ => return Err(self.provenance_error(span)),
        };
        if loan.kind != kind {
            return Err(self.provenance_error(span));
        }
        // Inspect the existing canonical initializer lineage. This is not a
        // second expected-LoanId map: handles remains the active-loan authority.
        let mut seen = BTreeSet::new();
        let (owner, origin, origin_span) = self
            .reference_origin(place, id, &mut seen)
            .ok_or_else(|| self.provenance_error(span))?;
        if loan.owner != owner || loan.origin != origin || loan.span != origin_span {
            return Err(self.provenance_error(span));
        }
        if let Some(owner) = owner {
            if self.checked_type(owner) != Some(referent.value_type()) {
                return Err(self.provenance_error(span));
            }
            self.available(owner, span)?;
        } else {
            let LoanOrigin::ExternalParameter(origin) = origin else {
                return Err(self.provenance_error(span));
            };
            if self.checked_type(Place::Parameter(origin))
                != Some(match kind {
                    BorrowKind::Shared => ValueType::SharedRef(referent),
                    BorrowKind::Mutable => ValueType::MutableRef(referent),
                })
            {
                return Err(self.provenance_error(span));
            }
            // A transferred external mutable parameter need not remain available.
        }
        Ok(id)
    }
    fn reference_origin(
        &self,
        place: Place,
        loan: LoanId,
        seen: &mut BTreeSet<Place>,
    ) -> Option<(Option<Place>, LoanOrigin, Span)> {
        #[cfg(test)]
        initializer_probe::update(|c| {
            c.origin_calls += 1;
            c.max_depth = c.max_depth.max(seen.len() + 1);
        });
        if self.context.is_some_and(|c| {
            !c.lineage(seen.len() + 1, self.program.function(self.function).span())
        }) {
            return None;
        }
        if self.initializers.invalid.is_some() {
            return None;
        }
        if !seen.insert(place) || self.handles.get(&place) != Some(&loan) {
            return None;
        }
        let ty = self.checked_type(place)?;
        match place {
            Place::Parameter(id) => Some((
                None,
                LoanOrigin::ExternalParameter(id),
                self.program.parameters().get(id.0)?.span,
            )),
            Place::Local(id) => {
                let value = self.initializers.get(self.function, id)?;
                if value.ty != ExprType::from(ty) {
                    return None;
                }
                let source = match value.kind {
                    ExprKind::Borrow { kind, place: owner } => {
                        let referent = match self.checked_type(owner)? {
                            ValueType::Bool => ReferentType::Bool,
                            ValueType::Range(id) => ReferentType::Range(id),
                            ValueType::Record(id) => ReferentType::Record(id),
                            ValueType::Resource(id) => ReferentType::Resource(id),
                            _ => return None,
                        };
                        if kind == BorrowKind::Mutable
                            && !matches!(owner, Place::Local(id) if self.program.locals().get(id.0)?.mutable)
                        {
                            return None;
                        }
                        let expected = match kind {
                            BorrowKind::Shared => ValueType::SharedRef(referent),
                            BorrowKind::Mutable => ValueType::MutableRef(referent),
                        };
                        if ty != expected {
                            return None;
                        }
                        return Some((Some(owner), LoanOrigin::LocalBinding(id), value.span));
                    }
                    ExprKind::Parameter(source) => Place::Parameter(source),
                    ExprKind::Local(source) => Place::Local(source),
                    _ => return None,
                };
                if self.checked_type(source) != Some(ty) {
                    return None;
                }
                if matches!(ty, ValueType::SharedRef(_))
                    && matches!(
                        self.states.get(&source),
                        Some(State::Moved { .. } | State::ConditionalMove { .. })
                    )
                {
                    return None;
                }
                if matches!(ty, ValueType::MutableRef(_))
                    && !matches!(self.states.get(&source), Some(State::Moved { transfer: Transfer::Local(target), .. }) if *target == id)
                {
                    return None;
                }
                self.reference_origin(source, loan, seen)
            }
        }
    }
    fn metadata(&self, place: Place) -> (&str, ValueType) {
        match place {
            Place::Parameter(id) => {
                let parameter = self.program.parameter(id);
                let ParameterType::Value(ty) = parameter.ty else {
                    unreachable!("ordinary places use value parameters")
                };
                (&parameter.name, ty)
            }
            Place::Local(id) => {
                let local = self.program.local(id);
                (&local.name, local.ty)
            }
        }
    }
    fn add_loan(&mut self, owner: Option<Place>, kind: BorrowKind, span: Span) -> LoanId {
        let id = LoanId(self.next_loan);
        self.next_loan += 1;
        self.loans.insert(
            id,
            Loan {
                owner,
                origin: LoanOrigin::Unbound,
                kind,
                span,
                held: 0,
            },
        );
        id
    }
    fn expire(&mut self) {
        let handles = &self.handles;
        let remaining = &self.remaining;
        let states = &self.states;
        let recurrent = &self.recurrent;
        let compensations = &self.compensations;
        self.loans.retain(|id, loan| {
            loan.held > 0
                || recurrent.iter().any(|frame| frame.contains(id))
                || handles.iter().any(|(place, handle)| {
                    handle == id
                        && (remaining.get(place).copied().unwrap_or(0) > 0
                            || compensations
                                .iter()
                                .any(|comp| comp.referenced_places.contains(place)))
                        // ConditionalMove is unusable, but can carry an active
                        // loan on a path where the handle was not transferred.
                        && !matches!(
                            states.get(place),
                            Some(State::Moved { .. })
                        )
                })
        });
    }
    fn conflict(&self, place: Place, requested: Option<BorrowKind>) -> Option<&Loan> {
        let copy = ownership_kind(self.metadata(place).1) == OwnershipKind::Copy;
        self.loans.values().find(|loan| {
            loan.owner == Some(place)
                && match requested {
                    Some(BorrowKind::Shared) => loan.kind == BorrowKind::Mutable,
                    Some(BorrowKind::Mutable) => true,
                    None => !copy || loan.kind == BorrowKind::Mutable,
                }
        })
    }
    fn borrow(&mut self, place: Place, kind: BorrowKind, span: Span) -> OwnershipResult<LoanId> {
        if self
            .loop_scope
            .as_ref()
            .is_some_and(|scope| scope.condition)
        {
            return Err(self.loop_reference_error(span));
        }
        self.available(place, span)?;
        if kind == BorrowKind::Mutable
            && !matches!(place, Place::Local(id) if self.program.local(id).mutable)
        {
            return Err(self.diagnostic(span, format!("cannot mutably borrow immutable value {}", self.metadata(place).0), "exclusive borrowing requires a mutable owned local declared with let mut; ordinary owned parameters are immutable", None));
        }
        if let Some(loan) = self.conflict(place, Some(kind)) {
            let name = self.metadata(place).0;
            let message = match (kind, loan.kind) {
                (BorrowKind::Mutable, BorrowKind::Shared) => format!(
                    "cannot create exclusive borrow of {name} while shared borrow is active"
                ),
                (BorrowKind::Shared, BorrowKind::Mutable) => format!(
                    "cannot create shared borrow of {name} while exclusive borrow is active"
                ),
                (BorrowKind::Mutable, BorrowKind::Mutable) => {
                    format!("cannot create a second exclusive borrow of {name}")
                }
                _ => unreachable!("shared loans may overlap"),
            };
            return Err(self.diagnostic(
                span,
                message,
                "exclusive loans conflict with every overlapping loan",
                Some(loan.span),
            ));
        }
        Ok(self.add_loan(Some(place), kind, span))
    }
    fn consume(
        &mut self,
        place: Place,
        span: Span,
        transfer: Transfer,
    ) -> OwnershipResult<Option<LoanId>> {
        if self.replacement_target == Some(place) {
            return Err(self.diagnostic(span, format!("cannot consume replacement target {} inside its own RHS", self.metadata(place).0), "the displaced whole owner must remain available throughout RHS evaluation; self-consuming transformations require a future take/swap facility", None));
        }
        if matches!(
            self.metadata(place).1,
            ValueType::SharedRef(_) | ValueType::MutableRef(_)
        ) {
            self.loop_handle(place, span)?;
            if matches!(self.metadata(place).1, ValueType::MutableRef(_))
                && self.loop_scope.as_ref().is_some_and(|scope| {
                    scope.header_handles.contains(&place)
                        || self
                            .handles
                            .get(&place)
                            .is_some_and(|id| scope.header_loans.contains(id))
                })
            {
                return Err(self.diagnostic(span, format!("cannot move loop-carried mutable reference {}", self.metadata(place).0), "a carried mutable handle must preserve pre-existing availability and unchanged provenance on loop backedges and canonical exits; by-value arguments remain moves, not implicit reborrows", None));
            }
        }
        if self
            .loop_scope
            .as_ref()
            .is_some_and(|scope| scope.header_places.contains(&place))
            && matches!(
                self.metadata(place).1,
                ValueType::Record(_) | ValueType::Resource(_) | ValueType::Result(_)
            )
            && !self.terminal_return
        {
            if let Some(&obligation) = self.linear.get(&place) {
                return Err(self.linear_loop_consume_diagnostic(span, place, obligation, false));
            }
            return Err(self.diagnostic(span, format!("cannot move pre-existing non-Copy value {} in while loop", self.metadata(place).0), "the conservative pre-existing-state boundary applies to loop backedges and canonical exits alike; terminal break paths do not relax it; outside the actual return-expression tree, only iteration-local Move values may transfer in the loop body; future generalized cyclic ownership analysis remains unresolved", None));
        }
        self.available(place, span)?;
        if matches!(
            self.metadata(place).1,
            ValueType::SharedRef(_) | ValueType::MutableRef(_)
        ) {
            self.live_handle(place, span)?;
        }
        if let Some(loan) = self.conflict(place, None) {
            let name = self.metadata(place).0;
            let message = if loan.kind == BorrowKind::Mutable {
                format!("cannot use {name} while it is exclusively borrowed")
            } else {
                format!("cannot move {name} while it is shared-borrowed")
            };
            return Err(self.diagnostic(span, message, "non-Copy owners cannot move while borrowed; exclusive loans also prevent direct Copy owner access", Some(loan.span)));
        }
        if ownership_kind(self.metadata(place).1) == OwnershipKind::Move {
            self.states.insert(place, State::Moved { span, transfer });
            self.linear.remove(&place);
            // Static de-arming (L4): moving a linear binding immediately removes
            // any armed on error compensation so subsequent or return sites route
            // without runtime drop flags.
            self.compensations.retain(|comp| comp.target != place);
            if matches!(self.metadata(place).1, ValueType::Result(_)) {
                let ty = match self.metadata(place).1 {
                    ValueType::Result(ty) => ty,
                    _ => unreachable!(),
                };
                self.witness(
                    span,
                    outcomes::Action::Transfer {
                        place,
                        result: ty,
                        destination: transfer,
                    },
                )?;
                if self.outcomes.remove(&place).is_none() {
                    return Err(self.diagnostic(
                        span,
                        "missing Result outcome authority".into(),
                        "a successful transfer must carry its independent unresolved duty",
                        None,
                    ));
                }
            }
            if let Some(custody) = &mut self.cleanup_custody {
                custody.transfer(place);
            }
        }
        if let Some(remaining) = self.remaining.get_mut(&place) {
            *remaining -= 1;
        }
        Ok(self.handles.get(&place).copied())
    }
    // Register a new must-consume obligation when a parameter, local binding,
    // or Result match arm binding has an opt-in linear type.
    fn initialize_linear(&mut self, place: Place, ty: ValueType, origin: Span) {
        if self.program.is_linear_type(ty) {
            self.linear.insert(place, LinearObligation { ty, origin });
        }
    }

    // Check that no live linear obligation selected by exits remains unconsumed
    // when control leaves a block, loop body, early return, or propagation site.
    fn check_linear_exit(
        &self,
        exits: impl Fn(Place) -> bool,
        span: Span,
        context: &str,
    ) -> OwnershipResult {
        if let Some((&place, &obligation)) = self.linear.iter().find(|(p, _)| exits(**p)) {
            let (name, _) = self.metadata(place);
            let kind = self.linear_binding_kind(place);
            let type_name = self.linear_type_name(obligation.ty);
            return Err(Diagnostic {
                message: format!("unconsumed {kind} {name} of type {type_name} {context}"),
                span,
                required: "consume every linear value on every control-flow path by returning it or passing it by value to a consuming function or constructor; borrows and Copy field accesses do not consume linear custody".into(),
                known: vec![format!(
                    "{kind} {name} of type {type_name} was introduced at line {}, column {}",
                    obligation.origin.line, obligation.origin.column
                )],
                conclusion:
                    "ownership checking stopped; this program has not been established valid"
                        .into(),
            }
            .into());
        }
        Ok(())
    }

    // Arm an on error compensation handler for a currently live linear place
    // without freezing borrowed companion capabilities in straight-line code (L3).
    fn arm_on_error(
        &mut self,
        target: Place,
        function: FunctionId,
        arguments: &[TypedExpr],
        span: Span,
    ) -> OwnershipResult {
        let Some(target_ty) = self
            .checked_type(target)
            .filter(|ty| self.program.is_linear_type(*ty))
        else {
            return Err(self.provenance_error(span));
        };
        let Some(callee) = self
            .program
            .functions()
            .get(function.0)
            .filter(|entry| entry.id() == function)
            .and_then(|entry| entry.as_ordinary())
        else {
            return Err(self.provenance_error(span));
        };
        if callee.return_type.is_some() || arguments.len() != callee.parameters.len() {
            return Err(self.provenance_error(span));
        }

        if !self.linear.contains_key(&target) {
            if let Some(
                State::Moved { span: moved_at, .. } | State::ConditionalMove { span: moved_at },
            ) = self.states.get(&target)
            {
                let (name, _) = self.metadata(target);
                let kind = self.linear_binding_kind(target);
                let type_name = self.linear_type_name(target_ty);
                return Err(Diagnostic {
                    message: format!(
                        "cannot arm on error compensation for {kind} {name} of type {type_name}: value has already been moved"
                    ),
                    span,
                    required: "arm on error while the linear binding is still live and unconsumed".into(),
                    known: vec![format!(
                        "{kind} {name} was moved at line {}, column {}",
                        moved_at.line, moved_at.column
                    )],
                    conclusion:
                        "ownership checking stopped; this program has not been established valid"
                            .into(),
                }
                .into());
            }
            return Err(self.provenance_error(span));
        }

        if let Some(existing) = self.compensations.iter().find(|comp| comp.target == target) {
            let (name, _) = self.metadata(target);
            let kind = self.linear_binding_kind(target);
            let type_name = self.linear_type_name(target_ty);
            return Err(
                Diagnostic {
                    message: format!(
                        "duplicate on error compensation for {kind} {name} of type {type_name}"
                    ),
                    span,
                    required:
                        "arm at most one active on error compensation per live linear binding"
                            .into(),
                    known: vec![format!(
                        "on error compensation for {name} was already armed at line {}, column {}",
                        existing.span.line, existing.span.column
                    )],
                    conclusion:
                        "ownership checking stopped; this program has not been established valid"
                            .into(),
                }
                .into(),
            );
        }

        if self
            .loop_scope
            .as_ref()
            .is_some_and(|scope| scope.header_places.contains(&target))
        {
            let obligation = self.linear[&target];
            let (name, _) = self.metadata(target);
            let kind = self.linear_binding_kind(target);
            let type_name = self.linear_type_name(target_ty);
            return Err(Diagnostic {
                message: format!(
                    "cannot arm on error inside a while loop for pre-existing outer {kind} {name} of type {type_name}"
                ),
                span,
                required: "arm on error for outer linear bindings before entering the while loop; loop bodies may arm on error only for iteration-local linear bindings".into(),
                known: vec![format!(
                    "{kind} {name} was introduced before the loop at line {}, column {}",
                    obligation.origin.line, obligation.origin.column
                )],
                conclusion:
                    "ownership checking stopped; this program has not been established valid"
                        .into(),
            }
            .into());
        }

        fn expr_places_valid(checker: &Checker<'_>, expr: &TypedExpr) -> bool {
            match &expr.kind {
                ExprKind::Local(id) => checker.in_scope_places.contains(&Place::Local(*id)),
                ExprKind::Parameter(id) => checker.in_scope_places.contains(&Place::Parameter(*id)),
                ExprKind::Borrow { place, .. } => checker.in_scope_places.contains(place),
                ExprKind::CopyFieldRead { owner, .. } => checker.in_scope_places.contains(owner),
                ExprKind::Deref { reference }
                | ExprKind::CopyReferenceFieldRead { reference, .. } => {
                    checker.in_scope_places.contains(reference)
                }
                ExprKind::RecordConstruct { fields, .. } => fields
                    .iter()
                    .all(|entry| expr_places_valid(checker, &entry.value)),
                ExprKind::IfValue {
                    condition,
                    then_value,
                    else_value,
                } => {
                    expr_places_valid(checker, condition)
                        && expr_places_valid(checker, then_value)
                        && expr_places_valid(checker, else_value)
                }
                ExprKind::Call { arguments, .. } => {
                    arguments.iter().all(|arg| expr_places_valid(checker, arg))
                }
                ExprKind::Unary { operand, .. } => expr_places_valid(checker, operand),
                ExprKind::Binary { left, right, .. } => {
                    expr_places_valid(checker, left) && expr_places_valid(checker, right)
                }
                ExprKind::BoolLiteral(_)
                | ExprKind::IntegerLiteral(_)
                | ExprKind::FormedRangeLiteral(_) => true,
                ExprKind::TrustedCall { .. }
                | ExprKind::ResultConstruct { .. }
                | ExprKind::FieldAccess(_)
                | ExprKind::OldField(_) => false,
            }
        }

        let mut linear_matches = 0usize;
        for (argument, param_id) in arguments.iter().zip(&callee.parameters) {
            let ParameterType::Value(param_ty) = self.program.parameter(*param_id).ty else {
                return Err(self.provenance_error(span));
            };
            if argument.ty != ExprType::from(param_ty) || !expr_places_valid(self, argument) {
                return Err(self.provenance_error(span));
            }
            if self.program.is_linear_type(param_ty) {
                linear_matches += 1;
                let direct = match argument.kind {
                    ExprKind::Local(id) => Some(Place::Local(id)),
                    ExprKind::Parameter(id) => Some(Place::Parameter(id)),
                    _ => None,
                };
                if direct != Some(target) {
                    return Err(self.provenance_error(span));
                }
            }
        }
        if linear_matches != 1 {
            return Err(self.provenance_error(span));
        }

        let mut candidate_uses = FutureUses::new();
        for argument in arguments {
            count_expression(argument, &mut candidate_uses);
        }
        let referenced_places: BTreeSet<Place> = candidate_uses.keys().copied().collect();
        let candidate = ArmedCompensation {
            target,
            function,
            arguments: arguments.to_vec(),
            referenced_places,
            arming_loop_scope: self.loop_scope.clone(),
            span,
        };

        // Validate the newly armed handler together with all currently active
        // armed compensations in strict LIFO error-unwind order on an isolated
        // fork. Retain active loans for named reference handles captured by any
        // handler in the active LIFO stack while excluding uncaptured transient
        // straight-line loans (L3). This rejects cross-handler borrow conflicts
        // and double-moves at arming time even when the newer handler is later
        // de-armed before an or return or when no or return follows, while still
        // admitting sequential LIFO re-borrows and transient straight-line borrows.
        let mut schedule_uses = candidate_uses;
        for earlier in self.compensations.iter().rev() {
            for argument in &earlier.arguments {
                count_expression(argument, &mut schedule_uses);
            }
        }
        let referenced_handle_loans: BTreeSet<LoanId> = std::iter::once(&candidate)
            .chain(self.compensations.iter())
            .flat_map(|comp| comp.referenced_places.iter())
            .filter_map(|place| self.handles.get(place).copied())
            .collect();
        let mut fork = self.clone();
        fork.loans
            .retain(|id, _| referenced_handle_loans.contains(id));
        fork.remaining = schedule_uses;
        fork.recurrent.clear();
        fork.replacement_target = None;
        fork.cleanup_custody = None;
        fork.outcome_trail = None;
        fork.compensations.push(candidate.clone());

        fork.loop_scope = candidate.arming_loop_scope.clone();
        fork.compensations
            .retain(|entry| entry.target != candidate.target);
        if let Err(mut diag) = fork.call_statement(function, arguments, span) {
            let (target_name, _) = self.metadata(target);
            diag.message = format!(
                "invalid on error compensation for {target_name}: {}",
                diag.message
            );
            return Err(diag);
        }
        fork.expire();

        for earlier in self.compensations.iter().rev() {
            fork.loop_scope = earlier.arming_loop_scope.clone();
            fork.compensations
                .retain(|entry| entry.target != earlier.target);
            if let Err(mut diag) =
                fork.call_statement(earlier.function, &earlier.arguments, earlier.span)
            {
                let (target_name, _) = self.metadata(target);
                let (earlier_name, _) = self.metadata(earlier.target);
                diag.span = span;
                diag.message = format!(
                    "invalid on error compensation for {target_name}: conflicts with active on error compensation for {earlier_name}: {}",
                    diag.message
                );
                diag.known.push(format!(
                    "active on error compensation for {earlier_name} was armed at line {}, column {}",
                    earlier.span.line, earlier.span.column
                ));
                return Err(diag);
            }
            fork.expire();
        }

        self.compensations.push(candidate);
        Ok(())
    }

    // Ensure no surviving armed compensation on an outer linear binding captures
    // a block-local binding that goes out of lexical scope when a branch exits.
    fn check_compensation_block_exit(
        &self,
        outer_places: &BTreeSet<Place>,
        span: Span,
    ) -> OwnershipResult {
        fn find_escaping_place(expr: &TypedExpr, outer_places: &BTreeSet<Place>) -> Option<Place> {
            match &expr.kind {
                ExprKind::Local(id) => {
                    let place = Place::Local(*id);
                    (!outer_places.contains(&place)).then_some(place)
                }
                ExprKind::Parameter(id) => {
                    let place = Place::Parameter(*id);
                    (!outer_places.contains(&place)).then_some(place)
                }
                ExprKind::Borrow { place, .. } => (!outer_places.contains(place)).then_some(*place),
                ExprKind::CopyFieldRead { owner, .. } => {
                    (!outer_places.contains(owner)).then_some(*owner)
                }
                ExprKind::Deref { reference }
                | ExprKind::CopyReferenceFieldRead { reference, .. } => {
                    (!outer_places.contains(reference)).then_some(*reference)
                }
                ExprKind::RecordConstruct { fields, .. } => fields
                    .iter()
                    .find_map(|entry| find_escaping_place(&entry.value, outer_places)),
                ExprKind::IfValue {
                    condition,
                    then_value,
                    else_value,
                } => find_escaping_place(condition, outer_places)
                    .or_else(|| find_escaping_place(then_value, outer_places))
                    .or_else(|| find_escaping_place(else_value, outer_places)),
                ExprKind::Call { arguments, .. } => arguments
                    .iter()
                    .find_map(|arg| find_escaping_place(arg, outer_places)),
                ExprKind::Unary { operand, .. } => find_escaping_place(operand, outer_places),
                ExprKind::Binary { left, right, .. } => find_escaping_place(left, outer_places)
                    .or_else(|| find_escaping_place(right, outer_places)),
                _ => None,
            }
        }

        for comp in &self.compensations {
            for argument in &comp.arguments {
                if let Some(local_place) = find_escaping_place(argument, outer_places) {
                    let (target_name, _) = self.metadata(comp.target);
                    let (escaped_name, _) = self.metadata(local_place);
                    return Err(Diagnostic {
                        message: format!(
                            "on error compensation for outer linear binding {target_name} captures block-local value {escaped_name} that goes out of scope at block exit"
                        ),
                        span,
                        required: "arm on error using bindings that remain in scope for the entire lifetime of the target linear binding".into(),
                        known: vec![format!(
                            "on error compensation for {target_name} was armed at line {}, column {}",
                            comp.span.line, comp.span.column
                        )],
                        conclusion:
                            "ownership checking stopped; this program has not been established valid"
                                .into(),
                    }
                    .into());
                }
            }
        }
        Ok(())
    }

    // Build a plain-English diagnostic when falling-through conditional or match
    // arms disagree on which on error compensations are armed at the join.
    fn compensation_branch_divergence_diagnostic(
        &self,
        then_comps: &[ArmedCompensation],
        else_comps: &[ArmedCompensation],
        then_span: Span,
        else_span: Span,
        join_span: Span,
    ) -> Box<Diagnostic> {
        let mut known = Vec::new();
        for comp in then_comps {
            if !else_comps.contains(comp) {
                let (name, _) = self.metadata(comp.target);
                known.push(format!(
                    "one branch leaves on error compensation armed for {name} at line {}, column {}",
                    comp.span.line, comp.span.column
                ));
            }
        }
        for comp in else_comps {
            if !then_comps.contains(comp) {
                let (name, _) = self.metadata(comp.target);
                known.push(format!(
                    "sibling branch leaves on error compensation armed for {name} at line {}, column {}",
                    comp.span.line, comp.span.column
                ));
            }
        }
        let report_span = match then_comps.len().cmp(&else_comps.len()) {
            std::cmp::Ordering::Less => then_span,
            std::cmp::Ordering::Greater => else_span,
            std::cmp::Ordering::Equal => join_span,
        };
        Diagnostic {
            message: "conditional branches disagree on armed on error compensations at branch join"
                .into(),
            span: report_span,
            required: "arm on error for pre-existing linear bindings before the conditional or match so all falling-through paths share one static compensation schedule without runtime drop flags".into(),
            known,
            conclusion: "ownership checking stopped; this program has not been established valid"
                .into(),
        }
        .into()
    }

    // Simulate executing all active armed on error compensations in strict LIFO
    // order (most recently armed first) along an or return error propagation edge.
    pub(super) fn simulate_exit_compensations(
        &mut self,
        propagation_span: Span,
    ) -> OwnershipResult {
        if self.compensations.is_empty() {
            return Ok(());
        }
        let saved_loop_scope = self.loop_scope.clone();
        let active: Vec<ArmedCompensation> = self.compensations.iter().rev().cloned().collect();
        for comp in &active {
            for argument in &comp.arguments {
                count_expression(argument, &mut self.remaining);
            }
        }
        for comp in active {
            self.loop_scope = comp.arming_loop_scope.clone();
            self.compensations
                .retain(|entry| entry.target != comp.target);
            if let Err(mut diag) = self.call_statement(comp.function, &comp.arguments, comp.span) {
                let (target_name, _) = self.metadata(comp.target);
                diag.span = propagation_span;
                diag.message = format!(
                    "active on error compensation for {target_name} cannot execute across or return: {}",
                    diag.message
                );
                diag.known.push(format!(
                    "on error compensation for {target_name} was armed at line {}, column {}",
                    comp.span.line, comp.span.column
                ));
                self.loop_scope = saved_loop_scope;
                return Err(diag);
            }
            self.expire();
        }
        self.loop_scope = saved_loop_scope;
        Ok(())
    }

    fn linear_binding_kind(&self, place: Place) -> &'static str {
        match place {
            Place::Parameter(_) => "linear parameter",
            Place::Local(_) => "linear binding",
        }
    }

    fn linear_type_name(&self, ty: ValueType) -> &str {
        match ty {
            ValueType::Record(id) => &self.program.record(id).name,
            ValueType::Resource(_) => "Resource",
            _ => "linear value",
        }
    }

    // Build a dual-span diagnostic when one branch of a conditional or match
    // consumes an outer linear value while its sibling branch falls through
    // without consuming it.
    fn linear_branch_divergence_diagnostic(
        &self,
        unconsumed_span: Span,
        place: Place,
        obligation: LinearObligation,
        sibling_move: Option<Span>,
    ) -> Box<Diagnostic> {
        let (name, _) = self.metadata(place);
        let kind = self.linear_binding_kind(place);
        let type_name = self.linear_type_name(obligation.ty);
        let mut known = vec![format!(
            "{kind} {name} of type {type_name} was introduced at line {}, column {}",
            obligation.origin.line, obligation.origin.column
        )];
        if let Some(moved) = sibling_move {
            known.push(format!(
                "sibling branch consumed {name} at line {}, column {}",
                moved.line, moved.column
            ));
        }
        Diagnostic {
            message: format!(
                "unconsumed {kind} {name} of type {type_name} on conditional branch; sibling branch consumes it"
            ),
            span: unconsumed_span,
            required: "consume the linear value on every falling-through branch, or keep it unconsumed across all branches and consume it after the join".into(),
            known,
            conclusion: "ownership checking stopped; this program has not been established valid"
                .into(),
        }
        .into()
    }

    // Build a dual-span diagnostic when the right-hand operand of a short-circuit
    // boolean operator consumes an outer linear value that remains unconsumed on
    // the short-circuit skip path.
    fn linear_short_circuit_diagnostic(
        &self,
        right_span: Span,
        place: Place,
        obligation: LinearObligation,
        right_move: Option<Span>,
    ) -> Box<Diagnostic> {
        let (name, _) = self.metadata(place);
        let kind = self.linear_binding_kind(place);
        let type_name = self.linear_type_name(obligation.ty);
        let mut known = vec![format!(
            "{kind} {name} of type {type_name} was introduced at line {}, column {}",
            obligation.origin.line, obligation.origin.column
        )];
        if let Some(moved) = right_move {
            known.push(format!(
                "right-hand operand consumed {name} at line {}, column {}",
                moved.line, moved.column
            ));
        }
        Diagnostic {
            message: format!(
                "unconsumed {kind} {name} of type {type_name} on short-circuit skip path; right-hand operand consumes it conditionally"
            ),
            span: right_span,
            required: "do not consume an outer linear value inside a short-circuit right-hand operand that may be skipped".into(),
            known,
            conclusion: "ownership checking stopped; this program has not been established valid"
                .into(),
        }
        .into()
    }

    // Build a dual-span diagnostic when an outer linear binding is consumed
    // inside a recurring while loop condition or loop body.
    fn linear_loop_consume_diagnostic(
        &self,
        span: Span,
        place: Place,
        obligation: LinearObligation,
        in_condition: bool,
    ) -> Box<Diagnostic> {
        let (name, _) = self.metadata(place);
        let kind = self.linear_binding_kind(place);
        let type_name = self.linear_type_name(obligation.ty);
        let position = if in_condition {
            "recurring while condition"
        } else {
            "while loop body"
        };
        Diagnostic {
            message: format!(
                "cannot consume outer {kind} {name} of type {type_name} inside {position}"
            ),
            span,
            required: "a while loop may execute zero or multiple times; consume outer linear values once outside the loop or via an explicit return path that also consumes the value when the loop does not execute".into(),
            known: vec![format!(
                "{kind} {name} of type {type_name} was introduced outside the loop at line {}, column {}",
                obligation.origin.line, obligation.origin.column
            )],
            conclusion: "ownership checking stopped; this program has not been established valid"
                .into(),
        }
        .into()
    }

    // Build a dual-span diagnostic when direct assignment attempts to overwrite
    // a mutable local holding an unconsumed linear value.
    fn linear_overwrite_diagnostic(
        &self,
        span: Span,
        place: Place,
        obligation: LinearObligation,
    ) -> Box<Diagnostic> {
        let (name, _) = self.metadata(place);
        let kind = self.linear_binding_kind(place);
        let type_name = self.linear_type_name(obligation.ty);
        Diagnostic {
            message: format!(
                "cannot overwrite unconsumed {kind} {name} of type {type_name} by assignment"
            ),
            span,
            required: "consume the existing linear value before binding a new linear value; in-place owned replacement cannot silently discard a linear resource".into(),
            known: vec![format!(
                "{kind} {name} of type {type_name} was introduced at line {}, column {}",
                obligation.origin.line, obligation.origin.column
            )],
            conclusion: "ownership checking stopped; this program has not been established valid"
                .into(),
        }
        .into()
    }

    fn diagnostic(
        &self,
        span: Span,
        message: String,
        required: &str,
        earlier: Option<Span>,
    ) -> Box<Diagnostic> {
        Diagnostic {
            message,
            span,
            required: required.into(),
            known: earlier
                .map(|s| {
                    format!(
                        "the conflicting borrow began at line {}, column {}",
                        s.line, s.column
                    )
                })
                .into_iter()
                .collect(),
            conclusion: "ownership checking stopped; this program has not been established valid"
                .into(),
        }
        .into()
    }
    fn available(&self, place: Place, span: Span) -> OwnershipResult {
        let name = self.metadata(place).0;
        if let Some(State::ConditionalMove { span: earlier }) = self.states.get(&place) {
            return Err(
                Diagnostic {
                    message: format!(
                        "value {name} may have been moved on a previous control-flow path"
                    ),
                    span,
                    required: "a non-Copy place must remain available on every incoming branch"
                        .into(),
                    known: vec![format!(
                        "a move occurred at line {}, column {}",
                        earlier.line, earlier.column
                    )],
                    conclusion:
                        "ownership checking stopped; this program has not been established valid"
                            .into(),
                }
                .into(),
            );
        }
        if let Some(State::Moved {
            span: earlier,
            transfer: previous,
        }) = self.states.get(&place)
        {
            let destination = match previous {
                Transfer::Match => "by exhaustive Result match".into(),
                Transfer::RecordDestructure(record_id) => format!(
                    "by record destructuring of {}",
                    self.program.record(*record_id).name
                ),
                Transfer::Propagate(local) => format!(
                    "by or return into success local {}",
                    self.program.local(*local).name
                ),
                Transfer::ResultPayload(_, _) => "into a Result payload".into(),
                Transfer::WriteThrough(reference) => {
                    format!("through reference {}", self.metadata(*reference).0)
                }
                Transfer::Local(id) => format!("into local {}", self.program.local(*id).name),
                Transfer::Argument(id) => format!(
                    "into by-value parameter {}",
                    self.program.parameter(*id).name
                ),
                Transfer::TrustedArgument(_, index) => {
                    format!("into trusted argument #{}", index + 1)
                }
                Transfer::Return(id) => format!(
                    "by return from function {}",
                    self.program.function(*id).name()
                ),
            };
            let required = match previous {
                Transfer::RecordDestructure(_) => {
                    "a non-Copy value cannot be reused after record destructuring; use its unpacked field bindings"
                }
                _ => "a non-Copy value cannot be reused after transfer; use its new owner",
            };
            return Err(
                Diagnostic {
                    message: format!("use of moved value {name}"),
                    span,
                    required: required.into(),
                    known: vec![format!(
                        "{name} was previously moved {destination} at line {}, column {}",
                        earlier.line, earlier.column
                    )],
                    conclusion:
                        "ownership checking stopped; this program has not been established valid"
                            .into(),
                }
                .into(),
            );
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests;

#[cfg(test)]
mod cleanup_effect_transaction_tests {
    use super::*;
    use crate::effects::{custody::Custody, Effect, EffectSet};

    #[test]
    fn complete_expression_failure_restores_cleanup_custody_without_an_approval() {
        let mut release = EffectSet::EMPTY;
        release.insert(Effect::Filesystem);
        let p = crate::hir::resources::fixture_effects(
            "fn consume(x:Leaf)->bool effects filesystem{return true;} fn receive(a:bool,b:bool)->bool{return true;} fn f(a:Leaf,b:Leaf)->bool effects filesystem{return receive(consume(a),consume(b));}",
            EffectSet::EMPTY,
            release,
        );
        let f = p.functions()[4].as_ordinary().unwrap();
        let mut checker = Checker::new(&p, f);
        let plans = p.resources.plans(&p).unwrap();
        let summaries = Rc::new(p.resources.summaries(&p, &plans).unwrap());
        let mut custody = Custody::new(f.id, summaries, None);
        for parameter in &f.parameters {
            custody.initialize(Place::Parameter(*parameter), ValueType::Record(RecordId(0)));
        }
        checker.cleanup_custody = Some(custody);
        let ValueStatement::Return { value, .. } = &f.body[0] else {
            unreachable!()
        };
        let mut value = value.clone();
        let ExprKind::Call { arguments, .. } = &mut value.kind else {
            unreachable!()
        };
        let ExprKind::Call { arguments, .. } = &mut arguments[1].kind else {
            unreachable!()
        };
        arguments[0].kind = ExprKind::Parameter(f.parameters[0]);
        let before = checker.clone();
        assert!(checker.expression(&value, Transfer::Return(f.id)).is_err());
        assert_eq!(checker.cleanup_custody, before.cleanup_custody);
        assert_eq!(checker.states, before.states);
        assert_eq!(checker.remaining, before.remaining);
    }
}
