//! Exact ordered nominal reach occurrences for the closed N1 attempt.
//!
//! This is a source-order *reach* ledger. `predecessor` orders reaches and
//! `lexical_parent` identifies the containing operation/call, not a machine
//! Task queue edge. It proves neither configured-stop cuts nor generations,
//! holds, slot colors, sealing, or replay work identifiers.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_census::NominalCensus;
use super::accounted_facts::{ColorFreeFact, FactKind};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::PlanRole;
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, FunctionId, TypedExpr};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, MirFunction, Statement, Terminator};

const MAX_STATIC: usize = 64;
const MAX_DYNAMIC: usize = 1_675;
const MAX_BLOCK_STEPS: usize = 259;
const STATIC_KEYS: usize = 7 * 7 * 6 * 2;

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 ordered nominal occurrence")
}

fn next_ordinal(current: u32) -> Result<u32, ExecutionError> {
    current.checked_add(1).ok_or_else(mismatch)
}

fn checked_capacity(count: u32) -> Result<usize, ExecutionError> {
    let count = usize::try_from(count).map_err(|_| mismatch())?;
    if count > MAX_DYNAMIC {
        return Err(mismatch());
    }
    count
        .checked_mul(std::mem::size_of::<NominalOccurrence>())
        .ok_or_else(mismatch)?;
    Ok(count)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NominalOccurrence {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) ordinal: u32,
    pub(super) operation: u32,
    pub(super) function: FunctionId,
    pub(super) block: BasicBlockId,
    pub(super) statement: usize,
    pub(super) role: PlanRole,
    pub(super) contract_site: Option<usize>,
    pub(super) origin: Span,
    pub(super) activation: u32,
    /// Source containment; a callee Entry is contained by its dynamic Call.
    pub(super) lexical_parent: Option<u32>,
    pub(super) predecessor: Option<u32>,
    /// The 65th header check has iteration 64; entry/initialization are None.
    pub(super) loop_iteration: Option<u8>,
    pub(super) selected_successor: Option<BasicBlockId>,
    pub(super) completed: bool,
}

pub(super) struct OrderedNominal {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) rows: Vec<NominalOccurrence>,
}

impl OrderedNominal {
    fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        if self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || self.executable != admitted.contract().executable
        {
            return Err(ExecutionError::integrity("N1 foreign ordered occurrence"));
        }
        Ok(())
    }
}

fn static_key(
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
    role: PlanRole,
) -> Result<usize, ExecutionError> {
    if function.0 >= 7 || block.0 >= 7 || statement >= 6 {
        return Err(mismatch());
    }
    let kind = match role {
        PlanRole::Statement => 0,
        PlanRole::Terminator => 1,
        PlanRole::Entry | PlanRole::Expression => return Err(mismatch()),
    };
    Ok((((function.0 * 7 + block.0) * 6 + statement) * 2) + kind)
}

/// A fixed stack index is populated once from already checked facts. It has
/// no allocation, no owner lifetime, and no authority outside this call.
struct CandidateIndex {
    entries: [Option<u32>; 7],
    sites: [Option<u32>; STATIC_KEYS],
    children: [[Option<u32>; 2]; MAX_STATIC],
}

impl CandidateIndex {
    fn new(attempt: &Attempt<'_>, facts: &[ColorFreeFact]) -> Result<Self, ExecutionError> {
        attempt.work(1)?;
        if facts.len() > MAX_STATIC {
            return Err(mismatch());
        }
        let mut index = Self {
            entries: [None; 7],
            sites: [None; STATIC_KEYS],
            children: [[None; 2]; MAX_STATIC],
        };
        for (position, fact) in facts.iter().enumerate() {
            attempt.work(1)?;
            macro_rules! require {
                ($actual:expr, $expected:expr) => {{
                    attempt.work(1)?;
                    if $actual != $expected {
                        return Err(mismatch());
                    }
                }};
            }
            require!(fact.request_id, attempt.request_identity());
            require!(fact.attempt_id, attempt.identity());
            require!(fact.root, attempt.root());
            require!(
                fact.executable,
                attempt.fixture().executable() as *const CheckedExecutable
            );
            require!(
                fact.operation,
                u32::try_from(position).map_err(|_| mismatch())?
            );
            match fact.role {
                PlanRole::Entry => {
                    let slot = index
                        .entries
                        .get_mut(fact.function.0)
                        .ok_or_else(mismatch)?;
                    if slot.replace(fact.operation).is_some() {
                        return Err(mismatch());
                    }
                }
                PlanRole::Statement | PlanRole::Terminator => {
                    let key = static_key(fact.function, fact.block, fact.statement, fact.role)?;
                    if index.sites[key].replace(fact.operation).is_some() {
                        return Err(mismatch());
                    }
                }
                PlanRole::Expression => (),
            }
            if let Some(parent) = fact.parent_operation {
                if fact.role == PlanRole::Expression {
                    let ordinal = usize::from(fact.operand_ordinal.ok_or_else(mismatch)?);
                    if ordinal >= 2 {
                        return Err(mismatch());
                    }
                    let child = index
                        .children
                        .get_mut(parent as usize)
                        .ok_or_else(mismatch)?;
                    if child[ordinal].replace(fact.operation).is_some() {
                        return Err(mismatch());
                    }
                }
            }
        }
        Ok(index)
    }
    fn site(
        &self,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        role: PlanRole,
    ) -> Result<u32, ExecutionError> {
        self.sites[static_key(function, block, statement, role)?].ok_or_else(mismatch)
    }
    fn child(&self, parent: u32, ordinal: usize) -> Result<u32, ExecutionError> {
        self.children
            .get(parent as usize)
            .and_then(|children| children.get(ordinal))
            .copied()
            .flatten()
            .ok_or_else(mismatch)
    }
}

struct CandidateWalk<'v, 'a, 'c, E> {
    admitted: &'v AdmittedAttempt<'a, 'c>,
    facts: &'v [ColorFreeFact],
    census: &'v NominalCensus,
    index: CandidateIndex,
    serial: u32,
    activation_next: u32,
    seen: [u32; MAX_STATIC],
    completed: [u32; MAX_STATIC],
    emit: E,
}

impl<E: FnMut(NominalOccurrence) -> Result<(), ExecutionError>> CandidateWalk<'_, '_, '_, E> {
    fn emit(
        &mut self,
        operation: u32,
        activation: u32,
        parent: Option<u32>,
        iteration: Option<u8>,
        selected: Option<BasicBlockId>,
    ) -> Result<(u32, bool), ExecutionError> {
        let attempt = self.admitted.attempt();
        attempt.work(1)?;
        let fact = *self.facts.get(operation as usize).ok_or_else(mismatch)?;
        attempt.work(1)?;
        let count = self
            .census
            .rows
            .get(operation as usize)
            .ok_or_else(mismatch)?;
        attempt.work(1)?;
        if count.operation != operation {
            return Err(mismatch());
        }
        attempt.work(1)?;
        if count.reached == 0 {
            return Err(mismatch());
        }
        attempt.work(1)?;
        if count.completed != 0 && count.completed != count.reached {
            return Err(mismatch());
        }
        let ordinal = self.serial;
        if ordinal as usize >= MAX_DYNAMIC {
            return Err(mismatch());
        }
        self.serial = next_ordinal(self.serial)?;
        let completed = count.completed != 0;
        let occurrence = NominalOccurrence {
            request_id: attempt.request_identity(),
            attempt_id: attempt.identity(),
            root: attempt.root(),
            executable: self.admitted.contract().executable,
            ordinal,
            operation,
            function: fact.function,
            block: fact.block,
            statement: fact.statement,
            role: fact.role,
            contract_site: fact.contract_site,
            origin: fact.origin,
            activation,
            lexical_parent: parent,
            predecessor: ordinal.checked_sub(1),
            loop_iteration: iteration,
            selected_successor: selected,
            completed,
        };
        (self.emit)(occurrence)?;
        let seen = self.seen.get_mut(operation as usize).ok_or_else(mismatch)?;
        *seen = seen.checked_add(1).ok_or_else(mismatch)?;
        if completed {
            let done = self
                .completed
                .get_mut(operation as usize)
                .ok_or_else(mismatch)?;
            *done = done.checked_add(1).ok_or_else(mismatch)?;
        }
        Ok((ordinal, completed))
    }

    fn expression(
        &mut self,
        operation: u32,
        activation: u32,
        parent: u32,
        iteration: Option<u8>,
    ) -> Result<bool, ExecutionError> {
        self.admitted.attempt().work(1)?;
        let fact = *self.facts.get(operation as usize).ok_or_else(mismatch)?;
        if fact.role != PlanRole::Expression {
            return Err(mismatch());
        }
        let (ordinal, completed) =
            self.emit(operation, activation, Some(parent), iteration, None)?;
        let arity = match fact.kind {
            FactKind::Call { arguments, .. } => usize::from(arguments),
            FactKind::RecordConstruct { .. } | FactKind::Binary { .. } => 2,
            _ => 0,
        };
        for child in 0..arity {
            self.admitted.attempt().work(1)?;
            if child == 1 && matches!(fact.kind, FactKind::Binary { op: BinaryOp::And }) {
                let left = self
                    .facts
                    .get(self.index.child(operation, 0)? as usize)
                    .ok_or_else(mismatch)?;
                if left.kind == FactKind::BoolLiteral(false) {
                    break;
                }
            }
            let target = self.index.child(operation, child)?;
            if !self.expression(target, activation, ordinal, iteration)? {
                return Ok(false);
            }
        }
        if let FactKind::Call { callee, .. } = fact.kind {
            let child_activation = self.activation_next;
            self.activation_next = child_activation.checked_add(1).ok_or_else(mismatch)?;
            if !self.function(callee, child_activation, Some(ordinal), iteration)? {
                return Ok(false);
            }
        }
        Ok(completed)
    }

    fn function(
        &mut self,
        function: FunctionId,
        activation: u32,
        parent: Option<u32>,
        mut iteration: Option<u8>,
    ) -> Result<bool, ExecutionError> {
        let attempt = self.admitted.attempt();
        attempt.work(1)?;
        let entry = *self
            .index
            .entries
            .get(function.0)
            .ok_or_else(mismatch)?
            .as_ref()
            .ok_or_else(mismatch)?;
        let (entry_occurrence, entry_complete) =
            self.emit(entry, activation, parent, iteration, None)?;
        let FactKind::Entry {
            entry: mut block, ..
        } = self.facts[entry as usize].kind
        else {
            return Err(mismatch());
        };
        for _ in 0..MAX_BLOCK_STEPS {
            attempt.work(1)?;
            let mut statement = 0;
            loop {
                let key = static_key(function, block, statement, PlanRole::Statement)?;
                let Some(operation) = self.index.sites[key] else {
                    break;
                };
                let (owner, finished) = self.emit(
                    operation,
                    activation,
                    Some(entry_occurrence),
                    iteration,
                    None,
                )?;
                let child = self.index.child(operation, 0)?;
                if !self.expression(child, activation, owner, iteration)? || !finished {
                    return Ok(false);
                }
                statement = statement.checked_add(1).ok_or_else(mismatch)?;
            }
            let operation = self
                .index
                .site(function, block, statement, PlanRole::Terminator)?;
            let fact = *self.facts.get(operation as usize).ok_or_else(mismatch)?;
            let selected = match fact.kind {
                FactKind::Goto { target } => Some(target),
                FactKind::Branch {
                    then_target,
                    else_target,
                } if function == FunctionId(2) => {
                    if block == BasicBlockId(1) {
                        Some(if iteration.unwrap_or(0) < 64 {
                            then_target
                        } else {
                            else_target
                        })
                    } else if block == BasicBlockId(2) {
                        attempt.work(1)?;
                        let choice = self
                            .census
                            .decisions
                            .get(usize::from(iteration.ok_or_else(mismatch)?))
                            .ok_or_else(mismatch)?;
                        Some(if choice.inner_true {
                            then_target
                        } else {
                            else_target
                        })
                    } else {
                        return Err(mismatch());
                    }
                }
                FactKind::Return => None,
                _ => return Err(mismatch()),
            };
            let (owner, finished) = self.emit(
                operation,
                activation,
                Some(entry_occurrence),
                iteration,
                selected,
            )?;
            if !matches!(fact.kind, FactKind::Goto { .. }) {
                let child = self.index.child(operation, 0)?;
                if !self.expression(child, activation, owner, iteration)? {
                    return Ok(false);
                }
            }
            if !finished {
                return Ok(false);
            }
            let Some(next) = selected else {
                return Ok(entry_complete);
            };
            if function == FunctionId(2) {
                if block == BasicBlockId(0) && next == BasicBlockId(1) {
                    iteration = Some(0);
                } else if block == BasicBlockId(6) && next == BasicBlockId(1) {
                    iteration = Some(
                        iteration
                            .ok_or_else(mismatch)?
                            .checked_add(1)
                            .ok_or_else(mismatch)?,
                    );
                }
            }
            block = next;
        }
        Err(mismatch())
    }

    fn finish(&self) -> Result<(), ExecutionError> {
        self.admitted.attempt().work(1)?;
        if self.serial != self.census.totals.reached {
            return Err(mismatch());
        }
        for (index, row) in self.census.rows.iter().enumerate() {
            self.admitted.attempt().work(1)?;
            if self.seen[index] != row.reached || self.completed[index] != row.completed {
                return Err(mismatch());
            }
        }
        Ok(())
    }
}

fn candidate_walk<E: FnMut(NominalOccurrence) -> Result<(), ExecutionError>>(
    admitted: &AdmittedAttempt<'_, '_>,
    facts: &[ColorFreeFact],
    census: &NominalCensus,
    emit: E,
) -> Result<u32, ExecutionError> {
    let attempt = admitted.attempt();
    let index = CandidateIndex::new(attempt, facts)?;
    let mut walk = CandidateWalk {
        admitted,
        facts,
        census,
        index,
        serial: 0,
        activation_next: 1,
        seen: [0; MAX_STATIC],
        completed: [0; MAX_STATIC],
        emit,
    };
    if !walk.function(attempt.root(), 0, None, None)? && attempt.root() == FunctionId(2) {
        return Err(mismatch());
    }
    walk.finish()?;
    Ok(walk.serial)
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    facts: &[ColorFreeFact],
    census: &NominalCensus,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<OrderedNominal, ExecutionError> {
    let attempt = admitted.attempt();
    cleanup.require_attempt(attempt)?;
    if census.request_id != attempt.request_identity()
        || census.attempt_id != attempt.identity()
        || census.root != attempt.root()
        || census.executable != admitted.contract().executable
    {
        return Err(ExecutionError::integrity("N1 foreign ordered census"));
    }
    if admitted.contract().entry() != attempt.root() {
        return Err(mismatch());
    }
    if facts.first().is_some_and(|row| {
        row.request_id != attempt.request_identity()
            || row.attempt_id != attempt.identity()
            || row.root != attempt.root()
            || row.executable != admitted.contract().executable
    }) {
        return Err(ExecutionError::integrity("N1 foreign ordered facts"));
    }
    let mut inner = || {
        let count = candidate_walk(admitted, facts, census, |_| Ok(()))?;
        let capacity = checked_capacity(count)?;
        let mut rows = Vec::new();
        cleanup.reserve_allocation(1)?;
        attempt.reserve_vec(&mut rows, capacity, cleanup)?;
        candidate_walk(admitted, facts, census, |row| {
            if rows.len() >= capacity {
                return Err(mismatch());
            }
            rows.push(row);
            Ok(())
        })?;
        if rows.len() != capacity {
            return Err(mismatch());
        }
        Ok(OrderedNominal {
            request_id: attempt.request_identity(),
            attempt_id: attempt.identity(),
            root: attempt.root(),
            executable: admitted.contract().executable,
            rows,
        })
    };
    inner().map_err(|error| attempt.fail(error))
}

/// Reconstruct static ordinals from retained original MIR/Contract identities,
/// without consulting the proposed fact, core, or occurrence table. The
/// Contract's complete source correspondence was independently checked by the
/// preceding fact stage; this walk repeats the local site/pointer association.
struct OriginalWalk<'v, 'a, 'c> {
    admitted: &'v AdmittedAttempt<'a, 'c>,
    census: &'v NominalCensus,
    proposal: &'v OrderedNominal,
    serial: u32,
    activation_next: u32,
    seen: [u32; MAX_STATIC],
    completed: [u32; MAX_STATIC],
}

impl OriginalWalk<'_, '_, '_> {
    fn site(
        &self,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        role: PlanRole,
        origin: Span,
        expression: Option<&TypedExpr>,
    ) -> Result<(u32, Option<usize>), ExecutionError> {
        let attempt = self.admitted.attempt();
        let contract = self.admitted.contract();
        let mut function_position = None;
        for (position, &id) in contract.functions().iter().enumerate() {
            attempt.work(1)?;
            if id == function && function_position.replace(position).is_some() {
                return Err(mismatch());
            }
        }
        let position = function_position.ok_or_else(mismatch)?;
        if role == PlanRole::Entry {
            let mut first = None;
            for site in contract.sites() {
                attempt.work(1)?;
                if site.function == function {
                    first = Some(site.ordinal);
                    break;
                }
            }
            attempt.work(1)?;
            let source = contract
                .executable
                .program
                .functions()
                .get(function.0)
                .ok_or_else(mismatch)?;
            attempt.work(1)?;
            if statement != usize::MAX || source.span() != origin {
                return Err(mismatch());
            }
            let id = first
                .ok_or_else(mismatch)?
                .checked_add(position)
                .ok_or_else(mismatch)?;
            return Ok((u32::try_from(id).map_err(|_| mismatch())?, None));
        }
        let expected_role = match role {
            PlanRole::Statement => super::super::contract::Role::Statement,
            PlanRole::Terminator => super::super::contract::Role::Terminator,
            PlanRole::Expression => super::super::contract::Role::Expression,
            PlanRole::Entry => return Err(mismatch()),
        };
        let mut found = None;
        for site in contract.sites() {
            attempt.work(1)?;
            if site.function != function {
                continue;
            }
            attempt.work(1)?;
            if site.block != block {
                continue;
            }
            attempt.work(1)?;
            if site.statement != statement {
                continue;
            }
            attempt.work(1)?;
            if site.role != expected_role {
                continue;
            }
            attempt.work(1)?;
            if site.origin != origin {
                continue;
            }
            if let Some(value) = expression {
                let mut same_source = false;
                for &(source, ordinal) in contract.expressions() {
                    attempt.work(1)?;
                    if ordinal != site.ordinal {
                        continue;
                    }
                    attempt.work(1)?;
                    if std::ptr::eq(source, value) {
                        same_source = true;
                        break;
                    }
                }
                if !same_source {
                    continue;
                }
            }
            if found.replace(site.ordinal).is_some() {
                return Err(mismatch());
            }
        }
        let ordinal = found.ok_or_else(mismatch)?;
        let id = ordinal
            .checked_add(position)
            .and_then(|value| value.checked_add(1))
            .ok_or_else(mismatch)?;
        Ok((u32::try_from(id).map_err(|_| mismatch())?, Some(ordinal)))
    }

    fn emit(
        &mut self,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        role: PlanRole,
        origin: Span,
        expression: Option<&TypedExpr>,
        activation: u32,
        parent: Option<u32>,
        iteration: Option<u8>,
        selected: Option<BasicBlockId>,
        completed: bool,
    ) -> Result<u32, ExecutionError> {
        let attempt = self.admitted.attempt();
        let (operation, contract_site) =
            self.site(function, block, statement, role, origin, expression)?;
        if operation as usize >= MAX_STATIC || self.serial as usize >= MAX_DYNAMIC {
            return Err(mismatch());
        }
        let ordinal = self.serial;
        let expected = NominalOccurrence {
            request_id: attempt.request_identity(),
            attempt_id: attempt.identity(),
            root: attempt.root(),
            executable: self.admitted.contract().executable,
            ordinal,
            operation,
            function,
            block,
            statement,
            role,
            contract_site,
            origin,
            activation,
            lexical_parent: parent,
            predecessor: ordinal.checked_sub(1),
            loop_iteration: iteration,
            selected_successor: selected,
            completed,
        };
        attempt.work(1)?;
        let actual = self
            .proposal
            .rows
            .get(ordinal as usize)
            .ok_or_else(mismatch)?;
        macro_rules! check {
            ($field:ident) => {{
                attempt.work(1)?;
                if actual.$field != expected.$field {
                    return Err(mismatch());
                }
            }};
        }
        check!(request_id);
        check!(attempt_id);
        check!(root);
        check!(executable);
        check!(ordinal);
        check!(operation);
        check!(function);
        check!(block);
        check!(statement);
        check!(role);
        check!(contract_site);
        check!(origin);
        check!(activation);
        check!(lexical_parent);
        check!(predecessor);
        check!(loop_iteration);
        check!(selected_successor);
        check!(completed);
        let seen = self.seen.get_mut(operation as usize).ok_or_else(mismatch)?;
        *seen = seen.checked_add(1).ok_or_else(mismatch)?;
        if completed {
            let done = self
                .completed
                .get_mut(operation as usize)
                .ok_or_else(mismatch)?;
            *done = done.checked_add(1).ok_or_else(mismatch)?;
        }
        self.serial = next_ordinal(self.serial)?;
        Ok(ordinal)
    }

    fn expression(
        &mut self,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        source: &TypedExpr,
        activation: u32,
        parent: u32,
        iteration: Option<u8>,
        top_return: bool,
        depth: usize,
    ) -> Result<bool, ExecutionError> {
        let attempt = self.admitted.attempt();
        attempt.work(1)?;
        if depth > 4 {
            return Err(mismatch());
        }
        let terminal = matches!(
            (attempt.root().0, function.0, top_return, &source.kind),
            (
                3,
                3,
                true,
                ExprKind::Call {
                    function: FunctionId(1),
                    ..
                },
            ) | (
                3,
                1,
                true,
                ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    ..
                },
            ) | (
                6,
                6,
                true,
                ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    ..
                },
            )
        );
        let ordinal = self.emit(
            function,
            block,
            statement,
            PlanRole::Expression,
            source.span,
            Some(source),
            activation,
            Some(parent),
            iteration,
            None,
            !terminal,
        )?;
        match &source.kind {
            ExprKind::Call {
                function: callee,
                arguments,
            } if arguments.len() <= 1 => {
                for argument in arguments {
                    if !self.expression(
                        function,
                        block,
                        statement,
                        argument,
                        activation,
                        ordinal,
                        iteration,
                        false,
                        depth + 1,
                    )? {
                        return Ok(false);
                    }
                }
                let child_activation = self.activation_next;
                self.activation_next = child_activation.checked_add(1).ok_or_else(mismatch)?;
                if !self.function(*callee, child_activation, Some(ordinal), iteration)? {
                    return Ok(false);
                }
            }
            ExprKind::RecordConstruct { fields, .. } if fields.len() == 2 => {
                for field in fields {
                    attempt.work(1)?;
                    if !self.expression(
                        function,
                        block,
                        statement,
                        &field.value,
                        activation,
                        ordinal,
                        iteration,
                        false,
                        depth + 1,
                    )? {
                        return Ok(false);
                    }
                }
            }
            ExprKind::Binary { left, right, op } => {
                if !self.expression(
                    function,
                    block,
                    statement,
                    left,
                    activation,
                    ordinal,
                    iteration,
                    false,
                    depth + 1,
                )? {
                    return Ok(false);
                }
                let short_false =
                    *op == BinaryOp::And && matches!(&left.kind, ExprKind::BoolLiteral(false));
                if !short_false
                    && !self.expression(
                        function,
                        block,
                        statement,
                        right,
                        activation,
                        ordinal,
                        iteration,
                        false,
                        depth + 1,
                    )?
                {
                    return Ok(false);
                }
            }
            ExprKind::BoolLiteral(_)
            | ExprKind::IntegerLiteral(_)
            | ExprKind::FormedRangeLiteral(_)
            | ExprKind::Parameter(_)
            | ExprKind::Local(_)
            | ExprKind::CopyFieldRead { .. } => (),
            _ => return Err(mismatch()),
        }
        Ok(!terminal)
    }

    fn original_block<'s>(
        &self,
        original: &'s MirFunction,
        id: BasicBlockId,
    ) -> Result<&'s crate::mir::BasicBlock, ExecutionError> {
        let mut found = None;
        for (candidate, block) in original.blocks() {
            self.admitted.attempt().work(1)?;
            if candidate == id && found.replace(block).is_some() {
                return Err(mismatch());
            }
        }
        found.ok_or_else(mismatch)
    }

    fn function(
        &mut self,
        function: FunctionId,
        activation: u32,
        parent: Option<u32>,
        mut iteration: Option<u8>,
    ) -> Result<bool, ExecutionError> {
        let attempt = self.admitted.attempt();
        let original = self
            .admitted
            .contract()
            .executable
            .function_with_work(function, || attempt.work(1))?;
        attempt.work(1)?;
        let source = self
            .admitted
            .contract()
            .executable
            .program
            .functions()
            .get(function.0)
            .ok_or_else(mismatch)?;
        attempt.work(1)?;
        let entry_completed = !((attempt.root() == FunctionId(3)
            && (function == FunctionId(3) || function == FunctionId(1)))
            || (attempt.root() == FunctionId(6) && function == FunctionId(6)));
        let entry = self.emit(
            function,
            original.entry(),
            usize::MAX,
            PlanRole::Entry,
            source.span(),
            None,
            activation,
            parent,
            iteration,
            None,
            entry_completed,
        )?;
        let mut block_id = original.entry();
        for _ in 0..MAX_BLOCK_STEPS {
            attempt.work(1)?;
            let block = self.original_block(original, block_id)?;
            for (statement, row) in block.statements().iter().enumerate() {
                attempt.work(1)?;
                let (origin, value) = match row {
                    Statement::Let {
                        span, initializer, ..
                    } => (*span, initializer),
                    Statement::CopyFieldAssign { span, value, .. } => (*span, value),
                    _ => return Err(mismatch()),
                };
                let owner = self.emit(
                    function,
                    block_id,
                    statement,
                    PlanRole::Statement,
                    origin,
                    None,
                    activation,
                    Some(entry),
                    iteration,
                    None,
                    true,
                )?;
                if !self.expression(
                    function, block_id, statement, value, activation, owner, iteration, false, 1,
                )? {
                    return Ok(false);
                }
            }
            let statement = block.statements().len();
            let origin = self
                .admitted
                .contract()
                .executable
                .origin_with_work(function, block_id, || attempt.work(1))?
                .span;
            let term = block.terminator();
            let selected = match term {
                Terminator::Goto { target } => Some(*target),
                Terminator::Branch {
                    then_target,
                    else_target,
                    ..
                } if function == FunctionId(2) => {
                    if block_id == BasicBlockId(1) {
                        Some(if iteration.unwrap_or(0) < 64 {
                            *then_target
                        } else {
                            *else_target
                        })
                    } else if block_id == BasicBlockId(2) {
                        attempt.work(1)?;
                        let decision = self
                            .census
                            .decisions
                            .get(usize::from(iteration.ok_or_else(mismatch)?))
                            .ok_or_else(mismatch)?;
                        Some(if decision.inner_true {
                            *then_target
                        } else {
                            *else_target
                        })
                    } else {
                        return Err(mismatch());
                    }
                }
                Terminator::Return { .. } => None,
                _ => return Err(mismatch()),
            };
            let terminal_return = matches!(term, Terminator::Return { .. }) && !entry_completed;
            let owner = self.emit(
                function,
                block_id,
                statement,
                PlanRole::Terminator,
                origin,
                None,
                activation,
                Some(entry),
                iteration,
                selected,
                !terminal_return,
            )?;
            match term {
                Terminator::Branch { condition, .. } => {
                    if !self.expression(
                        function, block_id, statement, condition, activation, owner, iteration,
                        false, 1,
                    )? {
                        return Ok(false);
                    }
                }
                Terminator::Return { value } => {
                    if !self.expression(
                        function, block_id, statement, value, activation, owner, iteration, true, 1,
                    )? {
                        return Ok(false);
                    }
                }
                Terminator::Goto { .. } => (),
                _ => return Err(mismatch()),
            }
            let Some(next) = selected else {
                return Ok(entry_completed);
            };
            if function == FunctionId(2) {
                if block_id == BasicBlockId(0) && next == BasicBlockId(1) {
                    iteration = Some(0);
                } else if block_id == BasicBlockId(6) && next == BasicBlockId(1) {
                    iteration = Some(
                        iteration
                            .ok_or_else(mismatch)?
                            .checked_add(1)
                            .ok_or_else(mismatch)?,
                    );
                }
            }
            block_id = next;
        }
        Err(mismatch())
    }

    fn finish(&self) -> Result<(), ExecutionError> {
        let attempt = self.admitted.attempt();
        attempt.work(1)?;
        if self.serial != self.census.totals.reached
            || self.serial as usize != self.proposal.rows.len()
        {
            return Err(mismatch());
        }
        for (index, row) in self.census.rows.iter().enumerate() {
            attempt.work(1)?;
            if self.seen[index] != row.reached {
                return Err(mismatch());
            }
            attempt.work(1)?;
            if self.completed[index] != row.completed {
                return Err(mismatch());
            }
        }
        attempt.work(1)?;
        Ok(())
    }
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &OrderedNominal,
    census: &NominalCensus,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    proposal.require(admitted)?;
    if census.request_id != admitted.attempt().request_identity()
        || census.attempt_id != admitted.attempt().identity()
        || census.root != admitted.attempt().root()
        || census.executable != admitted.contract().executable
    {
        return Err(ExecutionError::integrity("N1 foreign ordered census"));
    }
    cleanup.require_attempt(admitted.attempt())?;
    let attempt = admitted.attempt();
    let mut original = OriginalWalk {
        admitted,
        census,
        proposal,
        serial: 0,
        activation_next: 1,
        seen: [0; MAX_STATIC],
        completed: [0; MAX_STATIC],
    };
    let result = original
        .function(attempt.root(), 0, None, None)
        .and_then(|normal| {
            if !normal && attempt.root() == FunctionId(2) {
                return Err(mismatch());
            }
            original.finish()
        });
    result.map_err(|error| attempt.fail(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_index_and_occurrence_capacity_edges_fail_closed() {
        assert_eq!(
            static_key(FunctionId(6), BasicBlockId(6), 5, PlanRole::Terminator).unwrap(),
            STATIC_KEYS - 1
        );
        assert!(static_key(FunctionId(7), BasicBlockId(0), 0, PlanRole::Statement).is_err());
        assert!(static_key(FunctionId(0), BasicBlockId(7), 0, PlanRole::Statement).is_err());
        assert!(static_key(FunctionId(0), BasicBlockId(0), 6, PlanRole::Statement).is_err());
        assert!(static_key(FunctionId(0), BasicBlockId(0), 0, PlanRole::Expression).is_err());
        assert_eq!(checked_capacity(MAX_DYNAMIC as u32).unwrap(), MAX_DYNAMIC);
        assert!(checked_capacity((MAX_DYNAMIC + 1) as u32).is_err());
        assert_eq!(next_ordinal(u32::MAX - 1).unwrap(), u32::MAX);
        assert!(next_ordinal(u32::MAX).is_err());
    }
}
