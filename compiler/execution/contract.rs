//! Bounded views of the existing opaque execution authority. No second IR,
//! ownership solver, native transport or source execution authority is created.
use super::*;
use crate::hir::{ExprKind, TypedExpr};
use crate::mir::{BasicBlockId, Statement, Terminator};
use std::mem::size_of;

/// The versions are one sealed unit: changing a schedule changes the contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schema {
    compiler: &'static str,
    semantic: u32,
    accounting: u32,
    cuts: u32,
    observation: u32,
    replay: u32,
    fuel_unit: u64,
}
impl Schema {
    pub const V1: Self = Self {
        compiler: env!("CARGO_PKG_VERSION"),
        semantic: 1,
        accounting: 1,
        cuts: 1,
        observation: 1,
        replay: 1,
        fuel_unit: 1,
    };
    pub(crate) fn validate(self) -> Result<(), ExecutionError> {
        if self != Self::V1 {
            return Err(ExecutionError::integrity(
                "unsupported execution contract schema",
            ));
        }
        Ok(())
    }
    pub(crate) fn fuel_unit(self) -> u64 {
        self.fuel_unit
    }
}

/// Explicit abstract compatibility quantities from the reference interpreter
/// build. A future engine consumes these sealed integers, never its own layout.
/// Capturing the reference geometry does not select a native ABI or target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedule {
    pub(super) machine: [usize; 8],
    pub(super) cleanup: [usize; 9],
    pub(super) results: [usize; 5],
    pub(super) temporaries: [usize; 4],
    pub(super) trusted: [usize; 8],
    pub(super) observation: [usize; 2],
    pub(super) comparison: [usize; 8],
    pub(super) extraction: [usize; 4],
}
impl Schedule {
    pub(crate) fn reference() -> Self {
        machine::compatibility_schedule()
    }
    pub(crate) fn validate(self) -> Result<(), ExecutionError> {
        self.validate_with(|actual, expected| Ok(actual == expected))
    }
    fn validate_with(
        &self,
        equal: impl FnOnce(&Self, &Self) -> Result<bool, ExecutionError>,
    ) -> Result<(), ExecutionError> {
        if equal(self, &Self::reference())? {
            Ok(())
        } else {
            Err(ExecutionError::integrity(
                "execution compatibility schedule mismatch",
            ))
        }
    }
    pub fn quantities(&self) -> impl Iterator<Item = usize> + '_ {
        self.quantity_rows().copied()
    }
    fn quantity_rows(&self) -> impl Iterator<Item = &usize> {
        self.machine
            .iter()
            .chain(&self.cleanup)
            .chain(&self.results)
            .chain(&self.temporaries)
            .chain(&self.trusted)
            .chain(&self.observation)
            .chain(&self.comparison)
            .chain(&self.extraction)
    }
}

/// Domains remain distinct even when they share a byte/step representation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    Preparation,
    LogicalExecution,
    BackendProduction,
    PhysicalEngine,
    Observation,
    AuthorityAudit,
    Presentation,
}

/// A separately admitted extraction budget, never an ordinary execution limit.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub nodes: usize,
    pub work: usize,
    pub storage: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            nodes: 16_384,
            work: 1_000_000,
            storage: 4_194_304,
        }
    }
}

/// Static identities remain exact under the same approved compilation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Statement,
    Terminator,
    Expression,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub function: FunctionId,
    pub block: BasicBlockId,
    pub statement: usize,
    pub ordinal: usize,
    pub role: Role,
    pub origin: Span,
}

/// Only extraction from a checked executable can create this borrowed view.
/// The executable, its plans, witnesses and trusted contracts remain immutable.
pub struct Contract<'a> {
    pub(super) executable: &'a CheckedExecutable,
    schema: Schema,
    schedule: Schedule,
    entry: FunctionId,
    functions: Vec<FunctionId>,
    sites: Vec<Site>,
    // Private lookup keys only. Addresses never enter semantic comparison;
    // runtime operands are projected to their exact approved static ordinal.
    expressions: Vec<(&'a TypedExpr, usize)>,
    limits: Limits,
}

// Extraction's existing local limits remain intact. Native N1 additionally
// debits its owner for the actual visits and allocations in this path.
trait ExtractionMeter {
    fn entry(
        &self,
        executable: &CheckedExecutable,
        entry: FunctionId,
    ) -> Result<(), ExecutionError>;
    fn work(&self, amount: usize) -> Result<(), ExecutionError>;
    fn same_schedule(
        &self,
        actual: &Schedule,
        expected: &Schedule,
    ) -> Result<bool, ExecutionError> {
        Ok(actual == expected)
    }
    fn reserve<T>(
        &mut self,
        vector: &mut Vec<T>,
        additional: usize,
        label: &'static str,
    ) -> Result<(), ExecutionError>;
    fn validate_executable(&self, executable: &CheckedExecutable) -> Result<(), ExecutionError>;
}
struct OrdinaryExtraction;
impl ExtractionMeter for OrdinaryExtraction {
    fn entry(
        &self,
        executable: &CheckedExecutable,
        entry: FunctionId,
    ) -> Result<(), ExecutionError> {
        checked_entry(executable, entry, ExecutionLimits::default())
    }
    fn work(&self, _: usize) -> Result<(), ExecutionError> {
        Ok(())
    }
    fn reserve<T>(
        &mut self,
        vector: &mut Vec<T>,
        additional: usize,
        label: &'static str,
    ) -> Result<(), ExecutionError> {
        vector
            .try_reserve_exact(additional)
            .map_err(|_| ExecutionError::new(ErrorKind::Host(label), START))
    }
    fn validate_executable(&self, executable: &CheckedExecutable) -> Result<(), ExecutionError> {
        executable.validate()
    }
}

#[cfg(test)]
struct NativeExtraction<'s, 'f, 'c, 'd> {
    attempt: &'s super::native::Attempt<'f>,
    cleanup: &'c mut super::native::CleanupScope<'d, 'f>,
}
#[cfg(test)]
impl ExtractionMeter for NativeExtraction<'_, '_, '_, '_> {
    fn entry(
        &self,
        executable: &CheckedExecutable,
        entry: FunctionId,
    ) -> Result<(), ExecutionError> {
        super::checked_entry_from_prepared_fixture(
            executable,
            entry,
            ExecutionLimits::default(),
            self.attempt,
        )
    }
    fn work(&self, amount: usize) -> Result<(), ExecutionError> {
        self.attempt.work(amount)
    }
    fn same_schedule(
        &self,
        actual: &Schedule,
        expected: &Schedule,
    ) -> Result<bool, ExecutionError> {
        for (actual, expected) in actual.quantity_rows().zip(expected.quantity_rows()) {
            self.work(1)?;
            if actual != expected {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn reserve<T>(
        &mut self,
        vector: &mut Vec<T>,
        additional: usize,
        _: &'static str,
    ) -> Result<(), ExecutionError> {
        // All Contract vectors contain Copy elements. One charged release per
        // allocation is reserved before the allocator sees the request.
        self.cleanup.reserve_allocation(1)?;
        self.attempt.reserve_vec(vector, additional, self.cleanup)
    }
    fn validate_executable(&self, executable: &CheckedExecutable) -> Result<(), ExecutionError> {
        // Fixture::prepare calls seal_in_domain, which validates this exact
        // executable before retaining it. No mutable accessor exists.
        self.attempt.require_executable(executable)?;
        self.attempt.work(1)
    }
}
pub(super) fn compatibility_shapes() -> [usize; 4] {
    [
        size_of::<Site>(),
        size_of::<FunctionId>(),
        size_of::<(usize, usize)>(),
        size_of::<Contract<'_>>(),
    ]
}
impl<'a> Contract<'a> {
    pub fn extract(
        executable: &'a CheckedExecutable,
        entry: FunctionId,
        limits: Limits,
    ) -> Result<Self, ExecutionError> {
        Self::extract_with(executable, entry, limits, &mut OrdinaryExtraction)
    }
    #[cfg(test)]
    pub(in crate::execution) fn extract_for_native(
        executable: &'a CheckedExecutable,
        entry: FunctionId,
        limits: Limits,
        attempt: &super::native::Attempt<'a>,
        cleanup: &mut super::native::CleanupScope<'_, 'a>,
    ) -> Result<Self, ExecutionError> {
        cleanup.require_attempt(attempt)?;
        attempt.require_executable(executable)?;
        if entry != attempt.root() {
            return Err(ExecutionError::integrity("N1 contract attempt association"));
        }
        Self::extract_with(
            executable,
            entry,
            limits,
            &mut NativeExtraction { attempt, cleanup },
        )
        .map_err(|error| attempt.fail(error))
    }
    fn extract_with<M: ExtractionMeter>(
        executable: &'a CheckedExecutable,
        entry: FunctionId,
        limits: Limits,
        meter: &mut M,
    ) -> Result<Self, ExecutionError> {
        // Preserve the original canonical/approval and public-entry boundaries.
        meter.entry(executable, entry)?;
        if limits.nodes == 0
            || limits.nodes > 65_536
            || limits.work == 0
            || limits.work > 100_000_000
            || limits.storage == 0
            || limits.storage > 67_108_864
        {
            return Err(ResourceFailure::limit("contract extraction override", START).into());
        }
        let units = &executable.approval.schedule.extraction;
        let mut row_units = 0;
        for unit in &units[..3] {
            meter.work(1)?;
            row_units += unit;
        }
        meter.work(1)?;
        let contract_units = units[3];
        let bytes = limits
            .nodes
            .checked_mul(row_units)
            .and_then(|n| n.checked_mul(2))
            .and_then(|n| n.checked_add(2 * contract_units))
            .ok_or_else(|| ExecutionError::integrity("contract storage overflow"))?;
        if bytes > limits.storage {
            return Err(ResourceFailure::limit("contract extraction storage", START).into());
        }
        let mut contract = Self {
            executable,
            schema: executable.approval.schema,
            schedule: executable.approval.schedule,
            entry,
            functions: Vec::new(),
            sites: Vec::new(),
            expressions: Vec::new(),
            limits,
        };
        meter.reserve(
            &mut contract.functions,
            limits.nodes,
            "contract closure allocation",
        )?;
        meter.reserve(
            &mut contract.sites,
            limits.nodes,
            "contract site allocation",
        )?;
        meter.reserve(
            &mut contract.expressions,
            limits.nodes,
            "contract operand index allocation",
        )?;
        contract.functions.push(entry);
        let mut work = limits.work;
        let mut cursor = 0;
        // One visited entry per canonical function, even with recursive calls.
        while cursor < contract.functions.len() {
            meter.work(1)?;
            let function = contract.functions[cursor];
            let definition = executable.function_with_work(function, || meter.work(1))?;
            for (block, body) in definition.blocks() {
                meter.work(1)?;
                for (index, statement) in body.statements().iter().enumerate() {
                    contract.add(
                        (function, block),
                        index,
                        Role::Statement,
                        || statement_span(statement),
                        &mut work,
                        meter,
                    )?;
                    match statement {
                        Statement::CallNoValue {
                            function: callee,
                            arguments,
                            ..
                        } => {
                            contract.call(*callee, &mut work, meter)?;
                            for argument in arguments {
                                contract.expression(
                                    function, block, index, argument, &mut work, meter,
                                )?;
                            }
                        }
                        Statement::Let {
                            initializer: value, ..
                        }
                        | Statement::Assign { value, .. }
                        | Statement::ReplaceOwned { value, .. }
                        | Statement::CopyFieldAssign { value, .. }
                        | Statement::CopyReferenceFieldAssign { value, .. }
                        | Statement::DerefAssign { value, .. } => {
                            contract.expression(function, block, index, value, &mut work, meter)?;
                        }
                        Statement::BindResult { .. } => {}
                    }
                }
                let index = body.statements().len();
                let origin = executable
                    .origin_with_work(function, block, || meter.work(1))?
                    .span;
                contract.add(
                    (function, block),
                    index,
                    Role::Terminator,
                    || origin,
                    &mut work,
                    meter,
                )?;
                match body.terminator() {
                    Terminator::Return { value }
                    | Terminator::Branch {
                        condition: value, ..
                    }
                    | Terminator::Match {
                        scrutinee: value, ..
                    }
                    | Terminator::Propagate {
                        initializer: value, ..
                    } => {
                        contract.expression(function, block, index, value, &mut work, meter)?;
                    }
                    _ => {}
                }
            }
            cursor += 1;
        }
        Ok(contract)
    }
    pub fn schema(&self) -> Schema {
        self.schema
    }
    pub fn schedule(&self) -> Schedule {
        self.schedule
    }
    pub fn entry(&self) -> FunctionId {
        self.entry
    }
    pub fn functions(&self) -> &[FunctionId] {
        &self.functions
    }
    pub fn sites(&self) -> &[Site] {
        &self.sites
    }
    pub(crate) fn expressions(&self) -> &[(&'a TypedExpr, usize)] {
        &self.expressions
    }
    /// Identity comparison does not equate independent source compilations.
    pub fn same_approval(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.executable.approval, &other.executable.approval)
            && self.schema == other.schema
    }
    pub fn validate(&self) -> Result<(), ExecutionError> {
        self.validate_with(&mut OrdinaryExtraction)
    }
    #[cfg(test)]
    pub(in crate::execution) fn validate_for_native(
        &self,
        attempt: &super::native::Attempt<'a>,
        cleanup: &mut super::native::CleanupScope<'_, 'a>,
    ) -> Result<(), ExecutionError> {
        cleanup.require_attempt(attempt)?;
        attempt.require_executable(self.executable)?;
        if self.entry != attempt.root() {
            return Err(ExecutionError::integrity("N1 contract attempt association"));
        }
        // Validation re-extracts a temporary expected Contract. Its vectors
        // die before the unit-returning scope exits; the attempt reconciles
        // them separately from the admitted Contract still live with caller.
        // SAFETY: validate_with returns no owned value. Its expected Contract,
        // including a partial extraction on error, is destroyed before this
        // closure returns and the temporary scope can release its vectors.
        unsafe {
            attempt.with_temporary_scope(|temporary_cleanup| {
                self.validate_with(&mut NativeExtraction {
                    attempt,
                    cleanup: temporary_cleanup,
                })
            })
        }
    }
    fn validate_with<M: ExtractionMeter>(&self, meter: &mut M) -> Result<(), ExecutionError> {
        meter.work(1)?;
        self.schema.validate()?;
        meter.work(1)?;
        self.schedule
            .validate_with(|actual, expected| meter.same_schedule(actual, expected))?;
        meter.validate_executable(self.executable)?;
        let expected = Self::extract_with(self.executable, self.entry, self.limits, meter)?;
        self.validate_correspondence(&expected, meter)
    }
    fn validate_correspondence(
        &self,
        expected: &Self,
        meter: &impl ExtractionMeter,
    ) -> Result<(), ExecutionError> {
        meter.work(1)?;
        if self.schema != self.executable.approval.schema
            || !meter.same_schedule(&self.schedule, &self.executable.approval.schedule)?
            || !Self::compare_rows(&self.functions, &expected.functions, meter, PartialEq::eq)?
            || !Self::compare_rows(&self.sites, &expected.sites, meter, PartialEq::eq)?
            || !Self::compare_rows(
                &self.expressions,
                &expected.expressions,
                meter,
                |(a, i), (b, j)| std::ptr::eq(*a, *b) && i == j,
            )?
        {
            return Err(ExecutionError::integrity(
                "execution contract correspondence",
            ));
        }
        Ok(())
    }
    fn compare_rows<T>(
        actual: &[T],
        expected: &[T],
        meter: &impl ExtractionMeter,
        equal: impl Fn(&T, &T) -> bool,
    ) -> Result<bool, ExecutionError> {
        if actual.len() != expected.len() {
            return Ok(false);
        }
        for (actual, expected) in actual.iter().zip(expected) {
            meter.work(1)?;
            if !equal(actual, expected) {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn spend<M: ExtractionMeter>(work: &mut usize, meter: &mut M) -> Result<(), ExecutionError> {
        meter.work(1)?;
        *work = work.checked_sub(1).ok_or_else(|| {
            ExecutionError::from(ResourceFailure::limit("contract extraction work", START))
        })?;
        Ok(())
    }
    fn call<M: ExtractionMeter>(
        &mut self,
        function: FunctionId,
        work: &mut usize,
        meter: &mut M,
    ) -> Result<(), ExecutionError> {
        for id in &self.functions {
            Self::spend(work, meter)?;
            if *id == function {
                return Ok(());
            }
        }
        if self.functions.len() == self.limits.nodes {
            return Err(ResourceFailure::limit("contract closure nodes", START).into());
        }
        self.executable
            .function_with_work(function, || meter.work(1))?;
        self.functions.push(function);
        Ok(())
    }
    fn add(
        &mut self,
        location: (FunctionId, BasicBlockId),
        statement: usize,
        role: Role,
        origin: impl FnOnce() -> Span,
        work: &mut usize,
        meter: &mut impl ExtractionMeter,
    ) -> Result<(), ExecutionError> {
        Self::spend(work, meter)?;
        let origin = origin();
        if self.sites.len() == self.limits.nodes {
            return Err(ResourceFailure::limit("contract site nodes", origin).into());
        }
        self.sites.push(Site {
            function: location.0,
            block: location.1,
            statement,
            ordinal: self.sites.len(),
            role,
            origin,
        });
        Ok(())
    }
    fn expression(
        &mut self,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        value: &'a TypedExpr,
        work: &mut usize,
        meter: &mut impl ExtractionMeter,
    ) -> Result<(), ExecutionError> {
        self.add(
            (function, block),
            statement,
            Role::Expression,
            || value.span,
            work,
            meter,
        )?;
        self.expressions.push((value, self.sites.len() - 1));
        // Executable shape validation already bounded expression depth.
        match &value.kind {
            ExprKind::Call {
                function: callee,
                arguments,
            } => {
                self.call(*callee, work, meter)?;
                for child in arguments {
                    self.expression(function, block, statement, child, work, meter)?;
                }
            }
            ExprKind::TrustedCall { arguments, .. } => {
                for child in arguments {
                    self.expression(function, block, statement, child, work, meter)?;
                }
            }
            ExprKind::RecordConstruct { fields, .. } => {
                for child in fields {
                    meter.work(1)?;
                    self.expression(function, block, statement, &child.value, work, meter)?;
                }
            }
            ExprKind::ResultConstruct { payload, .. }
            | ExprKind::Unary {
                operand: payload, ..
            } => {
                self.expression(function, block, statement, payload, work, meter)?;
            }
            ExprKind::Binary { left, right, .. } => {
                self.expression(function, block, statement, left, work, meter)?;
                self.expression(function, block, statement, right, work, meter)?;
            }
            _ => {}
        }
        Ok(())
    }
}

pub(super) fn statement_span(statement: &Statement) -> Span {
    match statement {
        Statement::BindResult { match_origin, .. } => *match_origin,
        Statement::CallNoValue { span, .. }
        | Statement::CopyReferenceFieldAssign { span, .. }
        | Statement::CopyFieldAssign { span, .. }
        | Statement::Assign { span, .. }
        | Statement::ReplaceOwned { span, .. }
        | Statement::Let { span, .. }
        | Statement::DerefAssign { span, .. } => *span,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatibility_schedule_is_sealed_and_independent_mutation_rejects() {
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let mut c = Contract::extract(&e, e.entry("demo").unwrap(), Limits::default()).unwrap();
        assert_eq!(c.schedule().quantities().count(), 48);
        assert!(c.schedule().quantities().all(|n| n > 0));
        c.schedule.machine[2] += 1;
        assert!(matches!(
            c.validate().unwrap_err().kind,
            ErrorKind::Integrity(_)
        ));
    }

    #[test]
    fn schema_is_consumed_before_execution_and_cannot_change_fuel() {
        let mut e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let mut schema = e.approval.schema;
        schema.fuel_unit = 0;
        let approval = Rc::new(Approval {
            schema,
            schedule: e.approval.schedule,
            outcomes: e.approval.outcomes.clone(),
            program: e.approval.program.clone(),
            cleanup_sites: e.approval.cleanup_sites.clone(),
            domain: e.approval.domain.clone(),
            trusted: e.approval.trusted.clone(),
        });
        e.approval = approval.clone();
        e.mir_approval = approval.clone();
        e.origin_approval = approval;
        assert!(matches!(
            execute(&e, e.entry("demo").unwrap(), ExecutionLimits::default())
                .unwrap_err()
                .kind,
            ErrorKind::Integrity(_)
        ));
    }

    #[test]
    fn logical_fuel_neighbors_and_extraction_storage_are_separate() {
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let entry = e.entry("demo").unwrap();
        assert_eq!(
            execute(
                &e,
                entry,
                ExecutionLimits {
                    steps: 3,
                    ..ExecutionLimits::default()
                }
            )
            .unwrap(),
            ExecutionResult::Value(RuntimeValue::Bool(true))
        );
        assert_eq!(
            execute(
                &e,
                entry,
                ExecutionLimits {
                    steps: 2,
                    ..ExecutionLimits::default()
                }
            )
            .unwrap_err()
            .kind,
            ErrorKind::ConfiguredLimit("steps")
        );
        let limits = Limits {
            nodes: 2,
            work: 100,
            storage: 2
                * (size_of::<Site>() + size_of::<FunctionId>() + size_of::<(usize, usize)>())
                * 2
                + 2 * size_of::<Contract<'_>>(),
        };
        Contract::extract(&e, entry, limits)
            .unwrap()
            .validate()
            .unwrap();
        assert!(matches!(
            Contract::extract(
                &e,
                entry,
                Limits {
                    storage: limits.storage - 1,
                    ..limits
                }
            )
            .err()
            .unwrap()
            .kind,
            ErrorKind::ConfiguredLimit("contract extraction storage")
        ));
        assert_eq!(
            execute(&e, entry, ExecutionLimits::default()).unwrap(),
            ExecutionResult::Value(RuntimeValue::Bool(true))
        );
    }

    #[test]
    fn ordinary_empty_effect_closure_is_real_and_recursion_is_finite() {
        let e = prepare_execution(
            "fn first(){second();}fn second(){first();}fn demo(){first();}",
            AdmissionLimits::default(),
        )
        .unwrap();
        let contract = Contract::extract(&e, e.entry("demo").unwrap(), Limits::default()).unwrap();
        assert_eq!(
            contract.functions(),
            &[FunctionId(2), FunctionId(0), FunctionId(1)]
        );
        assert_eq!(contract.sites().len(), 6);
        contract.validate().unwrap();
    }

    #[test]
    fn source_similarity_cannot_replace_opaque_approval() {
        let a =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let b =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let first = Contract::extract(&a, a.entry("demo").unwrap(), Limits::default()).unwrap();
        let second = Contract::extract(&b, b.entry("demo").unwrap(), Limits::default()).unwrap();
        assert!(!first.same_approval(&second));
        assert!(first.same_approval(&first));
    }

    #[test]
    fn independent_contract_schema_site_and_closure_mutations_reject() {
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        for mutation in 0..4 {
            let mut c = Contract::extract(&e, e.entry("demo").unwrap(), Limits::default()).unwrap();
            match mutation {
                0 => c.schema.accounting += 1,
                1 => c.sites[0].origin.start += 1,
                2 => c.sites.pop().map(|_| ()).unwrap(),
                _ => c.functions.clear(),
            }
            assert!(c.validate().is_err());
        }
    }

    #[test]
    fn extraction_limits_never_change_the_ordinary_result() {
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        assert!(Contract::extract(
            &e,
            e.entry("demo").unwrap(),
            Limits {
                work: 1,
                ..Limits::default()
            }
        )
        .is_err());
        assert_eq!(
            execute(&e, e.entry("demo").unwrap(), ExecutionLimits::default()).unwrap(),
            ExecutionResult::Value(RuntimeValue::Bool(true))
        );
    }
}
