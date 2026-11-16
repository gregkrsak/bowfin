//! Original-source check of one-dimensional valid-limit cuts through the
//! first callee Return operand queued or short terminal Bool delivery.
//!
//! All expected states are fixed-stack transitions from retained MIR, Contract
//! pointer sites and the interpreter's queue/gate order. Neither the successful
//! prefix candidates nor the cut producer supplies an expected state.

use super::super::{CheckedExecutable, ExecutionError, ExecutionLimits};
use super::accounted_machine_follow::FollowPhase;
use super::accounted_machine_follow_cuts::{
    FollowCombinedPhase, FollowCommitted, FollowCutClass, FollowCutDimension, FollowCutPartitions,
};
use super::accounted_machine_next::{NextGate, NextPayload, NextPhase, NextTask, NextTaskKind};
use super::accounted_machine_prefix::PrefixPhase;
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FunctionId, TypedExpr, ValueType};
use crate::lexer::Span;
use crate::mir::{Statement, Terminator};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original following machine cut")
}

fn paid<T: PartialEq>(attempt: &Attempt<'_>, actual: T, expected: T) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if actual != expected {
        return Err(mismatch());
    }
    Ok(())
}

fn add(left: usize, right: usize) -> Result<usize, ExecutionError> {
    left.checked_add(right).ok_or_else(mismatch)
}

fn size(value: usize) -> Result<u64, ExecutionError> {
    u64::try_from(value).map_err(|_| mismatch())
}

struct Source<'a> {
    entry: Span,
    site: Span,
    expression: &'a TypedExpr,
    entry_op: u32,
    site_op: u32,
    expression_op: u32,
    shape: Shape<'a>,
    frame: u64,
    task: u64,
    slot: u64,
    value: u64,
    fuel: u64,
}

enum Shape<'a> {
    LetCall {
        callee: FunctionId,
        callee_op: u32,
    },
    Wide {
        left: &'a TypedExpr,
        right: &'a TypedExpr,
        left_op: u32,
        right_op: u32,
        callee: FunctionId,
        callee_op: u32,
    },
    Short {
        left: &'a TypedExpr,
        left_op: u32,
        right_op: u32,
        right_origin: Span,
    },
}

/// This independently scans the retained pointer-to-site relation; a
/// candidate's static operation number never selects an original expression.
fn find_expression_op(
    admitted: &AdmittedAttempt<'_, '_>,
    function: FunctionId,
    expression: &TypedExpr,
) -> Result<u32, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let mut function_index = None;
    for (index, &id) in contract.functions().iter().enumerate() {
        attempt.work(1)?;
        if id == function {
            attempt.work(1)?;
            if function_index.replace(index).is_some() {
                return Err(mismatch());
            }
        }
    }
    let index = function_index.ok_or_else(mismatch)?;
    let mut ordinal = None;
    for &(candidate, candidate_ordinal) in contract.expressions() {
        attempt.work(1)?;
        if !std::ptr::eq(candidate, expression) {
            continue;
        }
        for site in contract.sites() {
            attempt.work(1)?;
            if site.ordinal != candidate_ordinal {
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
            paid(attempt, site.origin, expression.span)?;
            attempt.work(1)?;
            if ordinal.replace(candidate_ordinal).is_some() {
                return Err(mismatch());
            }
        }
    }
    u32::try_from(add(add(ordinal.ok_or_else(mismatch)?, index)?, 1)?).map_err(|_| mismatch())
}

fn callee_op(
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
                return Err(mismatch());
            }
        }
    }
    let position = position.ok_or_else(mismatch)?;
    let mut first = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function == function {
            attempt.work(1)?;
            first = Some(first.map_or(site.ordinal, |old: usize| old.min(site.ordinal)));
        }
    }
    attempt.work(1)?;
    let source = contract
        .executable
        .program
        .functions()
        .get(function.0)
        .ok_or_else(mismatch)?;
    paid(attempt, source.id(), function)?;
    attempt.work(1)?;
    let ordinary = source.as_ordinary().ok_or_else(mismatch)?;
    attempt.work(1)?;
    if !ordinary.parameters.is_empty() {
        return Err(mismatch());
    }
    let mut original = None;
    for candidate in contract.executable.mir.functions() {
        attempt.work(1)?;
        if candidate.function() == function {
            attempt.work(1)?;
            if original.replace(candidate).is_some() {
                return Err(mismatch());
            }
        }
    }
    let original = original.ok_or_else(mismatch)?;
    attempt.work(1)?;
    if original.cleanup.is_some() {
        return Err(mismatch());
    }
    let mut entry = false;
    for (id, _) in original.blocks() {
        attempt.work(1)?;
        if id == original.entry() {
            attempt.work(1)?;
            if entry {
                return Err(mismatch());
            }
            entry = true;
        }
    }
    paid(attempt, entry, true)?;
    for operation in &contract.executable.program.resources.operations {
        attempt.work(1)?;
        if operation.function == function {
            return Err(mismatch());
        }
    }
    u32::try_from(add(first.ok_or_else(mismatch)?, position)?).map_err(|_| mismatch())
}

fn source<'a>(admitted: &'a AdmittedAttempt<'_, '_>) -> Result<Source<'a>, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let root = attempt.root();
    let mut position = None;
    for (index, &function) in contract.functions().iter().enumerate() {
        attempt.work(1)?;
        if function == root {
            attempt.work(1)?;
            if position.replace(index).is_some() {
                return Err(mismatch());
            }
        }
    }
    let position = position.ok_or_else(mismatch)?;
    let mut selected = None;
    for (index, candidate) in contract.executable.mir.functions().iter().enumerate() {
        attempt.work(1)?;
        if candidate.function() == root {
            attempt.work(1)?;
            if selected.replace((index, candidate)).is_some() {
                return Err(mismatch());
            }
        }
    }
    let (index, original) = selected.ok_or_else(mismatch)?;
    let mut entry_block = None;
    for (block_index, (id, block)) in original.blocks().enumerate() {
        attempt.work(1)?;
        if id == original.entry() {
            attempt.work(1)?;
            if entry_block.replace((block_index, block)).is_some() {
                return Err(mismatch());
            }
        }
    }
    let (block_index, block) = entry_block.ok_or_else(mismatch)?;
    attempt.work(1)?;
    if original.cleanup.is_some() {
        return Err(mismatch());
    }
    attempt.work(1)?;
    if let Some(flow) = &original.temporaries {
        for point in &flow.points {
            attempt.work(1)?;
            if point.block != original.entry() {
                continue;
            }
            attempt.work(1)?;
            if point.statement == 0 {
                return Err(mismatch());
            }
        }
    }
    attempt.work(1)?;
    let source = contract
        .executable
        .program
        .functions()
        .get(root.0)
        .ok_or_else(mismatch)?;
    paid(attempt, source.id(), root)?;
    attempt.work(1)?;
    let ordinary = source.as_ordinary().ok_or_else(mismatch)?;
    attempt.work(1)?;
    if !ordinary.parameters.is_empty() {
        return Err(mismatch());
    }
    for operation in &contract.executable.program.resources.operations {
        attempt.work(1)?;
        if operation.function == root {
            return Err(mismatch());
        }
    }
    let entry = source.span();
    attempt.work(1)?;
    let block_origin = contract
        .executable
        .origins
        .get(index)
        .and_then(|origins| origins.get(block_index))
        .ok_or_else(mismatch)?;
    attempt.work(1)?;
    let (site, expression, role, is_let) = if let Some(statement) = block.statements().first() {
        let Statement::Let {
            initializer, span, ..
        } = statement
        else {
            return Err(mismatch());
        };
        (
            *span,
            initializer,
            super::super::contract::Role::Statement,
            true,
        )
    } else {
        attempt.work(1)?;
        let Terminator::Return { value } = block.terminator() else {
            return Err(mismatch());
        };
        (
            block_origin.span,
            value,
            super::super::contract::Role::Terminator,
            false,
        )
    };
    let mut first = None;
    let mut ordinal = None;
    for row in contract.sites() {
        attempt.work(1)?;
        if row.function != root {
            continue;
        }
        attempt.work(1)?;
        first = Some(first.map_or(row.ordinal, |old: usize| old.min(row.ordinal)));
        attempt.work(1)?;
        if row.block != original.entry() {
            continue;
        }
        attempt.work(1)?;
        if row.statement != 0 {
            continue;
        }
        attempt.work(1)?;
        if row.role != role {
            continue;
        }
        paid(attempt, row.origin, site)?;
        attempt.work(1)?;
        if ordinal.replace(row.ordinal).is_some() {
            return Err(mismatch());
        }
    }
    let ordinal = ordinal.ok_or_else(mismatch)?;
    let first = first.ok_or_else(mismatch)?;
    paid(attempt, ordinal, first)?;
    let entry_op = u32::try_from(add(first, position)?).map_err(|_| mismatch())?;
    let site_op = u32::try_from(add(add(ordinal, position)?, 1)?).map_err(|_| mismatch())?;
    let expression_op = find_expression_op(admitted, root, expression)?;
    paid(
        attempt,
        expression_op,
        site_op.checked_add(1).ok_or_else(mismatch)?,
    )?;
    let shape = match &expression.kind {
        ExprKind::Call {
            function,
            arguments,
        } if is_let => {
            attempt.work(1)?;
            if !matches!(root.0, 2 | 3) {
                return Err(mismatch());
            }
            attempt.work(1)?;
            if !arguments.is_empty() {
                return Err(mismatch());
            }
            paid(attempt, *function, FunctionId(0))?;
            Shape::LetCall {
                callee: *function,
                callee_op: callee_op(admitted, *function)?,
            }
        }
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        } if !is_let => {
            paid(attempt, root, FunctionId(6))?;
            attempt.work(1)?;
            let ExprKind::Call {
                function,
                arguments,
            } = &left.kind
            else {
                return Err(mismatch());
            };
            attempt.work(1)?;
            if !arguments.is_empty() {
                return Err(mismatch());
            }
            paid(attempt, *function, FunctionId(5))?;
            let left_op = find_expression_op(admitted, root, left)?;
            paid(
                attempt,
                left_op,
                expression_op.checked_add(1).ok_or_else(mismatch)?,
            )?;
            let right_op = find_expression_op(admitted, root, right)?;
            paid(
                attempt,
                right_op,
                left_op.checked_add(1).ok_or_else(mismatch)?,
            )?;
            Shape::Wide {
                left,
                right,
                left_op,
                right_op,
                callee: *function,
                callee_op: callee_op(admitted, *function)?,
            }
        }
        ExprKind::Binary {
            op: BinaryOp::And,
            left,
            right,
        } if !is_let => {
            paid(attempt, root, FunctionId(4))?;
            attempt.work(1)?;
            if !matches!(&left.kind, ExprKind::BoolLiteral(false)) {
                return Err(mismatch());
            }
            paid(attempt, left.ty, ExprType::Bool)?;
            paid(attempt, ordinary.return_type, Some(ValueType::Bool))?;
            paid(attempt, original.temporaries.is_none(), true)?;
            let left_op = find_expression_op(admitted, root, left)?;
            paid(
                attempt,
                left_op,
                expression_op.checked_add(1).ok_or_else(mismatch)?,
            )?;
            let right_op = find_expression_op(admitted, root, right)?;
            paid(
                attempt,
                right_op,
                left_op.checked_add(1).ok_or_else(mismatch)?,
            )?;
            Shape::Short {
                left,
                left_op,
                right_op,
                right_origin: right.span,
            }
        }
        _ => return Err(mismatch()),
    };
    let schedule = contract.schedule();
    let [frame, task, value, slot, _, _, _, _] = schedule.machine;
    for quantity in [frame, task, value, slot] {
        attempt.work(1)?;
        if quantity == 0 {
            return Err(mismatch());
        }
    }
    attempt.work(1)?;
    let fuel = contract.schema().fuel_unit();
    paid(attempt, fuel, 1)?;
    Ok(Source {
        entry,
        site,
        expression,
        entry_op,
        site_op,
        expression_op,
        shape,
        frame: size(frame)?,
        task: size(task)?,
        slot: size(slot)?,
        value: size(value)?,
        fuel,
    })
}

struct CalleeReturn<'a> {
    origin: Span,
    expression: &'a TypedExpr,
    return_op: u32,
    expression_op: u32,
}

/// Resolve the callee's first Drive directly from its retained original MIR.
/// The source return and operand site are searched by exact function, block,
/// role and expression pointer, without using the preceding candidate queue.
fn callee_return<'a>(
    admitted: &'a AdmittedAttempt<'_, '_>,
    function: FunctionId,
) -> Result<CalleeReturn<'a>, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let mut original = None;
    for (index, candidate) in contract.executable.mir.functions().iter().enumerate() {
        attempt.work(1)?;
        if candidate.function() == function {
            attempt.work(1)?;
            if original.replace((index, candidate)).is_some() {
                return Err(mismatch());
            }
        }
    }
    let (index, original) = original.ok_or_else(mismatch)?;
    attempt.work(1)?;
    if original.cleanup.is_some() {
        return Err(mismatch());
    }
    attempt.work(1)?;
    if original.temporaries.is_some() {
        return Err(mismatch());
    }
    let mut entry = None;
    let mut count = 0usize;
    for (block_index, (id, block)) in original.blocks().enumerate() {
        attempt.work(1)?;
        count = add(count, 1)?;
        attempt.work(1)?;
        if id == original.entry() {
            attempt.work(1)?;
            if entry.replace((block_index, block)).is_some() {
                return Err(mismatch());
            }
        }
    }
    paid(attempt, count, 1)?;
    let (block_index, block) = entry.ok_or_else(mismatch)?;
    attempt.work(1)?;
    if !block.statements().is_empty() {
        return Err(mismatch());
    }
    attempt.work(1)?;
    let Terminator::Return { value } = block.terminator() else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let valid = if function == FunctionId(0) {
        matches!(&value.kind, ExprKind::RecordConstruct { fields, .. } if fields.len() == 2)
    } else if function == FunctionId(5) {
        matches!(&value.kind, ExprKind::FormedRangeLiteral(i64::MIN))
    } else {
        false
    };
    paid(attempt, valid, true)?;
    attempt.work(1)?;
    let block_origin = contract
        .executable
        .origins
        .get(index)
        .and_then(|origins| origins.get(block_index))
        .ok_or_else(mismatch)?;
    let origin = block_origin.span;
    let mut position = None;
    for (at, &id) in contract.functions().iter().enumerate() {
        attempt.work(1)?;
        if id == function {
            attempt.work(1)?;
            if position.replace(at).is_some() {
                return Err(mismatch());
            }
        }
    }
    let position = position.ok_or_else(mismatch)?;
    let mut ordinal = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function != function {
            continue;
        }
        attempt.work(1)?;
        if site.block != original.entry() {
            continue;
        }
        attempt.work(1)?;
        if site.statement != 0 {
            continue;
        }
        attempt.work(1)?;
        if site.role != super::super::contract::Role::Terminator {
            continue;
        }
        paid(attempt, site.origin, origin)?;
        attempt.work(1)?;
        if ordinal.replace(site.ordinal).is_some() {
            return Err(mismatch());
        }
    }
    let ordinal = ordinal.ok_or_else(mismatch)?;
    let return_op = u32::try_from(add(add(ordinal, position)?, 1)?).map_err(|_| mismatch())?;
    let expression_op = find_expression_op(admitted, function, value)?;
    paid(
        attempt,
        expression_op,
        return_op.checked_add(1).ok_or_else(mismatch)?,
    )?;
    Ok(CalleeReturn {
        origin,
        expression: value,
        return_op,
        expression_op,
    })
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

#[derive(Clone, Copy)]
struct Gate {
    dimension: FollowCutDimension,
    phase: FollowCombinedPhase,
    gate: NextGate,
    prospective: u64,
    origin: Span,
    expression: Option<Span>,
    before: FollowCommitted,
}

struct States<'a, 'r> {
    attempt: &'a Attempt<'r>,
    queue: [Option<NextTask>; 5],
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
    gates: [Option<Gate>; 20],
    gate_count: usize,
}

impl States<'_, '_> {
    fn new<'a, 'r>(attempt: &'a Attempt<'r>) -> States<'a, 'r> {
        States {
            attempt,
            queue: [None; 5],
            queue_capacity: 0,
            frame_count: 0,
            frame_capacity: 0,
            slot_count: 0,
            slot_capacity: 0,
            statement_cursor: 0,
            values_len: 0,
            values_capacity: 0,
            value: None,
            pending_value: None,
            delivered: None,
            steps: 0,
            storage: 0,
            gates: [None; 20],
            gate_count: 0,
        }
    }
    fn committed(&self) -> FollowCommitted {
        FollowCommitted {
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
        }
    }
    fn gate(
        &mut self,
        dimension: FollowCutDimension,
        phase: FollowCombinedPhase,
        kind: NextGate,
        prospective: u64,
        origin: Span,
        expression: Option<Span>,
    ) -> Result<(), ExecutionError> {
        self.attempt.work(1)?;
        let before = self.committed();
        let slot = self.gates.get_mut(self.gate_count).ok_or_else(mismatch)?;
        if slot.is_some() {
            return Err(mismatch());
        }
        *slot = Some(Gate {
            dimension,
            phase,
            gate: kind,
            prospective,
            origin,
            expression,
            before,
        });
        self.gate_count = add(self.gate_count, 1)?;
        Ok(())
    }
    fn fuel(
        &mut self,
        phase: FollowCombinedPhase,
        origin: Span,
        expression: Option<Span>,
        unit: u64,
    ) -> Result<(), ExecutionError> {
        let next = self.steps.checked_add(unit).ok_or_else(mismatch)?;
        self.gate(
            FollowCutDimension::Fuel,
            phase,
            NextGate::Fuel,
            next,
            origin,
            expression,
        )?;
        self.steps = next;
        Ok(())
    }
    fn depth(
        &mut self,
        dimension: FollowCutDimension,
        phase: FollowCombinedPhase,
        gate: NextGate,
        count: u64,
        origin: Span,
        expression: Option<Span>,
    ) -> Result<(), ExecutionError> {
        self.gate(dimension, phase, gate, count, origin, expression)
    }
    fn reserve_frame(
        &mut self,
        phase: FollowCombinedPhase,
        bytes: u64,
        origin: Span,
        expression: Option<Span>,
    ) -> Result<(), ExecutionError> {
        let next = self.storage.checked_add(bytes).ok_or_else(mismatch)?;
        self.gate(
            FollowCutDimension::WorkingStorage,
            phase,
            NextGate::Storage,
            next,
            origin,
            expression,
        )?;
        self.storage = next;
        self.frame_count = self.frame_count.checked_add(1).ok_or_else(mismatch)?;
        self.frame_capacity = self.frame_capacity.checked_add(1).ok_or_else(mismatch)?;
        Ok(())
    }
    fn reserve_slot(&mut self, bytes: u64, origin: Span) -> Result<(), ExecutionError> {
        let next = self.storage.checked_add(bytes).ok_or_else(mismatch)?;
        self.gate(
            FollowCutDimension::WorkingStorage,
            FollowCombinedPhase::Initial(PrefixPhase::SlotReserve),
            NextGate::Storage,
            next,
            origin,
            None,
        )?;
        self.storage = next;
        self.slot_capacity = 1;
        self.slot_count = 1;
        Ok(())
    }
    fn publish_false(
        &mut self,
        bytes: u64,
        origin: Span,
        expression: Span,
    ) -> Result<(), ExecutionError> {
        let next = self.storage.checked_add(bytes).ok_or_else(mismatch)?;
        self.gate(
            FollowCutDimension::WorkingStorage,
            FollowCombinedPhase::Follow(FollowPhase::ValueReserve),
            NextGate::Storage,
            next,
            origin,
            Some(expression),
        )?;
        self.storage = next;
        self.values_capacity = 1;
        self.values_len = 1;
        self.value = Some(false);
        Ok(())
    }
    fn republish_short(
        &mut self,
        phase: FollowPhase,
        origin: Span,
        expression: Option<Span>,
    ) -> Result<(), ExecutionError> {
        self.pop()?;
        paid(self.attempt, self.values_len, 1)?;
        paid(self.attempt, self.values_capacity, 1)?;
        paid(self.attempt, self.value, Some(false))?;
        self.values_len = 0;
        self.pending_value = self.value.take();
        // A Bool has no payload storage. The pop preserves capacity, so the
        // successor reserve has zero growth and creates no new limit class.
        self.gate(
            FollowCutDimension::WorkingStorage,
            FollowCombinedPhase::Follow(phase),
            NextGate::Storage,
            self.storage,
            origin,
            expression,
        )?;
        self.value = self.pending_value.take();
        self.values_len = 1;
        Ok(())
    }
    fn push(
        &mut self,
        value: NextTask,
        phase: FollowCombinedPhase,
        bytes: u64,
        origin: Span,
        expression: Option<Span>,
    ) -> Result<(), ExecutionError> {
        let mut index = None;
        for (at, slot) in self.queue.iter().enumerate() {
            self.attempt.work(1)?;
            if slot.is_none() {
                index = Some(at);
                break;
            }
        }
        let index = index.ok_or_else(mismatch)?;
        if index == usize::from(self.queue_capacity) {
            let next = self.storage.checked_add(bytes).ok_or_else(mismatch)?;
            self.gate(
                FollowCutDimension::WorkingStorage,
                phase,
                NextGate::Storage,
                next,
                origin,
                expression,
            )?;
            self.storage = next;
            self.queue_capacity = self.queue_capacity.checked_add(1).ok_or_else(mismatch)?;
        }
        self.queue[index] = Some(value);
        Ok(())
    }
    fn pop(&mut self) -> Result<(), ExecutionError> {
        let mut index = None;
        for (at, slot) in self.queue.iter().enumerate().rev() {
            self.attempt.work(1)?;
            if slot.is_some() {
                index = Some(at);
                break;
            }
        }
        let index = index.ok_or_else(mismatch)?;
        self.queue[index] = None;
        Ok(())
    }
}

fn compare_queue(
    attempt: &Attempt<'_>,
    actual: &[Option<NextTask>; 5],
    expected: &[Option<NextTask>; 5],
) -> Result<(), ExecutionError> {
    for (actual, expected) in actual.iter().zip(expected.iter()) {
        attempt.work(1)?;
        match (actual, expected) {
            (None, None) => (),
            (Some(actual), Some(expected)) => {
                paid(attempt, actual.request_id, expected.request_id)?;
                paid(attempt, actual.attempt_id, expected.attempt_id)?;
                paid(attempt, actual.root, expected.root)?;
                paid(attempt, actual.kind, expected.kind)?;
                paid(attempt, actual.frame, expected.frame)?;
                paid(attempt, actual.operation, expected.operation)?;
                paid(attempt, actual.nominal_ordinal, expected.nominal_ordinal)?;
                paid(attempt, actual.origin, expected.origin)?;
                paid(attempt, actual.expression, expected.expression)?;
                paid(attempt, actual.depth, expected.depth)?;
                paid(attempt, actual.payload, expected.payload)?;
            }
            _ => return Err(mismatch()),
        }
    }
    Ok(())
}

fn compare_state(
    attempt: &Attempt<'_>,
    actual: &FollowCommitted,
    expected: &FollowCommitted,
) -> Result<(), ExecutionError> {
    compare_queue(attempt, &actual.queue, &expected.queue)?;
    paid(attempt, actual.queue_capacity, expected.queue_capacity)?;
    paid(attempt, actual.frame_count, expected.frame_count)?;
    paid(attempt, actual.frame_capacity, expected.frame_capacity)?;
    paid(attempt, actual.slot_count, expected.slot_count)?;
    paid(attempt, actual.slot_capacity, expected.slot_capacity)?;
    paid(attempt, actual.statement_cursor, expected.statement_cursor)?;
    paid(attempt, actual.values_len, expected.values_len)?;
    paid(attempt, actual.values_capacity, expected.values_capacity)?;
    paid(attempt, actual.value, expected.value)?;
    paid(attempt, actual.pending_value, expected.pending_value)?;
    paid(attempt, actual.delivered, expected.delivered)?;
    paid(attempt, actual.steps, expected.steps)?;
    paid(attempt, actual.storage, expected.storage)
}

struct Cursor<'a, 'r> {
    attempt: &'a Attempt<'r>,
    rows: &'a [FollowCutClass],
    next: usize,
}

impl Cursor<'_, '_> {
    fn class(
        &mut self,
        dimension: FollowCutDimension,
        lower: u64,
        upper: u64,
        failed: Option<Gate>,
        state: FollowCommitted,
    ) -> Result<(), ExecutionError> {
        self.attempt.work(1)?;
        let actual = self.rows.get(self.next).ok_or_else(mismatch)?;
        paid(self.attempt, actual.dimension, dimension)?;
        paid(self.attempt, actual.inclusive_min, lower)?;
        paid(self.attempt, actual.inclusive_max, upper)?;
        paid(self.attempt, actual.representative, lower)?;
        paid(
            self.attempt,
            actual.failed_at,
            failed.map(|gate| gate.phase),
        )?;
        paid(
            self.attempt,
            actual.failed_gate,
            failed.map(|gate| gate.gate),
        )?;
        paid(
            self.attempt,
            actual.failed_origin,
            failed.map(|gate| gate.origin),
        )?;
        paid(
            self.attempt,
            actual.failed_expression,
            failed.and_then(|gate| gate.expression),
        )?;
        paid(
            self.attempt,
            actual.prospective,
            failed.map_or(0, |gate| gate.prospective),
        )?;
        compare_state(self.attempt, &actual.committed, &state)?;
        self.next = add(self.next, 1)?;
        Ok(())
    }
    fn finish(&self) -> Result<(), ExecutionError> {
        paid(self.attempt, self.next, self.rows.len())
    }
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &FollowCutPartitions,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    if proposal.request_id != attempt.request_identity()
        || proposal.attempt_id != attempt.identity()
        || proposal.root != attempt.root()
        || proposal.executable != admitted.contract().executable as *const CheckedExecutable
        || admitted.contract().entry() != attempt.root()
    {
        return Err(ExecutionError::integrity(
            "N1 foreign following machine cut",
        ));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(admitted.contract().executable)?;
    validate_inner(admitted, proposal).map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &FollowCutPartitions,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let source = source(admitted)?;
    let mut states = States::new(attempt);
    let site_task = task(
        attempt,
        if matches!(source.shape, Shape::LetCall { .. }) {
            NextTaskKind::Drive
        } else {
            NextTaskKind::Return
        },
        0,
        source.site_op,
        Some(1),
        source.site,
        None,
        0,
    );
    let eval = task(
        attempt,
        NextTaskKind::Eval,
        0,
        source.expression_op,
        Some(2),
        source.site,
        Some(source.expression.span),
        1,
    );
    states.fuel(
        FollowCombinedPhase::Initial(PrefixPhase::EntryFuel),
        source.entry,
        None,
        source.fuel,
    )?;
    states.depth(
        FollowCutDimension::CallDepth,
        FollowCombinedPhase::Initial(PrefixPhase::EntryDepth),
        NextGate::CallDepth,
        1,
        source.entry,
        None,
    )?;
    states.reserve_frame(
        FollowCombinedPhase::Initial(PrefixPhase::FrameReserve),
        source.frame,
        source.entry,
        None,
    )?;
    states.push(
        task(
            attempt,
            NextTaskKind::Drive,
            0,
            source.entry_op,
            Some(0),
            source.entry,
            None,
            0,
        ),
        FollowCombinedPhase::Initial(PrefixPhase::QueueRootDrive),
        source.task,
        source.entry,
        None,
    )?;
    states.pop()?;
    states.fuel(
        FollowCombinedPhase::Initial(PrefixPhase::FirstSiteFuel),
        source.site,
        None,
        source.fuel,
    )?;
    if matches!(source.shape, Shape::LetCall { .. }) {
        states.statement_cursor = 1;
        states.push(
            site_task,
            FollowCombinedPhase::Initial(PrefixPhase::QueueContinueDrive),
            source.task,
            source.site,
            None,
        )?;
        states.reserve_slot(source.slot, source.site)?;
        states.push(
            task(
                attempt,
                NextTaskKind::Commit,
                0,
                source.site_op,
                Some(1),
                source.site,
                None,
                0,
            ),
            FollowCombinedPhase::Initial(PrefixPhase::QueueCommit),
            source.task,
            source.site,
            None,
        )?;
    } else {
        states.push(
            site_task,
            FollowCombinedPhase::Initial(PrefixPhase::QueueReturn),
            source.task,
            source.site,
            None,
        )?;
    }
    states.push(
        eval,
        FollowCombinedPhase::Initial(PrefixPhase::QueueEval),
        source.task,
        source.site,
        None,
    )?;
    states.pop()?;
    states.fuel(
        FollowCombinedPhase::Next(NextPhase::EvalFuel),
        source.site,
        Some(source.expression.span),
        source.fuel,
    )?;
    states.depth(
        FollowCutDimension::ExpressionDepth,
        FollowCombinedPhase::Next(NextPhase::ExpressionDepth),
        NextGate::ExpressionDepth,
        1,
        source.site,
        Some(source.expression.span),
    )?;
    match source.shape {
        Shape::LetCall { callee, callee_op } => {
            let mut invoke = task(
                attempt,
                NextTaskKind::Invoke,
                0,
                source.expression_op,
                Some(2),
                source.site,
                Some(source.expression.span),
                0,
            );
            invoke.payload = NextPayload::Invoke {
                function: callee,
                arguments: 0,
            };
            states.push(
                invoke,
                FollowCombinedPhase::Next(NextPhase::QueueInvoke),
                source.task,
                source.site,
                Some(source.expression.span),
            )?;
            states.pop()?;
            states.fuel(
                FollowCombinedPhase::Next(NextPhase::EntryFuel),
                source.site,
                Some(source.expression.span),
                source.fuel,
            )?;
            states.depth(
                FollowCutDimension::CallDepth,
                FollowCombinedPhase::Next(NextPhase::EntryDepth),
                NextGate::CallDepth,
                2,
                source.site,
                Some(source.expression.span),
            )?;
            states.reserve_frame(
                FollowCombinedPhase::Next(NextPhase::FrameReserve),
                source.frame,
                source.site,
                Some(source.expression.span),
            )?;
            states.push(
                task(
                    attempt,
                    NextTaskKind::Drive,
                    1,
                    callee_op,
                    Some(3),
                    source.site,
                    None,
                    0,
                ),
                FollowCombinedPhase::Next(NextPhase::QueueCalleeDrive),
                source.task,
                source.site,
                Some(source.expression.span),
            )?;
            let ret = callee_return(admitted, callee)?;
            states.pop()?;
            states.fuel(
                FollowCombinedPhase::Follow(FollowPhase::ReturnFuel),
                ret.origin,
                None,
                source.fuel,
            )?;
            states.push(
                task(
                    attempt,
                    NextTaskKind::Return,
                    1,
                    ret.return_op,
                    Some(4),
                    ret.origin,
                    None,
                    0,
                ),
                FollowCombinedPhase::Follow(FollowPhase::QueueReturn),
                source.task,
                ret.origin,
                None,
            )?;
            states.push(
                task(
                    attempt,
                    NextTaskKind::Eval,
                    1,
                    ret.expression_op,
                    None,
                    ret.origin,
                    Some(ret.expression.span),
                    1,
                ),
                FollowCombinedPhase::Follow(FollowPhase::QueueOperandEval),
                source.task,
                ret.origin,
                None,
            )?;
        }
        Shape::Wide {
            left,
            right,
            left_op,
            right_op,
            callee,
            callee_op,
        } => {
            let mut binary = task(
                attempt,
                NextTaskKind::Binary,
                0,
                source.expression_op,
                Some(2),
                source.site,
                Some(source.expression.span),
                0,
            );
            binary.payload = NextPayload::Binary {
                op: BinaryOp::Subtract,
                ty: source.expression.ty,
            };
            states.push(
                binary,
                FollowCombinedPhase::Next(NextPhase::QueueBinary),
                source.task,
                source.site,
                Some(source.expression.span),
            )?;
            states.push(
                task(
                    attempt,
                    NextTaskKind::Eval,
                    0,
                    right_op,
                    None,
                    source.site,
                    Some(right.span),
                    2,
                ),
                FollowCombinedPhase::Next(NextPhase::QueueRight),
                source.task,
                source.site,
                Some(source.expression.span),
            )?;
            states.push(
                task(
                    attempt,
                    NextTaskKind::Eval,
                    0,
                    left_op,
                    Some(3),
                    source.site,
                    Some(left.span),
                    2,
                ),
                FollowCombinedPhase::Next(NextPhase::QueueLeft),
                source.task,
                source.site,
                Some(source.expression.span),
            )?;
            states.pop()?;
            states.fuel(
                FollowCombinedPhase::Next(NextPhase::LeftFuel),
                source.site,
                Some(left.span),
                source.fuel,
            )?;
            states.depth(
                FollowCutDimension::ExpressionDepth,
                FollowCombinedPhase::Next(NextPhase::LeftDepth),
                NextGate::ExpressionDepth,
                2,
                source.site,
                Some(left.span),
            )?;
            let mut invoke = task(
                attempt,
                NextTaskKind::Invoke,
                0,
                left_op,
                Some(3),
                source.site,
                Some(left.span),
                0,
            );
            invoke.payload = NextPayload::Invoke {
                function: callee,
                arguments: 0,
            };
            states.push(
                invoke,
                FollowCombinedPhase::Next(NextPhase::QueueLeftInvoke),
                source.task,
                source.site,
                Some(left.span),
            )?;
            states.pop()?;
            states.fuel(
                FollowCombinedPhase::Next(NextPhase::EntryFuel),
                source.site,
                Some(left.span),
                source.fuel,
            )?;
            states.depth(
                FollowCutDimension::CallDepth,
                FollowCombinedPhase::Next(NextPhase::EntryDepth),
                NextGate::CallDepth,
                2,
                source.site,
                Some(left.span),
            )?;
            states.reserve_frame(
                FollowCombinedPhase::Next(NextPhase::FrameReserve),
                source.frame,
                source.site,
                Some(left.span),
            )?;
            states.push(
                task(
                    attempt,
                    NextTaskKind::Drive,
                    1,
                    callee_op,
                    Some(4),
                    source.site,
                    None,
                    0,
                ),
                FollowCombinedPhase::Next(NextPhase::QueueCalleeDrive),
                source.task,
                source.site,
                Some(left.span),
            )?;
            let ret = callee_return(admitted, callee)?;
            states.pop()?;
            states.fuel(
                FollowCombinedPhase::Follow(FollowPhase::ReturnFuel),
                ret.origin,
                None,
                source.fuel,
            )?;
            states.push(
                task(
                    attempt,
                    NextTaskKind::Return,
                    1,
                    ret.return_op,
                    Some(5),
                    ret.origin,
                    None,
                    0,
                ),
                FollowCombinedPhase::Follow(FollowPhase::QueueReturn),
                source.task,
                ret.origin,
                None,
            )?;
            states.push(
                task(
                    attempt,
                    NextTaskKind::Eval,
                    1,
                    ret.expression_op,
                    None,
                    ret.origin,
                    Some(ret.expression.span),
                    1,
                ),
                FollowCombinedPhase::Follow(FollowPhase::QueueOperandEval),
                source.task,
                ret.origin,
                None,
            )?;
        }
        Shape::Short {
            left,
            left_op,
            right_op,
            right_origin,
        } => {
            let mut continuation = task(
                attempt,
                NextTaskKind::ShortCircuit,
                0,
                source.expression_op,
                Some(2),
                source.site,
                Some(source.expression.span),
                0,
            );
            continuation.payload = NextPayload::ShortCircuit {
                op: BinaryOp::And,
                right_operation: right_op,
                right_origin,
                depth: 2,
            };
            states.push(
                continuation,
                FollowCombinedPhase::Next(NextPhase::QueueShortCircuit),
                source.task,
                source.site,
                Some(source.expression.span),
            )?;
            states.push(
                task(
                    attempt,
                    NextTaskKind::Eval,
                    0,
                    left_op,
                    Some(3),
                    source.site,
                    Some(left.span),
                    2,
                ),
                FollowCombinedPhase::Next(NextPhase::QueueLeft),
                source.task,
                source.site,
                Some(source.expression.span),
            )?;
            states.pop()?;
            states.fuel(
                FollowCombinedPhase::Follow(FollowPhase::ShortLeftFuel),
                source.site,
                Some(left.span),
                source.fuel,
            )?;
            states.depth(
                FollowCutDimension::ExpressionDepth,
                FollowCombinedPhase::Follow(FollowPhase::ShortLeftDepth),
                NextGate::ExpressionDepth,
                2,
                source.site,
                Some(left.span),
            )?;
            states.publish_false(source.value, source.site, left.span)?;
            states.republish_short(
                FollowPhase::ReserveShortResult,
                source.site,
                Some(source.expression.span),
            )?;
            states.republish_short(FollowPhase::ReserveShortDelivery, source.site, None)?;
            paid(attempt, states.frame_count, 1)?;
            paid(attempt, states.slot_count, 0)?;
            states.frame_count = 0;
            paid(attempt, states.values_len, 1)?;
            states.values_len = 0;
            states.delivered = states.value.take();
        }
    }
    let mut cursor = Cursor {
        attempt,
        rows: &proposal.rows,
        next: 0,
    };
    for dimension in [
        FollowCutDimension::Fuel,
        FollowCutDimension::CallDepth,
        FollowCutDimension::ExpressionDepth,
        FollowCutDimension::WorkingStorage,
    ] {
        let maximum = match dimension {
            FollowCutDimension::Fuel => ExecutionLimits::MAX.steps,
            FollowCutDimension::CallDepth => size(ExecutionLimits::MAX.call_depth)?,
            FollowCutDimension::ExpressionDepth => size(ExecutionLimits::MAX.expression_depth)?,
            FollowCutDimension::WorkingStorage => size(ExecutionLimits::MAX.working_storage)?,
        };
        let mut lower = 1u64;
        for candidate in &states.gates[..states.gate_count] {
            attempt.work(1)?;
            let gate = candidate.ok_or_else(mismatch)?;
            attempt.work(1)?;
            if gate.dimension != dimension {
                continue;
            }
            attempt.work(1)?;
            if gate.prospective < lower {
                return Err(mismatch());
            }
            if gate.prospective == lower {
                continue;
            }
            let upper = gate.prospective.checked_sub(1).ok_or_else(mismatch)?;
            paid(attempt, lower <= upper, true)?;
            cursor.class(dimension, lower, upper, Some(gate), gate.before)?;
            lower = gate.prospective;
        }
        paid(attempt, lower <= maximum, true)?;
        cursor.class(dimension, lower, maximum, None, states.committed())?;
    }
    cursor.finish()
}
