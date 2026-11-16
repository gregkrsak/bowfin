//! One more color-free predecessor Task segment after the checked first expression.
//!
//! The two seed calls stop with their first return operand queued. The short
//! root skips its RHS and completes the ordinary Bool return. These private
//! diagnostic Task projections issue no authority.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_next::{
    NextGate, NextPayload, NextPhase, NextPrefix, NextRow, NextTask, NextTaskKind,
};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FunctionId, TypedExpr, ValueType};
use crate::lexer::Span;
use crate::mir::Terminator;

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity(
        "N1 following machine-task segment",
    ))
}

fn require_paid(
    attempt: &Attempt<'_>,
    condition: impl FnOnce() -> bool,
) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if condition() {
        Ok(())
    } else {
        Err(mismatch(attempt))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FollowPhase {
    PopCalleeDrive,
    ReturnFuel,
    QueueReturn,
    QueueOperandEval,
    PopShortLeftEval,
    ShortLeftFuel,
    ShortLeftDepth,
    ValueReserve,
    ValuePublish,
    PopShortCircuit,
    ConsumeShortLeft,
    ReserveShortResult,
    PublishShortResult,
    PopShortReturn,
    ConsumeShortReturn,
    ReserveShortDelivery,
    PublishShortDelivery,
    RetireShortFrame,
    DeliverShortRoot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FollowRow {
    pub(super) phase: FollowPhase,
    pub(super) operation: u32,
    pub(super) nominal_ordinal: Option<u32>,
    pub(super) origin: Span,
    /// Current diagnostic expression, distinct from a queued Eval's span.
    pub(super) expression: Option<Span>,
    pub(super) queue: [Option<NextTask>; 5],
    pub(super) queue_capacity: u8,
    pub(super) frame_count: u8,
    pub(super) frame_capacity: u8,
    pub(super) slot_count: u8,
    pub(super) slot_capacity: u8,
    pub(super) statement_cursor: u8,
    pub(super) values_len: u8,
    pub(super) values_capacity: u8,
    pub(super) value: Option<bool>,
    /// Ordinary detached Bool between consumption and re-publication.
    pub(super) pending_value: Option<bool>,
    /// Terminal delivery is distinct from a value on the machine stack.
    pub(super) delivered: Option<bool>,
    pub(super) steps: u64,
    pub(super) storage: u64,
    pub(super) prospective_storage: u64,
    pub(super) gate: Option<NextGate>,
}

pub(super) struct FollowPrefix {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) rows: Vec<FollowRow>,
}

struct State {
    queue: [Option<NextTask>; 5],
    queue_len: u8,
    queue_capacity: u8,
    frame_count: u8,
    frame_capacity: u8,
    slot_count: u8,
    slot_capacity: u8,
    statement_cursor: u8,
    values_len: u8,
    values_capacity: u8,
    value: Option<bool>,
    pending_value: Option<bool>,
    delivered: Option<bool>,
    steps: u64,
    storage: u64,
}

impl State {
    fn from_next(attempt: &Attempt<'_>, row: &NextRow) -> Result<Self, ExecutionError> {
        let mut queue = [None; 5];
        let mut len = 0_u8;
        let mut gap = false;
        for (index, item) in row.queue.iter().copied().enumerate() {
            attempt.work(1)?;
            if item.is_none() {
                gap = true;
                continue;
            }
            if gap || index != usize::from(len) {
                return Err(mismatch(attempt));
            }
            queue[index] = item;
            len = len.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        }
        if len != row.queue_capacity {
            return Err(mismatch(attempt));
        }
        Ok(Self {
            queue,
            queue_len: len,
            queue_capacity: row.queue_capacity,
            frame_count: row.frame_count,
            frame_capacity: row.frame_capacity,
            slot_count: row.slot_count,
            slot_capacity: row.slot_capacity,
            statement_cursor: row.statement_cursor,
            values_len: 0,
            values_capacity: 0,
            value: None,
            pending_value: None,
            delivered: None,
            steps: row.steps,
            storage: row.storage,
        })
    }
    fn row(
        &self,
        phase: FollowPhase,
        operation: u32,
        ordinal: Option<u32>,
        origin: Span,
        expression: Option<Span>,
        gate: Option<NextGate>,
        prospective_storage: u64,
    ) -> FollowRow {
        FollowRow {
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
            values_len: self.values_len,
            values_capacity: self.values_capacity,
            value: self.value,
            pending_value: self.pending_value,
            delivered: self.delivered,
            steps: self.steps,
            storage: self.storage,
            prospective_storage,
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
        let item = slot.take().ok_or_else(|| mismatch(attempt))?;
        if item.kind != kind {
            return Err(mismatch(attempt));
        }
        Ok(item)
    }
    fn push(
        &mut self,
        attempt: &Attempt<'_>,
        item: NextTask,
        task_bytes: usize,
    ) -> Result<Option<NextGate>, ExecutionError> {
        attempt.work(1)?;
        let gate = if self.queue_len == self.queue_capacity {
            self.storage = self
                .storage
                .checked_add(u64::try_from(task_bytes).map_err(|_| mismatch(attempt))?)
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
        if slot.is_some() {
            return Err(mismatch(attempt));
        }
        *slot = Some(item);
        self.queue_len = self
            .queue_len
            .checked_add(1)
            .ok_or_else(|| mismatch(attempt))?;
        Ok(gate)
    }
    fn fuel(&mut self, attempt: &Attempt<'_>, unit: u64) -> Result<(), ExecutionError> {
        self.steps = self
            .steps
            .checked_add(unit)
            .ok_or_else(|| mismatch(attempt))?;
        Ok(())
    }

    fn consume_short_bool(&mut self, attempt: &Attempt<'_>) -> Result<(), ExecutionError> {
        require_paid(attempt, || self.values_len == 1)?;
        require_paid(attempt, || self.value == Some(false))?;
        require_paid(attempt, || self.pending_value.is_none())?;
        self.pending_value = self.value.take();
        self.values_len = 0;
        Ok(())
    }

    fn republish_short_bool(&mut self, attempt: &Attempt<'_>) -> Result<(), ExecutionError> {
        require_paid(attempt, || self.values_len == 0)?;
        require_paid(attempt, || self.values_capacity == 1)?;
        require_paid(attempt, || self.value.is_none())?;
        require_paid(attempt, || self.pending_value == Some(false))?;
        self.value = self.pending_value.take();
        self.values_len = 1;
        Ok(())
    }
}

fn task(
    attempt: &Attempt<'_>,
    kind: NextTaskKind,
    frame: u32,
    operation: u32,
    ordinal: Option<u32>,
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
        nominal_ordinal: ordinal,
        origin,
        expression,
        depth,
        payload: NextPayload::None,
    }
}

/// Producer-side source lookup; the checker must derive the operation IDs by
/// its own original-MIR/Contract walk rather than calling this helper.
fn source_operation(
    admitted: &AdmittedAttempt<'_, '_>,
    function: FunctionId,
    origin: Span,
    expression: Option<&TypedExpr>,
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
    let mut ordinal = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function != function {
            continue;
        }
        attempt.work(1)?;
        if site.origin != origin {
            continue;
        }
        let expected = if expression.is_some() {
            super::super::contract::Role::Expression
        } else {
            super::super::contract::Role::Terminator
        };
        attempt.work(1)?;
        if site.role != expected {
            continue;
        }
        if let Some(expr) = expression {
            let mut pointer = false;
            for &(source, site_ordinal) in contract.expressions() {
                attempt.work(1)?;
                if site_ordinal != site.ordinal {
                    continue;
                }
                attempt.work(1)?;
                if std::ptr::eq(source, expr) {
                    pointer = true;
                }
            }
            if !pointer {
                continue;
            }
        }
        attempt.work(1)?;
        if ordinal.replace(site.ordinal).is_some() {
            return Err(mismatch(attempt));
        }
    }
    let ordinal = ordinal.ok_or_else(|| mismatch(attempt))?;
    let index = ordinal
        .checked_add(position)
        .and_then(|n| n.checked_add(1))
        .ok_or_else(|| mismatch(attempt))?;
    u32::try_from(index).map_err(|_| mismatch(attempt))
}

fn source_entry_operation(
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
            attempt.work(1)?;
            first = Some(first.map_or(site.ordinal, |old: usize| old.min(site.ordinal)));
        }
    }
    let ordinal = first.ok_or_else(|| mismatch(attempt))?;
    u32::try_from(
        ordinal
            .checked_add(position)
            .ok_or_else(|| mismatch(attempt))?,
    )
    .map_err(|_| mismatch(attempt))
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    next: &NextPrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<FollowPrefix, ExecutionError> {
    let attempt = admitted.attempt();
    if next.request_id != attempt.request_identity()
        || next.attempt_id != attempt.identity()
        || next.root != attempt.root()
        || next.executable != admitted.contract().executable
    {
        return Err(ExecutionError::integrity(
            "N1 foreign following machine segment",
        ));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    let last = next.rows.last().ok_or_else(|| mismatch(attempt))?;
    let short = attempt.root() == FunctionId(4);
    let callee = match attempt.root().0 {
        2 | 3 => Some(FunctionId(0)),
        6 => Some(FunctionId(5)),
        4 => None,
        _ => return Err(mismatch(attempt)),
    };
    require_paid(attempt, || {
        last.phase
            == if short {
                NextPhase::QueueLeft
            } else {
                NextPhase::QueueCalleeDrive
            }
    })?;
    let schedule = admitted.contract().schedule();
    let task_bytes = u64::try_from(schedule.machine[1]).map_err(|_| mismatch(attempt))?;
    let value_bytes = u64::try_from(schedule.machine[2]).map_err(|_| mismatch(attempt))?;
    let expected_capacity = if short {
        3
    } else if callee == Some(FunctionId(5)) {
        4
    } else {
        3
    };
    let expected_storage = u64::try_from(schedule.machine[0])
        .map_err(|_| mismatch(attempt))?
        .checked_mul(if short { 1 } else { 2 })
        .ok_or_else(|| mismatch(attempt))?
        .checked_add(
            task_bytes
                .checked_mul(expected_capacity)
                .ok_or_else(|| mismatch(attempt))?,
        )
        .and_then(|n| {
            n.checked_add(if callee == Some(FunctionId(0)) {
                u64::try_from(schedule.machine[3]).ok()?
            } else {
                0
            })
        })
        .ok_or_else(|| mismatch(attempt))?;
    require_paid(attempt, || last.storage == expected_storage)?;
    require_paid(attempt, || last.queue_capacity == expected_capacity as u8)?;
    require_paid(attempt, || last.frame_count == if short { 1 } else { 2 })?;
    require_paid(attempt, || last.frame_capacity == last.frame_count)?;
    require_paid(attempt, || {
        last.slot_count == if callee == Some(FunctionId(0)) { 1 } else { 0 }
    })?;
    require_paid(attempt, || last.slot_capacity == last.slot_count)?;
    let executable = admitted.contract().executable;
    let mut state = State::from_next(attempt, last)?;
    let top = state.queue[usize::from(
        state
            .queue_len
            .checked_sub(1)
            .ok_or_else(|| mismatch(attempt))?,
    )]
    .ok_or_else(|| mismatch(attempt))?;
    require_paid(attempt, || top.request_id == attempt.request_identity())?;
    require_paid(attempt, || top.attempt_id == attempt.identity())?;
    require_paid(attempt, || top.root == attempt.root())?;
    require_paid(attempt, || {
        top.kind
            == if short {
                NextTaskKind::Eval
            } else {
                NextTaskKind::Drive
            }
    })?;
    require_paid(attempt, || top.frame == if short { 0 } else { 1 })?;
    require_paid(attempt, || top.payload == NextPayload::None)?;
    let count = if short { 15 } else { 4 };
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, count, cleanup)?;
    let mut emit = |state: &State,
                    phase,
                    operation,
                    ordinal,
                    origin,
                    expression,
                    gate,
                    prospective|
     -> Result<(), ExecutionError> {
        attempt.work(1)?;
        if rows.len() >= count {
            return Err(mismatch(attempt));
        }
        rows.push(state.row(
            phase,
            operation,
            ordinal,
            origin,
            expression,
            gate,
            prospective,
        ));
        Ok(())
    };
    let fuel = admitted.contract().schema().fuel_unit();
    if let Some(callee) = callee {
        let source_entry = source_entry_operation(admitted, callee)?;
        require_paid(attempt, || top.operation == source_entry)?;
        require_paid(attempt, || top.depth == 0)?;
        let declared = executable
            .program
            .functions()
            .get(callee.0)
            .ok_or_else(|| mismatch(attempt))?;
        require_paid(attempt, || declared.id() == callee)?;
        attempt.work(1)?;
        let ordinary = declared.as_ordinary().ok_or_else(|| mismatch(attempt))?;
        require_paid(attempt, || ordinary.parameters.is_empty())?;
        for resource in &executable.program.resources.operations {
            require_paid(attempt, || resource.function != callee)?;
        }
        let popped = state.pop(attempt, NextTaskKind::Drive)?;
        emit(
            &state,
            FollowPhase::PopCalleeDrive,
            popped.operation,
            popped.nominal_ordinal,
            popped.origin,
            None,
            None,
            state.storage,
        )?;
        // Machine::drive resolves the live frame; cleanup_enter_block first
        // resolves it again and scans the callee MIR for its cleanup flow.
        // Both visits precede the drive's own function/origin lookup.
        for _ in 0..2 {
            for frame in 0..state.frame_count {
                attempt.work(1)?;
                if u32::from(frame) == popped.frame {
                    break;
                }
            }
        }
        let cleanup_mir = executable.function_with_work(callee, || attempt.work(1))?;
        require_paid(attempt, || cleanup_mir.cleanup.is_none())?;
        let mir = executable.function_with_work(callee, || attempt.work(1))?;
        require_paid(attempt, || std::ptr::eq(cleanup_mir, mir))?;
        let mut blocks = 0_usize;
        for _ in mir.blocks() {
            attempt.work(1)?;
            blocks = blocks.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        }
        require_paid(attempt, || blocks == 1)?;
        let block = mir.block(mir.entry());
        require_paid(attempt, || block.statements().is_empty())?;
        let Terminator::Return { value } = block.terminator() else {
            return Err(mismatch(attempt));
        };
        require_paid(attempt, || {
            if callee == FunctionId(0) {
                matches!(&value.kind, ExprKind::RecordConstruct { fields, .. } if fields.len() == 2)
            } else {
                matches!(&value.kind, ExprKind::FormedRangeLiteral(i64::MIN))
            }
        })?;
        let origin = executable
            .origin_with_work(callee, mir.entry(), || attempt.work(1))?
            .span;
        let ret_op = source_operation(admitted, callee, origin, None)?;
        let expr_op = source_operation(admitted, callee, value.span, Some(value))?;
        let ret_ordinal = top
            .nominal_ordinal
            .ok_or_else(|| mismatch(attempt))?
            .checked_add(1)
            .ok_or_else(|| mismatch(attempt))?;
        state.fuel(attempt, fuel)?;
        emit(
            &state,
            FollowPhase::ReturnFuel,
            ret_op,
            Some(ret_ordinal),
            origin,
            None,
            Some(NextGate::Fuel),
            state.storage,
        )?;
        // The successful fuel gate precedes temporary_point's separate MIR
        // lookup. No N1 temporary region exists; a region would introduce
        // additional Task and storage work outside this finite segment.
        let temporary_mir = executable.function_with_work(callee, || attempt.work(1))?;
        require_paid(attempt, || std::ptr::eq(temporary_mir, mir))?;
        require_paid(attempt, || temporary_mir.temporaries.is_none())?;
        let continuation = task(
            attempt,
            NextTaskKind::Return,
            1,
            ret_op,
            Some(ret_ordinal),
            origin,
            None,
            0,
        );
        let gate = state.push(attempt, continuation, schedule.machine[1])?;
        if gate.is_some() {
            return Err(mismatch(attempt));
        }
        emit(
            &state,
            FollowPhase::QueueReturn,
            ret_op,
            Some(ret_ordinal),
            origin,
            None,
            None,
            state.storage,
        )?;
        let operand = task(
            attempt,
            NextTaskKind::Eval,
            1,
            expr_op,
            None,
            origin,
            Some(value.span),
            1,
        );
        let gate = state.push(attempt, operand, schedule.machine[1])?;
        if gate != Some(NextGate::Storage) {
            return Err(mismatch(attempt));
        }
        emit(
            &state,
            FollowPhase::QueueOperandEval,
            expr_op,
            None,
            origin,
            None,
            gate,
            state.storage,
        )?;
    } else {
        let original = executable.function_with_work(attempt.root(), || attempt.work(1))?;
        let mut blocks = 0_usize;
        for _ in original.blocks() {
            attempt.work(1)?;
            blocks = blocks.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        }
        require_paid(attempt, || blocks == 1)?;
        let block = original.block(original.entry());
        require_paid(attempt, || block.statements().is_empty())?;
        let Terminator::Return { value } = block.terminator() else {
            return Err(mismatch(attempt));
        };
        let ExprKind::Binary {
            op: BinaryOp::And,
            left,
            right,
        } = &value.kind
        else {
            return Err(mismatch(attempt));
        };
        require_paid(attempt, || {
            matches!(&left.kind, ExprKind::BoolLiteral(false))
        })?;
        require_paid(attempt, || left.ty == ExprType::Bool)?;
        let left_op = source_operation(admitted, attempt.root(), left.span, Some(left))?;
        require_paid(attempt, || top.operation == left_op)?;
        require_paid(attempt, || top.depth == 2)?;
        require_paid(attempt, || top.expression == Some(left.span))?;
        let popped = state.pop(attempt, NextTaskKind::Eval)?;
        emit(
            &state,
            FollowPhase::PopShortLeftEval,
            left_op,
            popped.nominal_ordinal,
            popped.origin,
            Some(left.span),
            None,
            state.storage,
        )?;
        state.fuel(attempt, fuel)?;
        emit(
            &state,
            FollowPhase::ShortLeftFuel,
            left_op,
            popped.nominal_ordinal,
            popped.origin,
            Some(left.span),
            Some(NextGate::Fuel),
            state.storage,
        )?;
        emit(
            &state,
            FollowPhase::ShortLeftDepth,
            left_op,
            popped.nominal_ordinal,
            popped.origin,
            Some(left.span),
            Some(NextGate::ExpressionDepth),
            state.storage,
        )?;
        let prospective = state
            .storage
            .checked_add(value_bytes)
            .ok_or_else(|| mismatch(attempt))?;
        emit(
            &state,
            FollowPhase::ValueReserve,
            left_op,
            popped.nominal_ordinal,
            popped.origin,
            Some(left.span),
            Some(NextGate::Storage),
            prospective,
        )?;
        state.storage = prospective;
        state.values_capacity = 1;
        state.values_len = 1;
        state.value = Some(false);
        emit(
            &state,
            FollowPhase::ValuePublish,
            left_op,
            popped.nominal_ordinal,
            popped.origin,
            Some(left.span),
            None,
            state.storage,
        )?;

        let origin = executable
            .origin_with_work(attempt.root(), original.entry(), || attempt.work(1))?
            .span;
        let site_op = source_operation(admitted, attempt.root(), origin, None)?;
        let expression_op = source_operation(admitted, attempt.root(), value.span, Some(value))?;
        let right_op = source_operation(admitted, attempt.root(), right.span, Some(right))?;
        let mut shortcut = task(
            attempt,
            NextTaskKind::ShortCircuit,
            0,
            expression_op,
            Some(2),
            origin,
            Some(value.span),
            0,
        );
        shortcut.payload = NextPayload::ShortCircuit {
            op: BinaryOp::And,
            right_operation: right_op,
            right_origin: right.span,
            depth: 2,
        };
        let ret = task(
            attempt,
            NextTaskKind::Return,
            0,
            site_op,
            Some(1),
            origin,
            None,
            0,
        );
        require_paid(attempt, || original.cleanup.is_none())?;
        require_paid(attempt, || original.temporaries.is_none())?;
        let declaration = executable
            .program
            .functions()
            .get(attempt.root().0)
            .ok_or_else(|| mismatch(attempt))?;
        require_paid(attempt, || declaration.id() == attempt.root())?;
        attempt.work(1)?;
        let ordinary = declaration.as_ordinary().ok_or_else(|| mismatch(attempt))?;
        require_paid(attempt, || ordinary.return_type == Some(ValueType::Bool))?;

        for (continuation, [pop, consume, reserve, publish]) in [
            (
                shortcut,
                [
                    FollowPhase::PopShortCircuit,
                    FollowPhase::ConsumeShortLeft,
                    FollowPhase::ReserveShortResult,
                    FollowPhase::PublishShortResult,
                ],
            ),
            (
                ret,
                [
                    FollowPhase::PopShortReturn,
                    FollowPhase::ConsumeShortReturn,
                    FollowPhase::ReserveShortDelivery,
                    FollowPhase::PublishShortDelivery,
                ],
            ),
        ] {
            let top = usize::from(state.queue_len)
                .checked_sub(1)
                .ok_or_else(|| mismatch(attempt))?;
            require_paid(attempt, || {
                state.queue.get(top) == Some(&Some(continuation))
            })?;
            state.pop(attempt, continuation.kind)?;
            emit(
                &state,
                pop,
                continuation.operation,
                continuation.nominal_ordinal,
                continuation.origin,
                continuation.expression,
                None,
                state.storage,
            )?;
            state.consume_short_bool(attempt)?;
            emit(
                &state,
                consume,
                continuation.operation,
                continuation.nominal_ordinal,
                continuation.origin,
                continuation.expression,
                None,
                state.storage,
            )?;
            // The Bool has no extra storage, and the previous pop keeps the
            // backing capacity. The predecessor still performs reserve(0).
            emit(
                &state,
                reserve,
                continuation.operation,
                continuation.nominal_ordinal,
                continuation.origin,
                continuation.expression,
                Some(NextGate::Storage),
                state.storage,
            )?;
            state.republish_short_bool(attempt)?;
            emit(
                &state,
                publish,
                continuation.operation,
                continuation.nominal_ordinal,
                continuation.origin,
                continuation.expression,
                None,
                state.storage,
            )?;
        }
        // finish_return retires the frame only after publishing its result.
        // This frame owns no slots; its removal leaves Vec capacity intact.
        require_paid(attempt, || state.frame_count == 1)?;
        require_paid(attempt, || state.slot_capacity == 0)?;
        state.frame_count = 0;
        emit(
            &state,
            FollowPhase::RetireShortFrame,
            site_op,
            ret.nominal_ordinal,
            origin,
            None,
            None,
            state.storage,
        )?;
        require_paid(attempt, || state.queue_len == 0)?;
        require_paid(attempt, || state.values_len == 1)?;
        require_paid(attempt, || state.value == Some(false))?;
        require_paid(attempt, || state.pending_value.is_none())?;
        state.delivered = state.value.take();
        state.values_len = 0;
        emit(
            &state,
            FollowPhase::DeliverShortRoot,
            site_op,
            ret.nominal_ordinal,
            origin,
            None,
            None,
            state.storage,
        )?;
    }
    if rows.len() != count {
        return Err(mismatch(attempt));
    }
    Ok(FollowPrefix {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable,
        rows,
    })
}
