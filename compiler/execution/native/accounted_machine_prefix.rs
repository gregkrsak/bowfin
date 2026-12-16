//! Source-derived first machine-task prefix for the closed N1 attempt.
//!
//! This stops after the initial root Drive schedules the first initializer or
//! return expression. It is neither the nominal semantic reach order nor a
//! complete configured-stop, Task, geometry, or replay ledger.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_facts::{ColorFreeFact, FactKind};
use super::accounted_occurrences::OrderedNominal;
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanFunction, PlanRole};
use crate::hir::{ExprKind, FunctionId};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Statement, Terminator};

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity("N1 initial machine-task prefix"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QueueAction {
    Drive,
    Commit,
    Eval,
    Return,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct QueuedTask {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) action: QueueAction,
    /// Runtime frame ID (zero at root); not an FC6 carrier activation ID.
    pub(super) frame: u32,
    /// The source operation which queued this work, not a semantic next-work
    /// predecessor. Continuing Drive is created by the preceding statement.
    pub(super) operation: u32,
    pub(super) occurrence: u32,
    pub(super) origin: Span,
    pub(super) expression: Option<Span>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PrefixGate {
    Fuel,
    CallDepth,
    Storage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PrefixPhase {
    EntryFuel,
    EntryDepth,
    FrameReserve,
    QueueRootDrive,
    PopRootDrive,
    FirstSiteFuel,
    QueueContinueDrive,
    SlotReserve,
    SlotUninitialized,
    QueueCommit,
    QueueReturn,
    QueueEval,
}

/// A successful transition, with the queue stored bottom-to-top. For a storage
/// gate, the preceding row is its pre-state and prospective_storage is the
/// prospective cut. A failed gate has only that preceding committed state; it
/// cannot fabricate this successful row or work after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PrefixRow {
    pub(super) phase: PrefixPhase,
    pub(super) operation: u32,
    pub(super) occurrence: u32,
    pub(super) origin: Span,
    pub(super) expression: Option<Span>,
    pub(super) queue: [Option<QueuedTask>; 3],
    pub(super) queue_capacity: u8,
    pub(super) frame_count: u8,
    pub(super) frame_capacity: u8,
    pub(super) slot_count: u8,
    pub(super) slot_capacity: u8,
    /// The first Let advances this cursor before it queues continuation work.
    pub(super) statement_cursor: u8,
    pub(super) steps: u64,
    pub(super) storage: u64,
    pub(super) prospective_storage: u64,
    pub(super) gate: Option<PrefixGate>,
}

pub(super) struct MachineTaskPrefix {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) rows: Vec<PrefixRow>,
}

struct State {
    queue: [Option<QueuedTask>; 3],
    queue_len: u8,
    queue_capacity: u8,
    frame_count: u8,
    frame_capacity: u8,
    slot_count: u8,
    slot_capacity: u8,
    statement_cursor: u8,
    steps: u64,
    storage: u64,
}

impl State {
    fn empty() -> Self {
        Self {
            queue: [None; 3],
            queue_len: 0,
            queue_capacity: 0,
            frame_count: 0,
            frame_capacity: 0,
            slot_count: 0,
            slot_capacity: 0,
            statement_cursor: 0,
            steps: 0,
            storage: 0,
        }
    }

    fn row(
        &self,
        phase: PrefixPhase,
        operation: u32,
        occurrence: u32,
        origin: Span,
        expression: Option<Span>,
        gate: Option<PrefixGate>,
    ) -> PrefixRow {
        PrefixRow {
            phase,
            operation,
            occurrence,
            origin,
            expression,
            queue: self.queue,
            queue_capacity: self.queue_capacity,
            frame_count: self.frame_count,
            frame_capacity: self.frame_capacity,
            slot_count: self.slot_count,
            slot_capacity: self.slot_capacity,
            statement_cursor: self.statement_cursor,
            steps: self.steps,
            storage: self.storage,
            prospective_storage: self.storage,
            gate,
        }
    }

    fn add_storage(&mut self, attempt: &Attempt<'_>, bytes: usize) -> Result<(), ExecutionError> {
        let bytes = u64::try_from(bytes).map_err(|_| mismatch(attempt))?;
        self.storage = self
            .storage
            .checked_add(bytes)
            .ok_or_else(|| mismatch(attempt))?;
        Ok(())
    }

    fn push(
        &mut self,
        attempt: &Attempt<'_>,
        task: QueuedTask,
        task_bytes: usize,
    ) -> Result<Option<PrefixGate>, ExecutionError> {
        attempt.work(1)?;
        let gate = if self.queue_len == self.queue_capacity {
            self.add_storage(attempt, task_bytes)?;
            self.queue_capacity = self
                .queue_capacity
                .checked_add(1)
                .ok_or_else(|| mismatch(attempt))?;
            Some(PrefixGate::Storage)
        } else {
            None
        };
        let at = usize::from(self.queue_len);
        let slot = self.queue.get_mut(at).ok_or_else(|| mismatch(attempt))?;
        attempt.work(1)?;
        if slot.is_some() {
            return Err(mismatch(attempt));
        }
        *slot = Some(task);
        self.queue_len = self
            .queue_len
            .checked_add(1)
            .ok_or_else(|| mismatch(attempt))?;
        Ok(gate)
    }

    fn pop(&mut self, attempt: &Attempt<'_>, expected: QueuedTask) -> Result<(), ExecutionError> {
        self.queue_len = self
            .queue_len
            .checked_sub(1)
            .ok_or_else(|| mismatch(attempt))?;
        let slot = self
            .queue
            .get_mut(usize::from(self.queue_len))
            .ok_or_else(|| mismatch(attempt))?;
        attempt.work(1)?;
        if slot.take() != Some(expected) {
            return Err(mismatch(attempt));
        }
        Ok(())
    }
}

fn task(
    attempt: &Attempt<'_>,
    action: QueueAction,
    operation: u32,
    occurrence: u32,
    origin: Span,
    expression: Option<Span>,
) -> QueuedTask {
    QueuedTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        action,
        frame: 0,
        operation,
        occurrence,
        origin,
        expression,
    }
}

fn source_row<'a>(
    attempt: &Attempt<'_>,
    facts: &'a [ColorFreeFact],
    operation: u32,
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
    role: PlanRole,
) -> Result<&'a ColorFreeFact, ExecutionError> {
    macro_rules! require {
        ($condition:expr) => {{
            attempt.work(1)?;
            if !$condition {
                return Err(mismatch(attempt));
            }
        }};
    }
    for fact in facts {
        attempt.work(1)?;
        if fact.operation != operation {
            continue;
        }
        require!(fact.request_id == attempt.request_identity());
        require!(fact.attempt_id == attempt.identity());
        require!(fact.root == attempt.root());
        require!(fact.function == function);
        require!(fact.block == block);
        require!(fact.statement == statement);
        require!(fact.role == role);
        return Ok(fact);
    }
    Err(mismatch(attempt))
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    facts: &[ColorFreeFact],
    ordered: &OrderedNominal,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<MachineTaskPrefix, ExecutionError> {
    let attempt = admitted.attempt();
    macro_rules! require {
        ($condition:expr) => {{
            attempt.work(1)?;
            if !$condition {
                return Err(mismatch(attempt));
            }
        }};
    }
    cleanup.require_attempt(attempt)?;
    if admitted.contract().entry() != attempt.root()
        || ordered.request_id != attempt.request_identity()
        || ordered.attempt_id != attempt.identity()
        || ordered.root != attempt.root()
        || ordered.executable != admitted.contract().executable
        || facts.first().map_or(true, |fact| {
            fact.request_id != attempt.request_identity()
                || fact.attempt_id != attempt.identity()
                || fact.root != attempt.root()
                || fact.executable != admitted.contract().executable
        })
    {
        return Err(ExecutionError::integrity(
            "N1 foreign initial machine prefix",
        ));
    }
    attempt.require_executable(admitted.contract().executable)?;

    // The already checked candidate has one root function and an independently
    // source-validated nominal prefix. Recheck exact keys before using either.
    let mut root = None;
    for function in functions {
        attempt.work(1)?;
        if function.id == attempt.root() {
            attempt.work(1)?;
            if root.replace(function).is_some() {
                return Err(mismatch(attempt));
            }
        }
    }
    let root = root.ok_or_else(|| mismatch(attempt))?;
    // This prefix intentionally contains no resource or expression-temporary
    // actions. Establish that from the retained approved MIR, rather than
    // inferring it from the fixture's source spelling or from candidate rows.
    attempt.work(1)?;
    let original = admitted.contract().executable.function(root.id)?;
    require!(original.entry() == root.entry);
    require!(original.cleanup.is_none());
    require!(original.temporaries.is_none());
    // Machine::new starts without a replay controller. Machine::start first
    // checks that controller and scans the retained catalog for a root trusted
    // operation, before charging entry fuel. This closed fixture must have no
    // such dispatch; a future controlled session requires its own proof.
    let operations = &admitted.contract().executable.program.resources.operations;
    for operation in operations {
        attempt.work(1)?;
        if operation.function == root.id {
            return Err(mismatch(attempt));
        }
    }
    require!(operations.is_empty());
    let block = root
        .blocks
        .get(root.entry.0)
        .ok_or_else(|| mismatch(attempt))?;
    require!(block.id == root.entry);

    let [entry, site, expression, ..] = ordered.rows.as_slice() else {
        return Err(mismatch(attempt));
    };
    require!(entry.ordinal == 0);
    require!(entry.function == root.id);
    require!(entry.block == root.entry);
    require!(entry.role == PlanRole::Entry);
    require!(entry.activation == 0);
    require!(entry.predecessor.is_none());
    require!(site.ordinal == 1);
    require!(site.function == root.id);
    require!(site.block == root.entry);
    require!(site.statement == 0);
    require!(site.predecessor == Some(0));
    require!(expression.ordinal == 2);
    require!(expression.function == root.id);
    require!(expression.block == root.entry);
    require!(expression.statement == 0);
    require!(expression.role == PlanRole::Expression);
    require!(expression.predecessor == Some(1));
    let entry_fact = source_row(
        attempt,
        facts,
        entry.operation,
        root.id,
        root.entry,
        usize::MAX,
        PlanRole::Entry,
    )?;
    let entry_span = admitted
        .contract()
        .executable
        .program
        .function(root.id)
        .span();
    require!(entry_fact.origin == entry_span);
    require!(entry.origin == entry_span);
    require!(
        matches!(entry_fact.kind, FactKind::Entry { entry: block_id, parameters: 0, parameter: None }
        if block_id == root.entry)
    );

    let (is_let, site_span, expr, let_local) = if let Some(statement) = block.statements.first() {
        require!(matches!(attempt.root(), FunctionId(2) | FunctionId(3)));
        attempt.work(1)?;
        let Statement::Let {
            local,
            initializer,
            span,
        } = statement
        else {
            return Err(mismatch(attempt));
        };
        (true, *span, initializer, Some(*local))
    } else {
        require!(matches!(attempt.root(), FunctionId(4) | FunctionId(6)));
        attempt.work(1)?;
        let Terminator::Return { value } = &block.terminator else {
            return Err(mismatch(attempt));
        };
        (false, block.origin.span, value, None)
    };
    let site_role = if is_let {
        PlanRole::Statement
    } else {
        PlanRole::Terminator
    };
    let site_fact = source_row(
        attempt,
        facts,
        site.operation,
        root.id,
        root.entry,
        0,
        site_role,
    )?;
    let expression_fact = source_row(
        attempt,
        facts,
        expression.operation,
        root.id,
        root.entry,
        0,
        PlanRole::Expression,
    )?;
    require!(site.role == site_role);
    require!(site.origin == site_span);
    require!(site_fact.origin == site_span);
    require!(expression.origin == expr.span);
    require!(expression_fact.origin == expr.span);
    require!(expression_fact.parent_operation == Some(site.operation));
    if is_let {
        require!(matches!(site_fact.kind, FactKind::Let { local, .. }
            if Some(local) == let_local));
        require!(matches!(&expr.kind, ExprKind::Call { .. }));
        require!(matches!(expression_fact.kind, FactKind::Call { .. }));
    } else {
        require!(matches!(site_fact.kind, FactKind::Return));
        require!(matches!(&expr.kind, ExprKind::Binary { .. }));
        require!(matches!(expression_fact.kind, FactKind::Binary { .. }));
    }

    let schedule = admitted.contract().schedule();
    require!(schedule.machine[0] != 0);
    require!(schedule.machine[1] != 0);
    require!(schedule.machine[3] != 0);
    let row_count = if is_let { 11 } else { 8 };
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, row_count, cleanup)?;
    let mut state = State::empty();
    let mut emit = |state: &State,
                    phase,
                    operation,
                    occurrence,
                    origin,
                    expression,
                    gate|
     -> Result<(), ExecutionError> {
        attempt.work(1)?;
        if rows.len() >= row_count {
            return Err(mismatch(attempt));
        }
        rows.push(state.row(phase, operation, occurrence, origin, expression, gate));
        Ok(())
    };

    state.steps = state
        .steps
        .checked_add(admitted.contract().schema().fuel_unit())
        .ok_or_else(|| mismatch(attempt))?;
    emit(
        &state,
        PrefixPhase::EntryFuel,
        entry.operation,
        0,
        entry_span,
        None,
        Some(PrefixGate::Fuel),
    )?;
    emit(
        &state,
        PrefixPhase::EntryDepth,
        entry.operation,
        0,
        entry_span,
        None,
        Some(PrefixGate::CallDepth),
    )?;
    state.add_storage(attempt, schedule.machine[0])?;
    state.frame_count = 1;
    state.frame_capacity = 1;
    emit(
        &state,
        PrefixPhase::FrameReserve,
        entry.operation,
        0,
        entry_span,
        None,
        Some(PrefixGate::Storage),
    )?;
    let initial_drive = task(
        attempt,
        QueueAction::Drive,
        entry.operation,
        0,
        entry_span,
        None,
    );
    let gate = state.push(attempt, initial_drive, schedule.machine[1])?;
    emit(
        &state,
        PrefixPhase::QueueRootDrive,
        entry.operation,
        0,
        entry_span,
        None,
        gate,
    )?;
    state.pop(attempt, initial_drive)?;
    emit(
        &state,
        PrefixPhase::PopRootDrive,
        entry.operation,
        0,
        entry_span,
        None,
        None,
    )?;

    state.steps = state
        .steps
        .checked_add(admitted.contract().schema().fuel_unit())
        .ok_or_else(|| mismatch(attempt))?;
    emit(
        &state,
        PrefixPhase::FirstSiteFuel,
        site.operation,
        1,
        site_span,
        None,
        Some(PrefixGate::Fuel),
    )?;
    if is_let {
        state.statement_cursor = state
            .statement_cursor
            .checked_add(1)
            .ok_or_else(|| mismatch(attempt))?;
        let continuation = task(
            attempt,
            QueueAction::Drive,
            site.operation,
            1,
            site_span,
            None,
        );
        let gate = state.push(attempt, continuation, schedule.machine[1])?;
        emit(
            &state,
            PrefixPhase::QueueContinueDrive,
            site.operation,
            1,
            site_span,
            None,
            gate,
        )?;
        state.add_storage(attempt, schedule.machine[3])?;
        state.slot_capacity = 1;
        emit(
            &state,
            PrefixPhase::SlotReserve,
            site.operation,
            1,
            site_span,
            None,
            Some(PrefixGate::Storage),
        )?;
        state.slot_count = 1;
        emit(
            &state,
            PrefixPhase::SlotUninitialized,
            site.operation,
            1,
            site_span,
            None,
            None,
        )?;
        let commit = task(
            attempt,
            QueueAction::Commit,
            site.operation,
            1,
            site_span,
            None,
        );
        let gate = state.push(attempt, commit, schedule.machine[1])?;
        emit(
            &state,
            PrefixPhase::QueueCommit,
            site.operation,
            1,
            site_span,
            None,
            gate,
        )?;
    } else {
        let ret = task(
            attempt,
            QueueAction::Return,
            site.operation,
            1,
            site_span,
            None,
        );
        let gate = state.push(attempt, ret, schedule.machine[1])?;
        emit(
            &state,
            PrefixPhase::QueueReturn,
            site.operation,
            1,
            site_span,
            None,
            gate,
        )?;
    }
    let eval = task(
        attempt,
        QueueAction::Eval,
        expression.operation,
        2,
        site_span,
        Some(expr.span),
    );
    let gate = state.push(attempt, eval, schedule.machine[1])?;
    emit(
        &state,
        PrefixPhase::QueueEval,
        expression.operation,
        2,
        site_span,
        Some(expr.span),
        gate,
    )?;
    if rows.len() != row_count {
        return Err(mismatch(attempt));
    }
    Ok(MachineTaskPrefix {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        rows,
    })
}
