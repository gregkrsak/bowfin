//! Original-MIR checker of the first callee Return or short's false leaf.
//!
//! This independently reads the retained MIR and Contract, constructs only a
//! bounded stack expectation, and checks each proposed Task and state field.
//! It does not call a producer queue helper, consult nominal predecessor
//! links, or assert complete configured-stop or terminal-path coverage.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_follow::{FollowPhase, FollowPrefix, FollowRow};
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FunctionId, TypedExpr, ValueType};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Statement, Terminator};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original following machine-task segment")
}

fn add(left: usize, right: usize) -> Result<usize, ExecutionError> {
    left.checked_add(right).ok_or_else(mismatch)
}

fn product(left: usize, right: usize) -> Result<usize, ExecutionError> {
    left.checked_mul(right).ok_or_else(mismatch)
}

fn to_u64(value: usize) -> Result<u64, ExecutionError> {
    u64::try_from(value).map_err(|_| mismatch())
}

fn paid<T: PartialEq>(attempt: &Attempt<'_>, actual: T, expected: T) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if actual != expected {
        return Err(mismatch());
    }
    Ok(())
}

fn observed<T: PartialEq>(
    attempt: &Attempt<'_>,
    actual: T,
    expected: T,
) -> Result<bool, ExecutionError> {
    attempt.work(1)?;
    Ok(actual == expected)
}

fn function_position(
    attempt: &Attempt<'_>,
    contract: &super::super::contract::Contract<'_>,
    function: FunctionId,
) -> Result<usize, ExecutionError> {
    let mut found = None;
    for (position, &id) in contract.functions().iter().enumerate() {
        attempt.work(1)?;
        if id == function {
            attempt.work(1)?;
            if found.replace(position).is_some() {
                return Err(mismatch());
            }
        }
    }
    found.ok_or_else(mismatch)
}

fn source_function<'a>(
    admitted: &'a AdmittedAttempt<'_, '_>,
    function: FunctionId,
) -> Result<(&'a crate::mir::MirFunction, usize), ExecutionError> {
    let attempt = admitted.attempt();
    let executable = admitted.contract().executable;
    let source = executable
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
    let mut found = None;
    for (index, candidate) in executable.mir.functions().iter().enumerate() {
        attempt.work(1)?;
        if candidate.function() == function {
            attempt.work(1)?;
            if found.replace((candidate, index)).is_some() {
                return Err(mismatch());
            }
        }
    }
    let (mir, index) = found.ok_or_else(mismatch)?;
    attempt.work(1)?;
    if mir.cleanup.is_some() {
        return Err(mismatch());
    }
    for operation in &executable.program.resources.operations {
        attempt.work(1)?;
        if operation.function == function {
            return Err(mismatch());
        }
    }
    Ok((mir, index))
}

fn entry_block<'a>(
    admitted: &'a AdmittedAttempt<'_, '_>,
    function: &'a crate::mir::MirFunction,
    function_index: usize,
) -> Result<(BasicBlockId, &'a crate::mir::BasicBlock, Span), ExecutionError> {
    let attempt = admitted.attempt();
    let mut entry = None;
    for (index, (id, block)) in function.blocks().enumerate() {
        attempt.work(1)?;
        if id == function.entry() {
            attempt.work(1)?;
            if entry.replace((id, block, index)).is_some() {
                return Err(mismatch());
            }
        }
    }
    let (id, block, index) = entry.ok_or_else(mismatch)?;
    attempt.work(1)?;
    let origin = admitted
        .contract()
        .executable
        .origins
        .get(function_index)
        .and_then(|origins| origins.get(index))
        .ok_or_else(mismatch)?;
    if let Some(flow) = &function.temporaries {
        for point in &flow.points {
            if observed(attempt, point.block, id)? && observed(attempt, point.statement, 0)? {
                return Err(mismatch());
            }
        }
    }
    Ok((id, block, origin.span))
}

fn first_site_ordinal(
    attempt: &Attempt<'_>,
    contract: &super::super::contract::Contract<'_>,
    function: FunctionId,
) -> Result<usize, ExecutionError> {
    let mut first = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function == function {
            first = Some(first.map_or(site.ordinal, |old: usize| old.min(site.ordinal)));
        }
    }
    first.ok_or_else(mismatch)
}

fn site_operation(
    admitted: &AdmittedAttempt<'_, '_>,
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
    role: super::super::contract::Role,
    span: Span,
) -> Result<u32, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let position = function_position(attempt, contract, function)?;
    let mut found = None;
    for site in contract.sites() {
        if !observed(attempt, site.function, function)?
            || !observed(attempt, site.block, block)?
            || !observed(attempt, site.statement, statement)?
            || !observed(attempt, site.role, role)?
            || !observed(attempt, site.origin, span)?
        {
            continue;
        }
        attempt.work(1)?;
        if found.replace(site.ordinal).is_some() {
            return Err(mismatch());
        }
    }
    let ordinal = found.ok_or_else(mismatch)?;
    u32::try_from(add(add(ordinal, position)?, 1)?).map_err(|_| mismatch())
}

fn expression_operation(
    admitted: &AdmittedAttempt<'_, '_>,
    function: FunctionId,
    expression: &TypedExpr,
) -> Result<u32, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let position = function_position(attempt, contract, function)?;
    let mut found = None;
    for site in contract.sites() {
        if !observed(attempt, site.function, function)?
            || !observed(attempt, site.role, super::super::contract::Role::Expression)?
            || !observed(attempt, site.origin, expression.span)?
        {
            continue;
        }
        for &(candidate, ordinal) in contract.expressions() {
            if !observed(attempt, site.ordinal, ordinal)?
                || !observed(attempt, std::ptr::eq(candidate, expression), true)?
            {
                continue;
            }
            attempt.work(1)?;
            if found.replace(site.ordinal).is_some() {
                return Err(mismatch());
            }
        }
    }
    let ordinal = found.ok_or_else(mismatch)?;
    u32::try_from(add(add(ordinal, position)?, 1)?).map_err(|_| mismatch())
}

struct Source {
    root_site_op: u32,
    root_expression_op: u32,
    root_expression_span: Span,
    root_expression_ty: ExprType,
    root_origin: Span,
    callee: Option<FunctionId>,
    callee_entry_op: Option<u32>,
    callee_return_op: Option<u32>,
    callee_operand_op: Option<u32>,
    callee_origin: Option<Span>,
    callee_operand_span: Option<Span>,
    right_op: Option<u32>,
    right_span: Option<Span>,
    short_right_op: Option<u32>,
    left_op: Option<u32>,
    left_span: Option<Span>,
    fuel: u64,
    frame_bytes: usize,
    task_bytes: usize,
    slot_bytes: usize,
    value_bytes: usize,
}

fn source(admitted: &AdmittedAttempt<'_, '_>) -> Result<Source, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let root = attempt.root();
    paid(attempt, contract.entry(), root)?;
    let (root_mir, root_index) = source_function(admitted, root)?;
    let (block, entry, block_origin) = entry_block(admitted, root_mir, root_index)?;
    let (root_origin, root_expression, role) = if let Some(statement) = entry.statements().first() {
        attempt.work(1)?;
        let Statement::Let {
            local,
            initializer,
            span,
        } = statement
        else {
            return Err(mismatch());
        };
        if !matches!(root.0, 2 | 3) {
            return Err(mismatch());
        }
        let source_local = contract
            .executable
            .program
            .locals()
            .get(local.0)
            .ok_or_else(mismatch)?;
        paid(attempt, source_local.id, *local)?;
        paid(attempt, source_local.function, root)?;
        attempt.work(1)?;
        if !matches!((&source_local.ty, initializer.ty),
            (ValueType::Record(owner), ExprType::Record(result)) if *owner == result)
        {
            return Err(mismatch());
        }
        (*span, initializer, super::super::contract::Role::Statement)
    } else {
        attempt.work(1)?;
        let Terminator::Return { value } = entry.terminator() else {
            return Err(mismatch());
        };
        if !matches!(root.0, 4 | 6) {
            return Err(mismatch());
        }
        (
            block_origin,
            value,
            super::super::contract::Role::Terminator,
        )
    };
    let root_site_op = site_operation(admitted, root, block, 0, role, root_origin)?;
    let root_expression_op = expression_operation(admitted, root, root_expression)?;
    paid(
        attempt,
        root_expression_op,
        root_site_op.checked_add(1).ok_or_else(mismatch)?,
    )?;
    let mut callee = None;
    let mut right_op = None;
    let mut right_span = None;
    let mut short_right_op = None;
    let mut left_op = None;
    let mut left_span = None;
    match (root.0, &root_expression.kind) {
        (
            2 | 3,
            ExprKind::Call {
                function,
                arguments,
            },
        ) => {
            paid(attempt, *function, FunctionId(0))?;
            attempt.work(1)?;
            if !arguments.is_empty() {
                return Err(mismatch());
            }
            callee = Some(*function);
        }
        (
            6,
            ExprKind::Binary {
                op: BinaryOp::Subtract,
                left,
                right,
            },
        ) => {
            attempt.work(1)?;
            let ExprKind::Call {
                function,
                arguments,
            } = &left.kind
            else {
                return Err(mismatch());
            };
            paid(attempt, *function, FunctionId(5))?;
            attempt.work(1)?;
            if !arguments.is_empty() {
                return Err(mismatch());
            }
            callee = Some(*function);
            left_op = Some(expression_operation(admitted, root, left)?);
            left_span = Some(left.span);
            right_op = Some(expression_operation(admitted, root, right)?);
            right_span = Some(right.span);
        }
        (
            4,
            ExprKind::Binary {
                op: BinaryOp::And,
                left,
                right,
            },
        ) => {
            attempt.work(1)?;
            if !matches!(&left.kind, ExprKind::BoolLiteral(false)) {
                return Err(mismatch());
            }
            paid(attempt, left.ty, ExprType::Bool)?;
            paid(attempt, root_mir.temporaries.is_none(), true)?;
            attempt.work(1)?;
            let function = contract
                .executable
                .program
                .functions()
                .get(root.0)
                .and_then(|function| function.as_ordinary())
                .ok_or_else(mismatch)?;
            paid(attempt, function.return_type, Some(ValueType::Bool))?;
            left_op = Some(expression_operation(admitted, root, left)?);
            left_span = Some(left.span);
            short_right_op = Some(expression_operation(admitted, root, right)?);
            right_span = Some(right.span);
        }
        _ => return Err(mismatch()),
    }
    let (callee_entry_op, callee_return_op, callee_operand_op, callee_origin, callee_operand_span) =
        if let Some(callee) = callee {
            let (mir, index) = source_function(admitted, callee)?;
            attempt.work(1)?;
            if mir.temporaries.is_some() {
                return Err(mismatch());
            }
            let mut block_count = 0_usize;
            for _ in mir.blocks() {
                attempt.work(1)?;
                block_count = add(block_count, 1)?;
            }
            paid(attempt, block_count, 1)?;
            let (block, entry, origin) = entry_block(admitted, mir, index)?;
            attempt.work(1)?;
            if !entry.statements().is_empty() {
                return Err(mismatch());
            }
            attempt.work(1)?;
            let Terminator::Return { value } = entry.terminator() else {
                return Err(mismatch());
            };
            match callee.0 {
                0 => {
                    attempt.work(1)?;
                    if !matches!(&value.kind, ExprKind::RecordConstruct { fields, .. } if fields.len() == 2)
                    {
                        return Err(mismatch());
                    }
                }
                5 => {
                    attempt.work(1)?;
                    if !matches!(&value.kind, ExprKind::FormedRangeLiteral(n) if *n == i64::MIN) {
                        return Err(mismatch());
                    }
                    let ExprType::Range(actual) = value.ty else {
                        return Err(mismatch());
                    };
                    let declared = contract
                        .executable
                        .program
                        .function(callee)
                        .as_ordinary()
                        .ok_or_else(mismatch)?
                        .return_type;
                    paid(attempt, declared, Some(ValueType::Range(actual)))?;
                }
                _ => return Err(mismatch()),
            }
            let position = function_position(attempt, contract, callee)?;
            let first = first_site_ordinal(attempt, contract, callee)?;
            let entry_op = u32::try_from(add(first, position)?).map_err(|_| mismatch())?;
            let ret_op = site_operation(
                admitted,
                callee,
                block,
                0,
                super::super::contract::Role::Terminator,
                origin,
            )?;
            let expr_op = expression_operation(admitted, callee, value)?;
            paid(
                attempt,
                ret_op,
                entry_op.checked_add(1).ok_or_else(mismatch)?,
            )?;
            paid(
                attempt,
                expr_op,
                ret_op.checked_add(1).ok_or_else(mismatch)?,
            )?;
            (
                Some(entry_op),
                Some(ret_op),
                Some(expr_op),
                Some(origin),
                Some(value.span),
            )
        } else {
            (None, None, None, None, None)
        };
    let machine = contract.schedule().machine;
    attempt.work(1)?;
    let frame_bytes = machine[0];
    attempt.work(1)?;
    let task_bytes = machine[1];
    attempt.work(1)?;
    let value_bytes = machine[2];
    attempt.work(1)?;
    let slot_bytes = machine[3];
    for unit in [frame_bytes, task_bytes, value_bytes, slot_bytes] {
        attempt.work(1)?;
        if unit == 0 {
            return Err(mismatch());
        }
    }
    attempt.work(1)?;
    let fuel = contract.schema().fuel_unit();
    if fuel == 0 {
        return Err(mismatch());
    }
    Ok(Source {
        root_site_op,
        root_expression_op,
        root_expression_span: root_expression.span,
        root_expression_ty: root_expression.ty,
        root_origin,
        callee,
        callee_entry_op,
        callee_return_op,
        callee_operand_op,
        callee_origin,
        callee_operand_span,
        right_op,
        right_span,
        short_right_op,
        left_op,
        left_span,
        fuel,
        frame_bytes,
        task_bytes,
        slot_bytes,
        value_bytes,
    })
}

struct Expected<'a, 'r> {
    attempt: &'a Attempt<'r>,
    rows: &'a [FollowRow],
    cursor: usize,
    root: FunctionId,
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
}

impl Expected<'_, '_> {
    fn task(
        &self,
        kind: NextTaskKind,
        frame: u32,
        operation: u32,
        ordinal: Option<u32>,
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
            nominal_ordinal: ordinal,
            origin,
            expression,
            depth,
            payload: NextPayload::None,
        }
    }

    fn compare_queue(&self, actual: &[Option<NextTask>; 5]) -> Result<(), ExecutionError> {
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
        phase: FollowPhase,
        operation: u32,
        ordinal: Option<u32>,
        origin: Span,
        expression: Option<Span>,
        gate: Option<NextGate>,
        prospective_storage: u64,
    ) -> Result<(), ExecutionError> {
        self.attempt.work(1)?;
        let row = self.rows.get(self.cursor).ok_or_else(mismatch)?;
        paid(self.attempt, row.phase, phase)?;
        paid(self.attempt, row.operation, operation)?;
        paid(self.attempt, row.nominal_ordinal, ordinal)?;
        paid(self.attempt, row.origin, origin)?;
        paid(self.attempt, row.expression, expression)?;
        self.compare_queue(&row.queue)?;
        paid(self.attempt, row.queue_capacity, self.queue_capacity)?;
        paid(self.attempt, row.frame_count, self.frame_count)?;
        paid(self.attempt, row.frame_capacity, self.frame_capacity)?;
        paid(self.attempt, row.slot_count, self.slot_count)?;
        paid(self.attempt, row.slot_capacity, self.slot_capacity)?;
        paid(self.attempt, row.statement_cursor, self.statement_cursor)?;
        paid(self.attempt, row.values_len, self.values_len)?;
        paid(self.attempt, row.values_capacity, self.values_capacity)?;
        paid(self.attempt, row.value, self.value)?;
        paid(self.attempt, row.pending_value, self.pending_value)?;
        paid(self.attempt, row.delivered, self.delivered)?;
        paid(self.attempt, row.steps, self.steps)?;
        paid(self.attempt, row.storage, self.storage)?;
        paid(self.attempt, row.prospective_storage, prospective_storage)?;
        paid(self.attempt, row.gate, gate)?;
        self.cursor = add(self.cursor, 1)?;
        Ok(())
    }

    fn push(
        &mut self,
        task: NextTask,
        task_bytes: usize,
    ) -> Result<Option<NextGate>, ExecutionError> {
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
                .checked_add(to_u64(task_bytes)?)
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

    fn finish(&self) -> Result<(), ExecutionError> {
        paid(self.attempt, self.cursor, self.rows.len())
    }
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &FollowPrefix,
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
            "N1 foreign following machine-task segment",
        ));
    }
    cleanup.require_attempt(attempt)?;
    attempt.require_executable(contract.executable)?;
    validate_inner(admitted, proposal).map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    proposal: &FollowPrefix,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let source = source(admitted)?;
    let is_short = attempt.root() == FunctionId(4);
    let is_let = matches!(attempt.root().0, 2 | 3);
    let task_capacity: usize = if is_let { 3 } else { 4 };
    let frame_count: usize = if is_short { 1 } else { 2 };
    let queue_capacity = if is_short { 3 } else { task_capacity };
    let task_storage = product(source.task_bytes, queue_capacity)?;
    let frame_storage = product(source.frame_bytes, frame_count)?;
    let initial_storage = add(
        add(task_storage, frame_storage)?,
        if is_let { source.slot_bytes } else { 0 },
    )?;
    let mut expected = Expected {
        attempt,
        rows: &proposal.rows,
        cursor: 0,
        root: attempt.root(),
        queue: [None; 5],
        queue_capacity: queue_capacity as u8,
        frame_count: frame_count as u8,
        frame_capacity: frame_count as u8,
        slot_count: if is_let { 1 } else { 0 },
        slot_capacity: if is_let { 1 } else { 0 },
        statement_cursor: if is_let { 1 } else { 0 },
        values_len: 0,
        values_capacity: 0,
        value: None,
        pending_value: None,
        delivered: None,
        steps: source
            .fuel
            .checked_mul(if is_short {
                3
            } else if is_let {
                4
            } else {
                5
            })
            .ok_or_else(mismatch)?,
        storage: to_u64(initial_storage)?,
    };
    let root_ordinal = Some(1);
    let root_kind = if is_let {
        NextTaskKind::Drive
    } else {
        NextTaskKind::Return
    };
    expected.queue[0] = Some(expected.task(
        root_kind,
        0,
        source.root_site_op,
        root_ordinal,
        source.root_origin,
        None,
        0,
    ));
    if is_let {
        expected.queue[1] = Some(expected.task(
            NextTaskKind::Commit,
            0,
            source.root_site_op,
            root_ordinal,
            source.root_origin,
            None,
            0,
        ));
    } else if !is_short {
        let mut binary = expected.task(
            NextTaskKind::Binary,
            0,
            source.root_expression_op,
            Some(2),
            source.root_origin,
            Some(source.root_expression_span),
            0,
        );
        binary.payload = NextPayload::Binary {
            op: BinaryOp::Subtract,
            ty: source.root_expression_ty,
        };
        expected.queue[1] = Some(binary);
        expected.queue[2] = Some(expected.task(
            NextTaskKind::Eval,
            0,
            source.right_op.ok_or_else(mismatch)?,
            None,
            source.root_origin,
            source.right_span,
            2,
        ));
    } else {
        let mut short = expected.task(
            NextTaskKind::ShortCircuit,
            0,
            source.root_expression_op,
            Some(2),
            source.root_origin,
            Some(source.root_expression_span),
            0,
        );
        short.payload = NextPayload::ShortCircuit {
            op: BinaryOp::And,
            right_operation: source.short_right_op.ok_or_else(mismatch)?,
            right_origin: source.right_span.ok_or_else(mismatch)?,
            depth: 2,
        };
        expected.queue[1] = Some(short);
        expected.queue[2] = Some(expected.task(
            NextTaskKind::Eval,
            0,
            source.left_op.ok_or_else(mismatch)?,
            Some(3),
            source.root_origin,
            source.left_span,
            2,
        ));
    }
    if !is_short {
        let callee = source.callee.ok_or_else(mismatch)?;
        expected.queue[if is_let { 2 } else { 3 }] = Some(expected.task(
            NextTaskKind::Drive,
            1,
            source.callee_entry_op.ok_or_else(mismatch)?,
            Some(if is_let { 3 } else { 4 }),
            source.root_origin,
            None,
            0,
        ));
        let entry_op = source.callee_entry_op.ok_or_else(mismatch)?;
        let return_op = source.callee_return_op.ok_or_else(mismatch)?;
        let operand_op = source.callee_operand_op.ok_or_else(mismatch)?;
        let callee_origin = source.callee_origin.ok_or_else(mismatch)?;
        let operand_span = source.callee_operand_span.ok_or_else(mismatch)?;
        let ordinal = if is_let { 4 } else { 5 };
        expected.pop()?;
        expected.row(
            FollowPhase::PopCalleeDrive,
            entry_op,
            Some(ordinal - 1),
            source.root_origin,
            None,
            None,
            expected.storage,
        )?;
        expected.steps = expected
            .steps
            .checked_add(source.fuel)
            .ok_or_else(mismatch)?;
        expected.row(
            FollowPhase::ReturnFuel,
            return_op,
            Some(ordinal),
            callee_origin,
            None,
            Some(NextGate::Fuel),
            expected.storage,
        )?;
        let ret = expected.task(
            NextTaskKind::Return,
            1,
            return_op,
            Some(ordinal),
            callee_origin,
            None,
            0,
        );
        let gate = expected.push(ret, source.task_bytes)?;
        paid(attempt, gate, None)?;
        expected.row(
            FollowPhase::QueueReturn,
            return_op,
            Some(ordinal),
            callee_origin,
            None,
            gate,
            expected.storage,
        )?;
        let eval = expected.task(
            NextTaskKind::Eval,
            1,
            operand_op,
            None,
            callee_origin,
            Some(operand_span),
            1,
        );
        let gate = expected.push(eval, source.task_bytes)?;
        paid(attempt, gate, Some(NextGate::Storage))?;
        expected.row(
            FollowPhase::QueueOperandEval,
            operand_op,
            None,
            callee_origin,
            None,
            gate,
            expected.storage,
        )?;
        paid(
            attempt,
            callee,
            if is_let { FunctionId(0) } else { FunctionId(5) },
        )?;
        paid(
            attempt,
            expected.storage,
            to_u64(if is_let { 784 } else { 856 })?,
        )?;
    } else {
        let left_op = source.left_op.ok_or_else(mismatch)?;
        let left_span = source.left_span.ok_or_else(mismatch)?;
        expected.pop()?;
        expected.row(
            FollowPhase::PopShortLeftEval,
            left_op,
            Some(3),
            source.root_origin,
            Some(left_span),
            None,
            expected.storage,
        )?;
        expected.steps = expected
            .steps
            .checked_add(source.fuel)
            .ok_or_else(mismatch)?;
        expected.row(
            FollowPhase::ShortLeftFuel,
            left_op,
            Some(3),
            source.root_origin,
            Some(left_span),
            Some(NextGate::Fuel),
            expected.storage,
        )?;
        expected.row(
            FollowPhase::ShortLeftDepth,
            left_op,
            Some(3),
            source.root_origin,
            Some(left_span),
            Some(NextGate::ExpressionDepth),
            expected.storage,
        )?;
        let prospective = expected
            .storage
            .checked_add(to_u64(source.value_bytes)?)
            .ok_or_else(mismatch)?;
        expected.row(
            FollowPhase::ValueReserve,
            left_op,
            Some(3),
            source.root_origin,
            Some(left_span),
            Some(NextGate::Storage),
            prospective,
        )?;
        expected.storage = prospective;
        expected.values_len = 1;
        expected.values_capacity = 1;
        expected.value = Some(false);
        expected.row(
            FollowPhase::ValuePublish,
            left_op,
            Some(3),
            source.root_origin,
            Some(left_span),
            None,
            expected.storage,
        )?;
        paid(attempt, expected.storage, 544)?;
        // Reconstruct from the MIR's And(false, rhs) and its Return site.
        // Neither continuation consumes fuel, grows a vector, or evaluates
        // the RHS. Their zero-byte reserve calls still precede publication.
        expected.pop()?;
        let shortcut_row = |expected: &mut Expected<'_, '_>, phase, gate| {
            expected.row(
                phase,
                source.root_expression_op,
                Some(2),
                source.root_origin,
                Some(source.root_expression_span),
                gate,
                prospective,
            )
        };
        shortcut_row(&mut expected, FollowPhase::PopShortCircuit, None)?;
        expected.value = None;
        expected.values_len = 0;
        expected.pending_value = Some(false);
        shortcut_row(&mut expected, FollowPhase::ConsumeShortLeft, None)?;
        shortcut_row(
            &mut expected,
            FollowPhase::ReserveShortResult,
            Some(NextGate::Storage),
        )?;
        expected.pending_value = None;
        expected.value = Some(false);
        expected.values_len = 1;
        shortcut_row(&mut expected, FollowPhase::PublishShortResult, None)?;

        expected.pop()?;
        let return_row = |expected: &mut Expected<'_, '_>, phase, gate| {
            expected.row(
                phase,
                source.root_site_op,
                Some(1),
                source.root_origin,
                None,
                gate,
                prospective,
            )
        };
        return_row(&mut expected, FollowPhase::PopShortReturn, None)?;
        expected.value = None;
        expected.values_len = 0;
        expected.pending_value = Some(false);
        return_row(&mut expected, FollowPhase::ConsumeShortReturn, None)?;
        return_row(
            &mut expected,
            FollowPhase::ReserveShortDelivery,
            Some(NextGate::Storage),
        )?;
        expected.pending_value = None;
        expected.value = Some(false);
        expected.values_len = 1;
        return_row(&mut expected, FollowPhase::PublishShortDelivery, None)?;
        expected.frame_count = 0;
        return_row(&mut expected, FollowPhase::RetireShortFrame, None)?;
        expected.value = None;
        expected.values_len = 0;
        expected.delivered = Some(false);
        return_row(&mut expected, FollowPhase::DeliverShortRoot, None)?;
    }
    expected.finish()
}
