//! The next color-free predecessor Task segment, after the checked first Drive.
//!
//! Compute/trap and wide_trap stop with the first callee Drive queued. Short
//! stops with its false-left Eval queued. No child body, return, stop-prefix
//! partition, vacancy, generation, hold, color, or replay authority is claimed.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_cuts::{CutDimension, InitialCutPartitions};
use super::accounted_machine_prefix::{MachineTaskPrefix, PrefixPhase, QueueAction};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FieldId, FunctionId, RecordId, TypedExpr};
use crate::lexer::Span;
use crate::mir::{Statement, Terminator};

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity("N1 next machine-task segment"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NextTaskKind {
    Drive,
    Commit,
    Eval,
    Return,
    Invoke,
    Binary,
    ShortCircuit,
    Select,
    Record,
}

/// Source-bound payloads for continuations whose action contains data beyond
/// the checked static operation, expression origin, and Eval depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NextPayload {
    None,
    Commit(super::accounted_machine_commit_check::CommitDestination),
    CommitField {
        frame: u32,
        local: crate::hir::LocalId,
        record: RecordId,
        field: FieldId,
        block: crate::mir::BasicBlockId,
        statement: usize,
    },
    Invoke {
        function: FunctionId,
        arguments: usize,
    },
    Binary {
        op: BinaryOp,
        ty: ExprType,
    },
    ShortCircuit {
        op: BinaryOp,
        right_operation: u32,
        right_origin: Span,
        depth: u8,
    },
    Select {
        then_target: crate::mir::BasicBlockId,
        else_target: crate::mir::BasicBlockId,
    },
    Record {
        record: RecordId,
        fields: [FieldId; 2],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NextTask {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) kind: NextTaskKind,
    /// The predecessor interpreter starts with runtime frame zero. This is
    /// not an FC6 carrier activation or a color/physical generation.
    pub(super) frame: u32,
    pub(super) operation: u32,
    /// A prospective ordinal for a queued task, when known. `Some` does not
    /// assert reach or completion: a configured gate can cut before its pop.
    /// `None` marks a queued branch whose dynamic ordinal remains unresolved.
    pub(super) nominal_ordinal: Option<u32>,
    pub(super) origin: Span,
    pub(super) expression: Option<Span>,
    /// Zero for non-Eval continuations; Eval's exact expression depth.
    pub(super) depth: u8,
    pub(super) payload: NextPayload,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NextGate {
    Fuel,
    ExpressionDepth,
    CallDepth,
    Storage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NextPhase {
    PopInitialEval,
    EvalFuel,
    ExpressionDepth,
    QueueInvoke,
    QueueBinary,
    QueueShortCircuit,
    QueueRight,
    QueueLeft,
    PopLeftEval,
    LeftFuel,
    LeftDepth,
    QueueLeftInvoke,
    PopInvoke,
    EntryFuel,
    EntryDepth,
    FrameReserve,
    QueueCalleeDrive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NextRow {
    pub(super) phase: NextPhase,
    pub(super) operation: u32,
    pub(super) nominal_ordinal: Option<u32>,
    pub(super) origin: Span,
    /// Current machine diagnostic expression, distinct from queued metadata.
    pub(super) expression: Option<Span>,
    pub(super) queue: [Option<NextTask>; 4],
    pub(super) queue_capacity: u8,
    pub(super) frame_count: u8,
    pub(super) frame_capacity: u8,
    pub(super) slot_count: u8,
    pub(super) slot_capacity: u8,
    pub(super) statement_cursor: u8,
    pub(super) steps: u64,
    pub(super) storage: u64,
    pub(super) prospective_storage: u64,
    pub(super) gate: Option<NextGate>,
}

pub(super) struct NextPrefix {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) rows: Vec<NextRow>,
}

struct State {
    queue: [Option<NextTask>; 4],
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
    fn from_initial(
        attempt: &Attempt<'_>,
        final_row: &super::accounted_machine_prefix::PrefixRow,
    ) -> Result<Self, ExecutionError> {
        let mut state = Self {
            queue: [None; 4],
            queue_len: 0,
            queue_capacity: final_row.queue_capacity,
            frame_count: final_row.frame_count,
            frame_capacity: final_row.frame_capacity,
            slot_count: final_row.slot_count,
            slot_capacity: final_row.slot_capacity,
            statement_cursor: final_row.statement_cursor,
            steps: final_row.steps,
            storage: final_row.storage,
        };
        for (index, queued) in final_row.queue.iter().enumerate() {
            attempt.work(1)?;
            let Some(queued) = queued else { continue };
            let kind = match queued.action {
                QueueAction::Drive => NextTaskKind::Drive,
                QueueAction::Commit => NextTaskKind::Commit,
                QueueAction::Eval => NextTaskKind::Eval,
                QueueAction::Return => NextTaskKind::Return,
            };
            attempt.work(1)?;
            if usize::from(state.queue_len) != index {
                return Err(mismatch(attempt));
            }
            state.queue[index] = Some(NextTask {
                request_id: queued.request_id,
                attempt_id: queued.attempt_id,
                root: queued.root,
                kind,
                frame: queued.frame,
                operation: queued.operation,
                nominal_ordinal: Some(queued.occurrence),
                origin: queued.origin,
                expression: queued.expression,
                depth: if kind == NextTaskKind::Eval { 1 } else { 0 },
                payload: NextPayload::None,
            });
            state.queue_len = state
                .queue_len
                .checked_add(1)
                .ok_or_else(|| mismatch(attempt))?;
        }
        attempt.work(1)?;
        if state.queue_len != state.queue_capacity {
            return Err(mismatch(attempt));
        }
        attempt.work(1)?;
        if state.frame_count != 1 {
            return Err(mismatch(attempt));
        }
        attempt.work(1)?;
        if state.frame_capacity != 1 {
            return Err(mismatch(attempt));
        }
        Ok(state)
    }

    fn row(
        &self,
        phase: NextPhase,
        operation: u32,
        ordinal: Option<u32>,
        origin: Span,
        expression: Option<Span>,
        gate: Option<NextGate>,
    ) -> NextRow {
        NextRow {
            phase,
            operation,
            nominal_ordinal: ordinal,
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
    fn pop(
        &mut self,
        attempt: &Attempt<'_>,
        kind: NextTaskKind,
    ) -> Result<NextTask, ExecutionError> {
        self.queue_len = self
            .queue_len
            .checked_sub(1)
            .ok_or_else(|| mismatch(attempt))?;
        let slot = self
            .queue
            .get_mut(usize::from(self.queue_len))
            .ok_or_else(|| mismatch(attempt))?;
        attempt.work(1)?;
        let value = slot.take().ok_or_else(|| mismatch(attempt))?;
        attempt.work(1)?;
        if value.kind != kind {
            return Err(mismatch(attempt));
        }
        Ok(value)
    }
    fn push(
        &mut self,
        attempt: &Attempt<'_>,
        value: NextTask,
        bytes: usize,
    ) -> Result<Option<NextGate>, ExecutionError> {
        attempt.work(1)?;
        let gate = if self.queue_len == self.queue_capacity {
            self.storage = self
                .storage
                .checked_add(u64::try_from(bytes).map_err(|_| mismatch(attempt))?)
                .ok_or_else(|| mismatch(attempt))?;
            self.queue_capacity = self
                .queue_capacity
                .checked_add(1)
                .ok_or_else(|| mismatch(attempt))?;
            Some(NextGate::Storage)
        } else {
            None
        };
        let slot = self
            .queue
            .get_mut(usize::from(self.queue_len))
            .ok_or_else(|| mismatch(attempt))?;
        attempt.work(1)?;
        if slot.is_some() {
            return Err(mismatch(attempt));
        }
        *slot = Some(value);
        self.queue_len = self
            .queue_len
            .checked_add(1)
            .ok_or_else(|| mismatch(attempt))?;
        Ok(gate)
    }
    fn charge(&mut self, attempt: &Attempt<'_>, unit: u64) -> Result<(), ExecutionError> {
        self.steps = self
            .steps
            .checked_add(unit)
            .ok_or_else(|| mismatch(attempt))?;
        Ok(())
    }
}

fn task(
    attempt: &Attempt<'_>,
    kind: NextTaskKind,
    frame: u32,
    operation: u32,
    nominal_ordinal: Option<u32>,
    origin: Span,
    expression: Option<Span>,
    depth: u8,
) -> NextTask {
    NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        kind,
        frame,
        operation,
        nominal_ordinal,
        origin,
        expression,
        depth,
        payload: NextPayload::None,
    }
}

/// Determine a static operation from the independently extracted source-site
/// ordinal and closure position, never from nominal predecessor links.
fn expression_operation(
    admitted: &AdmittedAttempt<'_, '_>,
    function: FunctionId,
    expression: &TypedExpr,
) -> Result<u32, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let mut position = None;
    for (index, &id) in contract.functions().iter().enumerate() {
        attempt.work(1)?;
        if id == function {
            attempt.work(1)?;
            if position.replace(index).is_some() {
                return Err(mismatch(attempt));
            }
        }
    }
    let position = position.ok_or_else(|| mismatch(attempt))?;
    let mut site_ordinal = None;
    for &(candidate, ordinal) in contract.expressions() {
        attempt.work(1)?;
        if std::ptr::eq(candidate, expression) {
            attempt.work(1)?;
            if site_ordinal.replace(ordinal).is_some() {
                return Err(mismatch(attempt));
            }
        }
    }
    let ordinal = site_ordinal.ok_or_else(|| mismatch(attempt))?;
    let mut matching_site = false;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.ordinal != ordinal {
            continue;
        }
        attempt.work(1)?;
        if site.function != function {
            continue;
        }
        attempt.work(1)?;
        if site.role != super::super::contract::Role::Expression {
            continue;
        }
        attempt.work(1)?;
        if site.origin != expression.span {
            continue;
        }
        attempt.work(1)?;
        if matching_site {
            return Err(mismatch(attempt));
        }
        matching_site = true;
    }
    if !matching_site {
        return Err(mismatch(attempt));
    }
    let index = ordinal
        .checked_add(position)
        .and_then(|n| n.checked_add(1))
        .ok_or_else(|| mismatch(attempt))?;
    u32::try_from(index).map_err(|_| mismatch(attempt))
}

fn entry_operation(
    admitted: &AdmittedAttempt<'_, '_>,
    function: FunctionId,
) -> Result<u32, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let mut position = None;
    for (index, &id) in contract.functions().iter().enumerate() {
        attempt.work(1)?;
        if id == function {
            attempt.work(1)?;
            if position.replace(index).is_some() {
                return Err(mismatch(attempt));
            }
        }
    }
    let position = position.ok_or_else(|| mismatch(attempt))?;
    let mut first = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function == function {
            first = Some(first.map_or(site.ordinal, |old: usize| old.min(site.ordinal)));
        }
    }
    let ordinal = first.ok_or_else(|| mismatch(attempt))?;
    // Invoke first searches the resource operation catalog. Its ordinary
    // branch then verifies the zero-argument callee and obtains its MIR;
    // resource enablement would introduce a different Task/storage prefix.
    let source = contract
        .executable
        .program
        .functions()
        .get(function.0)
        .ok_or_else(|| mismatch(attempt))?;
    attempt.work(1)?;
    if source.id() != function {
        return Err(mismatch(attempt));
    }
    attempt.work(1)?;
    let definition = source.as_ordinary().ok_or_else(|| mismatch(attempt))?;
    attempt.work(1)?;
    if !definition.parameters.is_empty() {
        return Err(mismatch(attempt));
    }
    for operation in &contract.executable.program.resources.operations {
        attempt.work(1)?;
        if operation.function == function {
            return Err(mismatch(attempt));
        }
    }
    let mir = contract
        .executable
        .function_with_work(function, || attempt.work(1))?;
    attempt.work(1)?;
    if mir.cleanup.is_some() {
        return Err(mismatch(attempt));
    }
    u32::try_from(
        ordinal
            .checked_add(position)
            .ok_or_else(|| mismatch(attempt))?,
    )
    .map_err(|_| mismatch(attempt))
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    prefix: &MachineTaskPrefix,
    cuts: &InitialCutPartitions,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<NextPrefix, ExecutionError> {
    let attempt = admitted.attempt();
    macro_rules! require {
        ($condition:expr) => {{
            attempt.work(1)?;
            if !$condition {
                return Err(mismatch(attempt));
            }
        }};
    }
    if prefix.request_id != attempt.request_identity()
        || cuts.request_id != attempt.request_identity()
        || prefix.attempt_id != attempt.identity()
        || cuts.attempt_id != attempt.identity()
        || prefix.root != attempt.root()
        || cuts.root != attempt.root()
        || prefix.executable != admitted.contract().executable
        || cuts.executable != admitted.contract().executable
    {
        return Err(ExecutionError::integrity("N1 foreign next machine segment"));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    let last = prefix.rows.last().ok_or_else(|| mismatch(attempt))?;
    require!(last.phase == PrefixPhase::QueueEval);
    let mut matched_fuel = false;
    let mut matched_storage = false;
    for cut in &cuts.rows {
        attempt.work(1)?;
        if cut.failed_at.is_some() {
            continue;
        }
        attempt.work(1)?;
        if cut.committed.queue_capacity != last.queue_capacity {
            continue;
        }
        attempt.work(1)?;
        if cut.committed.storage != last.storage {
            continue;
        }
        match cut.dimension {
            CutDimension::Fuel => {
                require!(!matched_fuel);
                matched_fuel = true;
            }
            CutDimension::WorkingStorage => {
                require!(!matched_storage);
                matched_storage = true;
            }
        }
    }
    require!(matched_fuel);
    require!(matched_storage);
    let executable = admitted.contract().executable;
    attempt.work(1)?;
    let original = executable.function_with_work(attempt.root(), || attempt.work(1))?;
    let block = original.block(original.entry());
    attempt.work(1)?;
    let expression = if let Some(statement) = block.statements().first() {
        let Statement::Let { initializer, .. } = statement else {
            return Err(mismatch(attempt));
        };
        initializer
    } else {
        let Terminator::Return { value } = block.terminator() else {
            return Err(mismatch(attempt));
        };
        value
    };
    let mut first = None;
    for queued in &last.queue {
        attempt.work(1)?;
        if let Some(queued) = queued {
            first = Some(queued);
        }
    }
    let first = first.ok_or_else(|| mismatch(attempt))?;
    require!(first.action == QueueAction::Eval);
    require!(first.expression == Some(expression.span));
    let mut state = State::from_initial(attempt, last)?;
    let mut branch = 0u8; // 0: seed Call; 1: wide Binary; 2: short And.
    let mut callee = None;
    let mut left = None;
    let mut right = None;
    match attempt.root().0 {
        2 | 3 => {
            let ExprKind::Call {
                function,
                arguments,
            } = &expression.kind
            else {
                return Err(mismatch(attempt));
            };
            require!(*function == FunctionId(0));
            require!(arguments.is_empty());
            callee = Some(*function);
        }
        6 => {
            branch = 1;
            let ExprKind::Binary {
                op: BinaryOp::Subtract,
                left: l,
                right: r,
            } = &expression.kind
            else {
                return Err(mismatch(attempt));
            };
            let ExprKind::Call {
                function,
                arguments,
            } = &l.kind
            else {
                return Err(mismatch(attempt));
            };
            require!(*function == FunctionId(5));
            require!(arguments.is_empty());
            callee = Some(*function);
            left = Some(l.as_ref());
            right = Some(r.as_ref());
        }
        4 => {
            branch = 2;
            let ExprKind::Binary {
                op: BinaryOp::And,
                left: l,
                right: r,
            } = &expression.kind
            else {
                return Err(mismatch(attempt));
            };
            require!(matches!(&l.kind, ExprKind::BoolLiteral(false)));
            left = Some(l.as_ref());
            right = Some(r.as_ref());
        }
        _ => return Err(mismatch(attempt)),
    };
    let last_index = state
        .queue_len
        .checked_sub(1)
        .ok_or_else(|| mismatch(attempt))?;
    let original_task = state.queue[usize::from(last_index)].ok_or_else(|| mismatch(attempt))?;
    let top_operation = original_task.operation;
    let origin = original_task.origin;
    let fuel = admitted.contract().schema().fuel_unit();
    let schedule = admitted.contract().schedule();
    let row_count = match branch {
        0 => 9,
        1 => 15,
        2 => 5,
        _ => return Err(mismatch(attempt)),
    };
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, row_count, cleanup)?;
    let mut emit = |state: &State,
                    phase,
                    operation,
                    ordinal,
                    current_expression,
                    gate|
     -> Result<(), ExecutionError> {
        attempt.work(1)?;
        if rows.len() >= row_count {
            return Err(mismatch(attempt));
        }
        rows.push(state.row(phase, operation, ordinal, origin, current_expression, gate));
        Ok(())
    };
    let popped = state.pop(attempt, NextTaskKind::Eval)?;
    require!(popped.operation == top_operation);
    require!(popped.depth == 1);
    emit(
        &state,
        NextPhase::PopInitialEval,
        top_operation,
        Some(2),
        Some(expression.span),
        None,
    )?;
    state.charge(attempt, fuel)?;
    emit(
        &state,
        NextPhase::EvalFuel,
        top_operation,
        Some(2),
        Some(expression.span),
        Some(NextGate::Fuel),
    )?;
    emit(
        &state,
        NextPhase::ExpressionDepth,
        top_operation,
        Some(2),
        Some(expression.span),
        Some(NextGate::ExpressionDepth),
    )?;

    let mut callee_call = expression;
    let mut callee_ordinal = 3u32;
    if branch == 0 {
        let mut invoke = task(
            attempt,
            NextTaskKind::Invoke,
            0,
            top_operation,
            Some(2),
            origin,
            Some(expression.span),
            0,
        );
        invoke.payload = NextPayload::Invoke {
            function: callee.ok_or_else(|| mismatch(attempt))?,
            arguments: 0,
        };
        let gate = state.push(attempt, invoke, schedule.machine[1])?;
        emit(
            &state,
            NextPhase::QueueInvoke,
            top_operation,
            Some(2),
            Some(expression.span),
            gate,
        )?;
    } else {
        let kind = if branch == 1 {
            NextTaskKind::Binary
        } else {
            NextTaskKind::ShortCircuit
        };
        let mut continuation = task(
            attempt,
            kind,
            0,
            top_operation,
            Some(2),
            origin,
            Some(expression.span),
            0,
        );
        continuation.payload = if branch == 1 {
            NextPayload::Binary {
                op: BinaryOp::Subtract,
                ty: expression.ty,
            }
        } else {
            let right_expr = right.ok_or_else(|| mismatch(attempt))?;
            let right_operation = expression_operation(admitted, attempt.root(), right_expr)?;
            NextPayload::ShortCircuit {
                op: BinaryOp::And,
                right_operation,
                right_origin: right_expr.span,
                depth: 2,
            }
        };
        let gate = state.push(attempt, continuation, schedule.machine[1])?;
        let phase = if branch == 1 {
            NextPhase::QueueBinary
        } else {
            NextPhase::QueueShortCircuit
        };
        emit(
            &state,
            phase,
            top_operation,
            Some(2),
            Some(expression.span),
            gate,
        )?;
        if branch == 1 {
            let right_expr = right.ok_or_else(|| mismatch(attempt))?;
            let right_operation = expression_operation(admitted, attempt.root(), right_expr)?;
            let eval = task(
                attempt,
                NextTaskKind::Eval,
                0,
                right_operation,
                None,
                origin,
                Some(right_expr.span),
                2,
            );
            let gate = state.push(attempt, eval, schedule.machine[1])?;
            emit(
                &state,
                NextPhase::QueueRight,
                right_operation,
                None,
                Some(expression.span),
                gate,
            )?;
        }
        let left_expr = left.ok_or_else(|| mismatch(attempt))?;
        let left_operation = expression_operation(admitted, attempt.root(), left_expr)?;
        let eval = task(
            attempt,
            NextTaskKind::Eval,
            0,
            left_operation,
            Some(3),
            origin,
            Some(left_expr.span),
            2,
        );
        let gate = state.push(attempt, eval, schedule.machine[1])?;
        emit(
            &state,
            NextPhase::QueueLeft,
            left_operation,
            Some(3),
            Some(expression.span),
            gate,
        )?;
        if branch == 2 {
            require!(rows.len() == row_count);
            return Ok(NextPrefix {
                request_id: attempt.request_identity(),
                attempt_id: attempt.identity(),
                root: attempt.root(),
                executable,
                rows,
            });
        }
        let popped = state.pop(attempt, NextTaskKind::Eval)?;
        require!(popped.operation == left_operation);
        require!(popped.depth == 2);
        emit(
            &state,
            NextPhase::PopLeftEval,
            left_operation,
            Some(3),
            Some(left_expr.span),
            None,
        )?;
        state.charge(attempt, fuel)?;
        emit(
            &state,
            NextPhase::LeftFuel,
            left_operation,
            Some(3),
            Some(left_expr.span),
            Some(NextGate::Fuel),
        )?;
        emit(
            &state,
            NextPhase::LeftDepth,
            left_operation,
            Some(3),
            Some(left_expr.span),
            Some(NextGate::ExpressionDepth),
        )?;
        let mut invoke = task(
            attempt,
            NextTaskKind::Invoke,
            0,
            left_operation,
            Some(3),
            origin,
            Some(left_expr.span),
            0,
        );
        invoke.payload = NextPayload::Invoke {
            function: callee.ok_or_else(|| mismatch(attempt))?,
            arguments: 0,
        };
        let gate = state.push(attempt, invoke, schedule.machine[1])?;
        emit(
            &state,
            NextPhase::QueueLeftInvoke,
            left_operation,
            Some(3),
            Some(left_expr.span),
            gate,
        )?;
        callee_call = left_expr;
        callee_ordinal = 4;
    }
    let callee = callee.ok_or_else(|| mismatch(attempt))?;
    let popped = state.pop(attempt, NextTaskKind::Invoke)?;
    let call_operation = popped.operation;
    require!(popped.expression == Some(callee_call.span));
    emit(
        &state,
        NextPhase::PopInvoke,
        call_operation,
        Some(callee_ordinal - 1),
        Some(callee_call.span),
        None,
    )?;
    state.charge(attempt, fuel)?;
    let entry_operation = entry_operation(admitted, callee)?;
    emit(
        &state,
        NextPhase::EntryFuel,
        entry_operation,
        Some(callee_ordinal),
        Some(callee_call.span),
        Some(NextGate::Fuel),
    )?;
    emit(
        &state,
        NextPhase::EntryDepth,
        entry_operation,
        Some(callee_ordinal),
        Some(callee_call.span),
        Some(NextGate::CallDepth),
    )?;
    state.storage = state
        .storage
        .checked_add(u64::try_from(schedule.machine[0]).map_err(|_| mismatch(attempt))?)
        .ok_or_else(|| mismatch(attempt))?;
    state.frame_count = state
        .frame_count
        .checked_add(1)
        .ok_or_else(|| mismatch(attempt))?;
    state.frame_capacity = state
        .frame_capacity
        .checked_add(1)
        .ok_or_else(|| mismatch(attempt))?;
    emit(
        &state,
        NextPhase::FrameReserve,
        entry_operation,
        Some(callee_ordinal),
        Some(callee_call.span),
        Some(NextGate::Storage),
    )?;
    // enter() calls cleanup_frame after installing the new frame. That helper
    // visits the live frames to resolve its ID and performs a second complete
    // canonical MIR function lookup before deciding that cleanup is absent.
    for _ in 0..state.frame_count {
        attempt.work(1)?;
    }
    let cleanup_body = executable.function_with_work(callee, || attempt.work(1))?;
    require!(cleanup_body.cleanup.is_none());
    let drive = task(
        attempt,
        NextTaskKind::Drive,
        1,
        entry_operation,
        Some(callee_ordinal),
        origin,
        None,
        0,
    );
    let gate = state.push(attempt, drive, schedule.machine[1])?;
    emit(
        &state,
        NextPhase::QueueCalleeDrive,
        entry_operation,
        Some(callee_ordinal),
        Some(callee_call.span),
        gate,
    )?;
    require!(rows.len() == row_count);
    Ok(NextPrefix {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable,
        rows,
    })
}
