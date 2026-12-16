//! Accounted, color-free nominal occurrence and path prefix.
//!
//! This is an exact census of the approved *nominal* source walk. It is not an
//! event trace, a configured-stop census, a failure-suffix proof, or authority
//! to assign generations, holds, colors, or replay work identifiers.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_facts::{ColorFreeFact, FactKind};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanFunction, PlanOperation, PlanRole};
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, FunctionId, TypedExpr};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Statement, Terminator};

const MAX_OPERATIONS: usize = 64;
const COMPUTE_ITERATIONS: usize = 64;

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 accounted nominal census")
}

fn same<T: PartialEq>(
    attempt: &Attempt<'_>,
    actual: &T,
    expected: &T,
) -> Result<bool, ExecutionError> {
    attempt.work(1)?;
    Ok(actual == expected)
}

/// One exact nominal static-site multiplicity. Zero-reach sites remain in the
/// table: short's skipped RHS and its callee are not deleted from the closure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NominalCount {
    pub(super) operation: u32,
    pub(super) function: FunctionId,
    pub(super) block: BasicBlockId,
    pub(super) statement: usize,
    pub(super) role: PlanRole,
    pub(super) contract_site: Option<usize>,
    pub(super) origin: Span,
    pub(super) reached: u32,
    pub(super) completed: u32,
}

/// A selected color-free branch path, without a slot or generation identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ComputeDecision {
    pub(super) iteration: u32,
    pub(super) before_x: i64,
    pub(super) before_left: i64,
    pub(super) next: i64,
    pub(super) inner_true: bool,
    pub(super) after_x: i64,
    pub(super) after_left: i64,
    pub(super) selected_inner: BasicBlockId,
}

/// Conservative capacity columns are distinct from exact nominal counts.
/// `event_envelope` is the frozen conservative event contribution, never an
/// assertion about exact trace length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct NominalTotals {
    pub(super) entries: u32,
    pub(super) statements: u32,
    pub(super) terminators: u32,
    pub(super) expressions: u32,
    pub(super) reached: u32,
    pub(super) completed: u32,
    pub(super) conservative_complete: u32,
    pub(super) event_envelope: u32,
}

/// This owner never escapes the unit-returning private construction scope.
pub(super) struct NominalCensus {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) rows: Vec<NominalCount>,
    pub(super) decisions: Vec<ComputeDecision>,
    pub(super) totals: NominalTotals,
}

impl NominalCensus {
    fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        // Compare all association keys before touching either account. A
        // foreign candidate must not poison its caller or its true owner.
        if self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || self.executable != admitted.contract().executable
        {
            return Err(ExecutionError::integrity("N1 foreign nominal census"));
        }
        Ok(())
    }
}

fn expected_totals(root: FunctionId) -> Result<NominalTotals, ExecutionError> {
    let (reached, completed, conservative_complete, event_envelope) = match root.0 {
        2 => (1_675, 1_675, 1_675, 15_266),
        3 => (18, 12, 14, 160),
        4 => (4, 4, 4, 44),
        6 => (8, 5, 6, 69),
        _ => return Err(mismatch()),
    };
    Ok(NominalTotals {
        reached,
        completed,
        conservative_complete,
        event_envelope,
        ..NominalTotals::default()
    })
}

fn add_count(
    totals: &mut NominalTotals,
    role: PlanRole,
    reached: u32,
    completed: u32,
) -> Result<(), ExecutionError> {
    if completed > reached {
        return Err(mismatch());
    }
    let category = match role {
        PlanRole::Entry => &mut totals.entries,
        PlanRole::Statement => &mut totals.statements,
        PlanRole::Terminator => &mut totals.terminators,
        PlanRole::Expression => &mut totals.expressions,
    };
    *category = category.checked_add(reached).ok_or_else(mismatch)?;
    totals.reached = totals.reached.checked_add(reached).ok_or_else(mismatch)?;
    totals.completed = totals
        .completed
        .checked_add(completed)
        .ok_or_else(mismatch)?;
    Ok(())
}

fn check_totals(root: FunctionId, observed: NominalTotals) -> Result<(), ExecutionError> {
    let expected = expected_totals(root)?;
    if (observed.reached, observed.completed) != (expected.reached, expected.completed) {
        return Err(mismatch());
    }
    if root.0 == 2
        && (
            observed.entries,
            observed.statements,
            observed.terminators,
            observed.expressions,
        ) != (66, 193, 324, 1_092)
    {
        return Err(mismatch());
    }
    Ok(())
}

fn source_number(
    attempt: &Attempt<'_>,
    facts: &[ColorFreeFact],
    function: usize,
    block: usize,
    formed: bool,
    ordinal: Option<u8>,
) -> Result<i64, ExecutionError> {
    let mut found = None;
    for fact in facts {
        if !same(attempt, &fact.function.0, &function)?
            || !same(attempt, &fact.block.0, &block)?
            || (ordinal.is_some() && !same(attempt, &fact.operand_ordinal, &ordinal)?)
        {
            continue;
        }
        attempt.work(1)?;
        let number = match fact.kind {
            FactKind::FormedRangeLiteral(value) if formed => Some(value),
            FactKind::IntegerLiteral(value) if !formed => Some(value),
            _ => None,
        };
        if let Some(number) = number {
            if found.replace(number).is_some() {
                return Err(mismatch());
            }
        }
    }
    found.ok_or_else(mismatch)
}

/// Producer input is the checked color-free fact table. The checker below
/// parses retained original MIR, without invoking this fact lookup or the
/// producer's recurrence routine.
fn candidate_compute_inputs(
    attempt: &Attempt<'_>,
    functions: &[PlanFunction],
    facts: &[ColorFreeFact],
) -> Result<[i64; 7], ExecutionError> {
    let mut root = None;
    for function in functions {
        attempt.work(1)?;
        if function.id == FunctionId(2) && root.replace(function).is_some() {
            return Err(mismatch());
        }
    }
    let root = root.ok_or_else(mismatch)?;
    if root.entry != BasicBlockId(0) || root.blocks.len() != 7 {
        return Err(mismatch());
    }
    for (index, block) in root.blocks.iter().enumerate() {
        attempt.work(1)?;
        if block.id != BasicBlockId(index) {
            return Err(mismatch());
        }
    }
    let matches_edge = |block: usize, expected: Terminator| -> Result<bool, ExecutionError> {
        attempt.work(1)?;
        Ok(root.blocks[block].terminator == expected)
    };
    if !matches_edge(
        0,
        Terminator::Goto {
            target: BasicBlockId(1),
        },
    )? || !matches_edge(
        4,
        Terminator::Goto {
            target: BasicBlockId(6),
        },
    )? || !matches_edge(
        5,
        Terminator::Goto {
            target: BasicBlockId(6),
        },
    )? || !matches_edge(
        6,
        Terminator::Goto {
            target: BasicBlockId(1),
        },
    )? {
        return Err(mismatch());
    }
    attempt.work(1)?;
    if !matches!(
        &root.blocks[1].terminator,
        Terminator::Branch {
            then_target: BasicBlockId(2),
            else_target: BasicBlockId(3),
            ..
        }
    ) {
        return Err(mismatch());
    }
    attempt.work(1)?;
    if !matches!(
        &root.blocks[2].terminator,
        Terminator::Branch {
            then_target: BasicBlockId(4),
            else_target: BasicBlockId(5),
            ..
        }
    ) {
        return Err(mismatch());
    }
    attempt.work(1)?;
    if !matches!(&root.blocks[3].terminator, Terminator::Return { .. }) {
        return Err(mismatch());
    }
    let constants = [
        source_number(attempt, facts, 2, 1, false, None)?,
        source_number(attempt, facts, 2, 2, false, None)?,
        source_number(attempt, facts, 2, 5, false, None)?,
        source_number(attempt, facts, 2, 6, false, None)?,
        source_number(attempt, facts, 0, 0, true, Some(0))?,
        source_number(attempt, facts, 0, 0, true, Some(1))?,
        source_number(attempt, facts, 1, 0, false, None)?,
    ];
    if constants != [1, 16, 1, 1, 64, 10, -3] {
        return Err(mismatch());
    }
    Ok(constants)
}

fn candidate_terminal(
    attempt: &Attempt<'_>,
    facts: &[ColorFreeFact],
    fact: &ColorFreeFact,
) -> Result<bool, ExecutionError> {
    let parent_is_return = match fact.parent_operation {
        Some(index) => {
            attempt.work(1)?;
            let parent = facts.get(index as usize).ok_or_else(mismatch)?;
            same(attempt, &parent.function, &fact.function)?
                && same(attempt, &parent.role, &PlanRole::Terminator)?
                && same(attempt, &parent.kind, &FactKind::Return)?
        }
        None => false,
    };
    let noncomplete = if same(attempt, &fact.root, &FunctionId(3))? {
        if same(attempt, &fact.function, &FunctionId(3))? {
            same(attempt, &fact.role, &PlanRole::Entry)?
                || same(attempt, &fact.kind, &FactKind::Return)?
                || (parent_is_return
                    && same(
                        attempt,
                        &fact.kind,
                        &(FactKind::Call {
                            callee: FunctionId(1),
                            arguments: 1,
                        }),
                    )?)
        } else if same(attempt, &fact.function, &FunctionId(1))? {
            same(attempt, &fact.role, &PlanRole::Entry)?
                || same(attempt, &fact.kind, &FactKind::Return)?
                || (parent_is_return
                    && same(
                        attempt,
                        &fact.kind,
                        &(FactKind::Binary {
                            op: BinaryOp::Subtract,
                        }),
                    )?)
        } else {
            false
        }
    } else if same(attempt, &fact.root, &FunctionId(6))?
        && same(attempt, &fact.function, &FunctionId(6))?
    {
        same(attempt, &fact.role, &PlanRole::Entry)?
            || same(attempt, &fact.kind, &FactKind::Return)?
            || (parent_is_return
                && same(
                    attempt,
                    &fact.kind,
                    &(FactKind::Binary {
                        op: BinaryOp::Subtract,
                    }),
                )?)
    } else {
        false
    };
    Ok(noncomplete)
}

fn short_skipped(
    attempt: &Attempt<'_>,
    facts: &[ColorFreeFact],
    fact: &ColorFreeFact,
) -> Result<bool, ExecutionError> {
    let short = same(attempt, &fact.root, &FunctionId(4))?;
    let callee = same(attempt, &fact.function, &FunctionId(1))?;
    if !short || callee {
        return Ok(short && callee);
    }
    let mut current = fact;
    for _ in 0..MAX_OPERATIONS {
        attempt.work(1)?;
        let Some(index) = current.parent_operation else {
            return Ok(false);
        };
        let parent = facts.get(index as usize).ok_or_else(mismatch)?;
        if same(
            attempt,
            &parent.kind,
            &(FactKind::Binary { op: BinaryOp::And }),
        )? && same(attempt, &current.operand_ordinal, &Some(1))?
        {
            return Ok(true);
        }
        current = parent;
    }
    Err(mismatch())
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    facts: &[ColorFreeFact],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<NominalCensus, ExecutionError> {
    let attempt = admitted.attempt();
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    if admitted.contract().entry() != attempt.root() {
        return Err(ExecutionError::integrity("N1 foreign nominal root"));
    }
    build_inner(admitted, functions, operations, facts, cleanup)
        .map_err(|error| attempt.fail(error))
}

fn build_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    facts: &[ColorFreeFact],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<NominalCensus, ExecutionError> {
    let attempt = admitted.attempt();
    let root = attempt.root();
    let count = admitted
        .contract()
        .functions()
        .len()
        .checked_add(admitted.contract().sites().len())
        .filter(|&n| n <= MAX_OPERATIONS && n == operations.len() && n == facts.len())
        .ok_or_else(mismatch)?;
    let mut decisions = Vec::new();
    let mut visits = [0_u32; 7];
    if root == FunctionId(2) {
        let [minimum, threshold, else_delta, left_delta, initial_left, initial_x, step_delta] =
            candidate_compute_inputs(attempt, functions, facts)?;
        cleanup.reserve_allocation(1)?;
        attempt.reserve_vec(&mut decisions, COMPUTE_ITERATIONS, cleanup)?;
        let (mut x, mut left) = (i128::from(initial_x), i128::from(initial_left));
        for iteration in 0..COMPUTE_ITERATIONS {
            attempt.work(1)?;
            if left < i128::from(minimum) {
                return Err(mismatch());
            }
            let next = x.checked_sub(i128::from(step_delta)).ok_or_else(mismatch)?;
            let inner_true = next <= i128::from(threshold);
            let after_x = if inner_true {
                next
            } else {
                next.checked_sub(i128::from(else_delta))
                    .ok_or_else(mismatch)?
            };
            let after_left = left
                .checked_sub(i128::from(left_delta))
                .ok_or_else(mismatch)?;
            if !(0..=1000).contains(&next)
                || !(0..=1000).contains(&after_x)
                || !(0..=64).contains(&after_left)
            {
                return Err(mismatch());
            }
            decisions.push(ComputeDecision {
                iteration: u32::try_from(iteration).map_err(|_| mismatch())?,
                before_x: i64::try_from(x).map_err(|_| mismatch())?,
                before_left: i64::try_from(left).map_err(|_| mismatch())?,
                next: i64::try_from(next).map_err(|_| mismatch())?,
                inner_true,
                after_x: i64::try_from(after_x).map_err(|_| mismatch())?,
                after_left: i64::try_from(after_left).map_err(|_| mismatch())?,
                selected_inner: BasicBlockId(if inner_true { 4 } else { 5 }),
            });
            x = after_x;
            left = after_left;
        }
        if left >= i128::from(minimum) {
            return Err(mismatch());
        }
        let mut true_count = 0_u32;
        for decision in &decisions {
            attempt.work(1)?;
            true_count = true_count
                .checked_add(u32::from(decision.inner_true))
                .ok_or_else(mismatch)?;
        }
        if true_count != 2 {
            return Err(mismatch());
        }
        visits = [1, 65, 64, 1, 2, 62, 64];
    }
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, count, cleanup)?;
    let mut totals = expected_totals(root)?;
    totals.entries = 0;
    totals.statements = 0;
    totals.terminators = 0;
    totals.expressions = 0;
    totals.reached = 0;
    totals.completed = 0;
    for (index, (operation, fact)) in operations.iter().zip(facts).enumerate() {
        attempt.work(1)?;
        if !same(attempt, &fact.operation, &(index as u32))?
            || !same(attempt, &fact.request_id, &attempt.request_identity())?
            || !same(attempt, &fact.attempt_id, &attempt.identity())?
            || !same(attempt, &fact.root, &root)?
            || !same(
                attempt,
                &fact.executable,
                &(admitted.contract().executable as *const CheckedExecutable),
            )?
            || !same(attempt, &fact.function, &operation.function)?
            || !same(attempt, &fact.block, &operation.block)?
            || !same(attempt, &fact.statement, &operation.statement)?
            || !same(attempt, &fact.role, &operation.role)?
            || !same(attempt, &fact.contract_site, &operation.contract_site)?
            || !same(attempt, &fact.origin, &operation.origin)?
        {
            return Err(mismatch());
        }
        let reached = match (root.0, fact.function.0, fact.role) {
            (2, 2, PlanRole::Entry) => 1,
            (2, 2, _) => *visits.get(fact.block.0).ok_or_else(mismatch)?,
            (2, 0, _) => 1,
            (2, 1, _) => 64,
            (3, 3 | 0 | 1, _) | (6, 6 | 5, _) => 1,
            (4, 4, _) => {
                if short_skipped(attempt, facts, fact)? {
                    0
                } else {
                    1
                }
            }
            (4, 1, _) => 0,
            _ => return Err(mismatch()),
        };
        attempt.work(1)?;
        let completed = if candidate_terminal(attempt, facts, fact)? {
            0
        } else {
            reached
        };
        add_count(&mut totals, fact.role, reached, completed)?;
        rows.push(NominalCount {
            operation: index as u32,
            function: fact.function,
            block: fact.block,
            statement: fact.statement,
            role: fact.role,
            contract_site: fact.contract_site,
            origin: fact.origin,
            reached,
            completed,
        });
    }
    attempt.work(1)?;
    if rows.len() != count || decisions.len() != if root.0 == 2 { 64 } else { 0 } {
        return Err(mismatch());
    }
    check_totals(root, totals)?;
    Ok(NominalCensus {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        executable: admitted.contract().executable,
        rows,
        decisions,
        totals,
    })
}

/// This checker walks the retained original MIR and the independently
/// extracted Contract. It never calls the candidate fact builder, reads a
/// candidate expression or CFG clone, or allocates an expected peer table.
struct OriginalChecker<'c, 'a, 's> {
    admitted: &'c AdmittedAttempt<'a, 's>,
    census: &'c NominalCensus,
    operation: usize,
    site: usize,
    totals: NominalTotals,
}

impl<'c, 'a, 's> OriginalChecker<'c, 'a, 's> {
    fn emit(
        &mut self,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        role: PlanRole,
        reached: u32,
        completed: u32,
        expression: Option<&TypedExpr>,
    ) -> Result<(), ExecutionError> {
        let attempt = self.admitted.attempt();
        attempt.work(1)?;
        let (contract_site, origin) = if role == PlanRole::Entry {
            attempt.work(1)?;
            (
                None,
                self.admitted
                    .contract()
                    .executable
                    .program
                    .function(function)
                    .span(),
            )
        } else {
            attempt.work(1)?;
            let site = self
                .admitted
                .contract()
                .sites()
                .get(self.site)
                .ok_or_else(mismatch)?;
            let expected_role = match role {
                PlanRole::Statement => super::super::contract::Role::Statement,
                PlanRole::Terminator => super::super::contract::Role::Terminator,
                PlanRole::Expression => super::super::contract::Role::Expression,
                PlanRole::Entry => return Err(mismatch()),
            };
            if !same(attempt, &site.function, &function)?
                || !same(attempt, &site.block, &block)?
                || !same(attempt, &site.statement, &statement)?
                || !same(attempt, &site.ordinal, &self.site)?
                || !same(attempt, &site.role, &expected_role)?
                || (role == PlanRole::Expression
                    && !same(
                        attempt,
                        &expression.map(|value| value.span),
                        &Some(site.origin),
                    )?)
            {
                return Err(mismatch());
            }
            let ordinal = site.ordinal;
            let origin = site.origin;
            self.site = self.site.checked_add(1).ok_or_else(mismatch)?;
            (Some(ordinal), origin)
        };
        let expected = NominalCount {
            operation: u32::try_from(self.operation).map_err(|_| mismatch())?,
            function,
            block,
            statement,
            role,
            contract_site,
            origin,
            reached,
            completed,
        };
        attempt.work(1)?;
        let proposed = self.census.rows.get(self.operation).ok_or_else(mismatch)?;
        if !same(attempt, &proposed.operation, &expected.operation)?
            || !same(attempt, &proposed.function, &expected.function)?
            || !same(attempt, &proposed.block, &expected.block)?
            || !same(attempt, &proposed.statement, &expected.statement)?
            || !same(attempt, &proposed.role, &expected.role)?
            || !same(attempt, &proposed.contract_site, &expected.contract_site)?
            || !same(attempt, &proposed.origin, &expected.origin)?
            || !same(attempt, &proposed.reached, &expected.reached)?
            || !same(attempt, &proposed.completed, &expected.completed)?
        {
            return Err(mismatch());
        }
        add_count(&mut self.totals, role, reached, completed)?;
        self.operation = self.operation.checked_add(1).ok_or_else(mismatch)?;
        Ok(())
    }

    /// Contract's original expression preorder, checked directly from source.
    /// `terminal_top` affects only the selected trapping parent; its operand
    /// children can finish before that parent traps. `short_left` makes only
    /// the right subtree of an actual false And unreachable.
    fn expression(
        &mut self,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        expression: &TypedExpr,
        reached: u32,
        terminal_top: bool,
        short_left: bool,
        depth: usize,
    ) -> Result<(), ExecutionError> {
        self.admitted.attempt().work(1)?;
        if depth > 4 {
            return Err(mismatch());
        }
        let completed = if terminal_top { 0 } else { reached };
        self.emit(
            function,
            block,
            statement,
            PlanRole::Expression,
            reached,
            completed,
            Some(expression),
        )?;
        match &expression.kind {
            ExprKind::Call { arguments, .. } => {
                if arguments.len() > 1 {
                    return Err(mismatch());
                }
                for child in arguments {
                    self.expression(
                        function,
                        block,
                        statement,
                        child,
                        reached,
                        false,
                        false,
                        depth + 1,
                    )?;
                }
            }
            ExprKind::RecordConstruct { fields, .. } => {
                if fields.len() != 2 {
                    return Err(mismatch());
                }
                for field in fields {
                    self.admitted.attempt().work(1)?;
                    self.expression(
                        function,
                        block,
                        statement,
                        &field.value,
                        reached,
                        false,
                        false,
                        depth + 1,
                    )?;
                }
            }
            ExprKind::Binary { left, right, op } => {
                self.expression(
                    function,
                    block,
                    statement,
                    left,
                    reached,
                    false,
                    false,
                    depth + 1,
                )?;
                let right_reached = if short_left && *op == BinaryOp::And {
                    if !matches!(&left.kind, ExprKind::BoolLiteral(false)) {
                        return Err(mismatch());
                    }
                    0
                } else {
                    reached
                };
                self.expression(
                    function,
                    block,
                    statement,
                    right,
                    right_reached,
                    false,
                    false,
                    depth + 1,
                )?;
            }
            ExprKind::BoolLiteral(_)
            | ExprKind::IntegerLiteral(_)
            | ExprKind::FormedRangeLiteral(_)
            | ExprKind::Parameter(_)
            | ExprKind::Local(_)
            | ExprKind::CopyFieldRead { .. } => (),
            _ => return Err(mismatch()),
        }
        Ok(())
    }

    fn visit_original(&mut self, visits: [u32; 7]) -> Result<(), ExecutionError> {
        let admitted = self.admitted;
        let attempt = admitted.attempt();
        let root = attempt.root();
        let contract = admitted.contract();
        let expected_closure: &[usize] = match root.0 {
            2 => &[2, 0, 1],
            3 => &[3, 0, 1],
            4 => &[4, 1],
            6 => &[6, 5],
            _ => return Err(mismatch()),
        };
        if contract.functions().len() != expected_closure.len() {
            return Err(mismatch());
        }
        for (&function, &expected_id) in contract.functions().iter().zip(expected_closure) {
            attempt.work(1)?;
            if function != FunctionId(expected_id) {
                return Err(mismatch());
            }
            let original = contract
                .executable
                .function_with_work(function, || attempt.work(1))?;
            let entry_reached = match (root.0, function.0) {
                (2, 1) => 64, // independently reconstructed loop calls
                (4, 1) => 0,  // false left operand skips the callee
                _ => 1,
            };
            let entry_completed = if (root.0 == 3
                && (function == FunctionId(3) || function == FunctionId(1)))
                || (root.0 == 6 && function == FunctionId(6))
            {
                0
            } else {
                entry_reached
            };
            self.emit(
                function,
                original.entry(),
                usize::MAX,
                PlanRole::Entry,
                entry_reached,
                entry_completed,
                None,
            )?;
            for (block_id, block) in original.blocks() {
                attempt.work(1)?;
                let reached = match (root.0, function.0) {
                    (2, 2) => *visits.get(block_id.0).ok_or_else(mismatch)?,
                    (2, 0) => 1,
                    (2, 1) => 64,
                    (4, 1) => 0,
                    (3, 3 | 0 | 1) | (4, 4) | (6, 6 | 5) => 1,
                    _ => return Err(mismatch()),
                };
                for (statement, value) in block.statements().iter().enumerate() {
                    attempt.work(1)?;
                    let expr = match value {
                        Statement::Let { initializer, .. } => initializer,
                        Statement::CopyFieldAssign { value, .. } => value,
                        _ => return Err(mismatch()),
                    };
                    self.emit(
                        function,
                        block_id,
                        statement,
                        PlanRole::Statement,
                        reached,
                        reached,
                        None,
                    )?;
                    self.expression(
                        function, block_id, statement, expr, reached, false, false, 1,
                    )?;
                }
                let statement = block.statements().len();
                let terminal = (root.0 == 3
                    && ((function == FunctionId(3) && block_id == BasicBlockId(0))
                        || function == FunctionId(1)))
                    || (root.0 == 6 && function == FunctionId(6));
                let completed = if terminal { 0 } else { reached };
                self.emit(
                    function,
                    block_id,
                    statement,
                    PlanRole::Terminator,
                    reached,
                    completed,
                    None,
                )?;
                let expr = match block.terminator() {
                    Terminator::Goto { .. } => None,
                    Terminator::Branch { condition, .. } => Some(condition),
                    Terminator::Return { value } => Some(value),
                    _ => return Err(mismatch()),
                };
                if let Some(expr) = expr {
                    let terminal_top =
                        terminal && matches!(block.terminator(), Terminator::Return { .. });
                    let short_left = root.0 == 4 && function == FunctionId(4);
                    self.expression(
                        function,
                        block_id,
                        statement,
                        expr,
                        reached,
                        terminal_top,
                        short_left,
                        1,
                    )?;
                }
            }
        }
        attempt.work(1)?;
        if self.operation != self.census.rows.len() || self.site != contract.sites().len() {
            return Err(mismatch());
        }
        Ok(())
    }
}

/// Independently reconstruct the complete fixed-input compute control path
/// from retained MIR. No producer fact, decision, or candidate block is an
/// input to the source extraction. The only candidate reads are comparisons
/// with each already reconstructed decision.
fn check_original_compute(
    admitted: &AdmittedAttempt<'_, '_>,
    census: &NominalCensus,
) -> Result<[u32; 7], ExecutionError> {
    use crate::hir::{FieldId, LocalId, Place, RangeTypeId, RecordId};
    let attempt = admitted.attempt();
    let source = admitted.contract().executable;
    let root = source.function_with_work(FunctionId(2), || attempt.work(1))?;
    let seed = source.function_with_work(FunctionId(0), || attempt.work(1))?;
    let step = source.function_with_work(FunctionId(1), || attempt.work(1))?;
    attempt.work(3)?;
    if root.blocks().len() != 7
        || seed.blocks().len() != 1
        || step.blocks().len() != 1
        || root.entry() != BasicBlockId(0)
        || seed.entry() != BasicBlockId(0)
        || step.entry() != BasicBlockId(0)
        || census.decisions.len() != COMPUTE_ITERATIONS
    {
        return Err(mismatch());
    }
    attempt.work(1)?;
    let entry = root.block(BasicBlockId(0));
    attempt.work(1)?;
    let header = root.block(BasicBlockId(1));
    attempt.work(1)?;
    let body = root.block(BasicBlockId(2));
    attempt.work(1)?;
    let returning = root.block(BasicBlockId(3));
    attempt.work(1)?;
    let then_block = root.block(BasicBlockId(4));
    attempt.work(1)?;
    let else_block = root.block(BasicBlockId(5));
    attempt.work(1)?;
    let join = root.block(BasicBlockId(6));
    if !matches!(entry.statements(), [Statement::Let { local: LocalId(0), initializer, .. }]
        if matches!(&initializer.kind, ExprKind::Call { function: FunctionId(0), arguments } if arguments.is_empty()))
        || !matches!(
            entry.terminator(),
            Terminator::Goto {
                target: BasicBlockId(1)
            }
        )
        || !header.statements().is_empty()
        || !matches!(
            header.terminator(),
            Terminator::Branch {
                then_target: BasicBlockId(2),
                else_target: BasicBlockId(3),
                ..
            }
        )
        || !matches!(body.statements(), [Statement::Let { local: LocalId(1), initializer, .. }]
            if matches!(&initializer.kind, ExprKind::Call { function: FunctionId(1), arguments }
                if matches!(arguments.as_slice(), [arg]
                    if matches!(&arg.kind, ExprKind::CopyFieldRead {
                        owner: Place::Local(LocalId(0)), record: RecordId(0), field: FieldId(0) }))))
        || !matches!(
            body.terminator(),
            Terminator::Branch {
                then_target: BasicBlockId(4),
                else_target: BasicBlockId(5),
                ..
            }
        )
        || !returning.statements().is_empty()
        || !matches!(returning.terminator(), Terminator::Return { value }
            if matches!(&value.kind, ExprKind::Local(LocalId(0))))
        || !matches!(
            then_block.terminator(),
            Terminator::Goto {
                target: BasicBlockId(6)
            }
        )
        || !matches!(
            else_block.terminator(),
            Terminator::Goto {
                target: BasicBlockId(6)
            }
        )
        || !matches!(
            join.terminator(),
            Terminator::Goto {
                target: BasicBlockId(1)
            }
        )
    {
        return Err(mismatch());
    }
    let Terminator::Branch {
        condition: loop_test,
        ..
    } = header.terminator()
    else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left: minimum,
        right: remaining,
    } = &loop_test.kind
    else {
        return Err(mismatch());
    };
    let ExprKind::IntegerLiteral(minimum) = &minimum.kind else {
        return Err(mismatch());
    };
    let minimum = *minimum;
    if !matches!(
        &remaining.kind,
        ExprKind::CopyFieldRead {
            owner: Place::Local(LocalId(0)),
            record: RecordId(0),
            field: FieldId(1)
        }
    ) {
        return Err(mismatch());
    }
    let Terminator::Branch {
        condition: inner_test,
        ..
    } = body.terminator()
    else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left: next_local,
        right: threshold,
    } = &inner_test.kind
    else {
        return Err(mismatch());
    };
    if !matches!(&next_local.kind, ExprKind::Local(LocalId(1))) {
        return Err(mismatch());
    }
    let ExprKind::IntegerLiteral(threshold) = &threshold.kind else {
        return Err(mismatch());
    };
    let threshold = *threshold;
    let [Statement::CopyFieldAssign {
        owner: LocalId(0),
        record: RecordId(0),
        field: FieldId(0),
        value: then_value,
        ..
    }] = then_block.statements()
    else {
        return Err(mismatch());
    };
    if !matches!(&then_value.kind, ExprKind::Local(LocalId(1))) {
        return Err(mismatch());
    }
    let [Statement::CopyFieldAssign {
        owner: LocalId(0),
        record: RecordId(0),
        field: FieldId(0),
        value: otherwise,
        ..
    }] = else_block.statements()
    else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left: else_left,
        right: else_delta,
    } = &otherwise.kind
    else {
        return Err(mismatch());
    };
    if !matches!(&else_left.kind, ExprKind::Local(LocalId(1))) {
        return Err(mismatch());
    }
    let ExprKind::IntegerLiteral(else_delta) = &else_delta.kind else {
        return Err(mismatch());
    };
    let else_delta = *else_delta;
    let [Statement::CopyFieldAssign {
        owner: LocalId(0),
        record: RecordId(0),
        field: FieldId(1),
        value: decrement,
        ..
    }] = join.statements()
    else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left: left_field,
        right: left_delta,
    } = &decrement.kind
    else {
        return Err(mismatch());
    };
    if !matches!(
        &left_field.kind,
        ExprKind::CopyFieldRead {
            owner: Place::Local(LocalId(0)),
            record: RecordId(0),
            field: FieldId(1)
        }
    ) {
        return Err(mismatch());
    }
    let ExprKind::IntegerLiteral(left_delta) = &left_delta.kind else {
        return Err(mismatch());
    };
    let left_delta = *left_delta;
    attempt.work(1)?;
    let seed_block = seed.block(seed.entry());
    attempt.work(1)?;
    let step_block = step.block(step.entry());
    if !seed_block.statements().is_empty() || !step_block.statements().is_empty() {
        return Err(mismatch());
    }
    let Terminator::Return { value: record } = seed_block.terminator() else {
        return Err(mismatch());
    };
    let ExprKind::RecordConstruct {
        record: RecordId(0),
        fields,
    } = &record.kind
    else {
        return Err(mismatch());
    };
    let [left_field, x_field] = fields.as_slice() else {
        return Err(mismatch());
    };
    if left_field.field != FieldId(1) || x_field.field != FieldId(0) {
        return Err(mismatch());
    }
    let (ExprKind::FormedRangeLiteral(initial_left), ExprKind::FormedRangeLiteral(initial_x)) =
        (&left_field.value.kind, &x_field.value.kind)
    else {
        return Err(mismatch());
    };
    let Terminator::Return { value: sub } = step_block.terminator() else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left: parameter,
        right: step_delta,
    } = &sub.kind
    else {
        return Err(mismatch());
    };
    if !matches!(&parameter.kind, ExprKind::Parameter(id) if id.0 == 0) {
        return Err(mismatch());
    }
    let ExprKind::IntegerLiteral(step_delta) = &step_delta.kind else {
        return Err(mismatch());
    };
    let step_delta = *step_delta;
    attempt.work(1)?;
    if [
        minimum,
        threshold,
        else_delta,
        left_delta,
        *initial_left,
        *initial_x,
        step_delta,
    ] != [1, 16, 1, 1, 64, 10, -3]
    {
        return Err(mismatch());
    }
    let ranges = source.program.ranges();
    attempt.work(2)?;
    let word = ranges
        .first()
        .filter(|r| r.id == RangeTypeId(0))
        .ok_or_else(mismatch)?;
    let steps = ranges
        .get(1)
        .filter(|r| r.id == RangeTypeId(1))
        .ok_or_else(mismatch)?;
    if (word.min, word.max, steps.min, steps.max) != (0, 1000, 0, 64) {
        return Err(mismatch());
    }
    let (mut x, mut left) = (i128::from(*initial_x), i128::from(*initial_left));
    let mut visits = [0_u32; 7];
    visits[0] = 1;
    let mut inner_true_count = 0;
    let mut iteration = 0_usize;
    loop {
        attempt.work(1)?;
        visits[1] = visits[1].checked_add(1).ok_or_else(mismatch)?;
        if left < i128::from(minimum) {
            break;
        }
        if iteration >= COMPUTE_ITERATIONS {
            return Err(mismatch());
        }
        visits[2] = visits[2].checked_add(1).ok_or_else(mismatch)?;
        let next = x.checked_sub(i128::from(step_delta)).ok_or_else(mismatch)?;
        let yes = next <= i128::from(threshold);
        let selected = if yes { 4 } else { 5 };
        visits[selected] = visits[selected].checked_add(1).ok_or_else(mismatch)?;
        visits[6] = visits[6].checked_add(1).ok_or_else(mismatch)?;
        let new_x = if yes {
            next
        } else {
            next.checked_sub(i128::from(else_delta))
                .ok_or_else(mismatch)?
        };
        let new_left = left
            .checked_sub(i128::from(left_delta))
            .ok_or_else(mismatch)?;
        if next < i128::from(word.min)
            || next > i128::from(word.max)
            || new_x < i128::from(word.min)
            || new_x > i128::from(word.max)
            || new_left < i128::from(steps.min)
            || new_left > i128::from(steps.max)
        {
            return Err(mismatch());
        }
        let expected = ComputeDecision {
            iteration: u32::try_from(iteration).map_err(|_| mismatch())?,
            before_x: i64::try_from(x).map_err(|_| mismatch())?,
            before_left: i64::try_from(left).map_err(|_| mismatch())?,
            next: i64::try_from(next).map_err(|_| mismatch())?,
            inner_true: yes,
            after_x: i64::try_from(new_x).map_err(|_| mismatch())?,
            after_left: i64::try_from(new_left).map_err(|_| mismatch())?,
            selected_inner: BasicBlockId(selected),
        };
        attempt.work(1)?;
        let proposed = census.decisions.get(iteration).ok_or_else(mismatch)?;
        if !same(attempt, &proposed.iteration, &expected.iteration)?
            || !same(attempt, &proposed.before_x, &expected.before_x)?
            || !same(attempt, &proposed.before_left, &expected.before_left)?
            || !same(attempt, &proposed.next, &expected.next)?
            || !same(attempt, &proposed.inner_true, &expected.inner_true)?
            || !same(attempt, &proposed.after_x, &expected.after_x)?
            || !same(attempt, &proposed.after_left, &expected.after_left)?
            || !same(attempt, &proposed.selected_inner, &expected.selected_inner)?
        {
            return Err(mismatch());
        }
        inner_true_count += u32::from(yes);
        x = new_x;
        left = new_left;
        iteration += 1;
    }
    visits[3] = 1;
    attempt.work(1)?;
    if iteration != 64 || inner_true_count != 2 || visits != [1, 65, 64, 1, 2, 62, 64] {
        return Err(mismatch());
    }
    Ok(visits)
}

fn check_original_noncompute(admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
    use crate::hir::{ExprType, RangeTypeId};
    let attempt = admitted.attempt();
    let source = admitted.contract().executable;
    let root = source.function_with_work(attempt.root(), || attempt.work(1))?;
    attempt.work(1)?;
    if root.blocks().len() != 1 || root.entry() != BasicBlockId(0) {
        return Err(mismatch());
    }
    attempt.work(1)?;
    let block = root.block(root.entry());
    match attempt.root().0 {
        3 => {
            let step = source.function_with_work(FunctionId(1), || attempt.work(1))?;
            attempt.work(2)?;
            let Terminator::Return { value } = block.terminator() else {
                return Err(mismatch());
            };
            if !matches!(&value.kind, ExprKind::Call { function: FunctionId(1), arguments }
                if matches!(arguments.as_slice(), [arg] if matches!(&arg.kind, ExprKind::FormedRangeLiteral(999))))
                || step.blocks().len() != 1
            {
                return Err(mismatch());
            }
            attempt.work(1)?;
            let Terminator::Return { value: sub } = step.block(step.entry()).terminator() else {
                return Err(mismatch());
            };
            if !matches!(&sub.kind, ExprKind::Binary { op: BinaryOp::Subtract, left, right }
                if matches!(&left.kind, ExprKind::Parameter(_))
                    && matches!(&right.kind, ExprKind::IntegerLiteral(-3)))
            {
                return Err(mismatch());
            }
            attempt.work(2)?;
            let range = source
                .program
                .ranges()
                .first()
                .filter(|range| range.id == RangeTypeId(0))
                .ok_or_else(mismatch)?;
            if sub.ty != ExprType::Range(RangeTypeId(0))
                || (range.min, range.max) != (0, 1000)
                || 999_i128.checked_sub(-3) != Some(1002)
                || 1002 <= i128::from(range.max)
            {
                return Err(mismatch());
            }
        }
        4 => {
            attempt.work(1)?;
            let Terminator::Return { value } = block.terminator() else {
                return Err(mismatch());
            };
            if !matches!(&value.kind, ExprKind::Binary { op: BinaryOp::And, left, right }
                if matches!(&left.kind, ExprKind::BoolLiteral(false))
                    && matches!(&right.kind, ExprKind::Binary { op: BinaryOp::Equal, left: rhs_call, .. }
                        if matches!(&rhs_call.kind, ExprKind::Call { function: FunctionId(1), arguments }
                            if matches!(arguments.as_slice(), [arg]
                                if matches!(&arg.kind, ExprKind::FormedRangeLiteral(999))))))
            {
                return Err(mismatch());
            }
        }
        6 => {
            let seed = source.function_with_work(FunctionId(5), || attempt.work(1))?;
            attempt.work(2)?;
            let Terminator::Return { value } = block.terminator() else {
                return Err(mismatch());
            };
            if !matches!(&value.kind, ExprKind::Binary { op: BinaryOp::Subtract, left, right }
                if matches!(&left.kind, ExprKind::Call { function: FunctionId(5), arguments } if arguments.is_empty())
                    && matches!(&right.kind, ExprKind::IntegerLiteral(1)))
                || seed.blocks().len() != 1
            {
                return Err(mismatch());
            }
            attempt.work(1)?;
            let Terminator::Return { value: lowest } = seed.block(seed.entry()).terminator() else {
                return Err(mismatch());
            };
            if !matches!(&lowest.kind, ExprKind::FormedRangeLiteral(i64::MIN)) {
                return Err(mismatch());
            }
            attempt.work(2)?;
            let range = source
                .program
                .ranges()
                .get(2)
                .filter(|range| range.id == RangeTypeId(2))
                .ok_or_else(mismatch)?;
            if value.ty != ExprType::Range(RangeTypeId(2))
                || (range.min, range.max) != (i64::MIN, i64::MAX)
                || i128::from(i64::MIN).checked_sub(1) != Some(i128::from(i64::MIN) - 1)
                || i128::from(i64::MIN) > i128::from(range.min)
            {
                return Err(mismatch());
            }
        }
        _ => return Err(mismatch()),
    }
    Ok(())
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    census: &NominalCensus,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    census.require(admitted)?;
    cleanup.require_attempt(admitted.attempt())?;
    validate_inner(admitted, census).map_err(|error| admitted.attempt().fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    census: &NominalCensus,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    attempt.require_executable(admitted.contract().executable)?;
    if admitted.contract().entry() != attempt.root() {
        return Err(mismatch());
    }
    let visits = if attempt.root() == FunctionId(2) {
        check_original_compute(admitted, census)?
    } else {
        check_original_noncompute(admitted)?;
        if !census.decisions.is_empty() {
            return Err(mismatch());
        }
        [0; 7]
    };
    let expected = expected_totals(attempt.root())?;
    let mut checker = OriginalChecker {
        admitted,
        census,
        operation: 0,
        site: 0,
        totals: NominalTotals {
            conservative_complete: expected.conservative_complete,
            event_envelope: expected.event_envelope,
            ..NominalTotals::default()
        },
    };
    checker.visit_original(visits)?;
    attempt.work(1)?;
    if checker.totals != census.totals {
        return Err(mismatch());
    }
    check_totals(attempt.root(), checker.totals)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_census_arithmetic_rejects_overflow() {
        let mut totals = NominalTotals {
            entries: u32::MAX,
            ..NominalTotals::default()
        };
        assert!(add_count(&mut totals, PlanRole::Entry, 1, 1).is_err());
        let mut totals = NominalTotals {
            reached: u32::MAX,
            ..NominalTotals::default()
        };
        assert!(add_count(&mut totals, PlanRole::Statement, 1, 1).is_err());
        assert!(add_count(&mut NominalTotals::default(), PlanRole::Expression, 0, 1).is_err());
    }
}
