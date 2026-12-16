//! Independent retained-source check of the next deliberately finite Task segment.
//!
//! This checker does not read the initial candidate, its cut classes, nominal
//! predecessor, fact table, or the Task producer. It derives a bounded queue
//! from original MIR, exact Contract expression pointers, and the interpreter's
//! Eval/Invoke/enter transitions, ending at callee Drive or queued false Bool.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_next::{
    NextGate, NextPayload, NextPhase, NextPrefix, NextRow, NextTask, NextTaskKind,
};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, FunctionId, TypedExpr};
use crate::lexer::Span;
use crate::mir::{Statement, Terminator};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original next machine-task segment")
}

fn paid<T: PartialEq>(attempt: &Attempt<'_>, actual: T, expected: T) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if actual != expected {
        return Err(mismatch());
    }
    Ok(())
}

fn plus(left: usize, right: usize) -> Result<usize, ExecutionError> {
    left.checked_add(right).ok_or_else(mismatch)
}

fn bytes(value: usize) -> Result<u64, ExecutionError> {
    u64::try_from(value).map_err(|_| mismatch())
}

fn source_operation(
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
        if site.role != super::super::contract::Role::Expression {
            continue;
        }
        attempt.work(1)?;
        if site.origin != expression.span {
            continue;
        }
        for &(candidate, candidate_ordinal) in contract.expressions() {
            attempt.work(1)?;
            if candidate_ordinal != site.ordinal {
                continue;
            }
            attempt.work(1)?;
            if !std::ptr::eq(candidate, expression) {
                continue;
            }
            attempt.work(1)?;
            if ordinal.replace(site.ordinal).is_some() {
                return Err(mismatch());
            }
        }
    }
    let site = ordinal.ok_or_else(mismatch)?;
    let operation = plus(plus(site, position)?, 1)?;
    u32::try_from(operation).map_err(|_| mismatch())
}

/// Source identities are resolved without consulting a candidate row. The
/// Contract is retained in the request, but every attempted visit is paid.
struct Source<'a> {
    site: Span,
    top: &'a TypedExpr,
    site_op: u32,
    top_op: u32,
    shape: Shape<'a>,
    frame_bytes: usize,
    task_bytes: usize,
    slot_bytes: usize,
    fuel: u64,
}

enum Shape<'a> {
    Call {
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

fn callee_entry(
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
        if site.function != function {
            continue;
        }
        attempt.work(1)?;
        first = Some(first.map_or(site.ordinal, |prior: usize| prior.min(site.ordinal)));
    }
    let ordinal = first.ok_or_else(mismatch)?;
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
    for operation in &contract.executable.program.resources.operations {
        attempt.work(1)?;
        if operation.function == function {
            return Err(mismatch());
        }
    }
    u32::try_from(plus(ordinal, position)?).map_err(|_| mismatch())
}

fn source<'a>(admitted: &'a AdmittedAttempt<'_, '_>) -> Result<Source<'a>, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let root = attempt.root();
    let mut function_position = None;
    for (index, &function) in contract.functions().iter().enumerate() {
        attempt.work(1)?;
        if function == root {
            attempt.work(1)?;
            if function_position.replace(index).is_some() {
                return Err(mismatch());
            }
        }
    }
    let position = function_position.ok_or_else(mismatch)?;
    let mut original = None;
    for (index, candidate) in contract.executable.mir.functions().iter().enumerate() {
        attempt.work(1)?;
        if candidate.function() == root {
            attempt.work(1)?;
            if original.replace((index, candidate)).is_some() {
                return Err(mismatch());
            }
        }
    }
    let (index, original) = original.ok_or_else(mismatch)?;
    let mut entry = None;
    for (block_index, (id, block)) in original.blocks().enumerate() {
        attempt.work(1)?;
        if id == original.entry() {
            attempt.work(1)?;
            if entry.replace((block_index, block)).is_some() {
                return Err(mismatch());
            }
        }
    }
    let (block_index, block) = entry.ok_or_else(mismatch)?;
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
    let hir = contract
        .executable
        .program
        .functions()
        .get(root.0)
        .ok_or_else(mismatch)?;
    paid(attempt, hir.id(), root)?;
    attempt.work(1)?;
    let ordinary = hir.as_ordinary().ok_or_else(mismatch)?;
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
    attempt.work(1)?;
    let origin = contract
        .executable
        .origins
        .get(index)
        .and_then(|origins| origins.get(block_index))
        .ok_or_else(mismatch)?;
    attempt.work(1)?;
    let (site, top, role, is_let) = if let Some(statement) = block.statements().first() {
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
            origin.span,
            value,
            super::super::contract::Role::Terminator,
            false,
        )
    };
    let mut first = None;
    let mut site_ordinal = None;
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
        attempt.work(1)?;
        if row.origin != site {
            continue;
        }
        attempt.work(1)?;
        if site_ordinal.replace(row.ordinal).is_some() {
            return Err(mismatch());
        }
    }
    let first = first.ok_or_else(mismatch)?;
    let ordinal = site_ordinal.ok_or_else(mismatch)?;
    paid(attempt, ordinal, first)?;
    let site_op = u32::try_from(plus(plus(ordinal, position)?, 1)?).map_err(|_| mismatch())?;
    let top_op = source_operation(admitted, root, top)?;
    paid(
        attempt,
        top_op,
        site_op.checked_add(1).ok_or_else(mismatch)?,
    )?;
    let shape = match &top.kind {
        ExprKind::Call {
            function,
            arguments,
        } if is_let => {
            attempt.work(1)?;
            if !arguments.is_empty() {
                return Err(mismatch());
            }
            attempt.work(1)?;
            if !matches!(root.0, 2 | 3) {
                return Err(mismatch());
            }
            paid(attempt, *function, FunctionId(0))?;
            Shape::Call {
                callee: *function,
                callee_op: callee_entry(admitted, *function)?,
            }
        }
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        } if !is_let => {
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
            paid(attempt, root, FunctionId(6))?;
            paid(attempt, *function, FunctionId(5))?;
            Shape::Wide {
                left,
                right,
                left_op: source_operation(admitted, root, left)?,
                right_op: source_operation(admitted, root, right)?,
                callee: *function,
                callee_op: callee_entry(admitted, *function)?,
            }
        }
        ExprKind::Binary {
            op: BinaryOp::And,
            left,
            right,
        } if !is_let => {
            attempt.work(1)?;
            if !matches!(&left.kind, ExprKind::BoolLiteral(false)) {
                return Err(mismatch());
            }
            paid(attempt, root, FunctionId(4))?;
            Shape::Short {
                left,
                left_op: source_operation(admitted, root, left)?,
                right_op: source_operation(admitted, root, right)?,
                right_origin: right.span,
            }
        }
        _ => return Err(mismatch()),
    };
    match &shape {
        Shape::Wide {
            left_op, right_op, ..
        } => {
            paid(
                attempt,
                *left_op,
                top_op.checked_add(1).ok_or_else(mismatch)?,
            )?;
            paid(
                attempt,
                *right_op,
                left_op.checked_add(1).ok_or_else(mismatch)?,
            )?;
        }
        Shape::Short {
            left_op, right_op, ..
        } => {
            paid(
                attempt,
                *left_op,
                top_op.checked_add(1).ok_or_else(mismatch)?,
            )?;
            paid(
                attempt,
                *right_op,
                left_op.checked_add(1).ok_or_else(mismatch)?,
            )?;
        }
        Shape::Call { .. } => (),
    }
    let machine = contract.schedule().machine;
    attempt.work(1)?;
    let frame_bytes = machine[0];
    attempt.work(1)?;
    let task_bytes = machine[1];
    attempt.work(1)?;
    let slot_bytes = machine[3];
    for quantity in [frame_bytes, task_bytes, slot_bytes] {
        attempt.work(1)?;
        if quantity == 0 {
            return Err(mismatch());
        }
    }
    attempt.work(1)?;
    let fuel = contract.schema().fuel_unit();
    if fuel == 0 {
        return Err(mismatch());
    }
    Ok(Source {
        site,
        top,
        site_op,
        top_op,
        shape,
        frame_bytes,
        task_bytes,
        slot_bytes,
        fuel,
    })
}

struct Expected<'a, 'r> {
    attempt: &'a Attempt<'r>,
    rows: &'a [NextRow],
    cursor: usize,
    root: FunctionId,
    queue: [Option<NextTask>; 4],
    queue_capacity: u8,
    frame_count: u8,
    frame_capacity: u8,
    slot_count: u8,
    slot_capacity: u8,
    statement_cursor: u8,
    steps: u64,
    storage: u64,
}

impl Expected<'_, '_> {
    fn task(
        &self,
        kind: NextTaskKind,
        frame: u32,
        operation: u32,
        nominal_ordinal: Option<u32>,
        origin: Span,
        expression: Option<Span>,
        depth: u8,
    ) -> NextTask {
        NextTask {
            request_id: self.attempt.request_identity(),
            attempt_id: self.attempt.identity(),
            root: self.root,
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

    fn compare_queue(&self, actual: &[Option<NextTask>; 4]) -> Result<(), ExecutionError> {
        for (actual, expected) in actual.iter().zip(self.queue.iter()) {
            self.attempt.work(1)?;
            match (actual, expected) {
                (None, None) => (),
                (Some(a), Some(e)) => {
                    paid(self.attempt, a.request_id, e.request_id)?;
                    paid(self.attempt, a.attempt_id, e.attempt_id)?;
                    paid(self.attempt, a.root, e.root)?;
                    paid(self.attempt, a.kind, e.kind)?;
                    paid(self.attempt, a.frame, e.frame)?;
                    paid(self.attempt, a.operation, e.operation)?;
                    paid(self.attempt, a.nominal_ordinal, e.nominal_ordinal)?;
                    paid(self.attempt, a.origin, e.origin)?;
                    paid(self.attempt, a.expression, e.expression)?;
                    paid(self.attempt, a.depth, e.depth)?;
                    paid(self.attempt, a.payload, e.payload)?;
                }
                _ => return Err(mismatch()),
            }
        }
        Ok(())
    }

    fn row(
        &mut self,
        phase: NextPhase,
        operation: u32,
        ordinal: Option<u32>,
        origin: Span,
        expression: Option<Span>,
        gate: Option<NextGate>,
    ) -> Result<(), ExecutionError> {
        self.attempt.work(1)?;
        let actual = self.rows.get(self.cursor).ok_or_else(mismatch)?;
        paid(self.attempt, actual.phase, phase)?;
        paid(self.attempt, actual.operation, operation)?;
        paid(self.attempt, actual.nominal_ordinal, ordinal)?;
        paid(self.attempt, actual.origin, origin)?;
        paid(self.attempt, actual.expression, expression)?;
        self.compare_queue(&actual.queue)?;
        paid(self.attempt, actual.queue_capacity, self.queue_capacity)?;
        paid(self.attempt, actual.frame_count, self.frame_count)?;
        paid(self.attempt, actual.frame_capacity, self.frame_capacity)?;
        paid(self.attempt, actual.slot_count, self.slot_count)?;
        paid(self.attempt, actual.slot_capacity, self.slot_capacity)?;
        paid(self.attempt, actual.statement_cursor, self.statement_cursor)?;
        paid(self.attempt, actual.steps, self.steps)?;
        paid(self.attempt, actual.storage, self.storage)?;
        paid(self.attempt, actual.prospective_storage, self.storage)?;
        paid(self.attempt, actual.gate, gate)?;
        self.cursor = plus(self.cursor, 1)?;
        Ok(())
    }

    fn push(&mut self, task: NextTask, unit: usize) -> Result<Option<NextGate>, ExecutionError> {
        let mut index = None;
        for (at, slot) in self.queue.iter().enumerate() {
            self.attempt.work(1)?;
            if slot.is_none() {
                index = Some(at);
                break;
            }
        }
        let index = index.ok_or_else(mismatch)?;
        let gate = if index == usize::from(self.queue_capacity) {
            self.queue_capacity = self.queue_capacity.checked_add(1).ok_or_else(mismatch)?;
            self.storage = self
                .storage
                .checked_add(bytes(unit)?)
                .ok_or_else(mismatch)?;
            Some(NextGate::Storage)
        } else {
            None
        };
        self.queue[index] = Some(task);
        Ok(gate)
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

    fn fuel(&mut self, amount: u64) -> Result<(), ExecutionError> {
        self.steps = self.steps.checked_add(amount).ok_or_else(mismatch)?;
        Ok(())
    }

    fn finish(&self) -> Result<(), ExecutionError> {
        paid(self.attempt, self.cursor, self.rows.len())
    }
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &NextPrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    if proposal.request_id != attempt.request_identity()
        || proposal.attempt_id != attempt.identity()
        || proposal.root != attempt.root()
        || proposal.executable != contract.executable as *const CheckedExecutable
        || contract.entry() != attempt.root()
    {
        return Err(ExecutionError::integrity(
            "N1 foreign next machine-task segment",
        ));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(contract.executable)?;
    validate_inner(admitted, proposal).map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &NextPrefix,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let source = source(admitted)?;
    let is_let = matches!(source.shape, Shape::Call { .. });
    let initial_capacity = if is_let { 3 } else { 2 };
    let initial_storage = source
        .frame_bytes
        .checked_add(if is_let { source.slot_bytes } else { 0 })
        .and_then(|value| value.checked_add(source.task_bytes.checked_mul(initial_capacity)?))
        .ok_or_else(mismatch)?;
    let mut expected = Expected {
        attempt,
        rows: &proposal.rows,
        cursor: 0,
        root: attempt.root(),
        queue: [None; 4],
        queue_capacity: initial_capacity as u8,
        frame_count: 1,
        frame_capacity: 1,
        slot_count: if is_let { 1 } else { 0 },
        slot_capacity: if is_let { 1 } else { 0 },
        statement_cursor: if is_let { 1 } else { 0 },
        steps: source.fuel.checked_mul(2).ok_or_else(mismatch)?,
        storage: bytes(initial_storage)?,
    };
    let site_task = expected.task(
        if is_let {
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
    expected.queue[0] = Some(site_task);
    if is_let {
        expected.queue[1] = Some(expected.task(
            NextTaskKind::Commit,
            0,
            source.site_op,
            Some(1),
            source.site,
            None,
            0,
        ));
    }
    let top_index = if is_let { 2 } else { 1 };
    expected.queue[top_index] = Some(expected.task(
        NextTaskKind::Eval,
        0,
        source.top_op,
        Some(2),
        source.site,
        Some(source.top.span),
        1,
    ));
    expected.pop()?;
    expected.row(
        NextPhase::PopInitialEval,
        source.top_op,
        Some(2),
        source.site,
        Some(source.top.span),
        None,
    )?;
    expected.fuel(source.fuel)?;
    expected.row(
        NextPhase::EvalFuel,
        source.top_op,
        Some(2),
        source.site,
        Some(source.top.span),
        Some(NextGate::Fuel),
    )?;
    expected.row(
        NextPhase::ExpressionDepth,
        source.top_op,
        Some(2),
        source.site,
        Some(source.top.span),
        Some(NextGate::ExpressionDepth),
    )?;

    match source.shape {
        Shape::Call { callee, callee_op } => {
            let mut invoke = expected.task(
                NextTaskKind::Invoke,
                0,
                source.top_op,
                Some(2),
                source.site,
                Some(source.top.span),
                0,
            );
            invoke.payload = NextPayload::Invoke {
                function: callee,
                arguments: 0,
            };
            paid(attempt, expected.push(invoke, source.task_bytes)?, None)?;
            expected.row(
                NextPhase::QueueInvoke,
                source.top_op,
                Some(2),
                source.site,
                Some(source.top.span),
                None,
            )?;
            expected.pop()?;
            expected.row(
                NextPhase::PopInvoke,
                source.top_op,
                Some(2),
                source.site,
                Some(source.top.span),
                None,
            )?;
            expected.fuel(source.fuel)?;
            expected.row(
                NextPhase::EntryFuel,
                callee_op,
                Some(3),
                source.site,
                Some(source.top.span),
                Some(NextGate::Fuel),
            )?;
            expected.row(
                NextPhase::EntryDepth,
                callee_op,
                Some(3),
                source.site,
                Some(source.top.span),
                Some(NextGate::CallDepth),
            )?;
            expected.frame_count = 2;
            expected.frame_capacity = 2;
            expected.storage = expected
                .storage
                .checked_add(bytes(source.frame_bytes)?)
                .ok_or_else(mismatch)?;
            expected.row(
                NextPhase::FrameReserve,
                callee_op,
                Some(3),
                source.site,
                Some(source.top.span),
                Some(NextGate::Storage),
            )?;
            let drive = expected.task(
                NextTaskKind::Drive,
                1,
                callee_op,
                Some(3),
                source.site,
                None,
                0,
            );
            paid(attempt, expected.push(drive, source.task_bytes)?, None)?;
            expected.row(
                NextPhase::QueueCalleeDrive,
                callee_op,
                Some(3),
                source.site,
                Some(source.top.span),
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
            let mut binary = expected.task(
                NextTaskKind::Binary,
                0,
                source.top_op,
                Some(2),
                source.site,
                Some(source.top.span),
                0,
            );
            binary.payload = NextPayload::Binary {
                op: BinaryOp::Subtract,
                ty: source.top.ty,
            };
            paid(attempt, expected.push(binary, source.task_bytes)?, None)?;
            expected.row(
                NextPhase::QueueBinary,
                source.top_op,
                Some(2),
                source.site,
                Some(source.top.span),
                None,
            )?;
            let right_task = expected.task(
                NextTaskKind::Eval,
                0,
                right_op,
                None,
                source.site,
                Some(right.span),
                2,
            );
            paid(
                attempt,
                expected.push(right_task, source.task_bytes)?,
                Some(NextGate::Storage),
            )?;
            expected.row(
                NextPhase::QueueRight,
                right_op,
                None,
                source.site,
                Some(source.top.span),
                Some(NextGate::Storage),
            )?;
            let left_task = expected.task(
                NextTaskKind::Eval,
                0,
                left_op,
                Some(3),
                source.site,
                Some(left.span),
                2,
            );
            paid(
                attempt,
                expected.push(left_task, source.task_bytes)?,
                Some(NextGate::Storage),
            )?;
            expected.row(
                NextPhase::QueueLeft,
                left_op,
                Some(3),
                source.site,
                Some(source.top.span),
                Some(NextGate::Storage),
            )?;
            expected.pop()?;
            expected.row(
                NextPhase::PopLeftEval,
                left_op,
                Some(3),
                source.site,
                Some(left.span),
                None,
            )?;
            expected.fuel(source.fuel)?;
            expected.row(
                NextPhase::LeftFuel,
                left_op,
                Some(3),
                source.site,
                Some(left.span),
                Some(NextGate::Fuel),
            )?;
            expected.row(
                NextPhase::LeftDepth,
                left_op,
                Some(3),
                source.site,
                Some(left.span),
                Some(NextGate::ExpressionDepth),
            )?;
            let mut invoke = expected.task(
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
            paid(attempt, expected.push(invoke, source.task_bytes)?, None)?;
            expected.row(
                NextPhase::QueueLeftInvoke,
                left_op,
                Some(3),
                source.site,
                Some(left.span),
                None,
            )?;
            expected.pop()?;
            expected.row(
                NextPhase::PopInvoke,
                left_op,
                Some(3),
                source.site,
                Some(left.span),
                None,
            )?;
            expected.fuel(source.fuel)?;
            expected.row(
                NextPhase::EntryFuel,
                callee_op,
                Some(4),
                source.site,
                Some(left.span),
                Some(NextGate::Fuel),
            )?;
            expected.row(
                NextPhase::EntryDepth,
                callee_op,
                Some(4),
                source.site,
                Some(left.span),
                Some(NextGate::CallDepth),
            )?;
            expected.frame_count = 2;
            expected.frame_capacity = 2;
            expected.storage = expected
                .storage
                .checked_add(bytes(source.frame_bytes)?)
                .ok_or_else(mismatch)?;
            expected.row(
                NextPhase::FrameReserve,
                callee_op,
                Some(4),
                source.site,
                Some(left.span),
                Some(NextGate::Storage),
            )?;
            let drive = expected.task(
                NextTaskKind::Drive,
                1,
                callee_op,
                Some(4),
                source.site,
                None,
                0,
            );
            paid(attempt, expected.push(drive, source.task_bytes)?, None)?;
            expected.row(
                NextPhase::QueueCalleeDrive,
                callee_op,
                Some(4),
                source.site,
                Some(left.span),
                None,
            )?;
        }
        Shape::Short {
            left,
            left_op,
            right_op,
            right_origin,
        } => {
            let mut continuation = expected.task(
                NextTaskKind::ShortCircuit,
                0,
                source.top_op,
                Some(2),
                source.site,
                Some(source.top.span),
                0,
            );
            continuation.payload = NextPayload::ShortCircuit {
                op: BinaryOp::And,
                right_operation: right_op,
                right_origin,
                depth: 2,
            };
            paid(
                attempt,
                expected.push(continuation, source.task_bytes)?,
                None,
            )?;
            expected.row(
                NextPhase::QueueShortCircuit,
                source.top_op,
                Some(2),
                source.site,
                Some(source.top.span),
                None,
            )?;
            let left_task = expected.task(
                NextTaskKind::Eval,
                0,
                left_op,
                Some(3),
                source.site,
                Some(left.span),
                2,
            );
            paid(
                attempt,
                expected.push(left_task, source.task_bytes)?,
                Some(NextGate::Storage),
            )?;
            expected.row(
                NextPhase::QueueLeft,
                left_op,
                Some(3),
                source.site,
                Some(source.top.span),
                Some(NextGate::Storage),
            )?;
        }
    }
    expected.finish()
}
