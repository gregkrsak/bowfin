//! Cleanup may-realization evidence emitted inside the existing ownership checker.
//! This product grants no move, loan, borrowing or replacement permission.
use super::EffectSet;
use crate::hir::resources::CleanupType;
use crate::{
    diagnostics::Diagnostic,
    hir::{FunctionId, Place, Program, RecordId, ValueType},
    lexer::Span,
};
use std::{collections::BTreeMap, rc::Rc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Fallthrough,
    Completion,
    BareReturn,
    Return,
    Break,
    Continue,
    Iteration,
    Replacement,
    CompletionRelease,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Holder {
    Place(Place),
    Invocation(crate::hir::TrustedOperationId),
}

impl PartialEq<Place> for Holder {
    fn eq(&self, other: &Place) -> bool {
        matches!(self, Self::Place(place) if place == other)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Site {
    pub(crate) function: FunctionId,
    pub(crate) holder: Holder,
    pub(crate) plan: CleanupType,
    pub(crate) effects: EffectSet,
    pub(crate) kind: Kind,
    pub(crate) origin: Span,
}

impl Site {
    pub(crate) fn order(&self) -> (FunctionId, usize, usize, usize, usize, Kind, Holder) {
        (
            self.function,
            self.origin.start,
            self.origin.end,
            self.origin.line,
            self.origin.column,
            self.kind,
            self.holder,
        )
    }
}

// Canonical ordering does not depend on traversal or diagnostic spellings.
type Key = (usize, usize, usize, usize, Kind, Holder);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Custody {
    function: FunctionId,
    summaries: Rc<Vec<EffectSet>>,
    live: BTreeMap<Place, CleanupType>,
    resource: Option<(crate::hir::ResourceTypeId, EffectSet)>,
    sites: BTreeMap<Key, Site>,
}

impl Custody {
    pub(crate) fn new(
        function: FunctionId,
        summaries: Rc<Vec<EffectSet>>,
        resource: Option<(crate::hir::ResourceTypeId, EffectSet)>,
    ) -> Self {
        Self {
            function,
            summaries,
            resource,
            live: BTreeMap::new(),
            sites: BTreeMap::new(),
        }
    }

    pub(crate) fn initialize(&mut self, place: Place, ty: ValueType) {
        if let ValueType::Record(record) = ty {
            if self
                .summaries
                .get(record.0)
                .is_some_and(|s| *s != EffectSet::EMPTY)
            {
                self.live.insert(place, CleanupType::Record(record));
            }
        } else if let ValueType::Resource(id) = ty {
            if self
                .resource
                .is_some_and(|(resource, effects)| resource == id && effects != EffectSet::EMPTY)
            {
                self.live.insert(place, CleanupType::Resource(id));
            }
        }
    }

    /// Called only after the existing canonical consume gate succeeds.
    pub(crate) fn transfer(&mut self, place: Place) {
        self.live.remove(&place);
    }

    pub(crate) fn retire(
        &mut self,
        mut eligible: impl FnMut(Place) -> bool,
        origin: Span,
        kind: Kind,
    ) {
        let sites = &mut self.sites;
        let function = self.function;
        let summaries = &self.summaries;
        let resource = self.resource;
        self.live.retain(|place, record| {
            if !eligible(*place) {
                return true;
            }
            let key = (
                origin.start,
                origin.end,
                origin.line,
                origin.column,
                kind,
                Holder::Place(*place),
            );
            sites.insert(
                key,
                Site {
                    function,
                    holder: Holder::Place(*place),
                    plan: *record,
                    effects: match *record {
                        CleanupType::Record(id) => summaries[id.0],
                        CleanupType::Resource(id) => {
                            resource
                                .filter(|(r, _)| *r == id)
                                .expect("custody retains checked resource summary")
                                .1
                        }
                    },
                    kind,
                    origin,
                },
            );
            false
        });
    }

    /// The existing checker calls this only after the owned argument has
    /// passed its ordinary consume/loan/hold gate. This witnesses cleanup;
    /// it confers no source availability or alternative ownership permission.
    pub(crate) fn completion(&mut self, operation: crate::hir::TrustedOperationId, origin: Span) {
        let (resource, effects) = self.resource.expect("selected completion resource");
        let holder = Holder::Invocation(operation);
        let kind = Kind::CompletionRelease;
        let key = (
            origin.start,
            origin.end,
            origin.line,
            origin.column,
            kind,
            holder,
        );
        self.sites.insert(
            key,
            Site {
                function: self.function,
                holder,
                plan: CleanupType::Resource(resource),
                effects,
                kind,
                origin,
            },
        );
    }

    pub(crate) fn merge_sites(&mut self, other: &Self) {
        self.sites
            .extend(other.sites.iter().map(|(k, v)| (*k, v.clone())));
    }

    pub(crate) fn branches(
        &mut self,
        yes: &Self,
        no: &Self,
        yes_continues: bool,
        no_continues: bool,
    ) {
        self.live.clear();
        if yes_continues {
            self.live.extend(yes.live.iter().map(|(p, r)| (*p, *r)));
        }
        if no_continues {
            self.live.extend(no.live.iter().map(|(p, r)| (*p, *r)));
        }
        self.merge_sites(yes);
        self.merge_sites(no);
    }

    /// Effects-only skip alternative; predecessor safety usability is unchanged.
    pub(crate) fn retain_skip(&mut self, skip: &Self) {
        self.live.extend(skip.live.iter().map(|(p, r)| (*p, *r)));
        self.merge_sites(skip);
    }

    pub(crate) fn into_sites(self) -> impl ExactSizeIterator<Item = Site> {
        self.sites.into_values()
    }
}

// Return whether a parameter or local of ty carries non-empty derived cleanup
// effects and therefore enters Custody.live during Custody::initialize. Inert
// Copy scalars, references, Result wrappers (whose active payload is unpacked
// into its own Local binding on match or propagation), and zero-cleanup-effect
// records never occupy Custody.live or produce cleanup witness sites.
pub(crate) fn is_cleanup_holder_type(
    program: &Program,
    summaries: &[EffectSet],
    ty: ValueType,
) -> bool {
    match ty {
        ValueType::Record(record) => summaries
            .get(record.0)
            .is_some_and(|summary| *summary != EffectSet::EMPTY),
        ValueType::Resource(id) => program.trusted.as_ref().is_some_and(|catalog| {
            catalog.sensor == id && catalog.resource.effects != EffectSet::EMPTY
        }),
        _ => false,
    }
}

// Count the Holder::Invocation slots available for fallible trusted completion
// operations (such as sensor_finish) when a trusted catalog is active with
// non-empty resource cleanup effects and granted completion and release rows.
pub(crate) fn trusted_completion_holder_count(program: &Program) -> usize {
    program.trusted.as_ref().map_or(0, |catalog| {
        if catalog.resource.effects == EffectSet::EMPTY
            || !catalog.granted(catalog.resource.release)
        {
            0
        } else {
            catalog
                .operations
                .iter()
                .filter(|op| {
                    op.class == crate::trusted::OperationClass::Completion && catalog.granted(op.id)
                })
                .count()
        }
    })
}

// Count cleanup-effect-bearing parameters and locals belonging to a single
// non-primitive ordinary function, matching Custody::initialize one-for-one.
fn function_cleanup_place_holders(
    program: &Program,
    summaries: &[EffectSet],
    function: &crate::hir::ValueFunction,
) -> usize {
    if program
        .resources
        .operations
        .iter()
        .any(|op| op.function == function.id)
    {
        return 0;
    }
    let param_holders = function
        .parameters
        .iter()
        .filter(|&&param_id| {
            program
                .parameters()
                .get(param_id.0)
                .is_some_and(|param| match param.ty {
                    crate::hir::ParameterType::Value(ty) => {
                        is_cleanup_holder_type(program, summaries, ty)
                    }
                    _ => false,
                })
        })
        .count();
    let local_holders = program
        .locals()
        .iter()
        .filter(|local| {
            local.function == function.id && is_cleanup_holder_type(program, summaries, local.ty)
        })
        .count();
    param_holders + local_holders
}

// Compute the peak number of cleanup-effect-bearing holders in any single
// non-primitive ordinary function, plus the trusted completion invocation slot
// when active. Bounding per-function custody witnesses by actual cleanup
// holders prevents inert Copy and reference locals from inflating reservations.
pub(crate) fn holder_bound(program: &Program, summaries: &[EffectSet]) -> usize {
    program
        .functions()
        .iter()
        .filter_map(|f| f.as_ordinary())
        .map(|f| function_cleanup_place_holders(program, summaries, f))
        .max()
        .unwrap_or(0)
        + trusted_completion_holder_count(program)
}

// Compute the total number of cleanup-effect-bearing holders across all
// non-primitive ordinary functions in program, plus any active trusted
// completion invocation slot.
pub(crate) fn total_holder_bound(program: &Program, summaries: &[EffectSet]) -> usize {
    program
        .functions()
        .iter()
        .filter_map(|f| f.as_ordinary())
        .map(|f| function_cleanup_place_holders(program, summaries, f))
        .fold(0usize, usize::saturating_add)
        .saturating_add(trusted_completion_holder_count(program))
}

// Compute a deterministic HIR structural upper bound on distinct retirement and
// completion-release witness positions across all non-primitive ordinary
// functions. Only statements and expressions capable of emitting one of the
// nine custody::Kind witness variants contribute:
// - one Kind::Completion slot per non-primitive ordinary function;
// - one Kind::Return slot per Return or propagating (or return) Let statement;
// - one Kind::BareReturn, Kind::Break, or Kind::Continue slot per respective
//   control-transfer statement;
// - two Kind::Fallthrough slots per If or Match statement (one per branch end);
// - one Kind::Iteration slot per While loop body end;
// - one Kind::Replacement slot per Assign whose target local carries cleanup
//   effects;
// - one Kind::CompletionRelease slot per completion TrustedCall expression.
// Inert non-propagating Let bindings, Copy field writes, dereference writes,
// record destructurings, and ordinary calls emit zero cleanup witness sites.
pub(crate) fn site_bound(program: &Program, summaries: &[EffectSet]) -> usize {
    fn expr_completion_calls(program: &Program, expr: &crate::hir::TypedExpr) -> usize {
        use crate::hir::ExprKind;
        match &expr.kind {
            ExprKind::TrustedCall {
                operation,
                arguments,
            } => {
                let is_completion = program
                    .trusted
                    .as_ref()
                    .and_then(|c| c.operation(*operation))
                    .is_some_and(|op| op.class == crate::trusted::OperationClass::Completion);
                arguments
                    .iter()
                    .map(|arg| expr_completion_calls(program, arg))
                    .fold(usize::from(is_completion), usize::saturating_add)
            }
            ExprKind::Call { arguments, .. } => arguments
                .iter()
                .map(|arg| expr_completion_calls(program, arg))
                .fold(0usize, usize::saturating_add),
            ExprKind::ResultConstruct { payload, .. }
            | ExprKind::Unary {
                operand: payload, ..
            } => expr_completion_calls(program, payload),
            ExprKind::RecordConstruct { fields, .. } => fields
                .iter()
                .map(|entry| expr_completion_calls(program, &entry.value))
                .fold(0usize, usize::saturating_add),
            ExprKind::IfValue {
                condition,
                then_value,
                else_value,
            } => expr_completion_calls(program, condition)
                .saturating_add(expr_completion_calls(program, then_value))
                .saturating_add(expr_completion_calls(program, else_value)),
            ExprKind::Binary { left, right, .. } => expr_completion_calls(program, left)
                .saturating_add(expr_completion_calls(program, right)),
            _ => 0,
        }
    }

    fn stmt_sites(
        program: &Program,
        summaries: &[EffectSet],
        stmts: &[crate::hir::ValueStatement],
    ) -> usize {
        use crate::hir::ValueStatement;
        let mut count = 0usize;
        for stmt in stmts {
            match stmt {
                ValueStatement::Let {
                    initializer,
                    propagation,
                    ..
                } => {
                    if propagation.is_some() {
                        count = count.saturating_add(1);
                    }
                    count = count.saturating_add(expr_completion_calls(program, initializer));
                }
                ValueStatement::RecordDestructure { initializer, .. } => {
                    count = count.saturating_add(expr_completion_calls(program, initializer));
                }
                ValueStatement::Assign { local, value, .. } => {
                    if program
                        .locals()
                        .get(local.0)
                        .is_some_and(|decl| is_cleanup_holder_type(program, summaries, decl.ty))
                    {
                        count = count.saturating_add(1);
                    }
                    count = count.saturating_add(expr_completion_calls(program, value));
                }
                ValueStatement::CopyFieldAssign { value, .. }
                | ValueStatement::CopyReferenceFieldAssign { value, .. }
                | ValueStatement::DerefAssign { value, .. } => {
                    count = count.saturating_add(expr_completion_calls(program, value));
                }
                ValueStatement::Return { value, .. } => {
                    count = count
                        .saturating_add(1)
                        .saturating_add(expr_completion_calls(program, value));
                }
                ValueStatement::CallNoValue { arguments, .. }
                | ValueStatement::OnError { arguments, .. } => {
                    for arg in arguments {
                        count = count.saturating_add(expr_completion_calls(program, arg));
                    }
                }
                ValueStatement::If {
                    condition,
                    then_body,
                    else_body,
                    ..
                } => {
                    count = count
                        .saturating_add(2)
                        .saturating_add(expr_completion_calls(program, condition))
                        .saturating_add(stmt_sites(program, summaries, then_body))
                        .saturating_add(stmt_sites(program, summaries, else_body));
                }
                ValueStatement::Match {
                    scrutinee, arms, ..
                } => {
                    count = count
                        .saturating_add(2)
                        .saturating_add(expr_completion_calls(program, scrutinee));
                    for arm in arms {
                        count = count.saturating_add(stmt_sites(program, summaries, &arm.body));
                    }
                }
                ValueStatement::While {
                    condition, body, ..
                } => {
                    count = count
                        .saturating_add(1)
                        .saturating_add(expr_completion_calls(program, condition))
                        .saturating_add(stmt_sites(program, summaries, body));
                }
                ValueStatement::ReturnNoValue { .. }
                | ValueStatement::Break { .. }
                | ValueStatement::Continue { .. } => {
                    count = count.saturating_add(1);
                }
            }
        }
        count
    }

    let mut sites = 0usize;
    for function in program.functions().iter().filter_map(|f| f.as_ordinary()) {
        if program
            .resources
            .operations
            .iter()
            .any(|op| op.function == function.id)
        {
            continue;
        }
        sites =
            sites
                .saturating_add(1)
                .saturating_add(stmt_sites(program, summaries, &function.body));
    }
    sites
        .saturating_add(total_holder_bound(program, summaries))
        .max(1)
}

#[cfg(test)]
thread_local! {
    pub(crate) static FAIL_WITNESS_ALLOCATION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn reserve_output(
    output: &mut Vec<Site>,
    count: usize,
) -> Result<(), crate::hir::resources::PlanError> {
    #[cfg(test)]
    if count > 0 && FAIL_WITNESS_ALLOCATION.with(std::cell::Cell::get) {
        return Err(crate::hir::resources::PlanError::Host(
            "cleanup effect witness allocation",
        ));
    }
    output
        .try_reserve_exact(count)
        .map_err(|_| crate::hir::resources::PlanError::Host("cleanup effect witness allocation"))
}

pub(crate) fn check(program: &Program, sites: &[Site]) -> Result<(), Vec<Diagnostic>> {
    for site in sites {
        let function = program
            .function(site.function)
            .as_ordinary()
            .expect("checked ordinary function");
        if site.effects.is_subset(function.effects.set()) {
            continue;
        }
        let missing = site
            .effects
            .iter()
            .find(|e| !function.effects.set().contains(*e))
            .unwrap();
        if let CleanupType::Resource(id) = site.plan {
            let catalog = program
                .trusted
                .as_ref()
                .filter(|c| c.sensor == id)
                .expect("checked resource cleanup witness");
            return Err(vec![Diagnostic::semantic(site.origin,
                format!("unadmitted effect {} in {}: {:?} cleanup of Sensor derives from its complete canonical release contract (catalog {} row {}; no source declaration)", missing.name(), function.name, site.kind, crate::trusted::CATALOG, catalog.resource.origin.row),
                "admit the canonical cleanup summary at this realization; transferred and protected results remain excluded")]);
        }
        let CleanupType::Record(record_id) = site.plan else {
            unreachable!()
        };
        let record = program.record(record_id);
        fn release_origin(
            program: &Program,
            record: RecordId,
            effect: super::Effect,
            budget: &mut usize,
        ) -> Option<(FunctionId, Span)> {
            if *budget == 0 {
                return None;
            }
            *budget -= 1;
            if let Some(leaf) = program.resources.leaves.iter().find(|l| l.record == record) {
                if leaf.cleanup_effects.contains(effect) {
                    let operation = &program.resources.operations[leaf.release.0];
                    let function = program.function(operation.function).as_ordinary()?;
                    return Some((
                        function.id,
                        function.effects.origin(effect).unwrap_or(function.span),
                    ));
                }
                return None;
            }
            for field in program.record(record).fields.iter().rev() {
                if *budget == 0 {
                    break;
                }
                *budget -= 1;
                if let ValueType::Record(child) = program.field(*field).ty {
                    if let Some(origin) = release_origin(program, child, effect, budget) {
                        return Some(origin);
                    }
                }
            }
            None
        }
        let trace = if let Some((id, origin)) = release_origin(program, record_id, missing, &mut 16)
        {
            format!(
                "release declaration {} at {}:{}",
                program.function(id).name(),
                origin.line,
                origin.column
            )
        } else {
            "canonical type cleanup origin; ancestry truncated at the bounded diagnostic budget"
                .into()
        };
        return Err(vec![Diagnostic::semantic(
            site.origin,
            format!(
                "unadmitted effect {} in {}: {:?} cleanup of {} derives from its complete canonical release contract ({trace}; type declared at {}:{})",
                missing.name(), function.name, site.kind, record.name, record.span.line, record.span.column
            ),
            "admit the canonical cleanup summary at this realization; transferred and protected results remain excluded",
        )]);
    }
    Ok(())
}

#[cfg(test)]
mod issue_284_tests {
    use super::*;
    use crate::bounded::AdmissionLimits;
    use crate::execution::{
        prepare_execution, prepare_execution_with_profile, ErrorKind, ExecutionLimits,
        ExecutionSession,
    };
    use crate::trusted::{Grants, Scenario, Selection};

    // Build Sarah's exact --profile sensor-demo reproducer holding one trusted
    // Sensor resource alongside copy_count Copy Reading bindings (copy_count = 9
    // yields the 14-line reproducer; copy_count = 29 yields the 34-line reproducer).
    fn sensor_demo_with_copy_readings(copy_count: usize) -> String {
        let mut out = String::from(
            "// Minimal sensor-demo reproducer for cleanup effect witness storage over-count
function sample_sum() -> Result<success: Reading, failure: SensorError> effects io {
    let s = sensor_open() or return;
    let v0 = sensor_read(&s) or return;
",
        );
        for idx in 1..copy_count {
            let prev = idx - 1;
            out.push_str(&format!(
                "    let v{idx} = v{prev} + 0;
"
            ));
        }
        let last = copy_count.saturating_sub(1);
        out.push_str(&format!(
            "    return Ok(v{last});
}}
"
        ));
        out
    }

    // Verify that custody::holder_bound, total_holder_bound, and site_bound
    // count only actual cleanup-effect-bearing places and active trusted
    // completion invocation slots (excluding Copy scalars, references, and
    // zero-cleanup-effect records), admitting 14-line, 34-line, and 55-line
    // sensor-demo programs at default 128 MiB limits while still failing closed
    // when working_storage is configured below the true cleanup witness demand.
    #[test]
    fn issue_284_holder_and_site_bounds_exclude_inert_copy_and_reference_places() {
        let selection =
            Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["sample_sum"]).unwrap();
        for (copy_count, expected_lines) in
            [(9usize, 14usize), (29usize, 34usize), (50usize, 55usize)]
        {
            let src = sensor_demo_with_copy_readings(copy_count);
            assert_eq!(src.lines().count(), expected_lines);
            let exec = prepare_execution_with_profile(&src, AdmissionLimits::default(), &selection)
                .unwrap_or_else(|err| {
                    panic!("copy_count={copy_count} failed default sensor-demo admission: {err:?}")
                });

            // Only one Sensor local enters Custody.live, plus one granted
            // sensor_finish Holder::Invocation slot; all Copy Reading locals and
            // propagating Result temporaries are excluded from cleanup holder bounds.
            let summaries = vec![EffectSet::EMPTY; exec.program().records().len()];
            assert_eq!(holder_bound(exec.program(), &summaries), 2);
            assert_eq!(total_holder_bound(exec.program(), &summaries), 2);
            // 1 function completion + 2 propagating Let (or return) + 1 Return
            // + 2 total_holder_bound = 6 bounded cleanup witness sites regardless
            // of how many inert Copy Let bindings are added.
            assert_eq!(site_bound(exec.program(), &summaries), 6);

            let entry = exec.entry("sample_sum").expect("sample_sum entry");
            let mut session = ExecutionSession::new(&exec, entry, ExecutionLimits::default())
                .expect("sensor-demo session");
            let out = session.advance().expect("execute sensor-demo");
            assert_eq!(exec.render_result(out, 256).unwrap(), "Ok(Reading(42))");
        }

        // Pure ordinary programs with many Copy and zero-effect record locals
        // have zero cleanup holders regardless of local variable count.
        let pure_src = "
type Count = range 0..100;
record Pair { a: Count, b: Count }
function compute() -> Count {
    let p1 = Pair { a: 1, b: 2 };
    let p2 = Pair { a: 3, b: 4 };
    let r1 = &p1;
    let c1 = r1.a + p2.b;
    let c2 = c1 + 5;
    return c2;
}
";
        let pure_exec =
            prepare_execution(pure_src, AdmissionLimits::default()).expect("prepare pure program");
        let pure_summaries = vec![EffectSet::EMPTY; pure_exec.program().records().len()];
        assert_eq!(holder_bound(pure_exec.program(), &pure_summaries), 0);
        assert_eq!(total_holder_bound(pure_exec.program(), &pure_summaries), 0);

        // Fail-closed control: shrinking working_storage just above the frontend
        // reservation still deterministically rejects sensor-demo cleanup witness
        // storage without weakening bounded admission.
        let tight_src = "function sample_sum() -> Result<success: Reading, failure: SensorError> effects io { let s = sensor_open() or return; let v = sensor_read(&s) or return; return Ok(v); }";
        let mut low = 1usize;
        let mut high = AdmissionLimits::default().working_storage;
        while low < high {
            let mid = low + (high - low) / 2;
            let probe = prepare_execution_with_profile(
                tight_src,
                AdmissionLimits {
                    working_storage: mid,
                    ..AdmissionLimits::default()
                },
                &selection,
            );
            if matches!(
                probe,
                Err(ref e)
                    if e.kind == ErrorKind::ConfiguredLimit("lexer storage reservation")
                        || e.kind == ErrorKind::ConfiguredLimit("frontend storage reservation")
            ) {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let tight_limits = AdmissionLimits {
            working_storage: low,
            ..AdmissionLimits::default()
        };
        let tight_err = prepare_execution_with_profile(tight_src, tight_limits, &selection)
            .err()
            .expect("tight storage must fail closed on cleanup effect witness storage");
        assert_eq!(
            tight_err.kind,
            ErrorKind::ConfiguredLimit("cleanup effect witness storage")
        );
    }
}
